//! Cohere provider (API v2).
//!
//! - Chat: `POST {base}/v2/chat` (plain and SSE streaming), for `cohere_chat/<model>`
//!   and `cohere/<model>`. <https://docs.cohere.com/reference/chat>
//! - Embeddings: `POST {base}/v2/embed`. <https://docs.cohere.com/reference/embed>
//! - Rerank: `POST {base}/v2/rerank`. <https://docs.cohere.com/reference/rerank>
//!
//! Default base `https://api.cohere.com`; `Authorization: Bearer <COHERE_API_KEY>`.

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

use crate::providers::helpers::{bearer, send_checked, send_json, RequestOptions};
use crate::providers::registry::ProviderConfig;
use crate::providers::{http_client, ProviderTrait};

/// Default Cohere API base.
pub const COHERE_DEFAULT_BASE: &str = "https://api.cohere.com";

/// Cohere provider
pub struct CohereProvider {
    client: &'static Client,
    api_key: String,
    model_id: String,
    base_url: String,
    opts: RequestOptions,
}

/// Normalise a Cohere api_base: accept `https://api.cohere.com`, `.../v1`,
/// `.../v2` or a full endpoint URL, return the host base.
pub fn cohere_base(api_base: &str) -> String {
    let mut base = api_base.trim_end_matches('/').to_string();
    for suffix in ["/chat", "/embed", "/rerank", "/v2", "/v1"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.to_string();
        }
    }
    base
}

impl CohereProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: http_client::get_client(),
            api_key,
            model_id,
            base_url: COHERE_DEFAULT_BASE.to_string(),
            opts: RequestOptions::default(),
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id =
            crate::providers::helpers::parse_model_id(model, &["cohere_chat/", "cohere/"]);
        Ok(Self::new(api_key, model_id))
    }

    /// Create a provider for a deployment.
    pub fn from_config(cfg: &ProviderConfig) -> Result<Self> {
        let mut p = Self::from_model_string(&cfg.model, cfg.require_api_key("cohere")?)?;
        if let Some(base) = cfg.api_base.as_deref().filter(|b| !b.is_empty()) {
            p.base_url = cohere_base(base);
        }
        p.opts = RequestOptions::from_config(cfg);
        Ok(p)
    }

    fn post(&self, path: &str, body: &Value) -> reqwest::RequestBuilder {
        bearer(
            self.client.post(format!("{}/{}", self.base_url, path)),
            &self.api_key,
        )
        .json(body)
    }
}

/// Build a Cohere v2 chat body from OpenAI messages and parameters.
pub fn build_cohere_chat_request(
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
        let role = match m.get("role").and_then(Value::as_str).unwrap_or("user") {
            "developer" => "system",
            r => r,
        };
        let mut msg = Map::new();
        msg.insert("role".into(), json!(role));
        let content = m.get("content").cloned().unwrap_or(Value::Null);
        let content = match content {
            Value::Array(parts) => Value::Array(
                parts
                    .into_iter()
                    .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
                    .map(|p| json!({"type": "text", "text": p.get("text").cloned().unwrap_or(json!(""))}))
                    .collect(),
            ),
            other => other,
        };
        if !content.is_null() {
            msg.insert("content".into(), content);
        }
        if let Some(calls) = m.get("tool_calls").filter(|v| v.is_array()) {
            msg.insert("tool_calls".into(), calls.clone());
        }
        if let Some(id) = m.get("tool_call_id") {
            msg.insert("tool_call_id".into(), id.clone());
        }
        out.push(Value::Object(msg));
    }

    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("messages".into(), Value::Array(out));
    body.insert("stream".into(), json!(stream));
    for (from, to) in [
        ("temperature", "temperature"),
        ("top_p", "p"),
        ("top_k", "k"),
        ("seed", "seed"),
        ("frequency_penalty", "frequency_penalty"),
        ("presence_penalty", "presence_penalty"),
        ("tools", "tools"),
        ("documents", "documents"),
        ("safety_mode", "safety_mode"),
    ] {
        if let Some(v) = params.get(from).filter(|v| !v.is_null()) {
            body.insert(to.into(), v.clone());
        }
    }
    if let Some(v) = params
        .get("max_completion_tokens")
        .or_else(|| params.get("max_tokens"))
        .filter(|v| !v.is_null())
    {
        body.insert("max_tokens".into(), v.clone());
    }
    match params.get("stop") {
        Some(Value::String(s)) => {
            body.insert("stop_sequences".into(), json!([s]));
        }
        Some(Value::Array(a)) => {
            body.insert("stop_sequences".into(), Value::Array(a.clone()));
        }
        _ => {}
    }
    match params.get("tool_choice").and_then(Value::as_str) {
        Some("required") => {
            body.insert("tool_choice".into(), json!("REQUIRED"));
        }
        Some("none") => {
            body.insert("tool_choice".into(), json!("NONE"));
        }
        _ => {}
    }
    if let Some(rf) = params.get("response_format") {
        match rf.get("type").and_then(Value::as_str) {
            Some("json_object") => {
                body.insert("response_format".into(), json!({"type": "json_object"}));
            }
            Some("json_schema") => {
                let mut f = json!({"type": "json_object"});
                if let Some(s) = rf.pointer("/json_schema/schema") {
                    f["json_schema"] = s.clone();
                }
                body.insert("response_format".into(), f);
            }
            _ => {}
        }
    }
    Ok(Value::Object(body))
}

