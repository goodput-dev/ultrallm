//! Voyage AI provider implementation
//! Advanced embedding models for semantic search and RAG

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// Voyage AI provider for embeddings
pub struct VoyageProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

#[derive(Debug, Serialize)]
struct VoyageEmbedRequest {
    model: String,
    input: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncation: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    encoding_format: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VoyageEmbedResponse {
    object: String,
    data: Vec<VoyageEmbedding>,
    model: String,
    usage: VoyageUsage,
}

#[derive(Debug, Deserialize)]
struct VoyageEmbedding {
    object: String,
    embedding: Vec<f64>,
    index: u32,
}

#[derive(Debug, Deserialize)]
struct VoyageUsage {
    total_tokens: u32,
}

impl VoyageProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("voyage/") {
            model.strip_prefix("voyage/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.voyageai.com/v1"
    }

    /// List of supported Voyage models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // General purpose embedding models
            "voyage-3",
            "voyage-3-lite",
            "voyage-finance-2",
            "voyage-multilingual-2",
            "voyage-law-2",
            "voyage-code-2",
            "voyage-large-2-instruct",
            "voyage-large-2",
            // Legacy models
            "voyage-2",
            "voyage-lite-02-instruct",
            "voyage-1-large",
            "voyage-1",
        ]
    }
}

