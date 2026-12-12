//! Fireworks AI provider implementation
//! Fast inference for open-source models

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::OpenAIRequest;
use crate::providers::ProviderTrait;

/// Fireworks AI provider
pub struct FireworksProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl FireworksProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("fireworks_ai/") || model.starts_with("fireworks/") {
            model.split('/').nth(1).unwrap_or(model).to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.fireworks.ai/inference/v1"
    }

    /// List of supported Fireworks models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Chat models
            "accounts/fireworks/models/llama-v3p1-405b-instruct",
            "accounts/fireworks/models/llama-v3p1-70b-instruct",
            "accounts/fireworks/models/llama-v3p1-8b-instruct",
            "accounts/fireworks/models/llama-v3-70b-instruct",
            "accounts/fireworks/models/llama-v3-8b-instruct",
            "accounts/fireworks/models/mixtral-8x7b-instruct",
            "accounts/fireworks/models/mixtral-8x22b-instruct",
            "accounts/fireworks/models/qwen2-72b-instruct",
            "accounts/fireworks/models/gemma2-9b-it",
            "accounts/fireworks/models/yi-large",
            // Code models
            "accounts/fireworks/models/starcoder-16b",
            "accounts/fireworks/models/starcoder-7b",
            "accounts/fireworks/models/deepseek-coder-34b-instruct",
            // Function calling models
            "accounts/fireworks/models/firefunction-v1",
            "accounts/fireworks/models/firefunction-v2",
            // Embedding models
            "nomic-ai/nomic-embed-text-v1.5",
            "WhereIsAI/UAE-Large-V1",
            "thenlper/gte-large",
            "thenlper/gte-base",
        ]
    }
}

#[async_trait]
impl ProviderTrait for FireworksProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let request = OpenAIRequest {
            model: self.model_id.clone(),
            messages,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            frequency_penalty: params.get("frequency_penalty").and_then(|v| v.as_f64()),
            presence_penalty: params.get("presence_penalty").and_then(|v| v.as_f64()),
            stop: params.get("stop").cloned(),
            stream: params.get("stream").and_then(|v| v.as_bool()),
            tools: params.get("tools").cloned(),
            tool_choice: params.get("tool_choice").cloned(),
        };

        let response = self
            .client
            .post(format!("{}/chat/completions", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Fireworks: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Fireworks API error {}: {}", status, error_text));
        }

        let fireworks_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Fireworks response: {}", e))?;

        Ok(fireworks_response)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let request = json!({
            "model": self.model_id,
            "input": input,
            "encoding_format": params.get("encoding_format").unwrap_or(&json!("float"))
        });

        let response = self
            .client
            .post(format!("{}/embeddings", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Fireworks: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Fireworks API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Fireworks embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Fireworks models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Fireworks API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Fireworks models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "fireworks_ai",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_tools": self.supports_tools(),
            "supports_function_calling": self.supports_function_calling(),
            "supports_embeddings": self.supports_embeddings(),
            "open_source": true,
            "fast_inference": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "fireworks_ai"
    }
}

impl FireworksProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            id if id.contains("llama-v3p1-405b") => 131072,
            id if id.contains("llama-v3p1-70b") => 131072,
            id if id.contains("llama-v3p1-8b") => 131072,
            id if id.contains("llama-v3-70b") => 8192,
            id if id.contains("llama-v3-8b") => 8192,
            id if id.contains("mixtral-8x22b") => 65536,
            id if id.contains("mixtral-8x7b") => 32768,
            id if id.contains("qwen2-72b") => 32768,
            id if id.contains("starcoder") => 8192,
            id if id.contains("deepseek-coder") => 16384,
            _ => 4096, // Default
        }
    }

    fn supports_tools(&self) -> bool {
        self.model_id.contains("firefunction")
            || self.model_id.contains("llama-v3")
            || self.model_id.contains("mixtral")
    }

    fn supports_function_calling(&self) -> bool {
        self.model_id.contains("firefunction")
    }

    fn supports_embeddings(&self) -> bool {
        self.model_id.contains("embed")
            || self.model_id.contains("nomic")
            || self.model_id.contains("gte")
            || self.model_id.contains("UAE")
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.contains("llama") {
            "llama"
        } else if self.model_id.contains("mixtral") {
            "mixtral"
        } else if self.model_id.contains("qwen") {
            "qwen"
        } else if self.model_id.contains("starcoder") {
            "starcoder"
        } else if self.model_id.contains("firefunction") {
            "firefunction"
        } else if self.supports_embeddings() {
            "embedding"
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
        let api_key = "test-key".to_string();

        let provider = FireworksProvider::from_model_string(
            "fireworks_ai/llama-v3p1-70b-instruct",
            api_key.clone(),
        )
        .unwrap();
        assert_eq!(provider.model_id, "llama-v3p1-70b-instruct");

        let provider = FireworksProvider::from_model_string(
            "accounts/fireworks/models/mixtral-8x7b-instruct",
            api_key,
        )
        .unwrap();
        assert_eq!(
            provider.model_id,
            "accounts/fireworks/models/mixtral-8x7b-instruct"
        );
    }

    #[test]
    fn test_capabilities() {
        let provider = FireworksProvider::new(
            "test".to_string(),
            "accounts/fireworks/models/firefunction-v2".to_string(),
        );
        assert!(provider.supports_tools());
        assert!(provider.supports_function_calling());
        assert!(!provider.supports_embeddings());

        let provider = FireworksProvider::new(
            "test".to_string(),
            "nomic-ai/nomic-embed-text-v1.5".to_string(),
        );
        assert!(provider.supports_embeddings());
        assert!(!provider.supports_function_calling());
    }

    #[test]
    fn test_supported_models() {
        let models = FireworksProvider::supported_models();
        assert!(models.contains(&"accounts/fireworks/models/llama-v3p1-405b-instruct"));
        assert!(models.contains(&"accounts/fireworks/models/firefunction-v2"));
        assert!(models.len() > 15);
    }
}
