//! OpenAI Chat Completions request → OpenAI Responses request, shaped for the
//! ChatGPT Codex backend (`store: false`, always streaming, `instructions`
//! always present).
//!
//! Mapping:
//! - `system` / `developer` messages → `instructions` (joined with blank lines)
//! - `user` text / `image_url` / `file` parts → `message` item with
//!   `input_text` / `input_image` / `input_file`
//! - `assistant` text → `message` item with `output_text`; `tool_calls` →
//!   `function_call` items
//! - `tool` messages → `function_call_output` items
//! - `tools` (Chat's nested `function`) → flat Responses function tools
//! - `tool_choice`, `parallel_tool_calls`, `temperature`, `service_tier`,
//!   `prompt_cache_key` → same-named fields
//! - `reasoning_effort` → `reasoning: {effort, summary: "auto"}`
//! - `response_format` / `verbosity` → `text.format` / `text.verbosity`
//!
//! Deliberately dropped: `max_tokens` / `max_completion_tokens` (the Codex
//! backend rejects `max_output_tokens`; Codex and Zed never send it), `stop`,
//! `top_p`, penalties, `n`, `logprobs`, `seed` (no Responses equivalent or
//! rejected by the backend).

use std::collections::HashMap;

use anyhow::{anyhow, Result};
use serde_json::{json, Map, Value};

/// Build the Responses request body.
pub fn chat_to_responses(
    model: &str,
    messages: &Value,
    params: &HashMap<String, Value>,
) -> Result<Value> {
    let messages = messages
        .as_array()
        .ok_or_else(|| anyhow!("messages must be an array"))?;

    let mut instructions: Vec<String> = Vec::new();
    let mut input: Vec<Value> = Vec::new();

    for msg in messages {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        let content = msg.get("content").unwrap_or(&Value::Null);
        match role {
            "system" | "developer" => {
                let text = content_text(content);
                if !text.is_empty() {
                    instructions.push(text);
                }
            }
            "user" => {
                let parts = user_parts(content)?;
                if !parts.is_empty() {
                    input.push(json!({"type": "message", "role": "user", "content": parts}));
                }
            }
            "assistant" => {
                let text = content_text(content);
                if !text.is_empty() {
                    input.push(json!({
                        "type": "message",
                        "role": "assistant",
                        "content": [{"type": "output_text", "text": text}]
                    }));
                }
                if let Some(refusal) = msg.get("refusal").and_then(Value::as_str) {
                    if !refusal.is_empty() && text.is_empty() {
                        input.push(json!({
                            "type": "message",
                            "role": "assistant",
                            "content": [{"type": "output_text", "text": refusal}]
                        }));
                    }
                }
                for call in msg
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let f = call.get("function").unwrap_or(&Value::Null);
                    input.push(json!({
                        "type": "function_call",
                        "call_id": call.get("id").and_then(Value::as_str).unwrap_or_default(),
                        "name": f.get("name").and_then(Value::as_str).unwrap_or_default(),
                        "arguments": arguments_string(f.get("arguments")),
                    }));
                }
                // Legacy single `function_call`.
                if let Some(f) = msg.get("function_call").filter(|v| v.is_object()) {
                    let name = f.get("name").and_then(Value::as_str).unwrap_or_default();
                    input.push(json!({
                        "type": "function_call",
                        "call_id": name,
                        "name": name,
                        "arguments": arguments_string(f.get("arguments")),
                    }));
                }
            }
            "tool" | "function" => {
                let call_id = msg
                    .get("tool_call_id")
                    .or_else(|| msg.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                input.push(json!({
                    "type": "function_call_output",
                    "call_id": call_id,
                    "output": tool_output(content)?,
                }));
            }
            other => return Err(anyhow!("unsupported message role `{other}`")),
        }
    }

    let mut body = Map::new();
    body.insert("model".into(), json!(model));
    body.insert("instructions".into(), json!(instructions.join("\n\n")));
    body.insert("input".into(), Value::Array(input));
    body.insert("store".into(), json!(false));
    body.insert("stream".into(), json!(true));
    body.insert("include".into(), json!([]));

    let tools: Vec<Value> = params
        .get("tools")
        .and_then(Value::as_array)
        .map(|ts| ts.iter().map(convert_tool).collect())
        .unwrap_or_default();
    let has_tools = !tools.is_empty();
    if has_tools {
        body.insert("tools".into(), Value::Array(tools));
        let parallel = params
            .get("parallel_tool_calls")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        body.insert("parallel_tool_calls".into(), json!(parallel));
    }
    if let Some(choice) = params.get("tool_choice").filter(|v| !v.is_null()) {
        body.insert("tool_choice".into(), convert_tool_choice(choice));
    } else if has_tools {
        body.insert("tool_choice".into(), json!("auto"));
    }

    if let Some(effort) = params.get("reasoning_effort").and_then(Value::as_str) {
        let mut reasoning = json!({"effort": effort});
        if effort != "none" {
            reasoning["summary"] = json!("auto");
        }
        body.insert("reasoning".into(), reasoning);
    } else if let Some(r) = params.get("reasoning").filter(|v| v.is_object()) {
        body.insert("reasoning".into(), r.clone());
    }

    for key in ["temperature", "service_tier", "prompt_cache_key"] {
        if let Some(v) = params.get(key).filter(|v| !v.is_null()) {
            body.insert(key.into(), v.clone());
        }
    }

    let mut text = Map::new();
    if let Some(format) = params
        .get("response_format")
        .and_then(convert_response_format)
    {
        text.insert("format".into(), format);
    }
    if let Some(v) = params.get("verbosity").filter(|v| v.is_string()) {
        text.insert("verbosity".into(), v.clone());
    }
    if !text.is_empty() {
        body.insert("text".into(), Value::Object(text));
    }

    Ok(Value::Object(body))
}

