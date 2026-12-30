//! Settings › About: the build date, and the project's pages opened in the system's browser
//! (Check for updates opens the latest release). The app itself never connects anywhere.

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

/// The project on GitHub, as owner/name.
const REPOSITORY: &str = "jmazyar/MDict-RT";

/// The day this build was made (YYYY-MM-DD, from build.rs), shown in Settings › About. There
/// are no version numbers to show: the release always has the newest build.
#[tauri::command]
pub fn build_date() -> &'static str {
    env!("BUILD_DATE")
}

/// Opens the latest release, the sponsor pages, or the Rust and Tauri pages in the system's
/// browser. Only these addresses can be opened, whatever the page asks.
///
/// Async, so it does not run on the main thread: on Android the opener's call is sent to the
/// main thread and waited for.
#[tauri::command]
pub async fn open_project_page(app: AppHandle, page: Option<String>) -> Result<(), String> {
    let url = match page.as_deref() {
        Some("sponsor") => "https://github.com/sponsors/jmazyar".to_string(),
        Some("paypal") => "https://paypal.me/JMazyar".to_string(),
        Some("rust") => "https://www.rust-lang.org/".to_string(),
        Some("tauri") => "https://v2.tauri.app/".to_string(),
        // "releases", for Check for updates.
        _ => format!("https://github.com/{REPOSITORY}/releases/latest"),
    };
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}
