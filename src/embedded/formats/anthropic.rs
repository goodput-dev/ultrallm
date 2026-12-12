//! Anthropic Messages API (`POST /v1/messages`) <-> canonical OpenAI Chat Completions.
//!
//! - [`request_to_chat`]: Messages request -> [`ChatRequest`].
//! - [`chat_to_response`]: chat completion -> Messages response.
//! - [`MessagesStream`]: `chat.completion.chunk` stream -> Messages SSE events
//!   (`message_start`, `content_block_*`, `message_delta`, `message_stop`).
//! - [`error_body`] / [`error_event`]: Anthropic error shapes.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use super::{
    chunk_error, copy_number, first_choice, message_tool_calls, new_id, openai_content_text,
    reasoning_text, tool_call_fragments, ChatRequest, FormatError, SseEvent, Usage,
};

fn invalid(msg: impl Into<String>) -> FormatError {
    FormatError::Invalid(msg.into())
}

// ---------------------------------------------------------------------------
// Request
// ---------------------------------------------------------------------------

/// Translates an Anthropic Messages request body into canonical form.
///
/// `thinking` is passed through verbatim as the `thinking` param (for providers
/// that understand it) and also mapped to `reasoning_effort` (budget < 4096 ->
/// `low`, < 16384 -> `medium`, else `high`; `output_config.effort` wins when set).
pub fn request_to_chat(req: &Value) -> Result<ChatRequest, FormatError> {
    let obj = req
        .as_object()
        .ok_or_else(|| invalid("request body must be a JSON object"))?;
    let model = obj
        .get("model")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("model: field required"))?
        .to_string();
    let raw_messages = obj
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("messages: field required (array)"))?;

    let mut messages = Vec::new();
    match obj.get("system") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => {
            if !s.is_empty() {
                messages.push(json!({"role": "system", "content": s}));
            }
        }
        Some(Value::Array(blocks)) => {
            let text = text_blocks_joined(blocks, "system")?;
            if !text.is_empty() {
                messages.push(json!({"role": "system", "content": text}));
            }
        }
        Some(_) => {
            return Err(invalid(
                "system: must be a string or an array of text blocks",
            ))
        }
    }
    for (i, m) in raw_messages.iter().enumerate() {
        convert_message(m, i, &mut messages)?;
    }

    let mut params: HashMap<String, Value> = HashMap::new();
    copy_number(obj, "max_tokens", "max_tokens", &mut params)?;
    copy_number(obj, "temperature", "temperature", &mut params)?;
    copy_number(obj, "top_p", "top_p", &mut params)?;
    copy_number(obj, "top_k", "top_k", &mut params)?;

    match obj.get("stop_sequences") {
        None | Some(Value::Null) => {}
        Some(Value::Array(seqs)) => {
            if seqs.iter().any(|s| !s.is_string()) {
                return Err(invalid("stop_sequences: must be an array of strings"));
            }
            if !seqs.is_empty() {
                params.insert("stop".into(), Value::Array(seqs.clone()));
            }
        }
        Some(_) => return Err(invalid("stop_sequences: must be an array of strings")),
    }

    if let Some(meta) = obj.get("metadata").filter(|m| m.is_object()) {
        if let Some(user) = meta
            .get("user_id")
            .or_else(|| meta.get("user"))
            .and_then(Value::as_str)
        {
            params.insert("user".into(), json!(user));
        }
    }

    // Tools.
    let mut has_tools = false;
    match obj.get("tools") {
        None | Some(Value::Null) => {}
        Some(Value::Array(tools)) => {
            let converted = tools
                .iter()
                .enumerate()
                .map(|(i, t)| convert_tool(t, i))
                .collect::<Result<Vec<_>, _>>()?;
            if !converted.is_empty() {
                has_tools = true;
                params.insert("tools".into(), Value::Array(converted));
            }
        }
        Some(_) => return Err(invalid("tools: must be an array")),
    }
    if let Some(choice) = obj.get("tool_choice").filter(|c| !c.is_null()) {
        let ty = choice
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("tool_choice.type: field required"))?;
        let mapped = match ty {
            "auto" => json!("auto"),
            "any" => json!("required"),
            "none" => json!("none"),
            "tool" => {
                let name = choice
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("tool_choice.name: field required"))?;
                json!({"type": "function", "function": {"name": name}})
            }
            other => {
                return Err(invalid(format!(
                    "tool_choice.type: unknown value '{other}'"
                )))
            }
        };
        params.insert("tool_choice".into(), mapped);
        if choice
            .get("disable_parallel_tool_use")
            .and_then(Value::as_bool)
            == Some(true)
            && has_tools
        {
            params.insert("parallel_tool_calls".into(), json!(false));
        }
    }

    // Thinking / effort.
    let mut effort: Option<String> = None;
    match obj.get("thinking") {
        None | Some(Value::Null) => {}
        Some(thinking @ Value::Object(t)) => {
            params.insert("thinking".into(), thinking.clone());
            if t.get("type").and_then(Value::as_str) == Some("enabled") {
                let budget = t.get("budget_tokens").and_then(Value::as_u64).unwrap_or(0);
                effort = Some(budget_to_effort(budget).to_string());
            }
        }
        Some(_) => return Err(invalid("thinking: must be an object")),
    }
    if let Some(oc) = obj.get("output_config").filter(|o| o.is_object()) {
        if let Some(e) = oc.get("effort").and_then(Value::as_str) {
            effort = Some(e.to_string());
        }
        if let Some(format) = oc.get("format").filter(|f| f.is_object()) {
            if format.get("type").and_then(Value::as_str) == Some("json_schema") {
                let schema = format.get("schema").cloned().unwrap_or_else(|| json!({}));
                params.insert(
                    "response_format".into(),
                    json!({"type": "json_schema", "json_schema": {"name": "output", "schema": schema, "strict": true}}),
                );
            } else {
                return Err(FormatError::Unsupported(
                    "output_config.format: only type 'json_schema' is supported".into(),
                ));
            }
        }
    }
    if let Some(e) = effort {
        params.insert("reasoning_effort".into(), json!(e));
    }

    let stream = match obj.get("stream") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(invalid("stream: must be a boolean")),
    };

    Ok(ChatRequest {
        model,
        messages: Value::Array(messages),
        params,
        stream,
    })
}

fn budget_to_effort(budget: u64) -> &'static str {
    if budget < 4096 {
        "low"
    } else if budget < 16384 {
        "medium"
    } else {
        "high"
    }
}

