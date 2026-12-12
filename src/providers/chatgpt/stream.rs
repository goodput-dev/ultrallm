//! OpenAI Responses SSE → OpenAI `chat.completion.chunk` values, and chunk
//! aggregation into a non-streaming `chat.completion`.
//!
//! Event mapping:
//! - `response.created` → id / created timestamp
//! - `response.output_text.delta` → `delta.content`
//! - `response.refusal.delta` → `delta.refusal`
//! - `response.reasoning_summary_text.delta`, `response.reasoning_text.delta`
//!   → `delta.reasoning_content` (summary parts separated by a blank line)
//! - `response.output_item.added` (function_call) → `delta.tool_calls[i]`
//!   with id/name; `response.function_call_arguments.delta` → arguments
//!   fragment; `response.output_item.done` fills in arguments when no deltas
//!   were streamed
//! - `response.completed` / `response.incomplete` → finish chunk
//!   (`stop` / `tool_calls` / `length` / `content_filter`) then a usage chunk
//!   (`choices: []`)
//! - `response.failed` / `error` → `Err(ProviderError)`

use std::collections::{HashMap, VecDeque};
use std::pin::Pin;

use anyhow::Result;
use futures_util::{Stream, StreamExt};
use serde_json::{json, Map, Value};

use crate::providers::error::ProviderError;

const PROVIDER: &str = "chatgpt";

/// One server-sent event.
#[derive(Debug, Clone, PartialEq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Incremental SSE parser (handles `\n` and `\r\n`, multi-line `data:`,
/// comments, and events split across network chunks).
#[derive(Default)]
pub struct SseDecoder {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            self.line(&String::from_utf8_lossy(&line), &mut out);
        }
        out
    }

    /// Flush a trailing event not followed by a blank line.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let rest = String::from_utf8_lossy(&std::mem::take(&mut self.buf)).into_owned();
            self.line(rest.trim_end_matches('\r'), &mut out);
        }
        self.line("", &mut out);
        out
    }

    fn line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if !self.data.is_empty() {
                out.push(SseEvent {
                    event: self.event.take(),
                    data: std::mem::take(&mut self.data).join("\n"),
                });
            }
            self.event = None;
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            _ => {}
        }
    }
}

struct ToolState {
    index: usize,
    args_streamed: bool,
}

/// Stateful Responses-event → chat-chunk translator.
pub struct ResponsesToChat {
    id: String,
    model: String,
    created: i64,
    role_sent: bool,
    tools: HashMap<String, ToolState>,
    next_tool_index: usize,
    reasoning_parts_seen: usize,
    finished: bool,
}

