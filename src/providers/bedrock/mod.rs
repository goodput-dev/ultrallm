//! AWS Bedrock provider: the Converse API for chat (plain and streaming),
//! the Anthropic Messages body over InvokeModel for `bedrock/invoke/anthropic.*`,
//! and InvokeModel for Titan / Cohere embeddings. Requests are signed with
//! AWS SigV4 ([`crate::providers::aws_sigv4`]), or sent with a Bedrock API
//! key (`Authorization: Bearer`) when no AWS credentials are configured.
//!
//! Wire formats:
//! - Converse: <https://docs.aws.amazon.com/bedrock/latest/APIReference/API_runtime_Converse.html>
//! - ConverseStream (AWS event stream, `application/vnd.amazon.eventstream`):
//!   <https://docs.aws.amazon.com/bedrock/latest/APIReference/API_runtime_ConverseStream.html>
//! - Titan text embeddings: <https://docs.aws.amazon.com/bedrock/latest/userguide/model-parameters-titan-embed-text.html>
//! - Cohere embed on Bedrock: <https://docs.aws.amazon.com/bedrock/latest/userguide/model-parameters-embed.html>

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use base64::Engine;
use reqwest::Client;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

use crate::providers::anthropic::{anthropic_response_to_openai, build_anthropic_request};
use crate::providers::aws_sigv4::{sign_reqwest, uri_encode, AwsCredentials};
use crate::providers::error::ProviderError;
use crate::providers::helpers::{send_checked, send_json, RequestOptions};
use crate::providers::registry::ProviderConfig;
use crate::providers::{http_client, ProviderTrait};

/// How a deployment talks to Bedrock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BedrockRoute {
    /// `bedrock/<model>` and `bedrock/converse/<model>`.
    Converse,
    /// `bedrock/invoke/<model>` (Anthropic Messages body for `anthropic.*`).
    Invoke,
}

/// AWS Bedrock provider
pub struct BedrockProvider {
    client: &'static Client,
    region: String,
    model_id: String,
    route: BedrockRoute,
    endpoint: String,
    credentials: Option<AwsCredentials>,
    api_key: Option<String>,
    opts: RequestOptions,
}

/// Split `bedrock/converse/x`, `bedrock/invoke/x`, `bedrock/x` into route and model id.
pub fn parse_bedrock_model(model: &str) -> (BedrockRoute, String) {
    let m = model.strip_prefix("bedrock/").unwrap_or(model);
    if let Some(rest) = m.strip_prefix("converse/") {
        (BedrockRoute::Converse, rest.to_string())
    } else if let Some(rest) = m.strip_prefix("invoke/") {
        (BedrockRoute::Invoke, rest.to_string())
    } else {
        (BedrockRoute::Converse, m.to_string())
    }
}

impl BedrockProvider {
    /// Kept for callers that build a provider by hand (SigV4 credentials, default endpoint).
    pub fn new(
        region: String,
        model_id: String,
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
    ) -> Self {
        let (route, model_id) = parse_bedrock_model(&model_id);
        Self {
            client: http_client::get_client(),
            endpoint: format!("https://bedrock-runtime.{region}.amazonaws.com"),
            region,
            model_id,
            route,
            credentials: Some(AwsCredentials {
                access_key_id,
                secret_access_key,
                session_token,
            }),
            api_key: None,
            opts: RequestOptions::default(),
        }
    }

    pub fn from_model_string(
        model: &str,
        region: String,
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
    ) -> Result<Self> {
        Ok(Self::new(
            region,
            model.to_string(),
            access_key_id,
            secret_access_key,
            session_token,
        ))
    }

