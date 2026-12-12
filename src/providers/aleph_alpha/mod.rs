//! Aleph Alpha provider implementation
//! European AI with Luminous and Pharia models
//! Custom API format requiring message transformation

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// Aleph Alpha provider for Luminous models
pub struct AlephAlphaProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

/// Aleph Alpha completion request format
#[derive(Debug, Serialize)]
struct AlephAlphaCompletionRequest {
    model: String,
    prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    maximum_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_sequences: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
}

/// Aleph Alpha completion response
#[derive(Debug, Deserialize)]
struct AlephAlphaCompletionResponse {
    model_version: String,
    completions: Vec<AlephAlphaCompletion>,
    #[serde(default)]
    optimized_prompt: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct AlephAlphaCompletion {
    completion: String,
    finish_reason: Option<String>,
    #[serde(default)]
    log_probs: Option<Value>,
}

/// Aleph Alpha embedding request
#[derive(Debug, Serialize)]
struct AlephAlphaEmbedRequest {
    model: String,
    prompt: String,
    layers: Vec<i32>,
    pooling: Vec<String>,
}

/// Aleph Alpha embedding response
#[derive(Debug, Deserialize)]
struct AlephAlphaEmbedResponse {
    model_version: String,
    embeddings: Option<HashMap<String, Vec<Vec<f64>>>>,
}

impl AlephAlphaProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("aleph_alpha/") {
            model.strip_prefix("aleph_alpha/").unwrap().to_string()
        } else if model.starts_with("luminous/") {
            model.strip_prefix("luminous/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.aleph-alpha.com"
    }

    /// List of supported Aleph Alpha models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Luminous models
            "luminous-base",
            "luminous-base-control",
            "luminous-extended",
            "luminous-extended-control",
            "luminous-supreme",
            "luminous-supreme-control",
            // Pharia models (newer)
            "pharia-1-llm-7b-control",
            "pharia-1-llm-7b-control-aligned",
        ]
    }

    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "luminous-base" | "luminous-base-control" => 2048,
            "luminous-extended" | "luminous-extended-control" => 2048,
            "luminous-supreme" | "luminous-supreme-control" => 2048,
            "pharia-1-llm-7b-control" | "pharia-1-llm-7b-control-aligned" => 4096,
            _ => 2048,
        }
    }

    fn get_context_window(&self) -> u32 {
        match self.model_id.as_str() {
            "luminous-base" | "luminous-base-control" => 2048,
            "luminous-extended" | "luminous-extended-control" => 2048,
            "luminous-supreme" | "luminous-supreme-control" => 2048,
            "pharia-1-llm-7b-control" | "pharia-1-llm-7b-control-aligned" => 8192,
            _ => 2048,
        }
    }

    /// Convert OpenAI-style messages to a single prompt string
    fn messages_to_prompt(&self, messages: &Value) -> Result<String> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        let mut prompt = String::new();
        for msg in messages_array {
            let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");

            match role {
                "system" => {
                    prompt.push_str("### Instruction:\n");
                    prompt.push_str(content);
                    prompt.push_str("\n\n");
                }
                "user" => {
                    prompt.push_str("### Input:\n");
                    prompt.push_str(content);
                    prompt.push_str("\n\n");
                }
                "assistant" => {
                    prompt.push_str("### Response:\n");
                    prompt.push_str(content);
                    prompt.push_str("\n\n");
                }
                _ => {
                    prompt.push_str(content);
                    prompt.push_str("\n\n");
                }
            }
        }

        // Add the response prefix for the model to continue
        prompt.push_str("### Response:\n");
        Ok(prompt)
    }

    /// Convert stop sequences from OpenAI format
    fn parse_stop_sequences(&self, stop: Option<&Value>) -> Option<Vec<String>> {
        stop.and_then(|v| {
            if let Some(s) = v.as_str() {
                Some(vec![s.to_string()])
            } else {
                v.as_array().map(|arr| {
                    arr.iter()
                        .filter_map(|item| item.as_str().map(|s| s.to_string()))
                        .collect()
                })
            }
        })
    }
}

