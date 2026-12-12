//! Common types for Node.js bindings

use napi::bindgen_prelude::*;
use napi_derive::napi;
use serde::{Deserialize, Serialize};

/// A chat message
#[napi(object)]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
    #[napi(ts_type = "string | undefined")]
    pub name: Option<String>,
}

/// Token usage information
#[napi(object)]
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Usage {
    #[napi(js_name = "promptTokens")]
    pub prompt_tokens: u32,
    #[napi(js_name = "completionTokens")]
    pub completion_tokens: u32,
    #[napi(js_name = "totalTokens")]
    pub total_tokens: u32,
}

/// A completion choice
#[napi(object)]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Choice {
    pub index: u32,
    pub message: Message,
    #[napi(js_name = "finishReason", ts_type = "string | undefined")]
    pub finish_reason: Option<String>,
}

/// Completion response from an LLM provider
#[napi(object)]
#[derive(Clone, Debug)]
pub struct CompletionResponse {
    pub id: String,
    pub model: String,
    pub choices: Vec<Choice>,
    pub usage: Usage,
    pub created: u32,
}

/// Completion options
#[napi(object)]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CompletionOptions {
    pub model: String,
    pub messages: Vec<Message>,
    #[napi(js_name = "apiKey", ts_type = "string | undefined")]
    pub api_key: Option<String>,
    #[napi(ts_type = "boolean | undefined")]
    pub stream: Option<bool>,
    #[napi(ts_type = "number | undefined")]
    pub temperature: Option<f64>,
    #[napi(js_name = "maxTokens", ts_type = "number | undefined")]
    pub max_tokens: Option<u32>,
    #[napi(js_name = "topP", ts_type = "number | undefined")]
    pub top_p: Option<f64>,
    #[napi(js_name = "frequencyPenalty", ts_type = "number | undefined")]
    pub frequency_penalty: Option<f64>,
    #[napi(js_name = "presencePenalty", ts_type = "number | undefined")]
    pub presence_penalty: Option<f64>,
    #[napi(ts_type = "string[] | undefined")]
    pub stop: Option<Vec<String>>,
}

/// Convert CompletionOptions messages to serde_json::Value
pub fn messages_to_json(messages: &[Message]) -> Vec<serde_json::Value> {
    messages
        .iter()
        .map(|m| {
            let mut obj = serde_json::json!({
                "role": m.role,
                "content": m.content,
            });
            if let Some(ref name) = m.name {
                obj["name"] = serde_json::Value::String(name.clone());
            }
            obj
        })
        .collect()
}

/// Build request JSON from completion options
pub fn build_request_json(options: &CompletionOptions, model: &str) -> serde_json::Value {
    let messages = messages_to_json(&options.messages);

    let mut request = serde_json::json!({
        "model": model,
        "messages": messages,
    });

    if let Some(temp) = options.temperature {
        request["temperature"] = serde_json::json!(temp);
    }
    if let Some(max) = options.max_tokens {
        request["max_tokens"] = serde_json::json!(max);
    }
    if let Some(top_p) = options.top_p {
        request["top_p"] = serde_json::json!(top_p);
    }
    if let Some(freq) = options.frequency_penalty {
        request["frequency_penalty"] = serde_json::json!(freq);
    }
    if let Some(pres) = options.presence_penalty {
        request["presence_penalty"] = serde_json::json!(pres);
    }
    if let Some(ref stop) = options.stop {
        request["stop"] = serde_json::json!(stop);
    }
    if options.stream.unwrap_or(false) {
        request["stream"] = serde_json::json!(true);
    }

    request
}
