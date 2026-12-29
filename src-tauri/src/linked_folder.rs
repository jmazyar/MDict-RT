//! The phone apps read the chosen folder where it is: on Android through its document access
//! (files.rs), on iOS through a bookmark that keeps access to the folder between starts. New,
//! changed and removed dictionaries are found the next time the app starts. A folder that
//! cannot be read where it is, such as one in cloud storage, is copied into the app's storage
//! (mobile_import.rs), but only if the user agrees.
//!
//! On Android the folder's listing is saved, so the app starts from it without listing the
//! folder first. The page then asks `check` to list it again, and reopens the library when
//! something changed.

use crate::mobile_import;
use crate::settings::{LinkedFolder, PortableStorage};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::AppHandle;

/// The folder chosen last, until it is opened or copied.
struct Chosen {
    linked: LinkedFolder,
    /// Android: the folder as listed when it was chosen.
    #[cfg(target_os = "android")]
    folder: Option<crate::files::Folder>,
}

static CHOSEN: Mutex<Option<Chosen>> = Mutex::new(None);

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum Choice {
    /// Read where it is: the path to open.
    Open(String),
    /// Readable only as a copy. The page asks first.
    Copy { copy: bool, name: String, size: u64 },
}

/// Shows the folder picker and checks that the folder can be read where it is.
pub(crate) fn choose(app: &AppHandle, directory: &Path) -> Result<Option<Choice>, String> {
    let picked = tauri_plugin_mdict_folder::pick_folder(app)?;
    if !picked.selected {
        return Ok(None);
    }
    let link = picked.link.unwrap_or_default();
    let mut name = picked.name.unwrap_or_default();
    #[cfg(target_os = "android")]
    let (readable, size, path, folder) = {
        let listing = tauri_plugin_mdict_folder::list_folder(app, &link)?;
        if !listing.name.is_empty() {
            name = listing.name.clone();
        }
        let size = listing.files.iter().map(|file| file.size).sum::<u64>();
        let folder = android_folder(app, directory, &link, &listing);
        // Opening a dictionary shows whether Android gives the app the file itself.
        let readable = picked.persistent
            && folder.first_dictionary().is_some_and(|path| folder.open(path).is_ok());
        let path = folder.root().to_string_lossy().into_owned();
        if readable {
            save_listing(directory, &link, &listing);
        }
        (readable, size, path, Some(folder))
    };
    #[cfg(target_os = "ios")]
    let (readable, size, path) = {
        let _ = directory;
        let mut path = String::new();
        if picked.persistent {
            path = tauri_plugin_mdict_folder::resolve_folder(app, &link)?.path;
        }
        (picked.persistent, picked.size.unwrap_or(0), path)
    };
    if name.is_empty() {
        name = "Dictionaries".into();
    }
    let linked = LinkedFolder { link, path: if readable { path } else { String::new() }, name: name.clone() };
    let choice = if readable { Choice::Open(linked.path.clone()) } else { Choice::Copy { copy: true, name, size } };
    *CHOSEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(Chosen {
        linked,
        #[cfg(target_os = "android")]
        folder,
    });
    Ok(Some(choice))
}

/// Copies the folder chosen last into the app's storage, after the user agreed.
pub(crate) fn copy(app: &AppHandle, directory: &Path, current: Option<&str>) -> Result<Option<String>, String> {
    let chosen = CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).take()
        .ok_or("Choose the dictionary folder again.")?;
    mobile_import::import(directory, current, |destination| {
        tauri_plugin_mdict_folder::copy_folder(app, &chosen.linked.link, destination)
    })
    .map(|path| path.map(|path| path.to_string_lossy().into_owned()))
}

/// What to load for a path: the chosen or saved folder that is read where it is, or a copy.
#[derive(Clone)]
pub(crate) struct Opening {
    pub(crate) folder: PathBuf,
    pub(crate) linked: Option<LinkedFolder>,
}

