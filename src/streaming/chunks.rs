//! Upstream streaming responses -> OpenAI `chat.completion.chunk` values.
//!
//! [`chunk_stream`] reads a provider's raw streaming HTTP response, frames it
//! (Server-Sent Events or NDJSON) and translates every event into OpenAI
//! chunk JSON:
//!
//! ```json
//! {"id", "object": "chat.completion.chunk", "created", "model",
//!  "choices": [{"index": 0, "delta": {"role"?, "content"?, "reasoning_content"?,
//!               "tool_calls"?: [{"index", "id"?, "type"?, "function": {"name"?, "arguments"?}}]},
//!               "finish_reason"}]}
//! ```
//!
//! followed, when the upstream reports token usage, by a final chunk with
//! `choices: []` and `usage` (OpenAI's `stream_options.include_usage` shape).
//!
//! Supported upstream formats, keyed by `ProviderTrait::get_provider_name()`:
//! - `anthropic`: native Messages API events (text, tool_use, thinking).
//! - `ollama`: native `/api/chat` NDJSON (or OpenAI SSE when served from `/v1`).
//! - `cloudflare`: Workers AI `/ai/run` SSE (`{"response": ...}`).
//! - `qianfan`: Baidu ERNIE SSE (`{"result": ..., "is_end": ...}`).
//! - `aleph_alpha`: `/complete` SSE (`stream_chunk` / `completion_summary`).
//! - everything else: OpenAI-compatible SSE, normalised (tool-call indices,
//!   `reasoning` -> `reasoning_content`, usage details). Events that are not
//!   OpenAI chunks produce an error instead of being dropped.
//! - `cohere`: Cohere v2 chat SSE (`content-delta`, `tool-call-*`, `message-end`).
//! - `bedrock`: ConverseStream AWS event-stream frames (binary, CRC-checked).
//! - `vertex_ai`: OpenAI SSE (Gemini via the OpenAI-compatible endpoint) or
//!   Anthropic events (Claude via streamRawPredict), detected from the first event.
//! - `sagemaker`, `replicate`, `watsonx`,
//!   `huggingface`, `oracle_oci`: rejected with an error (native formats that
//!   are not translated here).
//!
//! The stream ends after the upstream's terminal event (`message_stop`,
//! `[DONE]`, `done: true`, ...). Transport errors, upstream error events and
//! truncated streams surface as `Err` items, after which the stream ends.

use anyhow::{anyhow, Result};
use futures_util::Stream;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::pin::Pin;

use crate::providers::anthropic::{anthropic_usage_to_openai, map_stop_reason};

/// Providers whose streaming wire format is not translated here.
const UNSUPPORTED_NATIVE: &[&str] = &[
    "sagemaker",
    "replicate",
    "watsonx",
    "huggingface",
    "oracle_oci",
];

/// Translate a provider's streaming HTTP response into OpenAI
/// `chat.completion.chunk` JSON values. See the module docs for formats.
pub fn chunk_stream(
    provider: &str,
    response: reqwest::Response,
    model: &str,
) -> Pin<Box<dyn Stream<Item = Result<Value>> + Send>> {
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let (framing, translator) = match select_format(provider, &content_type, model) {
        Ok(f) => f,
        Err(e) => return Box::pin(futures_util::stream::once(async move { Err(e) })),
    };

    let state = ResponseState {
        provider: provider.to_string(),
        response,
        status_checked: false,
        framing,
        translator,
        queue: VecDeque::new(),
        finished: false,
    };

    Box::pin(futures_util::stream::unfold(state, |mut st| async move {
        loop {
            if let Some(item) = st.queue.pop_front() {
                return Some((item, st));
            }
            if st.finished {
                return None;
            }
            st.pump().await;
        }
    }))
}

/// Pick framing and translator for a provider / content type.
fn select_format(
    provider: &str,
    content_type: &str,
    model: &str,
) -> Result<(Framing, Box<dyn Translate>)> {
    let p = provider.to_ascii_lowercase();
    if UNSUPPORTED_NATIVE.contains(&p.as_str()) {
        return Err(anyhow!(
            "streaming translation for provider '{provider}' is not supported (native stream format)"
        ));
    }
    let sse = Framing::Sse(SseParser::default());
    Ok(match p.as_str() {
        "anthropic" => (sse, Box::new(AnthropicTranslator::new(model, None))),
        "cohere" => (sse, Box::new(CohereTranslator::new(model))),
        "vertex_ai" => (sse, Box::new(SniffTranslator::new(provider, model))),
        "bedrock" => (
            Framing::EventStream(crate::providers::bedrock::EventStreamDecoder::default()),
            Box::new(BedrockTranslator::new(model)),
        ),
        "ollama" if !content_type.contains("text/event-stream") => (
            Framing::Ndjson(LineBuffer::default()),
            Box::new(OllamaTranslator::new(model)),
        ),
        "cloudflare" => (
            sse,
            Box::new(TextTranslator::new(provider, model, TextFormat::Cloudflare)),
        ),
        "qianfan" => (
            sse,
            Box::new(TextTranslator::new(provider, model, TextFormat::Qianfan)),
        ),
        "aleph_alpha" => (
            sse,
            Box::new(TextTranslator::new(provider, model, TextFormat::AlephAlpha)),
        ),
        _ => (sse, Box::new(OpenAiTranslator::new(provider, model))),
    })
}

struct ResponseState {
    provider: String,
    response: reqwest::Response,
    status_checked: bool,
    framing: Framing,
    translator: Box<dyn Translate>,
    queue: VecDeque<Result<Value>>,
    finished: bool,
}

impl ResponseState {
    /// Read one network chunk and translate whatever events it completes.
    async fn pump(&mut self) {
        if !self.status_checked {
            self.status_checked = true;
            let status = self.response.status();
            if !status.is_success() {
                let body = match self.response.chunk().await {
                    Ok(Some(b)) => String::from_utf8_lossy(&b).into_owned(),
                    _ => String::new(),
                };
                self.fail(anyhow!(
                    "{} streaming request failed with status {}: {}",
                    self.provider,
                    status,
                    body
                ));
                return;
            }
        }

        let mut records = Vec::new();
        let at_eof = match self.response.chunk().await {
            Ok(Some(bytes)) => {
                self.framing.push(&bytes, &mut records);
                false
            }
            Ok(None) => {
                self.framing.finish(&mut records);
                true
            }
            Err(e) => {
                // Translate what arrived intact before reporting the error.
                self.deliver(records);
                if !self.finished {
                    self.fail(anyhow!("{} stream interrupted: {}", self.provider, e));
                }
                return;
            }
        };

        self.deliver(records);
        if at_eof && !self.finished {
            let mut out = Vec::new();
            let result = self.translator.finish(&mut out);
            self.queue.extend(out.into_iter().map(Ok));
            if let Err(e) = result {
                self.queue.push_back(Err(e));
            }
            self.finished = true;
        }
    }

    fn deliver(&mut self, records: Vec<Record>) {
        for record in records {
            if self.finished {
                return;
            }
            let mut out = Vec::new();
            let result = feed(
                self.translator.as_mut(),
                record.event.as_deref(),
                &record.data,
                &mut out,
            );
            self.queue.extend(out.into_iter().map(Ok));
            if let Err(e) = result {
                self.fail(e);
                return;
            }
            if self.translator.is_done() {
                self.finished = true;
            }
        }
    }

    fn fail(&mut self, e: anyhow::Error) {
        self.queue.push_back(Err(e));
        self.finished = true;
    }
}

// ---------------------------------------------------------------------------
// Framing
// ---------------------------------------------------------------------------

/// One framed upstream event: an SSE event or an NDJSON line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Record {
    pub event: Option<String>,
    pub data: String,
}

enum Framing {
    Sse(SseParser),
    Ndjson(LineBuffer),
    /// AWS event stream: each message becomes a record whose event is the
    /// `:event-type` header (or `error` for exceptions) and whose data is the payload.
    EventStream(crate::providers::bedrock::EventStreamDecoder),
}

