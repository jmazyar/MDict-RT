//! Downloading the online sounds into a resource project in the work folder, and building it
//! into the sounds `.mdd`.

use super::scan::{find, script_sound, PREPARED};
use super::{Sound, CANCEL, MARKER};
use crate::archive_tools::{build_project, new_resource_project, valid_component};
use crate::library::find_resource_files;
use crate::mdict::MdictFile;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;

/// Requests at a time: quick enough, and polite to the server.
const PARALLEL: usize = 4;
/// After this many failures in a row the server is taken to be down, and the download stops.
const FAILURE_LIMIT: usize = 25;
const MAX_SOUND_SIZE: usize = 16 << 20;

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

/// The name for the sounds `.mdd`, as it goes beside the dictionary: that of the sounds file
/// already there, or the next free number, such as `Sample.1.mdd`.
pub(super) fn sounds_file(source: &Path) -> Result<PathBuf, String> {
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
pub(super) fn downloaded_sounds(source: &Path, destination: Option<&Path>) -> Option<PathBuf> {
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
pub(super) fn project_folder(destination: &Path, stem: &str, source: &Path) -> PathBuf {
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
pub(super) async fn download(source: PathBuf, destination: PathBuf, found: Vec<String>, progress: Channel<Progress>) -> Result<Downloaded, String> {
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
}
