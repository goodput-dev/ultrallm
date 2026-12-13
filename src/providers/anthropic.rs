//! Anthropic provider implementation
//!
//! Translates OpenAI-style chat completion requests (messages, tools, tool
//! results, images, reasoning) into the Anthropic Messages API and maps the
//! response back into an OpenAI `chat.completion` object. Streaming responses
//! are returned raw; `crate::streaming::chunks::chunk_stream` turns them into
//! OpenAI `chat.completion.chunk` values.

use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::time::Duration;

use super::helpers::{send_checked, send_json, RequestOptions};
use super::registry::ProviderConfig;
use super::{openai_models::ChatCompletionRequest, ProviderTrait};

/// API version sent in the `anthropic-version` header.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Model used when the request names none.
const DEFAULT_MODEL: &str = "claude-sonnet-4-5";

/// Thinking budgets used when only an OpenAI `reasoning_effort` is given.
const THINKING_BUDGET_LOW: u64 = 1024;
const THINKING_BUDGET_MEDIUM: u64 = 4096;
const THINKING_BUDGET_HIGH: u64 = 16384;
const THINKING_BUDGET_XHIGH: u64 = 32768;

/// Anthropic provider client
pub struct AnthropicProvider {
    client: Client,
    api_key: String,
    api_base: String,
    /// The deployment's model (`anthropic/` stripped); empty when built with
    /// [`AnthropicProvider::new`], in which case `model` comes from params.
    model: String,
    opts: RequestOptions,
}

/// The Messages API URL for an `api_base` written the LiteLLM way
/// (`https://api.anthropic.com`), with `/v1`, or as the full URL.
pub fn anthropic_messages_url(api_base: &str) -> String {
    let base = api_base.trim_end_matches('/');
    if base.ends_with("/v1/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

impl AnthropicProvider {
    /// Create a new Anthropic provider client
    pub fn new(api_key: String, api_base: Option<String>) -> Self {
        // No overall request timeout: long generations and streams legitimately
        // run for minutes. Bound connection setup and idle reads instead.
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(600))
            .build()
            .expect("Failed to create HTTP client");

        let api_base = api_base
            .unwrap_or_else(|| "https://api.anthropic.com/v1".to_string())
            .trim_end_matches('/')
            .to_string();

        Self {
            client,
            api_key,
            api_base,
            model: String::new(),
            opts: RequestOptions::default(),
        }
    }

    /// Create a provider for a deployment (model, key, api_base, timeouts,
    /// extra headers).
    pub fn from_config(cfg: &ProviderConfig) -> Result<Self> {
        let api_key = cfg.require_api_key("anthropic")?;
        let mut provider = Self::new(api_key, cfg.api_base.clone().filter(|b| !b.is_empty()));
        provider.model = super::helpers::parse_model_id(&cfg.model, &["anthropic/"]);
        provider.opts = RequestOptions::from_config(cfg);
        Ok(provider)
    }

    /// The deployment model wins over any `model` in params.
    fn with_model(&self, params: &HashMap<String, Value>) -> HashMap<String, Value> {
        let mut params = params.clone();
        if !self.model.is_empty() {
            params.insert("model".into(), Value::String(self.model.clone()));
        }
        params
    }

    /// Make a chat completion request
    pub async fn chat_completion(&self, request: ChatCompletionRequest) -> Result<Value> {
        let (messages, params) = split_request(&request)?;
        self.complete(&messages, &params).await
    }

    async fn complete(&self, messages: &Value, params: &HashMap<String, Value>) -> Result<Value> {
        let params = &self.with_model(params);
        let body = build_anthropic_request(messages, params, false)?;
        let model = requested_model(params);
        let anthropic_response =
            send_json(self.post_messages(&body, params), &self.opts, "anthropic").await?;
        Ok(anthropic_response_to_openai(&anthropic_response, &model))
    }

    /// Build a POST to `/messages` with auth, version and (only when asked for)
    /// beta headers.
    fn post_messages(
        &self,
        body: &Value,
        params: &HashMap<String, Value>,
    ) -> reqwest::RequestBuilder {
        let mut builder = self
            .client
            .post(anthropic_messages_url(&self.api_base))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json");
        let betas = beta_headers(params);
        if !betas.is_empty() {
            builder = builder.header("anthropic-beta", betas.join(","));
        }
        builder.json(body)
    }

    /// Transform OpenAI-style request to Anthropic format
    #[allow(dead_code)]
    fn transform_request(&self, request: &ChatCompletionRequest) -> Result<Value> {
        let (messages, params) = split_request(request)?;
        build_anthropic_request(&messages, &params, request.stream.unwrap_or(false))
    }

    /// Transform Anthropic response to OpenAI format
    #[allow(dead_code)]
    fn transform_response(&self, anthropic_response: Value, model: &str) -> Value {
        anthropic_response_to_openai(&anthropic_response, model)
    }

    /// List available models
    pub async fn list_models(&self) -> Result<Value> {
        // Anthropic doesn't have a models endpoint, so we return the known models
        Ok(json!({
            "object": "list",
            "data": [
                {
                    "id": "claude-3-5-sonnet-20241022",
                    "object": "model",
                    "created": 1729209600,
                    "owned_by": "anthropic"
                },
                {
                    "id": "claude-3-5-haiku-20241022",
                    "object": "model",
                    "created": 1729209600,
                    "owned_by": "anthropic"
                },
                {
                    "id": "claude-3-opus-20240229",
                    "object": "model",
                    "created": 1709251200,
                    "owned_by": "anthropic"
                },
                {
                    "id": "claude-3-sonnet-20240229",
                    "object": "model",
                    "created": 1709251200,
                    "owned_by": "anthropic"
                },
                {
                    "id": "claude-3-haiku-20240307",
                    "object": "model",
                    "created": 1709769600,
                    "owned_by": "anthropic"
                }
            ]
        }))
    }
}

/// Split a typed request into raw OpenAI messages plus a flat parameter map
/// (the shape `ProviderTrait` uses).
fn split_request(request: &ChatCompletionRequest) -> Result<(Value, HashMap<String, Value>)> {
    let mut value = serde_json::to_value(request).context("Failed to serialize chat request")?;
    let obj = value
        .as_object_mut()
        .ok_or_else(|| anyhow!("chat request did not serialize to an object"))?;
    let messages = obj.remove("messages").unwrap_or_else(|| json!([]));
    let params = obj
        .iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Ok((messages, params))
}

fn requested_model(params: &HashMap<String, Value>) -> String {
    let model = params
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(DEFAULT_MODEL);
    model
        .strip_prefix("anthropic/")
        .unwrap_or(model)
        .to_string()
}

/// `anthropic-beta` values requested through the `anthropic_beta` (or
/// `betas`) parameter, as a string (comma separated) or array of strings.
fn beta_headers(params: &HashMap<String, Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["anthropic_beta", "betas"] {
        let values: Vec<&str> = match params.get(key) {
            Some(Value::String(s)) => s.split(',').collect(),
            Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        for v in values.into_iter().map(str::trim).filter(|s| !s.is_empty()) {
            if !out.iter().any(|o| o == v) {
                out.push(v.to_string());
            }
        }
    }
    out
}

/// Default `max_tokens` when the caller gives none. Claude 3 (non-3.5) and
/// Claude 2 models cap output at 4096 tokens; everything newer accepts 8192.
pub fn default_max_tokens(model: &str) -> u64 {
    let m = model.to_ascii_lowercase();
    let legacy = [
        "claude-3-haiku",
        "claude-3-opus",
        "claude-3-sonnet",
        "claude-2",
        "claude-instant",
    ];
    if legacy.iter().any(|p| m.contains(p)) {
        4096
    } else {
        8192
    }
}

fn param_u64(params: &HashMap<String, Value>, key: &str) -> Option<u64> {
    params.get(key).and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_f64().filter(|f| *f >= 1.0).map(|f| f as u64))
    })
}

