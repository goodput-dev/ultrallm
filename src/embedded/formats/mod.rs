//! Inbound API formats.
//!
//! The embedded gateway speaks OpenAI Chat Completions internally. These
//! modules translate other public API shapes to and from that canonical form.
//! Everything here is pure (no I/O): requests become a [`ChatRequest`],
//! non-streaming chat completions become the inbound format's response JSON,
//! and streams of OpenAI `chat.completion.chunk` values become the inbound
//! format's server-sent events ([`SseEvent`]).

pub mod anthropic; // Anthropic Messages API (/v1/messages)
pub mod responses; // OpenAI Responses API (/v1/responses)

use std::collections::HashMap;

use serde_json::Value;

/// A request in canonical (OpenAI Chat Completions) form.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    /// The model name the client asked for (unresolved alias).
    pub model: String,
    /// OpenAI-style `messages` array.
    pub messages: Value,
    /// Every other Chat Completions parameter (`max_tokens`, `tools`, ...).
    /// `model`, `messages` and `stream` are never in here.
    pub params: HashMap<String, Value>,
    /// Whether the client asked for a streamed response.
    pub stream: bool,
}

/// One server-sent event to write out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event:` line, if any.
    pub event: Option<String>,
    /// The `data:` payload (a single line of JSON for every event produced here).
    pub data: String,
}

impl SseEvent {
    /// A named event whose data is the given JSON value.
    pub fn json(event: &str, data: &Value) -> Self {
        Self {
            event: Some(event.to_string()),
            data: data.to_string(),
        }
    }

    /// The event in wire format, including the terminating blank line.
    pub fn to_wire(&self) -> String {
        let mut out = String::new();
        if let Some(event) = &self.event {
            out.push_str("event: ");
            out.push_str(event);
            out.push('\n');
        }
        for line in self.data.split('\n') {
            out.push_str("data: ");
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
        out
    }
}

/// Why an inbound request could not be translated.
#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    /// The request is malformed for its own format.
    #[error("{0}")]
    Invalid(String),
    /// The request is well formed but uses a feature the gateway cannot serve.
    #[error("unsupported: {0}")]
    Unsupported(String),
}

// ---------------------------------------------------------------------------
// Shared helpers for reading canonical (OpenAI) responses and chunks.
// ---------------------------------------------------------------------------

/// A random id with the given prefix, e.g. `msg_3f2a…`.
pub(crate) fn new_id(prefix: &str) -> String {
    format!("{prefix}{}", uuid::Uuid::new_v4().simple())
}

/// Current unix time in seconds.
pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Token usage read from an OpenAI `usage` object.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    pub prompt: u64,
    pub completion: u64,
    pub total: u64,
    /// Cached prompt tokens (included in `prompt`).
    pub cached: u64,
    /// Prompt tokens written to a provider cache (non-standard; included in `prompt`).
    pub cache_creation: u64,
    /// Reasoning tokens (included in `completion`).
    pub reasoning: u64,
}

fn u64_at(v: &Value, path: &[&str]) -> Option<u64> {
    let mut cur = v;
    for key in path {
        cur = cur.get(*key)?;
    }
    cur.as_u64()
        .or_else(|| cur.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
}

impl Usage {
    /// Parses an OpenAI `usage` object; `None` if `v` is not an object.
    pub fn from_openai(v: &Value) -> Option<Self> {
        if !v.is_object() {
            return None;
        }
        let prompt = u64_at(v, &["prompt_tokens"]).unwrap_or(0);
        let completion = u64_at(v, &["completion_tokens"]).unwrap_or(0);
        let total = u64_at(v, &["total_tokens"]).unwrap_or(prompt + completion);
        let cached = u64_at(v, &["prompt_tokens_details", "cached_tokens"])
            .or_else(|| u64_at(v, &["cache_read_input_tokens"]))
            .unwrap_or(0);
        let cache_creation = u64_at(v, &["prompt_tokens_details", "cache_creation_tokens"])
            .or_else(|| u64_at(v, &["prompt_tokens_details", "cache_write_tokens"]))
            .or_else(|| u64_at(v, &["cache_creation_input_tokens"]))
            .unwrap_or(0);
        let reasoning = u64_at(v, &["completion_tokens_details", "reasoning_tokens"]).unwrap_or(0);
        Some(Self {
            prompt,
            completion,
            total,
            cached,
            cache_creation,
            reasoning,
        })
    }

    /// Prompt tokens that were neither read from nor written to a cache.
    pub fn uncached_prompt(&self) -> u64 {
        self.prompt
            .saturating_sub(self.cached)
            .saturating_sub(self.cache_creation)
    }
}

/// Concatenated text of an OpenAI message `content` (string, null, or parts).
pub(crate) fn openai_content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| match p {
                Value::String(s) => Some(s.as_str()),
                _ => p
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|_| p.get("type").and_then(Value::as_str) != Some("refusal")),
            })
            .collect(),
        _ => String::new(),
    }
}

/// Reasoning text on an OpenAI message or delta (`reasoning_content`, or the
/// `reasoning` spelling some OpenAI-compatible servers use).
pub(crate) fn reasoning_text(msg: &Value) -> Option<&str> {
    msg.get("reasoning_content")
        .and_then(Value::as_str)
        .or_else(|| msg.get("reasoning").and_then(Value::as_str))
}

