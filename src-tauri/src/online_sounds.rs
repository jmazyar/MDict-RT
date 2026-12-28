//! Pronunciations that a dictionary plays from a website. They are found in the entries,
//! downloaded once into a resource project, and packed into an extra numbered `.mdd` beside
//! the dictionary. The entry page then plays the local copy instead (see entry-frame.html,
//! which asks for `online/<server>/<path>`). The viewer itself never goes online.
//!
//! Addresses written in the entries are read directly. Sound buttons whose script builds the
//! address are found by running the dictionary's own scripts, at download time, in a page
//! that cannot connect anywhere (`sound-finder.js`): each button's code is run there, and the
//! address the script asks for is recorded. Nothing about any dictionary or website is built
//! into the app or kept afterwards.
//!
//! The same scan reports the entries' other web addresses (pages, pictures, styles, scripts),
//! which do nothing offline, so Dictionary Tools can suggest how to fix them.

use crate::archive_tools::{build_project, extract, new_resource_project, valid_component};
use crate::library::find_resource_files;
use crate::mdict::MdictFile;
use crate::protocol::percent_decode;
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;

/// The header that marks an `.mdd` made here, so a new download replaces the same file.
const MARKER: &str = "MDictRTOnlineSounds";
/// Requests at a time: quick enough, and polite to the server.
const PARALLEL: usize = 4;
/// After this many failures in a row the server is taken to be down, and the download stops.
const FAILURE_LIMIT: usize = 25;
const MAX_SOUND_SIZE: usize = 16 << 20;
const MAX_SCRIPT_SIZE: u64 = 4 << 20;
const AUDIO: &[&str] = &["mp3", "wav", "ogg", "oga", "m4a", "aac", "spx"];
/// The most kinds of other web addresses reported, those in the most entries first.
const MAX_LINKS: usize = 30;

/// The client for Dictionary Tools downloads.
fn http_client() -> Result<reqwest::Client, String> {
    // Linux and other Unix desktops use rustls with ring (see Cargo.toml); installing it again
    // later does nothing.
    #[cfg(all(unix, not(target_os = "macos")))]
    // Deprecated only because ring has no post-quantum key exchange; aws-lc-rs would add a
    // heavy C build, which downloading files does not need.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .user_agent(concat!("MDict-RT/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|error| error.to_string())
}

static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
struct Sound {
    /// Server and path, as the entry page asks for it under `online/`.
    key: String,
    /// Addresses to try in order, when one does not have the sound.
    urls: Vec<String>,
}

impl Sound {
    /// Where the sound is kept under `online/` in the sounds `.mdd`: at its key, where
    /// MDict-RT's entry page looks for an online sound; or, when the server's name cannot be
    /// a folder on every system (such as "aux.example.org" or "example.com."), under
    /// `_<server>`, which a server name never starts with. The changed copy of the dictionary
    /// links to that file (`changed_copy`).
    fn file(&self) -> String {
        let (server, path) = self.key.split_once('/').unwrap_or((&self.key, ""));
        if valid_component(server) {
            self.key.clone()
        } else {
            format!("_{}/{path}", server.trim_end_matches('.'))
        }
    }
}

fn literal_urls() -> &'static Regex {
    static URL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    URL.get_or_init(|| {
        Regex::new(r#"(?i)\bhttps?://([a-z0-9][a-z0-9.-]*)(?::\d+)?(/[^\s"'<>()\\?#]*)"#).unwrap()
    })
}

/// An address written in an entry, such as `<a href="sound://http://…/word.mp3">`.
fn literal(url: &str, host: &str, path: &str) -> Option<Sound> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    if !AUDIO.contains(&extension.as_str()) {
        return None;
    }
    let path = percent_decode(path);
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() || !parts.iter().all(|part| valid_component(part) && *part != "..") {
        return None;
    }
    Some(Sound { key: format!("{}/{}", host.to_ascii_lowercase(), parts.join("/")), urls: vec![url.into()] })
}

/// What an address in an entry is for, from the tag and attribute around it.
fn link_kind(before: &str) -> &'static str {
    let mut start = before.len().saturating_sub(300);
    while !before.is_char_boundary(start) {
        start -= 1;
    }
    let before = &before[start..];
    if before.trim_end_matches(['"', '\'', ' ']).to_ascii_lowercase().ends_with("url(") {
        return "file";
    }
    static ATTRIBUTE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let attribute = ATTRIBUTE.get_or_init(|| {
        Regex::new(r#"(?i)<([a-z][a-z0-9]*)\b[^<>]*?\s([a-z-]+)\s*=\s*["']?(?:sound://)?$"#).unwrap()
    });
    let Some(found) = attribute.captures(before) else { return "text" };
    match (found[1].to_ascii_lowercase().as_str(), found[2].to_ascii_lowercase().as_str()) {
        ("img" | "image" | "picture" | "input", "src" | "href" | "srcset") => "picture",
        ("link", "href") => "style",
        ("script", "src") => "script",
        ("a" | "area", "href") => "page",
        (_, "src" | "data") => "file",
        _ => "text",
    }
}

#[derive(Serialize)]
pub struct Link {
    /// page, picture, style, script or file (used by a style or an embedded object).
    kind: &'static str,
    server: String,
    /// How many entries have it, and one of them.
    entries: usize,
    example: String,
}

