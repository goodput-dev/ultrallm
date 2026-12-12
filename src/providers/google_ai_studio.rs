//! Google AI Studio (Gemini) provider implementation
//! Direct access to Gemini models via Google's AI Studio API
//! Uses OpenAI-compatible endpoint for easy integration

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::{OpenAIRequest, OpenAIResponse};
use crate::providers::ProviderTrait;

/// Google AI Studio provider for Gemini models
pub struct GoogleAIStudioProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl GoogleAIStudioProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("google_ai_studio/") {
            model.strip_prefix("google_ai_studio/").unwrap().to_string()
        } else if model.starts_with("gemini/") {
            model.strip_prefix("gemini/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://generativelanguage.googleapis.com/v1beta/openai"
    }

    /// List of supported Google AI Studio models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Gemini 2.x models
            "gemini-2.0-flash",
            "gemini-2.0-flash-lite",
            "gemini-2.0-flash-exp",
            // Gemini 1.5 models
            "gemini-1.5-pro",
            "gemini-1.5-pro-latest",
            "gemini-1.5-flash",
            "gemini-1.5-flash-latest",
            "gemini-1.5-flash-8b",
            // Embedding models
            "text-embedding-004",
            "embedding-001",
        ]
    }

    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "gemini-2.0-flash" | "gemini-2.0-flash-lite" | "gemini-2.0-flash-exp" => 8192,
            "gemini-1.5-pro" | "gemini-1.5-pro-latest" => 8192,
            "gemini-1.5-flash" | "gemini-1.5-flash-latest" | "gemini-1.5-flash-8b" => 8192,
            _ => 8192,
        }
    }

    fn get_context_window(&self) -> u32 {
        match self.model_id.as_str() {
            "gemini-2.0-flash" | "gemini-2.0-flash-lite" | "gemini-2.0-flash-exp" => 1048576, // 1M
            "gemini-1.5-pro" | "gemini-1.5-pro-latest" => 2097152,                            // 2M
            "gemini-1.5-flash" | "gemini-1.5-flash-latest" => 1048576,                        // 1M
            "gemini-1.5-flash-8b" => 1048576,                                                 // 1M
            _ => 1048576,
        }
    }
}

#[async_trait]
impl ProviderTrait for GoogleAIStudioProvider {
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
            .map_err(|e| anyhow!("Failed to send request to Google AI Studio: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Google AI Studio API error {}: {}",
                status,
                error_text
            ));
        }

        let gemini_response: OpenAIResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Google AI Studio response: {}", e))?;

        Ok(serde_json::to_value(gemini_response)?)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("text-embedding-004");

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
            .map_err(|e| {
                anyhow!(
                    "Failed to send embedding request to Google AI Studio: {}",
                    e
                )
            })?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Google AI Studio embedding error {}: {}",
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
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Google AI Studio models: {}", e))?;

        if !response.status().is_success() {
            // Return static list if API fails
            return Ok(json!({
                "object": "list",
                "data": Self::supported_models().iter().map(|m| json!({
                    "id": m,
                    "object": "model",
                    "owned_by": "google"
                })).collect::<Vec<_>>()
            }));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "google_ai_studio",
            "max_tokens": self.get_max_tokens(),
            "context_window": self.get_context_window(),
            "supports_streaming": true,
            "supports_tools": true,
            "supports_vision": true,
            "supports_system_messages": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "google_ai_studio"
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
            .map_err(|e| {
                anyhow!(
                    "Failed to send streaming request to Google AI Studio: {}",
                    e
                )
            })?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Google AI Studio streaming error {}: {}",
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

        // Test google_ai_studio/ prefix
        let provider = GoogleAIStudioProvider::from_model_string(
            "google_ai_studio/gemini-2.0-flash",
            api_key.clone(),
        )
        .unwrap();
        assert_eq!(provider.model_id, "gemini-2.0-flash");

        // Test gemini/ prefix
        let provider =
            GoogleAIStudioProvider::from_model_string("gemini/gemini-1.5-pro", api_key.clone())
                .unwrap();
        assert_eq!(provider.model_id, "gemini-1.5-pro");

        // Test direct model name
        let provider =
            GoogleAIStudioProvider::from_model_string("gemini-2.0-flash", api_key).unwrap();
        assert_eq!(provider.model_id, "gemini-2.0-flash");
    }

    #[test]
    fn test_supported_models() {
        let models = GoogleAIStudioProvider::supported_models();
        assert!(models.contains(&"gemini-2.0-flash"));
        assert!(models.contains(&"gemini-1.5-pro"));
        assert!(models.contains(&"text-embedding-004"));
    }

    #[test]
    fn test_context_window() {
        let provider =
            GoogleAIStudioProvider::new("test".to_string(), "gemini-1.5-pro".to_string());
        assert_eq!(provider.get_context_window(), 2097152); // 2M tokens

        let provider =
            GoogleAIStudioProvider::new("test".to_string(), "gemini-2.0-flash".to_string());
        assert_eq!(provider.get_context_window(), 1048576); // 1M tokens
    }
}
