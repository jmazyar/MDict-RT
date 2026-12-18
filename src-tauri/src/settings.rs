//! Settings kept between sessions, in settings.json: next to the app on desktop
//! (portable), and in the app's data folder on phones.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Appearance {
    pub(crate) dark: bool,
    pub(crate) text_size: u8,
    pub(crate) show_filenames: bool,
    /// Tapping a word in a definition looks it up.
    pub(crate) tap_lookup: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { dark: false, text_size: 15, show_filenames: false, tap_lookup: false }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Settings {
    pub(crate) folder: Option<String>,
    /// Individually chosen `.mdx` files. When present, they are opened instead of `folder`.
    #[serde(default)]
    pub(crate) files: Vec<String>,
    #[serde(default)]
    pub(crate) dictionary_orders: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub(crate) appearance: Appearance,
}

pub(crate) struct PortableStorage {
    pub(crate) directory: PathBuf,
    pub(crate) settings: Mutex<Settings>,
}

impl PortableStorage {
    #[cfg(desktop)]
    pub(crate) fn open_desktop() -> std::io::Result<Self> {
        let exe = std::env::current_exe()?;
        // AppImage runs the binary from a read-only mount. Use the launcher's path.
        #[cfg(target_os = "linux")]
        let exe = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or(exe);
        let adjacent = exe.with_file_name("M Dict");
        let mut storage = Self::open(exe.with_file_name("mdict-data"))?;
        let settings = storage.settings.get_mut().unwrap_or_else(|e| e.into_inner());
        if settings.folder.is_none() && adjacent.is_dir() {
            settings.folder = Some(adjacent.to_string_lossy().into_owned());
        }
        Ok(storage)
    }

    pub(crate) fn open(directory: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&directory).map_err(|error| {
            std::io::Error::new(error.kind(), format!("Could not create {}: {error}", directory.display()))
        })?;
        let settings: Settings = match std::fs::read_to_string(directory.join("settings.json")) {
            Ok(text) => serde_json::from_str(&text)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            directory,
            settings: Mutex::new(settings),
        })
    }

    /// Remembers the opened library and returns the dictionary order saved under `key`.
    pub(crate) fn remember(&self, key: &str, folder: Option<String>, files: Vec<String>) -> Result<Vec<String>, String> {
        let mut settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let previous_folder = std::mem::replace(&mut settings.folder, folder);
        let previous_files = std::mem::replace(&mut settings.files, files);
        if let Err(error) = self.save(&settings) {
            settings.folder = previous_folder;
            settings.files = previous_files;
            return Err(error);
        }
        Ok(settings.dictionary_orders.get(key).cloned().unwrap_or_default())
    }

    pub(crate) fn save(&self, settings: &Settings) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
        let temp = self.directory.join(format!("settings-{}.tmp", std::process::id()));
        std::fs::write(&temp, text)
            .and_then(|()| std::fs::rename(&temp, self.directory.join("settings.json")))
            .map_err(|error| {
                let _ = std::fs::remove_file(temp);
                format!("Could not save settings in {}: {error}", self.directory.display())
            })
    }
}