/// The dictionary's own scripts, in order: those its entries load (`<script src="x.js">`),
/// beside it or in its `.mdd` files. Without any, the `.js` files in its `.mdd` files. Other
/// scripts in the folder may belong to other dictionaries, so they are left out.
fn scripts(source: &Path, names: &[String]) -> Vec<String> {
    let dir = source.parent().unwrap_or(Path::new("."));
    let stem = source.file_stem().and_then(|stem| stem.to_str()).unwrap_or("");
    let resources: Vec<MdictFile> = find_resource_files(dir, stem).iter()
        .filter_map(|path| MdictFile::open(path, true).ok())
        .filter(|file| file.attribute(MARKER).is_none())
        .collect();
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    let mut found = Vec::new();
    for name in names {
        let relative = Path::new(name);
        let beside = dir.join(relative);
        if relative.components().all(|part| matches!(part, std::path::Component::Normal(_)))
            && fs::metadata(&beside).is_ok_and(|data| data.is_file() && data.len() <= MAX_SCRIPT_SIZE)
        {
            if let Ok(bytes) = fs::read(&beside) {
                found.push(text(bytes));
                continue;
            }
        }
        let key = format!("\\{}", name.replace('/', "\\"));
        if let Some(bytes) = resources.iter().find_map(|file| {
            let index = file.keys.iter().position(|entry| entry.text.eq_ignore_ascii_case(&key))?;
            file.record_bytes(index).ok()
        }) {
            found.push(text(bytes));
        }
    }
    if names.is_empty() {
        for file in &resources {
            for (index, key) in file.keys.iter().enumerate() {
                if key.text.to_ascii_lowercase().ends_with(".js") {
                    if let Ok(bytes) = file.record_bytes(index) {
                        found.push(text(bytes));
                    }
                }
            }
        }
    }
    found
}

