mod about;
#[cfg(desktop)]
mod archive_tools;
mod audio;
#[cfg(desktop)]
mod character_components;
mod files;
mod headwords;
mod library;
#[cfg(mobile)]
mod linked_folder;
mod mdict;
#[cfg(any(mobile, test))]
mod mobile_import;
#[cfg(desktop)]
mod online_sounds;
mod protocol;
mod search_key;
mod settings;
#[cfg(desktop)]
mod smaller_sounds;
mod word_cache;

use library::{Library, LibraryInfo, Match};
use settings::{Appearance, PortableStorage};
use serde::Serialize;
#[cfg(desktop)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Manager, State};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;

// ---------------------------------------------------------------------------
// MDict dictionary library
// ---------------------------------------------------------------------------

static LIBRARY: RwLock<Option<Arc<Library>>> = RwLock::new(None);
/// Counts library opens, so an older one that finishes later does not replace a newer one.
static OPENED: AtomicU64 = AtomicU64::new(0);
const SUPERSEDED: &str = "Another library was opened meanwhile.";

/// Makes a loaded library the current one, unless a newer open has started, then, in the
/// background until another library replaces it, saves the word lists of the dictionaries read
/// in full (for a quicker next start) and reads the `.mdd` files of its shown dictionaries.
fn store_library(loaded: Library, generation: u64) -> Result<(), String> {
    let library = Arc::new(loaded);
    {
        let mut current = LIBRARY.write().unwrap_or_else(|e| e.into_inner());
        if OPENED.load(Ordering::SeqCst) != generation {
            return Err(SUPERSEDED.into());
        }
        *current = Some(library.clone());
    }
    // Two threads: the word lists are saved without waiting for the pictures and sounds, which
    // can take long on a phone with large .mdd files, and might never finish before the app is
    // closed; the pictures and sounds do not wait for the lists either.
    let saving = library.clone();
    std::thread::spawn(move || saving.save_word_lists(|| OPENED.load(Ordering::SeqCst) == generation));
    std::thread::spawn(move || library.prepare_resources(|| OPENED.load(Ordering::SeqCst) == generation));
    Ok(())
}

fn library() -> Option<Arc<Library>> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).clone()
}


/// The dictionary folder chosen in a previous session, if any.
#[tauri::command]
fn saved_folder(storage: State<'_, PortableStorage>) -> Option<String> {
    storage
        .settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .folder
        .clone()
}

/// The individual files chosen in a previous session, if any.
#[cfg(desktop)]
#[tauri::command]
fn saved_files(storage: State<'_, PortableStorage>) -> Vec<String> {
    storage.settings.lock().unwrap_or_else(|e| e.into_inner()).files.clone()
}

#[tauri::command]
fn is_mobile_app() -> bool {
    cfg!(mobile)
}

/// Focuses the lookup field through the native webview so the keyboard can open.
/// At startup this is skipped when something else already has focus; with `always`,
/// as after Back, the field is focused anyway.
#[cfg(mobile)]
#[tauri::command]
async fn focus_startup_lookup(window: tauri::WebviewWindow, always: Option<bool>) -> Result<(), String> {
    let script = format!(
        r#"(() => {{
        const field = document.getElementById("dict-query");
        if (!field || document.documentElement.dataset.choosing === "true" ||
            (!{always} && document.activeElement !== document.body && document.activeElement !== field)) {{
            return false;
        }}
        field.focus();
        return document.activeElement === field;
    }})()"#,
        always = always.unwrap_or(false)
    );
    let script = script.as_str();

    #[cfg(target_os = "android")]
    {
        tauri_plugin_mdict_folder::focus_lookup(window.app_handle(), script)
            .await
            .map(|_| ())
    }
    #[cfg(target_os = "ios")]
    {
        window.eval(script).map_err(|error| error.to_string())
    }
}

/// The text selected in the page, for the system text selection menu.
#[cfg(mobile)]
#[tauri::command]
async fn selection_changed(app: AppHandle, text: String) {
    let text: String = text.chars().take(200).collect();
    let _ = tauri_plugin_mdict_folder::set_selection(&app, &text).await;
}