    /// Create a provider for a deployment: `aws_*` parameters (or the AWS_*
    /// environment, filled by the registry), `aws_bedrock_runtime_endpoint`
    /// or `api_base` to override the endpoint, or `api_key` for Bedrock API
    /// keys when no access key is configured.
    pub fn from_config(cfg: &ProviderConfig) -> Result<Self> {
        let (route, model_id) = parse_bedrock_model(&cfg.model);
        let region = cfg
            .aws_region_name
            .clone()
            .or_else(|| cfg.param_str("region"))
            .unwrap_or_else(|| "us-east-1".to_string());
        let credentials = match (
            cfg.aws_access_key_id
                .clone()
                .or_else(|| cfg.param_str("access_key_id")),
            cfg.aws_secret_access_key
                .clone()
                .or_else(|| cfg.param_str("secret_access_key")),
        ) {
            (Some(access_key_id), Some(secret_access_key)) => Some(AwsCredentials {
                access_key_id,
                secret_access_key,
                session_token: cfg
                    .aws_session_token
                    .clone()
                    .or_else(|| cfg.param_str("session_token")),
            }),
            _ => None,
        };
        let api_key = cfg.api_key.clone().filter(|k| !k.is_empty());
        if credentials.is_none() && api_key.is_none() {
            return Err(anyhow!(
                "Bedrock needs aws_access_key_id + aws_secret_access_key (or AWS_ACCESS_KEY_ID / AWS_SECRET_ACCESS_KEY), or a Bedrock API key (api_key / AWS_BEARER_TOKEN_BEDROCK)"
            ));
        }
        let endpoint = cfg
            .aws_bedrock_runtime_endpoint
            .clone()
            .or_else(|| cfg.api_base.clone())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| format!("https://bedrock-runtime.{region}.amazonaws.com"))
            .trim_end_matches('/')
            .to_string();
        Ok(Self {
            client: http_client::get_client(),
            region,
            model_id,
            route,
            endpoint,
            credentials,
            api_key,
            opts: RequestOptions::from_config(cfg),
        })
    }

    /// The Bedrock model id (or ARN) sent in the URL.
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    fn url(&self, action: &str) -> String {
        format!(
            "{}/model/{}/{}",
            self.endpoint,
            uri_encode(&self.model_id, false),
            action
        )
    }

    /// A signed POST of `body` to `/model/{id}/{action}`.
    fn signed_post(
        &self,
        action: &str,
        body: &Value,
        accept: &str,
    ) -> Result<reqwest::RequestBuilder> {
        let bytes = serde_json::to_vec(body)?;
        let mut builder = self
            .client
            .post(self.url(action))
            .header("content-type", "application/json")
            .header("accept", accept);
        for (k, v) in &self.opts.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let builder = builder.body(bytes);
        match &self.credentials {
            Some(creds) => {
                let (client, request) = builder.build_split();
                let mut request = request?;
                sign_reqwest(
                    &mut request,
                    creds,
                    &self.region,
                    "bedrock",
                    chrono::Utc::now(),
                );
                Ok(reqwest::RequestBuilder::from_parts(client, request))
            }
            None => Ok(builder.bearer_auth(self.api_key.clone().unwrap_or_default())),
        }
    }

    fn is_anthropic(&self) -> bool {
        self.model_id.contains("anthropic.")
    }
}

// ---------------------------------------------------------------------------
// OpenAI -> Converse
// ---------------------------------------------------------------------------

