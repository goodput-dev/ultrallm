//! Helpers shared by the subscription providers (`chatgpt`, `copilot`,
//! `supergrok`): typed error mapping for upstream HTTP failures, model
//! resolution and OpenAI-compatible request bodies.

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::providers::error::ProviderError;

/// Turn a non-2xx upstream response into a typed [`ProviderError`] (as
/// `anyhow::Error`). 429s carry `retry_after` from the `Retry-After` header
/// (seconds or HTTP date) or the body (`error.resets_in_seconds`,
/// `error.resets_at`).
pub(crate) async fn error_from_response(provider: &str, resp: reqwest::Response) -> anyhow::Error {
    let status = resp.status().as_u16();
    let retry_header = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = resp.text().await.unwrap_or_default();
    error_from_parts(provider, status, retry_header.as_deref(), &body).into()
}

pub(crate) fn error_from_parts(
    provider: &str,
    status: u16,
    retry_after_header: Option<&str>,
    body: &str,
) -> ProviderError {
    let message = error_message(body);
    if status == 429 {
        let retry_after = retry_after_header
            .and_then(parse_retry_after)
            .or_else(|| retry_after_from_body(body));
        return ProviderError::RateLimited {
            provider: provider.to_string(),
            retry_after,
        };
    }
    ProviderError::from_status(provider, status, message)
}

/// Best human-readable message from an error body, truncated.
pub(crate) fn error_message(body: &str) -> String {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let msg = parsed
        .as_ref()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.get("message"))
                .or_else(|| v.get("detail"))
                .or_else(|| v.get("error").filter(|e| e.is_string()))
        })
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| body.to_string());
    truncate(&msg, 500)
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

fn parse_retry_after(v: &str) -> Option<u64> {
    let v = v.trim();
    if let Ok(secs) = v.parse::<f64>() {
        return Some(secs.max(0.0).ceil() as u64);
    }
    let when = chrono::DateTime::parse_from_rfc2822(v).ok()?;
    let delta = when.timestamp() - chrono::Utc::now().timestamp();
    Some(delta.max(0) as u64)
}

fn retry_after_from_body(body: &str) -> Option<u64> {
    let v: Value = serde_json::from_str(body).ok()?;
    let err = v.get("error").unwrap_or(&v);
    if let Some(secs) = err.get("resets_in_seconds").and_then(Value::as_f64) {
        return Some(secs.max(0.0).ceil() as u64);
    }
    if let Some(at) = err.get("resets_at").and_then(Value::as_i64) {
        return Some((at - chrono::Utc::now().timestamp()).max(0) as u64);
    }
    None
}

/// Model for this request: `params["model"]` (minus any of `prefixes`), else
/// the provider's default.
pub(crate) fn resolve_model(
    provider: &str,
    params: &HashMap<String, Value>,
    default: Option<&str>,
    prefixes: &[&str],
) -> anyhow::Result<String> {
    let raw = params
        .get("model")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or(default)
        .ok_or_else(|| ProviderError::ModelNotFound(format!("{provider}: no model specified")))?;
    Ok(crate::providers::helpers::parse_model_id(raw, prefixes))
}

/// OpenAI Chat Completions parameters forwarded verbatim by the
/// OpenAI-compatible subscription providers. Anything else in `params`
/// (gateway-internal keys) is dropped.
pub(crate) const OPENAI_CHAT_PARAMS: &[&str] = &[
    "temperature",
    "top_p",
    "n",
    "stop",
    "max_tokens",
    "max_completion_tokens",
    "presence_penalty",
    "frequency_penalty",
    "logit_bias",
    "logprobs",
    "top_logprobs",
    "user",
    "tools",
    "tool_choice",
    "parallel_tool_calls",
    "response_format",
    "seed",
    "reasoning_effort",
    "stream_options",
    "service_tier",
    "prediction",
    "verbosity",
];

/// `{model, messages, stream, ...allow-listed params}`.
pub(crate) fn openai_chat_body(
    model: &str,
    messages: Value,
    params: &HashMap<String, Value>,
    stream: bool,
) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert("messages".into(), messages);
    for key in OPENAI_CHAT_PARAMS {
        if let Some(v) = params.get(*key) {
            if !v.is_null() {
                body.insert((*key).to_string(), v.clone());
            }
        }
    }
    body.insert("stream".into(), Value::Bool(stream));
    if !stream {
        body.remove("stream_options");
    }
    Value::Object(body)
}

pub(crate) fn unsupported(provider: &str, what: &str) -> anyhow::Error {
    ProviderError::Unsupported(format!("{what} is not supported by {provider}")).into()
}

pub(crate) fn network(provider: &str, e: reqwest::Error) -> anyhow::Error {
    ProviderError::NetworkError(format!("{provider}: {e}")).into()
}

pub(crate) fn parse_error(provider: &str, e: impl std::fmt::Display) -> anyhow::Error {
    ProviderError::ParseError(format!("{provider}: {e}")).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_status_codes() {
        assert!(matches!(
            error_from_parts("chatgpt", 401, None, r#"{"error":{"message":"expired"}}"#),
            ProviderError::AuthFailed(m) if m.contains("expired")
        ));
        assert!(matches!(
            error_from_parts("x", 429, Some("17"), ""),
            ProviderError::RateLimited {
                retry_after: Some(17),
                ..
            }
        ));
        assert!(matches!(
            error_from_parts(
                "chatgpt",
                429,
                None,
                r#"{"error":{"type":"usage_limit_reached","resets_in_seconds":120}}"#
            ),
            ProviderError::RateLimited {
                retry_after: Some(120),
                ..
            }
        ));
        let date = (chrono::Utc::now() + chrono::Duration::seconds(30)).to_rfc2822();
        match error_from_parts("x", 429, Some(&date), "") {
            ProviderError::RateLimited {
                retry_after: Some(s),
                ..
            } => assert!((28..=30).contains(&s)),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            error_from_parts("x", 500, None, "boom"),
            ProviderError::ApiError { status: 500, .. }
        ));
    }

    #[test]
    fn body_allowlist() {
        let mut p = HashMap::new();
        p.insert("temperature".into(), json!(0.2));
        p.insert("is_batch".into(), json!(true));
        p.insert("stream_options".into(), json!({"include_usage": true}));
        let b = openai_chat_body("m", json!([]), &p, false);
        assert_eq!(b["temperature"], 0.2);
        assert!(b.get("is_batch").is_none());
        assert!(b.get("stream_options").is_none());
        assert_eq!(b["stream"], false);
    }

    #[test]
    fn model_resolution() {
        let mut p = HashMap::new();
        assert!(resolve_model("x", &p, None, &[]).is_err());
        assert_eq!(resolve_model("x", &p, Some("d"), &[]).unwrap(), "d");
        p.insert("model".into(), json!("copilot/gpt-5"));
        assert_eq!(
            resolve_model("x", &p, Some("d"), &["copilot/"]).unwrap(),
            "gpt-5"
        );
    }
}
