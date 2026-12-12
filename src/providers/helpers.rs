//! Common helper functions and macros for provider implementations
//!
//! Reduces boilerplate across providers by extracting shared patterns:
//! - Model ID parsing from prefixed strings
//! - OpenAI-compatible parameter extraction
//! - HTTP request sending with standardized error handling

use serde_json::Value;
use std::collections::HashMap;

use super::error::ProviderError;
use super::openai_models::OpenAIRequest;

/// Parse a model ID by stripping known prefixes.
///
/// Given `"groq/llama-3.1-70b"` and prefixes `["groq/"]`,
/// returns `"llama-3.1-70b"`. If no prefix matches, returns the model as-is.
pub fn parse_model_id(model: &str, prefixes: &[&str]) -> String {
    for prefix in prefixes {
        if let Some(stripped) = model.strip_prefix(prefix) {
            return stripped.to_string();
        }
    }
    model.to_string()
}

/// Build an OpenAIRequest from messages and a params HashMap.
///
/// Extracts standard parameters (temperature, max_tokens, top_p, etc.)
/// from the params map and constructs the request.
pub fn build_openai_request(
    model_id: &str,
    messages: Value,
    params: &HashMap<String, Value>,
    stream: Option<bool>,
) -> OpenAIRequest {
    OpenAIRequest {
        model: model_id.to_string(),
        messages,
        temperature: params.get("temperature").and_then(|v| v.as_f64()),
        max_tokens: params
            .get("max_tokens")
            .and_then(|v| v.as_u64().map(|n| n as u32)),
        top_p: params.get("top_p").and_then(|v| v.as_f64()),
        frequency_penalty: params.get("frequency_penalty").and_then(|v| v.as_f64()),
        presence_penalty: params.get("presence_penalty").and_then(|v| v.as_f64()),
        stop: params.get("stop").cloned(),
        stream: stream.or_else(|| params.get("stream").and_then(|v| v.as_bool())),
        tools: params.get("tools").cloned(),
        tool_choice: params.get("tool_choice").cloned(),
    }
}

/// Parameters that only mean something to Anthropic; OpenAI-style APIs
/// reject unknown fields, so they're not sent there.
const NOT_OPENAI: &[&str] = &[
    "thinking",
    "top_k",
    "anthropic_beta",
    "betas",
    "anthropic_version",
];

/// The body of an OpenAI-style chat request: the caller's messages and
/// parameters as they are (content parts, tool calls, `reasoning_effort`,
/// `max_completion_tokens`, `response_format`… all pass through), with the
/// model set, and usage asked for when streaming.
pub fn openai_chat_body(
    model: &str,
    messages: Value,
    params: &HashMap<String, Value>,
    stream: bool,
) -> Value {
    let mut body = serde_json::Map::new();
    for (key, value) in params {
        if !matches!(
            key.as_str(),
            "model" | "messages" | "stream" | "stream_options"
        ) && !NOT_OPENAI.contains(&key.as_str())
        {
            body.insert(key.clone(), value.clone());
        }
    }
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert("messages".into(), messages);
    body.insert("stream".into(), Value::Bool(stream));
    if stream {
        let mut options = params
            .get("stream_options")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        options.insert("include_usage".into(), Value::Bool(true));
        body.insert("stream_options".into(), Value::Object(options));
    }
    Value::Object(body)
}

/// Send a POST request and parse the JSON response, with typed error handling.
///
/// Returns the parsed response body as a Value. On failure, returns a `ProviderError`
/// with the appropriate variant based on the HTTP status code.
pub async fn send_and_parse(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: &impl serde::Serialize,
    provider_name: &str,
    _operation: &str,
) -> anyhow::Result<Value> {
    let response = client
        .post(url)
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(body)
        .send()
        .await
        .map_err(|e| ProviderError::NetworkError(format!("{}: {}", provider_name, e)))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|_| "Unknown error".to_string());
        return Err(ProviderError::from_status(provider_name, status, error_text).into());
    }

    response
        .json()
        .await
        .map_err(|e| ProviderError::ParseError(format!("{}: {}", provider_name, e)).into())
}