/// A word sent to MDict-RT from another app while MDict-RT was starting.
#[cfg(mobile)]
#[tauri::command]
async fn external_word(_app: AppHandle) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        tauri_plugin_mdict_folder::take_external_word(&_app).await.ok().flatten()
    }
    #[cfg(target_os = "ios")]
    {
        shared::PAGE_READY.store(true, std::sync::atomic::Ordering::SeqCst);
        shared::WORD.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

#[cfg(desktop)]
type ChosenFolder = String;
/// On phones, the folder to open, or an offer to copy a folder that cannot be read where it is.
#[cfg(mobile)]
type ChosenFolder = linked_folder::Choice;

/// Shows a folder picker and returns the chosen path.
#[tauri::command]
async fn choose_folder(
    _app: AppHandle,
    _storage: State<'_, PortableStorage>,
) -> Result<Option<ChosenFolder>, String> {
    #[cfg(mobile)]
    {
        let root = _storage.directory.clone();
        tauri::async_runtime::spawn_blocking(move || linked_folder::choose(&_app, &root))
            .await
            .map_err(|error| error.to_string())?
    }
    #[cfg(desktop)]
    {
        let mut dialog = _app
            .dialog()
            .file()
            .set_title("Select the folder that contains your MDict (.mdx) files");
        if let Some(folder) = saved_folder(_storage) {
            dialog = dialog.set_directory(folder);
        }
        Ok(dialog
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok())
            .map(|path| path.to_string_lossy().into_owned()))
    }
}

/// Copies the folder chosen last into the app's storage, when the user agreed to a copy.
#[cfg(mobile)]
#[tauri::command]
async fn copy_chosen_folder(app: AppHandle, storage: State<'_, PortableStorage>) -> Result<Option<String>, String> {
    let root = storage.directory.clone();
    let current = saved_folder(storage);
    tauri::async_runtime::spawn_blocking(move || linked_folder::copy(&app, &root, current.as_deref()))
        .await
        .map_err(|error| error.to_string())?
}

/// Phones: whether the folder changed since the library opened from its saved listing. The
/// page then opens the library again.
#[cfg(mobile)]
#[tauri::command]
async fn check_linked_folder(app: AppHandle, storage: State<'_, PortableStorage>) -> Result<bool, String> {
    let directory = storage.directory.clone();
    tauri::async_runtime::spawn_blocking(move || linked_folder::check(&app, &directory))
        .await
        .map_err(|error| error.to_string())
}

/// Shows a picker for individual dictionaries and returns the chosen paths.
#[cfg(desktop)]
#[tauri::command]
async fn choose_files(app: AppHandle, storage: State<'_, PortableStorage>) -> Result<Vec<String>, String> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Select one or more MDict (.mdx) files")
        .add_filter("MDict dictionaries", &["mdx", "MDX"]);
    let directory = {
        let settings = storage.settings.lock().unwrap_or_else(|e| e.into_inner());
        settings
            .files
            .first()
            .and_then(|file| Some(std::path::Path::new(file).parent()?.to_path_buf()))
            .or_else(|| settings.folder.as_ref().map(PathBuf::from))
    };
    if let Some(directory) = directory {
        dialog = dialog.set_directory(directory);
    }
    Ok(dialog
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|path| path.into_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
        .collect())
}

#[derive(Serialize)]
struct OpenFolderResponse {
    #[serde(flatten)]
    library: LibraryInfo,
    dictionary_order: Vec<String>,
    hidden_dictionaries: Vec<String>,
    /// The folder that was opened. On iOS it can differ from the one asked for, when the
    /// folder was moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    /// Phones: the name of a folder read where it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_name: Option<String>,
}

/// The dictionaries hidden in Settings for this library, hidden in `library` too.
fn hide_saved(storage: &PortableStorage, key: &str, library: &Library) -> Vec<String> {
    let settings = storage.settings.lock().unwrap_or_else(|e| e.into_inner());
    let hidden = settings.hidden_dictionaries.get(key).cloned().unwrap_or_default();
    library.hide_files(&hidden);
    hidden
}