impl Framing {
    fn push(&mut self, bytes: &[u8], out: &mut Vec<Record>) {
        match self {
            Framing::Sse(p) => p.push(bytes, out),
            Framing::Ndjson(lines) => {
                let mut buf = Vec::new();
                lines.push(bytes, &mut buf);
                out.extend(ndjson_records(buf));
            }
            Framing::EventStream(dec) => match dec.push(bytes) {
                Ok(msgs) => out.extend(msgs.into_iter().map(event_stream_record)),
                Err(e) => out.push(Record {
                    event: Some("error".into()),
                    data: e.to_string(),
                }),
            },
        }
    }

    fn finish(&mut self, out: &mut Vec<Record>) {
        match self {
            Framing::Sse(p) => p.finish(out),
            Framing::Ndjson(lines) => {
                let mut buf = Vec::new();
                lines.finish(&mut buf);
                out.extend(ndjson_records(buf));
            }
            Framing::EventStream(dec) => {
                if dec.has_partial() {
                    out.push(Record {
                        event: Some("error".into()),
                        data: "bedrock event stream ended inside a frame".into(),
                    });
                }
            }
        }
    }
}

fn event_stream_record(msg: crate::providers::bedrock::EventStreamMessage) -> Record {
    let payload = String::from_utf8_lossy(&msg.payload).into_owned();
    if msg.headers.get(":message-type").map(String::as_str) == Some("exception")
        || msg.headers.get(":message-type").map(String::as_str) == Some("error")
    {
        let kind = msg
            .headers
            .get(":exception-type")
            .or_else(|| msg.headers.get(":error-code"))
            .cloned()
            .unwrap_or_else(|| "exception".into());
        return Record {
            event: Some("error".into()),
            data: format!("{kind}: {payload}"),
        };
    }
    Record {
        event: msg.headers.get(":event-type").cloned(),
        data: payload,
    }
}

fn ndjson_records(lines: Vec<String>) -> impl Iterator<Item = Record> {
    lines
        .into_iter()
        .filter(|l| !l.trim().is_empty())
        .map(|data| Record { event: None, data })
}

/// Splits a byte stream into lines on LF, CRLF or lone CR, tolerating
/// separators and multi-byte characters split across network chunks.
#[derive(Default)]
pub(crate) struct LineBuffer {
    buf: Vec<u8>,
    scanned: usize,
    started: bool,
}

impl LineBuffer {
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<String>) {
        self.buf.extend_from_slice(bytes);
        let mut start = 0;
        let mut i = self.scanned;
        while i < self.buf.len() {
            match self.buf[i] {
                b'\n' => {
                    out.push(self.decode(start, i));
                    i += 1;
                    start = i;
                }
                b'\r' => {
                    if i + 1 == self.buf.len() {
                        break; // CR at the end: wait to see whether LF follows
                    }
                    out.push(self.decode(start, i));
                    i += if self.buf[i + 1] == b'\n' { 2 } else { 1 };
                    start = i;
                }
                _ => i += 1,
            }
        }
        self.buf.drain(..start);
        self.scanned = i - start;
    }

    pub fn finish(&mut self, out: &mut Vec<String>) {
        if self.buf.last() == Some(&b'\r') {
            self.buf.pop();
        }
        if !self.buf.is_empty() {
            let len = self.buf.len();
            out.push(self.decode(0, len));
        }
        self.buf.clear();
        self.scanned = 0;
    }

    fn decode(&mut self, start: usize, end: usize) -> String {
        let mut bytes = &self.buf[start..end];
        if !self.started {
            self.started = true;
            bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        }
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Server-Sent Events parser (WHATWG semantics: `event:`/`data:` fields,
/// multi-line data joined with `\n`, `:` comments ignored, blank line
/// dispatches). A trailing event without a final blank line is dispatched at
/// end of stream.
#[derive(Default)]
pub(crate) struct SseParser {
    lines: LineBuffer,
    event: Option<String>,
    data: Option<String>,
}

impl SseParser {
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<Record>) {
        let mut lines = Vec::new();
        self.lines.push(bytes, &mut lines);
        for line in lines {
            self.line(&line, out);
        }
    }

    pub fn finish(&mut self, out: &mut Vec<Record>) {
        let mut lines = Vec::new();
        self.lines.finish(&mut lines);
        for line in lines {
            self.line(&line, out);
        }
        self.dispatch(out);
    }

    fn line(&mut self, line: &str, out: &mut Vec<Record>) {
        if line.is_empty() {
            self.dispatch(out);
            return;
        }
        if line.starts_with(':') {
            return; // comment / keepalive
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => match &mut self.data {
                Some(d) => {
                    d.push('\n');
                    d.push_str(value);
                }
                None => self.data = Some(value.to_string()),
            },
            _ => {} // id, retry, unknown fields
        }
    }

    fn dispatch(&mut self, out: &mut Vec<Record>) {
        let event = self.event.take();
        if let Some(data) = self.data.take() {
            out.push(Record { event, data });
        }
    }
}

// ---------------------------------------------------------------------------
// Translation
// ---------------------------------------------------------------------------

/// Stateful translator from upstream events to OpenAI chunks.
pub(crate) trait Translate: Send {
    /// Handle one parsed upstream JSON event.
    fn value(&mut self, event: Option<&str>, v: Value, out: &mut Vec<Value>) -> Result<()>;
    /// Handle a `[DONE]` sentinel.
    fn done_marker(&mut self, out: &mut Vec<Value>) -> Result<()> {
        self.finish(out)
    }
    /// End of upstream data: flush, or report a truncated stream.
    fn finish(&mut self, out: &mut Vec<Value>) -> Result<()>;
    /// Whether the terminal event has been seen.
    fn is_done(&self) -> bool;
}

/// Feed one framed record (raw data string) to a translator.
pub(crate) fn feed(
    t: &mut dyn Translate,
    event: Option<&str>,
    data: &str,
    out: &mut Vec<Value>,
) -> Result<()> {
    let trimmed = data.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed == "[DONE]" {
        return t.done_marker(out);
    }
    let values = match parse_payloads(trimmed) {
        Ok(v) => v,
        Err(_) if event == Some("error") => {
            return Err(anyhow!("upstream stream error: {}", snippet(trimmed)))
        }
        Err(e) => return Err(e),
    };
    for v in values {
        t.value(event, v, out)?;
        if t.is_done() {
            break;
        }
    }
    Ok(())
}

/// Parse an event payload: one JSON document, or (for servers that omit the
/// blank line between events) one JSON document per line.
fn parse_payloads(data: &str) -> Result<Vec<Value>> {
    if let Ok(v) = serde_json::from_str::<Value>(data) {
        return Ok(vec![v]);
    }
    let mut values = Vec::new();
    for line in data.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let line = line
            .strip_prefix("data:")
            .map(str::trim_start)
            .unwrap_or(line);
        if line == "[DONE]" {
            continue;
        }
        values.push(
            serde_json::from_str(line)
                .map_err(|e| anyhow!("invalid JSON in stream event ({e}): {}", snippet(data)))?,
        );
    }
    if values.is_empty() {
        return Err(anyhow!("invalid JSON in stream event: {}", snippet(data)));
    }
    Ok(values)
}

fn snippet(s: &str) -> String {
    if s.chars().count() <= 200 {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(200).collect::<String>())
    }
}

/// id / created / model shared by every chunk of one response.
struct ChunkMeta {
    id: String,
    created: i64,
    model: String,
}

impl ChunkMeta {
    fn new(model: &str, id: Option<String>) -> Self {
        Self {
            id: id.unwrap_or_else(|| format!("chatcmpl-{}", uuid::Uuid::new_v4().simple())),
            created: chrono::Utc::now().timestamp(),
            model: model.to_string(),
        }
    }

    fn chunk(&self, delta: Value, finish_reason: Option<&str>) -> Value {
        json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": self.created,
            "model": self.model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish_reason}]
        })
    }

    fn usage_chunk(&self, usage: Value) -> Value {
        json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": self.created,
            "model": self.model,
            "choices": [],
            "usage": usage
        })
    }
}