fn block_type<'a>(block: &'a Value, ctx: &str) -> Result<&'a str, FormatError> {
    block
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("{ctx}: content block 'type' required")))
}

fn block_text<'a>(block: &'a Value, ctx: &str) -> Result<&'a str, FormatError> {
    block
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("{ctx}: text block requires a string 'text'")))
}

/// Joins an array of `text` blocks (system prompts, system messages).
fn text_blocks_joined(blocks: &[Value], ctx: &str) -> Result<String, FormatError> {
    let mut texts = Vec::new();
    for block in blocks {
        match block_type(block, ctx)? {
            "text" => texts.push(block_text(block, ctx)?),
            other => {
                return Err(invalid(format!(
                    "{ctx}: only text blocks are allowed, got '{other}'"
                )))
            }
        }
    }
    Ok(texts.join("\n\n"))
}

fn image_part(block: &Value, ctx: &str) -> Result<Value, FormatError> {
    let source = block
        .get("source")
        .filter(|s| s.is_object())
        .ok_or_else(|| invalid(format!("{ctx}: image block requires 'source'")))?;
    let url = match source.get("type").and_then(Value::as_str) {
        Some("base64") => {
            let media = source
                .get("media_type")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}: image source.media_type required")))?;
            let data = source
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}: image source.data required")))?;
            format!("data:{media};base64,{data}")
        }
        Some("url") => source
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid(format!("{ctx}: image source.url required")))?
            .to_string(),
        Some(other) => {
            return Err(FormatError::Unsupported(format!(
                "{ctx}: image source type '{other}'"
            )))
        }
        None => return Err(invalid(format!("{ctx}: image source.type required"))),
    };
    Ok(json!({"type": "image_url", "image_url": {"url": url}}))
}

fn document_part(block: &Value, ctx: &str) -> Result<Value, FormatError> {
    let source = block
        .get("source")
        .filter(|s| s.is_object())
        .ok_or_else(|| invalid(format!("{ctx}: document block requires 'source'")))?;
    match source.get("type").and_then(Value::as_str) {
        Some("base64") => {
            let media = source
                .get("media_type")
                .and_then(Value::as_str)
                .unwrap_or("application/pdf");
            let data = source
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}: document source.data required")))?;
            let mut file = Map::new();
            file.insert(
                "file_data".into(),
                json!(format!("data:{media};base64,{data}")),
            );
            if let Some(title) = block.get("title").and_then(Value::as_str) {
                file.insert("filename".into(), json!(title));
            }
            Ok(json!({"type": "file", "file": file}))
        }
        Some("text") => {
            let data = source
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}: document source.data required")))?;
            Ok(json!({"type": "text", "text": data}))
        }
        Some("content") => {
            let text = match source.get("content") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(blocks)) => text_blocks_joined(blocks, ctx)?,
                _ => return Err(invalid(format!("{ctx}: document source.content required"))),
            };
            Ok(json!({"type": "text", "text": text}))
        }
        Some(other) => Err(FormatError::Unsupported(format!(
            "{ctx}: document source type '{other}'"
        ))),
        None => Err(invalid(format!("{ctx}: document source.type required"))),
    }
}

/// Text and images of a `tool_result` block's content.
fn tool_result_content(block: &Value, ctx: &str) -> Result<(String, Vec<Value>), FormatError> {
    let mut images = Vec::new();
    let text = match block.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => {
            let mut texts = Vec::new();
            for item in items {
                match block_type(item, ctx)? {
                    "text" => texts.push(block_text(item, ctx)?.to_string()),
                    "image" => images.push(image_part(item, ctx)?),
                    "document" => match document_part(item, ctx)? {
                        p if p.get("type").and_then(Value::as_str) == Some("text") => texts.push(
                            p.get("text")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        ),
                        p => images.push(p),
                    },
                    other => {
                        return Err(FormatError::Unsupported(format!(
                            "{ctx}: tool_result content block '{other}'"
                        )))
                    }
                }
            }
            texts.join("\n")
        }
        Some(_) => {
            return Err(invalid(format!(
                "{ctx}: tool_result content must be a string or array"
            )))
        }
    };
    let text = if block.get("is_error").and_then(Value::as_bool) == Some(true) {
        if text.is_empty() {
            "Error".to_string()
        } else {
            format!("Error: {text}")
        }
    } else {
        text
    };
    Ok((text, images))
}

