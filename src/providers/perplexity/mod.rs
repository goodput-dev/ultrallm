//! Perplexity AI provider implementation
//! Real-time web search and research capabilities

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::OpenAIRequest;
use crate::providers::ProviderTrait;

/// Perplexity AI provider for search-augmented generation
pub struct PerplexityProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl PerplexityProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("perplexity/") {
            model.strip_prefix("perplexity/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.perplexity.ai"
    }

    /// List of supported Perplexity models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Sonar models (online, with search)
            "llama-3.1-sonar-small-128k-online",
            "llama-3.1-sonar-large-128k-online",
            "llama-3.1-sonar-huge-128k-online",
            // Sonar models (chat, without search)
            "llama-3.1-sonar-small-128k-chat",
            "llama-3.1-sonar-large-128k-chat",
            "llama-3.1-sonar-huge-128k-chat",
            // Standard models
            "llama-3.1-8b-instruct",
            "llama-3.1-70b-instruct",
            "mixtral-8x7b-instruct",
            "codellama-34b-instruct",
        ]
    }

    fn is_online_model(&self) -> bool {
        self.model_id.contains("online")
    }

    fn is_sonar_model(&self) -> bool {
        self.model_id.contains("sonar")
    }
}

#[async_trait]
impl ProviderTrait for PerplexityProvider {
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
            tools: None, // Perplexity doesn't support OpenAI-style tools
            tool_choice: None,
        };

        // Add Perplexity-specific parameters for online models
        let mut request_value = serde_json::to_value(&request)?;
        if self.is_online_model() {
            if let Some(search_domain_filter) = params.get("search_domain_filter") {
                request_value["search_domain_filter"] = search_domain_filter.clone();
            }
            if let Some(search_recency_filter) = params.get("search_recency_filter") {
                request_value["search_recency_filter"] = search_recency_filter.clone();
            }
            if let Some(return_images) = params.get("return_images") {
                request_value["return_images"] = return_images.clone();
            }
            if let Some(return_related_questions) = params.get("return_related_questions") {
                request_value["return_related_questions"] = return_related_questions.clone();
            }
        }

        let response = self
            .client
            .post(format!("{}/chat/completions", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request_value)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Perplexity: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Perplexity API error {}: {}", status, error_text));
        }

        let perplexity_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Perplexity response: {}", e))?;

        Ok(perplexity_response)
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("Perplexity does not support embeddings"))
    }

    async fn list_models(&self) -> Result<Value> {
        // Perplexity doesn't have a public models endpoint, return our supported models
        let models = Self::supported_models()
            .iter()
            .map(|&model| {
                json!({
                    "id": model,
                    "object": "model",
                    "created": 1677610602,
                    "owned_by": "perplexity",
                    "permission": [],
                    "root": model,
                    "parent": null,
                    "capabilities": {
                        "search": model.contains("online"),
                        "sonar": model.contains("sonar")
                    }
                })
            })
            .collect::<Vec<_>>();

        Ok(json!({
            "object": "list",
            "data": models
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "perplexity",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_search": self.is_online_model(),
            "supports_citations": self.is_sonar_model(),
            "supports_images": self.is_online_model(),
            "supports_system_messages": true,
            "model_type": if self.is_online_model() {
                "search-augmented"
            } else if self.is_sonar_model() {
                "chat"
            } else {
                "standard"
            }
        })
    }

    fn get_provider_name(&self) -> &str {
        "perplexity"
    }
}

impl PerplexityProvider {
    fn get_max_tokens(&self) -> u32 {
        if self.model_id.contains("128k") {
            128000
        } else {
            match self.model_id.as_str() {
                "llama-3.1-8b-instruct" => 131072,
                "llama-3.1-70b-instruct" => 131072,
                "mixtral-8x7b-instruct" => 32768,
                "codellama-34b-instruct" => 16384,
                _ => 4096, // Default
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        let provider = PerplexityProvider::from_model_string(
            "perplexity/llama-3.1-sonar-large-128k-online",
            api_key.clone(),
        )
        .unwrap();
        assert_eq!(provider.model_id, "llama-3.1-sonar-large-128k-online");

        let provider =
            PerplexityProvider::from_model_string("mixtral-8x7b-instruct", api_key).unwrap();
        assert_eq!(provider.model_id, "mixtral-8x7b-instruct");
    }

    #[test]
    fn test_model_capabilities() {
        let provider = PerplexityProvider::new(
            "test".to_string(),
            "llama-3.1-sonar-large-128k-online".to_string(),
        );
        assert!(provider.is_online_model());
        assert!(provider.is_sonar_model());
        assert_eq!(provider.get_max_tokens(), 128000);

        let provider = PerplexityProvider::new(
            "test".to_string(),
            "llama-3.1-sonar-large-128k-chat".to_string(),
        );
        assert!(!provider.is_online_model());
        assert!(provider.is_sonar_model());

        let provider =
            PerplexityProvider::new("test".to_string(), "llama-3.1-8b-instruct".to_string());
        assert!(!provider.is_online_model());
        assert!(!provider.is_sonar_model());
        assert_eq!(provider.get_max_tokens(), 131072);
    }

    #[test]
    fn test_supported_models() {
        let models = PerplexityProvider::supported_models();
        assert!(models.contains(&"llama-3.1-sonar-large-128k-online"));
        assert!(models.contains(&"mixtral-8x7b-instruct"));
        assert!(models.len() > 8);
    }
}
