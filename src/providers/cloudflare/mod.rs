//! Cloudflare Workers AI provider implementation
//!
//! Supports Cloudflare's Workers AI API for running AI models at the edge.
//! Models include Llama, Mistral, Stable Diffusion, Whisper, and more.

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::{openai_models::ChatCompletionRequest, ProviderTrait};

/// Cloudflare Workers AI base URL
const CLOUDFLARE_AI_BASE_URL: &str = "https://api.cloudflare.com/client/v4/accounts";

/// Cloudflare Workers AI provider client
pub struct CloudflareProvider {
    client: Client,
    account_id: String,
    api_token: String,
    model_id: String,
}

impl CloudflareProvider {
    /// Create a new Cloudflare Workers AI provider client
    pub fn new(account_id: String, api_token: String, model_id: String) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(120))
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            account_id,
            api_token,
            model_id,
        }
    }

    /// Create from model string format: "cloudflare/model-name"
    pub fn from_model_string(model: &str, account_id: String, api_token: String) -> Result<Self> {
        let model_id = if model.starts_with("cloudflare/") {
            model.strip_prefix("cloudflare/").unwrap()
        } else {
            model
        };

        Ok(Self::new(account_id, api_token, model_id.to_string()))
    }

    /// Get the inference endpoint URL for a model
    fn get_inference_url(&self) -> String {
        format!(
            "{}/{}/ai/run/{}",
            CLOUDFLARE_AI_BASE_URL, self.account_id, self.model_id
        )
    }

    /// Check if this is a text generation model
    fn is_text_generation_model(&self) -> bool {
        let text_gen_patterns = [
            "llama",
            "mistral",
            "gemma",
            "phi",
            "qwen",
            "falcon",
            "codellama",
            "openchat",
            "deepseek",
            "hermes",
            "neural-chat",
            "starling",
            "zephyr",
        ];

        let model_lower = self.model_id.to_lowercase();
        text_gen_patterns
            .iter()
            .any(|pattern| model_lower.contains(pattern))
    }

    /// Make a chat completion request
    async fn chat_completion_internal(&self, request: ChatCompletionRequest) -> Result<Value> {
        let url = self.get_inference_url();

        // Build the request body based on model type
        let cloudflare_request = if self.is_text_generation_model() {
            // For text generation models, use the chat format
            let messages: Vec<Value> = request
                .messages
                .iter()
                .map(|msg| {
                    json!({
                        "role": msg.role,
                        "content": msg.content.as_deref().unwrap_or("")
                    })
                })
                .collect();

            let mut req = json!({
                "messages": messages
            });

            if let Some(max_tokens) = request.max_tokens {
                req["max_tokens"] = json!(max_tokens);
            }
            if let Some(temperature) = request.temperature {
                req["temperature"] = json!(temperature);
            }
            if let Some(top_p) = request.top_p {
                req["top_p"] = json!(top_p);
            }

            req
        } else {
            // For other models (embeddings, etc.), use prompt format
            let prompt = self.build_prompt_from_messages(&request.messages);
            json!({
                "prompt": prompt
            })
        };

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_token))
            .header("Content-Type", "application/json")
            .json(&cloudflare_request)
            .send()
            .await
            .context("Failed to send request to Cloudflare Workers AI")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read response from Cloudflare Workers AI")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "Cloudflare Workers AI request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let cloudflare_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse response from Cloudflare Workers AI")?;

        // Convert to OpenAI format
        self.convert_to_openai_format(cloudflare_response, &request.model)
    }

    /// Build a prompt from messages for non-chat models
    fn build_prompt_from_messages(
        &self,
        messages: &[crate::providers::openai_models::ChatMessage],
    ) -> String {
        let mut prompt = String::new();

        for message in messages {
            let content = message.content.as_deref().unwrap_or("");
            match message.role.as_str() {
                "system" => prompt.push_str(&format!("System: {}\n", content)),
                "user" => prompt.push_str(&format!("Human: {}\n", content)),
                "assistant" => prompt.push_str(&format!("Assistant: {}\n", content)),
                _ => prompt.push_str(&format!("{}\n", content)),
            }
        }

        prompt.push_str("Assistant:");
        prompt
    }

    /// Convert Cloudflare response to OpenAI format
    fn convert_to_openai_format(&self, response: Value, model: &str) -> Result<Value> {
        // Cloudflare response format: { "result": { "response": "..." }, "success": true }
        let content = if let Some(result) = response.get("result") {
            if let Some(response_text) = result.get("response") {
                response_text.as_str().unwrap_or("").to_string()
            } else if let Some(generated_text) = result.get("generated_text") {
                generated_text.as_str().unwrap_or("").to_string()
            } else if let Some(text) = result.as_str() {
                text.to_string()
            } else {
                // Handle array responses
                result
                    .as_array()
                    .and_then(|arr| arr.first())
                    .and_then(|item| item.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string()
            }
        } else {
            "".to_string()
        };

        Ok(json!({
            "id": format!("chatcmpl-{}", uuid::Uuid::new_v4()),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": model,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": content
                },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0
            }
        }))
    }
}

