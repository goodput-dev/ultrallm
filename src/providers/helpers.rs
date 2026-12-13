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

/// The body of an OpenAI-style embeddings request: the deployment's model,
/// the input, and the caller's other parameters (`dimensions`,
/// `encoding_format`, `user`, ...) as they are.
pub fn openai_embedding_body(model: &str, input: Value, params: &HashMap<String, Value>) -> Value {
    let mut body = serde_json::Map::new();
    for (key, value) in params {
        if !matches!(key.as_str(), "model" | "input") && !value.is_null() {
            body.insert(key.clone(), value.clone());
        }
    }
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert("input".into(), input);
    Value::Object(body)
}

/// Default upstream timeout when a deployment sets none. LiteLLM's default
/// is generous too; long generations must not be cut at the shared client's
/// 120 s.
pub const DEFAULT_UPSTREAM_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

/// Per-deployment HTTP options applied to every upstream request: the
/// deployment's `timeout` / `stream_timeout` and `extra_headers`.
#[derive(Debug, Clone, Default)]
pub struct RequestOptions {
    /// Total time for a non-streaming call.
    pub timeout: Option<std::time::Duration>,
    /// Time until the response headers of a streaming call arrive (the
    /// stream itself may then run as long as the model generates).
    pub stream_timeout: Option<std::time::Duration>,
    /// Extra headers (deployment `extra_headers`, OpenAI organization, ...).
    pub headers: Vec<(String, String)>,
}

impl RequestOptions {
    /// Options from a deployment's [`ProviderConfig`](super::registry::ProviderConfig).
    pub fn from_config(config: &super::registry::ProviderConfig) -> Self {
        let mut headers: Vec<(String, String)> = config
            .extra_headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        headers.sort();
        Self {
            timeout: config.timeout,
            stream_timeout: config.stream_timeout.or(config.timeout),
            headers,
        }
    }

    /// Add a header.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    fn apply(
        &self,
        mut builder: reqwest::RequestBuilder,
        streaming: bool,
    ) -> reqwest::RequestBuilder {
        for (k, v) in &self.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if streaming {
            // The reqwest timeout covers the whole body, so a stream gets a
            // day; `stream_timeout` is enforced on the headers in `send`.
            builder.timeout(std::time::Duration::from_secs(24 * 3600))
        } else {
            builder.timeout(self.timeout.unwrap_or(DEFAULT_UPSTREAM_TIMEOUT))
        }
    }
}

/// Send `builder` with the deployment's options; non-2xx becomes a
/// [`ProviderError::Upstream`] carrying the upstream status and error body.
pub async fn send_checked(
    builder: reqwest::RequestBuilder,
    opts: &RequestOptions,
    provider_name: &str,
    streaming: bool,
) -> anyhow::Result<reqwest::Response> {
    let builder = opts.apply(builder, streaming);
    let send = builder.send();
    let response = if streaming {
        let limit = opts.stream_timeout.unwrap_or(DEFAULT_UPSTREAM_TIMEOUT);
        match tokio::time::timeout(limit, send).await {
            Ok(r) => r,
            Err(_) => {
                return Err(ProviderError::Timeout(format!(
                    "{}: no response within {}s",
                    provider_name,
                    limit.as_secs_f64()
                ))
                .into())
            }
        }
    } else {
        send.await
    }
    .map_err(|e| ProviderError::from_reqwest(provider_name, e))?;

    if !response.status().is_success() {
        return Err(ProviderError::from_response(provider_name, response)
            .await
            .into());
    }
    Ok(response)
}

/// Send `builder` and parse a JSON response body.
pub async fn send_json(
    builder: reqwest::RequestBuilder,
    opts: &RequestOptions,
    provider_name: &str,
) -> anyhow::Result<Value> {
    let response = send_checked(builder, opts, provider_name, false).await?;
    response.json().await.map_err(|e| {
        match e.is_timeout() {
            true => ProviderError::from_reqwest(provider_name, e),
            false => ProviderError::ParseError(format!("{}: {}", provider_name, e)),
        }
        .into()
    })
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
    let builder = client
        .post(url)
        .header("Authorization", format!("Bearer {}", api_key))
        .json(body);
    send_json(builder, &RequestOptions::default(), provider_name).await
}

/// Send a GET request and parse the JSON response.
pub async fn get_and_parse(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    provider_name: &str,
    _operation: &str,
) -> anyhow::Result<Value> {
    let builder = client
        .get(url)
        .header("Authorization", format!("Bearer {}", api_key));
    send_json(builder, &RequestOptions::default(), provider_name).await
}

/// Send a streaming POST request, returning the raw response for SSE processing.
pub async fn send_streaming(
    client: &reqwest::Client,
    url: &str,
    api_key: &str,
    body: &impl serde::Serialize,
    provider_name: &str,
) -> anyhow::Result<Option<reqwest::Response>> {
    let builder = client
        .post(url)
        .header("Authorization", format!("Bearer {}", api_key))
        .json(body);
    send_checked(builder, &RequestOptions::default(), provider_name, true)
        .await
        .map(Some)
}

