//! Pronunciations that a dictionary plays from a website. They are found in the entries,
//! downloaded once into a resource project, and packed into an extra numbered `.mdd` beside
//! the dictionary. The entry page then plays the local copy instead (see entry-frame.html,
//! which asks for `online/<server>/<path>`). The viewer itself never goes online.
//!
//! The same scan reports the entries' other web addresses (pages, pictures, styles, scripts),
//! which do nothing offline, so Dictionary Tools can suggest how to fix them.

use crate::archive_tools::{build_resource_project, new_resource_project, valid_component};
use crate::library::find_resource_files;
use crate::mdict::MdictFile;
use crate::protocol::percent_decode;
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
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

static BUSY: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug, PartialEq)]
struct Sound {
    /// Server and path, as the entry page asks for it under `online/`.
    key: String,
    /// Addresses to try in order, when one does not have the sound.
    urls: Vec<String>,
}

/// Dictionaries whose scripts build the address from a name in the entry. A rule applies when
/// the dictionary's scripts mention the server.
struct ScriptRule {
    server: &'static str,
    /// The call in the entry, capturing the sound's name.
    call: &'static str,
    sound: fn(&str) -> Option<Sound>,
}

const RULES: &[ScriptRule] = &[
    // Sample Dictionary of English: onclick="o0e.a(this,0,'p/ped/pedig/pedigree__gb_1')"
    ScriptRule {
        server: "audio.sounds.example.com/en/mp3/",
        call: r"\.a\(\s*this\s*,\s*\d+\s*,\s*'([^'\\]+)'\s*\)",
        sound: sample,
    },
    // Example: onclick="dcq.v(this,'11deh01m')"
    ScriptRule {
        server: "media.sounds.example.org/",
        call: r"\.v\(\s*this\s*,\s*'([^'\\]+)'\s*\)",
        sound: example_example,
    },
];

fn plain_name(name: &str) -> bool {
    name.len() <= 120
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
        && valid_component(name)
}

fn sample(argument: &str) -> Option<Sound> {
    // The script plays the last part of the path, with its first "__" made "_".
    let name = argument.rsplit('/').next()?.replacen("__", "_", 1);
    plain_name(&name).then(|| {
        let key = format!("audio.sounds.example.com/en/mp3/{name}.mp3");
        Sound { urls: vec![format!("https://{key}")], key }
    })
}

fn example_example(argument: &str) -> Option<Sound> {
    if let Some(name) = argument.strip_prefix("span:") {
        let first = name.get(..1)?;
        let key = format!("media.sounds.example.org/audio/prons/{first}/{name}.mp3");
        return plain_name(name).then(|| Sound { urls: vec![format!("https://{key}")], key });
    }
    if !plain_name(argument) {
        return None;
    }
    let folder = if argument.starts_with("gg") {
        "gg"
    } else if argument.starts_with("bix") {
        "bix"
    } else if argument.starts_with(|ch: char| ch.is_ascii_digit()) {
        "number"
    } else {
        &argument[..1]
    };
    // The script asks for a WAV file. The server has the same sound as an MP3 half the size,
    // which is kept under the WAV's name: the app tells them apart by their contents.
    let key = format!("media.sounds.example.org/soundc11/{folder}/{argument}.wav");
    Some(Sound {
        urls: vec![
            format!("https://media.sounds.example.org/audio/prons/en/us/mp3/{folder}/{argument}.mp3"),
            format!("https://{key}"),
        ],
        key,
    })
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

/// The dictionary's scripts: `.js` files beside it and in its `.mdd` files.
fn scripts(source: &Path) -> String {
    let mut text = String::new();
    let dir = source.parent().unwrap_or(Path::new("."));
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("js"))
                && entry.metadata().is_ok_and(|data| data.is_file() && data.len() <= MAX_SCRIPT_SIZE)
            {
                if let Ok(bytes) = fs::read(&path) {
                    text.push_str(&String::from_utf8_lossy(&bytes));
                }
            }
        }
    }
    let stem = source.file_stem().and_then(|stem| stem.to_str()).unwrap_or("");
    for path in find_resource_files(dir, stem) {
        let Ok(resources) = MdictFile::open(&path, true) else { continue };
        if resources.attribute(MARKER).is_some() {
            continue;
        }
        for (index, key) in resources.keys.iter().enumerate() {
            if key.text.to_ascii_lowercase().ends_with(".js") {
                if let Ok(bytes) = resources.record_bytes(index) {
                    text.push_str(&String::from_utf8_lossy(&bytes));
                }
            }
        }
    }
    text
}