impl ResponsesToChat {
    pub fn new(model: &str) -> Self {
        Self {
            id: format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()),
            model: model.to_string(),
            created: chrono::Utc::now().timestamp(),
            role_sent: false,
            tools: HashMap::new(),
            next_tool_index: 0,
            reasoning_parts_seen: 0,
            finished: false,
        }
    }

    /// True once `response.completed`/`response.incomplete` was seen.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    fn chunk(&mut self, mut delta: Map<String, Value>, finish_reason: Option<&str>) -> Value {
        if !self.role_sent {
            delta.insert("role".into(), json!("assistant"));
            self.role_sent = true;
        }
        json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": self.created,
            "model": self.model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish_reason}]
        })
    }

    fn delta(&mut self, key: &str, value: Value) -> Value {
        let mut d = Map::new();
        d.insert(key.into(), value);
        self.chunk(d, None)
    }

    fn tool_delta(&mut self, call: Value) -> Value {
        self.delta("tool_calls", json!([call]))
    }

    /// Translate one event payload (`data` parsed as JSON).
    pub fn on_event(&mut self, event: &Value) -> Result<Vec<Value>> {
        let kind = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut out = Vec::new();
        match kind {
            "response.created" | "response.in_progress" => {
                if let Some(r) = event.get("response") {
                    if let Some(id) = r.get("id").and_then(Value::as_str) {
                        self.id = id.to_string();
                    }
                    if let Some(c) = r.get("created_at").and_then(Value::as_i64) {
                        self.created = c;
                    }
                }
            }
            "response.output_text.delta" => {
                if let Some(d) = event.get("delta").and_then(Value::as_str) {
                    out.push(self.delta("content", json!(d)));
                }
            }
            "response.refusal.delta" => {
                if let Some(d) = event.get("delta").and_then(Value::as_str) {
                    out.push(self.delta("refusal", json!(d)));
                }
            }
            "response.reasoning_summary_part.added" => {
                if self.reasoning_parts_seen > 0 {
                    out.push(self.delta("reasoning_content", json!("\n\n")));
                }
                self.reasoning_parts_seen += 1;
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                if let Some(d) = event.get("delta").and_then(Value::as_str) {
                    out.push(self.delta("reasoning_content", json!(d)));
                }
            }
            "response.output_item.added" => {
                let item = event.get("item").unwrap_or(&Value::Null);
                if item.get("type").and_then(Value::as_str) == Some("function_call") {
                    out.push(self.start_tool(item));
                }
            }
            "response.function_call_arguments.delta" => {
                let item_id = event
                    .get("item_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let delta = event
                    .get("delta")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if let Some(state) = self.tools.get_mut(item_id) {
                    state.args_streamed = true;
                    let index = state.index;
                    if !delta.is_empty() {
                        out.push(
                            self.tool_delta(
                                json!({"index": index, "function": {"arguments": delta}}),
                            ),
                        );
                    }
                }
            }
            "response.output_item.done" => {
                let item = event.get("item").unwrap_or(&Value::Null);
                if item.get("type").and_then(Value::as_str) == Some("function_call") {
                    let key = tool_key(item);
                    if !self.tools.contains_key(&key) {
                        out.push(self.start_tool(item));
                    } else {
                        let state = &self.tools[&key];
                        let args = item
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or_default();
                        if !state.args_streamed && !args.is_empty() {
                            let index = state.index;
                            out.push(self.tool_delta(
                                json!({"index": index, "function": {"arguments": args}}),
                            ));
                        }
                    }
                    if let Some(s) = self.tools.get_mut(&key) {
                        s.args_streamed = true;
                    }
                }
            }
            "response.completed" | "response.incomplete" | "response.done" => {
                let response = event.get("response").unwrap_or(&Value::Null);
                let finish = if !self.tools.is_empty() {
                    "tool_calls"
                } else {
                    match response
                        .pointer("/incomplete_details/reason")
                        .and_then(Value::as_str)
                    {
                        Some("max_output_tokens") => "length",
                        Some("content_filter") => "content_filter",
                        _ if kind == "response.incomplete" => "length",
                        _ => "stop",
                    }
                };
                out.push(self.chunk(Map::new(), Some(finish)));
                if let Some(usage) = response.get("usage").filter(|u| u.is_object()) {
                    out.push(json!({
                        "id": self.id,
                        "object": "chat.completion.chunk",
                        "created": self.created,
                        "model": self.model,
                        "choices": [],
                        "usage": convert_usage(usage),
                    }));
                }
                self.finished = true;
            }
            "response.failed" => {
                let err = event.pointer("/response/error").unwrap_or(&Value::Null);
                return Err(stream_error(err).into());
            }
            "error" => {
                let err = event.get("error").unwrap_or(event);
                return Err(stream_error(err).into());
            }
            _ => {}
        }
        Ok(out)
    }

    fn start_tool(&mut self, item: &Value) -> Value {
        let index = self.next_tool_index;
        self.next_tool_index += 1;
        let args = item
            .get("arguments")
            .and_then(Value::as_str)
            .unwrap_or_default();
        self.tools.insert(
            tool_key(item),
            ToolState {
                index,
                args_streamed: !args.is_empty(),
            },
        );
        let call_id = item
            .get("call_id")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        self.tool_delta(json!({
            "index": index,
            "id": call_id,
            "type": "function",
            "function": {
                "name": item.get("name").and_then(Value::as_str).unwrap_or_default(),
                "arguments": args,
            }
        }))
    }
}

