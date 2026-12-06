use serde::Serialize;
use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

const MEDIA_EXT: &[&str] = &[
    "mp4", "m4v", "webm", "mov", "mkv", "avi", "mp3", "m4a", "wav", "ogg", "opus", "flac", "aac",
];
const MAX_DEPTH: u8 = 5;
const MAX_TEXT_BYTES: u64 = 20_000_000;

#[derive(Serialize)]
pub struct Item {
    pub name: String,
    pub size: u64,
    pub path: String,
}

#[derive(Serialize)]
pub struct Course {
    pub name: String,
    pub items: Vec<Item>,
}

fn is_media(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| MEDIA_EXT.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn walk(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk(&p, depth + 1, out);
        } else if is_media(&p) {
            out.push(p);
        }
    }
}

#[derive(Debug, PartialEq)]
enum Chunk {
    Num(String),
    Text(String),
}

/// Value of a capital Roman numeral from I to XXXIX, or None for any other word.
fn roman_value(t: &str) -> Option<u32> {
    if t.is_empty() || !t.chars().all(|c| matches!(c, 'I' | 'V' | 'X')) {
        return None;
    }
    let val = |c: char| match c {
        'I' => 1i32,
        'V' => 5,
        _ => 10,
    };
    let cs: Vec<char> = t.chars().collect();
    let mut total = 0i32;
    for i in 0..cs.len() {
        let (c, n) = (val(cs[i]), cs.get(i + 1).map(|&x| val(x)).unwrap_or(0));
        total += if c < n { -c } else { c };
    }
    if total < 1 {
        return None;
    }
    let total = total as u32;
    // Reject non-canonical forms such as "IIII" or "VIV" by writing the value back.
    let mut canon = String::new();
    let mut rest = total;
    for (v, sym) in [(10u32, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while rest >= v {
            canon.push_str(sym);
            rest -= v;
        }
    }
    if canon == t && (1..=39).contains(&total) {
        Some(total)
    } else {
        None
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Digit,
    Alpha,
    Other,
}

fn kind(c: char) -> Kind {
    if c.is_ascii_digit() {
        Kind::Digit
    } else if c.is_alphabetic() {
        Kind::Alpha
    } else {
        Kind::Other
    }
}

/// Splits a name into numbers and text. Digits and Roman numerals both become numbers.
fn chunks(s: &str) -> Vec<Chunk> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_kind: Option<Kind> = None;
    let flush = |buf: &mut String, k: Option<Kind>, out: &mut Vec<Chunk>| {
        if buf.is_empty() {
            return;
        }
        let chunk = match k {
            Some(Kind::Digit) => {
                let t = buf.trim_start_matches('0');
                Chunk::Num(if t.is_empty() { "0".to_string() } else { t.to_string() })
            }
            Some(Kind::Alpha) => match roman_value(buf) {
                Some(v) => Chunk::Num(v.to_string()),
                None => Chunk::Text(buf.to_lowercase()),
            },
            _ => Chunk::Text(buf.to_lowercase()),
        };
        out.push(chunk);
        buf.clear();
    };
    for ch in s.chars() {
        let k = kind(ch);
        if cur_kind != Some(k) {
            flush(&mut cur, cur_kind, &mut out);
            cur_kind = Some(k);
        }
        cur.push(ch);
    }
    flush(&mut cur, cur_kind, &mut out);
    out
}

/// Natural order: "lesson 2" before "lesson 10", "part III" before "part IX";
/// letters ignore case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (ca, cb) = (chunks(a), chunks(b));
    for (x, y) in ca.iter().zip(cb.iter()) {
        let ord = match (x, y) {
            (Chunk::Num(p), Chunk::Num(q)) => p.len().cmp(&q.len()).then_with(|| p.cmp(q)),
            (Chunk::Num(_), Chunk::Text(_)) => Ordering::Less,
            (Chunk::Text(_), Chunk::Num(_)) => Ordering::Greater,
            (Chunk::Text(p), Chunk::Text(q)) => p.cmp(q),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    ca.len().cmp(&cb.len()).then_with(|| a.cmp(b))
}

fn read_text(p: &Path) -> Option<String> {
    let m = fs::metadata(p).ok()?;
    if !m.is_file() || m.len() > MAX_TEXT_BYTES {
        return None;
    }
    let bytes = fs::read(p).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[tauri::command]
pub async fn scan_course(app: AppHandle, dir: String) -> Result<Course, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = PathBuf::from(&dir);
        if !root.is_dir() {
            return Err(format!("Папка не найдена: {dir}"));
        }
        // Allow the player to stream files from this folder, and only from it.
        app.asset_protocol_scope()
            .allow_directory(&root, true)
            .map_err(|e| e.to_string())?;
        let mut files = Vec::new();
        walk(&root, 0, &mut files);
        let mut items: Vec<(String, Item)> = files
            .into_iter()
            .filter_map(|p| {
                let size = fs::metadata(&p).ok()?.len();
                let rel = p
                    .strip_prefix(&root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                let name = p.file_name()?.to_string_lossy().into_owned();
                Some((
                    rel,
                    Item {
                        name,
                        size,
                        path: p.to_string_lossy().into_owned(),
                    },
                ))
            })
            .collect();
        items.sort_by(|a, b| natural_cmp(&a.0, &b.0));
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Курс".to_string());
        Ok(Course {
            name,
            items: items.into_iter().map(|x| x.1).collect(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn file_info(app: AppHandle, path: String) -> Result<Item, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = PathBuf::from(&path);
        let meta = fs::metadata(&p).map_err(|e| format!("{e}"))?;
        if !meta.is_file() {
            return Err("Это не файл".to_string());
        }
        app.asset_protocol_scope()
            .allow_file(&p)
            .map_err(|e| e.to_string())?;
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Item {
            name,
            size: meta.len(),
            path,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Finds a saved transcript for the lesson, or a subtitle file next to the video.
#[tauri::command]
pub async fn find_transcript(
    app: AppHandle,
    id: String,
    path: String,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(sid) = crate::asr::safe_id(&id) {
            let saved = crate::store::data_dir(&app)?
                .join("transcripts")
                .join(format!("{sid}.srt"));
            if let Some(s) = read_text(&saved) {
                return Ok(Some(s));
            }
        }
        let base = PathBuf::from(&path);
        for ext in ["srt", "vtt"] {
            if let Some(s) = read_text(&base.with_extension(ext)) {
                return Ok(Some(s));
            }
        }
        Ok(None)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_text_file(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        read_text(Path::new(&path)).ok_or_else(|| "Файл не прочитан или больше 20 МБ".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_numbers_and_case() {
        let mut v = vec!["Урок 10.mp4", "урок 2.mp4", "Урок 1.mp4", "урок 02b.mp4", "урок 20.mp4"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            v,
            vec!["Урок 1.mp4", "урок 2.mp4", "урок 02b.mp4", "Урок 10.mp4", "урок 20.mp4"]
        );
    }

    #[test]
    fn natural_order_folders_before_files_by_path() {
        let mut v = vec!["m2/l1.mp4", "m10/l1.mp4", "m2/l10.mp4", "m2/l2.mp4"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["m2/l1.mp4", "m2/l2.mp4", "m2/l10.mp4", "m10/l1.mp4"]);
    }

    #[test]
    fn roman_numerals_sort_as_numbers() {
        let mut v = vec![
            "MP IX Swing MP + DAX.mp4",
            "MP V GAP + WO.mp4",
            "MP III VWAP-AVWAP.mp4",
            "MP VI VP + DP.mp4",
            "MP IV 1m DAX.mp4",
            "MP I.mp4",
            "MP VIII.mp4",
            "MP VII.mp4",
            "MP II.mp4",
        ];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            v,
            vec![
                "MP I.mp4",
                "MP II.mp4",
                "MP III VWAP-AVWAP.mp4",
                "MP IV 1m DAX.mp4",
                "MP V GAP + WO.mp4",
                "MP VI VP + DP.mp4",
                "MP VII.mp4",
                "MP VIII.mp4",
                "MP IX Swing MP + DAX.mp4",
            ]
        );
    }

    #[test]
    fn roman_value_edge_cases() {
        assert_eq!(roman_value("IX"), Some(9));
        assert_eq!(roman_value("XIX"), Some(19));
        assert_eq!(roman_value("XXXIX"), Some(39));
        assert_eq!(roman_value("IIII"), None);
        assert_eq!(roman_value("VIV"), None);
        assert_eq!(roman_value("MIX"), None);
        assert_eq!(roman_value("ix"), None);
        assert_eq!(roman_value(""), None);
    }

    #[test]
    fn words_with_numeral_letters_stay_text() {
        let mut v = vec!["MIX 10.mp4", "MIX 2.mp4", "DIV 3.mp4"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["DIV 3.mp4", "MIX 2.mp4", "MIX 10.mp4"]);
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        assert_eq!(
            natural_cmp("a99999999999999999999999", "a100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn media_detection() {
        assert!(is_media(Path::new("a/b/Lesson.MP4")));
        assert!(is_media(Path::new("x.mkv")));
        assert!(!is_media(Path::new("notes.txt")));
        assert!(!is_media(Path::new("noext")));
    }
}