/// Resolve the Anthropic `thinking` config from an explicit `thinking` param
/// or an OpenAI `reasoning_effort`. Returns the config and its token budget.
fn thinking_config(params: &HashMap<String, Value>) -> Option<(Value, Option<u64>)> {
    if let Some(thinking) = params.get("thinking").filter(|v| v.is_object()) {
        return match thinking.get("type").and_then(Value::as_str) {
            Some("disabled") => None,
            Some("enabled") | None => {
                let budget = thinking
                    .get("budget_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(THINKING_BUDGET_LOW);
                let mut cfg = thinking.clone();
                cfg["type"] = json!("enabled");
                cfg["budget_tokens"] = json!(budget);
                Some((cfg, Some(budget)))
            }
            // e.g. "adaptive": pass through untouched.
            Some(_) => Some((
                thinking.clone(),
                thinking.get("budget_tokens").and_then(Value::as_u64),
            )),
        };
    }
    let budget = match params.get("reasoning_effort").and_then(Value::as_str)? {
        "minimal" | "low" => THINKING_BUDGET_LOW,
        "medium" => THINKING_BUDGET_MEDIUM,
        "high" => THINKING_BUDGET_HIGH,
        "xhigh" | "max" => THINKING_BUDGET_XHIGH,
        _ => return None, // "none" and unknown values leave thinking off
    };
    Some((
        json!({"type": "enabled", "budget_tokens": budget}),
        Some(budget),
    ))
}

/// Build an Anthropic Messages API request body from OpenAI-style messages and
/// parameters (`model`, `max_tokens`/`max_completion_tokens`, `temperature`,
/// `top_p`, `top_k`, `stop`, `tools`, `tool_choice`, `parallel_tool_calls`,
/// `reasoning_effort`/`thinking`, `user`, `metadata`).
pub fn build_anthropic_request(
    messages: &Value,
    params: &HashMap<String, Value>,
    stream: bool,
) -> Result<Value> {
    let model = requested_model(params);
    let (system, messages) = convert_messages(messages)?;

    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("messages".into(), Value::Array(messages));
    if let Some(system) = system {
        body.insert("system".into(), system);
    }

    let thinking = thinking_config(params);
    let mut max_tokens = param_u64(params, "max_completion_tokens")
        .or_else(|| param_u64(params, "max_tokens"))
        .unwrap_or_else(|| default_max_tokens(&model));
    if let Some((cfg, budget)) = &thinking {
        // Anthropic counts thinking against max_tokens and requires
        // budget_tokens < max_tokens; treat the caller's limit as visible output.
        if let Some(budget) = budget {
            if max_tokens <= *budget {
                max_tokens += budget;
            }
        }
        body.insert("thinking".into(), cfg.clone());
    }
    body.insert("max_tokens".into(), json!(max_tokens));

    // Thinking requires the default temperature and forbids top_k (and
    // restricts top_p), so sampling overrides are only sent without it.
    if thinking.is_none() {
        for key in ["temperature", "top_p", "top_k"] {
            if let Some(v) = params.get(key).filter(|v| v.is_number()) {
                body.insert(key.into(), v.clone());
            }
        }
    }

    let stops: Vec<Value> = match params.get("stop") {
        Some(Value::String(s)) => vec![json!(s)],
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    }
    .into_iter()
    .filter(|s| s.as_str().is_some_and(|s| !s.trim().is_empty()))
    .collect();
    if !stops.is_empty() {
        body.insert("stop_sequences".into(), Value::Array(stops));
    }

    let tools = match params.get("tools") {
        Some(Value::Array(tools)) if !tools.is_empty() => convert_tools(tools)?,
        _ => Vec::new(),
    };
    let parallel = params.get("parallel_tool_calls").and_then(Value::as_bool);
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(tools));
        let choice = match params.get("tool_choice").filter(|v| !v.is_null()) {
            Some(tc) => Some(convert_tool_choice(tc)?),
            None if parallel == Some(false) => Some(json!({"type": "auto"})),
            None => None,
        };
        if let Some(mut choice) = choice {
            if parallel == Some(false) && choice["type"] != "none" {
                choice["disable_parallel_tool_use"] = json!(true);
            }
            body.insert("tool_choice".into(), choice);
        }
    }

    let user_id = params
        .get("user")
        .and_then(Value::as_str)
        .or_else(|| params.get("metadata")?.get("user_id")?.as_str());
    if let Some(user_id) = user_id {
        body.insert("metadata".into(), json!({ "user_id": user_id }));
    }

    if stream {
        body.insert("stream".into(), json!(true));
    }

    Ok(Value::Object(body))
}