/// Concatenate the text of a string or array-of-parts content.
fn content_text(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| match p {
                Value::String(s) => Some(s.as_str()),
                _ => p.get("text").and_then(Value::as_str),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn user_parts(content: &Value) -> Result<Vec<Value>> {
    match content {
        Value::Null => Ok(Vec::new()),
        Value::String(s) => Ok(vec![json!({"type": "input_text", "text": s})]),
        Value::Array(parts) => parts.iter().map(convert_input_part).collect(),
        other => Err(anyhow!("unsupported message content: {other}")),
    }
}

fn convert_input_part(part: &Value) -> Result<Value> {
    if let Value::String(s) = part {
        return Ok(json!({"type": "input_text", "text": s}));
    }
    match part.get("type").and_then(Value::as_str) {
        Some("text") | Some("input_text") => Ok(json!({
            "type": "input_text",
            "text": part.get("text").and_then(Value::as_str).unwrap_or_default()
        })),
        Some("image_url") => {
            let image = part.get("image_url").unwrap_or(&Value::Null);
            let (url, detail) = match image {
                Value::String(u) => (u.as_str(), "auto"),
                _ => (
                    image.get("url").and_then(Value::as_str).unwrap_or_default(),
                    image
                        .get("detail")
                        .and_then(Value::as_str)
                        .unwrap_or("auto"),
                ),
            };
            Ok(json!({"type": "input_image", "image_url": url, "detail": detail}))
        }
        Some("file") => {
            let file = part.get("file").unwrap_or(&Value::Null);
            let mut out = Map::new();
            out.insert("type".into(), json!("input_file"));
            for key in ["file_id", "file_data", "filename"] {
                if let Some(v) = file.get(key).filter(|v| v.is_string()) {
                    out.insert(key.into(), v.clone());
                }
            }
            Ok(Value::Object(out))
        }
        // Already in Responses shape.
        Some("input_image") | Some("input_file") => Ok(part.clone()),
        Some(other) => Err(anyhow!("unsupported content part type `{other}`")),
        None => Err(anyhow!("content part without a type")),
    }
}

/// Tool result: plain string when it is all text, else Responses input parts.
fn tool_output(content: &Value) -> Result<Value> {
    match content {
        Value::Array(parts)
            if parts
                .iter()
                .any(|p| !matches!(p.get("type").and_then(Value::as_str), Some("text") | None)) =>
        {
            Ok(Value::Array(
                parts
                    .iter()
                    .map(convert_input_part)
                    .collect::<Result<_>>()?,
            ))
        }
        Value::String(_) | Value::Array(_) => Ok(json!(content_text(content))),
        Value::Null => Ok(json!("")),
        other => Ok(json!(other.to_string())),
    }
}

fn arguments_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => "{}".into(),
        Some(other) => other.to_string(),
    }
}

fn convert_tool(tool: &Value) -> Value {
    if tool.get("type").and_then(Value::as_str) != Some("function") {
        return tool.clone();
    }
    let Some(f) = tool.get("function") else {
        return tool.clone(); // already flat
    };
    let mut out = Map::new();
    out.insert("type".into(), json!("function"));
    out.insert("name".into(), f.get("name").cloned().unwrap_or(json!("")));
    if let Some(d) = f.get("description") {
        out.insert("description".into(), d.clone());
    }
    out.insert(
        "parameters".into(),
        f.get("parameters")
            .cloned()
            .unwrap_or(json!({"type": "object", "properties": {}})),
    );
    out.insert(
        "strict".into(),
        f.get("strict").cloned().unwrap_or(json!(false)),
    );
    Value::Object(out)
}

fn convert_tool_choice(choice: &Value) -> Value {
    match choice {
        Value::Object(o) if o.get("type").and_then(Value::as_str) == Some("function") => {
            match o.get("function").and_then(|f| f.get("name")) {
                Some(name) => json!({"type": "function", "name": name}),
                None => choice.clone(),
            }
        }
        _ => choice.clone(),
    }
}

