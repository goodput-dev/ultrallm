//! OpenAI Responses API (`POST /v1/responses`) <-> canonical OpenAI Chat Completions.
//!
//! The gateway is stateless: `previous_response_id`, `conversation`,
//! `item_reference` inputs and hosted tools (web search, file search, ...) are
//! rejected as [`FormatError::Unsupported`]. Function tools, messages, images,
//! files, reasoning effort and structured output are translated.
//!
//! - [`request_to_chat`]: Responses request -> [`ChatRequest`].
//! - [`chat_to_response`]: chat completion -> `response` object.
//! - [`ResponsesStream`]: `chat.completion.chunk` stream -> Responses SSE events
//!   (`response.created` ... `response.completed`), each with `sequence_number`.
//! - [`error_body`]: OpenAI error shape.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use super::{
    chunk_error, copy_number, first_choice, message_tool_calls, new_id, now_secs,
    openai_content_text, reasoning_text, tool_call_fragments, ChatRequest, FormatError, SseEvent,
    Usage,
};

fn invalid(msg: impl Into<String>) -> FormatError {
    FormatError::Invalid(msg.into())
}

fn unsupported(msg: impl Into<String>) -> FormatError {
    FormatError::Unsupported(msg.into())
}

// ---------------------------------------------------------------------------
// Request
// ---------------------------------------------------------------------------

/// Translates a Responses API request body into canonical form.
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

    if obj
        .get("previous_response_id")
        .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
    {
        return Err(unsupported(
            "previous_response_id (the gateway is stateless; send the full input)",
        ));
    }
    if obj.get("conversation").is_some_and(|v| !v.is_null()) {
        return Err(unsupported("conversation (the gateway is stateless)"));
    }
    if obj.get("background").and_then(Value::as_bool) == Some(true) {
        return Err(unsupported("background responses"));
    }
    if obj.get("prompt").is_some_and(|v| !v.is_null()) {
        return Err(unsupported("prompt templates"));
    }

    let mut messages: Vec<Value> = Vec::new();
    match obj.get("instructions") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => {
            if !s.is_empty() {
                messages.push(json!({"role": "system", "content": s}));
            }
        }
        Some(_) => return Err(invalid("instructions: must be a string")),
    }
    match obj.get("input") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => messages.push(json!({"role": "user", "content": s})),
        Some(Value::Array(items)) => {
            for (i, item) in items.iter().enumerate() {
                convert_item(item, i, &mut messages)?;
            }
        }
        Some(_) => return Err(invalid("input: must be a string or an array of items")),
    }

    let mut params: HashMap<String, Value> = HashMap::new();
    copy_number(obj, "max_output_tokens", "max_tokens", &mut params)?;
    copy_number(obj, "temperature", "temperature", &mut params)?;
    copy_number(obj, "top_p", "top_p", &mut params)?;
    copy_number(obj, "top_logprobs", "top_logprobs", &mut params)?;
    if let Some(b) = obj.get("parallel_tool_calls").and_then(Value::as_bool) {
        params.insert("parallel_tool_calls".into(), json!(b));
    }
    for key in [
        "user",
        "safety_identifier",
        "prompt_cache_key",
        "service_tier",
    ] {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            params.insert(key.into(), json!(s));
        }
    }

    match obj.get("tools") {
        None | Some(Value::Null) => {}
        Some(Value::Array(tools)) => {
            let converted = tools
                .iter()
                .enumerate()
                .map(|(i, t)| convert_tool(t, i))
                .collect::<Result<Vec<_>, _>>()?;
            if !converted.is_empty() {
                params.insert("tools".into(), Value::Array(converted));
            }
        }
        Some(_) => return Err(invalid("tools: must be an array")),
    }

    match obj.get("tool_choice") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => match s.as_str() {
            "auto" | "none" | "required" => {
                params.insert("tool_choice".into(), json!(s));
            }
            other => return Err(invalid(format!("tool_choice: unknown value '{other}'"))),
        },
        Some(choice @ Value::Object(_)) => match choice.get("type").and_then(Value::as_str) {
            Some("function") => {
                let name = choice
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("tool_choice.name: field required"))?;
                params.insert(
                    "tool_choice".into(),
                    json!({"type": "function", "function": {"name": name}}),
                );
            }
            Some(other) => return Err(unsupported(format!("tool_choice type '{other}'"))),
            None => return Err(invalid("tool_choice.type: field required")),
        },
        Some(_) => return Err(invalid("tool_choice: must be a string or an object")),
    }

    if let Some(reasoning) = obj.get("reasoning").filter(|r| r.is_object()) {
        if let Some(effort) = reasoning.get("effort").and_then(Value::as_str) {
            params.insert("reasoning_effort".into(), json!(effort));
        }
    }

    if let Some(text) = obj.get("text").filter(|t| t.is_object()) {
        if let Some(format) = text.get("format").filter(|f| f.is_object()) {
            match format.get("type").and_then(Value::as_str) {
                Some("text") | None => {}
                Some("json_object") => {
                    params.insert("response_format".into(), json!({"type": "json_object"}));
                }
                Some("json_schema") => {
                    let mut js = Map::new();
                    js.insert(
                        "name".into(),
                        format
                            .get("name")
                            .cloned()
                            .unwrap_or_else(|| json!("response")),
                    );
                    js.insert(
                        "schema".into(),
                        format
                            .get("schema")
                            .cloned()
                            .ok_or_else(|| invalid("text.format.schema: field required"))?,
                    );
                    for key in ["strict", "description"] {
                        if let Some(v) = format.get(key).filter(|v| !v.is_null()) {
                            js.insert(key.into(), v.clone());
                        }
                    }
                    params.insert(
                        "response_format".into(),
                        json!({"type": "json_schema", "json_schema": js}),
                    );
                }
                Some(other) => return Err(unsupported(format!("text.format type '{other}'"))),
            }
        }
        if let Some(v) = text.get("verbosity").and_then(Value::as_str) {
            params.insert("verbosity".into(), json!(v));
        }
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

/// Content of one input message as OpenAI chat content.
fn convert_content(role: &str, content: &Value, ctx: &str) -> Result<Value, FormatError> {
    let parts = match content {
        Value::String(s) => return Ok(json!(s)),
        Value::Array(parts) => parts,
        Value::Null => return Ok(json!("")),
        _ => {
            return Err(invalid(format!(
                "{ctx}.content: must be a string or an array"
            )))
        }
    };
    let mut out: Vec<Value> = Vec::new();
    for part in parts {
        let ty = part
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid(format!("{ctx}.content: part 'type' required")))?;
        match ty {
            "input_text" | "output_text" | "text" => {
                let text = part
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid(format!("{ctx}.content: {ty} requires 'text'")))?;
                out.push(json!({"type": "text", "text": text}));
            }
            "refusal" => {
                let text = part.get("refusal").and_then(Value::as_str).unwrap_or("");
                out.push(json!({"type": "text", "text": text}));
            }
            "input_image" => {
                let url = match part.get("image_url") {
                    Some(Value::String(u)) => u.clone(),
                    Some(Value::Object(o)) => o
                        .get("url")
                        .and_then(Value::as_str)
                        .ok_or_else(|| invalid(format!("{ctx}.content: input_image url required")))?
                        .to_string(),
                    _ if part.get("file_id").is_some() => {
                        return Err(unsupported("input_image by file_id"))
                    }
                    _ => {
                        return Err(invalid(format!(
                            "{ctx}.content: input_image requires image_url"
                        )))
                    }
                };
                let mut image = Map::new();
                image.insert("url".into(), json!(url));
                if let Some(d) = part.get("detail").and_then(Value::as_str) {
                    image.insert("detail".into(), json!(d));
                }
                out.push(json!({"type": "image_url", "image_url": image}));
            }
            "input_file" => {
                let mut file = Map::new();
                if let Some(data) = part.get("file_data").and_then(Value::as_str) {
                    file.insert("file_data".into(), json!(data));
                } else if let Some(id) = part.get("file_id").and_then(Value::as_str) {
                    file.insert("file_id".into(), json!(id));
                } else {
                    return Err(unsupported("input_file without file_data or file_id"));
                }
                if let Some(name) = part.get("filename").and_then(Value::as_str) {
                    file.insert("filename".into(), json!(name));
                }
                out.push(json!({"type": "file", "file": file}));
            }
            other => return Err(unsupported(format!("{ctx}.content: part type '{other}'"))),
        }
    }
    let all_text = out
        .iter()
        .all(|p| p.get("type").and_then(Value::as_str) == Some("text"));
    let texts = || -> Vec<&str> {
        out.iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect()
    };
    match role {
        "user" => {
            if all_text && out.len() == 1 {
                Ok(json!(texts()[0]))
            } else if out.is_empty() {
                Ok(json!(""))
            } else {
                Ok(Value::Array(out))
            }
        }
        "assistant" if all_text => Ok(json!(texts().concat())),
        "system" if all_text => Ok(json!(texts().join("\n"))),
        _ => Err(invalid(format!(
            "{ctx}.content: only text parts are allowed for role '{role}'"
        ))),
    }
}

