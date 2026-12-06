use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

const MAX_STORE_BYTES: usize = 50 * 1024 * 1024;

pub fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// Writes through a temporary file and renames it over the target, so a crash
/// in the middle of a write can never leave a half-written progress file.
pub fn write_atomic(path: &Path, data: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Returns the file content only when it exists and is valid JSON.
pub fn read_valid(path: &Path) -> Option<String> {
    let s = fs::read_to_string(path).ok()?;
    serde_json::from_str::<serde_json::Value>(&s).ok()?;
    Some(s)
}

#[tauri::command]
pub async fn load_store(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = data_dir(&app)?;
        Ok(read_valid(&dir.join("progress.json"))
            .or_else(|| read_valid(&dir.join("progress.bak")))
            .unwrap_or_else(|| "{}".to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_store(app: AppHandle, json: String) -> Result<(), String> {
    if json.len() > MAX_STORE_BYTES {
        return Err("Файл прогресса слишком большой".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        serde_json::from_str::<serde_json::Value>(&json)
            .map_err(|e| format!("Некорректные данные: {e}"))?;
        let dir = data_dir(&app)?;
        let main = dir.join("progress.json");
        if main.exists() {
            let _ = fs::copy(&main, dir.join("progress.bak"));
        }
        write_atomic(&main, &json)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("studyplayer-test-{}-{}", name, std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn atomic_write_roundtrip_and_overwrite() {
        let d = tmp("atomic");
        let p = d.join("progress.json");
        write_atomic(&p, r#"{"a":1}"#).unwrap();
        write_atomic(&p, r#"{"a":2}"#).unwrap();
        assert_eq!(read_valid(&p).unwrap(), r#"{"a":2}"#);
        assert!(!d.join("progress.tmp").exists());
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn corrupt_file_is_rejected() {
        let d = tmp("corrupt");
        let p = d.join("progress.json");
        fs::write(&p, "{ not json").unwrap();
        assert!(read_valid(&p).is_none());
        fs::remove_dir_all(d).ok();
    }
}
