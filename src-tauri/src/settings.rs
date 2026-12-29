//! Settings kept between sessions, in settings.json: next to the app on desktop
//! (portable), and in the app's data folder on phones.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Appearance {
    pub(crate) dark: bool,
    /// The theme's colour, one of `COLORS`; green by default.
    pub(crate) color: String,
    pub(crate) text_size: u8,
    pub(crate) show_filenames: bool,
    /// Tapping a word in a definition looks it up.
    pub(crate) tap_lookup: bool,
    /// Settings lists the dictionaries under folder headings, or as plain filenames.
    pub(crate) group_folders: bool,
    /// The dictionary opened first, by its file as the library lists it; empty for the first
    /// dictionary with the word.
    pub(crate) open_first: String,
    /// While the app stays open, a new word opens the dictionary opened last, when it has
    /// the word.
    pub(crate) open_last: bool,
    /// What searches ignore (search_key.rs): quotes, dots, hyphens and other punctuation;
    /// accents; Traditional or Simplified Chinese characters.
    pub(crate) ignore_punctuation: bool,
    pub(crate) ignore_accents: bool,
    pub(crate) chinese_variants: bool,
    /// A word's English base forms (running → run) are shown with its own entries; a word with
    /// no entry gets similar spellings. Base forms and Chinese characters are off by default.
    pub(crate) base_forms: bool,
    pub(crate) similar_spellings: bool,
    /// The word index search also lists headwords that contain the typed text after their
    /// start ("run" finds "outrun"). Off by default.
    pub(crate) search_anywhere: bool,
    /// The words looked up are kept in `Settings::history` for the next start. On by
    /// default; turning it off forgets them.
    pub(crate) keep_history: bool,
}

/// The theme colours Settings offers, each in a light and a dark version.
pub(crate) const COLORS: [&str; 6] = ["green", "teal", "blue", "purple", "rose", "orange"];

impl Appearance {
    /// What searches ignore, fixed when a library opens.
    pub(crate) fn folding(&self) -> crate::search_key::Folding {
        crate::search_key::Folding {
            punctuation: self.ignore_punctuation,
            accents: self.ignore_accents,
            chinese: self.chinese_variants,
        }
    }
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            dark: false,
            color: "green".into(),
            text_size: 15,
            show_filenames: true,
            tap_lookup: false,
            group_folders: true,
            open_first: String::new(),
            open_last: true,
            ignore_punctuation: true,
            ignore_accents: true,
            chinese_variants: false,
            base_forms: false,
            similar_spellings: true,
            search_anywhere: false,
            keep_history: true,
        }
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
    /// Dictionaries hidden in Settings, by library like `dictionary_orders`.
    #[serde(default)]
    pub(crate) hidden_dictionaries: HashMap<String, Vec<String>>,
    /// Phones: the chosen folder, read where it is, when `folder` is its path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) linked: Option<LinkedFolder>,
    /// The words looked up, oldest first, when `Appearance::keep_history` is on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) history: Vec<String>,
    /// Words pinned in History, newest first. They stay until removed by hand: Clear all, a
    /// full history and turning `keep_history` off leave them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) pinned_history: Vec<String>,
}

/// The saved history and pinned words, for the app at its start.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct SavedHistory {
    pub(crate) words: Vec<String>,
    pub(crate) pinned: Vec<String>,
}

/// The most words the history keeps; older ones are dropped.
pub(crate) const HISTORY_LIMIT: usize = 500;