fn last_assistant(messages: &mut [Value]) -> Option<&mut Map<String, Value>> {
    messages
        .last_mut()
        .and_then(Value::as_object_mut)
        .filter(|m| m.get("role").and_then(Value::as_str) == Some("assistant"))
}

fn convert_item(item: &Value, i: usize, out: &mut Vec<Value>) -> Result<(), FormatError> {
    let ctx = format!("input.{i}");
    let ty = match item.get("type").and_then(Value::as_str) {
        Some(t) => t,
        None if item.get("role").is_some() => "message",
        None => return Err(invalid(format!("{ctx}.type: field required"))),
    };
    match ty {
        "message" => {
            let role = item
                .get("role")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}.role: field required")))?;
            let role = match role {
                "user" => "user",
                "assistant" => "assistant",
                "system" | "developer" => "system",
                other => return Err(invalid(format!("{ctx}.role: unknown role '{other}'"))),
            };
            let content = convert_content(role, item.get("content").unwrap_or(&Value::Null), &ctx)?;
            if role == "assistant" {
                // Fold into a directly preceding assistant turn (e.g. text that
                // follows function calls of the same turn).
                if let Some(last) = last_assistant(out) {
                    let prev = last
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let add = content.as_str().unwrap_or("");
                    last.insert("content".into(), json!(format!("{prev}{add}")));
                    return Ok(());
                }
            }
            out.push(json!({"role": role, "content": content}));
        }
        "function_call" => {
            let call_id = item
                .get("call_id")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}.call_id: field required")))?;
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}.name: field required")))?;
            let arguments = match item.get("arguments") {
                Some(Value::String(s)) => s.clone(),
                None | Some(Value::Null) => "{}".to_string(),
                Some(v) => v.to_string(),
            };
            let call = json!({
                "id": call_id,
                "type": "function",
                "function": {"name": name, "arguments": arguments}
            });
            if let Some(last) = last_assistant(out) {
                if let Some(Value::Array(calls)) = last.get_mut("tool_calls") {
                    calls.push(call);
                } else {
                    if last.get("content").and_then(Value::as_str) == Some("") {
                        last.insert("content".into(), Value::Null);
                    }
                    last.insert("tool_calls".into(), json!([call]));
                }
            } else {
                out.push(json!({"role": "assistant", "content": null, "tool_calls": [call]}));
            }
        }
        "function_call_output" => {
            let call_id = item
                .get("call_id")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid(format!("{ctx}.call_id: field required")))?;
            let output = match item.get("output") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(parts)) => parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n"),
                None | Some(Value::Null) => String::new(),
                Some(v) => v.to_string(),
            };
            out.push(json!({"role": "tool", "tool_call_id": call_id, "content": output}));
        }
        "reasoning" => {}
        "item_reference" => {
            return Err(unsupported(
                "item_reference input items (the gateway is stateless)",
            ))
        }
        other => return Err(unsupported(format!("input item type '{other}'"))),
    }
    Ok(())
}