fn tool_key(item: &Value) -> String {
    item.get("id")
        .or_else(|| item.get("call_id"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Responses `usage` → Chat `usage`.
pub fn convert_usage(u: &Value) -> Value {
    let get = |p: &str| u.pointer(p).and_then(Value::as_i64).unwrap_or(0);
    let prompt = get("/input_tokens");
    let completion = get("/output_tokens");
    let total = u
        .get("total_tokens")
        .and_then(Value::as_i64)
        .unwrap_or(prompt + completion);
    json!({
        "prompt_tokens": prompt,
        "completion_tokens": completion,
        "total_tokens": total,
        "prompt_tokens_details": {"cached_tokens": get("/input_tokens_details/cached_tokens")},
        "completion_tokens_details": {"reasoning_tokens": get("/output_tokens_details/reasoning_tokens")},
    })
}

/// Map an in-stream Responses error object to a typed error.
fn stream_error(err: &Value) -> ProviderError {
    let code = err
        .get("code")
        .or_else(|| err.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let message = err
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("response failed")
        .to_string();
    match code {
        "rate_limit_exceeded" | "usage_limit_reached" | "slow_down" | "insufficient_quota" => {
            let retry_after = err
                .get("resets_in_seconds")
                .and_then(Value::as_f64)
                .map(|s| s.max(0.0).ceil() as u64)
                .or_else(|| retry_after_from_message(&message));
            ProviderError::RateLimited {
                provider: PROVIDER.into(),
                retry_after,
            }
        }
        "context_length_exceeded" => {
            ProviderError::RequestTooLarge(format!("{PROVIDER}: {message}"))
        }
        "server_is_overloaded" | "server_error" => {
            ProviderError::Unavailable(format!("{PROVIDER}: {message}"))
        }
        "invalid_api_key" | "token_expired" | "unauthorized" => {
            ProviderError::AuthFailed(format!("{PROVIDER}: {message}"))
        }
        _ => ProviderError::ApiError {
            provider: PROVIDER.into(),
            status: 502,
            message: format!("{code}: {message}"),
        },
    }
}

/// "… Please try again in 12.5s." → 13
fn retry_after_from_message(message: &str) -> Option<u64> {
    let lower = message.to_ascii_lowercase();
    let rest = &lower[lower.find("try again in")? + "try again in".len()..];
    let rest = rest.trim_start();
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let value: f64 = num.parse().ok()?;
    let unit = rest[num.len()..].trim_start();
    let secs = if unit.starts_with("ms") {
        value / 1000.0
    } else {
        value
    };
    Some(secs.max(0.0).ceil() as u64)
}

type ChunkStream = Pin<Box<dyn Stream<Item = Result<Value>> + Send>>;

/// Translate a ChatGPT/Codex Responses SSE response into OpenAI
/// `chat.completion.chunk` JSON values. The stream ends after the usage chunk;
/// an upstream that closes before `response.completed` yields an error.
pub fn chunk_stream(response: reqwest::Response, model: &str) -> ChunkStream {
    let bytes = response.bytes_stream().map(|r| {
        r.map(|b| b.to_vec()).map_err(|e| {
            anyhow::Error::from(ProviderError::NetworkError(format!("{PROVIDER}: {e}")))
        })
    });
    chunk_stream_from_bytes(bytes, model)
}

/// [`chunk_stream`] over any byte stream (testable without HTTP).
pub fn chunk_stream_from_bytes<S>(bytes: S, model: &str) -> ChunkStream
where
    S: Stream<Item = Result<Vec<u8>>> + Send + 'static,
{
    struct St<S> {
        bytes: Pin<Box<S>>,
        decoder: SseDecoder,
        tr: ResponsesToChat,
        queue: VecDeque<Result<Value>>,
        done: bool,
    }
    let state = St {
        bytes: Box::pin(bytes),
        decoder: SseDecoder::default(),
        tr: ResponsesToChat::new(model),
        queue: VecDeque::new(),
        done: false,
    };

    fn feed<S>(st: &mut St<S>, events: Vec<SseEvent>) {
        for ev in events {
            if st.done {
                return;
            }
            let data = ev.data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            let mut value: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(e) => {
                    st.queue.push_back(Err(ProviderError::ParseError(format!(
                        "{PROVIDER}: bad SSE data: {e}"
                    ))
                    .into()));
                    st.done = true;
                    return;
                }
            };
            if value.get("type").is_none() {
                if let (Some(name), Some(obj)) = (ev.event.as_ref(), value.as_object_mut()) {
                    obj.insert("type".into(), json!(name));
                }
            }
            match st.tr.on_event(&value) {
                Ok(chunks) => st.queue.extend(chunks.into_iter().map(Ok)),
                Err(e) => {
                    st.queue.push_back(Err(e));
                    st.done = true;
                    return;
                }
            }
            if st.tr.is_finished() {
                st.done = true;
            }
        }
    }

    Box::pin(futures_util::stream::unfold(state, |mut st| async move {
        loop {
            if let Some(item) = st.queue.pop_front() {
                return Some((item, st));
            }
            if st.done {
                return None;
            }
            match st.bytes.next().await {
                Some(Ok(b)) => {
                    let evs = st.decoder.push(&b);
                    feed(&mut st, evs);
                }
                Some(Err(e)) => {
                    st.done = true;
                    return Some((Err(e), st));
                }
                None => {
                    let evs = st.decoder.finish();
                    feed(&mut st, evs);
                    if !st.done {
                        st.done = true;
                        st.queue.push_back(Err(ProviderError::NetworkError(format!(
                            "{PROVIDER}: stream closed before response.completed"
                        ))
                        .into()));
                    }
                }
            }
        }
    }))
}

/// Fold chat chunks into a non-streaming `chat.completion` object.
pub async fn collect_chat_completion(mut chunks: ChunkStream) -> Result<Value> {
    let mut id = String::new();
    let mut model = String::new();
    let mut created = 0i64;
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut refusal = String::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    let mut finish_reason = Value::Null;
    let mut usage = Value::Null;

    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        if id.is_empty() {
            id = chunk["id"].as_str().unwrap_or_default().to_string();
            model = chunk["model"].as_str().unwrap_or_default().to_string();
            created = chunk["created"].as_i64().unwrap_or_default();
        }
        if let Some(u) = chunk.get("usage").filter(|u| u.is_object()) {
            usage = u.clone();
        }
        let Some(choice) = chunk.pointer("/choices/0") else {
            continue;
        };
        if let Some(f) = choice.get("finish_reason").filter(|f| !f.is_null()) {
            finish_reason = f.clone();
        }
        let delta = &choice["delta"];
        if let Some(s) = delta.get("content").and_then(Value::as_str) {
            content.push_str(s);
        }
        if let Some(s) = delta.get("reasoning_content").and_then(Value::as_str) {
            reasoning.push_str(s);
        }
        if let Some(s) = delta.get("refusal").and_then(Value::as_str) {
            refusal.push_str(s);
        }
        for tc in delta
            .get("tool_calls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let index = tc["index"].as_u64().unwrap_or(0) as usize;
            while tool_calls.len() <= index {
                tool_calls.push(json!({"id": "", "type": "function", "function": {"name": "", "arguments": ""}}));
            }
            let slot = &mut tool_calls[index];
            if let Some(v) = tc.get("id").and_then(Value::as_str) {
                slot["id"] = json!(v);
            }
            if let Some(v) = tc.pointer("/function/name").and_then(Value::as_str) {
                if !v.is_empty() {
                    slot["function"]["name"] = json!(v);
                }
            }
            if let Some(v) = tc.pointer("/function/arguments").and_then(Value::as_str) {
                let mut args = slot["function"]["arguments"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                args.push_str(v);
                slot["function"]["arguments"] = json!(args);
            }
        }
    }

    let mut message = Map::new();
    message.insert("role".into(), json!("assistant"));
    message.insert(
        "content".into(),
        if content.is_empty() && !tool_calls.is_empty() {
            Value::Null
        } else {
            json!(content)
        },
    );
    if !reasoning.is_empty() {
        message.insert("reasoning_content".into(), json!(reasoning));
    }
    if !refusal.is_empty() {
        message.insert("refusal".into(), json!(refusal));
    }
    if !tool_calls.is_empty() {
        message.insert("tool_calls".into(), Value::Array(tool_calls));
    }
    let mut out = json!({
        "id": id,
        "object": "chat.completion",
        "created": created,
        "model": model,
        "choices": [{"index": 0, "message": message, "finish_reason": finish_reason}],
    });
    if !usage.is_null() {
        out["usage"] = usage;
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod fixtures {
    /// Text + split-arguments function call + reasoning + usage.
    pub const TOOL_CALL: &str = concat!(
        "event: response.created\n",
        "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\",\"created_at\":1700000000}}\n\n",
        ": keep-alive\n\n",
        "event: response.reasoning_summary_part.added\n",
        "data: {\"type\":\"response.reasoning_summary_part.added\",\"summary_index\":0}\n\n",
        "event: response.reasoning_summary_text.delta\n",
        "data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"Thinking\"}\n\n",
        "event: response.reasoning_summary_part.added\n",
        "data: {\"type\":\"response.reasoning_summary_part.added\",\"summary_index\":1}\n\n",
        "event: response.reasoning_summary_text.delta\n",
        "data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"More\"}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Let me check.\"}\n\n",
        "event: response.output_item.added\n",
        "data: {\"type\":\"response.output_item.added\",\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_A\",\"name\":\"get_weather\",\"arguments\":\"\"}}\n\n",
        "event: response.function_call_arguments.delta\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"item_id\":\"fc_1\",\"delta\":\"{\\\"city\\\":\"}\n\n",
        "event: response.function_call_arguments.delta\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"item_id\":\"fc_1\",\"delta\":\"\\\"Paris\\\"}\"}\n\n",
        "event: response.output_item.done\n",
        "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_A\",\"name\":\"get_weather\",\"arguments\":\"{\\\"city\\\":\\\"Paris\\\"}\"}}\n\n",
        "event: response.output_item.done\n",
        "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"id\":\"fc_2\",\"call_id\":\"call_B\",\"name\":\"get_time\",\"arguments\":\"{}\"}}\n\n",
        "event: response.completed\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"status\":\"completed\",\"usage\":{\"input_tokens\":100,\"input_tokens_details\":{\"cached_tokens\":40},\"output_tokens\":20,\"output_tokens_details\":{\"reasoning_tokens\":5},\"total_tokens\":120}}}\n\n",
    );

    pub const TEXT: &str = concat!(
        "event: response.created\r\n",
        "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_2\",\"created_at\":1}}\r\n\r\n",
        "event: response.output_text.delta\r\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello\"}\r\n\r\n",
        "event: response.output_text.delta\r\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\", world\"}\r\n\r\n",
        "event: response.completed\r\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_2\",\"status\":\"completed\",\"usage\":{\"input_tokens\":3,\"output_tokens\":2}}}\r\n\r\n",
    );

    pub const FAILED: &str = concat!(
        "event: response.created\n",
        "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_3\"}}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"partial\"}\n\n",
        "event: response.failed\n",
        "data: {\"type\":\"response.failed\",\"response\":{\"id\":\"resp_3\",\"status\":\"failed\",\"error\":{\"code\":\"rate_limit_exceeded\",\"message\":\"Rate limit reached. Please try again in 1.5s.\"}}}\n\n",
    );

    pub const INCOMPLETE: &str = concat!(
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"cut\"}\n\n",
        "data: {\"type\":\"response.incomplete\",\"response\":{\"status\":\"incomplete\",\"incomplete_details\":{\"reason\":\"max_output_tokens\"}}}\n\n",
    );

    pub const TRUNCATED: &str =
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"cut\"}\n\n";
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    /// Split the fixture into awkward pieces to exercise buffering.
    fn byte_stream(s: &'static str, piece: usize) -> impl Stream<Item = Result<Vec<u8>>> + Send {
        let pieces: Vec<Result<Vec<u8>>> =
            s.as_bytes().chunks(piece).map(|c| Ok(c.to_vec())).collect();
        futures_util::stream::iter(pieces)
    }

    async fn run(s: &'static str, piece: usize) -> Vec<Result<Value>> {
        chunk_stream_from_bytes(byte_stream(s, piece), "gpt-5.5")
            .collect()
            .await
    }

    #[tokio::test]
    async fn tool_call_stream() {
        let chunks: Vec<Value> = run(TOOL_CALL, 7)
            .await
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert!(chunks
            .iter()
            .all(|c| c["id"] == "resp_1" && c["model"] == "gpt-5.5"));
        assert!(chunks
            .iter()
            .all(|c| c["object"] == "chat.completion.chunk"));
        let deltas: Vec<&Value> = chunks
            .iter()
            .filter_map(|c| c.pointer("/choices/0/delta"))
            .collect();
        assert_eq!(deltas[0]["role"], "assistant");
        assert_eq!(deltas[0]["reasoning_content"], "Thinking");
        assert_eq!(deltas[1]["reasoning_content"], "\n\n");
        assert_eq!(deltas[2]["reasoning_content"], "More");
        assert!(deltas[1].get("role").is_none());
        assert_eq!(deltas[3]["content"], "Let me check.");
        assert_eq!(
            deltas[4]["tool_calls"][0],
            json!({"index": 0, "id": "call_A", "type": "function", "function": {"name": "get_weather", "arguments": ""}})
        );
        assert_eq!(
            deltas[5]["tool_calls"][0],
            json!({"index": 0, "function": {"arguments": "{\"city\":"}})
        );
        assert_eq!(
            deltas[6]["tool_calls"][0]["function"]["arguments"],
            "\"Paris\"}"
        );
        // fc_2 only appeared in output_item.done: emitted whole.
        assert_eq!(deltas[7]["tool_calls"][0]["index"], 1);
        assert_eq!(deltas[7]["tool_calls"][0]["id"], "call_B");
        assert_eq!(deltas[7]["tool_calls"][0]["function"]["arguments"], "{}");
        assert_eq!(
            deltas.len(),
            9,
            "no duplicate args for fc_1 on output_item.done"
        );
        let finish = &chunks[chunks.len() - 2];
        assert_eq!(finish["choices"][0]["finish_reason"], "tool_calls");
        let usage = chunks.last().unwrap();
        assert_eq!(usage["choices"], json!([]));
        assert_eq!(
            usage["usage"],
            json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120,
                   "prompt_tokens_details": {"cached_tokens": 40},
                   "completion_tokens_details": {"reasoning_tokens": 5}})
        );
    }

    #[tokio::test]
    async fn aggregate_tool_call() {
        let s = chunk_stream_from_bytes(byte_stream(TOOL_CALL, 1000), "m");
        let c = collect_chat_completion(s).await.unwrap();
        assert_eq!(c["object"], "chat.completion");
        assert_eq!(c["id"], "resp_1");
        let m = &c["choices"][0]["message"];
        assert_eq!(m["content"], "Let me check.");
        assert_eq!(m["reasoning_content"], "Thinking\n\nMore");
        assert_eq!(
            m["tool_calls"][0]["function"]["arguments"],
            "{\"city\":\"Paris\"}"
        );
        assert_eq!(m["tool_calls"][1]["function"]["name"], "get_time");
        assert_eq!(c["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(c["usage"]["total_tokens"], 120);
    }

    #[tokio::test]
    async fn text_crlf_stream() {
        let s = chunk_stream_from_bytes(byte_stream(TEXT, 3), "m");
        let c = collect_chat_completion(s).await.unwrap();
        assert_eq!(c["choices"][0]["message"]["content"], "Hello, world");
        assert_eq!(c["choices"][0]["finish_reason"], "stop");
        assert_eq!(c["usage"]["total_tokens"], 5);
        assert_eq!(c["usage"]["prompt_tokens_details"]["cached_tokens"], 0);
    }

    #[tokio::test]
    async fn failure_is_typed() {
        let items = run(FAILED, 5).await;
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0].as_ref().unwrap()["choices"][0]["delta"]["content"],
            "partial"
        );
        let err = items[1].as_ref().unwrap_err();
        match err.downcast_ref::<ProviderError>() {
            Some(ProviderError::RateLimited {
                retry_after: Some(2),
                ..
            }) => {}
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn incomplete_and_truncated() {
        let items = run(INCOMPLETE, 64).await;
        assert_eq!(
            items.last().unwrap().as_ref().unwrap()["choices"][0]["finish_reason"],
            "length"
        );
        let items = run(TRUNCATED, 64).await;
        assert!(items.last().unwrap().is_err());
    }

    #[test]
    fn sse_decoder_multiline_and_comments() {
        let mut d = SseDecoder::default();
        let mut evs = d.push(b": hi\nevent: x\ndata: a\ndata: b\n\nda");
        evs.extend(d.push(b"ta: c"));
        evs.extend(d.finish());
        assert_eq!(
            evs,
            vec![
                SseEvent {
                    event: Some("x".into()),
                    data: "a\nb".into()
                },
                SseEvent {
                    event: None,
                    data: "c".into()
                },
            ]
        );
    }

    #[test]
    fn retry_message() {
        assert_eq!(
            retry_after_from_message("Please try again in 12.5s."),
            Some(13)
        );
        assert_eq!(retry_after_from_message("try again in 300ms"), Some(1));
        assert_eq!(retry_after_from_message("nope"), None);
    }
}
