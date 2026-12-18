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
struct PickRequest<'a> {
    destination: &'a str,
}

#[derive(Deserialize)]
struct PickResult {
    selected: bool,
}

pub fn copy_selected<R: Runtime>(app: &AppHandle<R>, destination: &Path) -> Result<bool, String> {
    let destination = destination.to_str().ok_or("Invalid import path")?;
    app.state::<FolderPicker<R>>()
        .0
        .run_mobile_plugin::<PickResult>("pickFolder", PickRequest { destination })
        .map(|result| result.selected)
        .map_err(|error| error.to_string())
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
