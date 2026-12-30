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
//!
//! `scan` finds the sounds and addresses, `download` fetches the sounds and builds the sounds
//! `.mdd`, and `changed_copy` writes the copy of the dictionary that links to them. The Tauri
//! commands are here.

mod changed_copy;
mod download;
mod scan;

pub(crate) use scan::sound_finder_page;

use crate::archive_tools::valid_component;
use crate::protocol::percent_decode;
use changed_copy::ChangedCopy;
use download::{downloaded_sounds, Downloaded, Progress};
use regex::Regex;
use scan::{find, finder_page, Found, Link, FINDER, PREPARED};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::ipc::Channel;

/// The header that marks an `.mdd` made here, so a new download replaces the same file.
const MARKER: &str = "MDictRTOnlineSounds";
const AUDIO: &[&str] = &["mp3", "wav", "ogg", "oga", "m4a", "aac", "spx"];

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
    let result = download::download(source, destination, found, progress).await;
    BUSY.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
pub async fn write_changed_copy(source: PathBuf, destination: PathBuf) -> Result<ChangedCopy, String> {
    if BUSY.swap(true, Ordering::SeqCst) {
        return Err("Sounds are being downloaded. Wait until that is done.".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || changed_copy::changed_copy(&source, &destination))
        .await
        .map_err(|error| error.to_string());
    BUSY.store(false, Ordering::SeqCst);
    result?
}
