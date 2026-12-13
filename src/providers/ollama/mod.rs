//! Ollama provider (native API).
//!
//! Chat (`ollama/<model>` and `ollama_chat/<model>`) goes to `POST {api_base}/api/chat`
//! (plain and NDJSON streaming); embeddings to `POST {api_base}/api/embed`.
//! Default api_base `http://localhost:11434` (or OLLAMA_API_BASE). An
//! `api_key` (OLLAMA_API_KEY, e.g. for Ollama's hosted service) is sent as
//! `Authorization: Bearer`.
//! Reference: <https://github.com/ollama/ollama/blob/main/docs/api.md>.
//!
//! Note: LiteLLM sends `ollama/` chat requests to `/api/generate` with a
//! flattened prompt and recommends `ollama_chat/`; here both prefixes use
//! `/api/chat`, which keeps roles, images and tool calls.

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

use crate::providers::helpers::{bearer, send_checked, send_json, RequestOptions};
use crate::providers::registry::ProviderConfig;
use crate::providers::{http_client, ProviderTrait};

/// Default Ollama server.
pub const OLLAMA_DEFAULT_BASE: &str = "http://localhost:11434";

/// Ollama provider for local model inference
pub struct OllamaProvider {
    client: &'static Client,
    base_url: String,
    model_id: String,
    api_key: String,
    opts: RequestOptions,
}

