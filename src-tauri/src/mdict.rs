//! Reader for MDict dictionary files (`.mdx` entries and `.mdd` resources).
//!
//! Supports versions 1.x, 2.x, and 3.0, including built-in block encryption.
//! Registration-code-protected dictionaries are not supported.

#[path = "mdict/v3.rs"]
mod v3;
// Tests elsewhere in the crate build their fixtures with it. The path is relative to this
// file, so the web reader, which includes this file by path, finds it too.
#[cfg(test)]
#[path = "mdict/test_writer.rs"]
pub(crate) mod test_writer;

use encoding_rs::{Encoding, GB18030, UTF_16BE, UTF_16LE, UTF_8};
use ripemd::{Digest, Ripemd128};
use std::collections::{HashMap, VecDeque};
#[cfg(not(target_arch = "wasm32"))]
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Weak;

type Res<T> = Result<T, String>;

/// Number of decompressed record blocks kept in memory per file.
const BLOCK_CACHE_SIZE: usize = 16;
/// Bytes of decompressed record blocks kept per file. Blocks are usually small, but a damaged
/// or unusual file can have blocks of many megabytes, and a library can hold many files.
/// The most recent block is always kept.
#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
const BLOCK_CACHE_BYTES: u64 = 4 * 1024 * 1024;
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
const BLOCK_CACHE_BYTES: u64 = 16 * 1024 * 1024;

/// A cached record block. Requests for a block that is still being read wait for that
/// read instead of reading and decompressing it again.
type BlockSlot = Arc<OnceLock<Result<Arc<Vec<u8>>, String>>>;
/// Upper bound for a single record or block, to guard against corrupt files. Phones and
/// browsers have less memory to spare.
#[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
pub(crate) const MAX_RECORD_SIZE: u64 = 64 * 1024 * 1024;
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub(crate) const MAX_RECORD_SIZE: u64 = 256 * 1024 * 1024;
/// Upper bound for all the headwords of one file together, after decompression.
pub(crate) const MAX_KEY_DATA: u64 = 4 * MAX_RECORD_SIZE;
/// Upper bound for the file header, which holds the title, description and style sheet.
const MAX_HEADER_SIZE: u64 = 16 * 1024 * 1024;
/// Upper bound for one compressed record block: its data plus some room for poor compression.
const MAX_COMPRESSED_RECORD: u64 = MAX_RECORD_SIZE + 1024 * 1024;

pub struct KeyEntry {
    pub offset: u64,
    pub text: String,
}

struct RecordBlock {
    file_offset: u64,
    compressed_size: u64,
    decompressed_offset: u64,
    decompressed_size: u64,
}

struct ArchiveIndex {
    keys: Vec<KeyEntry>,
    blocks: Vec<RecordBlock>,
    key_block_info: Vec<(u8, u64)>,
    total_size: u64,
}

#[cfg(not(target_arch = "wasm32"))]
type ArchiveSource = PathBuf;
#[cfg(target_arch = "wasm32")]
type ArchiveSource = crate::browser_file::BrowserFile;

pub struct MdictFile {
    source: ArchiveSource,
    attributes: HashMap<String, String>,
    encoding: &'static Encoding,
    /// Keys sorted by record offset (the order they appear in the file). The library takes
    /// them out (`take_keys`) once it has packed their headwords; records are read through
    /// `offsets`.
    pub keys: Vec<KeyEntry>,
    /// Each key's record offset, in the order of `keys`.
    offsets: Vec<u64>,
    blocks: Vec<RecordBlock>,
    /// Key block sizes, used by Dictionary Tools to rebuild an archive.
    #[cfg(any(desktop, test))]
    key_block_info: Vec<(u8, u64)>,
    total_size: u64,
    stylesheet: HashMap<String, (String, String)>,
    cache: Mutex<VecDeque<(usize, BlockSlot)>>,
    v3: Option<v3::BlockDecoder>,
    /// The file and its length, opened on the first record read and kept for the next ones,
    /// unless `open_files` closes it.
    #[cfg(not(target_arch = "wasm32"))]
    file: FileSlot,
    /// The file's length and modification time when its index was read. A file opened again
    /// after `open_files` closed it must still match, or its blocks would be read with an
    /// index that no longer fits.
    #[cfg(not(target_arch = "wasm32"))]
    stamp: FileStamp,
    /// The list that limits how many dictionary files are open at once.
    #[cfg(not(target_arch = "wasm32"))]
    open_files: &'static OpenFiles,
}

/// A dictionary's open file and its length; `None` while closed.
#[cfg(not(target_arch = "wasm32"))]
type FileSlot = Arc<Mutex<Option<(File, u64)>>>;

/// A file's length and modification time (`None` where the system does not tell it).
#[cfg(not(target_arch = "wasm32"))]
type FileStamp = (u64, Option<std::time::SystemTime>);

#[cfg(not(target_arch = "wasm32"))]
fn file_stamp(metadata: &std::fs::Metadata) -> FileStamp {
    (metadata.len(), metadata.modified().ok())
}

/// Whether a file opened again still is the one the index was read from. A time that is
/// missing on either side is not compared.
#[cfg(not(target_arch = "wasm32"))]
fn same_file(saved: FileStamp, now: FileStamp) -> bool {
    saved.0 == now.0 && !matches!((saved.1, now.1), (Some(a), Some(b)) if a != b)
}

