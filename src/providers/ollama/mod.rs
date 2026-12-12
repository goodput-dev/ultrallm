//! Ollama provider implementation
//! Local and self-hosted model inference

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// Ollama provider for local model inference
pub struct OllamaProvider {
    client: Client,
    base_url: String,
    model_id: String,
}

#[derive(Debug, Serialize)]
struct OllamaChatRequest {
    model: String,
    messages: Vec<OllamaMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<OllamaOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    keep_alive: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct OllamaMessage {
    role: String,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
struct OllamaOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_predict: Option<i32>, // max_tokens equivalent
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct OllamaChatResponse {
    model: String,
    created_at: String,
    message: OllamaResponseMessage,
    done: bool,
    #[serde(default)]
    total_duration: Option<u64>,
    #[serde(default)]
    load_duration: Option<u64>,
    #[serde(default)]
    prompt_eval_count: Option<u32>,
    #[serde(default)]
    prompt_eval_duration: Option<u64>,
    #[serde(default)]
    eval_count: Option<u32>,
    #[serde(default)]
    eval_duration: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct OllamaResponseMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct OllamaModelsResponse {
    models: Vec<OllamaModel>,
}

#[derive(Debug, Deserialize)]
struct OllamaModel {
    name: String,
    model: String,
    modified_at: String,
    size: u64,
    digest: String,
    details: Option<OllamaModelDetails>,
}

#[derive(Debug, Deserialize, Serialize)]
struct OllamaModelDetails {
    parent_model: Option<String>,
    format: String,
    family: Option<String>,
    families: Option<Vec<String>>,
    parameter_size: Option<String>,
    quantization_level: Option<String>,
}

impl OllamaProvider {
    pub fn new(base_url: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            base_url,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, base_url: Option<String>) -> Result<Self> {
        let model_id = if model.starts_with("ollama/") {
            model.strip_prefix("ollama/").unwrap().to_string()
        } else {
            model.to_string()
        };

        let base_url = base_url.unwrap_or_else(|| "http://localhost:11434".to_string());
        Ok(Self::new(base_url, model_id))
    }

    fn get_api_url(&self, endpoint: &str) -> String {
        format!("{}/api/{}", self.base_url.trim_end_matches('/'), endpoint)
    }

    /// Popular models available in Ollama
    pub fn popular_models() -> Vec<&'static str> {
        vec![
            // Llama models
            "llama3.1:405b",
            "llama3.1:70b",
            "llama3.1:8b",
            "llama3.1:latest",
            "llama3:70b",
            "llama3:8b",
            "llama3:latest",
            "llama2:70b",
            "llama2:13b",
            "llama2:7b",
            "llama2:latest",
            "code-llama:34b",
            "code-llama:13b",
            "code-llama:7b",
            // Mistral models
            "mistral:7b",
            "mistral:latest",
            "mixtral:8x7b",
            "mixtral:latest",
            "mistral-large:latest",
            // Gemma models
            "gemma2:27b",
            "gemma2:9b",
            "gemma2:2b",
            "gemma:7b",
            "gemma:2b",
            // Qwen models
            "qwen2.5:72b",
            "qwen2.5:32b",
            "qwen2.5:14b",
            "qwen2.5:7b",
            "qwen2.5:3b",
            "qwen2.5:1.5b",
            "qwen2.5:0.5b",
            // Specialized models
            "deepseek-coder:33b",
            "deepseek-coder:6.7b",
            "deepseek-coder:1.3b",
            "phi3:mini",
            "phi3:medium",
            "neural-chat:7b",
            "starling-lm:7b",
            "vicuna:33b",
            "vicuna:13b",
            "vicuna:7b",
            // Vision models
            "llava:34b",
            "llava:13b",
            "llava:7b",
            "llava-llama3:8b",
            "bakllava:7b",
        ]
    }

    fn convert_openai_to_ollama_messages(&self, messages: &Value) -> Result<Vec<OllamaMessage>> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        let mut ollama_messages = Vec::new();

        for msg in messages_array {
            let role = msg
                .get("role")
                .and_then(|r| r.as_str())
                .ok_or_else(|| anyhow!("Message must have a role"))?;

            let content = msg
                .get("content")
                .and_then(|c| c.as_str())
                .ok_or_else(|| anyhow!("Message must have content"))?;

            // Handle images if present (for vision models)
            let images = msg.get("images").and_then(|i| i.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            });

            ollama_messages.push(OllamaMessage {
                role: role.to_string(),
                content: content.to_string(),
                images,
            });
        }

        Ok(ollama_messages)
    }

    fn convert_ollama_to_openai_response(&self, response: OllamaChatResponse) -> Value {
        json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": response.model,
            "choices": [{
                "index": 0,
                "message": {
                    "role": response.message.role,
                    "content": response.message.content
                },
                "finish_reason": if response.done { "stop" } else { "length" }
            }],
            "usage": {
                "prompt_tokens": response.prompt_eval_count.unwrap_or(0),
                "completion_tokens": response.eval_count.unwrap_or(0),
                "total_tokens": response.prompt_eval_count.unwrap_or(0) + response.eval_count.unwrap_or(0)
            },
            "ollama_metadata": {
                "total_duration": response.total_duration,
                "load_duration": response.load_duration,
                "prompt_eval_duration": response.prompt_eval_duration,
                "eval_duration": response.eval_duration
            }
        })
    }
}