fn text_of(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn image_block(url: &str) -> Result<Value> {
    let rest = url
        .strip_prefix("data:")
        .ok_or_else(|| anyhow!("Bedrock Converse accepts images as data: URLs only"))?;
    let (meta, data) = rest
        .split_once(',')
        .ok_or_else(|| anyhow!("malformed data URL"))?;
    let mime = meta.split(';').next().unwrap_or("image/png");
    let format = mime.strip_prefix("image/").unwrap_or("png");
    let format = if format == "jpg" { "jpeg" } else { format };
    Ok(json!({"image": {"format": format, "source": {"bytes": data}}}))
}

fn content_blocks(content: &Value) -> Result<Vec<Value>> {
    match content {
        Value::Null => Ok(vec![]),
        Value::String(s) => Ok(if s.is_empty() {
            vec![]
        } else {
            vec![json!({"text": s})]
        }),
        Value::Array(parts) => {
            let mut out = Vec::new();
            for p in parts {
                match p.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        out.push(json!({"text": p.get("text").cloned().unwrap_or(json!(""))}))
                    }
                    Some("image_url") => {
                        let url = p
                            .pointer("/image_url/url")
                            .or_else(|| p.get("image_url"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        out.push(image_block(url)?);
                    }
                    _ => {}
                }
            }
            Ok(out)
        }
        other => Ok(vec![json!({"text": other.to_string()})]),
    }
}

fn push_message(out: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    // Converse requires alternating roles: merge consecutive same-role turns.
    if let Some(last) = out.last_mut() {
        if last["role"] == role {
            if let Some(arr) = last["content"].as_array_mut() {
                arr.extend(blocks);
                return;
            }
        }
    }
    out.push(json!({"role": role, "content": blocks}));
}

/// Build a Converse request body from OpenAI messages and parameters.
pub fn build_converse_request(messages: &Value, params: &HashMap<String, Value>) -> Result<Value> {
    let msgs = messages
        .as_array()
        .ok_or_else(|| anyhow!("messages must be an array"))?;
    let mut system = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for m in msgs {
        let role = m.get("role").and_then(Value::as_str).unwrap_or("user");
        let content = m.get("content").cloned().unwrap_or(Value::Null);
        match role {
            "system" | "developer" => {
                let t = text_of(&content);
                if !t.is_empty() {
                    system.push(json!({"text": t}));
                }
            }
            "assistant" => {
                let mut blocks = content_blocks(&content)?;
                if let Some(calls) = m.get("tool_calls").and_then(Value::as_array) {
                    for c in calls {
                        let args = c
                            .pointer("/function/arguments")
                            .and_then(Value::as_str)
                            .unwrap_or("{}");
                        let input: Value = serde_json::from_str(args).unwrap_or_else(|_| json!({}));
                        blocks.push(json!({"toolUse": {
                            "toolUseId": c.get("id").cloned().unwrap_or(json!("")),
                            "name": c.pointer("/function/name").cloned().unwrap_or(json!("")),
                            "input": input,
                        }}));
                    }
                }
                push_message(&mut out, "assistant", blocks);
            }
            "tool" | "function" => {
                let block = json!({"toolResult": {
                    "toolUseId": m.get("tool_call_id").cloned().unwrap_or(json!("")),
                    "content": [{"text": text_of(&content)}],
                }});
                push_message(&mut out, "user", vec![block]);
            }
            _ => {
                let blocks = content_blocks(&content)?;
                push_message(&mut out, "user", blocks);
            }
        }
    }

    let mut body = Map::new();
    body.insert("messages".into(), Value::Array(out));
    if !system.is_empty() {
        body.insert("system".into(), Value::Array(system));
    }

    let mut inference = Map::new();
    if let Some(v) = params
        .get("max_completion_tokens")
        .or_else(|| params.get("max_tokens"))
        .filter(|v| !v.is_null())
    {
        inference.insert("maxTokens".into(), v.clone());
    }
    if let Some(v) = params.get("temperature").filter(|v| !v.is_null()) {
        inference.insert("temperature".into(), v.clone());
    }
    if let Some(v) = params.get("top_p").filter(|v| !v.is_null()) {
        inference.insert("topP".into(), v.clone());
    }
    match params.get("stop") {
        Some(Value::String(s)) => {
            inference.insert("stopSequences".into(), json!([s]));
        }
        Some(Value::Array(a)) => {
            inference.insert("stopSequences".into(), Value::Array(a.clone()));
        }
        _ => {}
    }
    if !inference.is_empty() {
        body.insert("inferenceConfig".into(), Value::Object(inference));
    }

    let tool_choice = params.get("tool_choice");
    let tools_off = matches!(tool_choice, Some(Value::String(s)) if s == "none");
    if let (Some(Value::Array(tools)), false) = (params.get("tools"), tools_off) {
        let specs: Vec<Value> = tools
            .iter()
            .filter_map(|t| t.get("function"))
            .map(|f| {
                let mut spec = Map::new();
                spec.insert("name".into(), f.get("name").cloned().unwrap_or(json!("")));
                if let Some(d) = f.get("description") {
                    spec.insert("description".into(), d.clone());
                }
                spec.insert(
                    "inputSchema".into(),
                    json!({"json": f.get("parameters").cloned().unwrap_or(json!({"type": "object", "properties": {}}))}),
                );
                json!({"toolSpec": spec})
            })
            .collect();
        if !specs.is_empty() {
            let mut cfg = Map::new();
            cfg.insert("tools".into(), Value::Array(specs));
            match tool_choice {
                Some(Value::String(s)) if s == "required" => {
                    cfg.insert("toolChoice".into(), json!({"any": {}}));
                }
                Some(Value::String(s)) if s == "auto" => {
                    cfg.insert("toolChoice".into(), json!({"auto": {}}));
                }
                Some(Value::Object(o)) => {
                    if let Some(name) = o.get("function").and_then(|f| f.get("name")) {
                        cfg.insert("toolChoice".into(), json!({"tool": {"name": name}}));
                    }
                }
                _ => {}
            }
            body.insert("toolConfig".into(), Value::Object(cfg));
        }
    }
    if let Some(Value::Object(extra)) = params.get("additionalModelRequestFields") {
        body.insert(
            "additionalModelRequestFields".into(),
            Value::Object(extra.clone()),
        );
    } else if let Some(k) = params.get("top_k").filter(|v| !v.is_null()) {
        body.insert("additionalModelRequestFields".into(), json!({"top_k": k}));
    }
    Ok(Value::Object(body))
}

/// Map a Converse `stopReason` to an OpenAI `finish_reason`.
pub fn map_converse_stop_reason(reason: Option<&str>) -> &'static str {
    match reason {
        Some("max_tokens") | Some("model_context_window_exceeded") => "length",
        Some("tool_use") => "tool_calls",
        Some("content_filtered") | Some("guardrail_intervened") => "content_filter",
        _ => "stop",
    }
}

