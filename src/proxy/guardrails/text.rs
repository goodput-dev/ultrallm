//! Finding the text guardrails check in requests and responses.
//!
//! Chat messages carry text either as a string `content` or as an array of content
//! parts; parts of type `text` / `input_text` / `output_text` are checked (and masked
//! in place), other parts (images, audio, files) are left alone.

use serde_json::Value;

fn is_text_part(part: &Value) -> bool {
    matches!(
        part.get("type").and_then(Value::as_str),
        Some("text") | Some("input_text") | Some("output_text")
    )
}

fn content_segments_mut<'a>(content: &'a mut Value, out: &mut Vec<&'a mut String>) {
    match content {
        Value::String(s) => out.push(s),
        Value::Array(parts) => {
            for part in parts.iter_mut() {
                if !is_text_part(part) {
                    continue;
                }
                if let Some(Value::String(s)) = part.get_mut("text") {
                    out.push(s);
                }
            }
        }
        _ => {}
    }
}

/// Mutable references to every text segment of a chat `messages` array.
pub fn message_segments_mut(messages: &mut Value) -> Vec<&mut String> {
    let mut out = Vec::new();
    if let Value::Array(msgs) = messages {
        for msg in msgs.iter_mut() {
            if let Some(content) = msg.get_mut("content") {
                content_segments_mut(content, &mut out);
            }
        }
    }
    out
}

/// Every text segment of a chat `messages` array.
pub fn message_texts(messages: &Value) -> Vec<String> {
    let mut copy = messages.clone();
    message_segments_mut(&mut copy)
        .into_iter()
        .map(std::mem::take)
        .collect()
}

/// Mutable references to the generated text of a chat or text completion response
/// (`choices[].message.content`, `choices[].text`).
pub fn response_segments_mut(response: &mut Value) -> Vec<&mut String> {
    let mut out = Vec::new();
    if let Some(Value::Array(choices)) = response.get_mut("choices") {
        for choice in choices.iter_mut() {
            let Value::Object(obj) = choice else { continue };
            for (key, value) in obj.iter_mut() {
                match key.as_str() {
                    "text" => {
                        if let Value::String(s) = value {
                            out.push(s);
                        }
                    }
                    "message" => {
                        if let Some(content) = value.get_mut("content") {
                            content_segments_mut(content, &mut out);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// The generated text of a response.
pub fn response_texts(response: &Value) -> Vec<String> {
    let mut copy = response.clone();
    response_segments_mut(&mut copy)
        .into_iter()
        .map(std::mem::take)
        .collect()
}

/// The text segments of a `/v1/completions` `prompt`.
pub fn prompt_texts(prompt: &Value) -> Vec<String> {
    let mut copy = prompt.clone();
    prompt_segments_mut(&mut copy)
        .into_iter()
        .map(std::mem::take)
        .collect()
}

/// Mutable text segments of a `/v1/completions` `prompt` (string or array of strings).
pub fn prompt_segments_mut(prompt: &mut Value) -> Vec<&mut String> {
    match prompt {
        Value::String(s) => vec![s],
        Value::Array(items) => items
            .iter_mut()
            .filter_map(|v| match v {
                Value::String(s) => Some(s),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn multipart_content_is_found_and_mutable() {
        let mut messages = json!([
            {"role": "system", "content": "be nice"},
            {"role": "user", "content": [
                {"type": "text", "text": "first"},
                {"type": "image_url", "image_url": {"url": "data:..."}},
                {"type": "text", "text": "second"}
            ]},
            {"role": "assistant", "content": null, "tool_calls": []}
        ]);
        assert_eq!(message_texts(&messages), vec!["be nice", "first", "second"]);
        for s in message_segments_mut(&mut messages) {
            *s = s.to_uppercase();
        }
        assert_eq!(messages[1]["content"][2]["text"], "SECOND");
        assert_eq!(messages[1]["content"][1]["image_url"]["url"], "data:...");
    }

    #[test]
    fn response_text_found() {
        let mut chat = json!({"choices": [{"message": {"role": "assistant", "content": "hi"}}]});
        assert_eq!(response_texts(&chat), vec!["hi"]);
        response_segments_mut(&mut chat)[0].push('!');
        assert_eq!(chat["choices"][0]["message"]["content"], "hi!");
        let completion = json!({"choices": [{"text": "a"}, {"text": "b"}]});
        assert_eq!(response_texts(&completion), vec!["a", "b"]);
        let mut prompt = json!(["x", 1, "y"]);
        assert_eq!(prompt_segments_mut(&mut prompt).len(), 2);
    }
}
