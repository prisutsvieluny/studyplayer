use crate::store::{data_dir, write_atomic};
use serde::{Deserialize, Serialize};
use std::fs;
use tauri::AppHandle;

const SERVICE: &str = "StudyPlayer";
const ACCOUNT: &str = "anthropic-api-key";

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub ffmpeg: String,
    pub whisper: String,
    pub model: String,
    pub asr_lang: String,
    pub ai_model: String,
}

pub fn load(app: &AppHandle) -> Result<Settings, String> {
    let path = data_dir(app)?.join("settings.json");
    match fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str(&s).map_err(|e| e.to_string()),
        Err(_) => Ok(Settings::default()),
    }
}

#[tauri::command]
pub async fn get_settings(app: AppHandle) -> Result<Settings, String> {
    load(&app)
}

#[tauri::command]
pub async fn set_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    let path = data_dir(&app)?.join("settings.json");
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    write_atomic(&path, &text)
}

fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| e.to_string())
}

/// The key goes to the operating system credential store (Windows Credential
/// Manager). It is never written to the app's own files and never sent back to
/// the page.
#[tauri::command]
pub async fn set_api_key(key: String) -> Result<(), String> {
    let k = key.trim();
    if k.is_empty() {
        return Err("Ключ пустой".to_string());
    }
    entry()?.set_password(k).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn has_api_key() -> bool {
    entry().ok().and_then(|e| e.get_password().ok()).is_some()
}

#[tauri::command]
pub async fn delete_api_key() -> Result<(), String> {
    entry()?.delete_credential().map_err(|e| e.to_string())
}

pub fn api_key() -> Result<String, String> {
    entry()?
        .get_password()
        .map_err(|_| "Ключ API не задан: откройте вкладку «Настройки»".to_string())
}
