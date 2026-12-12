//! Zhipu AI (ChatGLM) provider implementation
//! High-performance Chinese LLM with advanced reasoning capabilities
//! API is OpenAI-like with some variations

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::{OpenAIRequest, OpenAIResponse};
use crate::providers::ProviderTrait;

/// Zhipu AI provider for ChatGLM models
pub struct ZhipuProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl ZhipuProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("zhipu/") {
            model.strip_prefix("zhipu/").unwrap().to_string()
        } else if model.starts_with("chatglm/") {
            model.strip_prefix("chatglm/").unwrap().to_string()
        } else if model.starts_with("glm/") {
            model.strip_prefix("glm/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://open.bigmodel.cn/api/paas/v4"
    }

    /// List of supported Zhipu AI models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // GLM-4 series
            "glm-4",
            "glm-4-plus",
            "glm-4-air",
            "glm-4-airx",
            "glm-4-flash",
            "glm-4-long", // 1M context
            "glm-4v",     // Vision
            "glm-4v-plus",
            // GLM-3 series
            "glm-3-turbo",
            // Embeddings
            "embedding-2",
            "embedding-3",
        ]
    }

    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "glm-4" | "glm-4-plus" => 8192,
            "glm-4-air" | "glm-4-airx" => 8192,
            "glm-4-flash" => 4096,
            "glm-4-long" => 8192,
            "glm-4v" | "glm-4v-plus" => 4096,
            "glm-3-turbo" => 8192,
            _ => 4096,
        }
    }

    fn get_context_window(&self) -> u32 {
        match self.model_id.as_str() {
            "glm-4" | "glm-4-plus" => 128000,
            "glm-4-air" | "glm-4-airx" => 128000,
            "glm-4-flash" => 128000,
            "glm-4-long" => 1000000, // 1M
            "glm-4v" | "glm-4v-plus" => 8192,
            "glm-3-turbo" => 128000,
            _ => 128000,
        }
    }

    fn supports_vision(&self) -> bool {
        matches!(self.model_id.as_str(), "glm-4v" | "glm-4v-plus")
    }
}

#[async_trait]
impl ProviderTrait for ZhipuProvider {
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
            stream: Some(false),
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
            .map_err(|e| anyhow!("Failed to send request to Zhipu AI: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Zhipu AI API error {}: {}", status, error_text));
        }

        let zhipu_response: OpenAIResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Zhipu AI response: {}", e))?;

        Ok(serde_json::to_value(zhipu_response)?)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("embedding-2");

        let request = json!({
            "model": model,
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
            .map_err(|e| anyhow!("Failed to send embedding request to Zhipu AI: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Zhipu AI embedding error {}: {}",
                status,
                error_text
            ));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        // Zhipu doesn't have a public models endpoint, return static list
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| json!({
                "id": m,
                "object": "model",
                "owned_by": "zhipu"
            })).collect::<Vec<_>>()
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "zhipu",
            "max_tokens": self.get_max_tokens(),
            "context_window": self.get_context_window(),
            "supports_streaming": true,
            "supports_tools": true,
            "supports_vision": self.supports_vision(),
            "supports_system_messages": true,
            "supports_embeddings": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "zhipu"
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
            .map_err(|e| anyhow!("Failed to send streaming request to Zhipu AI: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Zhipu AI streaming error {}: {}",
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

        // Test zhipu/ prefix
        let provider = ZhipuProvider::from_model_string("zhipu/glm-4", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "glm-4");

        // Test chatglm/ prefix
        let provider =
            ZhipuProvider::from_model_string("chatglm/glm-4-plus", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "glm-4-plus");

        // Test glm/ prefix
        let provider = ZhipuProvider::from_model_string("glm/glm-4v", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "glm-4v");

        // Test direct model name
        let provider = ZhipuProvider::from_model_string("glm-4-flash", api_key).unwrap();
        assert_eq!(provider.model_id, "glm-4-flash");
    }

    #[test]
    fn test_supported_models() {
        let models = ZhipuProvider::supported_models();
        assert!(models.contains(&"glm-4"));
        assert!(models.contains(&"glm-4-plus"));
        assert!(models.contains(&"glm-4v"));
        assert!(models.contains(&"embedding-2"));
    }

    #[test]
    fn test_context_window() {
        let provider = ZhipuProvider::new("test".to_string(), "glm-4-long".to_string());
        assert_eq!(provider.get_context_window(), 1000000); // 1M

        let provider = ZhipuProvider::new("test".to_string(), "glm-4".to_string());
        assert_eq!(provider.get_context_window(), 128000); // 128k
    }

    #[test]
    fn test_vision_support() {
        let provider = ZhipuProvider::new("test".to_string(), "glm-4v".to_string());
        assert!(provider.supports_vision());

        let provider = ZhipuProvider::new("test".to_string(), "glm-4".to_string());
        assert!(!provider.supports_vision());
    }
}
