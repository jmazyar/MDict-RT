//! Keeps each dictionary's word list between starts, so opening the app does not unpack and
//! sort every dictionary's headwords again. A saved list holds the packed headwords
//! (headwords.rs) and where the dictionary's records are; it is used only while the
//! dictionary file has the same size and time, the search settings are the same, and the
//! code that reads headwords is the same (build.rs hashes it). Anything else, or a damaged
//! list, and the dictionary is read in full and its list saved again.
//!
//! The lists are kept in the app's own folder (`use_folder`), never beside the dictionaries.
//! A list not used for `KEEP_UNUSED` is removed.

use crate::headwords::Headwords;
use crate::mdict::MdictFile;
use crate::search_key::Folding;
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAGIC: &[u8; 8] = b"MDRTWRD2";
/// A hash of the code that reads and packs headwords, from build.rs.
const CODE: &str = env!("WORD_LIST_CODE");
const EXTENSION: &str = "words";
/// Lists of dictionaries that were not opened for this long are removed.
const KEEP_UNUSED: Duration = Duration::from_secs(60 * 24 * 60 * 60);

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the lists in `folder`. Without it (as in the tests) nothing is kept.
pub(crate) fn use_folder(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

/// What a saved list must match: the dictionary file as it is now, and the search settings.
pub(crate) struct Stamp {
    path: String,
    len: u64,
    modified: u128,
    folding: u8,
}

impl Stamp {
    /// The stamp of the dictionary open as `file`; `None` when lists are not kept, or the
    /// file's time cannot be read.
    pub(crate) fn of(path: &Path, file: &File, folding: Folding) -> Option<Self> {
        FOLDER.get()?;
        let metadata = file.metadata().ok()?;
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
        Some(Self {
            path: path.to_string_lossy().into_owned(),
            len: metadata.len(),
            modified,
            folding: folding.punctuation as u8 | (folding.accents as u8) << 1 | (folding.chinese as u8) << 2,
        })
    }

    /// The list's file: one for each dictionary and search settings, so changing a setting
    /// back finds the earlier list.
    fn file(&self) -> Option<PathBuf> {
        let mut name = self.path.as_bytes().to_vec();
        name.push(self.folding);
        Some(FOLDER.get()?.join(format!("{:016x}.{EXTENSION}", xxhash_rust::xxh64::xxh64(&name, 0))))
    }

    /// The start of the list's file, which must match exactly.
    fn header(&self) -> Vec<u8> {
        let mut header = MAGIC.to_vec();
        for part in [CODE.as_bytes(), self.path.as_bytes()] {
            header.extend((part.len() as u64).to_le_bytes());
            header.extend(part);
        }
        header.extend(self.len.to_le_bytes());
        header.extend(self.modified.to_le_bytes());
        header.push(self.folding);
        header
    }
}

/// A saved list: the dictionary's record blocks (as `MdictFile::record_table`), its key
/// offsets, and its headwords.
pub(crate) struct Saved {
    pub(crate) table: Vec<[u64; 4]>,
    pub(crate) total_size: u64,
    pub(crate) offsets: Vec<u64>,
    pub(crate) words: Headwords,
}

/// The saved list for `stamp`, if there is one that matches and is whole.
pub(crate) fn load(stamp: &Stamp) -> Option<Saved> {
    let path = stamp.file()?;
    let mut reader = BufReader::new(File::open(&path).ok()?);
    let expected = stamp.header();
    let mut header = vec![0; expected.len()];
    reader.read_exact(&mut header).ok()?;
    if header != expected {
        return None;
    }
    let saved = read_body(&mut ZlibDecoder::new(reader)).ok()?;
    // Marked as used, so `prune` keeps it.
    if let Ok(file) = File::options().write(true).open(&path) {
        let _ = file.set_modified(SystemTime::now());
    }
    Some(saved)
}

/// Saves the list of a dictionary read in full. A list that cannot be saved is read in full
/// again next time.
pub(crate) fn save(stamp: &Stamp, mdx: &MdictFile, words: &Headwords) {
    let Some(path) = stamp.file() else { return };
    // The process id keeps another copy of the app from writing the same file, and the
    // counter another save thread of this one (an earlier library's may still be running).
    static SAVES: AtomicU64 = AtomicU64::new(0);
    let temporary = path.with_extension(format!(
        "{EXTENSION}.{}-{}.tmp",
        std::process::id(),
        SAVES.fetch_add(1, Ordering::Relaxed)
    ));
    let written = (|| -> io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        let mut file = BufWriter::new(File::create(&temporary)?);
        file.write_all(&stamp.header())?;
        // zlib, whose checksum is checked at the end of reading, so a changed byte is noticed.
        let mut body = ZlibEncoder::new(file, Compression::fast());
        write_body(&mut body, mdx, words)?;
        body.finish()?.into_inner().map_err(|error| error.into_error())?.sync_all()?;
        std::fs::rename(&temporary, &path)
    })();
    if let Err(error) = written {
        eprintln!("Could not keep the word list of {}: {error}", stamp.path);
        let _ = std::fs::remove_file(&temporary);
    }
}