/// Converse `usage` -> OpenAI `usage`.
pub fn converse_usage_to_openai(usage: &Value) -> Value {
    let input = usage
        .get("inputTokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = usage
        .get("outputTokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total = usage
        .get("totalTokens")
        .and_then(Value::as_u64)
        .unwrap_or(input + output);
    let mut u = json!({"prompt_tokens": input, "completion_tokens": output, "total_tokens": total});
    if let Some(cached) = usage.get("cacheReadInputTokens").and_then(Value::as_u64) {
        u["prompt_tokens_details"] = json!({"cached_tokens": cached});
    }
    u
}

/// Converse response -> OpenAI `chat.completion`.
pub fn converse_response_to_openai(resp: &Value, model: &str) -> Value {
    let mut text = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    if let Some(blocks) = resp
        .pointer("/output/message/content")
        .and_then(Value::as_array)
    {
        for b in blocks {
            if let Some(t) = b.get("text").and_then(Value::as_str) {
                text.push_str(t);
            } else if let Some(tu) = b.get("toolUse") {
                tool_calls.push(json!({
                    "id": tu.get("toolUseId").cloned().unwrap_or(json!("")),
                    "type": "function",
                    "function": {
                        "name": tu.get("name").cloned().unwrap_or(json!("")),
                        "arguments": tu.get("input").map(|i| i.to_string()).unwrap_or_else(|| "{}".into()),
                    }
                }));
            } else if let Some(r) = b
                .pointer("/reasoningContent/reasoningText/text")
                .and_then(Value::as_str)
            {
                reasoning.push_str(r);
            }
        }
    }
    let mut message = json!({
        "role": "assistant",
        "content": if text.is_empty() && !tool_calls.is_empty() { Value::Null } else { Value::String(text) },
    });
    if !tool_calls.is_empty() {
        message["tool_calls"] = Value::Array(tool_calls);
    }
    if !reasoning.is_empty() {
        message["reasoning_content"] = Value::String(reasoning);
    }
    json!({
        "id": format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()),
        "object": "chat.completion",
        "created": chrono::Utc::now().timestamp(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": map_converse_stop_reason(resp.get("stopReason").and_then(Value::as_str)),
        }],
        "usage": converse_usage_to_openai(resp.get("usage").unwrap_or(&Value::Null)),
    })
}