/// Dictionary files kept open at once, at most. Lookups read the dictionaries in a fixed
/// order, so with more files than this every lookup opens files again, which is slow for
/// folders read through Android. The limits stay well below the system's open-file limit:
/// Android gives an app at least 1024, Linux 1024 by default, macOS and iOS 256 (their web
/// view runs in another process), and Windows has no such small limit.
#[cfg(any(target_os = "android", all(unix, not(any(target_os = "ios", target_os = "macos")))))]
const MAX_OPEN_FILES: usize = 512;
#[cfg(any(target_os = "ios", target_os = "macos"))]
const MAX_OPEN_FILES: usize = 160;
#[cfg(windows)]
const MAX_OPEN_FILES: usize = 2048;
#[cfg(not(any(target_arch = "wasm32", unix, windows)))]
const MAX_OPEN_FILES: usize = 128;

/// The open dictionary files, most recently used first. Past `limit`, the least recently used
/// is closed, and its next read opens it again.
#[cfg(not(target_arch = "wasm32"))]
struct OpenFiles {
    limit: usize,
    files: Mutex<VecDeque<Weak<Mutex<Option<(File, u64)>>>>>,
}

#[cfg(not(target_arch = "wasm32"))]
static OPEN_FILES: OpenFiles = OpenFiles { limit: MAX_OPEN_FILES, files: Mutex::new(VecDeque::new()) };

#[cfg(not(target_arch = "wasm32"))]
impl OpenFiles {
    /// Marks `slot` as just used and closes the files past the limit. Call it with no file
    /// locked: the list's lock is released before a file's lock is taken, and a file's lock
    /// is never held while waiting for the list, so the two cannot wait for each other.
    fn used(&self, slot: &FileSlot) {
        let mut files = self.files.lock().unwrap_or_else(|e| e.into_inner());
        // Dictionaries that are gone leave the list; this one moves to the front.
        files.retain(|file| file.strong_count() > 0 && !std::ptr::eq(file.as_ptr(), Arc::as_ptr(slot)));
        files.push_front(Arc::downgrade(slot));
        let keep = files.len().min(self.limit.max(1));
        let closing: Vec<_> = files.drain(keep..).collect();
        drop(files);
        for file in closing {
            if let Some(file) = file.upgrade() {
                // Waits for a read in progress on that file, then closes it.
                *file.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }
    }
}

/// Opens a dictionary file. Android reads a folder chosen on the device where it is (files.rs).
#[cfg(not(target_arch = "wasm32"))]
fn open_source(path: &Path) -> std::io::Result<File> {
    crate::files::open(path)
}

impl MdictFile {
    /// Opens an MDict file and reads its key index. Record data is read lazily.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(path: &Path, is_mdd: bool) -> Res<Self> {
        let file = open_source(path).map_err(|e| format!("cannot open file: {e}"))?;
        Self::open_file(path, file, is_mdd)
    }

    /// Like `open`, with the file already open.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_file(path: &Path, file: File, is_mdd: bool) -> Res<Self> {
        let metadata = file.metadata().map_err(|e| format!("cannot read file metadata: {e}"))?;
        let file_len = metadata.len();
        let mut reader = BufReader::new(file);
        let mut archive = Self::read_index(path.to_path_buf(), &mut reader, file_len, is_mdd)?;
        archive.stamp = file_stamp(&metadata);
        // A dictionary keeps its file open, so the first lookup does not open it again (until
        // `OpenFiles` closes it). An .mdd opens on its first record read, as most are never read.
        if !is_mdd {
            *archive.file.lock().unwrap_or_else(|e| e.into_inner()) = Some((reader.into_inner(), file_len));
            archive.open_files.used(&archive.file);
        }
        Ok(archive)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn open_blob(blob: web_sys::Blob, is_mdd: bool) -> Res<Self> {
        let source = ArchiveSource::new(blob)?;
        Self::read_index(source.clone(), BufReader::new(source.clone()), source.len(), is_mdd)
    }