/// Convert OpenAI tool definitions into Anthropic tools. Entries that are
/// already Anthropic-native (no `function` key) pass through unchanged.
fn convert_tools(tools: &[Value]) -> Result<Vec<Value>> {
    tools
        .iter()
        .map(|tool| {
            let Some(function) = tool.get("function") else {
                return Ok(tool.clone());
            };
            let name = function
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("tool definition is missing function.name"))?;
            let mut schema = function
                .get("parameters")
                .filter(|p| p.is_object())
                .cloned()
                .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
            if schema.get("type").is_none() {
                schema["type"] = json!("object");
            }
            let mut out = json!({"name": name, "input_schema": schema});
            if let Some(desc) = function.get("description").and_then(Value::as_str) {
                out["description"] = json!(desc);
            }
            if let Some(cc) = tool
                .get("cache_control")
                .or_else(|| function.get("cache_control"))
            {
                out["cache_control"] = cc.clone();
            }
            Ok(out)
        })
        .collect()
}

/// Map an OpenAI `tool_choice` onto Anthropic's.
fn convert_tool_choice(choice: &Value) -> Result<Value> {
    match choice {
        Value::String(s) => match s.as_str() {
            "auto" => Ok(json!({"type": "auto"})),
            "required" | "any" => Ok(json!({"type": "any"})),
            "none" => Ok(json!({"type": "none"})),
            other => bail!("unsupported tool_choice '{other}'"),
        },
        Value::Object(obj) => {
            if let Some(name) = obj
                .get("function")
                .and_then(|f| f.get("name"))
                .and_then(Value::as_str)
            {
                return Ok(json!({"type": "tool", "name": name}));
            }
            match obj.get("type").and_then(Value::as_str) {
                Some("auto" | "any" | "none" | "tool") => Ok(choice.clone()),
                Some("required") => Ok(json!({"type": "any"})),
                _ => bail!("unsupported tool_choice {choice}"),
            }
        }
        _ => bail!("unsupported tool_choice {choice}"),
    }
}