/// Loads every dictionary in `path` and remembers the folder for next time.
#[tauri::command]
async fn open_folder(
    _app: AppHandle,
    storage: State<'_, PortableStorage>,
    path: String,
) -> Result<OpenFolderResponse, String> {
    let generation = OPENED.fetch_add(1, Ordering::SeqCst) + 1;
    let folding = storage.settings.lock().unwrap_or_else(|e| e.into_inner()).appearance.folding();
    #[cfg(desktop)]
    let (loaded, path, folder_name) = {
        let folder = PathBuf::from(&path);
        let loaded = tauri::async_runtime::spawn_blocking(move || Library::load(&folder, folding))
            .await
            .map_err(|e| e.to_string())??;
        (loaded, path, None)
    };
    // The chosen folder is read where it is, or from a copy (linked_folder.rs).
    #[cfg(mobile)]
    let (loaded, opening) = {
        let app = _app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let storage = app.state::<PortableStorage>();
            let opening = linked_folder::prepare(&app, &storage, &path)?;
            Library::load(&opening.folder, folding).map(|loaded| (loaded, opening))
        })
        .await
        .map_err(|e| e.to_string())??
    };
    #[cfg(mobile)]
    let (path, folder_name) = (opening.folder.to_string_lossy().into_owned(), linked_folder::name(&opening));
    if OPENED.load(Ordering::SeqCst) != generation {
        return Err(SUPERSEDED.into());
    }
    let library_info = loaded.info();
    #[cfg(mobile)]
    if library_info.dictionaries.is_empty() {
        return Err(format!("No readable dictionaries in the selected folder. {}", library_info.errors.join("\n")));
    }
    #[cfg(mobile)]
    let previous = linked_folder::remember(&storage, &opening);
    let remembered = storage.remember(&order_key(&path), Some(path.clone()), Vec::new());
    #[cfg(mobile)]
    if let Err(error) = &remembered {
        linked_folder::forget(&storage, previous);
        return Err(error.clone());
    }
    let dictionary_order = remembered?;
    let hidden_dictionaries = hide_saved(&storage, &order_key(&path), &loaded);
    store_library(loaded, generation)?;
    #[cfg(mobile)]
    linked_folder::clean_up(_app, storage.directory.clone(), opening, previous);
    Ok(OpenFolderResponse { library: library_info, dictionary_order, hidden_dictionaries, folder: Some(path), folder_name })
}

/// Loads the chosen `.mdx` files with the resources beside them, and remembers them for next time.
#[cfg(desktop)]
#[tauri::command]
async fn open_files(
    storage: State<'_, PortableStorage>,
    paths: Vec<String>,
) -> Result<OpenFolderResponse, String> {
    let files = paths.iter().map(PathBuf::from).collect();
    let generation = OPENED.fetch_add(1, Ordering::SeqCst) + 1;
    let folding = storage.settings.lock().unwrap_or_else(|e| e.into_inner()).appearance.folding();
    let loaded = tauri::async_runtime::spawn_blocking(move || Library::load_files(files, folding))
        .await
        .map_err(|e| e.to_string())??;
    if OPENED.load(Ordering::SeqCst) != generation {
        return Err(SUPERSEDED.into());
    }
    let library_info = loaded.info();
    let folder = saved_folder(storage.clone());
    // The page saves the order of individual files under this name.
    let dictionary_order = storage.remember("Selected files", folder, paths)?;
    let hidden_dictionaries = hide_saved(&storage, "Selected files", &loaded);
    store_library(loaded, generation)?;
    Ok(OpenFolderResponse { library: library_info, dictionary_order, hidden_dictionaries, folder: None, folder_name: None })
}

#[tauri::command]
fn get_appearance(storage: State<'_, PortableStorage>) -> Appearance {
    storage.settings.lock().unwrap_or_else(|e| e.into_inner()).appearance.clone()
}

#[tauri::command]
fn get_history(storage: State<'_, PortableStorage>) -> settings::SavedHistory {
    storage.history()
}

#[tauri::command]
fn save_history(storage: State<'_, PortableStorage>, words: Vec<String>, pinned: Vec<String>) -> Result<(), String> {
    storage.save_history(words, pinned)
}

