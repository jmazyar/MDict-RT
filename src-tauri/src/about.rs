//! Settings › About: the version, and the project's pages opened in the system's browser
//! (Check for updates opens the latest release). The app itself never connects anywhere.

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

/// The project on GitHub, as owner/name.
const REPOSITORY: &str = "jmazyar/MDict-RT";

/// The version shown in Settings › About.
#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Opens the project's page, its latest release, the sponsor pages, or the Rust and Tauri
/// pages in the system's browser. Only these addresses can be opened, whatever the page asks.
///
/// Async, so it does not run on the main thread: on Android the opener's call is sent to the
/// main thread and waited for.
#[tauri::command]
pub async fn open_project_page(app: AppHandle, page: Option<String>) -> Result<(), String> {
    let url = match page.as_deref() {
        Some("releases") => format!("https://github.com/{REPOSITORY}/releases/latest"),
        Some("sponsor") => "https://github.com/sponsors/jmazyar".to_string(),
        Some("paypal") => "https://paypal.me/JMazyar".to_string(),
        Some("rust") => "https://www.rust-lang.org/".to_string(),
        Some("tauri") => "https://v2.tauri.app/".to_string(),
        _ => format!("https://github.com/{REPOSITORY}"),
    };
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}
