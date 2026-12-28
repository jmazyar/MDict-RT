//! Copies a chosen folder into the phone app's storage, for a folder that cannot be read where
//! it is (linked_folder.rs), and only when the user agrees.
use crate::library::MAX_SCAN_DEPTH;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

static IMPORT: Mutex<()> = Mutex::new(());

fn is_snapshot(name: &str) -> bool {
    name.strip_prefix("folder-")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
}

pub fn is_library(root: &Path, path: &Path) -> bool {
    path.parent() == Some(root)
        && path.file_name().and_then(|name| name.to_str())
            .is_some_and(|name| name == "dictionaries" || is_snapshot(name))
        && fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// Whether the folder holds a dictionary, as deep as the library looks. Stops at the first.
fn contains_dictionary(folder: &Path) -> bool {
    fn search(dir: &Path, depth: usize) -> bool {
        crate::files::children(dir).into_iter().any(|(path, is_dir)| {
            if is_dir {
                depth < MAX_SCAN_DEPTH && search(&path, depth + 1)
            } else {
                path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mdx"))
            }
        })
    }
    search(folder, 0)
}

pub fn restore(root: &Path, saved: Option<&str>) -> Option<PathBuf> {
    if let Some(path) = saved.map(Path::new).filter(|path| is_library(root, path)) {
        if contains_dictionary(path) {
            return Some(path.to_owned());
        }
    }
    // Older app versions imported individual file sets under this folder.
    let legacy = root.join("dictionaries");
    (is_library(root, &legacy) && contains_dictionary(&legacy)).then_some(legacy)
}

/// Deletes the copies made earlier, except `keep`: after a folder that is read where it is
/// opens, or a newer copy.
pub fn remove_copies(root: &Path, keep: Option<&Path>) {
    // A copy being made now is left alone.
    let Ok(_guard) = IMPORT.try_lock() else { return };
    let Ok(entries) = fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if Some(path.as_path()) != keep && is_library(root, &path) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

pub fn import(
    root: &Path,
    current: Option<&str>,
    copy: impl FnOnce(&Path) -> Result<bool, String>,
) -> Result<Option<PathBuf>, String> {
    let _guard = IMPORT.try_lock().map_err(|_| "A folder import is already in progress")?;
    if let Some(current) = current.map(Path::new).filter(|path| is_library(root, path)) {
        // Remove replaced snapshots on the next import, leaving the active and legacy libraries intact.
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path != current && entry.file_name().to_str().is_some_and(is_snapshot)
                    && is_library(root, &path)
                {
                    let _ = fs::remove_dir_all(path);
                }
            }
        }
    }
    let staging = root.join("pending-folder");
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|error| error.to_string())?;
    }
    fs::create_dir(&staging).map_err(|error| error.to_string())?;
    let staged = StagedFolder(staging);
    if !copy(&staged.0)? {
        return Ok(None);
    }
    if !contains_dictionary(&staged.0) {
        return Err("No .mdx files were found in the selected folder or its subfolders.".into());
    }
    let id = SystemTime::now().duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?.as_nanos();
    let destination = root.join(format!("folder-{id}"));
    fs::rename(&staged.0, &destination).map_err(|error| error.to_string())?;
    Ok(Some(destination))
}

struct StagedFolder(PathBuf);

impl Drop for StagedFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_companions_and_preserves_the_active_snapshot_on_failure() {
        let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("mdict-folder-{}-{id}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let imported = import(&root, None, |staging| {
            let nested = staging.join("Example");
            fs::create_dir(&nested).unwrap();
            use crate::mdict::test_writer::{build, Options};
            let mdx = Options { v2: true, utf16: false, encrypt_index: false, compression: 2, title: "Example" };
            let mdd = Options { utf16: true, ..mdx };
            let definition = br#"<link rel="stylesheet" href="Test.css"><script src="Test.js"></script><img src="pic.png"><a href="sound://voice.mp3">Listen</a>"#;
            fs::write(nested.join("Test.MDX"), build(&[("example", definition), ("other", b"Another entry")], &mdx)).unwrap();
            fs::write(nested.join("Test.mdd"), build(&[(r"\pic.png", b"image"), (r"\extra.txt", b"extra")], &mdd)).unwrap();
            fs::write(nested.join("Test.1.MDD"), build(&[(r"\voice.mp3", b"audio"), (r"\other.txt", b"other")], &mdd)).unwrap();
            fs::write(nested.join("Test.css"), b".entry { color: red; }").unwrap();
            fs::write(nested.join("Test.js"), b"console.log('entry');").unwrap();
            Ok(true)
        }).unwrap().unwrap();
        assert!(is_library(&root, &imported));
        assert_eq!(restore(&root, imported.to_str()), Some(imported.clone()));
        let library = crate::library::Library::load(&imported, Default::default()).unwrap();
        assert_eq!(library.info().dictionaries[0].resource_files, 2);
        for (path, mime) in [
            ("/0/pic.png", "image/png"),
            ("/0/voice.mp3", "audio/mpeg"),
            ("/0/Test.css", "text/css; charset=utf-8"),
            ("/0/Test.js", "text/javascript; charset=utf-8"),
        ] {
            let response = crate::protocol::serve_resource(Some(&library), path, None);
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["Content-Type"], mime);
            assert!(!response.body().is_empty());
        }
        assert!(import(&root, imported.to_str(), |_| Ok(true)).is_err());
        assert_eq!(import(&root, imported.to_str(), |_| Ok(false)).unwrap(), None);
        assert!(!root.join("pending-folder").exists());
        assert!(imported.is_dir());
        let legacy = root.join("dictionaries");
        fs::create_dir(&legacy).unwrap();
        remove_copies(&root, Some(imported.as_path()));
        assert!(imported.is_dir() && !legacy.exists());
        remove_copies(&root, None);
        assert!(!imported.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