#[async_trait]
impl ProviderTrait for VoyageProvider {
    async fn chat_completion(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Value> {
        Err(anyhow!(
            "Voyage AI only supports embeddings, not chat completions"
        ))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let request = VoyageEmbedRequest {
            model: self.model_id.clone(),
            input,
            input_type: params
                .get("input_type")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            truncation: params.get("truncation").and_then(|v| v.as_bool()),
            encoding_format: params
                .get("encoding_format")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        };

        let response = self
            .client
            .post(format!("{}/embeddings", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Voyage: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Voyage API error {}: {}", status, error_text));
        }

        let voyage_response: VoyageEmbedResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Voyage response: {}", e))?;

        // Convert to OpenAI format
        let openai_data: Vec<Value> = voyage_response
            .data
            .into_iter()
            .map(|emb| {
                json!({
                    "object": emb.object,
                    "embedding": emb.embedding,
                    "index": emb.index
                })
            })
            .collect();

        Ok(json!({
            "object": voyage_response.object,
            "data": openai_data,
            "model": voyage_response.model,
            "usage": {
                "prompt_tokens": voyage_response.usage.total_tokens,
                "total_tokens": voyage_response.usage.total_tokens
            }
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        // Voyage doesn't have a public models endpoint, return supported models
        let models = Self::supported_models()
            .iter()
            .map(|&model| {
                json!({
                    "id": model,
                    "object": "model",
                    "created": 1677610602,
                    "owned_by": "voyage",
                    "permission": [],
                    "root": model,
                    "parent": null,
                    "capabilities": {
                        "embedding": true,
                        "context_length": self.get_context_length(model),
                        "embedding_dimension": self.get_embedding_dimension(model),
                        "specialization": self.get_specialization(model)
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
            "provider": "voyage",
            "supports_embeddings": true,
            "supports_chat": false,
            "context_length": self.get_context_length(&self.model_id),
            "embedding_dimension": self.get_embedding_dimension(&self.model_id),
            "specialization": self.get_specialization(&self.model_id),
            "model_family": self.get_model_family()
        })
    }

    fn get_provider_name(&self) -> &str {
        "voyage"
    }
}

impl VoyageProvider {
    fn get_context_length(&self, model: &str) -> u32 {
        match model {
            "voyage-3" => 32000,
            "voyage-3-lite" => 32000,
            "voyage-finance-2" => 32000,
            "voyage-multilingual-2" => 32000,
            "voyage-law-2" => 16000,
            "voyage-code-2" => 16000,
            "voyage-large-2-instruct" => 16000,
            "voyage-large-2" => 16000,
            "voyage-2" => 4000,
            "voyage-lite-02-instruct" => 4000,
            "voyage-1-large" => 16000,
            "voyage-1" => 4000,
            _ => 4000, // Default
        }
    }

    fn get_embedding_dimension(&self, model: &str) -> u32 {
        match model {
            "voyage-3" => 1024,
            "voyage-3-lite" => 512,
            "voyage-finance-2" => 1024,
            "voyage-multilingual-2" => 1024,
            "voyage-law-2" => 1024,
            "voyage-code-2" => 1536,
            "voyage-large-2-instruct" => 1024,
            "voyage-large-2" => 1536,
            "voyage-2" => 1024,
            "voyage-lite-02-instruct" => 1024,
            "voyage-1-large" => 1536,
            "voyage-1" => 1024,
            _ => 1024, // Default
        }
    }

    fn get_specialization(&self, model: &str) -> &str {
        match model {
            "voyage-finance-2" => "finance",
            "voyage-multilingual-2" => "multilingual",
            "voyage-law-2" => "legal",
            "voyage-code-2" => "code",
            "voyage-large-2-instruct" => "instruct",
            _ => "general",
        }
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.starts_with("voyage-3") {
            "voyage-3"
        } else if self.model_id.starts_with("voyage-2") {
            "voyage-2"
        } else if self.model_id.contains("large-2") {
            "voyage-large-2"
        } else if self.model_id.starts_with("voyage-1") {
            "voyage-1"
        } else {
            "voyage"
        }
    }

    /// Check if model supports specific features
    pub fn supports_feature(&self, feature: &str) -> bool {
        match feature {
            "instruct" => self.model_id.contains("instruct"),
            "multilingual" => self.model_id.contains("multilingual"),
            "code" => self.model_id.contains("code"),
            "finance" => self.model_id.contains("finance"),
            "law" => self.model_id.contains("law"),
            "large_context" => self.get_context_length(&self.model_id) >= 16000,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        let provider =
            VoyageProvider::from_model_string("voyage/voyage-3", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "voyage-3");

        let provider = VoyageProvider::from_model_string("voyage-finance-2", api_key).unwrap();
        assert_eq!(provider.model_id, "voyage-finance-2");
    }

    #[test]
    fn test_capabilities() {
        let provider = VoyageProvider::new("test".to_string(), "voyage-3".to_string());
        assert_eq!(provider.get_context_length("voyage-3"), 32000);
        assert_eq!(provider.get_embedding_dimension("voyage-3"), 1024);
        assert_eq!(provider.get_specialization("voyage-3"), "general");
        assert!(provider.supports_feature("large_context"));

        let provider = VoyageProvider::new("test".to_string(), "voyage-finance-2".to_string());
        assert_eq!(provider.get_specialization("voyage-finance-2"), "finance");
        assert!(provider.supports_feature("finance"));
        assert!(!provider.supports_feature("code"));

        let provider = VoyageProvider::new("test".to_string(), "voyage-code-2".to_string());
        assert_eq!(provider.get_embedding_dimension("voyage-code-2"), 1536);
        assert!(provider.supports_feature("code"));
    }

    #[test]
    fn test_model_families() {
        let provider = VoyageProvider::new("test".to_string(), "voyage-3-lite".to_string());
        assert_eq!(provider.get_model_family(), "voyage-3");

        let provider =
            VoyageProvider::new("test".to_string(), "voyage-large-2-instruct".to_string());
        assert_eq!(provider.get_model_family(), "voyage-large-2");
        assert!(provider.supports_feature("instruct"));
    }

    #[test]
    fn test_supported_models() {
        let models = VoyageProvider::supported_models();
        assert!(models.contains(&"voyage-3"));
        assert!(models.contains(&"voyage-finance-2"));
        assert!(models.contains(&"voyage-code-2"));
        assert!(models.len() > 10);
    }
}