    /// Opens an `.mdx` file with the record table and key offsets saved from an earlier
    /// opening (word_cache.rs): only its header is read, not its keys. The saved table is
    /// checked against the file; `Err` means it does not fit, and the file is read in full.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_saved(path: &Path, file: File, table: &[[u64; 4]], total_size: u64, offsets: Vec<u64>) -> Res<Self> {
        let metadata = file.metadata().map_err(|e| format!("cannot read file metadata: {e}"))?;
        let file_len = metadata.len();
        let mut reader = BufReader::new(file);
        let header = read_header(&mut reader, file_len, false)?;
        let data_start = reader.stream_position().map_err(|e| format!("cannot read file position: {e}"))?;
        let mut blocks = Vec::with_capacity(table.len());
        let mut decompressed_offset = 0u64;
        for &[file_offset, compressed_size, decompressed, decompressed_size] in table {
            let fits = decompressed == decompressed_offset
                && compressed_size <= MAX_COMPRESSED_RECORD
                && decompressed_size <= MAX_RECORD_SIZE
                && file_offset >= data_start
                && file_offset.checked_add(compressed_size).is_some_and(|end| end <= file_len);
            if !fits {
                return Err("the saved record table does not fit the file".into());
            }
            blocks.push(RecordBlock { file_offset, compressed_size, decompressed_offset, decompressed_size });
            decompressed_offset += decompressed_size;
        }
        if decompressed_offset != total_size
            || offsets.windows(2).any(|pair| pair[0] > pair[1])
            || offsets.last().is_some_and(|&last| last > total_size)
        {
            return Err("the saved key offsets do not fit the file".into());
        }
        let stylesheet = parse_stylesheet(header.attributes.get("StyleSheet").map(String::as_str));
        let archive = Self {
            source: path.to_path_buf(),
            attributes: header.attributes,
            encoding: header.encoding,
            keys: Vec::new(),
            offsets,
            blocks,
            #[cfg(any(desktop, test))]
            key_block_info: Vec::new(),
            total_size,
            stylesheet,
            cache: Mutex::new(VecDeque::new()),
            v3: header.decoder,
            file: Arc::new(Mutex::new(Some((reader.into_inner(), file_len)))),
            stamp: file_stamp(&metadata),
            open_files: &OPEN_FILES,
        };
        archive.open_files.used(&archive.file);
        Ok(archive)
    }

    /// The keys, taken out: records are still read through their offsets.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_keys(&mut self) -> Vec<KeyEntry> {
        std::mem::take(&mut self.keys)
    }

    /// The number of entries (or resources), also after `take_keys`; for the tests.
    #[cfg(test)]
    pub fn entry_count(&self) -> usize {
        self.offsets.len()
    }

    /// Each key's record offset, in key order, for word_cache.rs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn offsets(&self) -> &[u64] {
        &self.offsets
    }

    /// The record blocks (file offset, compressed size, offset and size unpacked) and the
    /// size of all records unpacked, for word_cache.rs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn record_table(&self) -> (Vec<[u64; 4]>, u64) {
        let table = self.blocks.iter()
            .map(|b| [b.file_offset, b.compressed_size, b.decompressed_offset, b.decompressed_size])
            .collect();
        (table, self.total_size)
    }

    fn read_index(
        source: ArchiveSource,
        mut reader: impl Read + Seek,
        file_len: u64,
        is_mdd: bool,
    ) -> Res<Self> {
        let Header { attributes, encoding, decoder, version, encrypted } = read_header(&mut reader, file_len, is_mdd)?;
        let ArchiveIndex { mut keys, blocks, key_block_info, total_size } = match &decoder {
            Some(decoder) => v3::read_index(&mut reader, file_len, decoder)?,
            None => read_legacy_index(&mut reader, file_len, encoding, version >= 2.0, encrypted)?,
        };
        keys.sort_by_key(|key| key.offset);
        let offsets = keys.iter().map(|key| key.offset).collect();
        let stylesheet = parse_stylesheet(attributes.get("StyleSheet").map(String::as_str));

        #[cfg(not(any(desktop, test)))]
        drop(key_block_info);
        Ok(Self {
            source,
            attributes,
            encoding,
            keys,
            offsets,
            blocks,
            #[cfg(any(desktop, test))]
            key_block_info,
            total_size,
            stylesheet,
            cache: Mutex::new(VecDeque::new()),
            v3: decoder,
            #[cfg(not(target_arch = "wasm32"))]
            file: FileSlot::default(),
            // Set by the caller, which has the file's metadata.
            #[cfg(not(target_arch = "wasm32"))]
            stamp: (file_len, None),
            #[cfg(not(target_arch = "wasm32"))]
            open_files: &OPEN_FILES,
        })
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    #[cfg(any(desktop, test))]
    pub(crate) fn attributes(&self) -> &HashMap<String, String> {
        &self.attributes
    }

    #[cfg(any(desktop, test))]
    pub(crate) fn block_info(&self) -> Res<(&[(u8, u64)], Vec<(u8, u64)>)> {
        let mut file = File::open(&self.source).map_err(|error| error.to_string())?;
        let mut records = Vec::with_capacity(self.blocks.len());
        for block in &self.blocks {
            file.seek(SeekFrom::Start(block.file_offset)).map_err(|error| error.to_string())?;
            let [codec] = read_array(&mut file)?;
            records.push((if self.v3.is_some() { codec & 0x0f } else { codec }, block.decompressed_size));
        }
        Ok((&self.key_block_info, records))
    }

    /// Raw bytes of the record that belongs to `self.keys[index]`.
    pub fn record_bytes(&self, index: usize) -> Res<Vec<u8>> {
        let start = *self.offsets.get(index).ok_or("entry not found")?;
        let next = self.offsets.partition_point(|&offset| offset <= start);
        let end = self.offsets.get(next).copied().unwrap_or(self.total_size);
        if end < start || end - start > MAX_RECORD_SIZE {
            return Err("invalid record size".into());
        }
        self.read_range(start, end)
    }

    /// Decoded text of the record that belongs to `self.keys[index]`.
    pub fn record_text(&self, index: usize) -> Res<String> {
        let text = self.source_text(index)?;
        Ok(self.apply_stylesheet(text.trim_end_matches(|ch: char| ch == '\0' || ch.is_whitespace())))
    }

    pub(crate) fn source_text(&self, index: usize) -> Res<String> {
        let bytes = self.record_bytes(index)?;
        let (text, _) = self.encoding.decode_without_bom_handling(&bytes);
        Ok(text.trim_end_matches('\0').into())
    }

    fn read_range(&self, start: u64, end: u64) -> Res<Vec<u8>> {
        let mut out = Vec::new();
        reserve(&mut out, (end - start) as usize)?;
        let mut pos = start;
        while pos < end {
            let index = self
                .blocks
                .partition_point(|b| b.decompressed_offset + b.decompressed_size <= pos);
            let Some(info) = self.blocks.get(index) else {
                return Err("record offset is outside the record section".into());
            };
            let block = self.block(index)?;
            let from = (pos - info.decompressed_offset) as usize;
            let to = (end.min(info.decompressed_offset + info.decompressed_size)
                - info.decompressed_offset) as usize;
            let slice = block
                .get(from..to)
                .ok_or("record block is smaller than declared")?;
            out.extend_from_slice(slice);
            pos = info.decompressed_offset + to as u64;
        }
        Ok(out)
    }

    /// A decompressed record block, from the cache when possible. The most recently used
    /// blocks are kept.
    fn block(&self, index: usize) -> Res<Arc<Vec<u8>>> {
        let slot = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let slot = match cache.iter().position(|(i, _)| *i == index) {
                Some(at) => cache.remove(at).map(|(_, slot)| slot).unwrap_or_default(),
                None => BlockSlot::default(),
            };
            cache.push_front((index, slot.clone()));
            trim_cache(&mut cache);
            slot
        };
        let result = slot.get_or_init(|| self.read_block(index).map(Arc::new)).clone();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if result.is_err() {
            // A failed read is not kept, so a later request tries again.
            cache.retain(|(_, cached)| !Arc::ptr_eq(cached, &slot));
        } else {
            // Its size is known now.
            trim_cache(&mut cache);
        }
        result
    }

    fn read_block(&self, index: usize) -> Res<Vec<u8>> {
        let info = &self.blocks[index];
        #[cfg(not(target_arch = "wasm32"))]
        let raw = {
            let mut open = self.file.lock().unwrap_or_else(|e| e.into_inner());
            if open.is_none() {
                let file = open_source(&self.source).map_err(|e| format!("cannot open file: {e}"))?;
                let metadata = file.metadata().map_err(|e| format!("cannot read file metadata: {e}"))?;
                // Replaced since its index was read: the old block table would read the
                // wrong bytes, and uncompressed blocks have no checksum to tell.
                if !same_file(self.stamp, file_stamp(&metadata)) {
                    return Err("The dictionary file has changed. Open the folder again.".into());
                }
                *open = Some((file, metadata.len()));
            }
            let (file, file_len) = open.as_mut().expect("opened above");
            let raw = read_at(file, info.file_offset, info.compressed_size, *file_len);
            if raw.is_err() {
                // Opened again next time, in case the file was replaced.
                *open = None;
            }
            drop(open);
            if raw.is_ok() {
                // After the file's lock is released (see `OpenFiles::used`).
                self.open_files.used(&self.file);
            }
            raw?
        };
        #[cfg(target_arch = "wasm32")]
        let raw = read_at(&mut self.source.clone(), info.file_offset, info.compressed_size, self.source.len())?;
        let size = info.decompressed_size as usize;
        match &self.v3 {
            Some(decoder) => decoder.decode(&raw, size),
            None => decompress_block(&raw, size),
        }
    }

    /// Expands the `` `n` `` style markers used by some dictionaries.
    fn apply_stylesheet(&self, text: &str) -> String {
        if self.stylesheet.is_empty() || !text.contains('`') {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len() * 2);
        let mut current: Option<&(String, String)> = None;
        let mut segment_start = 0;
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let digits = bytes[i + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                let close = i + 1 + digits;
                if digits > 0 && bytes.get(close) == Some(&b'`') {
                    push_styled(&mut out, &text[segment_start..i], current);
                    current = self.stylesheet.get(&text[i + 1..close]);
                    i = close + 1;
                    segment_start = i;
                    continue;
                }
            }
            i += 1;
        }
        push_styled(&mut out, &text[segment_start..], current);
        out
    }
}