/// Cohere v2 `finish_reason` -> OpenAI.
pub fn map_cohere_finish_reason(reason: Option<&str>) -> &'static str {
    match reason {
        Some("MAX_TOKENS") => "length",
        Some("TOOL_CALL") => "tool_calls",
        Some("ERROR_TOXIC") => "content_filter",
        _ => "stop",
    }
}

/// Cohere v2 usage -> OpenAI usage (`usage.tokens`, else `usage.billed_units`).
pub fn cohere_usage_to_openai(usage: &Value) -> Value {
    let u = usage
        .get("tokens")
        .or_else(|| usage.get("billed_units"))
        .unwrap_or(&Value::Null);
    let input = u.get("input_tokens").and_then(Value::as_f64).unwrap_or(0.0) as u64;
    let output = u
        .get("output_tokens")
        .and_then(Value::as_f64)
        .unwrap_or(0.0) as u64;
    json!({"prompt_tokens": input, "completion_tokens": output, "total_tokens": input + output})
}

/// Cohere v2 chat response -> OpenAI `chat.completion`.
pub fn cohere_response_to_openai(resp: &Value, model: &str) -> Value {
    let text: String = resp
        .pointer("/message/content")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    let tool_calls = resp
        .pointer("/message/tool_calls")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .cloned();
    let mut msg = json!({"role": "assistant", "content": text});
    if let Some(calls) = tool_calls {
        msg["tool_calls"] = Value::Array(calls);
    }
    json!({
        "id": resp.get("id").cloned().unwrap_or_else(|| json!(format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()))),
        "object": "chat.completion",
        "created": chrono::Utc::now().timestamp(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": msg,
            "finish_reason": map_cohere_finish_reason(resp.get("finish_reason").and_then(Value::as_str)),
        }],
        "usage": cohere_usage_to_openai(resp.get("usage").unwrap_or(&Value::Null)),
    })
}

fn doc_text(doc: &Value) -> String {
    match doc {
        Value::String(s) => s.clone(),
        other => other
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| other.to_string()),
    }
}