fn convert_message(m: &Value, i: usize, out: &mut Vec<Value>) -> Result<(), FormatError> {
    let ctx = format!("messages.{i}");
    let role = m
        .get("role")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("{ctx}.role: field required")))?;
    if !matches!(role, "user" | "assistant" | "system") {
        return Err(invalid(format!("{ctx}.role: unknown role '{role}'")));
    }
    let content = m.get("content");
    let blocks = match content {
        Some(Value::String(s)) => {
            out.push(json!({"role": role, "content": s}));
            return Ok(());
        }
        Some(Value::Array(blocks)) => blocks,
        _ => {
            return Err(invalid(format!(
                "{ctx}.content: must be a string or an array"
            )))
        }
    };

    match role {
        "system" => {
            // Mid-conversation system message; an empty one (effort-only) is skipped.
            let text = text_blocks_joined(blocks, &ctx)?;
            if !text.is_empty() {
                out.push(json!({"role": "system", "content": text}));
            }
        }
        "user" => {
            let mut parts: Vec<Value> = Vec::new();
            let mut tool_msgs: Vec<Value> = Vec::new();
            let mut tool_images: Vec<Value> = Vec::new();
            for block in blocks {
                match block_type(block, &ctx)? {
                    "text" => parts.push(json!({"type": "text", "text": block_text(block, &ctx)?})),
                    "image" => parts.push(image_part(block, &ctx)?),
                    "document" => parts.push(document_part(block, &ctx)?),
                    "tool_result" => {
                        let id = block
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .ok_or_else(|| {
                                invalid(format!("{ctx}: tool_result.tool_use_id required"))
                            })?;
                        let (text, images) = tool_result_content(block, &ctx)?;
                        tool_msgs
                            .push(json!({"role": "tool", "tool_call_id": id, "content": text}));
                        tool_images.extend(images);
                    }
                    // Thinking never belongs in a user turn; drop it rather than fail.
                    "thinking" | "redacted_thinking" => {}
                    other => {
                        return Err(FormatError::Unsupported(format!(
                            "{ctx}: content block type '{other}'"
                        )))
                    }
                }
            }
            // Chat Completions requires tool results to directly follow the
            // assistant tool calls, so they go first.
            out.extend(tool_msgs);
            // Images returned by tools can't ride on a tool message; attach them
            // to the user turn that follows.
            tool_images.extend(parts);
            let parts = tool_images;
            if !parts.is_empty() {
                let all_text = parts
                    .iter()
                    .all(|p| p.get("type").and_then(Value::as_str) == Some("text"));
                let content = if all_text && parts.len() == 1 {
                    parts[0].get("text").cloned().unwrap_or(json!(""))
                } else {
                    Value::Array(parts)
                };
                out.push(json!({"role": "user", "content": content}));
            } else if out
                .last()
                .and_then(|m| m.get("role"))
                .and_then(Value::as_str)
                != Some("tool")
            {
                // An empty user turn; keep the turn structure.
                out.push(json!({"role": "user", "content": ""}));
            }
        }
        _ => {
            // assistant
            let mut text = String::new();
            let mut reasoning = String::new();
            let mut tool_calls: Vec<Value> = Vec::new();
            for block in blocks {
                match block_type(block, &ctx)? {
                    "text" => text.push_str(block_text(block, &ctx)?),
                    "thinking" => {
                        if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                            reasoning.push_str(t);
                        }
                    }
                    "redacted_thinking" => {}
                    "tool_use" => {
                        let id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .ok_or_else(|| invalid(format!("{ctx}: tool_use.id required")))?;
                        let name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .ok_or_else(|| invalid(format!("{ctx}: tool_use.name required")))?;
                        let args = match block.get("input") {
                            None | Some(Value::Null) => "{}".to_string(),
                            Some(v) => v.to_string(),
                        };
                        tool_calls.push(json!({
                            "id": id,
                            "type": "function",
                            "function": {"name": name, "arguments": args}
                        }));
                    }
                    other => {
                        return Err(FormatError::Unsupported(format!(
                            "{ctx}: content block type '{other}'"
                        )))
                    }
                }
            }
            let mut msg = Map::new();
            msg.insert("role".into(), json!("assistant"));
            if tool_calls.is_empty() {
                msg.insert("content".into(), json!(text));
            } else {
                msg.insert(
                    "content".into(),
                    if text.is_empty() {
                        Value::Null
                    } else {
                        json!(text)
                    },
                );
                msg.insert("tool_calls".into(), Value::Array(tool_calls));
            }
            if !reasoning.is_empty() {
                msg.insert("reasoning_content".into(), json!(reasoning));
            }
            out.push(Value::Object(msg));
        }
    }
    Ok(())
}

fn convert_tool(t: &Value, i: usize) -> Result<Value, FormatError> {
    let ctx = format!("tools.{i}");
    let ty = t.get("type").and_then(Value::as_str);
    if let Some(ty) = ty {
        if ty != "custom" && t.get("input_schema").is_none() {
            return Err(FormatError::Unsupported(format!(
                "{ctx}: server/built-in tool type '{ty}'"
            )));
        }
    }
    let name = t
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid(format!("{ctx}.name: field required")))?;
    let mut func = Map::new();
    func.insert("name".into(), json!(name));
    if let Some(d) = t.get("description").and_then(Value::as_str) {
        func.insert("description".into(), json!(d));
    }
    let params = match t.get("input_schema") {
        Some(s) if s.is_object() => s.clone(),
        None | Some(Value::Null) => json!({"type": "object", "properties": {}}),
        Some(_) => return Err(invalid(format!("{ctx}.input_schema: must be an object"))),
    };
    func.insert("parameters".into(), params);
    if let Some(strict) = t.get("strict").and_then(Value::as_bool) {
        func.insert("strict".into(), json!(strict));
    }
    Ok(json!({"type": "function", "function": func}))
}

// ---------------------------------------------------------------------------
// Non-streaming response
// ---------------------------------------------------------------------------

/// Maps an OpenAI `finish_reason` to an Anthropic `stop_reason`.
fn map_stop_reason(finish: Option<&str>, has_tool_calls: bool, stop_seq: bool) -> &'static str {
    match finish {
        Some("length") => "max_tokens",
        Some("tool_calls") | Some("function_call") => "tool_use",
        Some("content_filter") => "refusal",
        _ if has_tool_calls => "tool_use",
        Some("stop") if stop_seq => "stop_sequence",
        _ => "end_turn",
    }
}

/// The matched stop sequence, when the upstream reports it (vLLM-style
/// `stop_reason` string on the choice, or a `stop_sequence` field).
fn matched_stop_sequence(choice: &Value) -> Option<String> {
    choice
        .get("stop_sequence")
        .and_then(Value::as_str)
        .or_else(|| choice.get("stop_reason").and_then(Value::as_str))
        .map(str::to_string)
}

fn anthropic_usage(u: Option<Usage>) -> Value {
    let u = u.unwrap_or_default();
    json!({
        "input_tokens": u.uncached_prompt(),
        "output_tokens": u.completion,
        "cache_creation_input_tokens": u.cache_creation,
        "cache_read_input_tokens": u.cached,
    })
}

fn parse_tool_input(args: &str) -> Value {
    if args.trim().is_empty() {
        return json!({});
    }
    match serde_json::from_str::<Value>(args) {
        Ok(v @ Value::Object(_)) => v,
        _ => json!({}),
    }
}

fn message_id(resp: &Value) -> String {
    resp.get("id")
        .and_then(Value::as_str)
        .filter(|id| id.starts_with("msg_"))
        .map(str::to_string)
        .unwrap_or_else(|| new_id("msg_"))
}

