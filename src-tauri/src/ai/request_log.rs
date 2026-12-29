//! One log line per AI request: provider, model, HTTP status and request id. The line never
//! holds the key, the prompt, the transcript or the reply. `tracing` carries it to
//! `logs\opencluely.log` (see `logger.rs`).

use serde_json::Value;
use std::time::Instant;
use tracing::{info, warn};

/// Reply headers that hold the provider's own request id, in the order they are tried.
const REQUEST_ID_HEADERS: &[&str] = &[
    "request-id",      // Anthropic
    "x-request-id",    // OpenAI, Groq, Deepgram and most compatible servers
    "x-ds-trace-id",   // DeepSeek
    "x-generation-id", // OpenRouter
    "x-requestid",     // Azure Speech
    "dg-request-id",   // Deepgram
];
const MAX_ID_CHARS: usize = 100;

/// Follows one request and writes its line when dropped. A request that is dropped before
/// `finish` (its task was aborted) is logged as cancelled, so no request goes missing.
pub struct RequestLog {
    kind: &'static str,
    provider: String,
    model: String,
    app_request_id: String,
    secret: Option<String>,
    status: Option<u16>,
    provider_request_id: Option<String>,
    error: Option<String>,
    result: &'static str,
    started: Instant,
}

impl RequestLog {
    pub fn start(kind: &'static str, provider: &str, model: &str, secret: Option<&str>) -> Self {
        Self {
            kind,
            provider: provider.to_string(),
            model: model.to_string(),
            app_request_id: String::new(),
            secret: secret
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            status: None,
            provider_request_id: None,
            error: None,
            result: "cancelled",
            started: Instant::now(),
        }
    }

    pub fn for_app_request(mut self, id: &str) -> Self {
        self.app_request_id = safe_id(id);
        self
    }

    /// Keeps the HTTP status and the provider's request id.
    pub fn observe(&mut self, response: &reqwest::Response) {
        self.status = Some(response.status().as_u16());
        self.provider_request_id = request_id_from(response.headers());
    }

    pub fn set_status(&mut self, status: u16) {
        self.status = Some(status);
    }

    pub fn set_provider_request_id(&mut self, id: &str) {
        self.provider_request_id = Some(safe_id(id)).filter(|id| !id.is_empty());
    }

    /// Names a failure with a short code. Free text from a reply must not go here, because some
    /// providers quote part of the key in it.
    pub fn note_error(&mut self, code: &str) {
        self.error = Some(safe_id(code)).filter(|code| !code.is_empty());
    }

    pub fn note_send_error(&mut self, err: &reqwest::Error) {
        self.note_error(if err.is_timeout() {
            "timeout"
        } else if err.is_connect() {
            "connection_failed"
        } else {
            "send_failed"
        });
    }

    /// Takes the error code from a reply body, such as `authentication_error`.
    pub fn note_error_body(&mut self, body: &str) {
        if let Some(code) = error_code(body) {
            self.note_error(&code);
        }
    }

    pub fn finish<T, E>(mut self, result: &Result<T, E>) {
        self.result = match result {
            Ok(_) => "ok",
            Err(_) => "error",
        };
    }

    fn line(&self) -> String {
        let mut line = format!(
            "AI request · kind={} provider={} model={} status={} request_id={}",
            self.kind,
            self.provider,
            or_dash(&self.model),
            self.status
                .map_or_else(|| "-".to_string(), |s| s.to_string()),
            or_dash(self.provider_request_id.as_deref().unwrap_or_default()),
        );
        if !self.app_request_id.is_empty() {
            line.push_str(&format!(" app_request={}", self.app_request_id));
        }
        line.push_str(&format!(" result={}", self.result));
        if let Some(error) = &self.error {
            line.push_str(&format!(" error={error}"));
        }
        line.push_str(&format!(" ms={}", self.started.elapsed().as_millis()));
        // A key pasted into the model field must not reach the file either.
        match &self.secret {
            Some(secret) => line.replace(secret.as_str(), "[REDACTED]"),
            None => line,
        }
    }
}

impl Drop for RequestLog {
    fn drop(&mut self) {
        let line = self.line();
        if self.result == "error" {
            warn!("{line}");
        } else {
            info!("{line}");
        }
    }
}

fn or_dash(text: &str) -> &str {
    if text.is_empty() { "-" } else { text }
}

fn safe_id(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        .take(MAX_ID_CHARS)
        .collect()
}

fn request_id_from(headers: &reqwest::header::HeaderMap) -> Option<String> {
    REQUEST_ID_HEADERS
        .iter()
        .find_map(|name| headers.get(*name)?.to_str().ok().map(safe_id))
        .filter(|id| !id.is_empty())
}

/// The short error code of a JSON error body: `error.type`, `error.status` or `error.code`.
fn error_code(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let error = value.get("error")?;
    ["type", "status", "code"]
        .iter()
        .find_map(|key| match error.get(*key) {
            // A code is one short word. Anything longer is a message, which stays out.
            Some(Value::String(s))
                if s.len() <= 48
                    && s.chars()
                        .all(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '.')) =>
            {
                Some(s.clone())
            }
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_the_request_and_hides_the_key() {
        let key = "secret-key-123";
        let mut log = RequestLog::start("chat", "anthropic", "claude-haiku-5-5", Some(key))
            .for_app_request("turn-7");
        log.status = Some(401);
        log.set_provider_request_id("req_011Abc");
        log.note_error_body(
            r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key secret-key-123"}}"#,
        );
        log.result = "error";
        let line = log.line();
        for part in [
            "provider=anthropic",
            "model=claude-haiku-5-5",
            "status=401",
            "request_id=req_011Abc",
            "app_request=turn-7",
            "error=authentication_error",
        ] {
            assert!(line.contains(part), "{line}");
        }
        assert!(!line.contains(key), "{line}");

        let pasted = RequestLog::start("chat", "openai", key, Some(key)).line();
        assert!(!pasted.contains(key), "{pasted}");
    }

    #[test]
    fn an_unfinished_request_is_cancelled() {
        let log = RequestLog::start("card", "deepseek", "deepseek-flash", None);
        assert!(log.line().contains("result=cancelled"));
        assert!(log.line().contains("status=- request_id=-"));
    }

    #[test]
    fn only_short_codes_are_taken_from_error_bodies() {
        assert_eq!(
            error_code(r#"{"error":{"code":429,"message":"slow down"}}"#).as_deref(),
            Some("429")
        );
        assert_eq!(error_code(r#"{"error":{"type":"bad key sk-12345"}}"#), None);
        assert_eq!(error_code("<html>"), None);
    }

    #[test]
    fn finds_the_request_id_header() {
        let mut headers = reqwest::header::HeaderMap::new();
        assert_eq!(request_id_from(&headers), None);
        headers.insert("x-request-id", "abc-1".parse().unwrap());
        assert_eq!(request_id_from(&headers).as_deref(), Some("abc-1"));
        headers.insert("request-id", "req_9".parse().unwrap());
        assert_eq!(request_id_from(&headers).as_deref(), Some("req_9"));
    }
}
