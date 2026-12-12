//! Mistral AI provider implementation
//! High-quality multilingual models with structured outputs

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::{OpenAIRequest, OpenAIResponse};
use crate::providers::ProviderTrait;

/// Mistral AI provider
pub struct MistralProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl MistralProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("mistral/") {
            model.strip_prefix("mistral/").unwrap().to_string()
        } else {
            model.to_string() // Allow direct model names
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.mistral.ai/v1"
    }

    /// List of supported Mistral models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            "mistral-large-latest",
            "mistral-large-2407",
            "mistral-large-2402",
            "mistral-medium-latest",
            "mistral-medium-2312",
            "mistral-small-latest",
            "mistral-small-2402",
            "mistral-small-2312",
            "mistral-tiny",
            "open-mistral-7b",
            "open-mixtral-8x7b",
            "open-mixtral-8x22b",
            "codestral-latest",
            "codestral-2405",
            "ministral-8b-latest",
            "ministral-3b-latest",
            "pixtral-12b-2409",
            "open-mistral-nemo",
            "open-codestral-mamba",
        ]
    }
}

#[async_trait]
impl ProviderTrait for MistralProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Value> {
        let request = OpenAIRequest {
            model: self.model_id.clone(),
            messages,
            temperature: _params.get("temperature").and_then(|v| v.as_f64()),
            max_tokens: _params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: _params.get("top_p").and_then(|v| v.as_f64()),
            frequency_penalty: None, // Mistral doesn't support frequency_penalty
            presence_penalty: None,  // Mistral doesn't support presence_penalty
            stop: _params.get("stop").cloned(),
            stream: _params.get("stream").and_then(|v| v.as_bool()),
            tools: _params.get("tools").cloned(),
            tool_choice: _params.get("tool_choice").cloned(),
        };

        let response = self
            .client
            .post(format!("{}/chat/completions", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Mistral: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Mistral API error {}: {}", status, error_text));
        }

        let mistral_response: OpenAIResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Mistral response: {}", e))?;

        // Convert to standard format
        Ok(serde_json::to_value(mistral_response)?)
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        // Mistral Embed API
        let request = json!({
            "model": "mistral-embed",
            "input": input
        });

        let response = self
            .client
            .post(format!("{}/embeddings", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Mistral: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Mistral API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Mistral embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Mistral models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Mistral API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Mistral models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "mistral",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_tools": self.supports_tools(),
            "supports_system_messages": true,
            "supports_json_mode": self.supports_json_mode(),
            "supports_function_calling": self.supports_tools()
        })
    }

    fn get_provider_name(&self) -> &str {
        "mistral"
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let request = OpenAIRequest {
            model: self.model_id.clone(),
            messages,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            frequency_penalty: None, // Mistral doesn't support frequency_penalty
            presence_penalty: None,  // Mistral doesn't support presence_penalty
            stop: params.get("stop").cloned(),
            stream: Some(true), // Enable streaming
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
            .map_err(|e| anyhow!("Failed to send streaming request to Mistral: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Mistral API streaming error {}: {}",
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

impl MistralProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "mistral-large-latest" | "mistral-large-2407" | "mistral-large-2402" => 128000,
            "mistral-medium-latest" | "mistral-medium-2312" => 32000,
            "mistral-small-latest" | "mistral-small-2402" | "mistral-small-2312" => 32000,
            "open-mixtral-8x7b" => 32000,
            "open-mixtral-8x22b" => 65000,
            "codestral-latest" | "codestral-2405" => 32000,
            "pixtral-12b-2409" => 128000,
            "open-mistral-nemo" => 128000,
            "ministral-8b-latest" => 128000,
            "ministral-3b-latest" => 128000,
            _ => 8192, // Default for older models
        }
    }

    fn supports_tools(&self) -> bool {
        matches!(
            self.model_id.as_str(),
            "mistral-large-latest"
                | "mistral-large-2407"
                | "mistral-large-2402"
                | "mistral-medium-latest"
                | "mistral-medium-2312"
                | "mistral-small-latest"
                | "mistral-small-2402"
                | "open-mixtral-8x7b"
                | "open-mixtral-8x22b"
                | "ministral-8b-latest"
        )
    }

    fn supports_json_mode(&self) -> bool {
        matches!(
            self.model_id.as_str(),
            "mistral-large-latest"
                | "mistral-large-2407"
                | "mistral-large-2402"
                | "mistral-medium-latest"
                | "mistral-medium-2312"
                | "mistral-small-latest"
                | "mistral-small-2402"
                | "open-mixtral-8x7b"
                | "open-mixtral-8x22b"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        // Test mistral/ prefix
        let provider =
            MistralProvider::from_model_string("mistral/mistral-large-latest", api_key.clone())
                .unwrap();
        assert_eq!(provider.model_id, "mistral-large-latest");

        // Test direct model name
        let provider = MistralProvider::from_model_string("open-mixtral-8x7b", api_key).unwrap();
        assert_eq!(provider.model_id, "open-mixtral-8x7b");
    }

    #[test]
    fn test_supported_models() {
        let models = MistralProvider::supported_models();
        assert!(models.contains(&"mistral-large-latest"));
        assert!(models.contains(&"open-mixtral-8x7b"));
        assert!(models.len() > 15);
    }

    #[test]
    fn test_capabilities() {
        let provider = MistralProvider::new("test".to_string(), "mistral-large-latest".to_string());
        assert!(provider.supports_tools());
        assert!(provider.supports_json_mode());
        assert_eq!(provider.get_max_tokens(), 128000);

        let provider = MistralProvider::new("test".to_string(), "mistral-tiny".to_string());
        assert!(!provider.supports_tools());
        assert!(!provider.supports_json_mode());
    }
}