/// One complete tool call from a non-streaming OpenAI message.
pub(crate) struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

pub(crate) fn message_tool_calls(msg: &Value) -> Vec<ToolCall> {
    let mut out = Vec::new();
    if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
        for call in calls {
            let func = call.get("function").unwrap_or(&Value::Null);
            let name = func.get("name").and_then(Value::as_str).unwrap_or_default();
            let arguments = match func.get("arguments") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            };
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| new_id("call_"));
            out.push(ToolCall {
                id,
                name: name.to_string(),
                arguments,
            });
        }
    } else if let Some(func) = msg.get("function_call").filter(|f| f.is_object()) {
        // Legacy single function call.
        out.push(ToolCall {
            id: new_id("call_"),
            name: func
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            arguments: func
                .get("arguments")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        });
    }
    out
}

/// One `delta.tool_calls[]` fragment from a streamed chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolCallFragment {
    pub index: u64,
    pub id: Option<String>,
    pub name: Option<String>,
    pub arguments: Option<String>,
}

/// Parses `delta.tool_calls`. Fragments without an `index` are assigned one:
/// a fragment carrying a new `id` starts a new call, otherwise it continues
/// the most recent one. `known_ids` / `last_index` carry that state across
/// chunks (pass the same pair every time).
pub(crate) fn tool_call_fragments(
    delta: &Value,
    known_ids: &mut HashMap<String, u64>,
    last_index: &mut Option<u64>,
) -> Vec<ToolCallFragment> {
    let mut out = Vec::new();
    let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) else {
        return out;
    };
    for call in calls {
        let id = call
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let index = match call.get("index").and_then(Value::as_u64) {
            Some(i) => i,
            None => match &id {
                Some(id) => match known_ids.get(id) {
                    Some(i) => *i,
                    None => known_ids
                        .values()
                        .max()
                        .map_or(0, |m| m + 1)
                        .max(last_index.map_or(0, |l| l + 1)),
                },
                None => last_index.unwrap_or(0),
            },
        };
        if let Some(id) = &id {
            known_ids.entry(id.clone()).or_insert(index);
        }
        *last_index = Some(index);
        let func = call.get("function").unwrap_or(&Value::Null);
        let name = func
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let arguments = match func.get("arguments") {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(Value::Object(_)) | Some(Value::Array(_)) => {
                func.get("arguments").map(Value::to_string)
            }
            _ => None,
        };
        out.push(ToolCallFragment {
            index,
            id,
            name,
            arguments,
        });
    }
    out
}

/// Copies a numeric field into `params` under `target`; errors on a non-number.
pub(crate) fn copy_number(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    target: &str,
    params: &mut HashMap<String, Value>,
) -> Result<(), FormatError> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(()),
        Some(v) if v.is_number() => {
            params.insert(target.to_string(), v.clone());
            Ok(())
        }
        Some(_) => Err(FormatError::Invalid(format!("{key}: must be a number"))),
    }
}

/// The first choice of a chunk or response, if any.
pub(crate) fn first_choice(v: &Value) -> Option<&Value> {
    v.get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
}

/// An error message carried by a chunk (`{"error": {...}}` or `{"error": "..."}`).
pub(crate) fn chunk_error(chunk: &Value) -> Option<String> {
    match chunk.get("error")? {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        e => Some(
            e.get("message")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| e.to_string()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sse_wire_format() {
        let e = SseEvent::json("ping", &json!({"type": "ping"}));
        assert_eq!(e.to_wire(), "event: ping\ndata: {\"type\":\"ping\"}\n\n");
        let e = SseEvent {
            event: None,
            data: "a\nb".into(),
        };
        assert_eq!(e.to_wire(), "data: a\ndata: b\n\n");
    }

    #[test]
    fn usage_parsing() {
        let u = Usage::from_openai(&json!({
            "prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120,
            "prompt_tokens_details": {"cached_tokens": 60},
            "completion_tokens_details": {"reasoning_tokens": 5}
        }))
        .unwrap();
        assert_eq!(u.prompt, 100);
        assert_eq!(u.cached, 60);
        assert_eq!(u.reasoning, 5);
        assert_eq!(u.uncached_prompt(), 40);
        assert!(Usage::from_openai(&Value::Null).is_none());
        let u = Usage::from_openai(&json!({"prompt_tokens": 3, "completion_tokens": 4})).unwrap();
        assert_eq!(u.total, 7);
    }

    #[test]
    fn fragments_without_index() {
        let mut ids = HashMap::new();
        let mut last = None;
        let f = tool_call_fragments(
            &json!({"tool_calls": [{"id": "a", "function": {"name": "x", "arguments": ""}}]}),
            &mut ids,
            &mut last,
        );
        assert_eq!(f[0].index, 0);
        let f = tool_call_fragments(
            &json!({"tool_calls": [{"function": {"arguments": "{}"}}]}),
            &mut ids,
            &mut last,
        );
        assert_eq!(f[0].index, 0);
        assert_eq!(f[0].arguments.as_deref(), Some("{}"));
        let f = tool_call_fragments(
            &json!({"tool_calls": [{"id": "b", "function": {"name": "y"}}]}),
            &mut ids,
            &mut last,
        );
        assert_eq!(f[0].index, 1);
    }
}
