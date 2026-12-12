//! Writer AI (Palmyra) provider implementation
//! Enterprise-grade AI models for content generation
//! Note: Uses /chat endpoint instead of /chat/completions

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// Writer AI provider for Palmyra models
pub struct WriterProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

/// Writer-specific chat request format
#[derive(Debug, Serialize)]
struct WriterChatRequest {
    model: String,
    messages: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
}

/// Writer chat response (OpenAI-compatible)
#[derive(Debug, Deserialize)]
struct WriterChatResponse {
    id: String,
    object: String,
    created: u64,
    model: String,
    choices: Vec<WriterChoice>,
    usage: Option<WriterUsage>,
}

#[derive(Debug, Deserialize)]
struct WriterChoice {
    index: u32,
    message: WriterMessage,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WriterMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct WriterUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

impl WriterProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("writer/") {
            model.strip_prefix("writer/").unwrap().to_string()
        } else if model.starts_with("palmyra/") {
            model.strip_prefix("palmyra/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.writer.com/v1"
    }

    /// List of supported Writer models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Flagship models
            "palmyra-x5", // 1M context, latest
            "palmyra-x4", // 128k context
            "palmyra-x-003-instruct",
            // Specialized models
            "palmyra-fin",      // Financial sector
            "palmyra-med",      // Healthcare
            "palmyra-creative", // Creative writing
            "palmyra-vision",   // Image processing
        ]
    }

    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "palmyra-x5" => 32768,
            "palmyra-x4" => 16384,
            "palmyra-x-003-instruct" => 8192,
            "palmyra-fin" | "palmyra-med" | "palmyra-creative" => 8192,
            "palmyra-vision" => 4096,
            _ => 8192,
        }
    }

    fn get_context_window(&self) -> u32 {
        match self.model_id.as_str() {
            "palmyra-x5" => 1048576, // 1M
            "palmyra-x4" => 131072,  // 128k
            "palmyra-x-003-instruct" => 32768,
            "palmyra-fin" | "palmyra-med" | "palmyra-creative" => 32768,
            "palmyra-vision" => 32768,
            _ => 32768,
        }
    }
}

#[async_trait]
impl ProviderTrait for WriterProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let request = WriterChatRequest {
            model: self.model_id.clone(),
            messages,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            stop: params.get("stop").cloned(),
            stream: Some(false),
        };

        // Note: Writer uses /chat instead of /chat/completions
        let response = self
            .client
            .post(format!("{}/chat", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Writer: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Writer API error {}: {}", status, error_text));
        }

        let writer_response: WriterChatResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Writer response: {}", e))?;

        // Convert to OpenAI-compatible format
        Ok(json!({
            "id": writer_response.id,
            "object": writer_response.object,
            "created": writer_response.created,
            "model": writer_response.model,
            "choices": writer_response.choices.iter().map(|c| json!({
                "index": c.index,
                "message": {
                    "role": c.message.role,
                    "content": c.message.content
                },
                "finish_reason": c.finish_reason
            })).collect::<Vec<_>>(),
            "usage": writer_response.usage.map(|u| json!({
                "prompt_tokens": u.prompt_tokens,
                "completion_tokens": u.completion_tokens,
                "total_tokens": u.total_tokens
            }))
        }))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("Writer does not support embeddings"))
    }

    async fn list_models(&self) -> Result<Value> {
        // Writer doesn't have a public models endpoint, return static list
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| json!({
                "id": m,
                "object": "model",
                "owned_by": "writer"
            })).collect::<Vec<_>>()
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "writer",
            "max_tokens": self.get_max_tokens(),
            "context_window": self.get_context_window(),
            "supports_streaming": true,
            "supports_tools": true,
            "supports_vision": self.model_id == "palmyra-vision",
            "supports_system_messages": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "writer"
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let request = WriterChatRequest {
            model: self.model_id.clone(),
            messages,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            stop: params.get("stop").cloned(),
            stream: Some(true),
        };

        // Note: Writer uses /chat instead of /chat/completions
        let response = self
            .client
            .post(format!("{}/chat", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send streaming request to Writer: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Writer streaming error {}: {}", status, error_text));
        }

        Ok(Some(response))
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        // Test writer/ prefix
        let provider =
            WriterProvider::from_model_string("writer/palmyra-x5", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "palmyra-x5");

        // Test palmyra/ prefix
        let provider =
            WriterProvider::from_model_string("palmyra/palmyra-x4", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "palmyra-x4");

        // Test direct model name
        let provider = WriterProvider::from_model_string("palmyra-fin", api_key).unwrap();
        assert_eq!(provider.model_id, "palmyra-fin");
    }

    #[test]
    fn test_supported_models() {
        let models = WriterProvider::supported_models();
        assert!(models.contains(&"palmyra-x5"));
        assert!(models.contains(&"palmyra-x4"));
        assert!(models.contains(&"palmyra-vision"));
    }

    #[test]
    fn test_context_window() {
        let provider = WriterProvider::new("test".to_string(), "palmyra-x5".to_string());
        assert_eq!(provider.get_context_window(), 1048576); // 1M

        let provider = WriterProvider::new("test".to_string(), "palmyra-x4".to_string());
        assert_eq!(provider.get_context_window(), 131072); // 128k
    }
}