fn openai_usage(prompt: u64, completion: u64, cached: u64) -> Value {
    json!({
        "prompt_tokens": prompt,
        "completion_tokens": completion,
        "total_tokens": prompt + completion,
        "prompt_tokens_details": {"cached_tokens": cached}
    })
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

// ----- Anthropic ------------------------------------------------------------

/// Anthropic Messages API stream events -> OpenAI chunks.
pub(crate) struct AnthropicTranslator {
    meta: ChunkMeta,
    keep_id: bool,
    /// content block index -> OpenAI tool_call index
    tool_blocks: HashMap<u64, usize>,
    next_tool: usize,
    usage: Map<String, Value>,
    finish: Option<&'static str>,
    done: bool,
}

impl AnthropicTranslator {
    /// `id`: fixed chunk id; when `None` the upstream message id is used.
    pub fn new(model: &str, id: Option<String>) -> Self {
        Self {
            keep_id: id.is_some(),
            meta: ChunkMeta::new(model, id),
            tool_blocks: HashMap::new(),
            next_tool: 0,
            usage: Map::new(),
            finish: None,
            done: false,
        }
    }

    fn absorb_usage(&mut self, usage: Option<&Value>) {
        if let Some(Value::Object(u)) = usage {
            for (k, v) in u {
                if !v.is_null() {
                    self.usage.insert(k.clone(), v.clone());
                }
            }
        }
    }

    fn emit_usage(&self, out: &mut Vec<Value>) {
        if !self.usage.is_empty() {
            let usage = anthropic_usage_to_openai(&Value::Object(self.usage.clone()));
            out.push(self.meta.usage_chunk(usage));
        }
    }
}

impl Translate for AnthropicTranslator {
    fn value(&mut self, event: Option<&str>, v: Value, out: &mut Vec<Value>) -> Result<()> {
        let kind = str_of(&v, "type").or(event).unwrap_or("");
        match kind {
            "message_start" => {
                let message = v.get("message").unwrap_or(&Value::Null);
                if !self.keep_id {
                    if let Some(id) = str_of(message, "id") {
                        self.meta.id = id.to_string();
                    }
                }
                self.absorb_usage(message.get("usage"));
                out.push(
                    self.meta
                        .chunk(json!({"role": "assistant", "content": ""}), None),
                );
            }
            "content_block_start" => {
                let index = v.get("index").and_then(Value::as_u64).unwrap_or(0);
                let block = v.get("content_block").unwrap_or(&Value::Null);
                match str_of(block, "type") {
                    Some("text") => {
                        if let Some(t) = str_of(block, "text").filter(|t| !t.is_empty()) {
                            out.push(self.meta.chunk(json!({ "content": t }), None));
                        }
                    }
                    Some("thinking") => {
                        if let Some(t) = str_of(block, "thinking").filter(|t| !t.is_empty()) {
                            out.push(self.meta.chunk(json!({ "reasoning_content": t }), None));
                        }
                    }
                    Some("redacted_thinking") => {
                        let data = block.get("data").cloned().unwrap_or(Value::Null);
                        out.push(self.meta.chunk(
                            json!({"thinking_blocks": [{"type": "redacted_thinking", "data": data}]}),
                            None,
                        ));
                    }
                    Some("tool_use") => {
                        let n = self.next_tool;
                        self.next_tool += 1;
                        self.tool_blocks.insert(index, n);
                        let arguments = match block.get("input") {
                            Some(Value::Object(o)) if !o.is_empty() => {
                                Value::Object(o.clone()).to_string()
                            }
                            _ => String::new(),
                        };
                        out.push(self.meta.chunk(
                            json!({"tool_calls": [{
                                "index": n,
                                "id": str_of(block, "id").unwrap_or(""),
                                "type": "function",
                                "function": {"name": str_of(block, "name").unwrap_or(""), "arguments": arguments}
                            }]}),
                            None,
                        ));
                    }
                    _ => {} // server_tool_use, web_search_tool_result, ...
                }
            }
            "content_block_delta" => {
                let index = v.get("index").and_then(Value::as_u64).unwrap_or(0);
                let delta = v.get("delta").unwrap_or(&Value::Null);
                match str_of(delta, "type") {
                    Some("text_delta") => {
                        if let Some(t) = str_of(delta, "text").filter(|t| !t.is_empty()) {
                            out.push(self.meta.chunk(json!({ "content": t }), None));
                        }
                    }
                    Some("input_json_delta") => {
                        if let (Some(n), Some(p)) = (
                            self.tool_blocks.get(&index),
                            str_of(delta, "partial_json").filter(|p| !p.is_empty()),
                        ) {
                            out.push(self.meta.chunk(
                                json!({"tool_calls": [{"index": n, "function": {"arguments": p}}]}),
                                None,
                            ));
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(t) = str_of(delta, "thinking").filter(|t| !t.is_empty()) {
                            out.push(self.meta.chunk(json!({ "reasoning_content": t }), None));
                        }
                    }
                    Some("signature_delta") => {
                        if let Some(sig) = str_of(delta, "signature") {
                            out.push(self.meta.chunk(
                                json!({"thinking_blocks": [{"type": "thinking", "thinking": "", "signature": sig}]}),
                                None,
                            ));
                        }
                    }
                    _ => {} // citations_delta, ...
                }
            }
            "message_delta" => {
                self.absorb_usage(v.get("usage"));
                let stop = v.get("delta").and_then(|d| str_of(d, "stop_reason"));
                if let Some(stop) = stop {
                    let finish = map_stop_reason(Some(stop));
                    self.finish = Some(finish);
                    out.push(self.meta.chunk(json!({}), Some(finish)));
                }
            }
            "message_stop" => {
                self.emit_usage(out);
                self.done = true;
            }
            "error" => {
                let err = v.get("error").unwrap_or(&v);
                return Err(anyhow!(
                    "anthropic stream error ({}): {}",
                    str_of(err, "type").unwrap_or("error"),
                    str_of(err, "message").unwrap_or(&err.to_string())
                ));
            }
            _ => {} // ping, content_block_stop, future events
        }
        Ok(())
    }

    fn finish(&mut self, out: &mut Vec<Value>) -> Result<()> {
        if self.done {
            return Ok(());
        }
        self.done = true;
        if self.finish.is_some() {
            self.emit_usage(out);
            Ok(())
        } else {
            Err(anyhow!(
                "anthropic stream ended before message_stop (truncated response)"
            ))
        }
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

// ----- OpenAI-compatible ----------------------------------------------------

/// OpenAI-compatible SSE chunks, normalised.
pub(crate) struct OpenAiTranslator {
    provider: String,
    meta: ChunkMeta,
    /// (choice index, tool call id) -> tool call index, for upstreams that omit `index`
    tool_ids: HashMap<(u64, String), u64>,
    next_tool: HashMap<u64, u64>,
    last_tool: HashMap<u64, u64>,
    saw_finish: bool,
    done: bool,
}

impl OpenAiTranslator {
    pub fn new(provider: &str, model: &str) -> Self {
        Self {
            provider: provider.to_string(),
            meta: ChunkMeta::new(model, None),
            tool_ids: HashMap::new(),
            next_tool: HashMap::new(),
            last_tool: HashMap::new(),
            saw_finish: false,
            done: false,
        }
    }

    fn normalize_tool_call(&mut self, choice: u64, call: &mut Value) {
        let Some(obj) = call.as_object_mut() else {
            return;
        };
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from);
        let index = match obj.get("index").and_then(Value::as_u64) {
            Some(i) => {
                if let Some(id) = &id {
                    self.tool_ids.insert((choice, id.clone()), i);
                }
                let next = self.next_tool.entry(choice).or_insert(0);
                *next = (*next).max(i + 1);
                i
            }
            None => match &id {
                Some(id) => match self.tool_ids.get(&(choice, id.clone())) {
                    Some(i) => *i,
                    None => {
                        let next = self.next_tool.entry(choice).or_insert(0);
                        let i = *next;
                        *next += 1;
                        self.tool_ids.insert((choice, id.clone()), i);
                        i
                    }
                },
                None => self.last_tool.get(&choice).copied().unwrap_or(0),
            },
        };
        self.last_tool.insert(choice, index);
        obj.insert("index".into(), json!(index));
        if id.is_some() && !obj.contains_key("type") {
            obj.insert("type".into(), json!("function"));
        }
        if let Some(Value::Object(f)) = obj.get_mut("function") {
            match f.get("arguments") {
                Some(Value::String(_)) | None | Some(Value::Null) => {}
                Some(other) => {
                    let s = other.to_string();
                    f.insert("arguments".into(), json!(s));
                }
            }
        }
    }
}

/// Normalise an OpenAI-style usage object in place.
fn normalize_usage(usage: &mut Value) {
    let Some(u) = usage.as_object_mut() else {
        return;
    };
    let get = |u: &Map<String, Value>, k: &str| u.get(k).and_then(Value::as_u64);
    let prompt = get(u, "prompt_tokens").unwrap_or(0);
    let completion = get(u, "completion_tokens").unwrap_or(0);
    u.entry("prompt_tokens").or_insert(json!(prompt));
    u.entry("completion_tokens").or_insert(json!(completion));
    u.entry("total_tokens")
        .or_insert(json!(prompt + completion));
    // DeepSeek reports cache hits outside prompt_tokens_details.
    let cache_hit = get(u, "prompt_cache_hit_tokens");
    let details = u
        .entry("prompt_tokens_details")
        .or_insert_with(|| json!({}));
    if details.is_null() {
        *details = json!({});
    }
    if let Some(d) = details.as_object_mut() {
        if !d.contains_key("cached_tokens") {
            d.insert("cached_tokens".into(), json!(cache_hit.unwrap_or(0)));
        }
    }
}

impl Translate for OpenAiTranslator {
    fn value(&mut self, _event: Option<&str>, mut v: Value, out: &mut Vec<Value>) -> Result<()> {
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            let msg = str_of(err, "message")
                .map(String::from)
                .unwrap_or_else(|| err.to_string());
            return Err(anyhow!("{} stream error: {}", self.provider, msg));
        }
        let Some(obj) = v.as_object_mut() else {
            return Err(anyhow!(
                "unrecognized {} stream event: {}",
                self.provider,
                snippet(&v.to_string())
            ));
        };

        // Groq reports usage under x_groq.
        if !obj.get("usage").is_some_and(Value::is_object) {
            if let Some(u) = obj.get("x_groq").and_then(|x| x.get("usage")).cloned() {
                obj.insert("usage".into(), u);
            }
        }
        let has_usage = obj.get("usage").is_some_and(Value::is_object);
        let Some(Value::Array(choices)) = obj.get_mut("choices") else {
            if has_usage {
                obj.insert("choices".into(), json!([]));
            } else {
                return Err(anyhow!(
                    "unrecognized {} stream event (not an OpenAI chat.completion.chunk): {}",
                    self.provider,
                    snippet(&v.to_string())
                ));
            }
            return self.value(None, v, out);
        };

        let mut choices = std::mem::take(choices);
        for (pos, choice) in choices.iter_mut().enumerate() {
            let Some(c) = choice.as_object_mut() else {
                continue;
            };
            let index = c.get("index").and_then(Value::as_u64).unwrap_or(pos as u64);
            c.insert("index".into(), json!(index));
            if !c.contains_key("delta") {
                let delta = c.remove("message").unwrap_or_else(|| json!({}));
                c.insert("delta".into(), delta);
            }
            if !c.get("finish_reason").is_some_and(|f| !f.is_null()) {
                c.insert("finish_reason".into(), Value::Null);
            } else {
                self.saw_finish = true;
            }
            let Some(delta) = c.get_mut("delta").and_then(Value::as_object_mut) else {
                continue;
            };
            if let Some(reasoning) = delta.remove("reasoning") {
                if reasoning.is_string()
                    && !delta.get("reasoning_content").is_some_and(Value::is_string)
                {
                    delta.insert("reasoning_content".into(), reasoning);
                }
            }
            if let Some(Value::Array(calls)) = delta.get_mut("tool_calls") {
                let mut calls = std::mem::take(calls);
                for call in calls.iter_mut() {
                    self.normalize_tool_call(index, call);
                }
                delta.insert("tool_calls".into(), Value::Array(calls));
            }
        }
        let empty = choices.is_empty();
        obj.insert("choices".into(), Value::Array(choices));

        if empty && !has_usage {
            return Ok(()); // e.g. Azure prompt_filter_results preamble
        }
        if let Some(usage) = obj.get_mut("usage") {
            if usage.is_object() {
                normalize_usage(usage);
            } else {
                obj.remove("usage");
            }
        }

        match obj.get("id").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => self.meta.id = id.to_string(),
            _ => {
                obj.insert("id".into(), json!(self.meta.id));
            }
        }
        obj.insert("object".into(), json!("chat.completion.chunk"));
        if !obj.get("created").is_some_and(Value::is_number) {
            obj.insert("created".into(), json!(self.meta.created));
        }
        if !obj
            .get("model")
            .is_some_and(|m| m.as_str().is_some_and(|s| !s.is_empty()))
        {
            obj.insert("model".into(), json!(self.meta.model));
        }
        out.push(v);
        Ok(())
    }

    fn done_marker(&mut self, _out: &mut Vec<Value>) -> Result<()> {
        self.done = true;
        Ok(())
    }

    fn finish(&mut self, _out: &mut Vec<Value>) -> Result<()> {
        if self.done || self.saw_finish {
            self.done = true;
            return Ok(());
        }
        self.done = true;
        Err(anyhow!(
            "{} stream ended before completion (no finish_reason or [DONE])",
            self.provider
        ))
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

// ----- Vertex (OpenAI or Anthropic, by first event) -----------------------------

/// Picks the Anthropic translator when the first event is `message_start`,
/// else the OpenAI-compatible one.
pub(crate) struct SniffTranslator {
    provider: String,
    model: String,
    inner: Option<Box<dyn Translate>>,
}

impl SniffTranslator {
    pub fn new(provider: &str, model: &str) -> Self {
        Self {
            provider: provider.to_string(),
            model: model.to_string(),
            inner: None,
        }
    }
}

impl Translate for SniffTranslator {
    fn value(&mut self, event: Option<&str>, v: Value, out: &mut Vec<Value>) -> Result<()> {
        if self.inner.is_none() {
            let anthropic =
                event == Some("message_start") || str_of(&v, "type") == Some("message_start");
            self.inner = Some(if anthropic {
                Box::new(AnthropicTranslator::new(&self.model, None))
            } else {
                Box::new(OpenAiTranslator::new(&self.provider, &self.model))
            });
        }
        self.inner.as_mut().unwrap().value(event, v, out)
    }

    fn done_marker(&mut self, out: &mut Vec<Value>) -> Result<()> {
        match self.inner.as_mut() {
            Some(t) => t.done_marker(out),
            None => Err(anyhow!("{} stream ended before any event", self.provider)),
        }
    }

    fn finish(&mut self, out: &mut Vec<Value>) -> Result<()> {
        match self.inner.as_mut() {
            Some(t) => t.finish(out),
            None => Err(anyhow!("{} stream ended before any event", self.provider)),
        }
    }

    fn is_done(&self) -> bool {
        self.inner.as_ref().is_some_and(|t| t.is_done())
    }
}

// ----- Cohere v2 ---------------------------------------------------------------

/// Cohere v2 chat SSE events -> OpenAI chunks.
pub(crate) struct CohereTranslator {
    meta: ChunkMeta,
    started: bool,
    tool_index: Option<usize>,
    next_tool: usize,
    done: bool,
}

impl CohereTranslator {
    pub fn new(model: &str) -> Self {
        Self {
            meta: ChunkMeta::new(model, None),
            started: false,
            tool_index: None,
            next_tool: 0,
            done: false,
        }
    }

    fn start(&mut self, out: &mut Vec<Value>) {
        if !self.started {
            self.started = true;
            out.push(
                self.meta
                    .chunk(json!({"role": "assistant", "content": ""}), None),
            );
        }
    }
}

impl Translate for CohereTranslator {
    fn value(&mut self, event: Option<&str>, v: Value, out: &mut Vec<Value>) -> Result<()> {
        let kind = str_of(&v, "type").or(event).unwrap_or("");
        match kind {
            "message-start" | "content-start" | "content-end" | "tool-plan-delta"
            | "tool-call-end" | "citation-start" | "citation-end" => {
                self.start(out);
            }
            "content-delta" => {
                self.start(out);
                if let Some(t) = v
                    .pointer("/delta/message/content/text")
                    .and_then(Value::as_str)
                {
                    out.push(self.meta.chunk(json!({ "content": t }), None));
                }
            }
            "tool-call-start" => {
                self.start(out);
                let call = v
                    .pointer("/delta/message/tool_calls")
                    .cloned()
                    .unwrap_or(Value::Null);
                let index = self.next_tool;
                self.next_tool += 1;
                self.tool_index = Some(index);
                out.push(self.meta.chunk(
                    json!({"tool_calls": [{
                        "index": index,
                        "id": call.get("id").cloned().unwrap_or(json!("")),
                        "type": "function",
                        "function": {
                            "name": call.pointer("/function/name").cloned().unwrap_or(json!("")),
                            "arguments": call.pointer("/function/arguments").and_then(Value::as_str).unwrap_or(""),
                        }
                    }]}),
                    None,
                ));
            }
            "tool-call-delta" => {
                if let (Some(index), Some(args)) = (
                    self.tool_index,
                    v.pointer("/delta/message/tool_calls/function/arguments")
                        .and_then(Value::as_str),
                ) {
                    out.push(self.meta.chunk(
                        json!({"tool_calls": [{"index": index, "function": {"arguments": args}}]}),
                        None,
                    ));
                }
            }
            "message-end" => {
                self.start(out);
                let reason = v.pointer("/delta/finish_reason").and_then(Value::as_str);
                let finish = crate::providers::cohere::map_cohere_finish_reason(reason);
                out.push(self.meta.chunk(json!({}), Some(finish)));
                if let Some(u) = v.pointer("/delta/usage") {
                    out.push(
                        self.meta
                            .usage_chunk(crate::providers::cohere::cohere_usage_to_openai(u)),
                    );
                }
                self.done = true;
            }
            _ => {
                return Err(anyhow!(
                    "unrecognized cohere stream event: {}",
                    snippet(&v.to_string())
                ))
            }
        }
        Ok(())
    }

    fn finish(&mut self, _out: &mut Vec<Value>) -> Result<()> {
        if self.done {
            return Ok(());
        }
        self.done = true;
        Err(anyhow!(
            "cohere stream ended before message-end (truncated response)"
        ))
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

// ----- Bedrock ConverseStream ---------------------------------------------------

/// Bedrock ConverseStream events -> OpenAI chunks.
pub(crate) struct BedrockTranslator {
    meta: ChunkMeta,
    started: bool,
    /// contentBlockIndex -> OpenAI tool_call index
    tool_blocks: HashMap<u64, usize>,
    next_tool: usize,
    stopped: bool,
    done: bool,
}

impl BedrockTranslator {
    pub fn new(model: &str) -> Self {
        Self {
            meta: ChunkMeta::new(model, None),
            started: false,
            tool_blocks: HashMap::new(),
            next_tool: 0,
            stopped: false,
            done: false,
        }
    }

    fn start(&mut self, out: &mut Vec<Value>) {
        if !self.started {
            self.started = true;
            out.push(
                self.meta
                    .chunk(json!({"role": "assistant", "content": ""}), None),
            );
        }
    }
}

impl Translate for BedrockTranslator {
    fn value(&mut self, event: Option<&str>, v: Value, out: &mut Vec<Value>) -> Result<()> {
        let block = v
            .get("contentBlockIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        match event.unwrap_or("") {
            "messageStart" | "contentBlockStop" => self.start(out),
            "contentBlockStart" => {
                self.start(out);
                if let Some(tu) = v.pointer("/start/toolUse") {
                    let index = self.next_tool;
                    self.next_tool += 1;
                    self.tool_blocks.insert(block, index);
                    out.push(self.meta.chunk(
                        json!({"tool_calls": [{
                            "index": index,
                            "id": tu.get("toolUseId").cloned().unwrap_or(json!("")),
                            "type": "function",
                            "function": {"name": tu.get("name").cloned().unwrap_or(json!("")), "arguments": ""}
                        }]}),
                        None,
                    ));
                }
            }
            "contentBlockDelta" => {
                self.start(out);
                let delta = v.get("delta").cloned().unwrap_or(Value::Null);
                if let Some(t) = delta.get("text").and_then(Value::as_str) {
                    out.push(self.meta.chunk(json!({ "content": t }), None));
                } else if let Some(args) = delta.pointer("/toolUse/input").and_then(Value::as_str) {
                    let index = self.tool_blocks.get(&block).copied().unwrap_or(0);
                    out.push(self.meta.chunk(
                        json!({"tool_calls": [{"index": index, "function": {"arguments": args}}]}),
                        None,
                    ));
                } else if let Some(r) = delta
                    .pointer("/reasoningContent/text")
                    .and_then(Value::as_str)
                {
                    out.push(self.meta.chunk(json!({ "reasoning_content": r }), None));
                }
            }
            "messageStop" => {
                self.start(out);
                let finish = crate::providers::bedrock::map_converse_stop_reason(
                    v.get("stopReason").and_then(Value::as_str),
                );
                out.push(self.meta.chunk(json!({}), Some(finish)));
                self.stopped = true;
            }
            "metadata" => {
                if let Some(u) = v.get("usage") {
                    out.push(
                        self.meta
                            .usage_chunk(crate::providers::bedrock::converse_usage_to_openai(u)),
                    );
                }
                if self.stopped {
                    self.done = true;
                }
            }
            other => {
                return Err(anyhow!(
                    "unrecognized bedrock stream event '{other}': {}",
                    snippet(&v.to_string())
                ))
            }
        }
        Ok(())
    }

    fn finish(&mut self, _out: &mut Vec<Value>) -> Result<()> {
        let stopped = self.stopped;
        self.done = true;
        if stopped {
            Ok(())
        } else {
            Err(anyhow!(
                "bedrock stream ended before messageStop (truncated response)"
            ))
        }
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

// ----- Ollama NDJSON ----------------------------------------------------------

/// Ollama native `/api/chat` (and `/api/generate`) NDJSON -> OpenAI chunks.
pub(crate) struct OllamaTranslator {
    meta: ChunkMeta,
    started: bool,
    tool_calls: usize,
    done: bool,
}

impl OllamaTranslator {
    pub fn new(model: &str) -> Self {
        Self {
            meta: ChunkMeta::new(model, None),
            started: false,
            tool_calls: 0,
            done: false,
        }
    }
}

impl Translate for OllamaTranslator {
    fn value(&mut self, _event: Option<&str>, v: Value, out: &mut Vec<Value>) -> Result<()> {
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            let msg = err
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| err.to_string());
            return Err(anyhow!("ollama stream error: {msg}"));
        }
        let message = v.get("message");
        let content = message
            .and_then(|m| str_of(m, "content"))
            .or_else(|| str_of(&v, "response"));
        let thinking = message
            .and_then(|m| str_of(m, "thinking"))
            .or_else(|| str_of(&v, "thinking"));
        let done = v.get("done").and_then(Value::as_bool);
        if content.is_none() && thinking.is_none() && done.is_none() {
            return Err(anyhow!(
                "unrecognized ollama stream event: {}",
                snippet(&v.to_string())
            ));
        }

        if !self.started {
            self.started = true;
            out.push(
                self.meta
                    .chunk(json!({"role": "assistant", "content": ""}), None),
            );
        }
        if let Some(t) = thinking.filter(|t| !t.is_empty()) {
            out.push(self.meta.chunk(json!({ "reasoning_content": t }), None));
        }
        if let Some(t) = content.filter(|t| !t.is_empty()) {
            out.push(self.meta.chunk(json!({ "content": t }), None));
        }
        if let Some(Value::Array(calls)) = message.and_then(|m| m.get("tool_calls")) {
            for call in calls {
                let f = call.get("function").unwrap_or(&Value::Null);
                let arguments = match f.get("arguments") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => "{}".to_string(),
                    Some(other) => other.to_string(),
                };
                let id = str_of(call, "id")
                    .map(String::from)
                    .unwrap_or_else(|| format!("call_{}", uuid::Uuid::new_v4().simple()));
                out.push(self.meta.chunk(
                    json!({"tool_calls": [{
                        "index": self.tool_calls,
                        "id": id,
                        "type": "function",
                        "function": {"name": str_of(f, "name").unwrap_or(""), "arguments": arguments}
                    }]}),
                    None,
                ));
                self.tool_calls += 1;
            }
        }
        if done == Some(true) {
            let finish = if self.tool_calls > 0 {
                "tool_calls"
            } else if str_of(&v, "done_reason") == Some("length") {
                "length"
            } else {
                "stop"
            };
            out.push(self.meta.chunk(json!({}), Some(finish)));
            let prompt = v.get("prompt_eval_count").and_then(Value::as_u64);
            let completion = v.get("eval_count").and_then(Value::as_u64);
            if prompt.is_some() || completion.is_some() {
                out.push(self.meta.usage_chunk(openai_usage(
                    prompt.unwrap_or(0),
                    completion.unwrap_or(0),
                    0,
                )));
            }
            self.done = true;
        }
        Ok(())
    }

    fn finish(&mut self, _out: &mut Vec<Value>) -> Result<()> {
        if self.done {
            return Ok(());
        }
        self.done = true;
        Err(anyhow!(
            "ollama stream ended before done:true (truncated response)"
        ))
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

// ----- Simple native text streams -------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum TextFormat {
    /// Cloudflare Workers AI: `{"response": "..", "usage"?}` ... `[DONE]`
    Cloudflare,
    /// Baidu Qianfan: `{"result": "..", "is_end": bool, "usage"?}`
    Qianfan,
    /// Aleph Alpha `/complete`: `stream_chunk` / `stream_summary` / `completion_summary`
    AlephAlpha,
}

/// Text-only native streams (no tool calls).
pub(crate) struct TextTranslator {
    provider: String,
    format: TextFormat,
    meta: ChunkMeta,
    started: bool,
    finish: Option<String>,
    usage: Option<Value>,
    done: bool,
}

impl TextTranslator {
    pub fn new(provider: &str, model: &str, format: TextFormat) -> Self {
        Self {
            provider: provider.to_string(),
            format,
            meta: ChunkMeta::new(model, None),
            started: false,
            finish: None,
            usage: None,
            done: false,
        }
    }

    fn text(&mut self, t: &str, out: &mut Vec<Value>) {
        if !self.started {
            self.started = true;
            out.push(
                self.meta
                    .chunk(json!({"role": "assistant", "content": ""}), None),
            );
        }
        if !t.is_empty() {
            out.push(self.meta.chunk(json!({ "content": t }), None));
        }
    }

    fn complete(&mut self, out: &mut Vec<Value>) {
        if self.done {
            return;
        }
        self.text("", out);
        let finish = self.finish.clone().unwrap_or_else(|| "stop".to_string());
        out.push(self.meta.chunk(json!({}), Some(&finish)));
        if let Some(mut usage) = self.usage.take() {
            normalize_usage(&mut usage);
            out.push(self.meta.usage_chunk(usage));
        }
        self.done = true;
    }

    fn unrecognized(&self, v: &Value) -> anyhow::Error {
        anyhow!(
            "unrecognized {} stream event: {}",
            self.provider,
            snippet(&v.to_string())
        )
    }
}

impl Translate for TextTranslator {
    fn value(&mut self, _event: Option<&str>, v: Value, out: &mut Vec<Value>) -> Result<()> {
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            return Err(anyhow!("{} stream error: {}", self.provider, err));
        }
        match self.format {
            TextFormat::Cloudflare => {
                if let Some(Value::Array(errors)) = v.get("errors") {
                    if !errors.is_empty() {
                        return Err(anyhow!(
                            "{} stream error: {}",
                            self.provider,
                            Value::Array(errors.clone())
                        ));
                    }
                }
                let usage = v.get("usage").filter(|u| u.is_object()).cloned();
                let text = str_of(&v, "response");
                if text.is_none() && usage.is_none() {
                    return Err(self.unrecognized(&v));
                }
                if usage.is_some() {
                    self.usage = usage;
                }
                if let Some(t) = text {
                    self.text(t, out);
                }
            }
            TextFormat::Qianfan => {
                if let Some(code) = v.get("error_code").filter(|c| !c.is_null()) {
                    return Err(anyhow!(
                        "{} stream error {}: {}",
                        self.provider,
                        code,
                        str_of(&v, "error_msg").unwrap_or("")
                    ));
                }
                let Some(text) = str_of(&v, "result") else {
                    return Err(self.unrecognized(&v));
                };
                self.text(text, out);
                if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
                    self.usage = Some(u.clone());
                }
                if let Some(f) =
                    str_of(&v, "finish_reason").filter(|f| !f.is_empty() && *f != "normal")
                {
                    self.finish = Some(if f == "length" {
                        "length".into()
                    } else {
                        "stop".into()
                    });
                }
                if v.get("is_end").and_then(Value::as_bool) == Some(true) {
                    self.complete(out);
                }
            }
            TextFormat::AlephAlpha => match str_of(&v, "type") {
                Some("stream_chunk") => {
                    let t = str_of(&v, "completion").unwrap_or("");
                    self.text(t, out);
                }
                Some("stream_summary") => {
                    let reason = str_of(&v, "finish_reason").unwrap_or("");
                    self.finish = Some(if reason == "maximum_tokens" {
                        "length".into()
                    } else {
                        "stop".into()
                    });
                }
                Some("completion_summary") => {
                    let prompt = v
                        .get("num_tokens_prompt_total")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let completion = v
                        .get("num_tokens_generated")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    self.usage = Some(openai_usage(prompt, completion, 0));
                    self.complete(out);
                }
                _ => return Err(self.unrecognized(&v)),
            },
        }
        Ok(())
    }

    fn done_marker(&mut self, out: &mut Vec<Value>) -> Result<()> {
        self.complete(out);
        Ok(())
    }

    fn finish(&mut self, out: &mut Vec<Value>) -> Result<()> {
        if self.done {
            return Ok(());
        }
        if self.finish.is_some() {
            self.complete(out);
            return Ok(());
        }
        self.done = true;
        Err(anyhow!(
            "{} stream ended before completion (truncated response)",
            self.provider
        ))
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

// ---------------------------------------------------------------------------
// Translating already-parsed event values (used by the StreamAdapter impls)
// ---------------------------------------------------------------------------

/// Run a translator over a stream of already-parsed upstream event values
/// (string items are treated as raw SSE `data` payloads).
pub(crate) fn translate_values(
    translator: Box<dyn Translate>,
    input: Pin<Box<dyn Stream<Item = Result<Value>> + Send>>,
) -> Pin<Box<dyn Stream<Item = Result<Value>> + Send>> {
    use futures_util::StreamExt;

    struct St {
        input: Pin<Box<dyn Stream<Item = Result<Value>> + Send>>,
        translator: Box<dyn Translate>,
        queue: VecDeque<Result<Value>>,
        finished: bool,
    }

    let state = St {
        input,
        translator,
        queue: VecDeque::new(),
        finished: false,
    };
    Box::pin(futures_util::stream::unfold(state, |mut st| async move {
        loop {
            if let Some(item) = st.queue.pop_front() {
                return Some((item, st));
            }
            if st.finished {
                return None;
            }
            let mut out = Vec::new();
            let result = match st.input.next().await {
                Some(Ok(Value::String(s))) => feed(st.translator.as_mut(), None, &s, &mut out),
                Some(Ok(v)) => st.translator.value(None, v, &mut out),
                Some(Err(e)) => Err(e),
                None => {
                    st.finished = true;
                    st.translator.finish(&mut out)
                }
            };
            st.queue.extend(out.into_iter().map(Ok));
            if let Err(e) = result {
                st.queue.push_back(Err(e));
                st.finished = true;
            }
            if st.translator.is_done() {
                st.finished = true;
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sse_records(input: &[&[u8]]) -> Vec<Record> {
        let mut p = SseParser::default();
        let mut out = Vec::new();
        for chunk in input {
            p.push(chunk, &mut out);
        }
        p.finish(&mut out);
        out
    }

    fn run(t: &mut dyn Translate, records: &[Record]) -> (Vec<Value>, Option<String>) {
        let mut out = Vec::new();
        for r in records {
            if let Err(e) = feed(t, r.event.as_deref(), &r.data, &mut out) {
                return (out, Some(e.to_string()));
            }
            if t.is_done() {
                return (out, None);
            }
        }
        let err = t.finish(&mut out).err().map(|e| e.to_string());
        (out, err)
    }

    #[test]
    fn sse_parser_handles_crlf_comments_multiline_and_splits() {
        let recs = sse_records(&[
            b": keepalive\r\nevent: a\r\nda",
            b"ta: {\"x\":\r",
            b"\ndata: 1}\r\n\r\n",
            b"data:no-space\n\ndata: tail",
        ]);
        assert_eq!(
            recs,
            vec![
                Record {
                    event: Some("a".into()),
                    data: "{\"x\":\n1}".into()
                },
                Record {
                    event: None,
                    data: "no-space".into()
                },
                Record {
                    event: None,
                    data: "tail".into()
                },
            ]
        );
    }

    #[test]
    fn sse_parser_lone_cr_and_utf8_split() {
        let text = "data: h\u{e9}llo\r\rdata: x\n\n";
        let bytes = text.as_bytes();
        // split inside the two-byte é
        let split = text.find('\u{e9}').unwrap() + 1;
        let recs = sse_records(&[&bytes[..split], &bytes[split..]]);
        assert_eq!(recs[0].data, "h\u{e9}llo");
        assert_eq!(recs[1].data, "x");
    }

    #[test]
    fn line_buffer_strips_bom() {
        let mut lb = LineBuffer::default();
        let mut out = Vec::new();
        lb.push(b"\xEF\xBB\xBFdata: 1\n", &mut out);
        assert_eq!(out, vec!["data: 1".to_string()]);
    }

    #[test]
    fn anthropic_unknown_and_ping_events_are_ignored() {
        let mut t = AnthropicTranslator::new("m", Some("fixed".into()));
        let recs = vec![
            Record { event: Some("message_start".into()), data: r#"{"type":"message_start","message":{"id":"msg_1","usage":{"input_tokens":5,"output_tokens":1}}}"#.into() },
            Record { event: Some("ping".into()), data: r#"{"type":"ping"}"#.into() },
            Record { event: None, data: r#"{"type":"some_future_event"}"#.into() },
            Record { event: None, data: r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":9}}"#.into() },
        ];
        let (out, err) = run(&mut t, &recs);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(out[0]["id"], "fixed");
        assert_eq!(out[1]["choices"][0]["finish_reason"], "stop");
        // EOF after message_delta without message_stop still yields usage.
        assert_eq!(out[2]["usage"]["prompt_tokens"], 5);
        assert_eq!(out[2]["usage"]["completion_tokens"], 9);
    }

    #[test]
    fn anthropic_truncated_stream_is_an_error() {
        let mut t = AnthropicTranslator::new("m", None);
        let recs = vec![Record {
            event: None,
            data: r#"{"type":"message_start","message":{"id":"msg_1"}}"#.into(),
        }];
        let (_, err) = run(&mut t, &recs);
        assert!(err.unwrap().contains("truncated"));
    }

    #[test]
    fn openai_missing_tool_indices_are_assigned() {
        let mut t = OpenAiTranslator::new("google_ai_studio", "gemini");
        let recs = vec![
            Record { event: None, data: r#"{"choices":[{"delta":{"role":"assistant","tool_calls":[{"id":"a","function":{"name":"f","arguments":{"x":1}}},{"id":"b","function":{"name":"g","arguments":"{}"}}]}}]}"#.into() },
            Record { event: None, data: r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#.into() },
        ];
        let (out, err) = run(&mut t, &recs);
        assert!(err.is_none(), "{err:?}");
        let calls = &out[0]["choices"][0]["delta"]["tool_calls"];
        assert_eq!(calls[0]["index"], 0);
        assert_eq!(calls[0]["type"], "function");
        assert_eq!(calls[0]["function"]["arguments"], "{\"x\":1}");
        assert_eq!(calls[1]["index"], 1);
        assert_eq!(out[0]["object"], "chat.completion.chunk");
        assert_eq!(out[0]["model"], "gemini");
        assert_eq!(out[0]["choices"][0]["index"], 0);
    }

    #[test]
    fn openai_reasoning_alias_and_groq_usage() {
        let mut t = OpenAiTranslator::new("groq", "m");
        let recs = vec![
            Record { event: None, data: r#"{"id":"c1","choices":[{"index":0,"delta":{"reasoning":"think"},"finish_reason":null}]}"#.into() },
            Record { event: None, data: r#"{"id":"c1","choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"x_groq":{"usage":{"prompt_tokens":3,"completion_tokens":4,"total_tokens":7}}}"#.into() },
            Record { event: None, data: "[DONE]".into() },
        ];
        let (out, err) = run(&mut t, &recs);
        assert!(err.is_none());
        assert_eq!(out[0]["choices"][0]["delta"]["reasoning_content"], "think");
        assert!(out[0]["choices"][0]["delta"].get("reasoning").is_none());
        assert_eq!(out[1]["usage"]["total_tokens"], 7);
        assert_eq!(out[1]["usage"]["prompt_tokens_details"]["cached_tokens"], 0);
    }

    #[test]
    fn openai_rejects_non_chunk_events() {
        let mut t = OpenAiTranslator::new("mystery", "m");
        let (_, err) = run(
            &mut t,
            &[Record {
                event: None,
                data: r#"{"token":{"text":"hi"}}"#.into(),
            }],
        );
        assert!(err.unwrap().contains("unrecognized mystery stream event"));
    }

    #[test]
    fn openai_without_done_or_finish_is_truncated() {
        let mut t = OpenAiTranslator::new("openai", "m");
        let (_, err) = run(
            &mut t,
            &[Record {
                event: None,
                data: r#"{"choices":[{"index":0,"delta":{"content":"a"}}]}"#.into(),
            }],
        );
        assert!(err.unwrap().contains("ended before completion"));
    }

    #[test]
    fn concatenated_data_lines_without_blank_separator() {
        let mut t = OpenAiTranslator::new("openai", "m");
        let data = "{\"choices\":[{\"index\":0,\"delta\":{\"content\":\"a\"}}]}\n{\"choices\":[{\"index\":0,\"delta\":{\"content\":\"b\"},\"finish_reason\":\"stop\"}]}";
        let (out, err) = run(
            &mut t,
            &[Record {
                event: None,
                data: data.into(),
            }],
        );
        assert!(err.is_none());
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn ollama_ndjson() {
        let mut t = OllamaTranslator::new("llama3");
        let recs: Vec<Record> = [
            r#"{"model":"llama3","message":{"role":"assistant","content":"","thinking":"hmm"},"done":false}"#,
            r#"{"model":"llama3","message":{"role":"assistant","content":"Hi"},"done":false}"#,
            r#"{"model":"llama3","message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"f","arguments":{"a":1}}}]},"done":false}"#,
            r#"{"model":"llama3","message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","prompt_eval_count":12,"eval_count":6}"#,
        ]
        .iter()
        .map(|d| Record { event: None, data: d.to_string() })
        .collect();
        let (out, err) = run(&mut t, &recs);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(out[0]["choices"][0]["delta"]["role"], "assistant");
        assert_eq!(out[1]["choices"][0]["delta"]["reasoning_content"], "hmm");
        assert_eq!(out[2]["choices"][0]["delta"]["content"], "Hi");
        let call = &out[3]["choices"][0]["delta"]["tool_calls"][0];
        assert_eq!(call["function"]["arguments"], "{\"a\":1}");
        assert!(call["id"].as_str().unwrap().starts_with("call_"));
        assert_eq!(out[4]["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(out[5]["usage"]["total_tokens"], 18);
        assert!(t.is_done());
    }

    #[test]
    fn ollama_error_line() {
        let mut t = OllamaTranslator::new("m");
        let (_, err) = run(
            &mut t,
            &[Record {
                event: None,
                data: r#"{"error":"model not found"}"#.into(),
            }],
        );
        assert!(err.unwrap().contains("model not found"));
    }

    #[test]
    fn cloudflare_qianfan_aleph_alpha() {
        let mut t = TextTranslator::new("cloudflare", "m", TextFormat::Cloudflare);
        let recs: Vec<Record> = [
            r#"{"response":"Hel","p":"x"}"#,
            r#"{"response":"lo"}"#,
            r#"{"response":"","usage":{"prompt_tokens":2,"completion_tokens":2,"total_tokens":4}}"#,
            "[DONE]",
        ]
        .iter()
        .map(|d| Record {
            event: None,
            data: d.to_string(),
        })
        .collect();
        let (out, err) = run(&mut t, &recs);
        assert!(err.is_none());
        let text: String = out
            .iter()
            .filter_map(|c| c["choices"][0]["delta"]["content"].as_str())
            .collect();
        assert_eq!(text, "Hello");
        assert_eq!(out[out.len() - 2]["choices"][0]["finish_reason"], "stop");
        assert_eq!(out.last().unwrap()["usage"]["total_tokens"], 4);

        let mut t = TextTranslator::new("qianfan", "m", TextFormat::Qianfan);
        let recs: Vec<Record> = [
            r#"{"result":"A","is_end":false}"#,
            r#"{"result":"B","is_end":true,"usage":{"prompt_tokens":1,"completion_tokens":2,"total_tokens":3}}"#,
        ]
        .iter()
        .map(|d| Record { event: None, data: d.to_string() })
        .collect();
        let (out, err) = run(&mut t, &recs);
        assert!(err.is_none());
        assert_eq!(out.last().unwrap()["usage"]["completion_tokens"], 2);

        let mut t = TextTranslator::new("aleph_alpha", "m", TextFormat::AlephAlpha);
        let recs: Vec<Record> = [
            r#"{"type":"stream_chunk","index":0,"completion":"Hi"}"#,
            r#"{"type":"stream_summary","index":0,"finish_reason":"maximum_tokens"}"#,
            r#"{"type":"completion_summary","num_tokens_prompt_total":4,"num_tokens_generated":1}"#,
        ]
        .iter()
        .map(|d| Record {
            event: None,
            data: d.to_string(),
        })
        .collect();
        let (out, err) = run(&mut t, &recs);
        assert!(err.is_none());
        assert_eq!(out[out.len() - 2]["choices"][0]["finish_reason"], "length");
        assert_eq!(out.last().unwrap()["usage"]["prompt_tokens"], 4);
    }

    #[test]
    fn unsupported_native_providers_error() {
        assert!(select_format("sagemaker", "", "m").is_err());
        assert!(select_format("vertex_ai", "text/event-stream", "m").is_ok());
        assert!(select_format("bedrock", "", "m").is_ok());
        assert!(select_format("cohere", "text/event-stream", "m").is_ok());
        assert!(select_format("groq", "text/event-stream", "m").is_ok());
    }

    fn recs(items: &[(&str, &str)]) -> Vec<Record> {
        items
            .iter()
            .map(|(e, d)| Record {
                event: Some(e.to_string()),
                data: d.to_string(),
            })
            .collect()
    }

    #[test]
    fn cohere_v2_stream() {
        let mut t = CohereTranslator::new("command-r");
        let (out, err) = run(
            &mut t,
            &recs(&[
                (
                    "message-start",
                    r#"{"type":"message-start","id":"x","delta":{"message":{"role":"assistant"}}}"#,
                ),
                (
                    "content-start",
                    r#"{"type":"content-start","index":0,"delta":{"message":{"content":{"type":"text","text":""}}}}"#,
                ),
                (
                    "content-delta",
                    r#"{"type":"content-delta","index":0,"delta":{"message":{"content":{"text":"Hel"}}}}"#,
                ),
                (
                    "content-delta",
                    r#"{"type":"content-delta","index":0,"delta":{"message":{"content":{"text":"lo"}}}}"#,
                ),
                (
                    "tool-call-start",
                    r#"{"type":"tool-call-start","index":1,"delta":{"message":{"tool_calls":{"id":"t1","type":"function","function":{"name":"f","arguments":""}}}}}"#,
                ),
                (
                    "tool-call-delta",
                    r#"{"type":"tool-call-delta","index":1,"delta":{"message":{"tool_calls":{"function":{"arguments":"{\"a\":1}"}}}}}"#,
                ),
                ("tool-call-end", r#"{"type":"tool-call-end","index":1}"#),
                (
                    "message-end",
                    r#"{"type":"message-end","delta":{"finish_reason":"TOOL_CALL","usage":{"tokens":{"input_tokens":5,"output_tokens":3}}}}"#,
                ),
            ]),
        );
        assert!(err.is_none(), "{err:?}");
        let text: String = out
            .iter()
            .filter_map(|c| {
                c.pointer("/choices/0/delta/content")
                    .and_then(Value::as_str)
            })
            .collect();
        assert_eq!(text, "Hello");
        assert!(out.iter().any(
            |c| c.pointer("/choices/0/delta/tool_calls/0/function/arguments")
                == Some(&json!("{\"a\":1}"))
        ));
        assert_eq!(
            out[out.len() - 2]["choices"][0]["finish_reason"],
            "tool_calls"
        );
        assert_eq!(out.last().unwrap()["usage"]["prompt_tokens"], 5);
        assert!(t.is_done());
    }

    #[test]
    fn bedrock_converse_stream() {
        let mut t = BedrockTranslator::new("anthropic.claude");
        let (out, err) = run(
            &mut t,
            &recs(&[
                ("messageStart", r#"{"role":"assistant"}"#),
                (
                    "contentBlockDelta",
                    r#"{"contentBlockIndex":0,"delta":{"text":"Hi "}}"#,
                ),
                (
                    "contentBlockDelta",
                    r#"{"contentBlockIndex":0,"delta":{"text":"there"}}"#,
                ),
                ("contentBlockStop", r#"{"contentBlockIndex":0}"#),
                (
                    "contentBlockStart",
                    r#"{"contentBlockIndex":1,"start":{"toolUse":{"toolUseId":"tu","name":"lookup"}}}"#,
                ),
                (
                    "contentBlockDelta",
                    r#"{"contentBlockIndex":1,"delta":{"toolUse":{"input":"{\"q\":"}}}"#,
                ),
                (
                    "contentBlockDelta",
                    r#"{"contentBlockIndex":1,"delta":{"toolUse":{"input":"1}"}}}"#,
                ),
                ("messageStop", r#"{"stopReason":"tool_use"}"#),
                (
                    "metadata",
                    r#"{"usage":{"inputTokens":7,"outputTokens":4,"totalTokens":11},"metrics":{"latencyMs":5}}"#,
                ),
            ]),
        );
        assert!(err.is_none(), "{err:?}");
        let text: String = out
            .iter()
            .filter_map(|c| {
                c.pointer("/choices/0/delta/content")
                    .and_then(Value::as_str)
            })
            .collect();
        assert_eq!(text, "Hi there");
        let args: String = out
            .iter()
            .filter_map(|c| {
                c.pointer("/choices/0/delta/tool_calls/0/function/arguments")
                    .and_then(Value::as_str)
            })
            .collect();
        assert_eq!(args, "{\"q\":1}");
        assert_eq!(
            out[out.len() - 2]["choices"][0]["finish_reason"],
            "tool_calls"
        );
        assert_eq!(out.last().unwrap()["usage"]["total_tokens"], 11);
        assert!(t.is_done());
    }

    #[test]
    fn bedrock_truncated_stream_errors() {
        let mut t = BedrockTranslator::new("m");
        let (_, err) = run(
            &mut t,
            &recs(&[("messageStart", r#"{"role":"assistant"}"#)]),
        );
        assert!(err.is_some());
    }
}