/// Convert OpenAI messages into an Anthropic `system` value and message list.
/// System/developer messages are hoisted into `system`; `tool` messages become
/// `tool_result` blocks in a user turn; consecutive same-role turns are merged
/// (so parallel tool results land in one user message).
fn convert_messages(messages: &Value) -> Result<(Option<Value>, Vec<Value>)> {
    let list = messages
        .as_array()
        .ok_or_else(|| anyhow!("messages must be an array"))?;

    let mut system: Vec<Value> = Vec::new();
    let mut out: Vec<(&'static str, Vec<Value>)> = Vec::new();

    for message in list {
        let role = message
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("user");
        let content = message.get("content").unwrap_or(&Value::Null);
        let (target_role, mut blocks) = match role {
            "system" | "developer" => {
                let mut blocks = text_blocks(content)?;
                apply_message_cache_control(message, &mut blocks);
                system.extend(blocks);
                continue;
            }
            "user" => ("user", user_blocks(content)?),
            "assistant" => ("assistant", assistant_blocks(message)?),
            "tool" | "function" => {
                let id = message
                    .get("tool_call_id")
                    .or_else(|| message.get("name"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("tool message is missing tool_call_id"))?;
                let mut block = json!({"type": "tool_result", "tool_use_id": id});
                match content {
                    Value::Null => {}
                    Value::String(s) if s.is_empty() => {}
                    Value::String(s) => block["content"] = json!(s),
                    Value::Array(_) => block["content"] = Value::Array(user_blocks(content)?),
                    other => block["content"] = json!(other.to_string()),
                }
                ("user", vec![block])
            }
            other => bail!("unsupported message role '{other}'"),
        };
        apply_message_cache_control(message, &mut blocks);
        if blocks.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some((last_role, last_blocks)) if *last_role == target_role => {
                last_blocks.extend(blocks)
            }
            _ => out.push((target_role, blocks)),
        }
    }

    let system = if system.is_empty() {
        None
    } else if system.iter().any(|b| b.get("cache_control").is_some()) {
        Some(Value::Array(system))
    } else {
        let joined: Vec<&str> = system
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect();
        Some(json!(joined.join("\n\n")))
    };

    let messages = out
        .into_iter()
        .map(|(role, content)| json!({"role": role, "content": content}))
        .collect();
    Ok((system, messages))
}

/// A message-level `cache_control` (LiteLLM extension) marks the message's
/// last content block.
fn apply_message_cache_control(message: &Value, blocks: &mut [Value]) {
    if let (Some(cc), Some(last)) = (message.get("cache_control"), blocks.last_mut()) {
        if last.get("cache_control").is_none() {
            last["cache_control"] = cc.clone();
        }
    }
}

fn text_block(text: &str, part: Option<&Value>) -> Value {
    let mut block = json!({"type": "text", "text": text});
    if let Some(cc) = part.and_then(|p| p.get("cache_control")) {
        block["cache_control"] = cc.clone();
    }
    block
}

/// Text-only content (system prompts).
fn text_blocks(content: &Value) -> Result<Vec<Value>> {
    match content {
        Value::Null => Ok(Vec::new()),
        Value::String(s) if s.is_empty() => Ok(Vec::new()),
        Value::String(s) => Ok(vec![text_block(s, None)]),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| {
                let text = part.get("text").and_then(Value::as_str);
                match (part.get("type").and_then(Value::as_str), text) {
                    (Some("text") | None, Some("")) => None,
                    (Some("text") | None, Some(t)) => Some(Ok(text_block(t, Some(part)))),
                    _ => Some(Err(anyhow!("system messages may only contain text parts"))),
                }
            })
            .collect(),
        other => bail!("unsupported message content {other}"),
    }
}

/// User (and tool result) content: text, images, PDFs.
fn user_blocks(content: &Value) -> Result<Vec<Value>> {
    let parts = match content {
        Value::Null => return Ok(Vec::new()),
        Value::String(s) if s.is_empty() => return Ok(Vec::new()),
        Value::String(s) => return Ok(vec![text_block(s, None)]),
        Value::Array(parts) => parts,
        other => bail!("unsupported message content {other}"),
    };
    let mut blocks = Vec::with_capacity(parts.len());
    for part in parts {
        if let Value::String(s) = part {
            if !s.is_empty() {
                blocks.push(text_block(s, None));
            }
            continue;
        }
        let mut block = match part.get("type").and_then(Value::as_str) {
            Some("text") => match part.get("text").and_then(Value::as_str) {
                Some("") | None => continue,
                Some(t) => text_block(t, Some(part)),
            },
            Some("image_url") => {
                let url = match part.get("image_url") {
                    Some(Value::String(s)) => s.as_str(),
                    Some(obj) => obj
                        .get("url")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow!("image_url part is missing url"))?,
                    None => bail!("image_url part is missing image_url"),
                };
                media_block_from_url(url)?
            }
            Some("file") => {
                let file = part.get("file").unwrap_or(&Value::Null);
                match file.get("file_data").and_then(Value::as_str) {
                    Some(data) => media_block_from_url(data)?,
                    None => bail!(
                        "file parts must carry inline file_data (file_id is not supported for Anthropic)"
                    ),
                }
            }
            Some("input_audio") => bail!("audio input is not supported by Anthropic"),
            // Anthropic-native blocks pass through.
            Some("image" | "document" | "tool_result" | "search_result" | "tool_use") => {
                part.clone()
            }
            other => bail!(
                "unsupported content part type {:?}",
                other.unwrap_or("<missing>")
            ),
        };
        if let Some(cc) = part.get("cache_control") {
            if block.get("cache_control").is_none() {
                block["cache_control"] = cc.clone();
            }
        }
        blocks.push(block);
    }
    Ok(blocks)
}

/// `data:` URL -> base64 image/document block; http(s) URL -> url source.
fn media_block_from_url(url: &str) -> Result<Value> {
    if let Some(rest) = url.strip_prefix("data:") {
        let (meta, data) = rest
            .split_once(',')
            .ok_or_else(|| anyhow!("malformed data URL"))?;
        let mut meta_parts = meta.split(';');
        let media_type = meta_parts.next().unwrap_or("").trim().to_ascii_lowercase();
        if !meta_parts.any(|p| p.trim().eq_ignore_ascii_case("base64")) {
            bail!("only base64-encoded data URLs are supported");
        }
        let kind = if media_type == "application/pdf" {
            "document"
        } else {
            "image"
        };
        return Ok(json!({
            "type": kind,
            "source": {"type": "base64", "media_type": media_type, "data": data}
        }));
    }
    if url.starts_with("http://") || url.starts_with("https://") {
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = if path.ends_with(".pdf") {
            "document"
        } else {
            "image"
        };
        return Ok(json!({"type": kind, "source": {"type": "url", "url": url}}));
    }
    bail!("unsupported image URL (expected a data: or http(s): URL)")
}

