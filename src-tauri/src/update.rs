use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::UpdaterExt;

#[derive(Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: Option<String>,
}

fn explain(e: impl std::fmt::Display) -> String {
    format!("{e}")
}

/// Looks for a newer release. Returns None when the installed version is the latest.
#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    let updater = app.updater().map_err(explain)?;
    let found = updater.check().await.map_err(explain)?;
    Ok(found.map(|u| UpdateInfo {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone(),
    }))
}

/// Downloads the new version, checks its signature, installs it and restarts.
/// On Windows the installer closes the app by itself.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    let updater = app.updater().map_err(explain)?;
    let Some(update) = updater.check().await.map_err(explain)? else {
        return Err("Обновлений нет".to_string());
    };
    let mut got: u64 = 0;
    let handle = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                got += chunk as u64;
                let _ = handle.emit(
                    "update-progress",
                    serde_json::json!({ "got": got, "total": total }),
                );
            },
            || {},
        )
        .await
        .map_err(explain)?;
    app.restart()
}
