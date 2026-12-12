//! Deepseek provider implementation
//! High-performance reasoning and coding AI with OpenAI compatibility

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::{OpenAIRequest, OpenAIResponse};
use crate::providers::ProviderTrait;

/// Deepseek provider for reasoning and coding tasks
pub struct DeepseekProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl DeepseekProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("deepseek/") {
            model.strip_prefix("deepseek/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.deepseek.com/v1"
    }

    /// List of supported Deepseek models
    pub fn supported_models() -> Vec<&'static str> {
        vec!["deepseek-chat", "deepseek-coder", "deepseek-reasoner"]
    }
}

#[async_trait]
impl ProviderTrait for DeepseekProvider {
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
            .map_err(|e| anyhow!("Failed to send request to Deepseek: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Deepseek API error {}: {}", status, error_text));
        }

        let deepseek_response: OpenAIResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Deepseek response: {}", e))?;

        Ok(serde_json::to_value(deepseek_response)?)
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!(
            "Deepseek does not support embeddings via this endpoint"
        ))
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Deepseek models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Deepseek API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Deepseek models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "deepseek",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_tools": true,
            "supports_system_messages": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "deepseek"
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
            .map_err(|e| anyhow!("Failed to send streaming request to Deepseek: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Deepseek API streaming error {}: {}",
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

impl DeepseekProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "deepseek-chat" => 128000,
            "deepseek-coder" => 128000,
            "deepseek-reasoner" => 128000,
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

        // Test deepseek/ prefix
        let provider =
            DeepseekProvider::from_model_string("deepseek/deepseek-chat", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "deepseek-chat");

        // Test direct model name
        let provider = DeepseekProvider::from_model_string("deepseek-coder", api_key).unwrap();
        assert_eq!(provider.model_id, "deepseek-coder");
    }

    #[test]
    fn test_supported_models() {
        let models = DeepseekProvider::supported_models();
        assert!(models.contains(&"deepseek-chat"));
        assert!(models.contains(&"deepseek-coder"));
        assert!(models.contains(&"deepseek-reasoner"));
    }

    #[test]
    fn test_max_tokens() {
        let provider = DeepseekProvider::new("test".to_string(), "deepseek-chat".to_string());
        assert_eq!(provider.get_max_tokens(), 128000);

        let provider = DeepseekProvider::new("test".to_string(), "deepseek-coder".to_string());
        assert_eq!(provider.get_max_tokens(), 128000);
    }
}
