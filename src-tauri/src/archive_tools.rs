use crate::library::{bundled_icon, find_resource_files, icon_candidates, matching_icon, ICON_FORMATS};
use crate::mdict::{encrypt_key_info, MdictFile, MAX_RECORD_SIZE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[tauri::command]
pub async fn pick_archive_path(app: AppHandle, kind: String) -> std::result::Result<Option<PathBuf>, String> {
    let dialog = app.dialog().file();
    let path = match kind.as_str() {
        #[cfg(desktop)]
        "folder" => dialog.blocking_pick_folder(),
        "archive" => dialog.add_filter("MDict archives", &["mdx", "mdd"]).blocking_pick_file(),
        "text" => dialog.add_filter("MDX source text", &["txt"]).blocking_pick_file(),
        "icon" => dialog.add_filter("Images", ICON_FORMATS).blocking_pick_file(),
        _ => return Err("Unknown source type.".into()),
    };
    path.map(|path| path.into_path().map_err(|error| error.to_string())).transpose()
}

#[derive(Deserialize)]
pub struct CreateRequest {
    source: PathBuf,
    destination: PathBuf,
    format: String,
    name: String,
    title: String,
    description: String,
    icon: Option<PathBuf>,
    options: Option<ArchiveOptions>,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum BlockCompression {
    Store,
    ZlibFast,
    Zlib,
    ZlibBest,
}

impl BlockCompression {
    fn level(self) -> Option<flate2::Compression> {
        match self {
            Self::Store => None,
            Self::ZlibFast => Some(flate2::Compression::fast()),
            Self::Zlib => Some(flate2::Compression::default()),
            Self::ZlibBest => Some(flate2::Compression::best()),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
struct ArchiveOptions {
    compression: BlockCompression,
    key_compression: Option<BlockCompression>,
    key_block_kib: usize,
    record_block_kib: usize,
    utf16: bool,
    encrypt_index: bool,
    headers: BTreeMap<String, String>,
}

impl Default for ArchiveOptions {
    fn default() -> Self {
        Self {
            compression: BlockCompression::Zlib,
            key_compression: None,
            key_block_kib: 32,
            record_block_kib: 64,
            utf16: false,
            encrypt_index: false,
            headers: BTreeMap::new(),
        }
    }
}

impl ArchiveOptions {
    fn validate(&self) -> Result<()> {
        if !(1..=1024).contains(&self.key_block_kib) || self.record_block_kib > 1024 {
            return Err("Use 1–1024 KiB for the index and 0–1024 KiB for records.".into());
        }
        for key in self.headers.keys() {
            if key.is_empty() || !key.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_') {
                return Err(format!("Invalid archive header name: {key}").into());
            }
        }
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
pub struct ProjectSettings {
    schema: u32,
    format: String,
    name: String,
    options: ArchiveOptions,
    notes: Vec<String>,
}

#[derive(Serialize)]
pub struct ArchiveProject {
    directory: PathBuf,
    source: PathBuf,
    icon: Option<PathBuf>,
    title: String,
    description: String,
    settings: ProjectSettings,
}

#[tauri::command]
pub async fn open_archive_project(directory: PathBuf) -> std::result::Result<ArchiveProject, String> {
    tauri::async_runtime::spawn_blocking(move || open_project(directory).map_err(|error| error.to_string()))
        .await.map_err(|error| error.to_string())?
}

fn open_project(directory: PathBuf) -> Result<ArchiveProject> {
    let settings: ProjectSettings = serde_json::from_reader(File::open(directory.join("project.json"))?)?;
    if settings.schema != 1 || !matches!(settings.format.as_str(), "mdx" | "mdd") {
        return Err("This dictionary project format is unsupported.".into());
    }
    let source = directory.join(if settings.format == "mdx" { "entries.txt" } else { "resources" });
    let icon = matching_icon(&directory.join("icon.mdx"));
    Ok(ArchiveProject {
        title: fs::read_to_string(directory.join("title.txt"))?,
        description: fs::read_to_string(directory.join("about.html"))?,
        directory, source, icon, settings,
    })
}

fn inspect_settings(archive: &MdictFile, name: &str, format: &str) -> Result<ProjectSettings> {
    let (keys, records) = archive.block_info()?;
    let mut headers: BTreeMap<_, _> = archive.attributes().iter()
        .map(|(key, value)| (key.clone(), value.clone())).collect();
    let mut notes = Vec::new();
    let version = archive.attribute("GeneratedByEngineVersion")
        .and_then(|value| value.trim().parse::<f32>().ok())
        .unwrap_or(2.0);
    if version < 2.0 {
        notes.push("This 1.x archive will be rebuilt as MDict 2.0.".into());
    } else if version >= 3.0 {
        notes.push("This 3.0 archive will be rebuilt as MDict 2.0.".into());
    }
    let encoding = if version >= 3.0 {
        "UTF-8"
    } else {
        headers.get("Encoding").map(String::as_str).unwrap_or("UTF-8")
    };
    let utf16 = format == "mdx" && ["UTF-16", "UTF-16LE", "UTF-16BE"]
        .iter().any(|name| encoding.eq_ignore_ascii_case(name));
    if format == "mdx" && !encoding.eq_ignore_ascii_case("UTF-8") && !encoding.eq_ignore_ascii_case("UTF-16")
        && !encoding.eq_ignore_ascii_case("UTF-16LE") {
        notes.push(format!("The original {encoding} text is decoded on extraction. The rebuild defaults to {}.",
            if utf16 { "UTF-16LE" } else { "UTF-8" }));
    }
    let encrypt_index = version < 3.0 && archive.attribute("Encrypted").and_then(|v| v.trim().parse::<u32>().ok())
        .is_some_and(|value| value & 2 != 0);
    let mut preset = |field: &str, blocks: &[(u8, u64)], label: &str| {
        headers.remove(field).and_then(|value| serde_json::from_value(serde_json::Value::String(value)).ok())
            .unwrap_or_else(|| {
                if blocks.iter().all(|(kind, _)| *kind == 0) {
                    BlockCompression::Store
                } else {
                    if blocks.iter().any(|(kind, _)| *kind != 2) {
                        notes.push(format!("The original {label} uses LZO or mixed codecs. Balanced Zlib is selected for the rebuild."));
                    } else {
                        notes.push(format!("The original {label} uses Zlib. Its compression level could not be recovered."));
                    }
                    BlockCompression::Zlib
                }
            })
    };
    let key_compression = preset("MDictRustKeyCompression", keys, "index");
    let compression = preset("MDictRustCompression", &records, "records");
    let mut size = |field: &str, blocks: &[(u8, u64)], default: usize, label: &str| {
        headers.remove(field).and_then(|value| value.parse::<usize>().ok()).filter(|size| *size <= 1024)
            .unwrap_or_else(|| {
                notes.push(format!("The {label} block target is estimated from the original archive."));
                blocks.iter().map(|(_, len)| len.div_ceil(1024).clamp(1, 1024) as usize).max().unwrap_or(default)
            })
    };
    let key_block_kib = size("MDictRustKeyBlockKiB", keys, 32, "index").max(1);
    let record_block_kib = size("MDictRustRecordBlockKiB", &records, 64, "record");
    for key in ["GeneratedByEngineVersion", "RequiredEngineVersion", "Encrypted", "Encoding",
        "Title", "Description", "RegisterBy", "RegCode"] {
        headers.remove(key);
    }
    Ok(ProjectSettings {
        schema: 1,
        format: format.into(),
        name: name.into(),
        options: ArchiveOptions {
            compression, key_compression: Some(key_compression), key_block_kib,
            record_block_kib, utf16, encrypt_index, headers,
        },
        notes,
    })
}

#[tauri::command]
pub async fn create_archive(request: CreateRequest) -> std::result::Result<PathBuf, String> {
    tauri::async_runtime::spawn_blocking(move || create(request).map_err(|error| error.to_string()))
        .await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn extract_archive(source: PathBuf, destination: PathBuf) -> std::result::Result<ArchiveProject, String> {
    tauri::async_runtime::spawn_blocking(move || {
        extract(&source, &destination).and_then(open_project).map_err(|error| error.to_string())
    })
        .await.map_err(|error| error.to_string())?
}

fn valid_component(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(suffix, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            })
        });
    !device && !name.is_empty() && !name.ends_with(['.', ' '])
        && !name.chars().any(|ch| ch.is_control() || "<>:\"/\\|?*".contains(ch))
}

fn relative_resource(key: &str) -> Result<PathBuf> {
    let key = key.strip_prefix('\\').or_else(|| key.strip_prefix('/')).unwrap_or(key);
    let mut path = PathBuf::new();
    for part in key.split(['/', '\\']) {
        if !valid_component(part) {
            return Err(format!("Invalid resource path: {key}").into());
        }
        path.push(part);
    }
    Ok(path)
}

fn extract(source: &Path, destination: &Path) -> Result<PathBuf> {
    let extension = source.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
    let mdd = match extension.as_str() {
        "mdx" => false,
        "mdd" => true,
        _ => return Err("Choose an .mdx or .mdd archive.".into()),
    };
    let stem = source.file_stem().and_then(|value| value.to_str()).filter(|stem| valid_component(stem))
        .ok_or("The archive filename cannot be used for extraction.")?;
    let archive = MdictFile::open(source, mdd)?;
    let out = destination.join(format!("{stem}-{extension}"));
    fs::create_dir(&out)?;
    let result = (|| -> Result<()> {
        if mdd {
            let resources = out.join("resources");
            fs::create_dir(&resources)?;
            extract_resources(&archive, &resources)?;
        } else {
            extract_entries(&archive, &out)?;
        }
        fs::write(out.join("title.txt"), archive.attribute("Title").unwrap_or(""))?;
        fs::write(out.join("about.html"), archive.attribute("Description").unwrap_or(""))?;
        extract_icon(&archive, source, stem, mdd, &out)?;
        let settings = inspect_settings(&archive, stem, &extension)?;
        serde_json::to_writer_pretty(File::create_new(out.join("project.json"))?, &settings)?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&out);
        return Err(error);
    }
    Ok(out)
}

fn extract_icon(archive: &MdictFile, source: &Path, stem: &str, mdd: bool, out: &Path) -> Result<()> {
    let save = |path: &Path, data: &[u8]| -> Result<()> {
        let extension = path.extension().and_then(|value| value.to_str()).ok_or("Invalid icon extension.")?;
        fs::write(out.join(format!("icon.{}", extension.to_ascii_lowercase())), data)?;
        Ok(())
    };
    if let Some(icon) = matching_icon(source) {
        return save(&icon, &fs::read(&icon)?);
    }
    let candidates = icon_candidates(archive, stem);
    let parent = source.parent().unwrap_or(Path::new("."));
    for candidate in &candidates {
        if let Ok(path) = relative_resource(candidate) {
            let path = parent.join(path);
            if let Ok(data) = fs::read(&path) {
                if !data.is_empty() {
                    return save(&path, &data);
                }
            }
        }
    }
    if mdd {
        if let Some((path, data)) = bundled_icon(archive, &candidates) {
            return save(Path::new(&path), &data);
        }
    } else {
        for path in find_resource_files(parent, stem) {
            if let Ok(resources) = MdictFile::open(&path, true) {
                if let Some((path, data)) = bundled_icon(&resources, &candidates) {
                    return save(Path::new(&path), &data);
                }
            }
        }
    }
    Ok(())
}

fn extract_resources(archive: &MdictFile, out: &Path) -> Result<()> {
    for (index, key) in archive.keys.iter().enumerate() {
        let path = out.join(relative_resource(&key.text)?);
        fs::create_dir_all(path.parent().ok_or("Invalid resource path.")?)?;
        File::create_new(path)?.write_all(&archive.record_bytes(index)?)?;
    }
    Ok(())
}

fn extract_entries(archive: &MdictFile, out: &Path) -> Result<()> {
    let mut text = BufWriter::new(File::create_new(out.join("entries.txt"))?);
    for (index, key) in archive.keys.iter().enumerate() {
        let record = archive.source_text(index)?;
        if key.text.contains(['\n', '\r']) || key.text.trim().is_empty()
            || key.text.trim() == "</>" || record.lines().any(|line| line.trim() == "</>")
        {
            return Err(format!("Entry {:?} cannot be represented in MDict source text.", key.text).into());
        }
        writeln!(text, "{}", key.text)?;
        text.write_all(record.as_bytes())?;
        if !record.is_empty() && !record.ends_with('\n') {
            writeln!(text)?;
        }
        writeln!(text, "</>")?;
    }
    text.flush()?;
    Ok(())
}

enum Payload {
    Text(Vec<u8>),
    File(PathBuf, u64),
}

impl Payload {
    fn len(&self) -> u64 {
        match self {
            Self::Text(data) => data.len() as u64,
            Self::File(_, len) => *len,
        }
    }

    fn append(&self, out: &mut Vec<u8>) -> Result<()> {
        match self {
            Self::Text(data) => out.extend_from_slice(data),
            Self::File(path, len) => {
                let read = File::open(path)?.take(len + 1).read_to_end(out)?;
                if read as u64 != *len {
                    return Err(format!("Resource changed while packing: {}", path.display()).into());
                }
            }
        }
        Ok(())
    }
}

fn read_entries(path: &Path, utf16: bool) -> Result<Vec<(String, Payload)>> {
    let mut entries = Vec::new();
    let mut word = String::new();
    let mut body = Vec::new();
    for (index, line) in BufReader::new(File::open(path)?).lines().enumerate() {
        let line = line?;
        let line = if index == 0 { line.trim_start_matches('\u{feff}') } else { &line };
        if line.trim() == "</>" {
            if word.is_empty() {
                return Err(format!("Line {} has an entry separator without a headword.", index + 1).into());
            }
            body.push(0);
            let mut record = std::mem::take(&mut body);
            if utf16 {
                record = std::str::from_utf8(&record)?.encode_utf16().flat_map(u16::to_le_bytes).collect();
            }
            if record.len() as u64 > MAX_RECORD_SIZE {
                return Err(format!("Entry {word:?} exceeds 256 MiB after encoding.").into());
            }
            entries.push((std::mem::take(&mut word), Payload::Text(record)));
        } else if word.is_empty() {
            word = line.trim().to_owned();
        } else {
            body.extend_from_slice(line.as_bytes());
            body.push(b'\n');
            if body.len() as u64 >= MAX_RECORD_SIZE {
                return Err(format!("Entry {word:?} exceeds 256 MiB.").into());
            }
        }
    }
    if !word.is_empty() {
        return Err(format!("Missing </> after entry {word:?}.").into());
    }
    Ok(entries)
}

fn read_resources(root: &Path, folder: &Path, entries: &mut Vec<(String, Payload)>) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            read_resources(root, &path, entries)?;
        } else if kind.is_file() {
            let relative = path.strip_prefix(root)?.to_str().ok_or("Resource filename is not Unicode.")?;
            let mut key = String::from("\\");
            for (index, component) in path.strip_prefix(root)?.iter().enumerate() {
                let component = component.to_str().ok_or("Resource filename is not Unicode.")?;
                if !valid_component(component) {
                    return Err(format!("Invalid resource path: {relative}").into());
                }
                if index > 0 { key.push('\\'); }
                key.push_str(component);
            }
            let len = entry.metadata()?.len();
            if len == 0 || len > MAX_RECORD_SIZE {
                return Err(format!("Resource {relative} must be between 1 byte and 256 MiB.").into());
            }
            entries.push((key, Payload::File(path, len)));
        } else {
            return Err(format!("Expected a regular file or directory at {}.", path.display()).into());
        }
    }
    Ok(())
}

fn create(request: CreateRequest) -> Result<PathBuf> {
    let mdd = match request.format.as_str() {
        "mdx" => false,
        "mdd" => true,
        _ => return Err("Choose MDX or MDD.".into()),
    };
    let name = request.name.trim();
    if !valid_component(name) {
        return Err("Enter a valid output name.".into());
    }
    let name_path = Path::new(name);
    let name = if name_path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(&request.format)) {
        name_path.file_stem().and_then(|value| value.to_str()).ok_or("Invalid output filename.")?
    } else {
        name
    };
    if !valid_component(name) {
        return Err("Enter a valid output name.".into());
    }
    let title = &request.title;
    let icon = if let Some(source) = request.icon {
        let extension = source.extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
        if !ICON_FORMATS.contains(&extension.as_str()) {
            return Err("Choose a supported icon image.".into());
        }
        Some((source, request.destination.join(format!("{name}.{extension}"))))
    } else {
        None
    };
    let options = request.options.unwrap_or_else(|| {
        if mdd { ArchiveOptions::default() } else {
            ArchiveOptions { compression: BlockCompression::Store, record_block_kib: 0, ..Default::default() }
        }
    });
    options.validate()?;
    let mut entries = if mdd {
        let mut entries = Vec::new();
        read_resources(&request.source, &request.source, &mut entries)?;
        entries
    } else {
        read_entries(&request.source, options.utf16)?
    };
    if entries.is_empty() {
        return Err("The source contains no entries or resource files.".into());
    }
    let case_sensitive = options.headers.get("KeyCaseSensitive")
        .is_some_and(|value| value.eq_ignore_ascii_case("yes"));
    if case_sensitive && !mdd {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
    } else {
        entries.sort_by_cached_key(|(key, _)| key.to_lowercase());
    }
    if mdd && entries.windows(2).any(|pair| pair[0].0.to_lowercase() == pair[1].0.to_lowercase()) {
        return Err("Resource filenames must be unique regardless of case.".into());
    }
    let path = request.destination.join(format!("{name}.{}", request.format));
    let mut file = BufWriter::new(File::create_new(&path)?);
    let result = write_archive(&mut file, &entries, mdd, title, &request.description, &options)
        .and_then(|()| Ok(file.flush()?));
    drop(file);
    let result = result.and_then(|()| {
        if let Some((source, dest)) = icon {
            if dest.is_file() && fs::read(&source)? == fs::read(&dest)? {
                return Ok(());
            }
            let mut input = File::open(source)?;
            let mut output = File::create_new(&dest)?;
            if let Err(error) = io::copy(&mut input, &mut output) {
                drop(output);
                let _ = fs::remove_file(dest);
                return Err(error.into());
            }
        }
        Ok(())
    });
    if let Err(error) = result {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

fn checksum(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn write_block(
    out: &mut impl Write, payload: &[u8], level: Option<flate2::Compression>,
) -> io::Result<u64> {
    let compressed;
    let (kind, data) = if let Some(level) = level {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), level);
        encoder.write_all(payload)?;
        compressed = encoder.finish()?;
        (2u32, compressed.as_slice())
    } else {
        (0, payload)
    };
    out.write_all(&kind.to_le_bytes())?;
    out.write_all(&checksum(payload).to_be_bytes())?;
    out.write_all(data)?;
    Ok(data.len() as u64 + 8)
}

// Group whole records or keys; items larger than the target get their own block.
fn blocks(sizes: impl Iterator<Item = u64>, target: u64) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let (mut start, mut end, mut used) = (0, 0, 0);
    for size in sizes {
        if start < end && used + size > target {
            ranges.push(start..end);
            start = end;
            used = 0;
        }
        used += size;
        end += 1;
    }
    if start < end {
        ranges.push(start..end);
    }
    ranges
}

