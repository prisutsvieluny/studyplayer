use crate::settings;
use std::time::Duration;
use tauri::AppHandle;

const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
const API_URL: &str = "https://api.anthropic.com/v1/messages";

/// Cuts the JSON object out of a model answer that may carry extra words or
/// code fences around it, and checks that it parses.
pub fn extract_json(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end <= start {
        return None;
    }
    let slice = &text[start..=end];
    serde_json::from_str::<serde_json::Value>(slice).ok()?;
    Some(slice.to_string())
}

/// Sends one prompt to the Claude API and returns the JSON object it answers.
/// Runs on the async runtime, so the window stays responsive while it waits.
#[tauri::command]
pub async fn ai_json(app: AppHandle, prompt: String) -> Result<String, String> {
    let key = settings::api_key()?;
    let cfg = settings::load(&app)?;
    let model = if cfg.ai_model.trim().is_empty() {
        DEFAULT_MODEL.to_string()
    } else {
        cfg.ai_model.trim().to_string()
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(240))
        .build()
        .map_err(|e| e.to_string())?;
    let body = serde_json::json!({
        "model": model,
        "max_tokens": 8000,
        "messages": [{ "role": "user", "content": prompt }]
    });
    let resp = client
        .post(API_URL)
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Нет связи с API: {e}"))?;
    let status = resp.status();
    let value: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Ответ API не прочитан: {e}"))?;
    if !status.is_success() {
        let msg = value["error"]["message"].as_str().unwrap_or("неизвестная ошибка");
        return Err(match status.as_u16() {
            401 => "Ключ API не принят. Проверьте его на вкладке «Настройки».".to_string(),
            429 => "Лимит запросов исчерпан. Повторите позже.".to_string(),
            code => format!("Ошибка API {code}: {msg}"),
        });
    }
    let text = value["content"][0]["text"]
        .as_str()
        .ok_or_else(|| "Пустой ответ модели".to_string())?;
    extract_json(text).ok_or_else(|| "Модель вернула ответ не в формате JSON. Повторите запрос.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_json_from_fenced_answer() {
        let t = "Вот результат:\n```json\n{\"chapters\":[{\"t\":0,\"title\":\"A\"}]}\n```";
        assert_eq!(extract_json(t).unwrap(), "{\"chapters\":[{\"t\":0,\"title\":\"A\"}]}");
    }

    #[test]
    fn rejects_broken_json() {
        assert!(extract_json("{ not json }").is_none());
        assert!(extract_json("no braces").is_none());
        assert!(extract_json("} {").is_none());
    }
}