#[async_trait]
impl ProviderTrait for CohereProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let body = build_cohere_chat_request(&self.model_id, &messages, &params, false)?;
        let resp = send_json(self.post("v2/chat", &body), &self.opts, "cohere").await?;
        Ok(cohere_response_to_openai(&resp, &self.model_id))
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let body = build_cohere_chat_request(&self.model_id, &messages, &params, true)?;
        send_checked(self.post("v2/chat", &body), &self.opts, "cohere", true)
            .await
            .map(Some)
    }

    fn supports_streaming(&self) -> bool {
        true
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let texts: Vec<String> = match &input {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a.iter().map(doc_text).collect(),
            _ => {
                return Err(anyhow!(
                    "Cohere embeddings take a string or a list of strings"
                ))
            }
        };
        let mut body = json!({
            "model": self.model_id,
            "texts": texts,
            "input_type": params.get("input_type").and_then(Value::as_str).unwrap_or("search_document"),
            "embedding_types": ["float"],
        });
        if let Some(d) = params.get("dimensions").filter(|v| !v.is_null()) {
            body["output_dimension"] = d.clone();
        }
        if let Some(t) = params.get("truncate").filter(|v| !v.is_null()) {
            body["truncate"] = t.clone();
        }
        let resp = send_json(self.post("v2/embed", &body), &self.opts, "cohere").await?;
        let vectors = resp
            .pointer("/embeddings/float")
            .or_else(|| resp.get("embeddings").filter(|e| e.is_array()))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let data: Vec<Value> = vectors
            .into_iter()
            .enumerate()
            .map(|(i, e)| json!({"object": "embedding", "index": i, "embedding": e}))
            .collect();
        let tokens = resp
            .pointer("/meta/billed_units/input_tokens")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as u64;
        Ok(json!({
            "object": "list",
            "data": data,
            "model": self.model_id,
            "usage": {"prompt_tokens": tokens, "total_tokens": tokens}
        }))
    }

    async fn rerank(
        &self,
        query: String,
        documents: Vec<Value>,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let texts: Vec<String> = documents.iter().map(doc_text).collect();
        let mut body = json!({"model": self.model_id, "query": query, "documents": texts});
        if let Some(n) = params.get("top_n").filter(|v| !v.is_null()) {
            body["top_n"] = n.clone();
        }
        if let Some(n) = params.get("max_tokens_per_doc").filter(|v| !v.is_null()) {
            body["max_tokens_per_doc"] = n.clone();
        }
        let resp = send_json(self.post("v2/rerank", &body), &self.opts, "cohere").await?;
        let return_documents = params
            .get("return_documents")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let results: Vec<Value> = resp
            .get("results")
            .and_then(Value::as_array)
            .map(|rs| {
                rs.iter()
                    .map(|r| {
                        let index = r.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let mut out = json!({
                            "index": index,
                            "relevance_score": r.get("relevance_score").cloned().unwrap_or(json!(0.0)),
                        });
                        if return_documents {
                            if let Some(t) = texts.get(index) {
                                out["document"] = json!({"text": t});
                            }
                        }
                        out
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({
            "id": resp.get("id").cloned().unwrap_or_else(|| json!(uuid::Uuid::new_v4().to_string())),
            "model": self.model_id,
            "results": results,
            "meta": resp.get("meta").cloned().unwrap_or(Value::Null),
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        let resp = send_json(
            bearer(
                self.client.get(format!("{}/v1/models", self.base_url)),
                &self.api_key,
            ),
            &self.opts,
            "cohere",
        )
        .await?;
        let data: Vec<Value> = resp
            .get("models")
            .and_then(Value::as_array)
            .map(|ms| {
                ms.iter()
                    .map(|m| json!({"id": m.get("name").cloned().unwrap_or(json!("")), "object": "model", "owned_by": "cohere"}))
                    .collect()
            })
            .unwrap_or_default();
        Ok(json!({"object": "list", "data": data}))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "cohere",
            "supports_streaming": true,
            "supports_function_calling": true,
        })
    }

    fn get_provider_name(&self) -> &str {
        "cohere"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bases() {
        for b in [
            "https://api.cohere.com",
            "https://api.cohere.com/v1",
            "https://api.cohere.com/v2/",
            "https://api.cohere.com/v2/chat",
        ] {
            assert_eq!(cohere_base(b), "https://api.cohere.com");
        }
    }

    #[test]
    fn chat_mapping() {
        let params: HashMap<String, Value> = [
            ("top_p", json!(0.9)),
            ("max_tokens", json!(10)),
            ("stop", json!(["x"])),
            ("tool_choice", json!("required")),
            ("response_format", json!({"type": "json_object"})),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let body = build_cohere_chat_request(
            "command-r-plus",
            &json!([{"role": "system", "content": "s"}, {"role": "user", "content": "hi"}]),
            &params,
            false,
        )
        .unwrap();
        assert_eq!(body["p"], 0.9);
        assert_eq!(body["max_tokens"], 10);
        assert_eq!(body["stop_sequences"], json!(["x"]));
        assert_eq!(body["tool_choice"], "REQUIRED");
        assert_eq!(
            body["messages"][0],
            json!({"role": "system", "content": "s"})
        );
    }

    #[test]
    fn response_mapping() {
        let out = cohere_response_to_openai(
            &json!({"id": "x", "finish_reason": "COMPLETE",
                    "message": {"role": "assistant", "content": [{"type": "text", "text": "hey"}]},
                    "usage": {"billed_units": {"input_tokens": 3, "output_tokens": 2},
                              "tokens": {"input_tokens": 9, "output_tokens": 2}}}),
            "m",
        );
        assert_eq!(out["choices"][0]["message"]["content"], "hey");
        assert_eq!(out["usage"]["prompt_tokens"], 9);
        assert_eq!(out["choices"][0]["finish_reason"], "stop");
    }
}
