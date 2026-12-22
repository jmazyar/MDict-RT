use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::{
    plugin::{Builder, PluginHandle, TauriPlugin},
    AppHandle, Manager, Runtime,
};

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_mdict_folder);

struct FolderPicker<R: Runtime>(PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("mdict-folder")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            let handle = api.register_android_plugin("com.dictr.mdictrust.folder", "FolderPlugin")?;
            #[cfg(target_os = "ios")]
            let handle = api.register_ios_plugin(init_plugin_mdict_folder)?;
            app.manage(FolderPicker(handle));
            Ok(())
        })
        .build()
}

#[derive(Serialize)]
struct Empty {}

/// The folder chosen in the system folder picker.
#[derive(Deserialize)]
pub struct Picked {
    pub selected: bool,
    /// The Android folder address, or the iOS bookmark, when the app can keep access to it.
    #[serde(default)]
    pub link: Option<String>,
    /// Access lasts after the app closes.
    #[serde(default)]
    pub persistent: bool,
    #[serde(default)]
    pub name: Option<String>,
    /// iOS: the size of the dictionary files, for a copy.
    #[serde(default)]
    pub size: Option<u64>,
}

fn run<R: Runtime, T: serde::de::DeserializeOwned>(app: &AppHandle<R>, command: &str, args: impl Serialize) -> Result<T, String> {
    app.state::<FolderPicker<R>>()
        .0
        .run_mobile_plugin::<T>(command, args)
        .map_err(|error| error.to_string())
}

/// Shows the system folder picker. Blocks until a folder is chosen.
pub fn pick_folder<R: Runtime>(app: &AppHandle<R>) -> Result<Picked, String> {
    run(app, "pickFolder", Empty {})
}

#[derive(Serialize)]
struct LinkRequest<'a> {
    link: &'a str,
}

/// One file of a dictionary folder, listed through Android's document access.
#[cfg(target_os = "android")]
#[derive(Deserialize, Serialize, PartialEq)]
pub struct Listed {
    /// The path inside the chosen folder, with `/` between folder names.
    pub path: String,
    pub id: String,
    #[serde(default)]
    pub size: u64,
    /// When the file last changed, in milliseconds, if Android knows.
    #[serde(default)]
    pub modified: i64,
}

#[cfg(target_os = "android")]
#[derive(Deserialize, Serialize, PartialEq)]
pub struct Listing {
    #[serde(default)]
    pub name: String,
    pub files: Vec<Listed>,
}

/// The files of each folder that holds a dictionary, in the folder at `link`.
#[cfg(target_os = "android")]
pub fn list_folder<R: Runtime>(app: &AppHandle<R>, link: &str) -> Result<Listing, String> {
    let mut listing: Listing = run(app, "listFolder", LinkRequest { link })?;
    // In the same order each time, so two listings of an unchanged folder are equal.
    listing.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(listing)
}

/// Opens a listed file for reading. Returns its file descriptor, or `None` when Android
/// cannot give the app the file itself, such as for a file in cloud storage.
#[cfg(target_os = "android")]
pub fn open_document<R: Runtime>(app: &AppHandle<R>, link: &str, id: &str) -> Result<Option<i32>, String> {
    #[derive(Serialize)]
    struct OpenRequest<'a> {
        link: &'a str,
        id: &'a str,
    }
    #[derive(Deserialize)]
    struct Opened {
        fd: i32,
    }
    let opened: Opened = run(app, "openFile", OpenRequest { link, id })?;
    Ok((opened.fd >= 0).then_some(opened.fd))
}

/// Gives up the access to earlier folders, keeping only `keep`: on Android the folder
/// address, on iOS the folder's path.
pub fn release_folders<R: Runtime>(app: &AppHandle<R>, keep: Option<&str>) -> Result<(), String> {
    #[derive(Serialize)]
    struct Keep<'a> {
        keep: Option<&'a str>,
    }
    run::<R, serde::de::IgnoredAny>(app, "releaseFolders", Keep { keep }).map(|_| ())
}

/// The folder behind an iOS bookmark, made readable and with files that are only in iCloud
/// downloaded. `link` is a new bookmark when the old one is out of date.
#[cfg(target_os = "ios")]
#[derive(Deserialize)]
pub struct Resolved {
    pub path: String,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub name: String,
}

#[cfg(target_os = "ios")]
pub fn resolve_folder<R: Runtime>(app: &AppHandle<R>, link: &str) -> Result<Resolved, String> {
    run(app, "listFolder", LinkRequest { link })
}

/// Copies the dictionaries of the folder at `link` into `destination`. On iOS, an empty
/// `link` copies the folder chosen last.
pub fn copy_folder<R: Runtime>(app: &AppHandle<R>, link: &str, destination: &Path) -> Result<bool, String> {
    #[derive(Serialize)]
    struct CopyRequest<'a> {
        link: &'a str,
        destination: &'a str,
    }
    #[derive(Deserialize)]
    struct Copied {
        selected: bool,
    }
    let destination = destination.to_str().ok_or("Invalid import path")?;
    run::<R, Copied>(app, "copyFolder", CopyRequest { link, destination }).map(|copied| copied.selected)
}

/// Returns a word sent with "MDict-RT" in another app before the page was ready.
#[cfg(target_os = "android")]
pub async fn take_external_word<R: Runtime>(app: &AppHandle<R>) -> Result<Option<String>, String> {
    #[derive(Serialize)]
    struct Empty {}
    #[derive(Deserialize)]
    struct Taken {
        word: Option<String>,
    }

    app.state::<FolderPicker<R>>()
        .0
        .run_mobile_plugin_async::<Taken>("takeWord", Empty {})
        .await
        .map(|taken| taken.word)
        .map_err(|error| error.to_string())
}

/// Tells the text selection menu what is selected in the page, so it offers "Look up"
/// only for a single word.
pub async fn set_selection<R: Runtime>(app: &AppHandle<R>, text: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Selection<'a> {
        text: &'a str,
    }

    app.state::<FolderPicker<R>>()
        .0
        .run_mobile_plugin_async::<serde::de::IgnoredAny>("setSelection", Selection { text })
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "android")]
pub async fn focus_lookup<R: Runtime>(app: &AppHandle<R>, script: &str) -> Result<bool, String> {
    #[derive(Serialize)]
    struct FocusRequest<'a> {
        script: &'a str,
    }

    app.state::<FolderPicker<R>>()
        .0
        .run_mobile_plugin_async("focusLookup", FocusRequest { script })
        .await
        .map_err(|error| error.to_string())
}