#[async_trait]
impl ProviderTrait for CloudflareProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());

        let request = ChatCompletionRequest {
            model,
            messages: serde_json::from_value(messages)?,
            temperature: params
                .get("temperature")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            top_p: params
                .get("top_p")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            n: params.get("n").and_then(|v| v.as_u64().map(|n| n as u32)),
            stream: Some(false),
            stop: params
                .get("stop")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            presence_penalty: params
                .get("presence_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            frequency_penalty: params
                .get("frequency_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            logit_bias: params
                .get("logit_bias")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            user: params
                .get("user")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            tools: None,
            tool_choice: None,
            parallel_tool_calls: None,
            extra_params: params.clone(),
        };

        self.chat_completion_internal(request).await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());

        let parsed_messages: Vec<crate::providers::openai_models::ChatMessage> =
            serde_json::from_value(messages)?;

        let messages_json: Vec<Value> = parsed_messages
            .iter()
            .map(|msg| {
                json!({
                    "role": msg.role,
                    "content": msg.content.as_deref().unwrap_or("")
                })
            })
            .collect();

        let mut cloudflare_request = json!({
            "messages": messages_json,
            "stream": true
        });

        if let Some(max_tokens) = params.get("max_tokens").and_then(|v| v.as_u64()) {
            cloudflare_request["max_tokens"] = json!(max_tokens);
        }
        if let Some(temperature) = params.get("temperature").and_then(|v| v.as_f64()) {
            cloudflare_request["temperature"] = json!(temperature);
        }

        let url = format!(
            "{}/{}/ai/run/{}",
            CLOUDFLARE_AI_BASE_URL, self.account_id, model
        );

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_token))
            .header("Content-Type", "application/json")
            .json(&cloudflare_request)
            .send()
            .await
            .context("Failed to send streaming request to Cloudflare Workers AI")?;

        if !response.status().is_success() {
            return Err(anyhow::anyhow!(
                "Cloudflare Workers AI streaming request failed with status {}",
                response.status()
            ));
        }

        Ok(Some(response))
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let input_text = if let Some(s) = input.as_str() {
            vec![s.to_string()]
        } else if let Some(arr) = input.as_array() {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        } else {
            return Err(anyhow::anyhow!("Invalid input format for embeddings"));
        };

        // Use the bge-base-en-v1.5 model for embeddings by default
        let embedding_model = "@cf/baai/bge-base-en-v1.5";
        let url = format!(
            "{}/{}/ai/run/{}",
            CLOUDFLARE_AI_BASE_URL, self.account_id, embedding_model
        );

        let cloudflare_request = json!({
            "text": input_text
        });

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_token))
            .header("Content-Type", "application/json")
            .json(&cloudflare_request)
            .send()
            .await
            .context("Failed to send embeddings request to Cloudflare Workers AI")?;

        let status = response.status();
        let response_bytes = response.bytes().await?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "Cloudflare Workers AI embeddings request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let cloudflare_response: Value = serde_json::from_slice(&response_bytes)?;

        // Convert to OpenAI embeddings format
        let embeddings = cloudflare_response
            .get("result")
            .and_then(|r| r.get("data"))
            .cloned()
            .unwrap_or_else(|| json!([]));

        let data: Vec<Value> = if let Some(arr) = embeddings.as_array() {
            arr.iter()
                .enumerate()
                .map(|(i, emb)| {
                    json!({
                        "object": "embedding",
                        "index": i,
                        "embedding": emb
                    })
                })
                .collect()
        } else {
            vec![json!({
                "object": "embedding",
                "index": 0,
                "embedding": embeddings
            })]
        };

        Ok(json!({
            "object": "list",
            "data": data,
            "model": embedding_model,
            "usage": {
                "prompt_tokens": 0,
                "total_tokens": 0
            }
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        // Return commonly used Cloudflare Workers AI models
        Ok(json!({
            "object": "list",
            "data": [
                {"id": "cloudflare/@cf/meta/llama-3.1-8b-instruct", "object": "model", "owned_by": "cloudflare"},
                {"id": "cloudflare/@cf/meta/llama-3-8b-instruct", "object": "model", "owned_by": "cloudflare"},
                {"id": "cloudflare/@cf/mistral/mistral-7b-instruct-v0.2", "object": "model", "owned_by": "cloudflare"},
                {"id": "cloudflare/@cf/google/gemma-7b-it-lora", "object": "model", "owned_by": "cloudflare"},
                {"id": "cloudflare/@cf/qwen/qwen1.5-14b-chat-awq", "object": "model", "owned_by": "cloudflare"},
                {"id": "cloudflare/@cf/deepseek-ai/deepseek-math-7b-instruct", "object": "model", "owned_by": "cloudflare"},
                {"id": "cloudflare/@cf/baai/bge-base-en-v1.5", "object": "model", "owned_by": "cloudflare"},
                {"id": "cloudflare/@cf/baai/bge-large-en-v1.5", "object": "model", "owned_by": "cloudflare"}
            ]
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "cloudflare",
            "account_id": self.account_id,
            "model_id": self.model_id,
            "supports_streaming": true,
            "supports_function_calling": false,
            "supports_vision": false
        })
    }

    fn get_provider_name(&self) -> &str {
        "cloudflare"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_model_string() {
        let provider = CloudflareProvider::from_model_string(
            "cloudflare/@cf/meta/llama-3-8b-instruct",
            "account-123".to_string(),
            "token-abc".to_string(),
        )
        .unwrap();

        assert_eq!(provider.model_id, "@cf/meta/llama-3-8b-instruct");
        assert_eq!(provider.account_id, "account-123");
    }

    #[test]
    fn test_inference_url() {
        let provider = CloudflareProvider::new(
            "my-account".to_string(),
            "my-token".to_string(),
            "@cf/meta/llama-3-8b-instruct".to_string(),
        );

        let url = provider.get_inference_url();
        assert_eq!(
            url,
            "https://api.cloudflare.com/client/v4/accounts/my-account/ai/run/@cf/meta/llama-3-8b-instruct"
        );
    }

    #[test]
    fn test_is_text_generation_model() {
        let llama_provider = CloudflareProvider::new(
            "acc".to_string(),
            "tok".to_string(),
            "@cf/meta/llama-3-8b-instruct".to_string(),
        );
        assert!(llama_provider.is_text_generation_model());

        let embedding_provider = CloudflareProvider::new(
            "acc".to_string(),
            "tok".to_string(),
            "@cf/baai/bge-base-en-v1.5".to_string(),
        );
        assert!(!embedding_provider.is_text_generation_model());
    }
}