/// Anthropic Messages body for InvokeModel: no `model` / `stream`, plus
/// `anthropic_version: bedrock-2023-05-31`.
fn anthropic_invoke_body(messages: &Value, params: &HashMap<String, Value>) -> Result<Value> {
    let mut body = build_anthropic_request(messages, params, false)?;
    if let Some(obj) = body.as_object_mut() {
        obj.remove("model");
        obj.remove("stream");
        obj.insert("anthropic_version".into(), json!("bedrock-2023-05-31"));
    }
    Ok(body)
}

fn input_strings(input: &Value) -> Result<Vec<String>> {
    match input {
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Array(a) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| anyhow!("Bedrock embeddings take text input"))
            })
            .collect(),
        _ => Err(anyhow!("Bedrock embeddings take text input")),
    }
}

#[async_trait]
impl ProviderTrait for BedrockProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        if self.route == BedrockRoute::Invoke {
            if !self.is_anthropic() {
                return Err(ProviderError::Unsupported(format!(
                    "bedrock/invoke/ is implemented for anthropic.* models; use bedrock/converse/{} instead",
                    self.model_id
                ))
                .into());
            }
            let body = anthropic_invoke_body(&messages, &params)?;
            let resp = send_json(
                self.signed_post("invoke", &body, "application/json")?,
                &self.opts,
                "bedrock",
            )
            .await?;
            return Ok(anthropic_response_to_openai(&resp, &self.model_id));
        }
        let body = build_converse_request(&messages, &params)?;
        let resp = send_json(
            self.signed_post("converse", &body, "application/json")?,
            &self.opts,
            "bedrock",
        )
        .await?;
        Ok(converse_response_to_openai(&resp, &self.model_id))
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        if self.route == BedrockRoute::Invoke {
            // invoke-with-response-stream wraps Anthropic events in base64
            // event-stream frames; not translated yet.
            return Ok(None);
        }
        let body = build_converse_request(&messages, &params)?;
        let builder = self.signed_post(
            "converse-stream",
            &body,
            "application/vnd.amazon.eventstream",
        )?;
        send_checked(builder, &self.opts, "bedrock", true)
            .await
            .map(Some)
    }

    fn supports_streaming(&self) -> bool {
        self.route == BedrockRoute::Converse
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let texts = input_strings(&input)?;
        let mut data = Vec::new();
        let mut tokens = 0u64;
        if self.model_id.contains("cohere.embed") {
            let input_type = params
                .get("input_type")
                .and_then(Value::as_str)
                .unwrap_or("search_document");
            let body = json!({"texts": texts, "input_type": input_type});
            let resp = send_json(
                self.signed_post("invoke", &body, "application/json")?,
                &self.opts,
                "bedrock",
            )
            .await?;
            let embeddings = resp
                .get("embeddings")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for (i, e) in embeddings.into_iter().enumerate() {
                data.push(json!({"object": "embedding", "index": i, "embedding": e}));
            }
        } else if self.model_id.contains("titan-embed") {
            // Titan embeds one text per call.
            for (i, text) in texts.iter().enumerate() {
                let mut body = json!({"inputText": text});
                if let Some(d) = params.get("dimensions").filter(|v| !v.is_null()) {
                    body["dimensions"] = d.clone();
                }
                let resp = send_json(
                    self.signed_post("invoke", &body, "application/json")?,
                    &self.opts,
                    "bedrock",
                )
                .await?;
                tokens += resp
                    .get("inputTextTokenCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                data.push(json!({
                    "object": "embedding",
                    "index": i,
                    "embedding": resp.get("embedding").cloned().unwrap_or(json!([])),
                }));
            }
        } else {
            return Err(ProviderError::Unsupported(format!(
                "Bedrock embeddings are implemented for amazon.titan-embed-* and cohere.embed-* (got {})",
                self.model_id
            ))
            .into());
        }
        Ok(json!({
            "object": "list",
            "data": data,
            "model": self.model_id,
            "usage": {"prompt_tokens": tokens, "total_tokens": tokens},
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        Ok(json!({
            "object": "list",
            "data": [{"id": self.model_id, "object": "model", "owned_by": "amazon-bedrock"}]
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "bedrock",
            "region": self.region,
            "supports_streaming": self.route == BedrockRoute::Converse,
            "supports_function_calling": true,
        })
    }

    fn get_provider_name(&self) -> &str {
        "bedrock"
    }
}

// ---------------------------------------------------------------------------
// AWS event stream framing (application/vnd.amazon.eventstream)
// ---------------------------------------------------------------------------

/// One decoded event-stream message: its string headers and payload.
#[derive(Debug, Clone, PartialEq)]
pub struct EventStreamMessage {
    pub headers: HashMap<String, String>,
    pub payload: Vec<u8>,
}

/// Incremental decoder for the AWS event-stream binary framing:
/// `total_len:u32 | headers_len:u32 | prelude_crc:u32 | headers | payload | message_crc:u32`
/// (big-endian). CRCs are verified.
#[derive(Default)]
pub struct EventStreamDecoder {
    buf: Vec<u8>,
}

impl EventStreamDecoder {
    /// Feed bytes; returns every complete message (or an error on a corrupt frame).
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<EventStreamMessage>> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            if self.buf.len() < 12 {
                break;
            }
            let total = u32::from_be_bytes(self.buf[0..4].try_into().unwrap()) as usize;
            let headers_len = u32::from_be_bytes(self.buf[4..8].try_into().unwrap()) as usize;
            let prelude_crc = u32::from_be_bytes(self.buf[8..12].try_into().unwrap());
            if crc32(&self.buf[0..8]) != prelude_crc {
                return Err(anyhow!("bedrock event stream: prelude CRC mismatch"));
            }
            if total < 16 || headers_len + 16 > total {
                return Err(anyhow!("bedrock event stream: bad frame lengths"));
            }
            if self.buf.len() < total {
                break;
            }
            let frame: Vec<u8> = self.buf.drain(..total).collect();
            let msg_crc = u32::from_be_bytes(frame[total - 4..].try_into().unwrap());
            if crc32(&frame[..total - 4]) != msg_crc {
                return Err(anyhow!("bedrock event stream: message CRC mismatch"));
            }
            let headers = parse_headers(&frame[12..12 + headers_len])?;
            let payload = frame[12 + headers_len..total - 4].to_vec();
            out.push(EventStreamMessage { headers, payload });
        }
        Ok(out)
    }

    /// Whether undecoded bytes remain (a truncated frame at end of stream).
    pub fn has_partial(&self) -> bool {
        !self.buf.is_empty()
    }
}