impl OllamaProvider {
    pub fn new(base_url: String, model_id: String) -> Self {
        Self {
            client: http_client::get_client(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model_id,
            api_key: String::new(),
            opts: RequestOptions::default(),
        }
    }

    pub fn from_model_string(model: &str, base_url: Option<String>) -> Result<Self> {
        let model_id =
            crate::providers::helpers::parse_model_id(model, &["ollama_chat/", "ollama/"]);
        Ok(Self::new(
            base_url.unwrap_or_else(|| OLLAMA_DEFAULT_BASE.to_string()),
            model_id,
        ))
    }

    /// Create a provider for a deployment.
    pub fn from_config(cfg: &ProviderConfig) -> Result<Self> {
        let mut p =
            Self::from_model_string(&cfg.model, cfg.api_base.clone().filter(|b| !b.is_empty()))?;
        p.api_key = cfg.api_key.clone().unwrap_or_default();
        p.opts = RequestOptions::from_config(cfg);
        Ok(p)
    }

    fn url(&self, endpoint: &str) -> String {
        format!("{}/api/{}", self.base_url, endpoint)
    }

    fn post(&self, endpoint: &str, body: &Value) -> reqwest::RequestBuilder {
        bearer(self.client.post(self.url(endpoint)), &self.api_key).json(body)
    }
}

/// Split OpenAI content into Ollama `content` text and base64 `images`.
fn split_content(content: &Value) -> (String, Vec<String>) {
    match content {
        Value::String(s) => (s.clone(), vec![]),
        Value::Array(parts) => {
            let mut text = String::new();
            let mut images = Vec::new();
            for p in parts {
                match p.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        text.push_str(p.get("text").and_then(Value::as_str).unwrap_or(""))
                    }
                    Some("image_url") => {
                        let url = p
                            .pointer("/image_url/url")
                            .or_else(|| p.get("image_url"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        // Ollama takes raw base64; strip a data: URL header.
                        let data = url.split_once(";base64,").map(|(_, d)| d).unwrap_or(url);
                        images.push(data.to_string());
                    }
                    _ => {}
                }
            }
            (text, images)
        }
        Value::Null => (String::new(), vec![]),
        other => (other.to_string(), vec![]),
    }
}

/// Build an `/api/chat` body from OpenAI messages and parameters.
pub fn build_ollama_chat_request(
    model: &str,
    messages: &Value,
    params: &HashMap<String, Value>,
    stream: bool,
) -> Result<Value> {
    let msgs = messages
        .as_array()
        .ok_or_else(|| anyhow!("messages must be an array"))?;
    let mut out = Vec::new();
    for m in msgs {
        let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
        let (content, images) = split_content(m.get("content").unwrap_or(&Value::Null));
        let mut msg = Map::new();
        msg.insert(
            "role".into(),
            json!(if role == "developer" { "system" } else { role }),
        );
        msg.insert("content".into(), json!(content));
        if !images.is_empty() {
            msg.insert("images".into(), json!(images));
        }
        if let Some(calls) = m.get("tool_calls").and_then(Value::as_array) {
            let calls: Vec<Value> = calls
                .iter()
                .map(|c| {
                    let args = c
                        .pointer("/function/arguments")
                        .and_then(Value::as_str)
                        .and_then(|a| serde_json::from_str::<Value>(a).ok())
                        .unwrap_or_else(|| json!({}));
                    json!({"function": {"name": c.pointer("/function/name").cloned().unwrap_or(json!("")), "arguments": args}})
                })
                .collect();
            msg.insert("tool_calls".into(), Value::Array(calls));
        }
        out.push(Value::Object(msg));
    }

    let mut options = Map::new();
    for (from, to) in [
        ("temperature", "temperature"),
        ("top_p", "top_p"),
        ("top_k", "top_k"),
        ("seed", "seed"),
        ("frequency_penalty", "frequency_penalty"),
        ("presence_penalty", "presence_penalty"),
        ("num_ctx", "num_ctx"),
    ] {
        if let Some(v) = params.get(from).filter(|v| !v.is_null()) {
            options.insert(to.into(), v.clone());
        }
    }
    if let Some(v) = params
        .get("max_completion_tokens")
        .or_else(|| params.get("max_tokens"))
        .filter(|v| !v.is_null())
    {
        options.insert("num_predict".into(), v.clone());
    }
    match params.get("stop") {
        Some(Value::String(s)) => {
            options.insert("stop".into(), json!([s]));
        }
        Some(Value::Array(a)) => {
            options.insert("stop".into(), Value::Array(a.clone()));
        }
        _ => {}
    }

    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("messages".into(), Value::Array(out));
    body.insert("stream".into(), json!(stream));
    if !options.is_empty() {
        body.insert("options".into(), Value::Object(options));
    }
    if let Some(tools) = params.get("tools").filter(|v| v.is_array()) {
        body.insert("tools".into(), tools.clone());
    }
    // response_format -> format ("json" or a JSON schema)
    match params.get("response_format") {
        Some(rf) if rf.get("type").and_then(Value::as_str) == Some("json_object") => {
            body.insert("format".into(), json!("json"));
        }
        Some(rf) if rf.get("type").and_then(Value::as_str) == Some("json_schema") => {
            if let Some(schema) = rf.pointer("/json_schema/schema") {
                body.insert("format".into(), schema.clone());
            }
        }
        _ => {}
    }
    for key in ["format", "keep_alive", "think"] {
        if let Some(v) = params.get(key).filter(|v| !v.is_null()) {
            body.insert(key.into(), v.clone());
        }
    }
    Ok(Value::Object(body))
}

/// `/api/chat` response -> OpenAI `chat.completion`.
pub fn ollama_response_to_openai(resp: &Value, model: &str) -> Value {
    let message = resp.get("message").cloned().unwrap_or(json!({}));
    let content = message.get("content").and_then(Value::as_str).unwrap_or("");
    let tool_calls: Vec<Value> = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|calls| {
            calls
                .iter()
                .map(|c| {
                    let f = c.get("function").cloned().unwrap_or(json!({}));
                    let args = match f.get("arguments") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Null) | None => "{}".into(),
                        Some(other) => other.to_string(),
                    };
                    json!({
                        "id": format!("call_{}", uuid::Uuid::new_v4().simple()),
                        "type": "function",
                        "function": {"name": f.get("name").cloned().unwrap_or(json!("")), "arguments": args}
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let finish = if !tool_calls.is_empty() {
        "tool_calls"
    } else if resp.get("done_reason").and_then(Value::as_str) == Some("length") {
        "length"
    } else {
        "stop"
    };
    let mut msg = json!({"role": "assistant", "content": content});
    if !tool_calls.is_empty() {
        msg["tool_calls"] = Value::Array(tool_calls);
    }
    if let Some(t) = message
        .get("thinking")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
    {
        msg["reasoning_content"] = json!(t);
    }
    let prompt = resp
        .get("prompt_eval_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completion = resp.get("eval_count").and_then(Value::as_u64).unwrap_or(0);
    json!({
        "id": format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()),
        "object": "chat.completion",
        "created": chrono::Utc::now().timestamp(),
        "model": model,
        "choices": [{"index": 0, "message": msg, "finish_reason": finish}],
        "usage": {"prompt_tokens": prompt, "completion_tokens": completion, "total_tokens": prompt + completion}
    })
}

#[async_trait]
impl ProviderTrait for OllamaProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let body = build_ollama_chat_request(&self.model_id, &messages, &params, false)?;
        let resp = send_json(self.post("chat", &body), &self.opts, "ollama").await?;
        Ok(ollama_response_to_openai(&resp, &self.model_id))
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let body = build_ollama_chat_request(&self.model_id, &messages, &params, true)?;
        send_checked(self.post("chat", &body), &self.opts, "ollama", true)
            .await
            .map(Some)
    }

    fn supports_streaming(&self) -> bool {
        true
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let mut body = json!({"model": self.model_id, "input": input});
        if let Some(d) = params.get("dimensions").filter(|v| !v.is_null()) {
            body["dimensions"] = d.clone();
        }
        let resp = send_json(self.post("embed", &body), &self.opts, "ollama").await?;
        let data: Vec<Value> = resp
            .get("embeddings")
            .and_then(Value::as_array)
            .map(|es| {
                es.iter()
                    .enumerate()
                    .map(|(i, e)| json!({"object": "embedding", "index": i, "embedding": e}))
                    .collect()
            })
            .unwrap_or_default();
        let tokens = resp
            .get("prompt_eval_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        Ok(json!({
            "object": "list",
            "data": data,
            "model": self.model_id,
            "usage": {"prompt_tokens": tokens, "total_tokens": tokens}
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        let resp = send_json(
            bearer(self.client.get(self.url("tags")), &self.api_key),
            &self.opts,
            "ollama",
        )
        .await?;
        let data: Vec<Value> = resp
            .get("models")
            .and_then(Value::as_array)
            .map(|ms| {
                ms.iter()
                    .map(|m| json!({"id": m.get("name").cloned().unwrap_or(json!("")), "object": "model", "owned_by": "ollama"}))
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({"object": "list", "data": data}))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "ollama",
            "api_base": self.base_url,
            "supports_streaming": true,
            "supports_function_calling": true,
        })
    }

    fn get_provider_name(&self) -> &str {
        "ollama"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_and_default_base() {
        let p = OllamaProvider::from_model_string("ollama_chat/llama3.1:8b", None).unwrap();
        assert_eq!(p.model_id, "llama3.1:8b");
        assert_eq!(p.url("chat"), "http://localhost:11434/api/chat");
        let p = OllamaProvider::from_model_string("ollama/qwen2.5", Some("http://h:1/".into()))
            .unwrap();
        assert_eq!(p.model_id, "qwen2.5");
        assert_eq!(p.url("embed"), "http://h:1/api/embed");
    }

    #[test]
    fn chat_request_mapping() {
        let messages = json!([
            {"role": "system", "content": "sys"},
            {"role": "user", "content": [{"type": "text", "text": "see"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]},
            {"role": "assistant", "content": "", "tool_calls": [{"id": "c", "type": "function",
                "function": {"name": "f", "arguments": "{\"a\":1}"}}]},
            {"role": "tool", "tool_call_id": "c", "content": "ok"}
        ]);
        let params: HashMap<String, Value> = [
            ("temperature", json!(0.1)),
            ("max_tokens", json!(50)),
            ("stop", json!("X")),
            ("seed", json!(3)),
            ("response_format", json!({"type": "json_object"})),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let body = build_ollama_chat_request("m", &messages, &params, false).unwrap();
        assert_eq!(body["messages"][1]["images"], json!(["QUJD"]));
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["arguments"],
            json!({"a": 1})
        );
        assert_eq!(body["messages"][3]["role"], "tool");
        assert_eq!(
            body["options"],
            json!({"temperature": 0.1, "num_predict": 50, "stop": ["X"], "seed": 3})
        );
        assert_eq!(body["format"], "json");
        assert_eq!(body["stream"], false);
    }

    #[test]
    fn response_mapping() {
        let out = ollama_response_to_openai(
            &json!({"model": "m", "message": {"role": "assistant", "content": "",
                     "tool_calls": [{"function": {"name": "f", "arguments": {"x": 1}}}]},
                     "done": true, "done_reason": "stop", "prompt_eval_count": 4, "eval_count": 6}),
            "m",
        );
        assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(
            out["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
            "{\"x\":1}"
        );
        assert_eq!(out["usage"]["total_tokens"], 10);
    }
}