fn convert_tool(t: &Value, i: usize) -> Result<Value, FormatError> {
    let ctx = format!("tools.{i}");
    let ty = t
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("{ctx}.type: field required")))?;
    if ty != "function" {
        return Err(unsupported(format!("tool type '{ty}'")));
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
    let parameters = match t.get("parameters") {
        Some(p) if p.is_object() => p.clone(),
        None | Some(Value::Null) => json!({"type": "object", "properties": {}}),
        Some(_) => return Err(invalid(format!("{ctx}.parameters: must be an object"))),
    };
    func.insert("parameters".into(), parameters);
    if let Some(strict) = t.get("strict").and_then(Value::as_bool) {
        func.insert("strict".into(), json!(strict));
    }
    Ok(json!({"type": "function", "function": func}))
}

// ---------------------------------------------------------------------------
// Response objects
// ---------------------------------------------------------------------------

fn responses_usage(u: Option<Usage>) -> Value {
    let u = u.unwrap_or_default();
    json!({
        "input_tokens": u.prompt,
        "input_tokens_details": {"cached_tokens": u.cached},
        "output_tokens": u.completion,
        "output_tokens_details": {"reasoning_tokens": u.reasoning},
        "total_tokens": u.total,
    })
}

/// `(status, incomplete_details)` for an OpenAI finish reason.
fn status_for(finish: Option<&str>) -> (&'static str, Value) {
    match finish {
        Some("length") => ("incomplete", json!({"reason": "max_output_tokens"})),
        Some("content_filter") => ("incomplete", json!({"reason": "content_filter"})),
        _ => ("completed", Value::Null),
    }
}

