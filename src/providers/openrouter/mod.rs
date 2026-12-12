//! OpenRouter provider implementation
//! Unified API for accessing multiple LLM providers

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::OpenAIRequest;
use crate::providers::ProviderTrait;

/// OpenRouter provider for unified model access
pub struct OpenRouterProvider {
    client: Client,
    api_key: String,
    model_id: String,
    site_url: Option<String>,
    app_name: Option<String>,
}

impl OpenRouterProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
            site_url: None,
            app_name: None,
        }
    }

    pub fn with_metadata(
        api_key: String,
        model_id: String,
        site_url: Option<String>,
        app_name: Option<String>,
    ) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
            site_url,
            app_name,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("openrouter/") {
            model.strip_prefix("openrouter/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://openrouter.ai/api/v1"
    }
}

#[async_trait]
impl ProviderTrait for OpenRouterProvider {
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

        // Add OpenRouter-specific parameters
        let mut request_value = serde_json::to_value(&request)?;

        // Add provider preferences if specified
        if let Some(provider) = params.get("provider") {
            request_value["provider"] = provider.clone();
        }

        // Add transforms for response format
        if let Some(transforms) = params.get("transforms") {
            request_value["transforms"] = transforms.clone();
        }

        // Add route preferences
        if let Some(route) = params.get("route") {
            request_value["route"] = route.clone();
        }

        let mut request_builder = self
            .client
            .post(format!("{}/chat/completions", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json");

        // Add optional metadata headers
        if let Some(ref site_url) = self.site_url {
            request_builder = request_builder.header("HTTP-Referer", site_url);
        }

        if let Some(ref app_name) = self.app_name {
            request_builder = request_builder.header("X-Title", app_name);
        }

        let response = request_builder
            .json(&request_value)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to OpenRouter: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("OpenRouter API error {}: {}", status, error_text));
        }

        let openrouter_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse OpenRouter response: {}", e))?;

        Ok(openrouter_response)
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
            .map_err(|e| anyhow!("Failed to send embedding request to OpenRouter: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("OpenRouter API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse OpenRouter embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list OpenRouter models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("OpenRouter API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse OpenRouter models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "openrouter",
            "supports_streaming": true,
            "supports_tools": true,
            "supports_vision": self.supports_vision(),
            "supports_function_calling": true,
            "unified_api": true,
            "multiple_providers": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "openrouter"
    }
}

impl OpenRouterProvider {
    fn supports_vision(&self) -> bool {
        // Common vision-capable models on OpenRouter
        self.model_id.contains("vision")
            || self.model_id.contains("gpt-4")
            || self.model_id.contains("claude-3")
            || self.model_id.contains("gemini")
    }

    /// Popular models available on OpenRouter
    pub fn popular_models() -> Vec<&'static str> {
        vec![
            // OpenAI models
            "openai/gpt-4o",
            "openai/gpt-4o-mini",
            "openai/gpt-4-turbo",
            "openai/gpt-3.5-turbo",
            // Anthropic models
            "anthropic/claude-3.5-sonnet",
            "anthropic/claude-3-opus",
            "anthropic/claude-3-haiku",
            // Google models
            "google/gemini-pro-1.5",
            "google/gemini-flash-1.5",
            // Meta models
            "meta-llama/llama-3.1-405b-instruct",
            "meta-llama/llama-3.1-70b-instruct",
            "meta-llama/llama-3.1-8b-instruct",
            // Mistral models
            "mistralai/mistral-large",
            "mistralai/mistral-medium",
            "mistralai/mixtral-8x7b-instruct",
            // Cohere models
            "cohere/command-r-plus",
            "cohere/command-r",
            // Other popular models
            "perplexity/llama-3.1-sonar-large-128k-online",
            "qwen/qwen-2.5-72b-instruct",
            "nvidia/llama-3.1-nemotron-70b-instruct",
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        let provider = OpenRouterProvider::from_model_string(
            "openrouter/anthropic/claude-3.5-sonnet",
            api_key.clone(),
        )
        .unwrap();
        assert_eq!(provider.model_id, "anthropic/claude-3.5-sonnet");

        let provider = OpenRouterProvider::from_model_string("openai/gpt-4o", api_key).unwrap();
        assert_eq!(provider.model_id, "openai/gpt-4o");
    }

    #[test]
    fn test_vision_support() {
        let provider = OpenRouterProvider::new("test".to_string(), "openai/gpt-4o".to_string());
        assert!(provider.supports_vision());

        let provider = OpenRouterProvider::new(
            "test".to_string(),
            "anthropic/claude-3.5-sonnet".to_string(),
        );
        assert!(provider.supports_vision());

        let provider = OpenRouterProvider::new(
            "test".to_string(),
            "meta-llama/llama-3.1-8b-instruct".to_string(),
        );
        assert!(!provider.supports_vision());
    }

    #[test]
    fn test_metadata() {
        let provider = OpenRouterProvider::with_metadata(
            "test".to_string(),
            "openai/gpt-4o".to_string(),
            Some("https://example.com".to_string()),
            Some("MyApp".to_string()),
        );
        assert_eq!(provider.site_url, Some("https://example.com".to_string()));
        assert_eq!(provider.app_name, Some("MyApp".to_string()));
    }

    #[test]
    fn test_popular_models() {
        let models = OpenRouterProvider::popular_models();
        assert!(models.contains(&"openai/gpt-4o"));
        assert!(models.contains(&"anthropic/claude-3.5-sonnet"));
        assert!(models.len() > 15);
    }
}
