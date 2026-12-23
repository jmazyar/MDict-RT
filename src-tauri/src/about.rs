//! Settings › About: the project's page on GitHub, and on the desktop a check for a newer
//! release. Nothing connects anywhere until the user asks: the viewer itself stays offline.

#[cfg(desktop)]
use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

const PROJECT: &str = "https://github.com/jmazyar/MDict-RT";

/// The version shown in Settings › About.
#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Opens the project's page, or its latest release, in the system's browser. Only these two
/// addresses can be opened, whatever the page asks.
#[tauri::command]
pub fn open_project_page(app: AppHandle, page: Option<String>) -> Result<(), String> {
    let url = match page.as_deref() {
        Some("releases") => format!("{PROJECT}/releases/latest"),
        _ => PROJECT.to_string(),
    };
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}

#[cfg(desktop)]
#[derive(Serialize)]
pub struct Update {
    current: String,
    latest: String,
    newer: bool,
}

/// Asks GitHub for the latest published release and compares it with this app's version.
#[cfg(desktop)]
#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<Update, String> {
    #[derive(serde::Deserialize)]
    struct Release {
        tag_name: String,
    }
    // Linux uses rustls with ring, as for downloading sounds (online_sounds.rs).
    #[cfg(target_os = "linux")]
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .user_agent(concat!("MDict-RT/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .get("https://api.github.com/repos/jmazyar/MDict-RT/releases/latest")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| "Could not reach GitHub. Check the internet connection and try again.".to_string())?;
    let current = app.package_info().version.to_string();
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Update { latest: current.clone(), current, newer: false });
    }
    if !response.status().is_success() {
        return Err(format!("GitHub could not answer now ({}). Try again later.", response.status()));
    }
    let text = response.text().await.map_err(|error| error.to_string())?;
    let release: Release = serde_json::from_str(&text).map_err(|_| "GitHub gave an unexpected answer.".to_string())?;
    let latest = release.tag_name.trim().trim_start_matches('v').to_string();
    Ok(Update { newer: is_newer(&latest, &current), current, latest })
}

/// Whether version `a` comes after `b`, such as 0.0.10 after 0.0.9.
#[cfg(desktop)]
fn is_newer(a: &str, b: &str) -> bool {
    let parts = |version: &str| -> [u64; 3] {
        let mut parts = [0; 3];
        for (part, value) in parts.iter_mut().zip(version.split(['.', '-', '+'])) {
            *part = value.parse().unwrap_or(0);
        }
        parts
    };
    parts(a) > parts(b)
}

#[cfg(all(test, desktop))]
mod tests {
    #[test]
    fn compares_versions_by_number() {
        assert!(super::is_newer("0.0.10", "0.0.9"));
        assert!(super::is_newer("0.1", "0.0.9"));
        assert!(!super::is_newer("0.0.2", "0.0.2"));
        assert!(!super::is_newer("0.0.1", "0.0.2"));
    }
}