/// A folder the phone app reads where it is: through Android's document access, or through
/// a bookmark on iOS that keeps access to the folder between starts.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct LinkedFolder {
    /// The Android folder address, or the iOS bookmark.
    pub(crate) link: String,
    /// Where the library is loaded from.
    pub(crate) path: String,
    /// The folder's name, shown in the app.
    #[serde(default)]
    pub(crate) name: String,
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
        let failed = |error: std::io::Error| {
            std::io::Error::new(error.kind(), format!("Could not use {}: {error}", directory.display()))
        };
        std::fs::create_dir_all(&directory).map_err(failed)?;
        // A folder that exists but is read-only would only fail later, when saving.
        let probe = directory.join(format!("write-test-{}.tmp", std::process::id()));
        std::fs::write(&probe, b"").map_err(failed)?;
        let _ = std::fs::remove_file(&probe);
        let path = directory.join("settings.json");
        let settings: Settings = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                // A damaged or hand-edited file must not stop the app from starting. It is kept
                // beside the new one, so nothing is lost.
                eprintln!("{} is not valid ({error}); starting with default settings.", path.display());
                let _ = std::fs::rename(&path, directory.join("settings.json.bad"));
                Settings::default()
            }),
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

    /// The saved history (nothing when it is not kept) and the pinned words.
    pub(crate) fn history(&self) -> SavedHistory {
        let settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        SavedHistory {
            words: if settings.appearance.keep_history { settings.history.clone() } else { Vec::new() },
            pinned: settings.pinned_history.clone(),
        }
    }

    /// Saves the history, when it is kept, and the pinned words, always: at most
    /// `HISTORY_LIMIT` of each (the newest), each word at most 200 characters.
    pub(crate) fn save_history(&self, mut words: Vec<String>, mut pinned: Vec<String>) -> Result<(), String> {
        let mut settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        if !settings.appearance.keep_history {
            words.clear();
        }
        let usable = |word: &String| !word.trim().is_empty() && word.chars().count() <= 200;
        words.retain(usable);
        words.drain(..words.len().saturating_sub(HISTORY_LIMIT));
        pinned.retain(usable);
        pinned.truncate(HISTORY_LIMIT);
        if settings.history == words && settings.pinned_history == pinned {
            return Ok(());
        }
        let previous = std::mem::replace(&mut settings.history, words);
        let previous_pinned = std::mem::replace(&mut settings.pinned_history, pinned);
        if let Err(error) = self.save(&settings) {
            settings.history = previous;
            settings.pinned_history = previous_pinned;
            return Err(error);
        }
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_from_before_the_theme_colours_open_green() {
        let appearance: Appearance = serde_json::from_str(r#"{ "dark": true }"#).unwrap();
        assert!(appearance.dark);
        assert_eq!(appearance.color, "green");
        assert!(COLORS.contains(&Appearance::default().color.as_str()));
    }

    #[test]
    fn starts_with_defaults_when_the_settings_file_is_damaged() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{ \"folder\": 3").unwrap();
        let storage = PortableStorage::open(dir.clone()).unwrap();
        assert!(storage.settings.lock().unwrap().folder.is_none());
        assert_eq!(std::fs::read_to_string(dir.join("settings.json.bad")).unwrap(), "{ \"folder\": 3");
        assert!(storage.remember("x", Some("/dicts".into()), Vec::new()).is_ok());
        let reopened = PortableStorage::open(dir.clone()).unwrap();
        assert_eq!(reopened.settings.lock().unwrap().folder.as_deref(), Some("/dicts"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keeps_the_history_only_when_asked() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-history-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = PortableStorage::open(dir.clone()).unwrap();
        let mut words: Vec<String> = (0..HISTORY_LIMIT + 2).map(|n| format!("word {n}")).collect();
        words.push(" ".into());
        storage.save_history(words, vec!["pinned".into()]).unwrap();
        let reopened = PortableStorage::open(dir.clone()).unwrap();
        let kept = reopened.history().words;
        assert_eq!(kept.len(), HISTORY_LIMIT);
        assert_eq!(kept.first().map(String::as_str), Some("word 2"));
        assert_eq!(kept.last().map(String::as_str), Some(&*format!("word {}", HISTORY_LIMIT + 1)));

        // Pinned words stay with the history turned off.
        reopened.settings.lock().unwrap().appearance.keep_history = false;
        assert!(reopened.history().words.is_empty());
        assert_eq!(reopened.history().pinned, ["pinned"]);
        reopened.save_history(vec!["one".into()], vec!["pinned".into(), "two".into()]).unwrap();
        assert!(reopened.settings.lock().unwrap().history.is_empty());
        assert_eq!(reopened.history().pinned, ["pinned", "two"]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