/// What the header of an MDict file says about reading the rest.
struct Header {
    attributes: HashMap<String, String>,
    encoding: &'static Encoding,
    decoder: Option<v3::BlockDecoder>,
    version: f32,
    encrypted: u32,
}

/// Reads the header at the start of an MDict file, leaving `reader` just after it.
fn read_header(mut reader: impl Read, file_len: u64, is_mdd: bool) -> Res<Header> {
    let header_len = u32::from_be_bytes(read_array(&mut reader)?) as u64;
    let header = read_vec(&mut reader, at_most(header_len, MAX_HEADER_SIZE)?, file_len)?;
    let header_checksum = u32::from_le_bytes(read_array(&mut reader)?);
    let header_text = if header.starts_with(&[0xff, 0xfe])
        || header.starts_with(&[0xfe, 0xff])
        || header.get(1) == Some(&0)
        || header.ends_with(&[0, 0])
    {
        let encoding = if header.starts_with(&[0xfe, 0xff]) { UTF_16BE } else { UTF_16LE };
        encoding.decode_with_bom_removal(&header).0
    } else {
        UTF_8.decode_with_bom_removal(&header).0
    };
    let attributes = parse_attributes(&header_text);

    let version: f32 = attributes
        .get("GeneratedByEngineVersion")
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(2.0);
    if version >= 4.0 {
        return Err(format!("MDict format version {version} is not supported"));
    }
    let encrypted: u32 = match attributes.get("Encrypted").map(|v| v.trim()) {
        None | Some("") => 0,
        Some(v) if v.eq_ignore_ascii_case("no") => 0,
        Some(v) if v.eq_ignore_ascii_case("yes") => 1,
        Some(v) => v.parse().unwrap_or(0),
    };
    if version < 3.0 && encrypted & 1 != 0 {
        return Err(
            "this dictionary is locked with a registration code, which is not supported"
                .into(),
        );
    }

    let encoding = if version >= 3.0 {
        UTF_8
    } else if is_mdd {
        UTF_16LE
    } else {
        encoding_for(attributes.get("Encoding").map(String::as_str))
    };
    let decoder = if version >= 3.0 {
        if adler2::adler32_slice(&header) != header_checksum {
            return Err("invalid MDict 3.0 header checksum".into());
        }
        Some(v3::BlockDecoder::new(attributes.get("UUID").map(String::as_str)))
    } else {
        None
    };
    Ok(Header { attributes, encoding, decoder, version, encrypted })
}