/// Translates a non-streaming OpenAI chat completion into a Messages response.
/// `model` is echoed as the response's `model` (normally what the client asked for).
pub fn chat_to_response(resp: &Value, model: &str) -> Value {
    let choice = first_choice(resp).unwrap_or(&Value::Null);
    let msg = choice.get("message").unwrap_or(&Value::Null);
    let mut content = Vec::new();
    if let Some(r) = reasoning_text(msg).filter(|r| !r.is_empty()) {
        content.push(json!({"type": "thinking", "thinking": r, "signature": ""}));
    }
    let text = openai_content_text(msg.get("content"));
    if !text.is_empty() {
        content.push(json!({"type": "text", "text": text}));
    } else if let Some(refusal) = msg.get("refusal").and_then(Value::as_str) {
        content.push(json!({"type": "text", "text": refusal}));
    }
    let calls = message_tool_calls(msg);
    for call in &calls {
        content.push(json!({
            "type": "tool_use",
            "id": call.id,
            "name": call.name,
            "input": parse_tool_input(&call.arguments),
        }));
    }
    let finish = choice.get("finish_reason").and_then(Value::as_str);
    let stop_seq = if finish == Some("stop") {
        matched_stop_sequence(choice)
    } else {
        None
    };
    let stop_reason = map_stop_reason(finish, !calls.is_empty(), stop_seq.is_some());
    let stop_sequence = if stop_reason == "stop_sequence" {
        json!(stop_seq)
    } else {
        Value::Null
    };
    json!({
        "id": message_id(resp),
        "type": "message",
        "role": "assistant",
        "model": model,
        "content": content,
        "stop_reason": stop_reason,
        "stop_sequence": stop_sequence,
        "usage": anthropic_usage(resp.get("usage").and_then(Usage::from_openai)),
    })
}

// ---------------------------------------------------------------------------
// Streaming
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    None,
    Text(usize),
    Thinking(usize),
    /// Index into `MessagesStream::tools`.
    Tool(usize),
}

#[derive(Debug, Default)]
struct ToolState {
    id: Option<String>,
    name: Option<String>,
    /// Arguments received before the block could be started (name unknown).
    pending_args: String,
    /// The content block index, once started.
    block: Option<usize>,
}

/// Turns a stream of OpenAI `chat.completion.chunk` values into Anthropic
/// Messages SSE events.
///
/// Blocks are emitted strictly one at a time, in order: a text block closes
/// when a thinking or `tool_use` block starts (and vice versa), and each
/// OpenAI tool-call index gets its own `tool_use` block. A tool call is
/// started once its name is known; argument fragments seen earlier are
/// buffered and flushed with the start.
#[derive(Debug)]
pub struct MessagesStream {
    id: String,
    model: String,
    started: bool,
    finished: bool,
    next_block: usize,
    open: Open,
    tools: Vec<ToolState>,
    tool_by_index: HashMap<u64, usize>,
    known_ids: HashMap<String, u64>,
    last_index: Option<u64>,
    finish_reason: Option<String>,
    stop_sequence: Option<String>,
    usage: Option<Usage>,
}

impl MessagesStream {
    /// A new stream; `model` is echoed in `message_start`.
    pub fn new(model: &str) -> Self {
        Self {
            id: new_id("msg_"),
            model: model.to_string(),
            started: false,
            finished: false,
            next_block: 0,
            open: Open::None,
            tools: Vec::new(),
            tool_by_index: HashMap::new(),
            known_ids: HashMap::new(),
            last_index: None,
            finish_reason: None,
            stop_sequence: None,
            usage: None,
        }
    }

