use crate::library::{bundled_icon, find_resource_files, icon_candidates, matching_icon, ICON_FORMATS};
use crate::mdict::{encrypt_key_info, MdictFile, MAX_RECORD_SIZE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[tauri::command]
pub async fn pick_archive_path(app: AppHandle, kind: String) -> std::result::Result<Option<PathBuf>, String> {
    let dialog = app.dialog().file();
    let path = match kind.as_str() {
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
    /// Entries or resources left out of an extraction because they could not be read.
    damaged: usize,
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
        damaged: 0,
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
    tauri::async_runtime::spawn_blocking(move || -> std::result::Result<ArchiveProject, String> {
        let (directory, damaged) = extract(&source, &destination).map_err(|error| error.to_string())?;
        open_project(directory).map(|project| ArchiveProject { damaged, ..project }).map_err(|error| error.to_string())
    })
        .await.map_err(|error| error.to_string())?
}

/// Starts a resource project for files that another tool adds, such as downloaded sounds.
/// Resources are stored uncompressed: sound files do not get smaller.
pub(crate) fn new_resource_project(
    directory: &Path, name: &str, title: &str, description: &str, headers: BTreeMap<String, String>, notes: Vec<String>,
) -> Result<()> {
    fs::create_dir_all(directory.join("resources"))?;
    fs::write(directory.join("title.txt"), title)?;
    fs::write(directory.join("about.html"), description)?;
    let settings = ProjectSettings {
        schema: 1,
        format: "mdd".into(),
        name: name.into(),
        options: ArchiveOptions { compression: BlockCompression::Store, headers, ..Default::default() },
        notes,
    };
    serde_json::to_writer_pretty(File::create(directory.join("project.json"))?, &settings)?;
    Ok(())
}

/// Builds a project made by the tools into `destination`, in place of the archive an earlier
/// build left there.
pub(crate) fn build_project(directory: &Path, destination: &Path) -> Result<PathBuf> {
    let project = open_project(directory.to_path_buf())?;
    // The name comes from project.json, which may have been edited by hand.
    if !valid_component(&project.settings.name) {
        return Err("The project's name cannot be used as a file name.".into());
    }
    // The earlier archive is set aside, and put back if this build fails.
    let earlier = destination.join(format!("{}.{}", project.settings.name, project.settings.format));
    let aside = destination.join(format!("{}.{}.earlier", project.settings.name, project.settings.format));
    let _ = fs::remove_file(&aside);
    let set_aside = fs::rename(&earlier, &aside).is_ok();
    let built = create(CreateRequest {
        source: project.source,
        destination: destination.to_path_buf(),
        format: project.settings.format,
        name: project.settings.name,
        title: project.title,
        description: project.description,
        icon: None,
        options: Some(project.settings.options),
    });
    if set_aside {
        if built.is_ok() {
            let _ = fs::remove_file(&aside);
        } else {
            let _ = fs::remove_file(&earlier);
            let _ = fs::rename(&aside, &earlier);
        }
    }
    built
}

pub(crate) fn valid_component(name: &str) -> bool {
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

/// Extracts an archive into a project folder. Entries or resources in damaged blocks are left
/// out and listed in `damaged.txt`, so building the project repairs the dictionary without
/// them; the number left out is returned with the folder.
pub(crate) fn extract(source: &Path, destination: &Path) -> Result<(PathBuf, usize)> {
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
    let result = (|| -> Result<usize> {
        let (damaged, duplicates) = if mdd {
            let resources = out.join("resources");
            fs::create_dir(&resources)?;
            extract_resources(&archive, &resources)?
        } else {
            (extract_entries(&archive, &out)?, Vec::new())
        };
        if !damaged.is_empty() && damaged.len() + duplicates.len() == archive.keys.len() {
            return Err("None of the entries could be read. The file is too damaged to repair.".into());
        }
        fs::write(out.join("title.txt"), archive.attribute("Title").unwrap_or(""))?;
        fs::write(out.join("about.html"), archive.attribute("Description").unwrap_or(""))?;
        extract_icon(&archive, source, stem, mdd, &out)?;
        let mut settings = inspect_settings(&archive, stem, &extension)?;
        // Resources named like an earlier one apart from case are never used (the viewer reads
        // the first), so leaving them out loses nothing; they are only listed.
        if !duplicates.is_empty() {
            let mut list = String::from(
                "These resources have the same name as an earlier one apart from case. Only the first is used, so these were left out:\n\n",
            );
            for name in &duplicates {
                list.push_str(&format!("{name}\n"));
            }
            fs::write(out.join("duplicates.txt"), list)?;
            settings.notes.push(format!(
                "{} {} the same name as an earlier one apart from case and {} left out; see duplicates.txt.",
                duplicates.len(),
                if duplicates.len() == 1 { "resource has" } else { "resources have" },
                if duplicates.len() == 1 { "was" } else { "were" },
            ));
        }
        if !damaged.is_empty() {
            let mut list = String::from("These could not be read from the damaged file and were left out:\n\n");
            for (name, error) in &damaged {
                list.push_str(&format!("{name}\t{error}\n"));
            }
            fs::write(out.join("damaged.txt"), list)?;
            settings.notes.insert(0, format!(
                "{} {} could not be read from the damaged file and {} left out; see damaged.txt. \
                 Building the archive gives a working dictionary without {}.",
                damaged.len(),
                if mdd { if damaged.len() == 1 { "resource" } else { "resources" } }
                else if damaged.len() == 1 { "entry" } else { "entries" },
                if damaged.len() == 1 { "was" } else { "were" },
                if damaged.len() == 1 { "it" } else { "them" },
            ));
        }
        serde_json::to_writer_pretty(File::create_new(out.join("project.json"))?, &settings)?;
        Ok(damaged.len())
    })();
    match result {
        Ok(damaged) => Ok((out, damaged)),
        Err(error) => {
            let _ = fs::remove_dir_all(&out);
            Err(error)
        }
    }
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

/// The resources that could not be read or written, with the reason, are returned instead of
/// stopping, and apart from them those named like an earlier one apart from case.
fn extract_resources(archive: &MdictFile, out: &Path) -> Result<(Vec<(String, String)>, Vec<String>)> {
    let mut damaged = Vec::new();
    let mut duplicates = Vec::new();
    // A name that cannot be a file is listed instead of stopping the extraction; one that
    // another resource already has apart from case is left out (the viewer uses the first).
    let mut names = std::collections::HashSet::new();
    for (index, key) in archive.keys.iter().enumerate() {
        let path = match relative_resource(&key.text) {
            Ok(path) => out.join(path),
            Err(error) => {
                damaged.push((key.text.clone(), error.to_string()));
                continue;
            }
        };
        if !names.insert(key.text.trim_start_matches(['\\', '/']).replace('/', "\\").to_lowercase()) {
            duplicates.push(key.text.clone());
            continue;
        }
        let data = match archive.record_bytes(index) {
            Ok(data) => data,
            Err(error) => {
                damaged.push((key.text.clone(), error));
                continue;
            }
        };
        // A name the file system cannot hold beside the others, such as `a` next to `a\b.png`,
        // or two names it treats as one, is listed too.
        let written = path.parent().ok_or_else(|| std::io::Error::other("Invalid resource path."))
            .and_then(fs::create_dir_all)
            .and_then(|()| File::create_new(&path)?.write_all(&data));
        if let Err(error) = written {
            damaged.push((key.text.clone(), error.to_string()));
        }
    }
    Ok((damaged, duplicates))
}

/// The entries that could not be read, with the reason, are returned instead of stopping.
fn extract_entries(archive: &MdictFile, out: &Path) -> Result<Vec<(String, String)>> {
    let mut text = BufWriter::new(File::create_new(out.join("entries.txt"))?);
    let mut damaged = Vec::new();
    for (index, key) in archive.keys.iter().enumerate() {
        let record = match archive.source_text(index) {
            Ok(record) => record,
            Err(error) => {
                damaged.push((key.text.clone(), error));
                continue;
            }
        };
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
    Ok(damaged)
}

enum Payload {
    #[cfg(test)]
    Text(Vec<u8>),
    File(PathBuf, u64),
    Entry(SourceSpan),
}

/// Where one entry's definition is in the source text. It is read again when the archive is
/// written, so a large `entries.txt` is not held in memory.
struct SourceSpan {
    source: Arc<Mutex<File>>,
    offset: u64,
    /// Bytes in the file, line endings included.
    raw_len: u64,
    /// Bytes in the archive: lines ending in "\n", a closing NUL, and UTF-16 if chosen.
    len: u64,
    utf16: bool,
}

impl Payload {
    fn len(&self) -> u64 {
        match self {
            #[cfg(test)]
            Self::Text(data) => data.len() as u64,
            Self::File(_, len) => *len,
            Self::Entry(span) => span.len,
        }
    }

    fn append(&self, out: &mut Vec<u8>) -> Result<()> {
        match self {
            #[cfg(test)]
            Self::Text(data) => out.extend_from_slice(data),
            Self::File(path, len) => {
                let read = File::open(path)?.take(len + 1).read_to_end(out)?;
                if read as u64 != *len {
                    return Err(format!("Resource changed while packing: {}", path.display()).into());
                }
            }
            Self::Entry(span) => {
                let mut raw = Vec::new();
                {
                    let mut source = span.source.lock().unwrap_or_else(|e| e.into_inner());
                    source.seek(SeekFrom::Start(span.offset))?;
                    (&mut *source).take(span.raw_len).read_to_end(&mut raw)?;
                }
                let start = out.len();
                // As read line by line: each line ends in "\n", whether the file used "\r\n".
                let text = std::str::from_utf8(&raw).map_err(|_| "The source text changed while building.")?;
                let text = text.replace("\r\n", "\n");
                if span.utf16 {
                    out.extend(text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
                } else {
                    out.extend_from_slice(text.as_bytes());
                    out.push(0);
                }
                if (out.len() - start) as u64 != span.len {
                    return Err("The source text changed while building.".into());
                }
            }
        }
        Ok(())
    }
}

/// Reads the headwords of a source text and where each definition is, without keeping the
/// definitions. Each entry is a headword line, its definition lines, and a line with `</>`.
fn read_entries(path: &Path, utf16: bool) -> Result<Vec<(String, Payload)>> {
    let source = Arc::new(Mutex::new(File::open(path)?));
    let mut reader = BufReader::new(File::open(path)?);
    let mut entries = Vec::new();
    let mut word = String::new();
    let mut line = Vec::new();
    let (mut offset, mut body_start, mut len, mut number) = (0u64, 0u64, 0u64, 0usize);
    loop {
        line.clear();
        let read = reader.read_until(b'\n', &mut line)?;
        if read == 0 {
            break;
        }
        let line_start = offset;
        offset += read as u64;
        number += 1;
        let mut bytes: &[u8] = &line;
        if let Some(rest) = bytes.strip_suffix(b"\n") {
            bytes = rest.strip_suffix(b"\r").unwrap_or(rest);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| format!("Line {number} is not valid UTF-8."))?;
        let text = if number == 1 { text.trim_start_matches('\u{feff}') } else { text };
        if text.trim() == "</>" {
            if word.is_empty() {
                return Err(format!("Line {number} has an entry separator without a headword.").into());
            }
            // The closing NUL.
            let len = len + if utf16 { 2 } else { 1 };
            if len > MAX_RECORD_SIZE {
                return Err(format!("Entry {word:?} exceeds 256 MiB{}.", if utf16 { " after encoding" } else { "" }).into());
            }
            let span = SourceSpan { source: source.clone(), offset: body_start, raw_len: line_start - body_start, len, utf16 };
            entries.push((std::mem::take(&mut word), Payload::Entry(span)));
        } else if word.is_empty() {
            word = text.trim().to_owned();
            body_start = offset;
            len = 0;
        } else {
            len += if utf16 { (text.encode_utf16().count() as u64 + 1) * 2 } else { text.len() as u64 + 1 };
            if len >= MAX_RECORD_SIZE {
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
            // Empty resources exist in real dictionaries and are kept.
            if len > MAX_RECORD_SIZE {
                return Err(format!("Resource {relative} must be at most 256 MiB.").into());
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
    // A different file already named like the icon is found now, not after a long build.
    if let Some((source, dest)) = &icon {
        if dest.exists() && fs::read(source)? != fs::read(dest)? {
            return Err(format!("{} already exists. Choose another output name, or move that file.", dest.display()).into());
        }
    }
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

/// The Adler-32 checksum MDict files use.
fn checksum(bytes: &[u8]) -> u32 {
    adler2::adler32_slice(bytes)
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
    fn repairs_a_dictionary_with_a_damaged_block() {
        let root = std::env::temp_dir().join(format!("mdict-repair-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        // Varied text, so that the records do not all fit in one compressed block.
        let mut source = String::new();
        for i in 0..40 {
            source.push_str(&format!("word{i:02}\n<p>"));
            for j in 0..60 {
                source.push_str(&format!("{} ", (i * 7919 + j * 104_729) % 100_003));
            }
            source.push_str("</p>\n</>\n");
        }
        let text = root.join("source.txt");
        fs::write(&text, source).unwrap();
        let mdx = create(CreateRequest {
            source: text, destination: root.clone(), format: "mdx".into(), name: "Damaged".into(),
            title: "Damaged".into(), description: String::new(), icon: None,
            options: Some(ArchiveOptions {
                compression: BlockCompression::ZlibBest, record_block_kib: 1, ..Default::default()
            }),
        }).unwrap();
        // The last record block ends the file; spoil its compressed data.
        let mut bytes = fs::read(&mdx).unwrap();
        let end = bytes.len();
        for byte in &mut bytes[end - 40..end - 4] {
            *byte ^= 0x5a;
        }
        fs::write(&mdx, bytes).unwrap();

        let (project, damaged) = extract(&mdx, &root).unwrap();
        assert!(damaged > 0 && damaged < 40, "{damaged}");
        let report = fs::read_to_string(project.join("damaged.txt")).unwrap();
        assert!(report.contains("word39"));
        let entries = fs::read_to_string(project.join("entries.txt")).unwrap();
        assert!(entries.contains("word00") && !entries.contains("word39"));
        let project = open_project(project).unwrap();
        assert!(project.settings.notes[0].contains("damaged.txt"));
        let repaired = create(CreateRequest {
            source: project.source, destination: root.clone(), format: "mdx".into(), name: "Repaired".into(),
            title: project.title, description: project.description, icon: None,
            options: Some(project.settings.options),
        }).unwrap();
        let repaired = MdictFile::open(&repaired, false).unwrap();
        assert_eq!(repaired.keys.len(), 40 - damaged);
        assert!((0..repaired.keys.len()).all(|i| repaired.record_text(i).is_ok()));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_entries_from_the_source_when_writing() {
        let path = std::env::temp_dir().join(format!("mdict-entries-{}.txt", std::process::id()));
        fs::write(&path, "\u{feff}one\r\n<p>First\r</p>\r\nline two\r\n</>\r\n\r\ntwo\n\n</>").unwrap();
        for utf16 in [false, true] {
            let entries = read_entries(&path, utf16).unwrap();
            let words: Vec<_> = entries.iter().map(|(word, _)| word.as_str()).collect();
            assert_eq!(words, ["one", "two"]);
            for ((_, payload), text) in entries.iter().zip(["<p>First\r</p>\nline two\n\0", "\n\0"]) {
                let expected: Vec<u8> = if utf16 {
                    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
                } else {
                    text.as_bytes().to_vec()
                };
                let mut out = Vec::new();
                payload.append(&mut out).unwrap();
                assert_eq!(out, expected);
                assert_eq!(payload.len(), expected.len() as u64);
            }
        }
        fs::write(&path, "one\nbody\n").unwrap();
        assert!(read_entries(&path, false).is_err());
        fs::remove_file(&path).ok();
    }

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

        let extracted = extract(&mdx, &root).unwrap().0;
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
        let embedded = open_project(extract(&mdx, &second_export).unwrap().0).unwrap();
        assert_eq!(fs::read(embedded.icon.unwrap()).unwrap(), b"bundled cover");
        let extracted = extract(&mdd, &root).unwrap().0;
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