fn read_legacy_index(
    reader: &mut (impl Read + Seek),
    file_len: u64,
    encoding: &'static Encoding,
    v2: bool,
    encrypted: u32,
) -> Res<ArchiveIndex> {
    let utf16 = encoding == UTF_16LE || encoding == UTF_16BE;
    let number_width = if v2 { 8 } else { 4 };

    // Key section header.
    let key_header = read_vec(reader, if v2 { 40 } else { 16 }, file_len)?;
    if v2 {
        let _checksum: [u8; 4] = read_array(reader)?;
    }
    let mut pos = 0;
    let _num_key_blocks = read_number(&key_header, &mut pos, number_width)?;
    let num_entries = read_number(&key_header, &mut pos, number_width)?;
    if v2 {
        let _key_info_decompressed_size = read_number(&key_header, &mut pos, number_width)?;
    }
    let key_info_size = read_number(&key_header, &mut pos, number_width)?;
    let key_blocks_size = read_number(&key_header, &mut pos, number_width)?;

    let key_info = read_vec(reader, at_most(key_info_size, MAX_KEY_DATA)?, file_len)?;
    let key_block_sizes =
        parse_key_block_info(&key_info, v2, encrypted, utf16, number_width)?;

    let key_data = read_vec(reader, at_most(key_blocks_size, MAX_KEY_DATA)?, file_len)?;
    // Each key takes at least two bytes, which bounds a count from a damaged header.
    let mut keys = Vec::with_capacity((num_entries as usize).min(key_data.len() / 2));
    let mut pos = 0usize;
    let mut key_block_info = Vec::with_capacity(key_block_sizes.len());
    let mut key_total = 0;
    for (compressed, decompressed) in key_block_sizes {
        add_key_data(&mut key_total, decompressed)?;
        let end = pos
            .checked_add(compressed as usize)
            .filter(|end| *end <= key_data.len())
            .ok_or("key block extends past the end of the key section")?;
        let block = decompress_block(&key_data[pos..end], decompressed as usize)?;
        split_keys(&block, number_width, utf16, encoding, &mut keys)?;
        key_block_info.push((key_data[pos], decompressed));
        pos = end;
    }
    drop(key_data);

    // Record section header.
    let record_header = read_vec(reader, number_width as u64 * 4, file_len)?;
    let mut pos = 0;
    let num_record_blocks = read_number(&record_header, &mut pos, number_width)?;
    let _num_entries = read_number(&record_header, &mut pos, number_width)?;
    let record_info_size = read_number(&record_header, &mut pos, number_width)?;
    let _record_blocks_size = read_number(&record_header, &mut pos, number_width)?;
    let record_info = read_vec(reader, at_most(record_info_size, MAX_KEY_DATA)?, file_len)?;

    let mut file_offset = reader
        .stream_position()
        .map_err(|e| format!("cannot read file position: {e}"))?;
    let mut decompressed_offset = 0;
    let mut blocks = Vec::new();
    let mut pos = 0;
    for _ in 0..num_record_blocks {
        let compressed_size = at_most(read_number(&record_info, &mut pos, number_width)?, MAX_COMPRESSED_RECORD)?;
        let decompressed_size = at_most(read_number(&record_info, &mut pos, number_width)?, MAX_RECORD_SIZE)?;
        blocks.push(RecordBlock {
            file_offset,
            compressed_size,
            decompressed_offset,
            decompressed_size,
        });
        file_offset = file_offset
            .checked_add(compressed_size)
            .ok_or("record block offsets overflow")?;
        decompressed_offset = decompressed_offset
            .checked_add(decompressed_size)
            .ok_or("record block offsets overflow")?;
    }

    Ok(ArchiveIndex { keys, blocks, key_block_info, total_size: decompressed_offset })
}

fn push_styled(out: &mut String, segment: &str, style: Option<&(String, String)>) {
    match style {
        None => out.push_str(segment),
        Some((begin, end)) if segment.ends_with('\n') => {
            out.push_str(begin);
            out.push_str(segment.trim_end());
            out.push_str(end);
            out.push_str("\r\n");
        }
        Some((begin, end)) => {
            out.push_str(begin);
            out.push_str(segment);
            out.push_str(end);
        }
    }
}

fn read_array<const N: usize>(reader: &mut impl Read) -> Res<[u8; N]> {
    let mut buf = [0u8; N];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("unexpected end of file: {e}"))?;
    Ok(buf)
}

/// Makes room for `len` more bytes, or fails when the memory is not available: a failed
/// allocation would otherwise end the app.
fn reserve(buf: &mut Vec<u8>, len: usize) -> Res<()> {
    buf.try_reserve_exact(len)
        .map_err(|_| "not enough memory to read this dictionary".into())
}

/// Counts a key block towards MAX_KEY_DATA.
pub(crate) fn add_key_data(total: &mut u64, decompressed: u64) -> Res<()> {
    *total = total.saturating_add(decompressed);
    if *total > MAX_KEY_DATA {
        return Err("the headword index is too large".into());
    }
    Ok(())
}

/// A size read from the file, refused when it is larger than any real file needs.
fn at_most(size: u64, limit: u64) -> Res<u64> {
    if size > limit {
        return Err("file is corrupt: a section is larger than supported".into());
    }
    Ok(size)
}

fn read_at(file: &mut (impl Read + Seek), offset: u64, len: u64, file_len: u64) -> Res<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("cannot seek in file: {e}"))?;
    read_vec(file, len, file_len)
}

fn read_vec(reader: &mut impl Read, len: u64, file_len: u64) -> Res<Vec<u8>> {
    if len > file_len {
        return Err("file is truncated or corrupt".into());
    }
    let mut buf = Vec::new();
    reserve(&mut buf, len as usize)?;
    buf.resize(len as usize, 0);
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("unexpected end of file: {e}"))?;
    Ok(buf)
}

fn read_number(data: &[u8], pos: &mut usize, width: usize) -> Res<u64> {
    let bytes = data
        .get(*pos..*pos + width)
        .ok_or("unexpected end of index data")?;
    *pos += width;
    Ok(bytes.iter().fold(0u64, |acc, &b| (acc << 8) | b as u64))
}