fn parse_headers(mut b: &[u8]) -> Result<HashMap<String, String>> {
    let mut out = HashMap::new();
    while !b.is_empty() {
        let name_len = b[0] as usize;
        if b.len() < 1 + name_len + 1 {
            return Err(anyhow!("bedrock event stream: truncated header"));
        }
        let name = String::from_utf8_lossy(&b[1..1 + name_len]).into_owned();
        let ty = b[1 + name_len];
        b = &b[2 + name_len..];
        let take = |b: &mut &[u8], n: usize| -> Result<Vec<u8>> {
            if b.len() < n {
                return Err(anyhow!("bedrock event stream: truncated header value"));
            }
            let v = b[..n].to_vec();
            *b = &b[n..];
            Ok(v)
        };
        let value = match ty {
            0 => "true".to_string(),
            1 => "false".to_string(),
            2 => take(&mut b, 1)?[0].to_string(),
            3 => i16::from_be_bytes(take(&mut b, 2)?.try_into().unwrap()).to_string(),
            4 => i32::from_be_bytes(take(&mut b, 4)?.try_into().unwrap()).to_string(),
            5 | 8 => i64::from_be_bytes(take(&mut b, 8)?.try_into().unwrap()).to_string(),
            6 | 7 => {
                let len = u16::from_be_bytes(take(&mut b, 2)?.try_into().unwrap()) as usize;
                let v = take(&mut b, len)?;
                if ty == 7 {
                    String::from_utf8_lossy(&v).into_owned()
                } else {
                    base64::engine::general_purpose::STANDARD.encode(v)
                }
            }
            9 => hex::encode(take(&mut b, 16)?),
            other => return Err(anyhow!("bedrock event stream: unknown header type {other}")),
        };
        out.insert(name, value);
    }
    Ok(out)
}

