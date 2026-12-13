//! Streaming and the cache: replay a cached chat completion as `chat.completion.chunk`
//! events, and rebuild a chat completion from the chunks of a finished stream so it
//! can be stored.

use serde_json::{json, Map, Value};

/// Turn a cached `chat.completion` into the chunks of an OpenAI stream: per choice one
/// chunk with the role, content, refusal and tool calls, then one with the
/// `finish_reason`; then, when `include_usage` is set, a final chunk with `usage` and no
/// choices.
pub fn completion_to_chunks(response: &Value, include_usage: bool) -> Vec<Value> {
    let id = response
        .get("id")
        .cloned()
        .unwrap_or_else(|| json!(format!("chatcmpl-{}", uuid::Uuid::new_v4().simple())));
    let created = response
        .get("created")
        .cloned()
        .unwrap_or_else(|| json!(chrono::Utc::now().timestamp()));
    let model = response.get("model").cloned().unwrap_or(Value::Null);
    let fingerprint = response.get("system_fingerprint").cloned();

    let chunk = |choices: Value, usage: Option<Value>| {
        let mut c = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": choices,
        });
        if let Some(fp) = &fingerprint {
            c["system_fingerprint"] = fp.clone();
        }
        if let Some(u) = usage {
            c["usage"] = u;
        }
        c
    };

    let mut chunks = Vec::new();
    let choices = response
        .get("choices")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (i, choice) in choices.iter().enumerate() {
        let index = choice.get("index").cloned().unwrap_or(json!(i));
        let message = choice.get("message").cloned().unwrap_or(json!({}));
        let mut delta = Map::new();
        delta.insert(
            "role".into(),
            message.get("role").cloned().unwrap_or(json!("assistant")),
        );
        for field in ["content", "refusal", "reasoning_content"] {
            if let Some(v) = message.get(field).filter(|v| !v.is_null()) {
                delta.insert(field.into(), v.clone());
            }
        }
        if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
            let calls: Vec<Value> = calls
                .iter()
                .enumerate()
                .map(|(n, call)| {
                    let mut c = call.clone();
                    if let Some(obj) = c.as_object_mut() {
                        obj.insert("index".into(), json!(n));
                    }
                    c
                })
                .collect();
            delta.insert("tool_calls".into(), Value::Array(calls));
        }
        let mut first =
            json!({"index": index, "delta": Value::Object(delta), "finish_reason": null});
        if let Some(lp) = choice.get("logprobs").filter(|v| !v.is_null()) {
            first["logprobs"] = lp.clone();
        }
        chunks.push(chunk(json!([first]), None));
        let finish = choice
            .get("finish_reason")
            .cloned()
            .unwrap_or(json!("stop"));
        chunks.push(chunk(
            json!([{"index": index, "delta": {}, "finish_reason": finish}]),
            None,
        ));
    }
    if include_usage {
        if let Some(usage) = response.get("usage").filter(|u| !u.is_null()) {
            chunks.push(chunk(json!([]), Some(usage.clone())));
        }
    }
    chunks
}

#[derive(Default)]
struct ChoiceAcc {
    role: Option<String>,
    content: Option<String>,
    refusal: Option<String>,
    reasoning: Option<String>,
    /// Tool calls by their `index`.
    tool_calls: Vec<Value>,
    finish_reason: Option<Value>,
}

fn append(slot: &mut Option<String>, piece: Option<&str>) {
    if let Some(p) = piece {
        slot.get_or_insert_with(String::new).push_str(p);
    }
}