/// Assistant turn: thinking blocks, then text, then tool_use blocks.
fn assistant_blocks(message: &Value) -> Result<Vec<Value>> {
    let mut blocks = Vec::new();

    // Signed thinking blocks from a previous turn must be replayed for
    // extended thinking with tool use.
    if let Some(Value::Array(thinking)) = message.get("thinking_blocks") {
        for block in thinking {
            match block.get("type").and_then(Value::as_str) {
                Some("thinking") if block.get("signature").is_some() => blocks.push(block.clone()),
                Some("redacted_thinking") => blocks.push(block.clone()),
                _ => {}
            }
        }
    }

    match message.get("content").unwrap_or(&Value::Null) {
        Value::Null => {}
        Value::String(s) if s.is_empty() => {}
        Value::String(s) => blocks.push(text_block(s, None)),
        Value::Array(parts) => {
            for part in parts {
                let non_empty = |key: &str| {
                    part.get(key)
                        .and_then(Value::as_str)
                        .filter(|t| !t.is_empty())
                        .map(String::from)
                };
                match part.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(t) = non_empty("text") {
                            blocks.push(text_block(&t, Some(part)));
                        }
                    }
                    Some("refusal") => {
                        if let Some(t) = non_empty("refusal") {
                            blocks.push(text_block(&t, None));
                        }
                    }
                    Some("thinking" | "redacted_thinking" | "tool_use") => {
                        blocks.push(part.clone())
                    }
                    other => bail!(
                        "unsupported assistant content part type {:?}",
                        other.unwrap_or("<missing>")
                    ),
                }
            }
        }
        other => bail!("unsupported message content {other}"),
    }

    if let Some(Value::Array(calls)) = message.get("tool_calls") {
        for call in calls {
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("assistant tool_call is missing id"))?;
            let function = call.get("function").unwrap_or(&Value::Null);
            let name = function
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("assistant tool_call is missing function.name"))?;
            let input = match function.get("arguments") {
                Some(Value::String(s)) if s.trim().is_empty() => json!({}),
                Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
                    Ok(v @ Value::Object(_)) => v,
                    Ok(other) => json!({ "value": other }),
                    Err(_) => json!({ "raw_arguments": s }),
                },
                Some(v @ Value::Object(_)) => v.clone(),
                _ => json!({}),
            };
            blocks.push(json!({"type": "tool_use", "id": id, "name": name, "input": input}));
        }
    }

    Ok(blocks)
}

/// Map an Anthropic `stop_reason` onto an OpenAI `finish_reason`.
pub fn map_stop_reason(stop_reason: Option<&str>) -> &'static str {
    match stop_reason {
        Some("max_tokens") | Some("model_context_window_exceeded") => "length",
        Some("tool_use") => "tool_calls",
        Some("refusal") => "content_filter",
        _ => "stop", // end_turn, stop_sequence, pause_turn, unknown
    }
}

/// Map an Anthropic `usage` object onto OpenAI usage. `prompt_tokens` counts
/// every input token (uncached + cache reads + cache writes); cache reads are
/// reported as `prompt_tokens_details.cached_tokens`.
pub fn anthropic_usage_to_openai(usage: &Value) -> Value {
    let get = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
    let input = get("input_tokens");
    let cache_read = get("cache_read_input_tokens");
    let cache_creation = get("cache_creation_input_tokens");
    let output = get("output_tokens");
    let prompt = input + cache_read + cache_creation;
    json!({
        "prompt_tokens": prompt,
        "completion_tokens": output,
        "total_tokens": prompt + output,
        "prompt_tokens_details": {"cached_tokens": cache_read},
        "cache_read_input_tokens": cache_read,
        "cache_creation_input_tokens": cache_creation
    })
}