/// Send a GET request and parse the JSON response.
pub async fn get_and_parse(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider_name: &str,
    _operation: &str,
) -> anyhow::Result<Value> {
    let response = client
        .get(url)
        .header("Authorization", format!("Bearer {}", api_key))
        .send()
        .await
        .map_err(|e| ProviderError::NetworkError(format!("{}: {}", provider_name, e)))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|_| "Unknown error".to_string());
        return Err(ProviderError::from_status(provider_name, status, error_text).into());
    }

    response
        .json()
        .await
        .map_err(|e| ProviderError::ParseError(format!("{}: {}", provider_name, e)).into())
}

/// Send a streaming POST request, returning the raw response for SSE processing.
pub async fn send_streaming(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: &impl serde::Serialize,
    provider_name: &str,
) -> anyhow::Result<Option<reqwest::Response>> {
    let response = client
        .post(url)
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(body)
        .send()
        .await
        .map_err(|e| ProviderError::NetworkError(format!("{}: {}", provider_name, e)))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|_| "Unknown error".to_string());
        return Err(ProviderError::from_status(provider_name, status, error_text).into());
    }

    Ok(Some(response))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_bodies_keep_everything_the_caller_sent() {
        let messages = serde_json::json!([{"role": "user", "content": [
            {"type": "text", "text": "What's this?"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}]}]);
        let params: HashMap<String, Value> = [
            ("model", serde_json::json!("ignored")),
            ("max_completion_tokens", serde_json::json!(500)),
            ("reasoning_effort", serde_json::json!("high")),
            ("parallel_tool_calls", serde_json::json!(false)),
            (
                "thinking",
                serde_json::json!({"type": "enabled", "budget_tokens": 2048}),
            ),
            (
                "stream_options",
                serde_json::json!({"include_obfuscation": false}),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let body = openai_chat_body("gpt-x", messages.clone(), &params, true);
        assert_eq!(body["model"], "gpt-x");
        assert_eq!(body["messages"], messages);
        assert_eq!(body["max_completion_tokens"], 500);
        assert_eq!(body["reasoning_effort"], "high");
        assert_eq!(body["parallel_tool_calls"], false);
        assert!(body.get("thinking").is_none(), "Anthropic-only");
        assert_eq!(
            body["stream_options"],
            serde_json::json!({"include_obfuscation": false, "include_usage": true})
        );
        let plain = openai_chat_body("gpt-x", messages, &params, false);
        assert_eq!(plain["stream"], false);
        assert!(plain.get("stream_options").is_none());
    }

    #[test]
    fn test_parse_model_id_with_prefix() {
        assert_eq!(
            parse_model_id("groq/llama-3.1-70b", &["groq/"]),
            "llama-3.1-70b"
        );
    }

    #[test]
    fn test_parse_model_id_without_prefix() {
        assert_eq!(parse_model_id("llama-3.1-70b", &["groq/"]), "llama-3.1-70b");
    }

    #[test]
    fn test_parse_model_id_multiple_prefixes() {
        assert_eq!(
            parse_model_id("fireworks_ai/llama", &["fireworks_ai/", "fireworks/"]),
            "llama"
        );
        assert_eq!(
            parse_model_id("fireworks/llama", &["fireworks_ai/", "fireworks/"]),
            "llama"
        );
    }

    #[test]
    fn test_build_openai_request_basic() {
        let messages = serde_json::json!([{"role": "user", "content": "hello"}]);
        let params = HashMap::new();
        let req = build_openai_request("gpt-4", messages.clone(), &params, None);
        assert_eq!(req.model, "gpt-4");
        assert_eq!(req.stream, None);
    }

    #[test]
    fn test_build_openai_request_with_params() {
        let messages = serde_json::json!([{"role": "user", "content": "hello"}]);
        let mut params = HashMap::new();
        params.insert("temperature".to_string(), serde_json::json!(0.7));
        params.insert("max_tokens".to_string(), serde_json::json!(100));
        let req = build_openai_request("gpt-4", messages, &params, Some(true));
        assert_eq!(req.temperature, Some(0.7));
        assert_eq!(req.max_tokens, Some(100));
        assert_eq!(req.stream, Some(true));
    }
}
