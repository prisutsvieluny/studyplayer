use crate::settings::{self, Settings};
use crate::store::data_dir;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};

#[derive(Default)]
pub struct AsrState {
    pub cancel: Arc<AtomicBool>,
    pub running: AtomicBool,
}

/// Lesson ids are used in file names, so only plain characters are allowed.
pub fn safe_id(id: &str) -> Option<String> {
    if !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some(id.to_string())
    } else {
        None
    }
}

pub fn parse_progress(line: &str) -> Option<u32> {
    let i = line.find("progress =")?;
    let rest = line[i + "progress =".len()..].trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// No console window, and below-normal priority so the player stays smooth
/// while speech recognition uses the processor.
fn prepare(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn emit(app: &AppHandle, text: &str) {
    let _ = app.emit("asr-progress", serde_json::json!({ "text": text }));
}

fn wait_cancellable(child: &mut Child, cancel: &AtomicBool) -> Result<ExitStatus, String> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Отменено".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn need_file(value: &str, what: &str) -> Result<PathBuf, String> {
    let v = value.trim().trim_matches('"');
    if v.is_empty() {
        return Err(format!("Не указан путь: {what}. Откройте вкладку «Настройки»."));
    }
    let p = PathBuf::from(v);
    if !p.is_file() {
        return Err(format!("Файл не найден: {v} ({what})"));
    }
    Ok(p)
}

fn run_asr(
    app: &AppHandle,
    cfg: &Settings,
    video: &str,
    id: &str,
    lang: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let ffmpeg = need_file(&cfg.ffmpeg, "ffmpeg.exe")?;
    let whisper = need_file(&cfg.whisper, "whisper-cli.exe")?;
    let model = need_file(&cfg.model, "модель ggml")?;
    if !Path::new(video).is_file() {
        return Err(format!("Видео не найдено: {video}"));
    }
    let sid = safe_id(id).ok_or_else(|| "Некорректный идентификатор урока".to_string())?;
    let dir = data_dir(app)?.join("transcripts");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let wav = dir.join(format!("{sid}.wav"));
    let base = dir.join(&sid);
    let srt = dir.join(format!("{sid}.srt"));

    emit(app, "Извлекаю звук…");
    let mut c = Command::new(&ffmpeg);
    c.args(["-nostdin", "-y", "-i"])
        .arg(video)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
        .arg(&wav)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    prepare(&mut c);
    let mut child = c.spawn().map_err(|e| format!("ffmpeg не запустился: {e}"))?;
    let status = wait_cancellable(&mut child, cancel).map_err(|e| {
        let _ = std::fs::remove_file(&wav);
        e
    })?;
    if !status.success() {
        let _ = std::fs::remove_file(&wav);
        return Err("ffmpeg не смог извлечь звук. Проверьте файл и путь к ffmpeg.".to_string());
    }

    emit(app, "Распознаю речь: 0%");
    let threads = std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1).clamp(1, 8))
        .unwrap_or(4);
    let language = if lang.trim().is_empty() { "auto" } else { lang.trim() };
    let mut w = Command::new(&whisper);
    w.arg("-m")
        .arg(&model)
        .arg("-f")
        .arg(&wav)
        .arg("-osrt")
        .arg("-of")
        .arg(&base)
        .arg("-pp")
        .arg("-l")
        .arg(language)
        .arg("-t")
        .arg(threads.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    prepare(&mut w);
    let mut wchild = w.spawn().map_err(|e| {
        let _ = std::fs::remove_file(&wav);
        format!("whisper не запустился: {e}")
    })?;
    if let Some(stderr) = wchild.stderr.take() {
        let app2 = app.clone();
        std::thread::spawn(move || {
            // Read raw bytes so odd characters in the log can never stop the
            // reader and fill the pipe.
            for chunk in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&chunk);
                if let Some(p) = parse_progress(&line) {
                    emit(&app2, &format!("Распознаю речь: {p}%"));
                }
            }
        });
    }
    let wstatus = wait_cancellable(&mut wchild, cancel);
    let _ = std::fs::remove_file(&wav);
    let wstatus = wstatus?;
    if !wstatus.success() {
        return Err(format!(
            "whisper завершился с ошибкой (код {}). Проверьте модель и путь.",
            wstatus.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into())
        ));
    }
    let bytes = std::fs::read(&srt).map_err(|e| format!("Файл субтитров не создан: {e}"))?;
    emit(app, "Готово");
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[tauri::command]
pub async fn transcribe(
    app: AppHandle,
    state: State<'_, AsrState>,
    path: String,
    id: String,
    lang: Option<String>,
) -> Result<String, String> {
    if state.running.swap(true, Ordering::SeqCst) {
        return Err("Распознавание уже идет".to_string());
    }
    state.cancel.store(false, Ordering::SeqCst);
    let cancel = state.cancel.clone();
    let cfg = match settings::load(&app) {
        Ok(c) => c,
        Err(e) => {
            state.running.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    let lang = lang.unwrap_or_else(|| cfg.asr_lang.clone());
    let result = tauri::async_runtime::spawn_blocking(move || {
        run_asr(&app, &cfg, &path, &id, &lang, &cancel)
    })
    .await
    .map_err(|e| e.to_string());
    state.running.store(false, Ordering::SeqCst);
    result?
}

#[tauri::command]
pub fn asr_cancel(state: State<'_, AsrState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whisper_progress_lines() {
        assert_eq!(parse_progress("whisper_print_progress_callback: progress =  45%"), Some(45));
        assert_eq!(parse_progress("whisper_print_progress_callback: progress = 100%"), Some(100));
        assert_eq!(parse_progress("some other log line"), None);
    }

    #[test]
    fn rejects_unsafe_ids() {
        assert!(safe_id("v1a2b3").is_some());
        assert!(safe_id("../etc").is_none());
        assert!(safe_id("a/b").is_none());
        assert!(safe_id("").is_none());
    }
}