fn xml(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn write_archive(
    out: &mut (impl Write + Seek), entries: &[(String, Payload)], mdd: bool, title: &str, description: &str, options: &ArchiveOptions,
) -> Result<()> {
    let tag = if mdd { "Library_Data" } else { "Dictionary" };
    let utf16 = mdd || options.utf16;
    let encoding = if utf16 { "UTF-16" } else { "UTF-8" };
    let format = if mdd { "" } else { "Html" };
    let mut headers = options.headers.clone();
    for (key, value) in [("Format", format), ("KeyCaseSensitive", "No"), ("StripKey", "No"), ("Compact", "No")] {
        headers.entry(key.into()).or_insert_with(|| value.into());
    }
    let archive_options = [("GeneratedByEngineVersion", "2.0".into()), ("RequiredEngineVersion", "2.0".into()),
        ("Encrypted", if options.encrypt_index { "2".into() } else { "0".into() }),
        ("Encoding", encoding.into()), ("Title", title.into()), ("Description", description.into()),
        ("MDictRustKeyBlockKiB", options.key_block_kib.to_string()),
        ("MDictRustRecordBlockKiB", options.record_block_kib.to_string()),
        ("MDictRustCompression", serde_json::to_value(options.compression)?.as_str().unwrap().into()),
        ("MDictRustKeyCompression", serde_json::to_value(options.key_compression.unwrap_or(options.compression))?.as_str().unwrap().into())];
    for (key, value) in archive_options {
        headers.insert(key.into(), value);
    }
    let mut header = format!("<{tag}");
    for (key, value) in headers {
        header.push_str(&format!(" {key}=\"{}\"", xml(&value)));
    }
    header.push_str("/>\r\n\0");
    let header: Vec<u8> = header.encode_utf16().flat_map(u16::to_le_bytes).collect();
    out.write_all(&u32::try_from(header.len())?.to_be_bytes())?;
    out.write_all(&header)?;
    out.write_all(&checksum(&header).to_le_bytes())?;

    let width = if utf16 { 2 } else { 1 };
    let terminator = &[0u8; 2][..width];
    let encoded = entries.iter().map(|(key, _)| {
        if key.contains('\0') { return Err("Headwords and resource paths cannot contain a NUL."); }
        let key = if utf16 { key.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>() }
            else { key.as_bytes().to_vec() };
        u16::try_from(key.len() / width).map_err(|_| "A headword or resource path is too long.")?;
        Ok(key)
    }).collect::<std::result::Result<Vec<_>, _>>()?;
    let key_ranges = blocks(
        encoded.iter().map(|key| (8 + key.len() + width) as u64),
        options.key_block_kib as u64 * 1024,
    );
    let level = options.compression.level();
    let mut offset = 0u64;
    let mut key_info = Vec::new();
    let mut key_blocks = Vec::new();
    for range in &key_ranges {
        let mut keys = Vec::new();
        for i in range.clone() {
            keys.extend_from_slice(&offset.to_be_bytes());
            keys.extend_from_slice(&encoded[i]);
            keys.extend_from_slice(terminator);
            offset += entries[i].1.len();
        }
        key_info.extend_from_slice(&(range.len() as u64).to_be_bytes());
        for key in [&encoded[range.start], &encoded[range.end - 1]] {
            key_info.extend_from_slice(&u16::try_from(key.len() / width)?.to_be_bytes());
            key_info.extend_from_slice(key);
            key_info.extend_from_slice(terminator);
        }
        let stored_size = write_block(&mut key_blocks, &keys, options.key_compression.unwrap_or(options.compression).level())?;
        key_info.extend_from_slice(&stored_size.to_be_bytes());
        key_info.extend_from_slice(&(keys.len() as u64).to_be_bytes());
    }
    // MDict 2.0 requires the key block directory itself to use zlib.
    let mut compressed_index = Vec::new();
    write_block(&mut compressed_index, &key_info, Some(flate2::Compression::default()))?;
    if options.encrypt_index {
        compressed_index = encrypt_key_info(&compressed_index);
    }
    let count = entries.len() as u64;
    let fields = [key_ranges.len() as u64, count, key_info.len() as u64,
        compressed_index.len() as u64, key_blocks.len() as u64];
    let preamble: Vec<u8> = fields.into_iter().flat_map(u64::to_be_bytes).collect();
    out.write_all(&preamble)?;
    out.write_all(&checksum(&preamble).to_be_bytes())?;
    out.write_all(&compressed_index)?;
    out.write_all(&key_blocks)?;

    let record_ranges = blocks(entries.iter().map(|(_, record)| record.len()), options.record_block_kib as u64 * 1024);
    let index_start = out.stream_position()?;
    let index_size = record_ranges.len() as u64 * 16;
    let records_start = index_start + 32 + index_size;
    out.seek(SeekFrom::Start(records_start))?;
    let mut sizes = Vec::with_capacity(record_ranges.len());
    let mut raw = Vec::new();
    for range in &record_ranges {
        raw.clear();
        for (_, record) in &entries[range.clone()] {
            record.append(&mut raw)?;
        }
        sizes.push((write_block(out, &raw, level)?, raw.len() as u64));
    }
    let end = out.stream_position()?;
    out.seek(SeekFrom::Start(index_start))?;
    for value in [sizes.len() as u64, count, index_size, end - records_start] {
        out.write_all(&value.to_be_bytes())?;
    }
    for (stored, original) in sizes {
        out.write_all(&stored.to_be_bytes())?;
        out.write_all(&original.to_be_bytes())?;
    }
    out.seek(SeekFrom::Start(end))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdd_block_options_change_archive_layout() {
        let root = std::env::temp_dir().join(format!("mdict-block-options-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let entries: Vec<_> = (0..240)
            .map(|i| (format!("\\resource-{i:03}.bin"), Payload::Text(vec![i as u8; 900])))
            .collect();
        let write = |compression, key_block_kib, record_block_kib| {
            let options = ArchiveOptions { compression, key_block_kib, record_block_kib, ..Default::default() };
            let mut output = io::Cursor::new(Vec::new());
            write_archive(&mut output, &entries, true, "Sample", "", &options).unwrap();
            output.into_inner()
        };
        let stored = write(BlockCompression::Store, 4, 4);
        let compressed = write(BlockCompression::ZlibBest, 32, 64);
        let counts = |data: &[u8]| {
            let header = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
            let at = |offset: usize| u64::from_be_bytes(data[offset..offset + 8].try_into().unwrap());
            let keys_start = header + 8;
            let records_start = keys_start + 44 + (at(keys_start + 24) + at(keys_start + 32)) as usize;
            (at(keys_start), at(records_start))
        };
        let (small_keys, small_records) = counts(&stored);
        let (large_keys, large_records) = counts(&compressed);
        assert!(small_keys > large_keys && small_records > large_records);
        assert!(compressed.len() < stored.len());
        for (name, bytes) in [("stored", stored), ("compressed", compressed)] {
            let path = root.join(format!("{name}.mdd"));
            fs::write(&path, bytes).unwrap();
            let archive = MdictFile::open(&path, true).unwrap();
            assert_eq!(archive.keys.len(), entries.len());
            assert_eq!(archive.record_bytes(239).unwrap(), vec![239; 900]);
        }
        assert!(ArchiveOptions { key_block_kib: 0, ..ArchiveOptions::default() }.validate().is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn creates_and_extracts_mdx_and_mdd() {
        let root = std::env::temp_dir().join(format!("mdict-archive-tools-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let text = root.join("source.txt");
        let icon = root.join("source.svg");
        let resources = root.join("resources");
        fs::create_dir_all(resources.join("images")).unwrap();
        fs::write(&text, "\u{feff}zebra\n<b>Last</b>\n</>\nÄpfel\nOne\nTwo\n</>\n").unwrap();
        fs::write(&icon, "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        fs::write(resources.join("images/fruit.bin"), [0, 1, 255]).unwrap();
        fs::write(resources.join("images/Cover.JPG"), b"bundled cover").unwrap();

        let request = |format: &str, source: &Path, icon: Option<PathBuf>| CreateRequest {
            source: source.into(), destination: root.clone(), format: format.into(),
            name: "Example".into(), title: "Example & friends".into(),
            description: "<p>An \"example\"</p>".into(), icon, options: None,
        };
        let mut original = request("mdx", &text, Some(icon));
        original.options = Some(ArchiveOptions {
            compression: BlockCompression::ZlibBest,
            key_compression: Some(BlockCompression::Store),
            key_block_kib: 8,
            record_block_kib: 12,
            utf16: true,
            encrypt_index: true,
            headers: BTreeMap::from([("Left2Right".into(), "No".into())]),
        });
        let mdx = create(original).unwrap();
        let mdd = create(request("mdd", &resources, None)).unwrap();
        assert!(create(request("mdx", &text, None)).is_err());

        let archive = MdictFile::open(&mdx, false).unwrap();
        assert_eq!(archive.attribute("Title"), Some("Example & friends"));
        assert_eq!(archive.attribute("Description"), Some("<p>An \"example\"</p>"));
        assert_eq!(archive.keys.len(), 2);
        assert_eq!(archive.keys[0].text, "zebra");
        assert_eq!(archive.record_text(1).unwrap(), "One\nTwo");

        let extracted = extract(&mdx, &root).unwrap();
        assert!(extracted.join("icon.svg").is_file());
        assert!(fs::read_to_string(extracted.join("entries.txt")).unwrap().contains("Äpfel\nOne\nTwo\n</>"));
        assert!(extract(&mdx, &root).is_err());
        fs::write(extracted.join("title.txt"), "Edited title").unwrap();
        fs::write(extracted.join("about.html"), "<p>Edited About</p>").unwrap();
        fs::write(extracted.join("entries.txt"), "你好\nEdited entry\n</>\n").unwrap();
        let project = open_project(extracted).unwrap();
        assert!(project.settings.notes.is_empty());
        let options = project.settings.options;
        assert!(options.utf16 && options.encrypt_index);
        assert!(options.compression == BlockCompression::ZlibBest);
        assert!(options.key_compression == Some(BlockCompression::Store));
        assert_eq!((options.key_block_kib, options.record_block_kib), (8, 12));
        let mut rebuild = request("mdx", &project.source, project.icon);
        rebuild.name = "Rebuilt".into();
        rebuild.title = project.title;
        rebuild.description = project.description;
        rebuild.options = Some(options);
        let rebuilt = MdictFile::open(&create(rebuild).unwrap(), false).unwrap();
        assert_eq!(rebuilt.attribute("Title"), Some("Edited title"));
        assert_eq!(rebuilt.attribute("Description"), Some("<p>Edited About</p>"));
        assert_eq!(rebuilt.attribute("Encrypted"), Some("2"));
        assert_eq!(rebuilt.attribute("Left2Right"), Some("No"));
        assert_eq!(rebuilt.keys[0].text, "你好");
        assert_eq!(rebuilt.record_text(0).unwrap(), "Edited entry");
        fs::remove_file(root.join("Example.svg")).unwrap();
        let second_export = root.join("without-sidecar");
        fs::create_dir(&second_export).unwrap();
        let embedded = open_project(extract(&mdx, &second_export).unwrap()).unwrap();
        assert_eq!(fs::read(embedded.icon.unwrap()).unwrap(), b"bundled cover");
        let extracted = extract(&mdd, &root).unwrap();
        assert_eq!(fs::read(extracted.join("resources/images/fruit.bin")).unwrap(), [0, 1, 255]);
        let project = open_project(extracted).unwrap();
        assert_eq!(project.settings.format, "mdd");
        assert_eq!(fs::read(project.icon.as_ref().unwrap()).unwrap(), b"bundled cover");
        let mut rebuild = request("mdd", &project.source, project.icon);
        rebuild.name = "Rebuilt".into();
        rebuild.options = Some(project.settings.options);
        let rebuilt = MdictFile::open(&create(rebuild).unwrap(), true).unwrap();
        assert_eq!(rebuilt.record_bytes(1).unwrap(), [0, 1, 255]);

        for key in ["/../outside", "\\\\share\\file", "/C:/file", "nested/../file", "NUL.txt", "name."] {
            assert!(relative_resource(key).is_err(), "{key}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