pub(crate) fn prepare(app: &AppHandle, storage: &PortableStorage, path: &str) -> Result<Opening, String> {
    // A folder chosen just now, with its listing on Android.
    #[cfg(target_os = "android")]
    let chosen = {
        let mut chosen = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
        chosen.as_mut()
            .filter(|chosen| !chosen.linked.path.is_empty() && chosen.linked.path == path)
            .map(|chosen| (chosen.linked.clone(), chosen.folder.take()))
    };
    #[cfg(target_os = "ios")]
    let chosen = CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        .filter(|chosen| !chosen.linked.path.is_empty() && chosen.linked.path == path)
        .map(|chosen| (chosen.linked.clone(), ()));
    let fresh = chosen.is_some();
    let saved = || {
        let settings = storage.settings.lock().unwrap_or_else(|e| e.into_inner());
        settings.linked.clone().filter(|linked| linked.path == path)
    };
    let (mut linked, _chosen_folder) = match chosen {
        Some(chosen) => chosen,
        None => match saved() {
            Some(linked) => (linked, Default::default()),
            None => return open_copy(storage, path),
        },
    };
    let unreadable = |error: String| {
        format!("The dictionary folder “{}” could not be read: {error}\n\nChoose the folder again.", linked_name(path))
    };
    #[cfg(target_os = "android")]
    {
        let _ = fresh;
        let folder = match _chosen_folder {
            Some(folder) => folder,
            None => {
                // Started from the listing saved last time, checked again once the library is open.
                let listing = match load_listing(&storage.directory, &linked.link) {
                    Some(listing) => {
                        *UNCHECKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(linked.link.clone());
                        listing
                    }
                    None => {
                        let listing = tauri_plugin_mdict_folder::list_folder(app, &linked.link).map_err(unreadable)?;
                        save_listing(&storage.directory, &linked.link, &listing);
                        listing
                    }
                };
                android_folder(app, &storage.directory, &linked.link, &listing)
            }
        };
        linked.path = folder.root().to_string_lossy().into_owned();
        crate::files::link(folder);
    }
    // The bookmark can lead to another path, after the folder was moved or renamed. A folder
    // chosen just now was resolved then.
    #[cfg(target_os = "ios")]
    if !fresh {
        let resolved = tauri_plugin_mdict_folder::resolve_folder(app, &linked.link).map_err(unreadable)?;
        linked.path = resolved.path;
        if let Some(link) = resolved.link {
            linked.link = link;
        }
        if !resolved.name.is_empty() {
            linked.name = resolved.name;
        }
    }
    Ok(Opening { folder: PathBuf::from(&linked.path), linked: Some(linked) })
}

fn open_copy(storage: &PortableStorage, path: &str) -> Result<Opening, String> {
    let folder = PathBuf::from(path);
    if !path.is_empty() && mobile_import::is_library(&storage.directory, &folder) {
        return Ok(Opening { folder, linked: None });
    }
    Err("Choose a dictionary folder to open it on this device.".into())
}

/// Saves how the opened folder is read, with the rest of the settings. Returns the earlier
/// value, to put back if saving fails.
pub(crate) fn remember(storage: &PortableStorage, opening: &Opening) -> Option<LinkedFolder> {
    let mut settings = storage.settings.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::replace(&mut settings.linked, opening.linked.clone())
}

pub(crate) fn forget(storage: &PortableStorage, previous: Option<LinkedFolder>) {
    storage.settings.lock().unwrap_or_else(|e| e.into_inner()).linked = previous;
}

/// Once the library is in use, in the background: forgets the folders of earlier libraries,
/// gives up access to an earlier folder, and deletes copies that are no longer needed.
pub(crate) fn clean_up(app: AppHandle, directory: PathBuf, opening: Opening, previous: Option<LinkedFolder>) {
    std::thread::spawn(move || {
        let path = opening.linked.as_ref().map(|linked| linked.path.as_str());
        {
            let mut chosen = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
            if chosen.as_ref().is_some_and(|chosen| Some(chosen.linked.path.as_str()) == path) {
                *chosen = None;
            }
        }
        #[cfg(target_os = "android")]
        crate::files::keep_only(path.map(Path::new));
        let link = opening.linked.as_ref().map(|linked| linked.link.as_str());
        if previous.as_ref().map(|linked| linked.link.as_str()) != link {
            #[cfg(target_os = "android")]
            let keep = link;
            #[cfg(target_os = "ios")]
            let keep = path;
            let _ = tauri_plugin_mdict_folder::release_folders(&app, keep);
        }
        if opening.linked.is_none() {
            let _ = std::fs::remove_file(directory.join(LISTING));
        }
        let keep = opening.linked.is_none().then_some(opening.folder.as_path());
        mobile_import::remove_copies(&directory, keep);
    });
}