#[async_trait]
impl ProviderTrait for AlephAlphaProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // Convert messages to Aleph Alpha prompt format
        let prompt = self.messages_to_prompt(&messages)?;

        let request = AlephAlphaCompletionRequest {
            model: self.model_id.clone(),
            prompt,
            maximum_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            top_k: params
                .get("top_k")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            stop_sequences: self.parse_stop_sequences(params.get("stop")),
            stream: Some(false),
        };

        let response = self
            .client
            .post(format!("{}/complete", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Aleph Alpha: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Aleph Alpha API error {}: {}", status, error_text));
        }

        let aa_response: AlephAlphaCompletionResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Aleph Alpha response: {}", e))?;

        // Convert to OpenAI-compatible format
        let completion_text = aa_response
            .completions
            .first()
            .map(|c| c.completion.clone())
            .unwrap_or_default();

        let finish_reason = aa_response
            .completions
            .first()
            .and_then(|c| c.finish_reason.clone())
            .unwrap_or_else(|| "stop".to_string());

        Ok(json!({
            "id": format!("aa-{}", uuid::Uuid::new_v4()),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": aa_response.model_version,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": completion_text
                },
                "finish_reason": finish_reason
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0
            }
        }))
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let input_text = if let Some(s) = input.as_str() {
            s.to_string()
        } else if let Some(arr) = input.as_array() {
            arr.first()
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        } else {
            return Err(anyhow!("Invalid input format for embedding"));
        };

        let request = AlephAlphaEmbedRequest {
            model: self.model_id.clone(),
            prompt: input_text,
            layers: vec![-1], // Last layer
            pooling: vec!["mean".to_string()],
        };

        let response = self
            .client
            .post(format!("{}/semantic_embed", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Aleph Alpha: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Aleph Alpha embedding error {}: {}",
                status,
                error_text
            ));
        }

        let embed_response: AlephAlphaEmbedResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse embedding response: {}", e))?;

        // Convert to OpenAI-compatible embedding format
        let embedding = embed_response
            .embeddings
            .and_then(|e| e.get("mean").cloned())
            .and_then(|v| v.first().cloned())
            .unwrap_or_default();

        Ok(json!({
            "object": "list",
            "data": [{
                "object": "embedding",
                "index": 0,
                "embedding": embedding
            }],
            "model": embed_response.model_version,
            "usage": {
                "prompt_tokens": 0,
                "total_tokens": 0
            }
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        // Return static list as Aleph Alpha doesn't have a public models endpoint
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| json!({
                "id": m,
                "object": "model",
                "owned_by": "aleph-alpha"
            })).collect::<Vec<_>>()
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "aleph_alpha",
            "max_tokens": self.get_max_tokens(),
            "context_window": self.get_context_window(),
            "supports_streaming": true,
            "supports_tools": false,
            "supports_vision": true,
            "supports_embeddings": true,
            "eu_data_residency": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "aleph_alpha"
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        // Convert messages to Aleph Alpha prompt format
        let prompt = self.messages_to_prompt(&messages)?;

        let request = AlephAlphaCompletionRequest {
            model: self.model_id.clone(),
            prompt,
            maximum_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            top_k: params
                .get("top_k")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            stop_sequences: self.parse_stop_sequences(params.get("stop")),
            stream: Some(true),
        };

        let response = self
            .client
            .post(format!("{}/complete", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send streaming request to Aleph Alpha: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Aleph Alpha streaming error {}: {}",
                status,
                error_text
            ));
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

        // Test aleph_alpha/ prefix
        let provider =
            AlephAlphaProvider::from_model_string("aleph_alpha/luminous-supreme", api_key.clone())
                .unwrap();
        assert_eq!(provider.model_id, "luminous-supreme");

        // Test luminous/ prefix
        let provider =
            AlephAlphaProvider::from_model_string("luminous/luminous-base", api_key.clone())
                .unwrap();
        assert_eq!(provider.model_id, "luminous-base");

        // Test direct model name
        let provider =
            AlephAlphaProvider::from_model_string("luminous-extended-control", api_key).unwrap();
        assert_eq!(provider.model_id, "luminous-extended-control");
    }

    #[test]
    fn test_supported_models() {
        let models = AlephAlphaProvider::supported_models();
        assert!(models.contains(&"luminous-base"));
        assert!(models.contains(&"luminous-supreme"));
        assert!(models.contains(&"pharia-1-llm-7b-control"));
    }

    #[test]
    fn test_messages_to_prompt() {
        let provider = AlephAlphaProvider::new("test".to_string(), "luminous-base".to_string());

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Hello!"}
        ]);

        let prompt = provider.messages_to_prompt(&messages).unwrap();
        assert!(prompt.contains("### Instruction:"));
        assert!(prompt.contains("You are a helpful assistant."));
        assert!(prompt.contains("### Input:"));
        assert!(prompt.contains("Hello!"));
        assert!(prompt.contains("### Response:"));
    }
}