/// Inflates zlib data, refusing output larger than MAX_RECORD_SIZE so that a damaged
/// file cannot use up the memory.
fn zlib(data: &[u8], limit: u64, exact: bool) -> Res<Vec<u8>> {
    let mut out = Vec::new();
    if exact {
        reserve(&mut out, limit as usize)?;
    }
    flate2::bufread::ZlibDecoder::new(data)
        .take(limit + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("zlib decompression failed: {e}"))?;
    if out.len() as u64 > limit {
        return Err("decompressed block is larger than declared".into());
    }
    Ok(out)
}

/// Keeps the most recently used blocks, within BLOCK_CACHE_SIZE and BLOCK_CACHE_BYTES. Blocks
/// still being read count as empty.
fn trim_cache(cache: &mut VecDeque<(usize, BlockSlot)>) {
    let mut used = 0;
    let mut keep = 0;
    for (n, (_, slot)) in cache.iter().enumerate() {
        let size = slot.get().and_then(|block| block.as_ref().ok()).map_or(0, |block| block.len() as u64);
        if n > 0 && (n >= BLOCK_CACHE_SIZE || used + size > BLOCK_CACHE_BYTES) {
            break;
        }
        used += size;
        keep = n + 1;
    }
    cache.truncate(keep);
}

fn decompress_block(block: &[u8], decompressed_size: usize) -> Res<Vec<u8>> {
    if block.len() < 8 {
        return Err("compressed block is too small".into());
    }
    let data = decompress_payload(block[0], &block[8..], decompressed_size)?;
    // As in MDict 3.0: a block that does not hold exactly what it declares is damaged, and
    // the offsets of the records in it would be wrong.
    if data.len() != decompressed_size {
        return Err("block size does not match its declared size".into());
    }
    Ok(data)
}

fn decompress_payload(codec: u8, payload: &[u8], decompressed_size: usize) -> Res<Vec<u8>> {
    // The declared size comes from the file; LZO allocates it up front.
    if decompressed_size as u64 > MAX_RECORD_SIZE {
        return Err("declared block size is too large".into());
    }
    match codec {
        0 => Ok(payload.to_vec()),
        1 => {
            // Even long runs of one byte shrink at most about 255 to 1 in LZO, so a larger
            // declared size is damage, not data.
            if decompressed_size / 1024 > payload.len() {
                return Err("declared block size does not match its data".into());
            }
            reserve(&mut Vec::new(), decompressed_size)?;
            lzokay_native::decompress_all(payload, Some(decompressed_size))
                .map_err(|e| format!("LZO decompression failed: {e}"))
        }
        // More data than the block declares is damage, and would get past MAX_KEY_DATA.
        2 => zlib(payload, decompressed_size as u64, true),
        other => Err(format!("unknown compression type {other}")),
    }
}

/// The key that encrypts a key-block index, derived from its checksum.
fn key_info_key(data: &[u8]) -> impl AsRef<[u8]> {
    let mut hasher = Ripemd128::new();
    hasher.update(&data[4..8]);
    hasher.update(0x3695u32.to_le_bytes());
    hasher.finalize()
}

#[cfg(any(desktop, test))]
pub(crate) fn encrypt_key_info(data: &[u8]) -> Vec<u8> {
    let key = key_info_key(data);
    let key = key.as_ref();
    let mut out = data[..8].to_vec();
    let mut previous = 0x36u8;
    for (i, &plain) in data[8..].iter().enumerate() {
        let cipher = (plain ^ previous ^ (i as u8) ^ key[i % key.len()]).rotate_left(4);
        out.push(cipher);
        previous = cipher;
    }
    out
}

fn decrypt_key_info(data: &[u8]) -> Vec<u8> {
    let key = key_info_key(data);
    let key = key.as_ref();

    let mut out = data[..8].to_vec();
    let mut previous = 0x36u8;
    for (i, &byte) in data[8..].iter().enumerate() {
        out.push(byte.rotate_left(4) ^ previous ^ (i as u8) ^ key[i % key.len()]);
        previous = byte;
    }
    out
}

/// Returns `(compressed, decompressed)` sizes of every key block.
fn parse_key_block_info(
    raw: &[u8],
    v2: bool,
    encrypted: u32,
    utf16: bool,
    number_width: usize,
) -> Res<Vec<(u64, u64)>> {
    let data = if v2 {
        if raw.len() < 8 || raw[..4] != [2, 0, 0, 0] {
            return Err("unsupported key index compression".into());
        }
        if encrypted & 2 != 0 {
            zlib(&decrypt_key_info(raw)[8..], MAX_RECORD_SIZE, false)?
        } else {
            zlib(&raw[8..], MAX_RECORD_SIZE, false)?
        }
    } else {
        raw.to_vec()
    };

    let (size_width, terminator) = if v2 { (2, 1) } else { (1, 0) };
    let text_bytes = |len: usize| {
        if utf16 {
            (len + terminator) * 2
        } else {
            len + terminator
        }
    };
    let mut sizes = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        let _entries = read_number(&data, &mut pos, number_width)?;
        let head_len = read_number(&data, &mut pos, size_width)? as usize;
        pos += text_bytes(head_len);
        let tail_len = read_number(&data, &mut pos, size_width)? as usize;
        pos += text_bytes(tail_len);
        let compressed = read_number(&data, &mut pos, number_width)?;
        let decompressed = read_number(&data, &mut pos, number_width)?;
        sizes.push((compressed, decompressed));
    }
    Ok(sizes)
}