#[async_trait]
impl ProviderTrait for OllamaProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let ollama_messages = self.convert_openai_to_ollama_messages(&messages)?;

        let options = OllamaOptions {
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            top_k: params
                .get("top_k")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            num_predict: params
                .get("max_tokens")
                .and_then(|v| v.as_i64().map(|n| n as i32)),
            stop: params.get("stop").and_then(|v| v.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            }),
        };

        let request = OllamaChatRequest {
            model: self.model_id.clone(),
            messages: ollama_messages,
            options: Some(options),
            stream: params.get("stream").and_then(|v| v.as_bool()),
            format: params
                .get("format")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            keep_alive: params
                .get("keep_alive")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        };

        let response = self
            .client
            .post(self.get_api_url("chat"))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Ollama: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Ollama API error {}: {}", status, error_text));
        }

        let ollama_response: OllamaChatResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Ollama response: {}", e))?;

        Ok(self.convert_ollama_to_openai_response(ollama_response))
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let text = if let Some(text_str) = input.as_str() {
            text_str
        } else {
            return Err(anyhow!("Input must be a string for Ollama embeddings"));
        };

        let request = json!({
            "model": self.model_id,
            "prompt": text
        });

        let response = self
            .client
            .post(self.get_api_url("embeddings"))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Ollama: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Ollama API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Ollama embedding response: {}", e))?;

        // Convert to OpenAI format
        if let Some(embedding) = embedding_response.get("embedding") {
            Ok(json!({
                "object": "list",
                "data": [{
                    "object": "embedding",
                    "embedding": embedding,
                    "index": 0
                }],
                "model": self.model_id,
                "usage": {
                    "prompt_tokens": 0,
                    "total_tokens": 0
                }
            }))
        } else {
            Ok(embedding_response)
        }
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(self.get_api_url("tags"))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Ollama models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Ollama API error {}: {}", status, error_text));
        }

        let ollama_response: OllamaModelsResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Ollama models response: {}", e))?;

        // Convert to OpenAI format
        let models: Vec<Value> = ollama_response
            .models
            .into_iter()
            .map(|model| {
                json!({
                    "id": model.name,
                    "object": "model",
                    "created": 1677610602,
                    "owned_by": "ollama",
                    "permission": [],
                    "root": model.model,
                    "parent": model.details.as_ref().and_then(|d| d.parent_model.clone()),
                    "ollama_metadata": {
                        "size": model.size,
                        "digest": model.digest,
                        "modified_at": model.modified_at,
                        "details": model.details
                    }
                })
            })
            .collect();

        Ok(json!({
            "object": "list",
            "data": models
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "ollama",
            "supports_streaming": true,
            "supports_vision": self.supports_vision(),
            "supports_code": self.supports_code(),
            "supports_embeddings": true,
            "local_inference": true,
            "self_hosted": true,
            "base_url": self.base_url,
            "model_family": self.get_model_family()
        })
    }

    fn get_provider_name(&self) -> &str {
        "ollama"
    }
}

impl OllamaProvider {
    fn supports_vision(&self) -> bool {
        self.model_id.contains("llava") || self.model_id.contains("bakllava")
    }

    fn supports_code(&self) -> bool {
        self.model_id.contains("code")
            || self.model_id.contains("deepseek")
            || self.model_id.contains("llama") // Many Llama models support code
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.contains("llama") {
            "llama"
        } else if self.model_id.contains("mistral") || self.model_id.contains("mixtral") {
            "mistral"
        } else if self.model_id.contains("gemma") {
            "gemma"
        } else if self.model_id.contains("qwen") {
            "qwen"
        } else if self.model_id.contains("phi") {
            "phi"
        } else if self.model_id.contains("deepseek") {
            "deepseek"
        } else if self.model_id.contains("llava") {
            "llava"
        } else if self.model_id.contains("vicuna") {
            "vicuna"
        } else {
            "unknown"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let provider = OllamaProvider::from_model_string("ollama/llama3.1:8b", None).unwrap();
        assert_eq!(provider.model_id, "llama3.1:8b");
        assert_eq!(provider.base_url, "http://localhost:11434");

        let provider = OllamaProvider::from_model_string(
            "mistral:7b",
            Some("http://my-ollama:11434".to_string()),
        )
        .unwrap();
        assert_eq!(provider.model_id, "mistral:7b");
        assert_eq!(provider.base_url, "http://my-ollama:11434");
    }

    #[test]
    fn test_capabilities() {
        let provider = OllamaProvider::new(
            "http://localhost:11434".to_string(),
            "llava:13b".to_string(),
        );
        assert!(provider.supports_vision());
        assert_eq!(provider.get_model_family(), "llava");

        let provider = OllamaProvider::new(
            "http://localhost:11434".to_string(),
            "code-llama:34b".to_string(),
        );
        assert!(provider.supports_code());
        assert_eq!(provider.get_model_family(), "llama");

        let provider = OllamaProvider::new(
            "http://localhost:11434".to_string(),
            "mistral:7b".to_string(),
        );
        assert_eq!(provider.get_model_family(), "mistral");
    }

    #[test]
    fn test_popular_models() {
        let models = OllamaProvider::popular_models();
        assert!(models.contains(&"llama3.1:8b"));
        assert!(models.contains(&"mistral:7b"));
        assert!(models.contains(&"llava:13b"));
        assert!(models.len() > 40);
    }

    #[test]
    fn test_message_conversion() {
        let provider = OllamaProvider::new(
            "http://localhost:11434".to_string(),
            "llama3.1:8b".to_string(),
        );

        let messages = json!([
            {"role": "system", "content": "You are helpful"},
            {"role": "user", "content": "Hello", "images": ["image1.jpg"]},
            {"role": "assistant", "content": "Hi there!"}
        ]);

        let ollama_messages = provider
            .convert_openai_to_ollama_messages(&messages)
            .unwrap();
        assert_eq!(ollama_messages.len(), 3);
        assert_eq!(
            ollama_messages[1].images,
            Some(vec!["image1.jpg".to_string()])
        );
    }
}
