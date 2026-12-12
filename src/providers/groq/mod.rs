//! Groq provider implementation
//! High-performance inference API with OpenAI compatibility

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::{OpenAIRequest, OpenAIResponse};
use crate::providers::ProviderTrait;

/// Groq provider for fast inference
pub struct GroqProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl GroqProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("groq/") {
            model.strip_prefix("groq/").unwrap().to_string()
        } else {
            model.to_string() // Allow direct model names
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.groq.com/openai/v1"
    }

    /// List of supported Groq models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            "llama-3.1-405b-reasoning",
            "llama-3.1-70b-versatile",
            "llama-3.1-8b-instant",
            "llama-3.2-90b-text-preview",
            "llama-3.2-11b-text-preview",
            "llama-3.2-3b-preview",
            "llama-3.2-1b-preview",
            "llama3-groq-70b-8192-tool-use-preview",
            "llama3-groq-8b-8192-tool-use-preview",
            "mixtral-8x7b-32768",
            "gemma-7b-it",
            "gemma2-9b-it",
        ]
    }
}

#[async_trait]
impl ProviderTrait for GroqProvider {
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
            frequency_penalty: _params.get("frequency_penalty").and_then(|v| v.as_f64()),
            presence_penalty: _params.get("presence_penalty").and_then(|v| v.as_f64()),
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
            .map_err(|e| anyhow!("Failed to send request to Groq: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Groq API error {}: {}", status, error_text));
        }

        let groq_response: OpenAIResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Groq response: {}", e))?;

        // Convert to standard format
        Ok(serde_json::to_value(groq_response)?)
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("Groq does not support embeddings"))
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Groq models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Groq API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Groq models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "groq",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_tools": true,
            "supports_system_messages": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "groq"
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
            .map_err(|e| anyhow!("Failed to send streaming request to Groq: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Groq API streaming error {}: {}",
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

impl GroqProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "llama-3.1-405b-reasoning" => 131072,
            "llama-3.1-70b-versatile" => 131072,
            "llama-3.1-8b-instant" => 131072,
            "llama-3.2-90b-text-preview" => 131072,
            "llama-3.2-11b-text-preview" => 131072,
            "llama-3.2-3b-preview" => 8192,
            "llama-3.2-1b-preview" => 8192,
            "llama3-groq-70b-8192-tool-use-preview" => 8192,
            "llama3-groq-8b-8192-tool-use-preview" => 8192,
            "mixtral-8x7b-32768" => 32768,
            "gemma-7b-it" => 8192,
            "gemma2-9b-it" => 8192,
            _ => 8192, // Default
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        // Test groq/ prefix
        let provider =
            GroqProvider::from_model_string("groq/llama-3.1-70b-versatile", api_key.clone())
                .unwrap();
        assert_eq!(provider.model_id, "llama-3.1-70b-versatile");

        // Test direct model name
        let provider = GroqProvider::from_model_string("mixtral-8x7b-32768", api_key).unwrap();
        assert_eq!(provider.model_id, "mixtral-8x7b-32768");
    }

    #[test]
    fn test_supported_models() {
        let models = GroqProvider::supported_models();
        assert!(models.contains(&"llama-3.1-70b-versatile"));
        assert!(models.contains(&"mixtral-8x7b-32768"));
        assert!(models.len() > 10);
    }

    #[test]
    fn test_max_tokens() {
        let provider = GroqProvider::new("test".to_string(), "llama-3.1-70b-versatile".to_string());
        assert_eq!(provider.get_max_tokens(), 131072);

        let provider = GroqProvider::new("test".to_string(), "mixtral-8x7b-32768".to_string());
        assert_eq!(provider.get_max_tokens(), 32768);
    }
}