fn split_keys(
    data: &[u8],
    number_width: usize,
    utf16: bool,
    encoding: &'static Encoding,
    keys: &mut Vec<KeyEntry>,
) -> Res<()> {
    let mut pos = 0;
    while pos + number_width <= data.len() {
        let offset = read_number(data, &mut pos, number_width)?;
        let end = if utf16 {
            let mut j = pos;
            while j + 1 < data.len() && !(data[j] == 0 && data[j + 1] == 0) {
                j += 2;
            }
            j.min(data.len())
        } else {
            data[pos..]
                .iter()
                .position(|&b| b == 0)
                .map_or(data.len(), |i| pos + i)
        };
        let (text, _) = encoding.decode_without_bom_handling(&data[pos..end]);
        keys.push(KeyEntry {
            offset,
            text: text.into_owned(),
        });
        pos = end + if utf16 { 2 } else { 1 };
    }
    Ok(())
}

fn encoding_for(label: Option<&str>) -> &'static Encoding {
    let label = label.unwrap_or("").trim().to_ascii_lowercase();
    match label.as_str() {
        "" => UTF_8,
        "gbk" | "gb2312" => GB18030,
        _ => Encoding::for_label(label.as_bytes()).unwrap_or(UTF_8),
    }
}

fn parse_attributes(text: &str) -> HashMap<String, String> {
    let mut attributes = HashMap::new();
    let mut rest = text;
    while let Some(eq) = rest.find("=\"") {
        let name_start = rest[..eq]
            .char_indices()
            .rev()
            .find(|(_, ch)| !(ch.is_alphanumeric() || *ch == '_'))
            .map_or(0, |(i, ch)| i + ch.len_utf8());
        let name = rest[name_start..eq].to_string();
        let after = &rest[eq + 2..];
        let Some(close) = after.find('"') else { break };
        attributes.insert(name, unescape(&after[..close]));
        rest = &after[close + 1..];
    }
    attributes
}

/// Decodes the entities used in headers and attributes; `&amp;` last, so it makes no new ones.
pub(crate) fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn parse_stylesheet(text: Option<&str>) -> HashMap<String, (String, String)> {
    let mut styles = HashMap::new();
    let Some(text) = text else { return styles };
    let lines: Vec<&str> = text.lines().collect();
    for chunk in lines.chunks(3) {
        if let [number, begin, end] = chunk {
            styles.insert(
                number.trim().to_string(),
                (begin.to_string(), end.to_string()),
            );
        }
    }
    styles
}

#[cfg(test)]
mod tests {
    use super::test_writer::{build, Options};
    use super::*;