/// What Settings shows for the open folder: where it is, such as "Internal storage/Download/
/// Dictionaries", else its own name; none for a copy.
pub(crate) fn name(opening: &Opening) -> Option<String> {
    opening.linked.as_ref().map(|linked| {
        crate::files::readable_folder(&linked.link, &linked.path).unwrap_or_else(|| linked.name.clone())
    })
}

fn linked_name(path: &str) -> String {
    Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Whether the folder changed since the library opened from its saved listing. Lists the
/// folder again and saves the new listing; the page then reopens the library.
pub(crate) fn check(app: &AppHandle, directory: &Path) -> bool {
    #[cfg(target_os = "android")]
    {
        let Some(link) = UNCHECKED.lock().unwrap_or_else(|e| e.into_inner()).take() else { return false };
        match tauri_plugin_mdict_folder::list_folder(app, &link) {
            Ok(listing) => {
                if load_listing(directory, &link).as_ref() == Some(&listing) {
                    return false;
                }
                save_listing(directory, &link, &listing);
                true
            }
            // The open library keeps its files. The next start lists the folder again and, if
            // it still cannot be read, says why.
            Err(_) => {
                let _ = std::fs::remove_file(directory.join(LISTING));
                false
            }
        }
    }
    #[cfg(target_os = "ios")]
    {
        let _ = (app, directory);
        false
    }
}

/// The folder whose saved listing has not been checked since it opened.
#[cfg(target_os = "android")]
static UNCHECKED: Mutex<Option<String>> = Mutex::new(None);

/// The saved listing of the folder, in the app's storage.
const LISTING: &str = "linked-listing.json";

#[cfg(target_os = "android")]
#[derive(serde::Deserialize)]
struct SavedListing {
    link: String,
    listing: tauri_plugin_mdict_folder::Listing,
}

#[cfg(target_os = "android")]
fn load_listing(directory: &Path, link: &str) -> Option<tauri_plugin_mdict_folder::Listing> {
    let text = std::fs::read(directory.join(LISTING)).ok()?;
    let saved: SavedListing = serde_json::from_slice(&text).ok()?;
    (saved.link == link).then_some(saved.listing)
}

#[cfg(target_os = "android")]
fn save_listing(directory: &Path, link: &str, listing: &tauri_plugin_mdict_folder::Listing) {
    #[derive(Serialize)]
    struct Saving<'a> {
        link: &'a str,
        listing: &'a tauri_plugin_mdict_folder::Listing,
    }
    let Ok(text) = serde_json::to_vec(&Saving { link, listing }) else { return };
    let temp = directory.join(format!("{LISTING}.tmp"));
    if std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, directory.join(LISTING))).is_err() {
        let _ = std::fs::remove_file(temp);
    }
}

/// The listed folder, under `<app storage>/linked/<link hash>/<folder name>`, a path that is
/// not on disk. The hash keeps two folders with the same name apart.
#[cfg(target_os = "android")]
fn android_folder(
    app: &AppHandle,
    directory: &Path,
    link: &str,
    listing: &tauri_plugin_mdict_folder::Listing,
) -> crate::files::Folder {
    let mut name: String = listing.name.chars()
        .map(|ch| if ch == '/' || ch == '\\' || ch.is_control() { '_' } else { ch })
        .collect();
    if name.trim().is_empty() || name == "." || name == ".." {
        name = "Dictionaries".into();
    }
    let hash = xxhash_rust::xxh64::xxh64(link.as_bytes(), 0);
    let root = directory.join("linked").join(format!("{hash:016x}")).join(name);
    let app = app.clone();
    let link = link.to_owned();
    let open: crate::files::Opener = Box::new(move |id| {
        use std::os::fd::FromRawFd;
        match tauri_plugin_mdict_folder::open_document(&app, &link, id) {
            // Android gave up the descriptor to the app, which owns it from here.
            Ok(Some(fd)) => Ok(unsafe { std::fs::File::from_raw_fd(fd) }),
            Ok(None) => Err(std::io::Error::other("this file can only be read as a copy")),
            Err(error) => Err(std::io::Error::other(error)),
        }
    });
    crate::files::Folder::new(root, listing.files.iter().map(|file| (file.path.clone(), file.id.clone())), open)
}