/// Removes the lists not used for `KEEP_UNUSED`, and any left half written.
pub(crate) fn prune() {
    let Some(folder) = FOLDER.get() else { return };
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = |keep: Duration| entry.metadata().and_then(|m| m.modified()).ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > keep);
        let remove = if name.ends_with(".tmp") && name.contains(&format!(".{EXTENSION}.")) {
            // Another copy of the app may be writing it right now.
            old(Duration::from_secs(60 * 60))
        } else {
            path.extension().is_some_and(|ext| ext == EXTENSION) && old(KEEP_UNUSED)
        };
        if remove {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn write_body(out: &mut impl Write, mdx: &MdictFile, words: &Headwords) -> io::Result<()> {
    let (table, total_size) = mdx.record_table();
    write_u64s(out, &table.concat())?;
    out.write_all(&total_size.to_le_bytes())?;
    write_u64s(out, mdx.offsets())?;
    for (text, numbers) in [
        (&words.text, &words.ends),
        (&words.lower_text, &words.lower_ends),
        (&words.folded_text, &words.folded_ends),
    ] {
        write_bytes(out, text.as_bytes())?;
        write_u32s(out, numbers)?;
    }
    write_u32s(out, &words.lower_of)?;
    write_u32s(out, &words.sorted)?;
    write_u32s(out, &words.folded_entries)
}

fn read_body(input: &mut impl Read) -> io::Result<Saved> {
    let table = read_u64s(input)?;
    if table.len() % 4 != 0 {
        return Err(damaged());
    }
    let table = table.chunks_exact(4).map(|block| [block[0], block[1], block[2], block[3]]).collect();
    let total_size = u64::from_le_bytes(read_array(input)?);
    let offsets = read_u64s(input)?;
    let mut packed = || -> io::Result<(String, Vec<u32>)> {
        let text = String::from_utf8(read_bytes(input)?).map_err(|_| damaged())?;
        Ok((text, read_u32s(input)?))
    };
    let (text, ends) = packed()?;
    let (lower_text, lower_ends) = packed()?;
    let (folded_text, folded_ends) = packed()?;
    let words = Headwords {
        text,
        ends,
        lower_text,
        lower_ends,
        folded_text,
        folded_ends,
        lower_of: read_u32s(input)?,
        sorted: read_u32s(input)?,
        folded_entries: read_u32s(input)?,
    };
    let words = words.check().filter(|words| words.len() == offsets.len()).ok_or_else(damaged)?;
    // Nothing may follow.
    if input.read(&mut [0])? != 0 {
        return Err(damaged());
    }
    Ok(Saved { table, total_size, offsets, words })
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "damaged word list")
}

fn write_bytes(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(&(bytes.len() as u64).to_le_bytes())?;
    out.write_all(bytes)
}

fn write_u32s(out: &mut impl Write, numbers: &[u32]) -> io::Result<()> {
    let bytes: Vec<u8> = numbers.iter().flat_map(|number| number.to_le_bytes()).collect();
    write_bytes(out, &bytes)
}