/// The scripts a page loads: `<script src="x.js">`.
fn script_names() -> &'static Regex {
    static NAME: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    NAME.get_or_init(|| Regex::new(r#"(?i)<script(?-u:\b)[^>]*?(?-u:\b)src\s*=\s*["']?([^"'\s>?#]+)"#).unwrap())
}

/// The start tags in an entry, such as `<img class="x" onclick="…">`.
fn start_tags() -> &'static Regex {
    static TAG: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    TAG.get_or_init(|| Regex::new(r#"(?i)<[a-z][a-z0-9-]*\s(?:[^<>"']|"[^"]*"|'[^']*')*>"#).unwrap())
}

/// Event handler code in an entry that passes its element to a script, such as
/// `onclick="sounds.play(this, 'hello')"`: a sound button.
fn handlers() -> &'static Regex {
    static HANDLER: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    HANDLER.get_or_init(|| {
        Regex::new(r#"(?i)\son[a-z]+\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap()
    })
}

fn decode_attribute(value: &str) -> String {
    value.replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'")
        .replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// The servers a dictionary's scripts name, such as `http://sounds.example.com/`.
fn script_servers(scripts: &[String]) -> Vec<String> {
    let servers: BTreeSet<String> = scripts.iter()
        .flat_map(|script| literal_urls().captures_iter(script).map(|found| found[1].to_ascii_lowercase()))
        .collect();
    servers.into_iter().collect()
}

struct Found {
    /// The online sounds written in the entries, each once.
    sounds: Vec<Sound>,
    links: Vec<Link>,
    /// The start tags of the sound buttons whose script may build an address, each once.
    buttons: Vec<String>,
    /// The servers the dictionary's scripts name.
    servers: Vec<String>,
    /// The dictionary's scripts, for the sound finder.
    scripts: Vec<String>,
}

/// A sound button: a start tag with handler code that passes the element to a script.
fn is_button(tag: &str) -> bool {
    tag.len() <= 2000 && handlers().captures_iter(tag).any(|found| {
        let code = decode_attribute(found.get(1).or(found.get(2)).map_or("", |code| code.as_str()));
        code.contains("this") && code.contains('(')
    })
}

fn find(source: &Path) -> Result<Found, String> {
    let archive = MdictFile::open(source, false)?;
    let mut buttons = BTreeSet::new();
    let mut names: Vec<String> = Vec::new();
    let mut note_scripts = |text: &str| {
        for found in script_names().captures_iter(text) {
            let name = found[1].trim_start_matches(['/', '\\']).trim_start_matches("./").to_string();
            if !name.contains("://") && !names.contains(&name) {
                names.push(name);
            }
        }
    };
    // Header text the entries can use, which may load the scripts.
    note_scripts(archive.attribute("StyleSheet").unwrap_or(""));
    let mut sounds = BTreeMap::new();
    let mut links: BTreeMap<(&'static str, String), (usize, String)> = BTreeMap::new();
    let mut read = std::collections::HashSet::new();
    for (index, key) in archive.keys.iter().enumerate() {
        // Keys that share a definition are read once.
        if !read.insert(key.offset) {
            continue;
        }
        let Ok(text) = archive.record_text(index) else { continue };
        if text.contains("://") {
            let mut seen = BTreeSet::new();
            for found in literal_urls().captures_iter(&text) {
                if let Some(sound) = literal(&found[0], &found[1], &found[2]) {
                    sounds.entry(sound.key.to_lowercase()).or_insert(sound);
                    continue;
                }
                let kind = link_kind(&text[..found.get(0).unwrap().start()]);
                if kind != "text" && seen.insert((kind, found[1].to_ascii_lowercase())) {
                    let link = links.entry((kind, found[1].to_ascii_lowercase()))
                        .or_insert_with(|| (0, key.text.clone()));
                    link.0 += 1;
                }
            }
        }
        if text.contains("<script") || text.contains("<SCRIPT") {
            note_scripts(&text);
        }
        if text.contains("this") {
            buttons.extend(start_tags().find_iter(&text).map(|tag| tag.as_str()).filter(|tag| is_button(tag)).map(str::to_string));
        }
    }
    let scripts = scripts(source, &names);
    let servers = script_servers(&scripts);
    // Buttons only matter when the scripts name a website to build an address with.
    if servers.is_empty() {
        buttons.clear();
    }
    let mut links: Vec<Link> = links.into_iter()
        .map(|((kind, server), (entries, example))| Link { kind, server, entries, example })
        .collect();
    links.sort_by(|a, b| b.entries.cmp(&a.entries));
    links.truncate(MAX_LINKS);
    Ok(Found { sounds: sounds.into_values().collect(), links, buttons: buttons.into_iter().collect(), servers, scripts })
}

/// A sound at an address the dictionary's script asked for. An `http` address is tried
/// over `https` first.
fn script_sound(url: &str) -> Option<Sound> {
    let found = literal_urls().captures(url).filter(|found| found.get(0).unwrap().start() == 0)?;
    let mut sound = literal(&found[0], &found[1], &found[2])?;
    if let Some(rest) = found[0].strip_prefix("http://") {
        sound.urls.insert(0, format!("https://{rest}"));
    }
    Some(sound)
}

/// The page that finds the addresses of sound buttons: the dictionary's scripts as data, then
/// the finder, which runs them. Made when a download starts, and served once (`sound_finder_page`).
static FINDER: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// The sounds written in the entries of the dictionary being downloaded, found while preparing
/// the finder, so the download does not read every entry again.
static PREPARED: Mutex<Option<(PathBuf, Vec<Sound>)>> = Mutex::new(None);

/// The finder's policy: it runs the scripts but blocks every connection, so finding the
/// addresses does not go online.
const FINDER_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; base-uri 'none'; form-action 'none'";

fn finder_page(scripts: &[String]) -> Vec<u8> {
    // As JSON with every `<` escaped, a script cannot end its element or change how the page reads.
    let data = serde_json::to_string(scripts).unwrap_or_else(|_| "[]".into()).replace('<', "\\u003c");
    format!(
        "<!DOCTYPE html><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{FINDER_POLICY}\">\
         <body><script type=\"application/json\" id=\"dictionary-scripts\">{data}</script><script>{}</script>",
        include_str!("sound-finder.js")
    )
    .into_bytes()
}

/// Serves the finder page at `mdict://…/sound-finder`.
pub(crate) fn sound_finder_page() -> tauri::http::Response<Vec<u8>> {
    let page = FINDER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let builder = tauri::http::Response::builder()
        .header("Content-Security-Policy", format!("sandbox allow-scripts; {FINDER_POLICY}"))
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff");
    match page {
        Some(page) => builder.status(200).header("Content-Type", "text/html; charset=utf-8").body(page),
        None => builder.status(404).body(Vec::new()),
    }
    .unwrap_or_default()
}

/// Before a download: reads the entries, prepares the finder page and returns the sound
/// buttons, for the page to run there. Empty when the dictionary has no such buttons.
#[tauri::command]
pub async fn prepare_sound_finder(source: PathBuf) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<String>, String> {
        let Found { sounds, buttons, scripts, .. } = find(&source)?;
        *FINDER.lock().unwrap_or_else(|e| e.into_inner()) = (!buttons.is_empty()).then(|| finder_page(&scripts));
        *PREPARED.lock().unwrap_or_else(|e| e.into_inner()) = Some((source, sounds));
        Ok(buttons)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// The name for the sounds `.mdd`, as it goes beside the dictionary: that of the sounds file
/// already there, or the next free number, such as `Sample.1.mdd`.
fn sounds_file(source: &Path) -> Result<PathBuf, String> {
    let dir = source.parent().unwrap_or(Path::new("."));
    let stem = source.file_stem().and_then(|stem| stem.to_str()).ok_or("Invalid dictionary filename.")?;
    let mut last = 0;
    for path in find_resource_files(dir, stem) {
        if MdictFile::open(&path, true).is_ok_and(|file| file.attribute(MARKER).is_some()) {
            return Ok(path);
        }
        let name = path.file_stem().and_then(|name| name.to_str()).unwrap_or("");
        let number = name.get(stem.len()..).and_then(|rest| rest.strip_prefix('.'))
            .and_then(|number| number.parse::<u32>().ok()).unwrap_or(0);
        last = last.max(number);
    }
    Ok(dir.join(format!("{stem}.{}.mdd", last + 1)))
}

/// The sounds `.mdd` a download made for the dictionary: in its sounds project in the work
/// folder, or beside the dictionary, where the user may have put it.
fn downloaded_sounds(source: &Path, destination: Option<&Path>) -> Option<PathBuf> {
    let is_sounds = |path: &Path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("mdd"))
        && MdictFile::open(path, true).is_ok_and(|file| file.attribute(MARKER).is_some());
    let stem = source.file_stem()?.to_str()?;
    if let Some(destination) = destination {
        let project = project_folder(destination, stem, source);
        if let Ok(files) = fs::read_dir(&project) {
            let mut found: Vec<PathBuf> = files.flatten().map(|file| file.path()).filter(|path| is_sounds(path)).collect();
            found.sort();
            if let Some(path) = found.into_iter().next() {
                return Some(path);
            }
        }
    }
    sounds_file(source).ok().filter(|path| path.is_file() && is_sounds(path))
}

#[derive(Serialize)]
pub struct Scan {
    /// Sounds written in the entries.
    sounds: usize,
    /// Sound buttons whose script builds the address, and the servers the scripts name.
    buttons: usize,
    script_servers: Vec<String>,
    /// Servers with the number of sounds on each, most first.
    servers: Vec<(String, usize)>,
    /// The `.mdd` an earlier download made, if any (`downloaded_sounds`).
    downloaded: Option<PathBuf>,
    /// Other web addresses in the entries, by kind and server.
    links: Vec<Link>,
}

#[tauri::command]
pub async fn scan_online_sounds(source: PathBuf, destination: Option<PathBuf>) -> Result<Scan, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Scan, String> {
        let Found { sounds, links, buttons, servers: script_servers, .. } = find(&source)?;
        let mut servers = BTreeMap::new();
        for sound in &sounds {
            *servers.entry(sound.key.split('/').next().unwrap_or("").to_string()).or_insert(0) += 1;
        }
        let mut servers: Vec<_> = servers.into_iter().collect();
        servers.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let downloaded = if sounds.is_empty() && buttons.is_empty() { None } else {
            downloaded_sounds(&source, destination.as_deref())
        };
        Ok(Scan { sounds: sounds.len(), buttons: buttons.len(), script_servers, servers, downloaded, links })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Clone, Serialize)]
pub struct Progress {
    done: usize,
    total: usize,
    failed: usize,
    building: bool,
}

#[derive(Serialize)]
pub struct Downloaded {
    /// The built `.mdd`, in the sounds project in the work folder: the tools never write
    /// into the dictionary's folder.
    path: PathBuf,
    saved: usize,
    /// Sounds the server does not have.
    missing: usize,
    /// Sounds that could not be downloaded this time; downloading again retries them.
    failed: usize,
    /// Sounds kept under another folder (`Sound::file`), which only a changed copy of the
    /// dictionary plays.
    renamed: usize,
}

#[tauri::command]
pub fn cancel_online_sounds() {
    CANCEL.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn download_online_sounds(
    source: PathBuf, destination: PathBuf, found: Vec<String>, progress: Channel<Progress>,
) -> Result<Downloaded, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("Sounds are already being downloaded.".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    FINDER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let result = download(source, destination, found, progress).await;
    BUSY.store(false, Ordering::SeqCst);
    result
}

enum Outcome {
    Saved,
    Missing(String),
    Failed(String),
}

#[derive(Default)]
struct Tally {
    done: usize,
    saved: usize,
    failed: usize,
    missing: Vec<String>,
    failures_in_a_row: usize,
    last_error: String,
    last_missing: String,
}

/// The note in a sounds project that names the dictionary it is for.
const OWNER: &str = "dictionary.txt";

fn dictionary_note(source: &Path) -> String {
    source.to_string_lossy().into_owned()
}

/// The sounds project of a dictionary in `destination`: `<stem>-sounds`, unless that one was
/// made for another dictionary with the same filename, which then keeps its own.
fn project_folder(destination: &Path, stem: &str, source: &Path) -> PathBuf {
    let folder = destination.join(format!("{stem}-sounds"));
    let owner = dictionary_note(source);
    // A project made before the note was kept counts as this dictionary's.
    let theirs = folder.join("project.json").is_file()
        && fs::read_to_string(folder.join(OWNER)).is_ok_and(|note| note.trim() != owner);
    if !theirs {
        return folder;
    }
    let hash = owner.bytes().fold(0x811c_9dc5u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    destination.join(format!("{stem}-{hash:08x}-sounds"))
}

/// `found`: the addresses the sound finder recorded for the dictionary's sound buttons.
async fn download(source: PathBuf, destination: PathBuf, found: Vec<String>, progress: Channel<Progress>) -> Result<Downloaded, String> {
    let stem = source.file_stem().and_then(|stem| stem.to_str()).filter(|stem| valid_component(stem))
        .ok_or("The dictionary filename cannot be used.")?.to_string();
    let project = project_folder(&destination, &stem, &source);
    let owner = dictionary_note(&source);
    let dictionary = source;
    let prepared = PREPARED.lock().unwrap_or_else(|e| e.into_inner()).take()
        .and_then(|(path, sounds)| (path == dictionary).then_some(sounds));
    // The sounds file is named as it goes beside the dictionary.
    let (written, named) = tauri::async_runtime::spawn_blocking(move || {
        let written = match prepared {
            Some(sounds) => sounds,
            None => find(&dictionary)?.sounds,
        };
        Ok::<_, String>((written, sounds_file(&dictionary)?))
    })
    .await
    .map_err(|error| error.to_string())??;
    let mut sounds = BTreeMap::new();
    for sound in written.into_iter().chain(found.iter().filter_map(|url| script_sound(url))) {
        sounds.entry(sound.key.to_lowercase()).or_insert(sound);
    }
    let sounds: Vec<Sound> = sounds.into_values().collect();
    if sounds.is_empty() {
        return Err("This dictionary has no online sounds.".into());
    }
    let name = named.file_stem().and_then(|name| name.to_str()).ok_or("Invalid sounds filename.")?.to_string();
    if !project.join("project.json").is_file() {
        let headers = BTreeMap::from([(MARKER.to_string(), "Yes".to_string())]);
        new_resource_project(
            &project, &name, &format!("{stem}: sounds"),
            "Pronunciations downloaded by MDict-RT from the addresses in the dictionary, for personal use.",
            headers,
            vec!["Downloaded online sounds. Download again from Dictionary Tools to add any that are missing.".into()],
        ).map_err(|error| error.to_string())?;
    }
    fs::write(project.join(OWNER), owner).map_err(|error| error.to_string())?;
    let online = project.join("resources").join("online");
    let client = http_client()?;

    let total = sounds.len();
    let renamed = sounds.iter().filter(|sound| sound.file() != sound.key).count();
    let sounds = Arc::new(sounds);
    let next = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let tally = Arc::new(Mutex::new(Tally::default()));
    let last_report = Arc::new(Mutex::new(Instant::now()));
    let mut workers = Vec::new();
    for worker in 0..PARALLEL {
        let (sounds, next, stop, tally, last_report) =
            (sounds.clone(), next.clone(), stop.clone(), tally.clone(), last_report.clone());
        let (client, online, progress) = (client.clone(), online.clone(), progress.clone());
        let partial = project.join(format!("download-{worker}.tmp"));
        workers.push(tauri::async_runtime::spawn(async move {
            loop {
                if stop.load(Ordering::SeqCst) || CANCEL.load(Ordering::SeqCst) {
                    break;
                }
                let index = next.fetch_add(1, Ordering::SeqCst);
                let Some(sound) = sounds.get(index) else { break };
                let path = sound.file().split('/').fold(online.clone(), |path, part| path.join(part));
                let outcome = if fs::metadata(&path).is_ok_and(|data| data.len() > 0) {
                    Outcome::Saved
                } else {
                    // Cancelled or stopped while retrying: this sound is not counted.
                    let Some(outcome) = fetch(&client, sound, &path, &partial, &stop).await else { break };
                    outcome
                };
                let mut tally = tally.lock().unwrap();
                tally.done += 1;
                match outcome {
                    Outcome::Saved => {
                        tally.saved += 1;
                        tally.failures_in_a_row = 0;
                    }
                    Outcome::Missing(reason) => {
                        tally.missing.push(format!("{}\t{}\t{reason}", sound.key, sound.urls.join(" ")));
                        tally.last_missing = reason;
                        tally.failures_in_a_row = 0;
                    }
                    Outcome::Failed(reason) => {
                        tally.failed += 1;
                        tally.failures_in_a_row += 1;
                        tally.last_error = reason;
                        if tally.failures_in_a_row >= FAILURE_LIMIT {
                            stop.store(true, Ordering::SeqCst);
                        }
                    }
                }
                let mut last = last_report.lock().unwrap();
                if last.elapsed() >= Duration::from_millis(250) || tally.done == total {
                    *last = Instant::now();
                    let _ = progress.send(Progress { done: tally.done, total, failed: tally.failed, building: false });
                }
            }
            let _ = fs::remove_file(&partial);
        }));
    }
    for worker in workers {
        worker.await.map_err(|error| error.to_string())?;
    }

    let tally = std::mem::take(&mut *tally.lock().unwrap());
    let missing_list = project.join("missing.txt");
    if tally.missing.is_empty() {
        let _ = fs::remove_file(&missing_list);
    } else {
        let list = format!("The server does not have these sounds:\n\n{}\n", tally.missing.join("\n"));
        fs::write(&missing_list, list).map_err(|error| error.to_string())?;
    }
    if CANCEL.load(Ordering::SeqCst) {
        return Err("Cancelled. The sounds downloaded so far are kept: download again to continue.".into());
    }
    if stop.load(Ordering::SeqCst) {
        return Err(format!(
            "Stopped because the server is not answering ({}). The sounds downloaded so far are kept: \
             download again later to continue.", tally.last_error));
    }
    if tally.saved == 0 {
        let reason = if tally.last_error.is_empty() { &tally.last_missing } else { &tally.last_error };
        return Err(format!("None of the sounds could be downloaded (the server answered: {reason})."));
    }

    let _ = progress.send(Progress { done: total, total, failed: tally.failed, building: true });
    let built = tauri::async_runtime::spawn_blocking({
        let project = project.clone();
        move || build_project(&project, &project).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())??;
    Ok(Downloaded {
        path: built,
        saved: tally.saved,
        renamed,
        missing: tally.missing.len(),
        failed: tally.failed,
    })
}

/// A copy of the dictionary whose sound addresses point at the downloaded sounds, which any
/// MDict app plays: the sounds `.mdd` beside the dictionary holds them under `online/`.
#[derive(Serialize)]
pub struct ChangedCopy {
    path: PathBuf,
    /// Addresses changed, and the entries that had them.
    links: usize,
    entries: usize,
    /// Online sound addresses left as they were, as the sounds file does not have them.
    left: usize,
}

#[tauri::command]
pub async fn write_changed_copy(source: PathBuf, destination: PathBuf) -> Result<ChangedCopy, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("Sounds are being downloaded. Wait until that is done.".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || changed_copy(&source, &destination))
        .await
        .map_err(|error| error.to_string());
    BUSY.store(false, Ordering::SeqCst);
    result?
}

fn changed_copy(source: &Path, destination: &Path) -> Result<ChangedCopy, String> {
    let stem = source.file_stem().and_then(|stem| stem.to_str()).filter(|stem| valid_component(stem))
        .ok_or("The dictionary filename cannot be used.")?;
    let sounds = downloaded_sounds(source, Some(destination))
        .ok_or("Download the sounds into this work folder first: the changed copy links to the sounds file.")?;
    // The files the sounds file has under online/, as `Sound::file` names them.
    let saved: HashSet<String> = MdictFile::open(&sounds, true)?.keys.iter()
        .filter_map(|key| {
            let name = key.text.trim_start_matches(['\\', '/']).replace('\\', "/").to_lowercase();
            name.strip_prefix("online/").map(str::to_string)
        })
        .collect();
    if saved.is_empty() {
        return Err("The sounds file has no downloaded sounds.".into());
    }
    // Beside the sounds file in the dictionary's sounds project, so both are in one folder.
    let project = project_folder(destination, stem, source);
    fs::create_dir_all(&project).map_err(|error| error.to_string())?;
    // The dictionary's text is extracted there while the copy is made.
    let extracted = project.join(format!("{stem}-mdx"));
    let _ = fs::remove_dir_all(&extracted);
    let result = rewrite_dictionary(source, &project, &saved);
    if result.is_err() {
        let _ = fs::remove_dir_all(&extracted);
    }
    result
}

fn rewrite_dictionary(source: &Path, work: &Path, saved: &HashSet<String>) -> Result<ChangedCopy, String> {
    let message = |error: Box<dyn std::error::Error>| error.to_string();
    let (project, damaged) = extract(source, work).map_err(message)?;
    // The copy would quietly leave those entries out.
    if damaged > 0 {
        return Err(format!(
            "{damaged} entr{} in this dictionary could not be read, so a changed copy would leave {} out. Repair it first.",
            if damaged == 1 { "y" } else { "ies" },
            if damaged == 1 { "it" } else { "them" },
        ));
    }
    let entries_path = project.join("entries.txt");
    let changed_path = project.join("entries.changed.txt");
    let (mut links, mut entries, mut left) = (0, 0, 0);
    {
        let io = |error: std::io::Error| error.to_string();
        let mut reader = BufReader::new(fs::File::open(&entries_path).map_err(io)?);
        let mut writer = BufWriter::new(fs::File::create_new(&changed_path).map_err(io)?);
        let mut line = Vec::new();
        // Each entry is a headword line, its definition, and a line with </>.
        let (mut headword, mut entry_changed) = (true, false);
        loop {
            line.clear();
            if reader.read_until(b'\n', &mut line).map_err(io)? == 0 {
                break;
            }
            let text = std::str::from_utf8(&line).map_err(|_| "The extracted text is not valid UTF-8.")?;
            if headword {
                headword = false;
                writer.write_all(&line).map_err(io)?;
            } else if text.trim() == "</>" {
                headword = true;
                entries += usize::from(entry_changed);
                entry_changed = false;
                writer.write_all(&line).map_err(io)?;
            } else {
                let (changed, count, kept) = local_links(text, saved);
                links += count;
                left += kept;
                entry_changed |= count > 0;
                writer.write_all(changed.as_bytes()).map_err(io)?;
            }
        }
        writer.flush().map_err(io)?;
    }
    if links == 0 {
        return Err("None of the sound addresses in the entries are in the sounds file, so the copy would be the same.".into());
    }
    fs::rename(&changed_path, &entries_path).map_err(|error| error.to_string())?;
    let built = build_project(&project, work).map_err(message)?;
    // The extracted text is only needed to build it.
    let _ = fs::remove_dir_all(&project);
    Ok(ChangedCopy { path: built, links, entries, left })
}

/// One line of an entry with its online sound addresses that the sounds file has pointed at
/// that file: a link (`sound://http://…`, or `<a href>`) becomes `sound://online/<file>`, and an
/// address elsewhere, such as an `<audio src>` or a script, becomes `online/<file>`. Every MDict
/// app plays those from the dictionary's `.mdd` files. Gives the line, the addresses changed, and
/// the online sound addresses left as they were.
fn local_links(line: &str, saved: &HashSet<String>) -> (String, usize, usize) {
    if !line.contains("://") {
        return (line.to_string(), 0, 0);
    }
    let mut out = String::with_capacity(line.len());
    let (mut last, mut changed, mut left) = (0, 0, 0);
    for found in literal_urls().captures_iter(line) {
        let whole = found.get(0).unwrap();
        let Some(sound) = literal(whole.as_str(), &found[1], &found[2]) else { continue };
        let file = sound.file();
        if !saved.contains(&file.to_lowercase()) {
            left += 1;
            continue;
        }
        let before = &line[..whole.start()];
        let prefixed = before.len().checked_sub(8).and_then(|start| before.get(start..))
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("sound://"));
        let start = if prefixed { whole.start() - 8 } else { whole.start() };
        let link = prefixed || link_kind(before) == "page";
        // The path as the address writes it, after the folder the server's sounds are in.
        let folder = file.split('/').next().unwrap_or_default();
        out.push_str(&line[last..start]);
        out.push_str(if link { "sound://online/" } else { "online/" });
        out.push_str(folder);
        out.push_str(&found[2]);
        last = whole.end();
        changed += 1;
    }
    out.push_str(&line[last..]);
    (out, changed, left)
}

enum Fetch {
    Missing(String),
    Failed(String),
}

/// Downloads one sound, trying its addresses in order. Network trouble is retried a few times.
/// Gives `None` when the download is cancelled or stopped before the sound is done, so
/// Cancel does not wait for the retries.
async fn fetch(client: &reqwest::Client, sound: &Sound, path: &Path, partial: &Path, stop: &AtomicBool) -> Option<Outcome> {
    let stopped = || stop.load(Ordering::SeqCst) || CANCEL.load(Ordering::SeqCst);
    let mut reason = String::new();
    let mut failed = None;
    for url in &sound.urls {
        let mut attempt = 0;
        let bytes = loop {
            if stopped() {
                return None;
            }
            match get(client, url).await {
                Ok(bytes) => break Some(bytes),
                Err(Fetch::Missing(why)) => {
                    reason = why;
                    break None;
                }
                Err(Fetch::Failed(why)) if attempt < 2 => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_secs(2 << attempt)).await;
                    reason = why;
                }
                Err(Fetch::Failed(why)) => {
                    failed = Some(why);
                    break None;
                }
            }
        };
        if let Some(bytes) = bytes {
            let saved = path.parent().map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(partial, &bytes))
                .and_then(|()| fs::rename(partial, path));
            return Some(match saved {
                Ok(()) => Outcome::Saved,
                Err(error) => Outcome::Failed(error.to_string()),
            });
        }
    }
    Some(match failed {
        Some(why) => Outcome::Failed(why),
        None => Outcome::Missing(reason),
    })
}

/// Downloads one sound, read piece by piece so a server that sends more than
/// `MAX_SOUND_SIZE`, with no length given, is stopped there.
async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, Fetch> {
    let mut response = client.get(url).send().await.map_err(|error| Fetch::Failed(error.to_string()))?;
    let status = response.status();
    if matches!(status.as_u16(), 400 | 403 | 404 | 410) {
        return Err(Fetch::Missing(status.to_string()));
    }
    if !status.is_success() {
        return Err(Fetch::Failed(status.to_string()));
    }
    if response.content_length().is_some_and(|len| len > MAX_SOUND_SIZE as u64) {
        return Err(Fetch::Missing("too large".into()));
    }
    let mut bytes = Vec::with_capacity(response.content_length().unwrap_or(0) as usize);
    while let Some(chunk) = response.chunk().await.map_err(|error| Fetch::Failed(error.to_string()))? {
        if bytes.len() + chunk.len() > MAX_SOUND_SIZE {
            return Err(Fetch::Missing("too large".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() || crate::protocol::audio_type(&bytes).is_none() {
        return Err(Fetch::Missing("not a sound file".into()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdict::test_writer::{build, Options};

    #[test]
    fn takes_the_addresses_the_scripts_ask_for() {
        let sound = script_sound("http://sounds.example.com/en/hello_1.mp3").unwrap();
        assert_eq!(sound.key, "sounds.example.com/en/hello_1.mp3");
        assert_eq!(sound.urls, ["https://sounds.example.com/en/hello_1.mp3", "http://sounds.example.com/en/hello_1.mp3"]);
        assert_eq!(script_sound("https://sounds.example.com/a/b.wav").unwrap().urls, ["https://sounds.example.com/a/b.wav"]);
        // Only sound files, and only whole addresses.
        assert!(script_sound("https://sounds.example.com/page.html").is_none());
        assert!(script_sound("see https://sounds.example.com/a.mp3").is_none());
        assert!(script_sound("https://sounds.example.com/../a.mp3").is_none());
        // A server name that cannot be a folder keeps its address as the key, and the sound
        // is kept under another folder.
        let renamed = script_sound("http://aux.example.org/a.mp3").unwrap();
        assert_eq!((renamed.key.as_str(), renamed.file().as_str()), ("aux.example.org/a.mp3", "_aux.example.org/a.mp3"));
        assert_eq!(script_sound("http://Example.com./a.mp3").unwrap().file(), "_example.com/a.mp3");
        assert_eq!(script_sound("http://com10.example.net/a.mp3").unwrap().file(), "com10.example.net/a.mp3");
        assert_eq!(decode_attribute("x.v(this,&#39;a&amp;b&#39;)"), "x.v(this,'a&b')");
    }

    #[test]
    fn points_sound_addresses_at_the_downloaded_files() {
        let saved: HashSet<String> = ["example.com/a b/hello.mp3", "example.com/w.mp3", "_aux.example.org/x.mp3"]
            .into_iter().map(String::from).collect();
        let line = r#"<a href="sound://http://Example.com/a%20b/hello.MP3">1</a> <a href="https://example.com/w.mp3">2</a> <audio src="http://example.com/w.mp3"></audio> <a href="sound://http://aux.example.org/x.mp3">3</a> <a href="sound://http://example.com/gone.mp3">4</a> <a href="https://example.com/page.html">5</a>"#;
        let (changed, count, left) = local_links(line, &saved);
        assert_eq!(changed, r#"<a href="sound://online/example.com/a%20b/hello.MP3">1</a> <a href="sound://online/example.com/w.mp3">2</a> <audio src="online/example.com/w.mp3"></audio> <a href="sound://online/_aux.example.org/x.mp3">3</a> <a href="sound://http://example.com/gone.mp3">4</a> <a href="https://example.com/page.html">5</a>"#);
        assert_eq!((count, left), (4, 1));
        assert_eq!(local_links("no address\n", &saved), ("no address\n".to_string(), 0, 0));
    }

    #[test]
    fn tells_sound_files_by_their_contents() {
        use crate::protocol::audio_type;
        assert_eq!(audio_type(b"ID3\x04\0rest"), Some("audio/mpeg"));
        assert_eq!(audio_type(&[0xff, 0xfb, 0x90, 0x64]), Some("audio/mpeg"));
        assert_eq!(audio_type(b"RIFF\0\0\0\0WAVEfmt "), Some("audio/wav"));
        assert_eq!(audio_type(b"OggS\0\x02"), Some("audio/ogg"));
        assert_eq!(audio_type(&[0xff, 0xf1, 0x50, 0x80]), Some("audio/aac"));
        assert_eq!(audio_type(b"<!DOCTYPE html>"), None);
        assert_eq!(audio_type(b"<?xml version"), None);
    }

    #[test]
    fn finds_online_sounds_in_entries() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-sounds-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, entries: &[(&str, &[u8])], mdd: bool| {
            let options = Options { v2: true, utf16: mdd, encrypt_index: false, compression: 2, title: "Sample" };
            fs::write(dir.join(name), build(entries, &options)).unwrap();
        };
        write("Sample.mdx", &[
            ("pedigree", &br#"<img onclick="x.a(this,0,'p/ped/pedig/pedigree__gb_1')"> <a href="sound://http://example.com/a%20b/hello.MP3">x</a>"#[..]),
            ("pedigrees", &br#"<img onclick="x.a(this,1,'p/ped/pedig/pedigree__gb_1')"><a href="https://example.com/page.html">"#[..]),
            ("picture", &br#"<img class="x" src="http://pictures.example.org/a.png"> see https://example.com/text"#[..]),
            ("plain", &b"<a href=\"sound://local.mp3\">"[..]),
        ], false);
        let Found { sounds, links, buttons, servers, .. } = find(&dir.join("Sample.mdx")).unwrap();
        // Without a script that names a website, buttons are not taken for sounds.
        assert!(buttons.is_empty() && servers.is_empty());
        let links: Vec<_> = links.iter().map(|link| (link.kind, link.server.as_str(), link.entries, link.example.as_str())).collect();
        // An address written as text reads the same offline, so it is not reported.
        assert_eq!(links, [("page", "example.com", 1, "pedigrees"), ("picture", "pictures.example.org", 1, "picture")]);
        assert_eq!(sounds.iter().map(|sound| sound.key.as_str()).collect::<Vec<_>>(), ["example.com/a b/hello.MP3"]);
        assert_eq!(sounds[0].urls, ["http://example.com/a%20b/hello.MP3"]);

        write("Sample.mdd", &[("\\a.css", &b"p{}"[..]), ("\\x.js", &b"var u=\"http://sounds.example.com/en/\"+name"[..])], true);
        let found = find(&dir.join("Sample.mdx")).unwrap();
        // The buttons are run in the sound finder; each different one once.
        assert_eq!(found.servers, ["sounds.example.com"]);
        assert_eq!(found.buttons, [r#"<img onclick="x.a(this,0,'p/ped/pedig/pedigree__gb_1')">"#, r#"<img onclick="x.a(this,1,'p/ped/pedig/pedigree__gb_1')">"#]);
        let page = String::from_utf8(finder_page(&found.scripts)).unwrap();
        assert!(page.contains("http://sounds.example.com/en/") && page.contains("finderReady"));
        // A script cannot end its element early.
        let page = String::from_utf8(finder_page(&["a='</script><script>b()'".into()])).unwrap();
        assert!(!page.contains("</script><script>b()"));
        assert_eq!(sounds_file(&dir.join("Sample.mdx")).unwrap(), dir.join("Sample.1.mdd"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writes_a_changed_copy_that_links_to_the_sounds() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-changed-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("work")).unwrap();
        let options = Options { v2: true, utf16: false, encrypt_index: false, compression: 2, title: "Sample" };
        fs::write(dir.join("Sample.mdx"), build(&[
            ("hello", &br#"<a href="sound://http://example.com/hello.mp3">hear</a>"#[..]),
            ("plain", &b"<p>no sound</p>"[..]),
        ], &options)).unwrap();
        let saved: HashSet<String> = ["example.com/hello.mp3".to_string()].into();
        let copy = rewrite_dictionary(&dir.join("Sample.mdx"), &dir.join("work"), &saved).unwrap();
        assert_eq!((copy.links, copy.entries, copy.left), (1, 1, 0));
        assert_eq!(copy.path, dir.join("work").join("Sample.mdx"));
        let changed = MdictFile::open(&copy.path, false).unwrap();
        let text: Vec<String> = (0..changed.keys.len()).map(|index| changed.record_text(index).unwrap()).collect();
        assert!(text.iter().any(|entry| entry.contains(r#"<a href="sound://online/example.com/hello.mp3">hear</a>"#)));
        assert!(text.iter().any(|entry| entry.contains("<p>no sound</p>")));
        // Only the built copy is left in the work folder.
        assert!(!dir.join("work").join("Sample-mdx").exists());
        // Nothing to change gives no copy.
        fs::remove_file(&copy.path).unwrap();
        assert!(rewrite_dictionary(&dir.join("Sample.mdx"), &dir.join("work"), &HashSet::new()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