fn convert_response_format(rf: &Value) -> Option<Value> {
    match rf.get("type").and_then(Value::as_str)? {
        "json_schema" => {
            let js = rf.get("json_schema")?;
            let mut out = Map::new();
            out.insert("type".into(), json!("json_schema"));
            out.insert(
                "name".into(),
                js.get("name").cloned().unwrap_or(json!("response")),
            );
            out.insert(
                "schema".into(),
                js.get("schema").cloned().unwrap_or(json!({})),
            );
            if let Some(s) = js.get("strict") {
                out.insert("strict".into(), s.clone());
            }
            if let Some(d) = js.get("description") {
                out.insert("description".into(), d.clone());
            }
            Some(Value::Object(out))
        }
        "json_object" => Some(json!({"type": "json_object"})),
        "text" => Some(json!({"type": "text"})),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(v: Value) -> HashMap<String, Value> {
        v.as_object().unwrap().clone().into_iter().collect()
    }

    #[test]
    fn full_conversation() {
        let messages = json!([
            {"role": "system", "content": "Be terse."},
            {"role": "developer", "content": [{"type": "text", "text": "Use tools."}]},
            {"role": "user", "content": [
                {"type": "text", "text": "What is in this image?"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAA", "detail": "high"}}
            ]},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "call_1", "type": "function", "function": {"name": "lookup", "arguments": "{\"q\":1}"}}
            ]},
            {"role": "tool", "tool_call_id": "call_1", "content": "result text"},
            {"role": "assistant", "content": "Done."},
            {"role": "user", "content": "thanks"}
        ]);
        let p = params(json!({
            "tools": [{"type": "function", "function": {
                "name": "lookup", "description": "Look up", "parameters": {"type": "object"}
            }}],
            "tool_choice": {"type": "function", "function": {"name": "lookup"}},
            "reasoning_effort": "high",
            "max_tokens": 100,
            "temperature": 0.5,
            "stop": ["x"],
            "response_format": {"type": "json_schema", "json_schema": {"name": "r", "schema": {"type": "object"}, "strict": true}}
        }));
        let r = chat_to_responses("gpt-5.5", &messages, &p).unwrap();
        assert_eq!(r["model"], "gpt-5.5");
        assert_eq!(r["instructions"], "Be terse.\n\nUse tools.");
        assert_eq!(r["store"], false);
        assert_eq!(r["stream"], true);
        assert!(r.get("max_output_tokens").is_none() && r.get("stop").is_none());
        assert_eq!(r["temperature"], 0.5);
        assert_eq!(r["reasoning"], json!({"effort": "high", "summary": "auto"}));
        assert_eq!(
            r["tool_choice"],
            json!({"type": "function", "name": "lookup"})
        );
        assert_eq!(r["parallel_tool_calls"], true);
        assert_eq!(
            r["tools"][0],
            json!({"type": "function", "name": "lookup", "description": "Look up",
                   "parameters": {"type": "object"}, "strict": false})
        );
        assert_eq!(r["text"]["format"]["type"], "json_schema");
        assert_eq!(r["text"]["format"]["name"], "r");

        let input = r["input"].as_array().unwrap();
        assert_eq!(input.len(), 5);
        assert_eq!(input[0]["role"], "user");
        assert_eq!(
            input[0]["content"][0],
            json!({"type": "input_text", "text": "What is in this image?"})
        );
        assert_eq!(
            input[0]["content"][1],
            json!({"type": "input_image", "image_url": "data:image/png;base64,AAA", "detail": "high"})
        );
        assert_eq!(
            input[1],
            json!({"type": "function_call", "call_id": "call_1", "name": "lookup", "arguments": "{\"q\":1}"})
        );
        assert_eq!(
            input[2],
            json!({"type": "function_call_output", "call_id": "call_1", "output": "result text"})
        );
        assert_eq!(
            input[3]["content"][0],
            json!({"type": "output_text", "text": "Done."})
        );
        assert_eq!(input[4]["content"][0]["text"], "thanks");
    }

    #[test]
    fn minimal_request_has_empty_instructions() {
        let r = chat_to_responses(
            "m",
            &json!([{"role": "user", "content": "hi"}]),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(r["instructions"], "");
        assert!(r.get("tools").is_none() && r.get("tool_choice").is_none());
        assert!(r.get("reasoning").is_none());
    }

    #[test]
    fn tool_result_with_image_and_bad_role() {
        let r = chat_to_responses(
            "m",
            &json!([{"role": "tool", "tool_call_id": "c", "content": [
                {"type": "text", "text": "see"},
                {"type": "image_url", "image_url": {"url": "https://x/y.png"}}
            ]}]),
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(r["input"][0]["output"][1]["type"], "input_image");
        assert!(chat_to_responses(
            "m",
            &json!([{"role": "robot", "content": "x"}]),
            &HashMap::new()
        )
        .is_err());
        assert!(chat_to_responses("m", &json!({}), &HashMap::new()).is_err());
    }
}