fn write_u64s(out: &mut impl Write, numbers: &[u64]) -> io::Result<()> {
    let bytes: Vec<u8> = numbers.iter().flat_map(|number| number.to_le_bytes()).collect();
    write_bytes(out, &bytes)
}

fn read_array<const N: usize>(input: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Bytes written by `write_bytes`. A damaged length cannot make it set aside more memory than
/// the list really holds.
fn read_bytes(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let len = u64::from_le_bytes(read_array(input)?);
    let mut bytes = Vec::new();
    input.take(len).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != len {
        return Err(damaged());
    }
    Ok(bytes)
}

fn read_u32s(input: &mut impl Read) -> io::Result<Vec<u32>> {
    let bytes = read_bytes(input)?;
    if bytes.len() % 4 != 0 {
        return Err(damaged());
    }
    Ok(bytes.chunks_exact(4).map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])).collect())
}

fn read_u64s(input: &mut impl Read) -> io::Result<Vec<u64>> {
    let bytes = read_bytes(input)?;
    if bytes.len() % 8 != 0 {
        return Err(damaged());
    }
    Ok(bytes.chunks_exact(8).map(|chunk| u64::from_le_bytes(chunk.try_into().unwrap_or([0; 8]))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdict::test_writer::{build, Options};

    #[test]
    fn a_saved_word_list_reads_the_same_entries() {
        let path = std::env::temp_dir().join(format!("mdict-rt-word-list-{}.mdx", std::process::id()));
        let options = Options { v2: true, utf16: false, encrypt_index: false, compression: 2, title: "Saved" };
        let entries: Vec<(String, Vec<u8>)> = (0..300)
            .map(|n| (format!("Word {n:03}"), format!("<p>entry {n}</p>").into_bytes()))
            .collect();
        let entries: Vec<(&str, &[u8])> = entries.iter().map(|(word, html)| (word.as_str(), html.as_slice())).collect();
        std::fs::write(&path, build(&entries, &options)).unwrap();
        let folding = Folding::default();
        let mut mdx = MdictFile::open(&path, false).unwrap();
        let keys = mdx.take_keys();
        let words = Headwords::build(keys.iter().map(|key| key.text.as_str()), folding).unwrap();

        let mut body = ZlibEncoder::new(Vec::new(), Compression::fast());
        write_body(&mut body, &mdx, &words).unwrap();
        let body = body.finish().unwrap();
        let saved = read_body(&mut ZlibDecoder::new(body.as_slice())).unwrap();
        assert_eq!(saved.words.text, words.text);
        assert_eq!(saved.words.sorted, words.sorted);
        let file = File::open(&path).unwrap();
        let reopened = MdictFile::open_saved(&path, file, &saved.table, saved.total_size, saved.offsets).unwrap();
        assert_eq!(reopened.entry_count(), entries.len());
        assert!((0..entries.len()).all(|i| reopened.record_text(i).unwrap() == mdx.record_text(i).unwrap()));
        assert_eq!(saved.words.index().equal("word 007").first().map(|(_, entry)| reopened.record_text(entry as usize).unwrap()),
                   Some("<p>entry 7</p>".to_string()));

        // A damaged list, or one that does not fit the file, is not used.
        let cut = &body[..body.len() - 8];
        assert!(read_body(&mut ZlibDecoder::new(cut)).is_err());
        let mut changed = body.clone();
        let at = changed.len() - 6;
        changed[at] ^= 0x01;
        assert!(read_body(&mut ZlibDecoder::new(changed.as_slice())).is_err());
        let (mut table, total_size) = mdx.record_table();
        table[0][0] = u64::MAX - 1;
        let file = File::open(&path).unwrap();
        assert!(MdictFile::open_saved(&path, file, &table, total_size, mdx.offsets().to_vec()).is_err());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_list_is_for_one_file_and_its_settings() {
        let stamp = |len, folding| Stamp { path: "/dictionaries/a.mdx".into(), len, modified: 7, folding };
        assert_ne!(stamp(10, 1).header(), stamp(11, 1).header());
        assert_ne!(stamp(10, 1).header(), stamp(10, 3).header());
        assert_eq!(stamp(10, 1).header(), stamp(10, 1).header());
    }
}