/// Map an Anthropic Messages API response onto an OpenAI `chat.completion`.
pub fn anthropic_response_to_openai(response: &Value, model: &str) -> Value {
    let mut text = String::new();
    let mut reasoning = String::new();
    let mut thinking_blocks = Vec::new();
    let mut tool_calls = Vec::new();

    if let Some(blocks) = response.get("content").and_then(Value::as_array) {
        for block in blocks {
            let str_field = |key: &str| block.get(key).and_then(Value::as_str).unwrap_or("");
            match block.get("type").and_then(Value::as_str) {
                Some("text") => text.push_str(str_field("text")),
                Some("thinking") => {
                    reasoning.push_str(str_field("thinking"));
                    thinking_blocks.push(block.clone());
                }
                Some("redacted_thinking") => thinking_blocks.push(block.clone()),
                Some("tool_use") => {
                    let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                    tool_calls.push(json!({
                        "id": str_field("id"),
                        "type": "function",
                        "function": {"name": str_field("name"), "arguments": input.to_string()}
                    }));
                }
                _ => {} // server tool blocks etc. have no OpenAI equivalent
            }
        }
    }

    let content = if text.is_empty() && !tool_calls.is_empty() {
        Value::Null
    } else {
        json!(text)
    };
    let mut message = json!({"role": "assistant", "content": content});
    if !tool_calls.is_empty() {
        message["tool_calls"] = Value::Array(tool_calls);
    }
    if !reasoning.is_empty() {
        message["reasoning_content"] = json!(reasoning);
    }
    if !thinking_blocks.is_empty() {
        message["thinking_blocks"] = Value::Array(thinking_blocks);
    }

    let finish_reason = map_stop_reason(response.get("stop_reason").and_then(Value::as_str));
    let id = response
        .get("id")
        .and_then(Value::as_str)
        .map(String::from)
        .unwrap_or_else(|| format!("chatcmpl-{}", uuid::Uuid::new_v4()));

    json!({
        "id": id,
        "object": "chat.completion",
        "created": chrono::Utc::now().timestamp(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": message,
            "finish_reason": finish_reason
        }],
        "usage": anthropic_usage_to_openai(response.get("usage").unwrap_or(&Value::Null))
    })
}