fn output_text_of(output: &[Value]) -> String {
    output
        .iter()
        .filter(|i| i.get("type").and_then(Value::as_str) == Some("message"))
        .flat_map(|i| {
            i.get("content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter(|p| p.get("type").and_then(Value::as_str) == Some("output_text"))
        .filter_map(|p| p.get("text").and_then(Value::as_str))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn response_object(
    id: &str,
    model: &str,
    created_at: u64,
    status: &str,
    output: Vec<Value>,
    usage: Value,
    incomplete_details: Value,
    error: Value,
) -> Value {
    let output_text = output_text_of(&output);
    json!({
        "id": id,
        "object": "response",
        "created_at": created_at,
        "status": status,
        "error": error,
        "incomplete_details": incomplete_details,
        "instructions": null,
        "max_output_tokens": null,
        "model": model,
        "output": output,
        "output_text": output_text,
        "parallel_tool_calls": true,
        "previous_response_id": null,
        "reasoning": {"effort": null, "summary": null},
        "store": false,
        "temperature": null,
        "text": {"format": {"type": "text"}},
        "tool_choice": "auto",
        "tools": [],
        "top_p": null,
        "truncation": "disabled",
        "usage": usage,
        "user": null,
        "metadata": {},
    })
}

fn reasoning_item(id: &str, text: &str) -> Value {
    json!({"type": "reasoning", "id": id, "summary": [{"type": "summary_text", "text": text}]})
}

fn output_text_part(text: &str) -> Value {
    json!({"type": "output_text", "text": text, "annotations": [], "logprobs": []})
}

fn message_item(id: &str, status: &str, content: Vec<Value>) -> Value {
    json!({"type": "message", "id": id, "status": status, "role": "assistant", "content": content})
}

fn function_call_item(id: &str, call_id: &str, name: &str, arguments: &str, status: &str) -> Value {
    json!({
        "type": "function_call",
        "id": id,
        "call_id": call_id,
        "name": name,
        "arguments": arguments,
        "status": status,
    })
}

/// Translates a non-streaming OpenAI chat completion into a Responses
/// `response` object. `model` is echoed as the response's `model`.
pub fn chat_to_response(resp: &Value, model: &str) -> Value {
    let choice = first_choice(resp).unwrap_or(&Value::Null);
    let msg = choice.get("message").unwrap_or(&Value::Null);
    let mut output = Vec::new();
    if let Some(r) = reasoning_text(msg).filter(|r| !r.is_empty()) {
        output.push(reasoning_item(&new_id("rs_"), r));
    }
    let text = openai_content_text(msg.get("content"));
    let calls = message_tool_calls(msg);
    let refusal = msg
        .get("refusal")
        .and_then(Value::as_str)
        .filter(|r| !r.is_empty());
    if !text.is_empty() || refusal.is_some() || calls.is_empty() {
        let mut content = Vec::new();
        if !text.is_empty() || refusal.is_none() {
            content.push(output_text_part(&text));
        }
        if let Some(r) = refusal {
            content.push(json!({"type": "refusal", "refusal": r}));
        }
        output.push(message_item(&new_id("msg_"), "completed", content));
    }
    for call in &calls {
        output.push(function_call_item(
            &new_id("fc_"),
            &call.id,
            &call.name,
            &call.arguments,
            "completed",
        ));
    }
    let (status, incomplete) = status_for(choice.get("finish_reason").and_then(Value::as_str));
    let created = resp
        .get("created")
        .and_then(Value::as_u64)
        .unwrap_or_else(now_secs);
    response_object(
        &new_id("resp_"),
        model,
        created,
        status,
        output,
        responses_usage(resp.get("usage").and_then(Usage::from_openai)),
        incomplete,
        Value::Null,
    )
}

// ---------------------------------------------------------------------------
// Streaming
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum OpenItem {
    Message {
        id: String,
        output_index: usize,
        text: String,
    },
    Reasoning {
        id: String,
        output_index: usize,
        text: String,
    },
    /// Index into `ResponsesStream::tools`.
    Tool(usize),
}

#[derive(Debug)]
struct ToolState {
    item_id: String,
    call_id: Option<String>,
    name: Option<String>,
    arguments: String,
    /// Output index once the item has been added.
    output_index: Option<usize>,
    /// Position in `ResponsesStream::output` once the item is done.
    done_at: Option<usize>,
}

/// Turns a stream of OpenAI `chat.completion.chunk` values into Responses API
/// streaming events (`response.created`, `response.in_progress`,
/// `response.output_item.added`, `response.output_text.delta`, ...,
/// `response.completed` / `response.incomplete` / `response.failed`).
///
/// Output items are emitted one at a time in order. Reasoning text is surfaced
/// as a reasoning item with a summary (`response.reasoning_summary_text.*`).
#[derive(Debug)]
pub struct ResponsesStream {
    id: String,
    model: String,
    created_at: u64,
    seq: u64,
    started: bool,
    finished: bool,
    next_output_index: usize,
    output: Vec<Value>,
    open: Option<OpenItem>,
    tools: Vec<ToolState>,
    tool_by_index: HashMap<u64, usize>,
    known_ids: HashMap<String, u64>,
    last_index: Option<u64>,
    finish_reason: Option<String>,
    usage: Option<Usage>,
}

impl ResponsesStream {
    /// A new stream; `model` is echoed in every response object.
    pub fn new(model: &str) -> Self {
        Self {
            id: new_id("resp_"),
            model: model.to_string(),
            created_at: now_secs(),
            seq: 0,
            started: false,
            finished: false,
            next_output_index: 0,
            output: Vec::new(),
            open: None,
            tools: Vec::new(),
            tool_by_index: HashMap::new(),
            known_ids: HashMap::new(),
            last_index: None,
            finish_reason: None,
            usage: None,
        }
    }

    /// The response id (`resp_…`).
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Consumes one chunk. Chunks after [`finish`](Self::finish) or
    /// [`fail`](Self::fail) are ignored; a chunk carrying `{"error": ...}`
    /// fails the response.
    pub fn on_chunk(&mut self, chunk: &Value) -> Vec<SseEvent> {
        let mut ev = Vec::new();
        if self.finished || !chunk.is_object() {
            return ev;
        }
        if let Some(msg) = chunk_error(chunk) {
            return self.fail(&msg);
        }
        if let Some(u) = chunk.get("usage").and_then(Usage::from_openai) {
            self.usage = Some(u);
        }
        if let Some(created) = chunk.get("created").and_then(Value::as_u64) {
            if !self.started {
                self.created_at = created;
            }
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
            self.reasoning_delta(r, &mut ev);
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
                    self.tools.push(ToolState {
                        item_id: new_id("fc_"),
                        call_id: None,
                        name: None,
                        arguments: String::new(),
                        output_index: None,
                        done_at: None,
                    });
                    let ti = self.tools.len() - 1;
                    self.tool_by_index.insert(f.index, ti);
                    ti
                }
            };
            let tool = &mut self.tools[ti];
            if tool.call_id.is_none() {
                tool.call_id = f.id;
            }
            if tool.name.is_none() {
                tool.name = f.name;
            }
            let args = f.arguments.unwrap_or_default();
            match (tool.output_index, tool.done_at) {
                (None, _) => {
                    tool.arguments.push_str(&args);
                    if tool.name.is_some() {
                        self.start_tool(ti, &mut ev);
                    }
                }
                (Some(output_index), None) => {
                    tool.arguments.push_str(&args);
                    if !args.is_empty() {
                        let item_id = tool.item_id.clone();
                        self.emit(
                            &mut ev,
                            "response.function_call_arguments.delta",
                            json!({"item_id": item_id, "output_index": output_index, "delta": args}),
                        );
                    }
                }
                (Some(_), Some(pos)) => {
                    // Interleaved fragment for an item already marked done:
                    // keep the final response object complete.
                    tool.arguments.push_str(&args);
                    let arguments = tool.arguments.clone();
                    if let Some(item) = self.output.get_mut(pos) {
                        item["arguments"] = json!(arguments);
                    }
                }
            }
        }
        if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(fr.to_string());
        }
        ev
    }

    /// Ends the stream: closes the open item and emits `response.completed`
    /// (or `response.incomplete` when the output was truncated). Idempotent.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut ev = Vec::new();
        if self.finished {
            return ev;
        }
        self.ensure_started(&mut ev);
        for ti in 0..self.tools.len() {
            if self.tools[ti].output_index.is_none() {
                self.start_tool(ti, &mut ev);
            }
        }
        self.close_open(&mut ev);
        let (status, incomplete) = status_for(self.finish_reason.as_deref());
        let response = response_object(
            &self.id,
            &self.model,
            self.created_at,
            status,
            self.output.clone(),
            responses_usage(self.usage),
            incomplete,
            Value::Null,
        );
        let ty = if status == "completed" {
            "response.completed"
        } else {
            "response.incomplete"
        };
        self.emit(&mut ev, ty, json!({"response": response}));
        self.finished = true;
        ev
    }

    /// Ends the stream with `response.failed`. Idempotent with [`finish`](Self::finish).
    pub fn fail(&mut self, message: &str) -> Vec<SseEvent> {
        let mut ev = Vec::new();
        if self.finished {
            return ev;
        }
        self.ensure_started(&mut ev);
        let response = response_object(
            &self.id,
            &self.model,
            self.created_at,
            "failed",
            self.output.clone(),
            responses_usage(self.usage),
            Value::Null,
            json!({"code": "server_error", "message": message}),
        );
        self.emit(&mut ev, "response.failed", json!({"response": response}));
        self.finished = true;
        ev
    }

    fn emit(&mut self, ev: &mut Vec<SseEvent>, ty: &str, mut data: Value) {
        if let Some(obj) = data.as_object_mut() {
            obj.insert("type".into(), json!(ty));
            obj.insert("sequence_number".into(), json!(self.seq));
        }
        self.seq += 1;
        ev.push(SseEvent::json(ty, &data));
    }

    fn ensure_started(&mut self, ev: &mut Vec<SseEvent>) {
        if self.started {
            return;
        }
        self.started = true;
        let response = response_object(
            &self.id,
            &self.model,
            self.created_at,
            "in_progress",
            Vec::new(),
            Value::Null,
            Value::Null,
            Value::Null,
        );
        self.emit(
            ev,
            "response.created",
            json!({"response": response.clone()}),
        );
        self.emit(ev, "response.in_progress", json!({"response": response}));
    }

    fn alloc_output(&mut self) -> usize {
        let i = self.next_output_index;
        self.next_output_index += 1;
        i
    }

    fn close_open(&mut self, ev: &mut Vec<SseEvent>) {
        match self.open.take() {
            None => {}
            Some(OpenItem::Message {
                id,
                output_index,
                text,
            }) => {
                self.emit(
                    ev,
                    "response.output_text.done",
                    json!({"item_id": id, "output_index": output_index, "content_index": 0, "text": text, "logprobs": []}),
                );
                self.emit(
                    ev,
                    "response.content_part.done",
                    json!({"item_id": id, "output_index": output_index, "content_index": 0, "part": output_text_part(&text)}),
                );
                let item = message_item(&id, "completed", vec![output_text_part(&text)]);
                self.emit(
                    ev,
                    "response.output_item.done",
                    json!({"output_index": output_index, "item": item.clone()}),
                );
                self.output.push(item);
            }
            Some(OpenItem::Reasoning {
                id,
                output_index,
                text,
            }) => {
                self.emit(
                    ev,
                    "response.reasoning_summary_text.done",
                    json!({"item_id": id, "output_index": output_index, "summary_index": 0, "text": text}),
                );
                self.emit(
                    ev,
                    "response.reasoning_summary_part.done",
                    json!({"item_id": id, "output_index": output_index, "summary_index": 0, "part": {"type": "summary_text", "text": text}}),
                );
                let item = reasoning_item(&id, &text);
                self.emit(
                    ev,
                    "response.output_item.done",
                    json!({"output_index": output_index, "item": item.clone()}),
                );
                self.output.push(item);
            }
            Some(OpenItem::Tool(ti)) => {
                let tool = &self.tools[ti];
                let output_index = tool.output_index.unwrap_or_default();
                let item_id = tool.item_id.clone();
                let name = tool.name.clone().unwrap_or_default();
                let call_id = tool.call_id.clone().unwrap_or_default();
                let arguments = tool.arguments.clone();
                self.emit(
                    ev,
                    "response.function_call_arguments.done",
                    json!({"item_id": item_id, "output_index": output_index, "name": name, "arguments": arguments}),
                );
                let item = function_call_item(&item_id, &call_id, &name, &arguments, "completed");
                self.emit(
                    ev,
                    "response.output_item.done",
                    json!({"output_index": output_index, "item": item.clone()}),
                );
                self.tools[ti].done_at = Some(self.output.len());
                self.output.push(item);
            }
        }
    }

    fn text_delta(&mut self, text: &str, ev: &mut Vec<SseEvent>) {
        if !matches!(self.open, Some(OpenItem::Message { .. })) {
            self.close_open(ev);
            let output_index = self.alloc_output();
            let id = new_id("msg_");
            self.emit(
                ev,
                "response.output_item.added",
                json!({"output_index": output_index, "item": message_item(&id, "in_progress", vec![])}),
            );
            self.emit(
                ev,
                "response.content_part.added",
                json!({"item_id": id, "output_index": output_index, "content_index": 0, "part": output_text_part("")}),
            );
            self.open = Some(OpenItem::Message {
                id,
                output_index,
                text: String::new(),
            });
        }
        let (id, output_index) = match &mut self.open {
            Some(OpenItem::Message {
                id,
                output_index,
                text: acc,
            }) => {
                acc.push_str(text);
                (id.clone(), *output_index)
            }
            _ => return,
        };
        self.emit(
            ev,
            "response.output_text.delta",
            json!({"item_id": id, "output_index": output_index, "content_index": 0, "delta": text, "logprobs": []}),
        );
    }

    fn reasoning_delta(&mut self, text: &str, ev: &mut Vec<SseEvent>) {
        if !matches!(self.open, Some(OpenItem::Reasoning { .. })) {
            self.close_open(ev);
            let output_index = self.alloc_output();
            let id = new_id("rs_");
            self.emit(
                ev,
                "response.output_item.added",
                json!({"output_index": output_index, "item": {"type": "reasoning", "id": id, "summary": []}}),
            );
            self.emit(
                ev,
                "response.reasoning_summary_part.added",
                json!({"item_id": id, "output_index": output_index, "summary_index": 0, "part": {"type": "summary_text", "text": ""}}),
            );
            self.open = Some(OpenItem::Reasoning {
                id,
                output_index,
                text: String::new(),
            });
        }
        let (id, output_index) = match &mut self.open {
            Some(OpenItem::Reasoning {
                id,
                output_index,
                text: acc,
            }) => {
                acc.push_str(text);
                (id.clone(), *output_index)
            }
            _ => return,
        };
        self.emit(
            ev,
            "response.reasoning_summary_text.delta",
            json!({"item_id": id, "output_index": output_index, "summary_index": 0, "delta": text}),
        );
    }

    fn start_tool(&mut self, ti: usize, ev: &mut Vec<SseEvent>) {
        self.close_open(ev);
        let output_index = self.alloc_output();
        let tool = &mut self.tools[ti];
        tool.output_index = Some(output_index);
        let call_id = tool.call_id.get_or_insert_with(|| new_id("call_")).clone();
        let item_id = tool.item_id.clone();
        let name = tool.name.clone().unwrap_or_default();
        let pending = tool.arguments.clone();
        self.emit(
            ev,
            "response.output_item.added",
            json!({"output_index": output_index, "item": function_call_item(&item_id, &call_id, &name, "", "in_progress")}),
        );
        if !pending.is_empty() {
            self.emit(
                ev,
                "response.function_call_arguments.delta",
                json!({"item_id": item_id, "output_index": output_index, "delta": pending}),
            );
        }
        self.open = Some(OpenItem::Tool(ti));
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// An OpenAI-style error body: `{"error":{"message","type","param","code"}}`.
pub fn error_body(status: u16, message: &str) -> Value {
    let (ty, code) = match status {
        400 | 413 | 422 => ("invalid_request_error", Value::Null),
        401 => ("authentication_error", json!("invalid_api_key")),
        402 => ("insufficient_quota", json!("insufficient_quota")),
        403 => ("permission_error", Value::Null),
        404 => ("not_found_error", json!("not_found")),
        429 => ("rate_limit_error", json!("rate_limit_exceeded")),
        _ => ("server_error", Value::Null),
    };
    json!({"error": {"message": message, "type": ty, "param": null, "code": code}})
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
                assert_eq!(data["type"], json!(name));
                (name, data)
            })
            .collect()
    }

    fn names(evs: &[(String, Value)]) -> Vec<&str> {
        evs.iter().map(|(n, _)| n.as_str()).collect()
    }

    fn assert_sequence(evs: &[(String, Value)]) {
        for (i, (_, d)) in evs.iter().enumerate() {
            assert_eq!(d["sequence_number"], json!(i as u64));
        }
    }

    fn chunk(delta: Value) -> Value {
        json!({"object": "chat.completion.chunk", "created": 1700000000, "choices": [{"index": 0, "delta": delta, "finish_reason": null}]})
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
    fn request_string_input() {
        let c = request_to_chat(&json!({
            "model": "gpt-x", "instructions": "be terse", "input": "hi",
            "max_output_tokens": 500, "temperature": 0.2, "top_p": 0.8,
            "reasoning": {"effort": "high", "summary": "auto"},
            "parallel_tool_calls": false, "store": false, "stream": true
        }))
        .unwrap();
        assert_eq!(c.model, "gpt-x");
        assert!(c.stream);
        assert_eq!(
            c.messages,
            json!([{"role": "system", "content": "be terse"}, {"role": "user", "content": "hi"}])
        );
        assert_eq!(c.params["max_tokens"], json!(500));
        assert_eq!(c.params["temperature"], json!(0.2));
        assert_eq!(c.params["top_p"], json!(0.8));
        assert_eq!(c.params["reasoning_effort"], json!("high"));
        assert_eq!(c.params["parallel_tool_calls"], json!(false));
        assert!(!c.params.contains_key("store"));
    }

    #[test]
    fn request_codex_style_items() {
        let c = request_to_chat(&json!({
            "model": "m",
            "instructions": "sys",
            "input": [
                {"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "dev rules"}]},
                {"type": "message", "role": "user", "content": [
                    {"type": "input_text", "text": "<env/>"},
                    {"type": "input_text", "text": "fix it"}
                ]},
                {"type": "reasoning", "id": "rs_1", "summary": [{"type": "summary_text", "text": "think"}], "encrypted_content": "xx"},
                {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Looking."}]},
                {"type": "function_call", "call_id": "call_1", "name": "shell", "arguments": "{\"cmd\":\"ls\"}"},
                {"type": "function_call", "call_id": "call_2", "name": "shell", "arguments": "{\"cmd\":\"pwd\"}"},
                {"type": "function_call_output", "call_id": "call_1", "output": "a.txt"},
                {"type": "function_call_output", "call_id": "call_2", "output": [{"type": "input_text", "text": "/home"}]},
                {"role": "user", "content": [{"type": "input_image", "image_url": "data:image/png;base64,AA", "detail": "low"}]}
            ],
            "tools": [{"type": "function", "name": "shell", "description": "Run", "parameters": {"type": "object", "properties": {"cmd": {"type": "string"}}}, "strict": false}],
            "tool_choice": "auto",
            "text": {"format": {"type": "json_schema", "name": "out", "schema": {"type": "object"}, "strict": true}, "verbosity": "low"}
        }))
        .unwrap();
        let msgs = c.messages.as_array().unwrap();
        assert_eq!(msgs.len(), 7);
        assert_eq!(msgs[0], json!({"role": "system", "content": "sys"}));
        assert_eq!(msgs[1], json!({"role": "system", "content": "dev rules"}));
        assert_eq!(
            msgs[2]["content"],
            json!([{"type": "text", "text": "<env/>"}, {"type": "text", "text": "fix it"}])
        );
        assert_eq!(msgs[3]["role"], "assistant");
        assert_eq!(msgs[3]["content"], "Looking.");
        assert_eq!(msgs[3]["tool_calls"].as_array().unwrap().len(), 2);
        assert_eq!(msgs[3]["tool_calls"][1]["id"], "call_2");
        assert_eq!(
            msgs[3]["tool_calls"][1]["function"]["arguments"],
            "{\"cmd\":\"pwd\"}"
        );
        assert_eq!(
            msgs[4],
            json!({"role": "tool", "tool_call_id": "call_1", "content": "a.txt"})
        );
        assert_eq!(
            msgs[5],
            json!({"role": "tool", "tool_call_id": "call_2", "content": "/home"})
        );
        assert_eq!(
            msgs[6]["content"],
            json!([{"type": "image_url", "image_url": {"url": "data:image/png;base64,AA", "detail": "low"}}])
        );
        assert_eq!(
            c.params["tools"],
            json!([{"type": "function", "function": {"name": "shell", "description": "Run", "parameters": {"type": "object", "properties": {"cmd": {"type": "string"}}}, "strict": false}}])
        );
        assert_eq!(c.params["tool_choice"], json!("auto"));
        assert_eq!(
            c.params["response_format"],
            json!({"type": "json_schema", "json_schema": {"name": "out", "schema": {"type": "object"}, "strict": true}})
        );
        assert_eq!(c.params["verbosity"], json!("low"));
    }

    #[test]
    fn request_function_call_without_preceding_message() {
        let c = request_to_chat(&json!({"model": "m", "input": [
            {"role": "user", "content": "go"},
            {"type": "function_call", "call_id": "c1", "name": "f", "arguments": "{}"},
            {"type": "function_call_output", "call_id": "c1", "output": "ok"},
            {"type": "function_call", "call_id": "c2", "name": "f", "arguments": "{}"}
        ]}))
        .unwrap();
        let msgs = c.messages.as_array().unwrap();
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[1]["content"], Value::Null);
        assert_eq!(msgs[1]["tool_calls"][0]["id"], "c1");
        assert_eq!(msgs[3]["tool_calls"][0]["id"], "c2");
    }

    #[test]
    fn request_tool_choice_function_and_json_object() {
        let c = request_to_chat(&json!({
            "model": "m", "input": "x",
            "tool_choice": {"type": "function", "name": "f"},
            "text": {"format": {"type": "json_object"}}
        }))
        .unwrap();
        assert_eq!(
            c.params["tool_choice"],
            json!({"type": "function", "function": {"name": "f"}})
        );
        assert_eq!(c.params["response_format"], json!({"type": "json_object"}));
    }

    #[test]
    fn request_errors() {
        let err = |v: Value| request_to_chat(&v).unwrap_err();
        assert!(matches!(err(json!(1)), FormatError::Invalid(_)));
        assert!(matches!(
            err(json!({"input": "x"})),
            FormatError::Invalid(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": "x", "previous_response_id": "resp_1"})),
            FormatError::Unsupported(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": "x", "tools": [{"type": "web_search"}]})),
            FormatError::Unsupported(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": [{"type": "item_reference", "id": "x"}]})),
            FormatError::Unsupported(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": [{"type": "local_shell_call"}]})),
            FormatError::Unsupported(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": [{"content": "no role or type"}]})),
            FormatError::Invalid(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": [{"type": "function_call", "name": "f"}]})),
            FormatError::Invalid(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": 5})),
            FormatError::Invalid(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": "x", "max_output_tokens": "big"})),
            FormatError::Invalid(_)
        ));
        assert!(matches!(
            err(json!({"model": "m", "input": "x", "tool_choice": {"type": "web_search_preview"}})),
            FormatError::Unsupported(_)
        ));
        // previous_response_id: null is fine.
        assert!(request_to_chat(
            &json!({"model": "m", "input": "x", "previous_response_id": null})
        )
        .is_ok());
    }

    // ---- response ----

    #[test]
    fn response_full() {
        let resp = json!({
            "id": "chatcmpl-1", "created": 1234,
            "choices": [{"index": 0, "finish_reason": "tool_calls", "message": {
                "role": "assistant", "content": "Running.", "reasoning_content": "plan",
                "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "f", "arguments": "{\"a\":1}"}}]
            }}],
            "usage": {"prompt_tokens": 50, "completion_tokens": 10, "total_tokens": 60,
                      "prompt_tokens_details": {"cached_tokens": 20}, "completion_tokens_details": {"reasoning_tokens": 3}}
        });
        let r = chat_to_response(&resp, "alias");
        assert_eq!(r["object"], "response");
        assert!(r["id"].as_str().unwrap().starts_with("resp_"));
        assert_eq!(r["status"], "completed");
        assert_eq!(r["model"], "alias");
        assert_eq!(r["created_at"], 1234);
        let out = r["output"].as_array().unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0]["type"], "reasoning");
        assert_eq!(out[0]["summary"][0]["text"], "plan");
        assert_eq!(out[1]["type"], "message");
        assert_eq!(out[1]["role"], "assistant");
        assert_eq!(out[1]["content"][0]["type"], "output_text");
        assert_eq!(out[1]["content"][0]["text"], "Running.");
        assert_eq!(out[2]["type"], "function_call");
        assert_eq!(out[2]["call_id"], "call_1");
        assert_eq!(out[2]["name"], "f");
        assert_eq!(out[2]["arguments"], "{\"a\":1}");
        assert_eq!(out[2]["status"], "completed");
        assert!(out[2]["id"].as_str().unwrap().starts_with("fc_"));
        assert_eq!(r["output_text"], "Running.");
        assert_eq!(
            r["usage"],
            json!({"input_tokens": 50, "input_tokens_details": {"cached_tokens": 20},
                   "output_tokens": 10, "output_tokens_details": {"reasoning_tokens": 3}, "total_tokens": 60})
        );
    }

    #[test]
    fn response_tool_only_and_incomplete() {
        let r = chat_to_response(
            &json!({"choices": [{"finish_reason": "tool_calls", "message": {"content": null,
                "tool_calls": [{"id": "c", "function": {"name": "f", "arguments": "{}"}}]}}]}),
            "m",
        );
        let out = r["output"].as_array().unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["type"], "function_call");

        let r = chat_to_response(
            &json!({"choices": [{"finish_reason": "length", "message": {"content": "trunc"}}]}),
            "m",
        );
        assert_eq!(r["status"], "incomplete");
        assert_eq!(
            r["incomplete_details"],
            json!({"reason": "max_output_tokens"})
        );

        let r = chat_to_response(&json!(null), "m");
        assert_eq!(r["status"], "completed");
        assert_eq!(r["output"][0]["content"][0]["text"], "");
    }

    // ---- stream ----

    #[test]
    fn stream_text_with_usage_chunk() {
        let mut s = ResponsesStream::new("alias");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&chunk(json!({"role": "assistant", "content": ""}))));
        out.extend(s.on_chunk(&chunk(json!({"content": "Hel"}))));
        out.extend(s.on_chunk(&chunk(json!({"content": "lo"}))));
        out.extend(s.on_chunk(&finish_chunk("stop")));
        out.extend(s.on_chunk(&usage_chunk()));
        out.extend(s.finish());
        assert!(s.finish().is_empty());
        let ev = events(&out);
        assert_sequence(&ev);
        assert_eq!(
            names(&ev),
            vec![
                "response.created",
                "response.in_progress",
                "response.output_item.added",
                "response.content_part.added",
                "response.output_text.delta",
                "response.output_text.delta",
                "response.output_text.done",
                "response.content_part.done",
                "response.output_item.done",
                "response.completed"
            ]
        );
        assert_eq!(ev[0].1["response"]["status"], "in_progress");
        assert_eq!(ev[0].1["response"]["id"], json!(s.id()));
        assert_eq!(ev[0].1["response"]["created_at"], 1700000000);
        let item_id = ev[2].1["item"]["id"].clone();
        assert_eq!(ev[4].1["item_id"], item_id);
        assert_eq!(ev[4].1["delta"], "Hel");
        assert_eq!(ev[6].1["text"], "Hello");
        assert_eq!(ev[8].1["item"]["status"], "completed");
        let done = &ev[9].1["response"];
        assert_eq!(done["status"], "completed");
        assert_eq!(done["output"][0]["content"][0]["text"], "Hello");
        assert_eq!(done["output_text"], "Hello");
        assert_eq!(done["usage"]["input_tokens"], 120);
        assert_eq!(done["usage"]["input_tokens_details"]["cached_tokens"], 100);
        assert_eq!(
            done["usage"]["output_tokens_details"]["reasoning_tokens"],
            4
        );
        assert_eq!(done["usage"]["total_tokens"], 150);
    }

    #[test]
    fn stream_reasoning_text_then_two_parallel_tools_split() {
        let mut s = ResponsesStream::new("m");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&chunk(json!({"reasoning_content": "think"}))));
        out.extend(s.on_chunk(&chunk(json!({"content": "Both."}))));
        out.extend(s.on_chunk(&chunk(json!({"tool_calls": [{"index": 0, "id": "call_a", "type": "function", "function": {"name": "w", "arguments": ""}}]}))));
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"c\":"}}]}),
        )));
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 0, "function": {"arguments": "1}"}}]}),
        )));
        out.extend(s.on_chunk(&chunk(json!({"tool_calls": [{"index": 1, "id": "call_b", "type": "function", "function": {"name": "w", "arguments": "{\"c\""}}]}))));
        out.extend(s.on_chunk(&chunk(
            json!({"tool_calls": [{"index": 1, "function": {"arguments": ":2}"}}]}),
        )));
        out.extend(s.on_chunk(&finish_chunk("tool_calls")));
        out.extend(s.on_chunk(&usage_chunk()));
        out.extend(s.finish());
        let ev = events(&out);
        assert_sequence(&ev);
        assert_eq!(
            names(&ev),
            vec![
                "response.created",
                "response.in_progress",
                "response.output_item.added",
                "response.reasoning_summary_part.added",
                "response.reasoning_summary_text.delta",
                "response.reasoning_summary_text.done",
                "response.reasoning_summary_part.done",
                "response.output_item.done",
                "response.output_item.added",
                "response.content_part.added",
                "response.output_text.delta",
                "response.output_text.done",
                "response.content_part.done",
                "response.output_item.done",
                "response.output_item.added",
                "response.function_call_arguments.delta",
                "response.function_call_arguments.delta",
                "response.function_call_arguments.done",
                "response.output_item.done",
                "response.output_item.added",
                "response.function_call_arguments.delta",
                "response.function_call_arguments.delta",
                "response.function_call_arguments.done",
                "response.output_item.done",
                "response.completed"
            ]
        );
        let added: Vec<_> = ev
            .iter()
            .filter(|(n, _)| n == "response.output_item.added")
            .map(|(_, d)| (d["output_index"].clone(), d["item"]["type"].clone()))
            .collect();
        assert_eq!(
            added,
            vec![
                (json!(0), json!("reasoning")),
                (json!(1), json!("message")),
                (json!(2), json!("function_call")),
                (json!(3), json!("function_call"))
            ]
        );
        assert_eq!(ev[14].1["item"]["call_id"], "call_a");
        assert_eq!(ev[14].1["item"]["status"], "in_progress");
        assert_eq!(ev[17].1["arguments"], "{\"c\":1}");
        assert_eq!(ev[22].1["arguments"], "{\"c\":2}");
        assert_eq!(ev[23].1["item"]["call_id"], "call_b");
        let done = &ev[24].1["response"];
        let output = done["output"].as_array().unwrap();
        assert_eq!(output.len(), 4);
        assert_eq!(output[2]["arguments"], "{\"c\":1}");
        assert_eq!(output[3]["arguments"], "{\"c\":2}");
        assert_eq!(output[3]["status"], "completed");
    }

    #[test]
    fn stream_length_is_incomplete() {
        let mut s = ResponsesStream::new("m");
        let mut out = s.on_chunk(&chunk(json!({"content": "abc"})));
        out.extend(s.on_chunk(&finish_chunk("length")));
        out.extend(s.finish());
        let ev = events(&out);
        let last = ev.last().unwrap();
        assert_eq!(last.0, "response.incomplete");
        assert_eq!(last.1["response"]["status"], "incomplete");
        assert_eq!(
            last.1["response"]["incomplete_details"]["reason"],
            "max_output_tokens"
        );
    }

    #[test]
    fn stream_odd_chunks_and_empty() {
        let mut s = ResponsesStream::new("m");
        let mut out = Vec::new();
        out.extend(s.on_chunk(&json!(null)));
        assert!(out.is_empty());
        out.extend(s.on_chunk(&json!({})));
        out.extend(s.on_chunk(&json!({"choices": [{"delta": {"tool_calls": [{"index": "x"}]}}]})));
        out.extend(s.on_chunk(&json!({"choices": [{"index": 0, "delta": {"content": 5}}]})));
        out.extend(s.finish());
        let ev = events(&out);
        assert_sequence(&ev);
        // The malformed tool fragment (no name) is surfaced at finish rather than lost.
        assert_eq!(ev.first().unwrap().0, "response.created");
        assert_eq!(ev.last().unwrap().0, "response.completed");

        let mut s = ResponsesStream::new("m");
        let ev = events(&s.finish());
        assert_eq!(
            names(&ev),
            vec![
                "response.created",
                "response.in_progress",
                "response.completed"
            ]
        );
        assert_eq!(ev[2].1["response"]["output"], json!([]));
    }

    #[test]
    fn stream_error_chunk_fails() {
        let mut s = ResponsesStream::new("m");
        let mut out = s.on_chunk(&chunk(json!({"content": "x"})));
        out.extend(s.on_chunk(&json!({"error": {"message": "boom"}})));
        out.extend(s.finish());
        let ev = events(&out);
        assert_sequence(&ev);
        let last = ev.last().unwrap();
        assert_eq!(last.0, "response.failed");
        assert_eq!(last.1["response"]["status"], "failed");
        assert_eq!(last.1["response"]["error"]["message"], "boom");
    }

    #[test]
    fn error_bodies() {
        let e = error_body(429, "slow");
        assert_eq!(e["error"]["type"], "rate_limit_error");
        assert_eq!(e["error"]["message"], "slow");
        assert_eq!(e["error"]["param"], Value::Null);
        assert_eq!(
            error_body(400, "x")["error"]["type"],
            "invalid_request_error"
        );
        assert_eq!(error_body(401, "x")["error"]["code"], "invalid_api_key");
        assert_eq!(error_body(503, "x")["error"]["type"], "server_error");
    }
}