/// Rebuild a `chat.completion` from the chunks of a complete stream. Returns `None` when
/// the chunks do not look like a finished OpenAI chat stream (no choice got a
/// `finish_reason`), so a cut-off stream is never stored.
pub fn chunks_to_completion(chunks: &[Value]) -> Option<Value> {
    let mut id = None;
    let mut created = None;
    let mut model = None;
    let mut fingerprint = None;
    let mut usage = None;
    let mut choices: Vec<(u64, ChoiceAcc)> = Vec::new();

    for chunk in chunks {
        if id.is_none() {
            id = chunk.get("id").cloned();
        }
        if created.is_none() {
            created = chunk.get("created").cloned();
        }
        if model.is_none() {
            model = chunk.get("model").cloned().filter(|m| !m.is_null());
        }
        if fingerprint.is_none() {
            fingerprint = chunk
                .get("system_fingerprint")
                .cloned()
                .filter(|f| !f.is_null());
        }
        if let Some(u) = chunk.get("usage").filter(|u| !u.is_null()) {
            usage = Some(u.clone());
        }
        let Some(cs) = chunk.get("choices").and_then(Value::as_array) else {
            continue;
        };
        for c in cs {
            let index = c.get("index").and_then(Value::as_u64).unwrap_or(0);
            let pos = match choices.iter().position(|(i, _)| *i == index) {
                Some(p) => p,
                None => {
                    choices.push((index, ChoiceAcc::default()));
                    choices.len() - 1
                }
            };
            let acc = &mut choices[pos].1;
            if let Some(delta) = c.get("delta") {
                if let Some(r) = delta.get("role").and_then(Value::as_str) {
                    acc.role = Some(r.to_string());
                }
                append(
                    &mut acc.content,
                    delta.get("content").and_then(Value::as_str),
                );
                append(
                    &mut acc.refusal,
                    delta.get("refusal").and_then(Value::as_str),
                );
                append(
                    &mut acc.reasoning,
                    delta.get("reasoning_content").and_then(Value::as_str),
                );
                if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                    for call in calls {
                        let n = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        while acc.tool_calls.len() <= n {
                            acc.tool_calls.push(json!({
                                "id": null,
                                "type": "function",
                                "function": {"name": "", "arguments": ""}
                            }));
                        }
                        let slot = &mut acc.tool_calls[n];
                        if let Some(v) = call.get("id").filter(|v| !v.is_null()) {
                            slot["id"] = v.clone();
                        }
                        if let Some(v) = call.get("type").filter(|v| !v.is_null()) {
                            slot["type"] = v.clone();
                        }
                        if let Some(f) = call.get("function") {
                            for part in ["name", "arguments"] {
                                if let Some(p) = f.get(part).and_then(Value::as_str) {
                                    let cur = slot["function"][part]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_string();
                                    slot["function"][part] = json!(cur + p);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(f) = c.get("finish_reason").filter(|f| !f.is_null()) {
                acc.finish_reason = Some(f.clone());
            }
        }
    }

    if choices.is_empty() || choices.iter().any(|(_, c)| c.finish_reason.is_none()) {
        return None;
    }
    choices.sort_by_key(|(i, _)| *i);
    let choices: Vec<Value> = choices
        .into_iter()
        .map(|(index, c)| {
            let mut message = json!({
                "role": c.role.unwrap_or_else(|| "assistant".into()),
                "content": c.content,
            });
            if let Some(r) = c.refusal {
                message["refusal"] = json!(r);
            }
            if let Some(r) = c.reasoning {
                message["reasoning_content"] = json!(r);
            }
            if !c.tool_calls.is_empty() {
                message["tool_calls"] = Value::Array(c.tool_calls);
            }
            json!({"index": index, "message": message, "finish_reason": c.finish_reason})
        })
        .collect();
    let mut completion = json!({
        "id": id.unwrap_or_else(|| json!(format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()))),
        "object": "chat.completion",
        "created": created.unwrap_or_else(|| json!(chrono::Utc::now().timestamp())),
        "model": model.unwrap_or(Value::Null),
        "choices": choices,
    });
    if let Some(fp) = fingerprint {
        completion["system_fingerprint"] = fp;
    }
    if let Some(u) = usage {
        completion["usage"] = u;
    }
    Some(completion)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn completion() -> Value {
        json!({
            "id": "chatcmpl-1",
            "object": "chat.completion",
            "created": 1700000000,
            "model": "gpt-4o-mini",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": null,
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {"name": "get_weather", "arguments": "{\"city\":\"Paris\"}"}
                    }]
                },
                "finish_reason": "tool_calls"
            }],
            "usage": {"prompt_tokens": 5, "completion_tokens": 7, "total_tokens": 12}
        })
    }

    #[test]
    fn round_trip_through_chunks() {
        let original = completion();
        let chunks = completion_to_chunks(&original, true);
        assert_eq!(chunks.len(), 3);
        assert!(chunks
            .iter()
            .all(|c| c["object"] == "chat.completion.chunk"));
        assert_eq!(chunks[2]["choices"], json!([]));
        assert_eq!(chunks[2]["usage"]["total_tokens"], 12);
        let rebuilt = chunks_to_completion(&chunks).unwrap();
        assert_eq!(rebuilt["choices"], original["choices"]);
        assert_eq!(rebuilt["usage"], original["usage"]);
        assert_eq!(rebuilt["id"], "chatcmpl-1");
    }

    #[test]
    fn usage_chunk_only_when_requested() {
        let chunks = completion_to_chunks(&completion(), false);
        assert_eq!(chunks.len(), 2);
        assert!(chunks.iter().all(|c| c.get("usage").is_none()));
    }

    #[test]
    fn rebuilds_split_content_and_tool_arguments() {
        let chunks = vec![
            json!({"id": "c", "created": 1, "model": "m", "choices": [{"index": 0, "delta": {"role": "assistant", "content": "Hel"}, "finish_reason": null}]}),
            json!({"id": "c", "choices": [{"index": 0, "delta": {"content": "lo"}, "finish_reason": null}]}),
            json!({"id": "c", "choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "t1", "type": "function", "function": {"name": "f", "arguments": "{\"a\""}}]}, "finish_reason": null}]}),
            json!({"id": "c", "choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "function": {"arguments": ":1}"}}]}, "finish_reason": null}]}),
            json!({"id": "c", "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
        ];
        let c = chunks_to_completion(&chunks).unwrap();
        assert_eq!(c["choices"][0]["message"]["content"], "Hello");
        assert_eq!(
            c["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],
            "{\"a\":1}"
        );
        assert_eq!(c["choices"][0]["finish_reason"], "stop");
    }

    #[test]
    fn unfinished_stream_is_not_rebuilt() {
        let chunks = vec![
            json!({"id": "c", "choices": [{"index": 0, "delta": {"content": "Hel"}, "finish_reason": null}]}),
        ];
        assert!(chunks_to_completion(&chunks).is_none());
        assert!(chunks_to_completion(&[]).is_none());
    }
}