    fn roundtrip(options: Options, is_mdd: bool) {
        let entries: Vec<(String, Vec<u8>)> = (0..40)
            .map(|i| {
                let word = format!("wörd{i:02}");
                let record = if options.utf16 {
                    format!("<p>{word} definition</p>\0")
                        .encode_utf16()
                        .flat_map(u16::to_le_bytes)
                        .collect()
                } else {
                    format!("<p>{word} definition</p>\0").into_bytes()
                };
                (word, record)
            })
            .collect();
        let borrowed: Vec<(&str, &[u8])> =
            entries.iter().map(|(w, r)| (w.as_str(), r.as_slice())).collect();
        let dir = std::env::temp_dir().join(format!(
            "mdict-rt-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.mdx");
        std::fs::write(&path, build(&borrowed, &options)).unwrap();

        let file = MdictFile::open(&path, is_mdd).unwrap();
        assert_eq!(file.keys.len(), 40);
        assert_eq!(file.attribute("Title"), Some(options.title));
        for (i, (word, record)) in entries.iter().enumerate() {
            assert_eq!(&file.keys[i].text, word);
            assert_eq!(&file.record_bytes(i).unwrap(), record);
            if !is_mdd {
                assert_eq!(file.record_text(i).unwrap(), format!("<p>{word} definition</p>"));
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_v2_zlib_with_encrypted_index() {
        let options = Options { v2: true, utf16: false, encrypt_index: true, compression: 2, title: "Enc" };
        roundtrip(options, false);
    }

    #[test]
    fn reads_v2_utf16() {
        let options = Options { v2: true, utf16: true, encrypt_index: false, compression: 2, title: "U16" };
        roundtrip(options, false);
    }

    #[test]
    fn reads_v1_uncompressed() {
        let options = Options { v2: false, utf16: false, encrypt_index: false, compression: 0, title: "Old" };
        roundtrip(options, false);
    }

    #[test]
    fn reads_v2_mdd() {
        let options = Options { v2: true, utf16: true, encrypt_index: false, compression: 2, title: "Res" };
        roundtrip(options, true);
    }

    #[test]
    fn keeps_only_a_few_files_open() {
        // A list of its own, so the files of tests running beside it do not count.
        let open_files: &'static OpenFiles =
            Box::leak(Box::new(OpenFiles { limit: 2, files: Mutex::new(VecDeque::new()) }));
        let dir = std::env::temp_dir().join(format!(
            "mdict-rt-open-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut archives = Vec::new();
        for n in 0..5 {
            let entries: Vec<(String, Vec<u8>)> = (0..10)
                .map(|i| (format!("w{n}-{i:02}"), format!("{n}:{i}").encode_utf16().flat_map(u16::to_le_bytes).collect()))
                .collect();
            let borrowed: Vec<(&str, &[u8])> = entries.iter().map(|(w, r)| (w.as_str(), r.as_slice())).collect();
            let options = Options { v2: true, utf16: true, encrypt_index: false, compression: 2, title: "Open" };
            let path = dir.join(format!("{n}.mdd"));
            std::fs::write(&path, build(&borrowed, &options)).unwrap();
            // An .mdd opens its file on the first record read, so none is open yet.
            let mut archive = MdictFile::open(&path, true).unwrap();
            archive.open_files = open_files;
            archives.push((archive, entries));
        }
        let is_open = |archive: &MdictFile| archive.file.lock().unwrap().is_some();
        for _ in 0..3 {
            for (archive, entries) in &archives {
                // Without cached blocks every round reads the files again.
                archive.cache.lock().unwrap().clear();
                for (i, (_, record)) in entries.iter().enumerate() {
                    assert_eq!(&archive.record_bytes(i).unwrap(), record);
                }
                assert!(is_open(archive));
                assert!(archives.iter().filter(|(archive, _)| is_open(archive)).count() <= 2);
            }
        }
        // Reading from several threads at once neither waits forever nor fails.
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..20 {
                        for (archive, entries) in &archives {
                            archive.cache.lock().unwrap().clear();
                            let last = entries.len() - 1;
                            assert_eq!(archive.record_bytes(last).unwrap(), entries[last].1);
                        }
                    }
                });
            }
        });
        assert!(archives.iter().filter(|(archive, _)| is_open(archive)).count() <= 2);
        drop(archives);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_a_file_replaced_after_its_index_was_read() {
        let dir = std::env::temp_dir().join(format!(
            "mdict-rt-changed-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let options = Options { v2: true, utf16: true, encrypt_index: false, compression: 0, title: "Old" };
        let path = dir.join("changed.mdd");
        // The test writer needs at least two entries.
        std::fs::write(&path, build(&[("a", b"first".as_slice()), ("b", b"next".as_slice())], &options)).unwrap();
        // An .mdd opens its file on the first record read, so that read checks it.
        let archive = MdictFile::open(&path, true).unwrap();
        std::fs::write(&path, build(&[("a", b"second, longer".as_slice()), ("b", b"more".as_slice()), ("c", b"added".as_slice())], &options)).unwrap();
        let error = archive.record_bytes(0).unwrap_err();
        assert!(error.contains("has changed"), "{error}");
        drop(archive);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_sizes_that_only_a_damaged_file_declares() {
        // LZO cannot inflate 10 bytes to 1 MB, so the block is not allocated.
        assert!(decompress_payload(1, &[0; 10], 1 << 20).is_err());
        assert!(decompress_payload(0, b"abc", (MAX_RECORD_SIZE + 1) as usize).is_err());
        // A zlib block that inflates to more than it declares.
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut packed, &[0; 4096]).unwrap();
        let packed = packed.finish().unwrap();
        assert!(decompress_payload(2, &packed, 4096).is_ok());
        assert!(decompress_payload(2, &packed, 100).is_err());
        assert!(at_most(MAX_HEADER_SIZE + 1, MAX_HEADER_SIZE).is_err());
        let mut total = 0;
        assert!(add_key_data(&mut total, MAX_KEY_DATA).is_ok());
        assert!(add_key_data(&mut total, 1).is_err());
        let mut buf = Vec::new();
        assert!(reserve(&mut buf, usize::MAX).is_err());
        // A whole block must hold exactly what it declares, smaller or larger.
        let stored = [&[0u8; 8][..], b"abc"].concat();
        assert_eq!(decompress_block(&stored, 3).unwrap(), b"abc");
        assert!(decompress_block(&stored, 5).is_err());
        let zlib_block = [&[2u8, 0, 0, 0, 0, 0, 0, 0][..], &packed].concat();
        assert!(decompress_block(&zlib_block, 4096).is_ok());
        assert!(decompress_block(&zlib_block, 5000).is_err());
    }

    #[test]
    fn keeps_cached_blocks_within_the_memory_limit() {
        let slot = |len: usize| {
            let slot = BlockSlot::default();
            slot.set(Ok(Arc::new(vec![0; len]))).unwrap();
            slot
        };
        let big = (BLOCK_CACHE_BYTES / 2 + 1) as usize;
        let mut cache: VecDeque<_> = [(0, slot(big)), (1, slot(big)), (2, slot(10))].into_iter().collect();
        trim_cache(&mut cache);
        assert_eq!(cache.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0]);
        // The newest block is kept even when it alone is over the limit.
        let mut cache: VecDeque<_> = [(3, slot(BLOCK_CACHE_BYTES as usize + 1)), (4, slot(10))].into_iter().collect();
        trim_cache(&mut cache);
        assert_eq!(cache.len(), 1);
        let mut cache: VecDeque<_> = (0..BLOCK_CACHE_SIZE + 4).map(|i| (i, slot(10))).collect();
        trim_cache(&mut cache);
        assert_eq!(cache.len(), BLOCK_CACHE_SIZE);
    }

    #[test]
    fn parses_header_attributes() {
        let attrs = parse_attributes(
            r#"<Dictionary GeneratedByEngineVersion="2.0" Encrypted="2" Title="A &amp; B" Description="&lt;b&gt;x&lt;/b&gt;"/>"#,
        );
        assert_eq!(attrs["GeneratedByEngineVersion"], "2.0");
        assert_eq!(attrs["Encrypted"], "2");
        assert_eq!(attrs["Title"], "A & B");
        assert_eq!(attrs["Description"], "<b>x</b>");
    }

    #[test]
    fn splits_utf8_keys() {
        let mut data = Vec::new();
        data.extend_from_slice(&0u64.to_be_bytes());
        data.extend_from_slice(b"apple\0");
        data.extend_from_slice(&42u64.to_be_bytes());
        data.extend_from_slice(b"banana\0");
        let mut keys = Vec::new();
        split_keys(&data, 8, false, UTF_8, &mut keys).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[1].text, "banana");
        assert_eq!(keys[1].offset, 42);
    }

    #[test]
    fn splits_utf16_keys() {
        let mut data = Vec::new();
        data.extend_from_slice(&7u32.to_be_bytes());
        for unit in "\\a.png".encode_utf16() {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        data.extend_from_slice(&[0, 0]);
        let mut keys = Vec::new();
        split_keys(&data, 4, true, UTF_16LE, &mut keys).unwrap();
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].text, "\\a.png");
        assert_eq!(keys[0].offset, 7);
    }
}