#[tauri::command]
fn save_preferences(
    storage: State<'_, PortableStorage>,
    appearance: Appearance,
    folder: Option<String>,
    files: Vec<String>,
    hidden: Option<Vec<String>>,
) -> Result<(), String> {
    if !matches!(appearance.text_size, 13 | 15 | 18 | 22) {
        return Err("Invalid reading text size.".into());
    }
    if !settings::COLORS.contains(&appearance.color.as_str()) {
        return Err("Invalid theme colour.".into());
    }
    let mut settings = storage.settings.lock().unwrap_or_else(|e| e.into_inner());
    let previous_appearance = std::mem::replace(&mut settings.appearance, appearance);
    let previous_orders = settings.dictionary_orders.clone();
    let previous_hidden = settings.hidden_dictionaries.clone();
    // Turning the history off forgets the saved words.
    let previous_history = if settings.appearance.keep_history { Vec::new() } else { std::mem::take(&mut settings.history) };
    if let Some(key) = folder.as_deref().map(order_key) {
        // The mobile app has one library, so orders saved for earlier imports are dropped.
        if cfg!(mobile) {
            settings.dictionary_orders.retain(|saved, _| *saved == key);
            settings.hidden_dictionaries.retain(|saved, _| *saved == key);
        }
        match hidden {
            Some(hidden) if !hidden.is_empty() => {
                settings.hidden_dictionaries.insert(key.clone(), hidden);
            }
            _ => {
                settings.hidden_dictionaries.remove(&key);
            }
        }
        settings.dictionary_orders.insert(key, files);
    }
    if let Err(error) = storage.save(&settings) {
        settings.appearance = previous_appearance;
        settings.dictionary_orders = previous_orders;
        settings.hidden_dictionaries = previous_hidden;
        if !previous_history.is_empty() {
            settings.history = previous_history;
        }
        return Err(error);
    }
    Ok(())
}

/// Hides the dictionaries with these ids in the open library, after Settings are saved.
#[tauri::command]
fn set_hidden_dictionaries(ids: Vec<usize>) {
    if let Some(library) = library() {
        library.set_hidden(&ids);
    }
}

/// The name a folder's dictionary order is saved under. Each mobile import is a new
/// private copy of the folder, so the mobile app keeps a single order.
fn order_key(folder: &str) -> String {
    if cfg!(mobile) { "Imported folder".into() } else { folder.into() }
}

/// Headwords starting with `prefix`, from every dictionary or only `dictionary`.
#[tauri::command]
async fn suggest_words(prefix: String, limit: Option<usize>, dictionary: Option<usize>, anywhere: Option<bool>) -> Vec<String> {
    let anywhere = anywhere.unwrap_or(false);
    in_background(move |lib| lib.suggest(&prefix, limit.unwrap_or(200).min(1000), dictionary, anywhere)).await
}

/// Words before or after `from` in the word index, for scrolling it.
#[tauri::command]
async fn browse_words(from: String, forward: bool, limit: Option<usize>, dictionary: Option<usize>) -> Vec<String> {
    in_background(move |lib| lib.browse(&from, forward, limit.unwrap_or(100).min(500), dictionary)).await
}

/// The groups of the word index under `prefix`, with the number of words in each.
#[tauri::command]
async fn index_groups(prefix: String, dictionary: Option<usize>) -> Vec<(String, usize)> {
    in_background(move |lib| lib.groups(&prefix, dictionary)).await
}

#[tauri::command]
async fn similar_words(word: String, limit: Option<usize>) -> Vec<String> {
    in_background(move |lib| lib.similar(&word, limit.unwrap_or(8).min(50))).await
}

#[tauri::command]
async fn lookup_word(word: String, also: Option<Vec<String>>) -> Vec<Match> {
    // At most a few other words, such as English base forms, are looked up with it.
    let also: Vec<String> = also.unwrap_or_default().into_iter().take(12).collect();
    in_background(move |lib| lib.lookup_with(&word, &also)).await
}

/// Runs work that reads dictionary files on a blocking thread, keeping the async
/// command threads free. Without a library, the result is empty.
async fn in_background<T: Default + Send + 'static>(work: impl FnOnce(&Library) -> T + Send + 'static) -> T {
    tauri::async_runtime::spawn_blocking(move || library().map(|lib| work(&lib)).unwrap_or_default())
        .await
        .unwrap_or_default()
}