struct Found {
    /// The online sounds a dictionary plays, each once.
    sounds: Vec<Sound>,
    links: Vec<Link>,
}

fn find(source: &Path) -> Result<Found, String> {
    let archive = MdictFile::open(source, false)?;
    let scripts = scripts(source);
    let calls: Vec<Regex> = RULES.iter().map(|rule| Regex::new(rule.call).unwrap()).collect();
    let mut active: Vec<bool> = RULES.iter().map(|rule| scripts.contains(rule.server)).collect();
    let mut names: Vec<BTreeSet<String>> = vec![BTreeSet::new(); RULES.len()];
    let mut sounds = BTreeMap::new();
    let mut links: BTreeMap<(&'static str, String), (usize, String)> = BTreeMap::new();
    let mut last_offset = None;
    for (index, key) in archive.keys.iter().enumerate() {
        // Keys that share a definition are read once.
        if last_offset == Some(key.offset) {
            continue;
        }
        last_offset = Some(key.offset);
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
        if !text.contains("this") {
            continue;
        }
        for (index, rule) in RULES.iter().enumerate() {
            for found in calls[index].captures_iter(&text) {
                names[index].insert(found[1].to_string());
            }
            // The script can also be in the entry itself.
            active[index] = active[index] || text.contains(rule.server);
        }
    }
    for ((rule, names), active) in RULES.iter().zip(names).zip(active) {
        if active {
            for sound in names.iter().filter_map(|name| (rule.sound)(name)) {
                sounds.entry(sound.key.to_lowercase()).or_insert(sound);
            }
        }
    }
    let mut links: Vec<Link> = links.into_iter()
        .map(|((kind, server), (entries, example))| Link { kind, server, entries, example })
        .collect();
    links.sort_by(|a, b| b.entries.cmp(&a.entries));
    links.truncate(MAX_LINKS);
    Ok(Found { sounds: sounds.into_values().collect(), links })
}

/// Where the sounds go: the numbered `.mdd` made by an earlier download, or the next free number.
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

#[derive(Serialize)]
pub struct Scan {
    sounds: usize,
    /// Servers with the number of sounds on each, most first.
    servers: Vec<(String, usize)>,
    /// The `.mdd` an earlier download made, if any.
    downloaded: Option<PathBuf>,
    /// Other web addresses in the entries, by kind and server.
    links: Vec<Link>,
}

#[tauri::command]
pub async fn scan_online_sounds(source: PathBuf) -> Result<Scan, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Scan, String> {
        let Found { sounds, links } = find(&source)?;
        let mut servers = BTreeMap::new();
        for sound in &sounds {
            *servers.entry(sound.key.split('/').next().unwrap_or("").to_string()).or_insert(0) += 1;
        }
        let mut servers: Vec<_> = servers.into_iter().collect();
        servers.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let downloaded = if sounds.is_empty() { None } else {
            sounds_file(&source).ok().filter(|path| path.is_file())
        };
        Ok(Scan { sounds: sounds.len(), servers, downloaded, links })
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
    /// The built `.mdd`: beside the dictionary, or in the project folder when that failed.
    path: PathBuf,
    beside_dictionary: bool,
    saved: usize,
    /// Sounds the server does not have.
    missing: usize,
    /// Sounds that could not be downloaded this time; downloading again retries them.
    failed: usize,
}

#[tauri::command]
pub fn cancel_online_sounds() {
    CANCEL.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub async fn download_online_sounds(
    source: PathBuf, destination: PathBuf, progress: Channel<Progress>,
) -> Result<Downloaded, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("Sounds are already being downloaded.".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let result = download(source, destination, progress).await;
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

async fn download(source: PathBuf, destination: PathBuf, progress: Channel<Progress>) -> Result<Downloaded, String> {
    let stem = source.file_stem().and_then(|stem| stem.to_str()).filter(|stem| valid_component(stem))
        .ok_or("The dictionary filename cannot be used.")?.to_string();
    let found = source.clone();
    let (sounds, target) = tauri::async_runtime::spawn_blocking(move || Ok::<_, String>((find(&found)?.sounds, sounds_file(&found)?)))
        .await.map_err(|error| error.to_string())??;
    if sounds.is_empty() {
        return Err("This dictionary has no online sounds.".into());
    }
    let name = target.file_stem().and_then(|name| name.to_str()).ok_or("Invalid sounds filename.")?.to_string();
    let project = destination.join(format!("{stem}-sounds"));
    if !project.join("project.json").is_file() {
        let headers = BTreeMap::from([(MARKER.to_string(), "Yes".to_string())]);
        new_resource_project(
            &project, &name, &format!("{stem}: sounds"),
            "Pronunciations downloaded by MDict-RT from the addresses in the dictionary, for personal use.",
            headers,
            vec!["Downloaded online sounds. Download again from Dictionary Tools to add any that are missing.".into()],
        ).map_err(|error| error.to_string())?;
    }
    let online = project.join("resources").join("online");
    // Linux uses rustls with ring (see Cargo.toml); installing it again later does nothing.
    #[cfg(target_os = "linux")]
    // Deprecated only because ring has no post-quantum key exchange; aws-lc-rs would add a
    // heavy C build, which downloading sound files does not need.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .user_agent(concat!("MDict-RT/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|error| error.to_string())?;

    let total = sounds.len();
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
                let path = sound.key.split('/').fold(online.clone(), |path, part| path.join(part));
                let outcome = if fs::metadata(&path).is_ok_and(|data| data.len() > 0) {
                    Outcome::Saved
                } else {
                    fetch(&client, sound, &path, &partial).await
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
        move || build_resource_project(&project, &project).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())??;
    // Beside the dictionary it is loaded with it. When that folder cannot be written, the
    // file stays in the project folder to be copied there.
    let beside_dictionary = fs::rename(&built, &target).is_ok() || match fs::copy(&built, &target) {
        Ok(_) => {
            let _ = fs::remove_file(&built);
            true
        }
        Err(_) => {
            let _ = fs::remove_file(&target);
            false
        }
    };
    Ok(Downloaded {
        path: if beside_dictionary { target } else { built },
        beside_dictionary,
        saved: tally.saved,
        missing: tally.missing.len(),
        failed: tally.failed,
    })
}

enum Fetch {
    Missing(String),
    Failed(String),
}

/// Downloads one sound, trying its addresses in order. Network trouble is retried a few times.
async fn fetch(client: &reqwest::Client, sound: &Sound, path: &Path, partial: &Path) -> Outcome {
    let mut reason = String::new();
    let mut failed = None;
    for url in &sound.urls {
        let mut attempt = 0;
        let bytes = loop {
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
            return match saved {
                Ok(()) => Outcome::Saved,
                Err(error) => Outcome::Failed(error.to_string()),
            };
        }
    }
    match failed {
        Some(why) => Outcome::Failed(why),
        None => Outcome::Missing(reason),
    }
}

async fn get(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, Fetch> {
    let response = client.get(url).send().await.map_err(|error| Fetch::Failed(error.to_string()))?;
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
    let bytes = response.bytes().await.map_err(|error| Fetch::Failed(error.to_string()))?;
    if bytes.is_empty() || bytes.len() > MAX_SOUND_SIZE || crate::protocol::audio_type(&bytes).is_none() {
        return Err(Fetch::Missing("not a sound file".into()));
    }
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdict::test_writer::{build, Options};

    #[test]
    fn builds_the_addresses_the_dictionary_scripts_use() {
        let sound = sample("p/ped/pedig/pedigree__gb_1").unwrap();
        assert_eq!(sound.key, "audio.sounds.example.com/en/mp3/pedigree_gb_1.mp3");
        assert_eq!(sound.urls, ["https://audio.sounds.example.com/en/mp3/pedigree_gb_1.mp3"]);
        assert_eq!(sample("0/007/007__/007__gb_1").unwrap().key, "audio.sounds.example.com/en/mp3/007_gb_1.mp3");
        assert!(sample("x/../..").is_none());

        let sound = example_example("11deh01m").unwrap();
        assert_eq!(sound.key, "media.sounds.example.org/soundc11/number/11deh01m.wav");
        assert_eq!(sound.urls[0], "https://media.sounds.example.org/audio/prons/en/us/mp3/number/11deh01m.mp3");
        assert_eq!(example_example("ggdown05").unwrap().key, "media.sounds.example.org/soundc11/gg/ggdown05.wav");
        assert_eq!(example_example("bixin01m").unwrap().key, "media.sounds.example.org/soundc11/bix/bixin01m.wav");
        assert_eq!(example_example("aamin01m").unwrap().key, "media.sounds.example.org/soundc11/a/aamin01m.wav");
        assert_eq!(example_example("span:hola01").unwrap().key, "media.sounds.example.org/audio/prons/h/hola01.mp3");
        assert!(example_example("a/b").is_none());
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
            ("pedigree", &br#"<img onclick="o0e.a(this,0,'p/ped/pedig/pedigree__gb_1')"> <a href="sound://http://example.com/a%20b/hello.MP3">x</a>"#[..]),
            ("pedigrees", &br#"<img onclick="o0e.a(this,1,'p/ped/pedig/pedigree__gb_1')"><a href="https://example.com/page.html">"#[..]),
            ("picture", &br#"<img class="x" src="http://pictures.example.org/a.png"> see https://example.com/text"#[..]),
            ("plain", &b"<a href=\"sound://local.mp3\">"[..]),
        ], false);
        let Found { sounds, links } = find(&dir.join("Sample.mdx")).unwrap();
        // Without the dictionary's script, a call is not taken for a sound.
        let links: Vec<_> = links.iter().map(|link| (link.kind, link.server.as_str(), link.entries, link.example.as_str())).collect();
        // An address written as text reads the same offline, so it is not reported.
        assert_eq!(links, [("page", "example.com", 1, "pedigrees"), ("picture", "pictures.example.org", 1, "picture")]);
        assert_eq!(sounds.iter().map(|sound| sound.key.as_str()).collect::<Vec<_>>(), ["example.com/a b/hello.MP3"]);
        assert_eq!(sounds[0].urls, ["http://example.com/a%20b/hello.MP3"]);

        write("Sample.mdd", &[("\\a.css", &b"p{}"[..]), ("\\o3.js", &b"var u=\"http://audio.sounds.example.com/en/mp3/\"+name"[..])], true);
        let keys: Vec<_> = find(&dir.join("Sample.mdx")).unwrap().sounds.into_iter().map(|sound| sound.key).collect();
        assert_eq!(keys, ["audio.sounds.example.com/en/mp3/pedigree_gb_1.mp3", "example.com/a b/hello.MP3"]);
        assert_eq!(sounds_file(&dir.join("Sample.mdx")).unwrap(), dir.join("Sample.1.mdd"));
        fs::remove_dir_all(dir).unwrap();
    }
}
