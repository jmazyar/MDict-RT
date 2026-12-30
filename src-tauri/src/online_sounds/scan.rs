//! Scanning a dictionary: the online sounds written in its entries, its sound buttons and
//! scripts, its other web addresses, and the sound-finder page that runs its scripts offline.

use super::{literal, literal_urls, Sound, MARKER};
use crate::library::find_resource_files;
use crate::mdict::MdictFile;
use regex::Regex;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_SCRIPT_SIZE: u64 = 4 << 20;
/// The most kinds of other web addresses reported, those in the most entries first.
const MAX_LINKS: usize = 30;

/// What an address in an entry is for, from the tag and attribute around it.
pub(super) fn link_kind(before: &str) -> &'static str {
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

/// The servers a dictionary's scripts name, such as `http://sounds.example.com/`.
fn script_servers(scripts: &[String]) -> Vec<String> {
    let servers: BTreeSet<String> = scripts.iter()
        .flat_map(|script| literal_urls().captures_iter(script).map(|found| found[1].to_ascii_lowercase()))
        .collect();
    servers.into_iter().collect()
}

pub(super) struct Found {
    /// The online sounds written in the entries, each once.
    pub(super) sounds: Vec<Sound>,
    pub(super) links: Vec<Link>,
    /// The start tags of the sound buttons whose script may build an address, each once.
    pub(super) buttons: Vec<String>,
    /// The servers the dictionary's scripts name.
    pub(super) servers: Vec<String>,
    /// The dictionary's scripts, for the sound finder.
    pub(super) scripts: Vec<String>,
}

/// A sound button: a start tag with handler code that passes the element to a script.
fn is_button(tag: &str) -> bool {
    tag.len() <= 2000 && handlers().captures_iter(tag).any(|found| {
        let code = crate::mdict::unescape(found.get(1).or(found.get(2)).map_or("", |code| code.as_str()));
        code.contains("this") && code.contains('(')
    })
}

pub(super) fn find(source: &Path) -> Result<Found, String> {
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
pub(super) fn script_sound(url: &str) -> Option<Sound> {
    let found = literal_urls().captures(url).filter(|found| found.get(0).unwrap().start() == 0)?;
    let mut sound = literal(&found[0], &found[1], &found[2])?;
    if let Some(rest) = found[0].strip_prefix("http://") {
        sound.urls.insert(0, format!("https://{rest}"));
    }
    Some(sound)
}

/// The page that finds the addresses of sound buttons: the dictionary's scripts as data, then
/// the finder, which runs them. Made when a download starts, and served once (`sound_finder_page`).
pub(super) static FINDER: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// The sounds written in the entries of the dictionary being downloaded, found while preparing
/// the finder, so the download does not read every entry again.
pub(super) static PREPARED: Mutex<Option<(PathBuf, Vec<Sound>)>> = Mutex::new(None);

/// The finder's policy: it runs the scripts but blocks every connection, so finding the
/// addresses does not go online.
const FINDER_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; base-uri 'none'; form-action 'none'";

pub(super) fn finder_page(scripts: &[String]) -> Vec<u8> {
    // As JSON with every `<` escaped, a script cannot end its element or change how the page reads.
    let data = serde_json::to_string(scripts).unwrap_or_else(|_| "[]".into()).replace('<', "\\u003c");
    format!(
        "<!DOCTYPE html><meta charset=\"utf-8\"><meta http-equiv=\"Content-Security-Policy\" content=\"{FINDER_POLICY}\">\
         <body><script type=\"application/json\" id=\"dictionary-scripts\">{data}</script><script>{}</script>",
        include_str!("../sound-finder.js")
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

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::download::sounds_file;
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
        assert_eq!(crate::mdict::unescape("x.v(this,&#39;a&amp;b&#39;)"), "x.v(this,'a&b')");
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
}
