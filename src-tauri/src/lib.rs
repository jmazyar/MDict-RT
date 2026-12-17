#[cfg(desktop)]
mod archive_tools;
mod audio;
#[cfg(desktop)]
mod character_components;
mod library;
mod mdict;
#[cfg(any(mobile, test))]
mod mobile_import;

use library::{Definition, Library, LibraryInfo};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tauri::{AppHandle, Manager, State};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;

// ---------------------------------------------------------------------------
// MDict dictionary library
// ---------------------------------------------------------------------------

static LIBRARY: RwLock<Option<Arc<Library>>> = RwLock::new(None);

fn library() -> Option<Arc<Library>> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
struct Appearance {
    dark: bool,
    text_size: u8,
    show_filenames: bool,
    /// Tapping a word in a definition looks it up.
    tap_lookup: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { dark: false, text_size: 15, show_filenames: false, tap_lookup: false }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    folder: Option<String>,
    /// Individually chosen `.mdx` files. When present, they are opened instead of `folder`.
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    dictionary_orders: HashMap<String, Vec<String>>,
    #[serde(default)]
    appearance: Appearance,
}

struct PortableStorage {
    directory: PathBuf,
    settings: Mutex<Settings>,
}

impl PortableStorage {
    #[cfg(desktop)]
    fn open_desktop() -> std::io::Result<Self> {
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

    fn open(directory: PathBuf) -> std::io::Result<Self> {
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
    fn remember(&self, key: &str, folder: Option<String>, files: Vec<String>) -> Result<Vec<String>, String> {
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

    fn save(&self, settings: &Settings) -> Result<(), String> {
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
#[cfg(mobile)]
#[tauri::command]
async fn focus_startup_lookup(window: tauri::WebviewWindow) -> Result<(), String> {
    const FOCUS: &str = r#"(() => {
        const field = document.getElementById("dict-query");
        if (!field || document.getElementById("choose-folder").disabled ||
            (document.activeElement !== document.body && document.activeElement !== field)) {
            return false;
        }
        field.focus();
        return document.activeElement === field;
    })()"#;

    #[cfg(target_os = "android")]
    {
        tauri_plugin_mdict_folder::focus_lookup(window.app_handle(), FOCUS)
            .await
            .map(|_| ())
    }
    #[cfg(target_os = "ios")]
    {
        window.eval(FOCUS).map_err(|error| error.to_string())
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

/// Shows a folder picker and returns the chosen path.
#[tauri::command]
async fn choose_folder(
    _app: AppHandle,
    _storage: State<'_, PortableStorage>,
) -> Result<Option<String>, String> {
    #[cfg(mobile)]
    {
        let root = _storage.directory.clone();
        let current = saved_folder(_storage);
        tauri::async_runtime::spawn_blocking(move || {
            mobile_import::import(&root, current.as_deref(), |destination| {
                tauri_plugin_mdict_folder::copy_selected(&_app, destination)
            })
            .map(|path| path.map(|path| path.to_string_lossy().into_owned()))
        })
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
}

/// Loads every dictionary in `path` and remembers the folder for next time.
#[tauri::command]
async fn open_folder(
    storage: State<'_, PortableStorage>,
    path: String,
) -> Result<OpenFolderResponse, String> {
    let folder = PathBuf::from(&path);
    #[cfg(mobile)]
    if !mobile_import::is_library(&storage.directory, &folder) {
        return Err("Choose a dictionary folder to open it on this device.".into());
    }
    let loaded = tauri::async_runtime::spawn_blocking(move || Library::load(&folder))
        .await
        .map_err(|e| e.to_string())??;
    let library_info = loaded.info();
    #[cfg(mobile)]
    if library_info.dictionaries.is_empty() {
        return Err(format!("No readable dictionaries in the selected folder. {}", library_info.errors.join("\n")));
    }
    let dictionary_order = storage.remember(&path, Some(path.clone()), Vec::new())?;
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(loaded));
    Ok(OpenFolderResponse { library: library_info, dictionary_order })
}

/// Loads the chosen `.mdx` files with the resources beside them, and remembers them for next time.
#[cfg(desktop)]
#[tauri::command]
async fn open_files(
    storage: State<'_, PortableStorage>,
    paths: Vec<String>,
) -> Result<OpenFolderResponse, String> {
    let files = paths.iter().map(PathBuf::from).collect();
    let loaded = tauri::async_runtime::spawn_blocking(move || Library::load_files(files))
        .await
        .map_err(|e| e.to_string())??;
    let library_info = loaded.info();
    let folder = saved_folder(storage.clone());
    // The page saves the order of individual files under this name.
    let dictionary_order = storage.remember("Selected files", folder, paths)?;
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(loaded));
    Ok(OpenFolderResponse { library: library_info, dictionary_order })
}

#[tauri::command]
fn get_appearance(storage: State<'_, PortableStorage>) -> Appearance {
    storage.settings.lock().unwrap_or_else(|e| e.into_inner()).appearance
}

#[tauri::command]
fn save_preferences(
    storage: State<'_, PortableStorage>,
    appearance: Appearance,
    folder: Option<String>,
    files: Vec<String>,
) -> Result<(), String> {
    if !matches!(appearance.text_size, 13 | 15 | 18 | 22) {
        return Err("Invalid reading text size.".into());
    }
    let mut settings = storage.settings.lock().unwrap_or_else(|e| e.into_inner());
    let previous_appearance = std::mem::replace(&mut settings.appearance, appearance);
    let previous_order = folder.as_ref().and_then(|path| settings.dictionary_orders.insert(path.clone(), files));
    if let Err(error) = storage.save(&settings) {
        settings.appearance = previous_appearance;
        if let Some(path) = folder {
            if let Some(order) = previous_order {
                settings.dictionary_orders.insert(path, order);
            } else {
                settings.dictionary_orders.remove(&path);
            }
        }
        return Err(error);
    }
    Ok(())
}

#[tauri::command]
async fn suggest_words(prefix: String, limit: Option<usize>) -> Vec<String> {
    library()
        .map(|lib| lib.suggest(&prefix, limit.unwrap_or(200).min(1000)))
        .unwrap_or_default()
}

#[tauri::command]
async fn similar_words(word: String, limit: Option<usize>) -> Vec<String> {
    library()
        .map(|lib| lib.similar(&word, limit.unwrap_or(8).min(50)))
        .unwrap_or_default()
}

#[tauri::command]
async fn lookup_word(word: String) -> Vec<Definition> {
    library().map(|lib| lib.lookup(&word)).unwrap_or_default()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((high * 16 + low) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime_type(path: &str) -> &'static str {
    let extension = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

// Dictionary scripts run in an opaque-origin frame, with access to local
// dictionary resources. Keep this policy separate from the app's own CSP.
const ENTRY_CSP: &str = "sandbox allow-scripts; default-src 'none'; \
    script-src 'unsafe-inline' mdict: http://mdict.localhost; \
    style-src 'unsafe-inline' mdict: http://mdict.localhost; \
    img-src data: blob: mdict: http://mdict.localhost; \
    font-src data: mdict: http://mdict.localhost; \
    media-src blob: data: mdict: http://mdict.localhost; \
    connect-src mdict: http://mdict.localhost; object-src 'none'; form-action 'none'; \
    base-uri mdict: http://mdict.localhost";

fn entry_document(html: &str) -> String {
    static ROOT_URL: OnceLock<regex::Regex> = OnceLock::new();
    static FILE_URL: OnceLock<regex::Regex> = OnceLock::new();
    // Keep root-relative and legacy file:// resource attributes inside the dictionary.
    let root_url = ROOT_URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)(\b(?:src|href)\s*=\s*["'])/([^/])"#).unwrap()
    });
    let file_url = FILE_URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)([\s<](?:src|href|poster|background)\s*=\s*["']?)file:/+"#).unwrap()
    });
    let html = root_url.replace_all(html, "${1}${2}");
    let html = file_url.replace_all(&html, "${1}./");
    format!(
        "{}{}{}",
        include_str!("entry-frame.html"),
        html,
        "</body></html>"
    )
}

/// Serves `mdict://localhost/<dictionary id>/<resource path>`: files next to
/// the `.mdx` file first, then resources stored in its `.mdd` files.
/// A query on the dictionary root serves a definition or About page.
fn serve_resource(
    library: Option<&Library>,
    uri_path: &str,
    query: Option<&str>,
) -> tauri::http::Response<Vec<u8>> {
    let decoded = percent_decode(uri_path.trim_start_matches('/'));
    let found = decoded.split_once('/').and_then(|(id, path)| {
        let id = id.parse::<usize>().ok()?;
        let library = library?;
        if path.is_empty() {
            let query = query?;
            let html = if query == "about" {
                library.about(id)?
            } else {
                let word = percent_decode(query.strip_prefix("entry=")?);
                library.definition(id, &word)?.html
            };
            return Some((
                entry_document(&html).into_bytes(),
                "text/html; charset=utf-8",
            ));
        }
        let bytes = library.resource(id, path)?;
        if audio::is_speex(path) {
            // Web views cannot play Speex, so convert it to WAV.
            return match audio::speex_to_wav(&bytes) {
                Ok(wav) => Some((wav, "audio/wav")),
                Err(e) => {
                    eprintln!("{path}: {e}");
                    None
                }
            };
        }
        Some((bytes, mime_type(path)))
    });
    let builder = tauri::http::Response::builder()
        .header("Access-Control-Allow-Origin", "*")
        .header("Content-Security-Policy", ENTRY_CSP)
        .header("X-Content-Type-Options", "nosniff");
    match found {
        Some((bytes, mime)) => builder
            .status(200)
            .header("Content-Type", mime)
            .header(
                "Cache-Control",
                if cfg!(mobile) || query.is_some() { "no-store" } else { "max-age=3600" },
            )
            .body(bytes),
        None => builder.status(404).body(Vec::new()),
    }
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
            assert_eq!(super::word(&url("mdictrt://other?word=x")), None);
            assert_eq!(super::word(&url("https://lookup/?word=x")), None);
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_mdict_folder::init());
    builder
        .setup(|app| {
            #[cfg(desktop)]
            {
                let storage = PortableStorage::open_desktop()?;
                let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?;
                #[cfg(not(target_os = "macos"))]
                let window = window.data_directory(storage.directory.join("webview"));
                #[cfg(target_os = "macos")]
                let window = window.incognito(true);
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
                settings.folder = mobile_import::restore(&directory, settings.folder.as_deref())
                    .map(|path| path.to_string_lossy().into_owned());
                app.manage(storage);
                tauri::WebviewWindowBuilder::from_config(app.handle(), &app.config().app.windows[0])?.build()?;
            }
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("mdict", |_ctx, request, responder| {
            std::thread::spawn(move || {
                responder.respond(serve_resource(
                    library().as_deref(),
                    request.uri().path(),
                    request.uri().query(),
                ))
            });
        })
        .invoke_handler(tauri::generate_handler!(
            #[cfg(desktop)]
            archive_tools::pick_archive_path,
            #[cfg(desktop)]
            archive_tools::create_archive,
            #[cfg(desktop)]
            archive_tools::extract_archive,
            #[cfg(desktop)]
            archive_tools::open_archive_project,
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
            open_folder,
            #[cfg(desktop)]
            saved_files,
            #[cfg(desktop)]
            choose_files,
            #[cfg(desktop)]
            open_files,
            get_appearance,
            save_preferences,
            suggest_words,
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