/// CRC-32 (IEEE 802.3, as used by the AWS event stream).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (!(crc & 1)).wrapping_add(1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Encode one event-stream message with string headers (for tests and mocks).
pub fn encode_event_stream_message(headers: &[(&str, &str)], payload: &[u8]) -> Vec<u8> {
    let mut h = Vec::new();
    for (name, value) in headers {
        h.push(name.len() as u8);
        h.extend_from_slice(name.as_bytes());
        h.push(7);
        h.extend_from_slice(&(value.len() as u16).to_be_bytes());
        h.extend_from_slice(value.as_bytes());
    }
    let total = 12 + h.len() + payload.len() + 4;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&(total as u32).to_be_bytes());
    out.extend_from_slice(&(h.len() as u32).to_be_bytes());
    let prelude_crc = crc32(&out);
    out.extend_from_slice(&prelude_crc.to_be_bytes());
    out.extend_from_slice(&h);
    out.extend_from_slice(payload);
    let crc = crc32(&out);
    out.extend_from_slice(&crc.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: Value) -> HashMap<String, Value> {
        v.as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    #[test]
    fn routes_and_model_ids() {
        assert_eq!(
            parse_bedrock_model("bedrock/anthropic.claude-3-5-sonnet-20241022-v2:0"),
            (
                BedrockRoute::Converse,
                "anthropic.claude-3-5-sonnet-20241022-v2:0".into()
            )
        );
        assert_eq!(
            parse_bedrock_model("bedrock/converse/meta.llama3-1-8b-instruct-v1:0"),
            (
                BedrockRoute::Converse,
                "meta.llama3-1-8b-instruct-v1:0".into()
            )
        );
        assert_eq!(
            parse_bedrock_model("bedrock/invoke/anthropic.claude-3-haiku-20240307-v1:0"),
            (
                BedrockRoute::Invoke,
                "anthropic.claude-3-haiku-20240307-v1:0".into()
            )
        );
    }

    #[test]
    fn converse_request_shape() {
        let messages = json!([
            {"role": "system", "content": "Be brief."},
            {"role": "user", "content": [{"type": "text", "text": "What is this?"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}]},
            {"role": "assistant", "content": null, "tool_calls": [{"id": "t1", "type": "function",
                "function": {"name": "lookup", "arguments": "{\"q\":\"x\"}"}}]},
            {"role": "tool", "tool_call_id": "t1", "content": "42"},
        ]);
        let body = build_converse_request(
            &messages,
            &p(json!({"max_tokens": 100, "temperature": 0.5, "top_p": 0.9, "stop": "END",
                      "tools": [{"type": "function", "function": {"name": "lookup", "description": "d",
                                 "parameters": {"type": "object", "properties": {"q": {"type": "string"}}}}}],
                      "tool_choice": "required"})),
        )
        .unwrap();
        assert_eq!(body["system"], json!([{"text": "Be brief."}]));
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"][1]["image"]["format"], "png");
        assert_eq!(
            body["messages"][0]["content"][1]["image"]["source"]["bytes"],
            "AAAA"
        );
        assert_eq!(
            body["messages"][1]["content"][0]["toolUse"]["input"],
            json!({"q": "x"})
        );
        assert_eq!(
            body["messages"][2]["content"][0]["toolResult"]["toolUseId"],
            "t1"
        );
        assert_eq!(
            body["inferenceConfig"],
            json!({"maxTokens": 100, "temperature": 0.5, "topP": 0.9, "stopSequences": ["END"]})
        );
        assert_eq!(body["toolConfig"]["toolChoice"], json!({"any": {}}));
        assert_eq!(
            body["toolConfig"]["tools"][0]["toolSpec"]["inputSchema"]["json"]["type"],
            "object"
        );
    }

    #[test]
    fn consecutive_tool_results_merge_into_one_user_turn() {
        let messages = json!([
            {"role": "user", "content": "hi"},
            {"role": "assistant", "tool_calls": [
                {"id": "a", "function": {"name": "f", "arguments": "{}"}},
                {"id": "b", "function": {"name": "f", "arguments": "{}"}}]},
            {"role": "tool", "tool_call_id": "a", "content": "1"},
            {"role": "tool", "tool_call_id": "b", "content": "2"},
        ]);
        let body = build_converse_request(&messages, &HashMap::new()).unwrap();
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[2]["content"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn converse_response_translation() {
        let resp = json!({
            "output": {"message": {"role": "assistant", "content": [
                {"text": "Let me check."},
                {"toolUse": {"toolUseId": "tu1", "name": "lookup", "input": {"q": "x"}}}
            ]}},
            "stopReason": "tool_use",
            "usage": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 15}
        });
        let out = converse_response_to_openai(&resp, "m");
        assert_eq!(out["choices"][0]["message"]["content"], "Let me check.");
        assert_eq!(
            out["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
            "{\"q\":\"x\"}"
        );
        assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(
            out["usage"],
            json!({"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15})
        );
    }

    #[test]
    fn crc32_check_value() {
        // The standard CRC-32 check value.
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn event_stream_roundtrip_split_across_chunks() {
        let a = encode_event_stream_message(
            &[
                (":event-type", "contentBlockDelta"),
                (":message-type", "event"),
            ],
            br#"{"contentBlockIndex":0,"delta":{"text":"Hi"}}"#,
        );
        let b = encode_event_stream_message(
            &[(":event-type", "messageStop")],
            br#"{"stopReason":"end_turn"}"#,
        );
        let mut all = a.clone();
        all.extend_from_slice(&b);
        let mut dec = EventStreamDecoder::default();
        let mut msgs = Vec::new();
        for chunk in all.chunks(7) {
            msgs.extend(dec.push(chunk).unwrap());
        }
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].headers[":event-type"], "contentBlockDelta");
        assert_eq!(msgs[1].payload, br#"{"stopReason":"end_turn"}"#);
        assert!(!dec.has_partial());
    }

    #[test]
    fn event_stream_detects_corruption() {
        let mut a = encode_event_stream_message(&[(":event-type", "x")], b"{}");
        let n = a.len();
        a[n - 6] ^= 0xFF;
        assert!(EventStreamDecoder::default().push(&a).is_err());
    }
}