#[async_trait]
impl ProviderTrait for AnthropicProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        self.complete(&messages, &params).await
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("Anthropic does not support embeddings"))
    }

    async fn list_models(&self) -> Result<Value> {
        self.list_models().await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let params = self.with_model(&params);
        let body = build_anthropic_request(&messages, &params, true)?;
        let builder = self
            .post_messages(&body, &params)
            .header("accept", "text/event-stream");
        send_checked(builder, &self.opts, "anthropic", true)
            .await
            .map(Some)
    }

    fn supports_streaming(&self) -> bool {
        true
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "anthropic",
            "api_base": self.api_base,
            "supports_streaming": true,
            "supports_function_calling": true,
            "supports_vision": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "anthropic"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_url_accepts_litellm_style_bases() {
        for base in [
            "https://api.anthropic.com",
            "https://api.anthropic.com/",
            "https://api.anthropic.com/v1",
            "https://api.anthropic.com/v1/messages",
        ] {
            assert_eq!(
                anthropic_messages_url(base),
                "https://api.anthropic.com/v1/messages"
            );
        }
    }

    fn params(v: Value) -> HashMap<String, Value> {
        serde_json::from_value(v).unwrap()
    }

    fn build(messages: Value, p: Value) -> Value {
        build_anthropic_request(&messages, &params(p), false).unwrap()
    }

    fn weather_tool() -> Value {
        json!({
            "type": "function",
            "function": {
                "name": "get_weather",
                "description": "Weather for a city",
                "parameters": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}
            }
        })
    }

    #[test]
    fn system_messages_are_hoisted_and_joined() {
        let body = build(
            json!([
                {"role": "system", "content": "You are terse."},
                {"role": "developer", "content": [{"type": "text", "text": "Use tools."}]},
                {"role": "user", "content": "hi"}
            ]),
            json!({"model": "anthropic/claude-sonnet-4-5"}),
        );
        assert_eq!(body["model"], "claude-sonnet-4-5");
        assert_eq!(body["system"], "You are terse.\n\nUse tools.");
        assert_eq!(
            body["messages"],
            json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}])
        );
        assert!(body.get("stream").is_none());
    }

    #[test]
    fn system_with_cache_control_stays_structured() {
        let body = build(
            json!([
                {"role": "system", "content": [{"type": "text", "text": "big prompt", "cache_control": {"type": "ephemeral"}}]},
                {"role": "user", "content": "hi"}
            ]),
            json!({}),
        );
        assert_eq!(
            body["system"],
            json!([{"type": "text", "text": "big prompt", "cache_control": {"type": "ephemeral"}}])
        );
    }

    #[test]
    fn max_tokens_defaults_and_overrides() {
        let msgs = json!([{"role": "user", "content": "hi"}]);
        assert_eq!(
            build(msgs.clone(), json!({"model": "claude-sonnet-4-5"}))["max_tokens"],
            8192
        );
        assert_eq!(
            build(msgs.clone(), json!({"model": "claude-3-haiku-20240307"}))["max_tokens"],
            4096
        );
        assert_eq!(
            build(msgs.clone(), json!({"model": "claude-3-5-haiku-20241022"}))["max_tokens"],
            8192
        );
        assert_eq!(
            build(msgs.clone(), json!({"max_tokens": 300}))["max_tokens"],
            300
        );
        assert_eq!(
            build(
                msgs,
                json!({"max_tokens": 300, "max_completion_tokens": 500})
            )["max_tokens"],
            500
        );
    }

    #[test]
    fn sampling_and_stop_and_user() {
        let body = build(
            json!([{"role": "user", "content": "hi"}]),
            json!({"temperature": 0.2, "top_p": 0.9, "stop": ["\n\n", "  ", "END"], "user": "u-1"}),
        );
        assert_eq!(body["temperature"], 0.2);
        assert_eq!(body["top_p"], 0.9);
        // Anthropic rejects whitespace-only stop sequences, so they are dropped.
        assert_eq!(body["stop_sequences"], json!(["END"]));
        assert_eq!(body["metadata"], json!({"user_id": "u-1"}));
        let body = build(
            json!([{"role": "user", "content": "hi"}]),
            json!({"stop": "STOP"}),
        );
        assert_eq!(body["stop_sequences"], json!(["STOP"]));
    }

    #[test]
    fn tools_and_tool_choice_mapping() {
        let msgs = json!([{"role": "user", "content": "weather?"}]);
        let body = build(msgs.clone(), json!({"tools": [weather_tool()]}));
        assert_eq!(
            body["tools"],
            json!([{
                "name": "get_weather",
                "description": "Weather for a city",
                "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}
            }])
        );
        assert!(body.get("tool_choice").is_none());

        let cases = [
            (json!("auto"), json!({"type": "auto"})),
            (json!("none"), json!({"type": "none"})),
            (json!("required"), json!({"type": "any"})),
            (
                json!({"type": "function", "function": {"name": "get_weather"}}),
                json!({"type": "tool", "name": "get_weather"}),
            ),
        ];
        for (input, expected) in cases {
            let body = build(
                msgs.clone(),
                json!({"tools": [weather_tool()], "tool_choice": input}),
            );
            assert_eq!(body["tool_choice"], expected);
        }

        let body = build(
            msgs.clone(),
            json!({"tools": [weather_tool()], "parallel_tool_calls": false}),
        );
        assert_eq!(
            body["tool_choice"],
            json!({"type": "auto", "disable_parallel_tool_use": true})
        );

        // tool_choice without tools is dropped (Anthropic rejects it).
        let body = build(msgs, json!({"tool_choice": "auto"}));
        assert!(body.get("tool_choice").is_none() && body.get("tools").is_none());
    }

    #[test]
    fn tool_without_parameters_gets_empty_schema() {
        let body = build(
            json!([{"role": "user", "content": "x"}]),
            json!({"tools": [{"type": "function", "function": {"name": "now"}}]}),
        );
        assert_eq!(
            body["tools"][0],
            json!({"name": "now", "input_schema": {"type": "object", "properties": {}}})
        );
    }

    #[test]
    fn assistant_tool_calls_and_tool_results() {
        let body = build(
            json!([
                {"role": "user", "content": "weather in Paris and Rome?"},
                {"role": "assistant", "content": "Checking.", "tool_calls": [
                    {"id": "toolu_1", "type": "function", "function": {"name": "get_weather", "arguments": "{\"city\":\"Paris\"}"}},
                    {"id": "toolu_2", "type": "function", "function": {"name": "get_weather", "arguments": ""}}
                ]},
                {"role": "tool", "tool_call_id": "toolu_1", "content": "18C"},
                {"role": "tool", "tool_call_id": "toolu_2", "content": [{"type": "text", "text": "21C"}]},
                {"role": "user", "content": "thanks"}
            ]),
            json!({"tools": [weather_tool()]}),
        );
        assert_eq!(
            body["messages"],
            json!([
                {"role": "user", "content": [{"type": "text", "text": "weather in Paris and Rome?"}]},
                {"role": "assistant", "content": [
                    {"type": "text", "text": "Checking."},
                    {"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {"city": "Paris"}},
                    {"type": "tool_use", "id": "toolu_2", "name": "get_weather", "input": {}}
                ]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "toolu_1", "content": "18C"},
                    {"type": "tool_result", "tool_use_id": "toolu_2", "content": [{"type": "text", "text": "21C"}]},
                    {"type": "text", "text": "thanks"}
                ]}
            ])
        );
    }

    #[test]
    fn assistant_null_content_with_tool_calls() {
        let body = build(
            json!([
                {"role": "user", "content": "go"},
                {"role": "assistant", "content": null, "tool_calls": [
                    {"id": "t1", "type": "function", "function": {"name": "f", "arguments": "{}"}}
                ]},
                {"role": "tool", "tool_call_id": "t1", "content": ""}
            ]),
            json!({}),
        );
        assert_eq!(
            body["messages"][1]["content"],
            json!([{"type": "tool_use", "id": "t1", "name": "f", "input": {}}])
        );
        assert_eq!(
            body["messages"][2]["content"],
            json!([{"type": "tool_result", "tool_use_id": "t1"}])
        );
    }

    #[test]
    fn images_data_and_http() {
        let body = build(
            json!([{"role": "user", "content": [
                {"type": "text", "text": "what is this?"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,iVBORw0KGgo="}},
                {"type": "image_url", "image_url": {"url": "https://example.com/cat.jpg", "detail": "high"}},
                {"type": "file", "file": {"file_data": "data:application/pdf;base64,JVBERi0=", "filename": "a.pdf"}}
            ]}]),
            json!({}),
        );
        assert_eq!(
            body["messages"][0]["content"],
            json!([
                {"type": "text", "text": "what is this?"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}},
                {"type": "image", "source": {"type": "url", "url": "https://example.com/cat.jpg"}},
                {"type": "document", "source": {"type": "base64", "media_type": "application/pdf", "data": "JVBERi0="}}
            ])
        );
        assert!(build_anthropic_request(
            &json!([{"role": "user", "content": [{"type": "image_url", "image_url": {"url": "ftp://x"}}]}]),
            &HashMap::new(),
            false
        )
        .is_err());
    }

    #[test]
    fn reasoning_effort_and_thinking() {
        let msgs = json!([{"role": "user", "content": "think"}]);
        let body = build(
            msgs.clone(),
            json!({"reasoning_effort": "medium", "temperature": 0.3}),
        );
        assert_eq!(
            body["thinking"],
            json!({"type": "enabled", "budget_tokens": 4096})
        );
        assert_eq!(body["max_tokens"], 8192);
        assert!(body.get("temperature").is_none());

        let body = build(
            msgs.clone(),
            json!({"thinking": {"type": "enabled", "budget_tokens": 2000}, "max_tokens": 1000}),
        );
        assert_eq!(body["thinking"]["budget_tokens"], 2000);
        assert_eq!(body["max_tokens"], 3000);

        let body = build(
            msgs.clone(),
            json!({"reasoning_effort": "none", "temperature": 0.3}),
        );
        assert!(body.get("thinking").is_none());
        assert_eq!(body["temperature"], 0.3);

        // Signed thinking blocks are replayed ahead of tool_use.
        let body = build(
            json!([
                {"role": "user", "content": "x"},
                {"role": "assistant", "content": null,
                 "thinking_blocks": [{"type": "thinking", "thinking": "hmm", "signature": "sig"}],
                 "tool_calls": [{"id": "t", "type": "function", "function": {"name": "f", "arguments": "{}"}}]}
            ]),
            json!({"reasoning_effort": "low"}),
        );
        assert_eq!(body["messages"][1]["content"][0]["type"], "thinking");
        assert_eq!(body["messages"][1]["content"][1]["type"], "tool_use");
    }

    #[test]
    fn stream_flag_and_typed_request() {
        let body = build_anthropic_request(
            &json!([{"role": "user", "content": "hi"}]),
            &HashMap::new(),
            true,
        )
        .unwrap();
        assert_eq!(body["stream"], true);

        let provider = AnthropicProvider::new("k".into(), None);
        let request: ChatCompletionRequest = serde_json::from_value(json!({
            "model": "claude-3-5-haiku-20241022",
            "messages": [{"role": "user", "content": "hi"}],
            "max_tokens": 77,
            "tools": [weather_tool()],
            "tool_choice": "required"
        }))
        .unwrap();
        let body = provider.transform_request(&request).unwrap();
        assert_eq!(body["max_tokens"], 77);
        assert_eq!(body["tool_choice"], json!({"type": "any"}));
        assert_eq!(body["tools"][0]["name"], "get_weather");
    }

    #[test]
    fn beta_headers_only_when_requested() {
        assert!(beta_headers(&HashMap::new()).is_empty());
        let p = params(json!({"anthropic_beta": "a-1, b-2", "betas": ["b-2", "c-3"]}));
        assert_eq!(beta_headers(&p), vec!["a-1", "b-2", "c-3"]);
    }

    #[test]
    fn response_text_and_usage() {
        let resp = json!({
            "id": "msg_1", "type": "message", "role": "assistant",
            "content": [{"type": "text", "text": "Hello"}, {"type": "text", "text": " world"}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 20}
        });
        let out = anthropic_response_to_openai(&resp, "claude-x");
        assert_eq!(out["id"], "msg_1");
        assert_eq!(out["object"], "chat.completion");
        assert_eq!(out["model"], "claude-x");
        assert_eq!(out["choices"][0]["message"]["content"], "Hello world");
        assert_eq!(out["choices"][0]["finish_reason"], "stop");
        assert!(out["choices"][0]["message"].get("tool_calls").is_none());
        assert_eq!(out["usage"]["prompt_tokens"], 130);
        assert_eq!(out["usage"]["completion_tokens"], 5);
        assert_eq!(out["usage"]["total_tokens"], 135);
        assert_eq!(out["usage"]["prompt_tokens_details"]["cached_tokens"], 100);
    }

    #[test]
    fn response_tool_use_and_thinking() {
        let resp = json!({
            "id": "msg_2", "role": "assistant",
            "content": [
                {"type": "thinking", "thinking": "Need weather.", "signature": "sig=="},
                {"type": "tool_use", "id": "toolu_9", "name": "get_weather", "input": {"city": "Paris"}}
            ],
            "stop_reason": "tool_use",
            "usage": {"input_tokens": 3, "output_tokens": 7}
        });
        let out = anthropic_response_to_openai(&resp, "m");
        let msg = &out["choices"][0]["message"];
        assert_eq!(msg["content"], Value::Null);
        assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(msg["reasoning_content"], "Need weather.");
        assert_eq!(msg["thinking_blocks"][0]["signature"], "sig==");
        assert_eq!(
            msg["tool_calls"],
            json!([{"id": "toolu_9", "type": "function", "function": {"name": "get_weather", "arguments": "{\"city\":\"Paris\"}"}}])
        );
    }

    #[test]
    fn stop_reason_mapping() {
        assert_eq!(map_stop_reason(Some("end_turn")), "stop");
        assert_eq!(map_stop_reason(Some("stop_sequence")), "stop");
        assert_eq!(map_stop_reason(Some("max_tokens")), "length");
        assert_eq!(map_stop_reason(Some("tool_use")), "tool_calls");
        assert_eq!(map_stop_reason(Some("refusal")), "content_filter");
        assert_eq!(map_stop_reason(None), "stop");
    }
}