#[tauri::command]
fn set_window_on_top(_window: tauri::WebviewWindow, _enabled: bool) -> Result<(), String> {
    #[cfg(mobile)]
    return Err("Window pinning is available on desktop.".into());
    #[cfg(desktop)]
    _window
        .set_always_on_top(_enabled)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn hide_to_tray(_window: tauri::WebviewWindow) -> Result<(), String> {
    #[cfg(mobile)]
    return Err("The system tray is available on desktop.".into());
    #[cfg(desktop)]
    {
        if _window.app_handle().tray_by_id("dictionary").is_none() {
            return Err("The system tray is unavailable.".into());
        }
        _window.hide().map_err(|error| error.to_string())
    }
}

#[cfg(desktop)]
fn show_dictionary_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg(desktop)]
fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let show = MenuItem::with_id(app, "show_dictionary", "Show MDict-RT", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit_dictionary", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("dictionary")
        .tooltip("MDict-RT")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if matches!(event, TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }) {
                show_dictionary_window(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show_dictionary" => show_dictionary_window(app),
            "quit_dictionary" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Text shared to MDict-RT on iOS. The Share extension opens the app with
/// `mdictrt://lookup?word=…`.
#[cfg(any(target_os = "ios", test))]
mod shared {
    /// The word in a `mdictrt://lookup?word=…` link. Shared text can be a whole passage,
    /// so only its first line is used.
    pub fn word(urls: &[tauri::Url]) -> Option<String> {
        let text = urls
            .iter()
            .filter(|url| url.scheme() == "mdictrt" && url.host_str() == Some("lookup"))
            .find_map(|url| url.query_pairs().find(|(key, _)| key == "word").map(|(_, word)| word.into_owned()))?;
        let word: String = text.lines().next().unwrap_or("").trim().chars().take(200).collect();
        (!word.is_empty()).then_some(word)
    }

    #[cfg(target_os = "ios")]
    pub use ios::*;

    #[cfg(target_os = "ios")]
    mod ios {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Mutex;
        use tauri::{AppHandle, Manager};

        /// Set once the page has asked for a waiting word, so later words go straight to it.
        pub static PAGE_READY: AtomicBool = AtomicBool::new(false);
        /// A word shared while the page was still starting.
        pub static WORD: Mutex<Option<String>> = Mutex::new(None);

        pub fn open(app: &AppHandle, urls: &[tauri::Url]) {
            let Some(word) = super::word(urls) else { return };
            if PAGE_READY.load(Ordering::SeqCst) {
                if let (Some(window), Ok(quoted)) = (app.get_webview_window("main"), serde_json::to_string(&word)) {
                    let _ = window.eval(format!("window.mdictExternalLookup?.({quoted})"));
                    return;
                }
            }
            *WORD.lock().unwrap_or_else(|e| e.into_inner()) = Some(word);
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn reads_shared_words() {
            let url = |text: &str| vec![tauri::Url::parse(text).unwrap()];
            assert_eq!(super::word(&url("mdictrt://lookup?word=caf%C3%A9")).as_deref(), Some("café"));
            assert_eq!(super::word(&url("mdictrt://lookup?word=%20first%0Asecond")).as_deref(), Some("first"));
            assert_eq!(super::word(&url("mdictrt://lookup?word=%20%20")), None);
            // The Share extension encodes "+", which form data would read as a space.
            assert_eq!(super::word(&url("mdictrt://lookup?word=C%2B%2B")).as_deref(), Some("C++"));
            assert_eq!(super::word(&url("mdictrt://other?word=x")), None);
            assert_eq!(super::word(&url("https://lookup/?word=x")), None);
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_dialog::init());
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_mdict_folder::init());
    builder
        .setup(|app| {
            #[cfg(desktop)]
            {
                // Settings are kept beside the app. An installed copy may be in a folder the user
                // cannot write to, such as Program Files: it then uses the user's app data folder.
                let storage = match PortableStorage::open_desktop() {
                    Ok(storage) => storage,
                    Err(error) => {
                        eprintln!("{error}; using the app data folder instead.");
                        PortableStorage::open(app.path().app_data_dir()?)?
                    }
                };
                let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?;
                #[cfg(not(target_os = "macos"))]
                let window = window.data_directory(storage.directory.join("webview"));
                #[cfg(target_os = "macos")]
                let window = window.incognito(true);
                word_cache::use_folder(storage.directory.join("word-lists"));
                app.manage(storage);
                window.build()?;
                if let Err(error) = create_tray(app.handle()) {
                    eprintln!("Could not create the system tray icon: {error}");
                }
            }
            #[cfg(mobile)]
            {
                let directory = app.path().app_data_dir()?;
                let mut storage = PortableStorage::open(directory.clone())?;
                let settings = storage.settings.get_mut().unwrap_or_else(|e| e.into_inner());
                // A folder read where it is is checked when it opens; a copy is checked here.
                if !settings.linked.as_ref().is_some_and(|linked| settings.folder.as_ref() == Some(&linked.path)) {
                    settings.linked = None;
                    settings.folder = mobile_import::restore(&directory, settings.folder.as_deref())
                        .map(|path| path.to_string_lossy().into_owned());
                }
                // Kept with the app's cache, which the system may clear: the lists are made again.
                word_cache::use_folder(app.path().app_cache_dir().unwrap_or_else(|_| directory.join("cache")).join("word-lists"));
                app.manage(storage);
                tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?.build()?;
            }
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("mdict", |_ctx, request, responder| {
            tauri::async_runtime::spawn_blocking(move || {
                // Dictionary Tools' sound finder, made when a sound download starts.
                #[cfg(desktop)]
                if request.uri().path() == "/sound-finder" {
                    return responder.respond(online_sounds::sound_finder_page());
                }
                responder.respond(protocol::serve_resource(
                    library().as_deref(),
                    request.uri().path(),
                    request.uri().query(),
                ))
            });
        })
        .invoke_handler(tauri::generate_handler!(
            about::app_version,
            about::open_project_page,
            #[cfg(desktop)]
            archive_tools::pick_archive_path,
            #[cfg(desktop)]
            archive_tools::create_archive,
            #[cfg(desktop)]
            archive_tools::extract_archive,
            #[cfg(desktop)]
            archive_tools::open_archive_project,
            #[cfg(desktop)]
            online_sounds::scan_online_sounds,
            #[cfg(desktop)]
            online_sounds::prepare_sound_finder,
            #[cfg(desktop)]
            online_sounds::download_online_sounds,
            #[cfg(desktop)]
            online_sounds::cancel_online_sounds,
            #[cfg(desktop)]
            online_sounds::write_changed_copy,
            #[cfg(desktop)]
            smaller_sounds::count_sounds,
            #[cfg(desktop)]
            smaller_sounds::make_sounds_smaller,
            #[cfg(desktop)]
            smaller_sounds::cancel_smaller_sounds,
            is_mobile_app,
            #[cfg(desktop)]
            character_components::search_components,
            #[cfg(desktop)]
            character_components::get_keyboard,
            #[cfg(desktop)]
            character_components::decompose,
            saved_folder,
            #[cfg(mobile)]
            focus_startup_lookup,
            #[cfg(mobile)]
            external_word,
            #[cfg(mobile)]
            selection_changed,
            choose_folder,
            #[cfg(mobile)]
            copy_chosen_folder,
            #[cfg(mobile)]
            check_linked_folder,
            open_folder,
            #[cfg(desktop)]
            saved_files,
            #[cfg(desktop)]
            choose_files,
            #[cfg(desktop)]
            open_files,
            get_appearance,
            save_preferences,
            get_history,
            save_history,
            set_hidden_dictionaries,
            suggest_words,
            browse_words,
            index_groups,
            similar_words,
            lookup_word,
            set_window_on_top,
            hide_to_tray
        ))
        .build(tauri::generate_context!())
        .expect("error while running MDict-RT")
        .run(|_app, _event| {
            #[cfg(target_os = "ios")]
            if let tauri::RunEvent::Opened { urls } = &_event {
                shared::open(_app, urls);
            }
        });
}