    /// The message id used in `message_start`.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Consumes one chunk. Chunks after [`finish`](Self::finish) (or after an
    /// error) are ignored. A chunk carrying `{"error": ...}` produces an
    /// Anthropic `error` event and ends the stream.
    pub fn on_chunk(&mut self, chunk: &Value) -> Vec<SseEvent> {
        let mut ev = Vec::new();
        if self.finished || !chunk.is_object() {
            return ev;
        }
        if let Some(msg) = chunk_error(chunk) {
            return self.fail(500, &msg);
        }
        if let Some(u) = chunk.get("usage").and_then(Usage::from_openai) {
            self.usage = Some(u);
        }
        self.ensure_started(&mut ev);
        let choice = chunk
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|cs| {
                cs.iter()
                    .find(|c| c.get("index").and_then(Value::as_u64).unwrap_or(0) == 0)
            });
        let Some(choice) = choice else {
            return ev;
        };
        let delta = choice
            .get("delta")
            .or_else(|| choice.get("message"))
            .unwrap_or(&Value::Null);
        if let Some(r) = reasoning_text(delta).filter(|r| !r.is_empty()) {
            self.thinking_delta(r, &mut ev);
        }
        if let Some(t) = delta
            .get("content")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            self.text_delta(t, &mut ev);
        }
        for f in tool_call_fragments(delta, &mut self.known_ids, &mut self.last_index) {
            let ti = match self.tool_by_index.get(&f.index) {
                Some(ti) => *ti,
                None => {
                    self.tools.push(ToolState::default());
                    let ti = self.tools.len() - 1;
                    self.tool_by_index.insert(f.index, ti);
                    ti
                }
            };
            let tool = &mut self.tools[ti];
            if tool.id.is_none() {
                tool.id = f.id;
            }
            if tool.name.is_none() {
                tool.name = f.name;
            }
            match tool.block {
                None => {
                    if let Some(a) = f.arguments {
                        tool.pending_args.push_str(&a);
                    }
                    if tool.name.is_some() {
                        self.start_tool(ti, &mut ev);
                    }
                }
                Some(block) => {
                    // Normally the open block. If a provider interleaves tool
                    // calls, this is a closed block; the fragment is still sent
                    // against its index so index-keyed clients stay lossless.
                    if let Some(a) = f.arguments {
                        ev.push(input_json_delta(block, &a));
                    }
                }
            }
        }
        if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(fr.to_string());
            if fr == "stop" {
                self.stop_sequence = matched_stop_sequence(choice);
            }
        }
        ev
    }

    /// Ends the stream: closes the open block and emits `message_delta` and
    /// `message_stop`. Idempotent.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut ev = Vec::new();
        if self.finished {
            return ev;
        }
        self.ensure_started(&mut ev);
        // Tool calls that never got a name are still surfaced.
        for ti in 0..self.tools.len() {
            if self.tools[ti].block.is_none() {
                self.start_tool(ti, &mut ev);
            }
        }
        self.close_open(&mut ev);
        let has_tools = !self.tools.is_empty();
        let stop_reason = map_stop_reason(
            self.finish_reason.as_deref(),
            has_tools,
            self.stop_sequence.is_some(),
        );
        let stop_sequence = if stop_reason == "stop_sequence" {
            json!(self.stop_sequence)
        } else {
            Value::Null
        };
        ev.push(SseEvent::json(
            "message_delta",
            &json!({
                "type": "message_delta",
                "delta": {"stop_reason": stop_reason, "stop_sequence": stop_sequence},
                "usage": anthropic_usage(self.usage),
            }),
        ));
        ev.push(SseEvent::json(
            "message_stop",
            &json!({"type": "message_stop"}),
        ));
        self.finished = true;
        ev
    }

    /// Ends the stream with an Anthropic `error` event (after `message_start`
    /// if nothing was sent yet). Idempotent with [`finish`](Self::finish).
    pub fn fail(&mut self, status: u16, message: &str) -> Vec<SseEvent> {
        let mut ev = Vec::new();
        if self.finished {
            return ev;
        }
        self.ensure_started(&mut ev);
        ev.push(error_event(status, message));
        self.finished = true;
        ev
    }

    fn ensure_started(&mut self, ev: &mut Vec<SseEvent>) {
        if self.started {
            return;
        }
        self.started = true;
        let mut usage = anthropic_usage(self.usage);
        usage["output_tokens"] = json!(0);
        ev.push(SseEvent::json(
            "message_start",
            &json!({
                "type": "message_start",
                "message": {
                    "id": self.id,
                    "type": "message",
                    "role": "assistant",
                    "model": self.model,
                    "content": [],
                    "stop_reason": null,
                    "stop_sequence": null,
                    "usage": usage,
                }
            }),
        ));
        ev.push(SseEvent::json("ping", &json!({"type": "ping"})));
    }

    fn alloc_block(&mut self) -> usize {
        let i = self.next_block;
        self.next_block += 1;
        i
    }

    fn close_open(&mut self, ev: &mut Vec<SseEvent>) {
        let index = match self.open {
            Open::None => return,
            Open::Text(i) | Open::Thinking(i) => i,
            Open::Tool(ti) => match self.tools[ti].block {
                Some(i) => i,
                None => return,
            },
        };
        ev.push(SseEvent::json(
            "content_block_stop",
            &json!({"type": "content_block_stop", "index": index}),
        ));
        self.open = Open::None;
    }

    fn text_delta(&mut self, text: &str, ev: &mut Vec<SseEvent>) {
        let index = match self.open {
            Open::Text(i) => i,
            _ => {
                self.close_open(ev);
                let i = self.alloc_block();
                ev.push(SseEvent::json(
                    "content_block_start",
                    &json!({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}}),
                ));
                self.open = Open::Text(i);
                i
            }
        };
        ev.push(SseEvent::json(
            "content_block_delta",
            &json!({"type": "content_block_delta", "index": index, "delta": {"type": "text_delta", "text": text}}),
        ));
    }

    fn thinking_delta(&mut self, text: &str, ev: &mut Vec<SseEvent>) {
        let index = match self.open {
            Open::Thinking(i) => i,
            _ => {
                self.close_open(ev);
                let i = self.alloc_block();
                ev.push(SseEvent::json(
                    "content_block_start",
                    &json!({"type": "content_block_start", "index": i, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
                ));
                self.open = Open::Thinking(i);
                i
            }
        };
        ev.push(SseEvent::json(
            "content_block_delta",
            &json!({"type": "content_block_delta", "index": index, "delta": {"type": "thinking_delta", "thinking": text}}),
        ));
    }

    fn start_tool(&mut self, ti: usize, ev: &mut Vec<SseEvent>) {
        self.close_open(ev);
        let index = self.alloc_block();
        let tool = &mut self.tools[ti];
        let id = tool.id.get_or_insert_with(|| new_id("toolu_")).clone();
        let name = tool.name.clone().unwrap_or_default();
        tool.block = Some(index);
        let pending = std::mem::take(&mut tool.pending_args);
        ev.push(SseEvent::json(
            "content_block_start",
            &json!({
                "type": "content_block_start",
                "index": index,
                "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}
            }),
        ));
        if !pending.is_empty() {
            ev.push(input_json_delta(index, &pending));
        }
        self.open = Open::Tool(ti);
    }
}

fn input_json_delta(index: usize, partial: &str) -> SseEvent {
    SseEvent::json(
        "content_block_delta",
        &json!({"type": "content_block_delta", "index": index, "delta": {"type": "input_json_delta", "partial_json": partial}}),
    )
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

fn error_type(status: u16) -> &'static str {
    match status {
        400 => "invalid_request_error",
        401 => "authentication_error",
        402 => "billing_error",
        403 => "permission_error",
        404 => "not_found_error",
        413 => "request_too_large",
        429 => "rate_limit_error",
        529 => "overloaded_error",
        _ => "api_error",
    }
}

/// An Anthropic error body: `{"type":"error","error":{"type":..,"message":..}}`.
pub fn error_body(status: u16, message: &str) -> Value {
    json!({"type": "error", "error": {"type": error_type(status), "message": message}})
}

/// The same error as an in-stream `error` SSE event.
pub fn error_event(status: u16, message: &str) -> SseEvent {
    SseEvent::json("error", &error_body(status, message))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn events(evs: &[SseEvent]) -> Vec<(String, Value)> {
        evs.iter()
            .map(|e| {
                let data: Value = serde_json::from_str(&e.data).unwrap();
                let name = e.event.clone().unwrap();
                assert_eq!(data["type"], json!(name), "event name matches data.type");
                (name, data)
            })
            .collect()
    }

    fn names(evs: &[(String, Value)]) -> Vec<&str> {
        evs.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn chunk(delta: Value) -> Value {
        json!({"id": "chatcmpl-1", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": null}]})
    }

    fn finish_chunk(reason: &str) -> Value {
        json!({"object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
    }

    fn usage_chunk() -> Value {
        json!({"object": "chat.completion.chunk", "choices": [], "usage": {
            "prompt_tokens": 120, "completion_tokens": 30, "total_tokens": 150,
            "prompt_tokens_details": {"cached_tokens": 100},
            "completion_tokens_details": {"reasoning_tokens": 4}
        }})
    }

    // ---- request ----

    #[test]
    fn request_basic_fields() {
        let req = json!({
            "model": "claude-x",
            "max_tokens": 1024,
            "system": "be nice",
            "temperature": 0.5,
            "top_p": 0.9,
            "top_k": 40,
            "stop_sequences": ["END"],
            "metadata": {"user_id": "u-1"},
            "stream": true,
            "messages": [{"role": "user", "content": "hi"}]
        });
        let c = request_to_chat(&req).unwrap();
        assert_eq!(c.model, "claude-x");
        assert!(c.stream);
        assert_eq!(
            c.messages,
            json!([{"role": "system", "content": "be nice"}, {"role": "user", "content": "hi"}])
        );
        assert_eq!(c.params["max_tokens"], json!(1024));
        assert_eq!(c.params["temperature"], json!(0.5));
        assert_eq!(c.params["top_p"], json!(0.9));
        assert_eq!(c.params["top_k"], json!(40));
        assert_eq!(c.params["stop"], json!(["END"]));
        assert_eq!(c.params["user"], json!("u-1"));
        assert!(!c.params.contains_key("model"));
        assert!(!c.params.contains_key("stream"));
    }

    #[test]
    fn request_system_blocks_and_images() {
        let req = json!({
            "model": "m",
            "system": [{"type": "text", "text": "a", "cache_control": {"type": "ephemeral"}}, {"type": "text", "text": "b"}],
            "messages": [{"role": "user", "content": [
                {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}},
                {"type": "image", "source": {"type": "url", "url": "https://x/y.png"}},
                {"type": "text", "text": "what?"}
            ]}]
        });
        let c = request_to_chat(&req).unwrap();
        assert_eq!(
            c.messages[0],
            json!({"role": "system", "content": "a\n\nb"})
        );
        assert_eq!(
            c.messages[1]["content"],
            json!([
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}},
                {"type": "image_url", "image_url": {"url": "https://x/y.png"}},
                {"type": "text", "text": "what?"}
            ])
        );
    }

    #[test]
    fn request_tool_round_trip() {
        let req = json!({
            "model": "m",
            "max_tokens": 100,
            "tools": [{"name": "get_weather", "description": "Weather", "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}}}],
            "tool_choice": {"type": "tool", "name": "get_weather", "disable_parallel_tool_use": true},
            "messages": [
                {"role": "user", "content": "weather?"},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "need tool", "signature": "sig"},
                    {"type": "text", "text": "Checking."},
                    {"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {"city": "Paris"}},
                    {"type": "tool_use", "id": "toolu_2", "name": "get_weather", "input": {"city": "Rome"}}
                ]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "toolu_1", "content": "sunny"},
                    {"type": "tool_result", "tool_use_id": "toolu_2", "is_error": true, "content": [{"type": "text", "text": "timeout"}]},
                    {"type": "text", "text": "thanks"}
                ]}
            ]
        });
        let c = request_to_chat(&req).unwrap();
        assert_eq!(
            c.params["tools"],
            json!([{"type": "function", "function": {"name": "get_weather", "description": "Weather", "parameters": {"type": "object", "properties": {"city": {"type": "string"}}}}}])
        );
        assert_eq!(
            c.params["tool_choice"],
            json!({"type": "function", "function": {"name": "get_weather"}})
        );
        assert_eq!(c.params["parallel_tool_calls"], json!(false));
        let msgs = c.messages.as_array().unwrap();
        assert_eq!(msgs.len(), 5);
        assert_eq!(msgs[1]["role"], "assistant");
        assert_eq!(msgs[1]["content"], "Checking.");
        assert_eq!(msgs[1]["reasoning_content"], "need tool");
        assert_eq!(msgs[1]["tool_calls"][0]["id"], "toolu_1");
        assert_eq!(msgs[1]["tool_calls"][0]["function"]["name"], "get_weather");
        let args: Value = serde_json::from_str(
            msgs[1]["tool_calls"][1]["function"]["arguments"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(args, json!({"city": "Rome"}));
        assert_eq!(
            msgs[2],
            json!({"role": "tool", "tool_call_id": "toolu_1", "content": "sunny"})
        );
        assert_eq!(
            msgs[3],
            json!({"role": "tool", "tool_call_id": "toolu_2", "content": "Error: timeout"})
        );
        assert_eq!(msgs[4], json!({"role": "user", "content": "thanks"}));
    }

    #[test]
    fn request_tool_result_images_follow_tool_message() {
        let req = json!({"model": "m", "messages": [
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": [
                {"type": "text", "text": "screenshot"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "QQ"}}
            ]}]}
        ]});
        let c = request_to_chat(&req).unwrap();
        assert_eq!(
            c.messages[0],
            json!({"role": "tool", "tool_call_id": "t", "content": "screenshot"})
        );
        assert_eq!(c.messages[1]["role"], "user");
        assert_eq!(c.messages[1]["content"][0]["type"], "image_url");
    }

    #[test]
    fn request_tool_choices() {
        for (choice, expected) in [
            (json!({"type": "auto"}), json!("auto")),
            (json!({"type": "any"}), json!("required")),
            (json!({"type": "none"}), json!("none")),
        ] {
            let c = request_to_chat(&json!({"model": "m", "messages": [], "tool_choice": choice}))
                .unwrap();
            assert_eq!(c.params["tool_choice"], expected);
        }
    }

    #[test]
    fn request_thinking_mapping() {
        for (budget, effort) in [(1024, "low"), (8000, "medium"), (32000, "high")] {
            let c = request_to_chat(&json!({
                "model": "m", "messages": [],
                "thinking": {"type": "enabled", "budget_tokens": budget}
            }))
            .unwrap();
            assert_eq!(c.params["reasoning_effort"], json!(effort));
            assert_eq!(c.params["thinking"]["budget_tokens"], json!(budget));
        }
        let c = request_to_chat(&json!({
            "model": "m", "messages": [],
            "thinking": {"type": "adaptive"}, "output_config": {"effort": "xhigh"}
        }))
        .unwrap();
        assert_eq!(c.params["reasoning_effort"], json!("xhigh"));
        assert_eq!(c.params["thinking"], json!({"type": "adaptive"}));
        let c = request_to_chat(
            &json!({"model": "m", "messages": [], "thinking": {"type": "disabled"}}),
        )
        .unwrap();
        assert!(!c.params.contains_key("reasoning_effort"));
    }

    #[test]
    fn request_errors() {
        assert!(matches!(
            request_to_chat(&json!([])),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            request_to_chat(&json!({"messages": []})),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            request_to_chat(&json!({"model": "m"})),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            request_to_chat(&json!({"model": "m", "messages": [{"role": "bot", "content": "x"}]})),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            request_to_chat(&json!({"model": "m", "messages": [{"role": "user", "content": 5}]})),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            request_to_chat(
                &json!({"model": "m", "messages": [{"role": "user", "content": [{"text": "no type"}]}]})
            ),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            request_to_chat(&json!({"model": "m", "messages": [], "max_tokens": "lots"})),
            Err(FormatError::Invalid(_))
        ));
        assert!(matches!(
            request_to_chat(
                &json!({"model": "m", "messages": [], "tools": [{"type": "web_search_20250305", "name": "web_search"}]})
            ),
            Err(FormatError::Unsupported(_))
        ));
        assert!(matches!(
            request_to_chat(
                &json!({"model": "m", "messages": [{"role": "user", "content": [{"type": "server_tool_use"}]}]})
            ),
            Err(FormatError::Unsupported(_))
        ));
        assert!(matches!(
            request_to_chat(
                &json!({"model": "m", "messages": [{"role": "user", "content": [{"type": "image", "source": {"type": "file", "file_id": "f"}}]}]})
            ),
            Err(FormatError::Unsupported(_))
        ));
    }

    // ---- response ----

    #[test]
    fn response_text_and_tools() {
        let resp = json!({
            "id": "chatcmpl-1", "object": "chat.completion", "created": 1,
            "choices": [{"index": 0, "finish_reason": "tool_calls", "message": {
                "role": "assistant", "content": "Let me check.", "reasoning_content": "hmm",
                "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "f", "arguments": "{\"a\":1}"}},
                               {"id": "call_2", "type": "function", "function": {"name": "g", "arguments": "not json"}}]
            }}],
            "usage": {"prompt_tokens": 50, "completion_tokens": 10, "total_tokens": 60, "prompt_tokens_details": {"cached_tokens": 20}}
        });
        let r = chat_to_response(&resp, "claude-alias");
        assert!(r["id"].as_str().unwrap().starts_with("msg_"));
        assert_eq!(r["type"], "message");
        assert_eq!(r["role"], "assistant");
        assert_eq!(r["model"], "claude-alias");
        assert_eq!(r["stop_reason"], "tool_use");
        assert_eq!(r["stop_sequence"], Value::Null);
        assert_eq!(
            r["content"],
            json!([
                {"type": "thinking", "thinking": "hmm", "signature": ""},
                {"type": "text", "text": "Let me check."},
                {"type": "tool_use", "id": "call_1", "name": "f", "input": {"a": 1}},
                {"type": "tool_use", "id": "call_2", "name": "g", "input": {}}
            ])
        );
        assert_eq!(
            r["usage"],
            json!({"input_tokens": 30, "output_tokens": 10, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 20})
        );
    }

    #[test]
    fn response_stop_reasons() {
        let mk = |fr: Value, extra: Value| {
            let mut choice = json!({"index": 0, "finish_reason": fr, "message": {"role": "assistant", "content": "x"}});
            if let (Some(c), Some(e)) = (choice.as_object_mut(), extra.as_object()) {
                c.extend(e.clone());
            }
            chat_to_response(&json!({"choices": [choice]}), "m")
        };
        assert_eq!(mk(json!("stop"), json!({}))["stop_reason"], "end_turn");
        assert_eq!(mk(json!("length"), json!({}))["stop_reason"], "max_tokens");
        assert_eq!(
            mk(json!("content_filter"), json!({}))["stop_reason"],
            "refusal"
        );
        assert_eq!(mk(Value::Null, json!({}))["stop_reason"], "end_turn");
        let r = mk(json!("stop"), json!({"stop_reason": "END"}));
        assert_eq!(r["stop_reason"], "stop_sequence");
        assert_eq!(r["stop_sequence"], "END");
    }

    #[test]
    fn response_handles_garbage() {
        let r = chat_to_response(&json!("nonsense"), "m");
        assert_eq!(r["content"], json!([]));
        assert_eq!(r["stop_reason"], "end_turn");
        assert_eq!(r["usage"]["input_tokens"], 0);
    }

    // ---- stream ----

    #[test]
    fn stream_text_only_with_usage_chunk() {
        let mut s = MessagesStream::new("claude-alias");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&chunk(json!({"role": "assistant", "content": ""}))));
        out.extend(s.on_chunk(&chunk(json!({"content": "Hel"}))));
        out.extend(s.on_chunk(&chunk(json!({"content": "lo"}))));
        out.extend(s.on_chunk(&finish_chunk("stop")));
        out.extend(s.on_chunk(&usage_chunk()));
        out.extend(s.finish());
        assert!(s.finish().is_empty(), "finish is idempotent");
        assert!(s.on_chunk(&chunk(json!({"content": "late"}))).is_empty());
        let ev = events(&out);
        assert_eq!(
            names(&ev),
            vec![
                "message_start",
                "ping",
                "content_block_start",
                "content_block_delta",
                "content_block_delta",
                "content_block_stop",
                "message_delta",
                "message_stop"
            ]
        );
        assert_eq!(ev[0].1["message"]["model"], "claude-alias");
        assert_eq!(ev[0].1["message"]["id"], json!(s.id()));
        assert_eq!(ev[0].1["message"]["content"], json!([]));
        assert_eq!(
            ev[2].1["content_block"],
            json!({"type": "text", "text": ""})
        );
        assert_eq!(
            ev[3].1["delta"],
            json!({"type": "text_delta", "text": "Hel"})
        );
        assert_eq!(ev[5].1["index"], 0);
        assert_eq!(ev[6].1["delta"]["stop_reason"], "end_turn");
        assert_eq!(ev[6].1["usage"]["output_tokens"], 30);
        assert_eq!(ev[6].1["usage"]["input_tokens"], 20);
        assert_eq!(ev[6].1["usage"]["cache_read_input_tokens"], 100);
    }

    #[test]
    fn stream_thinking_text_then_two_parallel_tools_split() {
        let mut s = MessagesStream::new("m");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&chunk(json!({"reasoning_content": "plan"}))));
        out.extend(s.on_chunk(&chunk(json!({"content": "Checking both."}))));
        out.extend(s.on_chunk(&chunk(json!({"tool_calls": [{"index": 0, "id": "call_a", "type": "function", "function": {"name": "weather", "arguments": ""}}]}))));
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"city\":"}}]}),
        )));
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 0, "function": {"arguments": "\"Paris\"}"}}]}),
        )));
        out.extend(s.on_chunk(&chunk(json!({"tool_calls": [{"index": 1, "id": "call_b", "type": "function", "function": {"name": "weather", "arguments": "{\"ci"}}]}))));
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 1, "function": {"arguments": "ty\":\"Rome\"}"}}]}),
        )));
        out.extend(s.on_chunk(&finish_chunk("tool_calls")));
        out.extend(s.on_chunk(&usage_chunk()));
        out.extend(s.finish());
        let ev = events(&out);
        assert_eq!(
            names(&ev),
            vec![
                "message_start",
                "ping",
                "content_block_start",
                "content_block_delta",
                "content_block_stop", // thinking 0
                "content_block_start",
                "content_block_delta",
                "content_block_stop", // text 1
                "content_block_start",
                "content_block_delta",
                "content_block_delta",
                "content_block_stop", // tool 2
                "content_block_start",
                "content_block_delta",
                "content_block_delta",
                "content_block_stop", // tool 3
                "message_delta",
                "message_stop"
            ]
        );
        assert_eq!(ev[2].1["content_block"]["type"], "thinking");
        assert_eq!(
            ev[3].1["delta"],
            json!({"type": "thinking_delta", "thinking": "plan"})
        );
        assert_eq!(ev[5].1["index"], 1);
        assert_eq!(
            ev[8].1,
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "call_a", "name": "weather", "input": {}}})
        );
        let args_for = |idx: u64| -> Value {
            let s: String = ev
                .iter()
                .filter(|(n, d)| n == "content_block_delta" && d["index"] == idx)
                .map(|(_, d)| d["delta"]["partial_json"].as_str().unwrap().to_string())
                .collect();
            serde_json::from_str(&s).unwrap()
        };
        assert_eq!(args_for(2), json!({"city": "Paris"}));
        assert_eq!(args_for(3), json!({"city": "Rome"}));
        assert_eq!(ev[12].1["content_block"]["id"], "call_b");
        assert_eq!(ev[15].1["index"], 3);
        assert_eq!(ev[16].1["delta"]["stop_reason"], "tool_use");
    }

    #[test]
    fn stream_tool_name_arrives_late_and_missing_id() {
        let mut s = MessagesStream::new("m");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"x\""}}]}),
        )));
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 0, "function": {"name": "f", "arguments": ":1}"}}]}),
        )));
        out.extend(s.finish());
        let ev = events(&out);
        assert_eq!(
            names(&ev),
            vec![
                "message_start",
                "ping",
                "content_block_start",
                "content_block_delta",
                "content_block_stop",
                "message_delta",
                "message_stop"
            ]
        );
        assert!(ev[2].1["content_block"]["id"]
            .as_str()
            .unwrap()
            .starts_with("toolu_"));
        assert_eq!(ev[2].1["content_block"]["name"], "f");
        // Arguments buffered until the name arrived are flushed in one delta.
        assert_eq!(ev[3].1["delta"]["partial_json"], "{\"x\":1}");
        // No finish_reason, but a tool was called.
        assert_eq!(ev[5].1["delta"]["stop_reason"], "tool_use");
        assert_eq!(ev[5].1["usage"]["output_tokens"], 0);
    }

    #[test]
    fn stream_text_after_tool_and_length() {
        let mut s = MessagesStream::new("m");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&chunk(json!({"tool_calls": [{"index": 0, "id": "c", "function": {"name": "f", "arguments": "{}"}}]}))));
        out.extend(s.on_chunk(&chunk(json!({"content": "after"}))));
        out.extend(s.on_chunk(&json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "length"}], "usage": {"prompt_tokens": 5, "completion_tokens": 7}})));
        out.extend(s.finish());
        let ev = events(&out);
        let starts: Vec<_> = ev
            .iter()
            .filter(|(n, _)| n == "content_block_start")
            .map(|(_, d)| (d["index"].clone(), d["content_block"]["type"].clone()))
            .collect();
        assert_eq!(
            starts,
            vec![(json!(0), json!("tool_use")), (json!(1), json!("text"))]
        );
        let md = &ev.iter().find(|(n, _)| n == "message_delta").unwrap().1;
        assert_eq!(md["delta"]["stop_reason"], "max_tokens");
        assert_eq!(md["usage"]["output_tokens"], 7);
        // Every start has a matching stop.
        let stops = ev.iter().filter(|(n, _)| n == "content_block_stop").count();
        assert_eq!(stops, 2);
    }

    #[test]
    fn stream_empty_and_odd_chunks() {
        let mut s = MessagesStream::new("m");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&json!(null)));
        out.extend(s.on_chunk(&json!("garbage")));
        assert!(out.is_empty());
        out.extend(s.on_chunk(&json!({})));
        out.extend(s.on_chunk(&json!({"choices": "nope"})));
        out.extend(s.on_chunk(&json!({"choices": [{"index": 0}]})));
        out.extend(s.on_chunk(
            &json!({"choices": [{"index": 0, "delta": {"content": null, "tool_calls": "bad"}}]}),
        ));
        out.extend(s.finish());
        let ev = events(&out);
        assert_eq!(
            names(&ev),
            vec!["message_start", "ping", "message_delta", "message_stop"]
        );
        assert_eq!(ev[2].1["delta"]["stop_reason"], "end_turn");

        // finish with no chunks at all still yields a complete message.
        let mut s = MessagesStream::new("m");
        let ev = events(&s.finish());
        assert_eq!(
            names(&ev),
            vec!["message_start", "ping", "message_delta", "message_stop"]
        );
    }

    #[test]
    fn stream_error_chunk() {
        let mut s = MessagesStream::new("m");
        let mut out = s.on_chunk(&chunk(json!({"content": "partial"})));
        out.extend(s.on_chunk(&json!({"error": {"message": "upstream exploded"}})));
        out.extend(s.finish());
        let ev = events(&out);
        let last = ev.last().unwrap();
        assert_eq!(last.0, "error");
        assert_eq!(last.1["error"]["type"], "api_error");
        assert_eq!(last.1["error"]["message"], "upstream exploded");
        assert!(!names(&ev).contains(&"message_stop"));
    }

    #[test]
    fn error_bodies() {
        for (status, ty) in [
            (400, "invalid_request_error"),
            (401, "authentication_error"),
            (403, "permission_error"),
            (404, "not_found_error"),
            (413, "request_too_large"),
            (429, "rate_limit_error"),
            (529, "overloaded_error"),
            (500, "api_error"),
            (502, "api_error"),
        ] {
            assert_eq!(
                error_body(status, "boom"),
                json!({"type": "error", "error": {"type": ty, "message": "boom"}})
            );
        }
        let e = error_event(429, "slow down");
        assert_eq!(e.event.as_deref(), Some("error"));
    }
}
