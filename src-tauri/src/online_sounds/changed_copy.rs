//! The changed copy of the dictionary, whose online sound addresses point at the downloaded
//! sounds.

use super::download::{downloaded_sounds, project_folder};
use super::scan::link_kind;
use super::{literal, literal_urls};
use crate::archive_tools::{build_project, extract, valid_component};
use crate::mdict::MdictFile;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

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

pub(super) fn changed_copy(source: &Path, destination: &Path) -> Result<ChangedCopy, String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdict::test_writer::{build, Options};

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
