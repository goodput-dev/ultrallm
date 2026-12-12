//! xAI provider implementation
//! Grok models with OpenAI compatibility

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::{OpenAIRequest, OpenAIResponse};
use crate::providers::ProviderTrait;

/// xAI provider for Grok models
pub struct XaiProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl XaiProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("xai/") {
            model.strip_prefix("xai/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.x.ai/v1"
    }

    /// List of supported xAI models
    pub fn supported_models() -> Vec<&'static str> {
        vec!["grok-2", "grok-2-vision", "grok-2-mini", "grok-beta"]
    }
}

#[async_trait]
impl ProviderTrait for XaiProvider {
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
            .map_err(|e| anyhow!("Failed to send request to xAI: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("xAI API error {}: {}", status, error_text));
        }

        let xai_response: OpenAIResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse xAI response: {}", e))?;

        Ok(serde_json::to_value(xai_response)?)
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("xAI does not support embeddings via this endpoint"))
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list xAI models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("xAI API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse xAI models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "xai",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_tools": true,
            "supports_system_messages": true,
            "supports_vision": self.model_id.contains("vision")
        })
    }

    fn get_provider_name(&self) -> &str {
        "xai"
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
            frequency_penalty: params.get("frequency_penalty").and_then(|v| v.as_f64()),
            presence_penalty: params.get("presence_penalty").and_then(|v| v.as_f64()),
            stop: params.get("stop").cloned(),
            stream: Some(true),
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
            .map_err(|e| anyhow!("Failed to send streaming request to xAI: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "xAI API streaming error {}: {}",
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

impl XaiProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "grok-2" => 128000,
            "grok-2-vision" => 128000,
            "grok-2-mini" => 128000,
            "grok-beta" => 128000,
            _ => 128000, // Default
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        // Test xai/ prefix
        let provider = XaiProvider::from_model_string("xai/grok-2", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "grok-2");

        // Test direct model name
        let provider = XaiProvider::from_model_string("grok-2-vision", api_key).unwrap();
        assert_eq!(provider.model_id, "grok-2-vision");
    }

    #[test]
    fn test_supported_models() {
        let models = XaiProvider::supported_models();
        assert!(models.contains(&"grok-2"));
        assert!(models.contains(&"grok-2-vision"));
    }

    #[test]
    fn test_max_tokens() {
        let provider = XaiProvider::new("test".to_string(), "grok-2".to_string());
        assert_eq!(provider.get_max_tokens(), 128000);

        let provider = XaiProvider::new("test".to_string(), "grok-2-vision".to_string());
        assert_eq!(provider.get_max_tokens(), 128000);
    }
}