/// `Authorization: Bearer <key>` unless the key is empty (local servers).
pub fn bearer(builder: reqwest::RequestBuilder, api_key: &str) -> reqwest::RequestBuilder {
    if api_key.is_empty() {
        builder
    } else {
        builder.header("Authorization", format!("Bearer {}", api_key))
    }
}

/// Join a base URL and a path with exactly one slash.
pub fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// An OpenAI JSON body for images / speech: the client's params with the
/// deployment's model.
pub fn openai_model_body(model: &str, params: &HashMap<String, Value>) -> Value {
    let mut body: serde_json::Map<String, Value> = params
        .iter()
        .filter(|(k, v)| k.as_str() != "model" && !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if !model.is_empty() {
        body.insert("model".into(), Value::String(model.to_string()));
    } else if let Some(m) = params.get("model") {
        body.insert("model".into(), m.clone());
    }
    Value::Object(body)
}

/// An OpenAI multipart form for transcriptions / translations.
pub fn openai_audio_form(
    model: &str,
    file: super::AudioFile,
    fields: Vec<(String, String)>,
) -> anyhow::Result<reqwest::multipart::Form> {
    let mut part = reqwest::multipart::Part::bytes(file.bytes).file_name(file.filename);
    if let Some(ct) = file.content_type.as_deref() {
        part = part.mime_str(ct)?;
    }
    let mut form = reqwest::multipart::Form::new().part("file", part);
    let mut has_model = false;
    for (k, v) in fields {
        if k == "model" {
            if model.is_empty() {
                has_model = true;
                form = form.text(k, v);
            }
            continue;
        }
        form = form.text(k, v);
    }
    if !has_model {
        form = form.text("model", model.to_string());
    }
    Ok(form)
}

/// Send a request and return the body as-is with its content type.
pub async fn send_raw(
    builder: reqwest::RequestBuilder,
    opts: &RequestOptions,
    provider_name: &str,
) -> anyhow::Result<super::RawResponse> {
    let response = send_checked(builder, opts, provider_name, false).await?;
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let body = response
        .bytes()
        .await
        .map_err(|e| ProviderError::from_reqwest(provider_name, e))?
        .to_vec();
    Ok(super::RawResponse { content_type, body })
}

/// Text of a rerank document (a string, or an object's `text`).
pub fn rerank_doc_text(doc: &Value) -> String {
    match doc {
        Value::String(s) => s.clone(),
        other => other
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| other.to_string()),
    }
}

/// A Cohere-style rerank body (`model`, `query`, `documents`, `top_n` under
/// `top_field`) plus every other client parameter.
pub fn rerank_body(
    model: &str,
    query: &str,
    documents: &[Value],
    params: &HashMap<String, Value>,
    top_field: &str,
) -> Value {
    let docs: Vec<Value> = if top_field == "top_k" {
        // Voyage takes plain strings.
        documents
            .iter()
            .map(|d| Value::String(rerank_doc_text(d)))
            .collect()
    } else {
        documents.to_vec()
    };
    let mut body = serde_json::Map::new();
    for (k, v) in params {
        if v.is_null()
            || matches!(
                k.as_str(),
                "model" | "query" | "documents" | "max_chunks_per_doc"
            )
        {
            continue;
        }
        let key = if k == "top_n" { top_field } else { k.as_str() };
        body.insert(key.to_string(), v.clone());
    }
    body.insert("model".into(), Value::String(model.to_string()));
    body.insert("query".into(), Value::String(query.to_string()));
    body.insert("documents".into(), Value::Array(docs));
    Value::Object(body)
}

/// Normalise a rerank answer (`results` from Cohere / Jina / Together,
/// `data` from Voyage) to `{id, results: [{index, relevance_score,
/// document?}], meta}`.
pub fn normalize_rerank_response(
    resp: &Value,
    documents: &[Value],
    params: &HashMap<String, Value>,
    model: &str,
) -> Value {
    let return_documents = params
        .get("return_documents")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let items = resp
        .get("results")
        .or_else(|| resp.get("data"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let results: Vec<Value> = items
        .iter()
        .map(|r| {
            let index = r.get("index").and_then(Value::as_u64).unwrap_or(0);
            let mut out = serde_json::json!({
                "index": index,
                "relevance_score": r.get("relevance_score").cloned().unwrap_or(serde_json::json!(0.0)),
            });
            match r.get("document") {
                Some(Value::String(s)) => out["document"] = serde_json::json!({"text": s}),
                Some(doc @ Value::Object(_)) => out["document"] = doc.clone(),
                _ if return_documents => {
                    if let Some(d) = documents.get(index as usize) {
                        out["document"] = serde_json::json!({"text": rerank_doc_text(d)});
                    }
                }
                _ => {}
            }
            out
        })
        .collect();
    let meta =
        resp.get("meta")
            .cloned()
            .unwrap_or_else(|| match resp.pointer("/usage/total_tokens") {
                Some(t) => serde_json::json!({"billed_units": {"total_tokens": t}}),
                None => Value::Null,
            });
    serde_json::json!({
        "id": resp.get("id").cloned().unwrap_or_else(|| Value::String(uuid::Uuid::new_v4().to_string())),
        "model": model,
        "results": results,
        "meta": meta,
    })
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
