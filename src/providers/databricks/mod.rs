//! Databricks provider implementation
//! Enterprise-scale ML platform with foundation model APIs

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::openai_models::OpenAIRequest;
use crate::providers::ProviderTrait;

/// Databricks provider
pub struct DatabricksProvider {
    client: Client,
    token: String,
    workspace_url: String,
    model_id: String,
}

impl DatabricksProvider {
    pub fn new(token: String, workspace_url: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            token,
            workspace_url,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, token: String, workspace_url: String) -> Result<Self> {
        let model_id = if model.starts_with("databricks/") {
            model.strip_prefix("databricks/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(token, workspace_url, model_id))
    }

    fn get_base_url(&self) -> String {
        format!(
            "{}/serving-endpoints",
            self.workspace_url.trim_end_matches('/')
        )
    }

    /// List of supported Databricks models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Databricks Foundation Models
            "databricks-dbrx-instruct",
            "databricks-meta-llama-3-1-405b-instruct",
            "databricks-meta-llama-3-1-70b-instruct",
            "databricks-meta-llama-3-1-8b-instruct",
            "databricks-meta-llama-3-70b-instruct",
            "databricks-meta-llama-3-8b-instruct",
            "databricks-mixtral-8x7b-instruct",
            "databricks-mpt-30b-instruct",
            "databricks-mpt-7b-instruct",
            // BGE Embedding Models
            "databricks-bge-large-en",
            "databricks-gte-large-en",
            // Custom endpoints (example names)
            "llama-2-70b-chat",
            "llama-2-13b-chat",
            "llama-2-7b-chat",
            "code-llama-34b",
            "code-llama-13b",
            "stable-diffusion-xl",
            "whisper-large-v3",
        ]
    }

    fn is_foundation_model(&self) -> bool {
        self.model_id.starts_with("databricks-")
    }

    fn get_endpoint_url(&self) -> String {
        if self.is_foundation_model() {
            format!("{}/{}/invocations", self.get_base_url(), self.model_id)
        } else {
            // Custom model endpoint
            format!("{}/{}/invocations", self.get_base_url(), self.model_id)
        }
    }
}

#[async_trait]
impl ProviderTrait for DatabricksProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let request = if self.is_foundation_model() {
            // Use OpenAI-compatible format for foundation models
            OpenAIRequest {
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
            }
        } else {
            // Custom model format may vary
            OpenAIRequest {
                model: self.model_id.clone(),
                messages,
                temperature: params.get("temperature").and_then(|v| v.as_f64()),
                max_tokens: params
                    .get("max_tokens")
                    .and_then(|v| v.as_u64().map(|n| n as u32)),
                top_p: params.get("top_p").and_then(|v| v.as_f64()),
                frequency_penalty: None,
                presence_penalty: None,
                stop: params.get("stop").cloned(),
                stream: params.get("stream").and_then(|v| v.as_bool()),
                tools: None,
                tool_choice: None,
            }
        };

        let request_body = if self.is_foundation_model() {
            serde_json::to_value(&request)?
        } else {
            // Wrap in dataframe format for custom models
            json!({
                "dataframe_records": [request]
            })
        };

        let response = self
            .client
            .post(self.get_endpoint_url())
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .json(&request_body)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Databricks: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Databricks API error {}: {}", status, error_text));
        }

        let databricks_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Databricks response: {}", e))?;

        // Foundation models return OpenAI-compatible format
        if self.is_foundation_model() {
            Ok(databricks_response)
        } else {
            // Convert custom model response to OpenAI format
            if let Some(predictions) = databricks_response
                .get("predictions")
                .and_then(|p| p.as_array())
            {
                let text = predictions
                    .first()
                    .and_then(|pred| pred.as_str())
                    .unwrap_or("");

                Ok(json!({
                    "id": uuid::Uuid::new_v4().to_string(),
                    "object": "chat.completion",
                    "created": chrono::Utc::now().timestamp(),
                    "model": self.model_id,
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": text
                        },
                        "finish_reason": "stop"
                    }],
                    "usage": {
                        "prompt_tokens": 0,
                        "completion_tokens": 0,
                        "total_tokens": 0
                    }
                }))
            } else {
                Ok(databricks_response)
            }
        }
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        if !self.model_id.contains("bge") && !self.model_id.contains("gte") {
            return Err(anyhow!(
                "Model {} does not support embeddings",
                self.model_id
            ));
        }

        let request_body = if self.model_id.contains("databricks-") {
            // Foundation model format
            json!({
                "input": input
            })
        } else {
            // Custom model format
            json!({
                "dataframe_records": [{
                    "input": input
                }]
            })
        };

        let response = self
            .client
            .post(self.get_endpoint_url())
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .json(&request_body)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Databricks: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Databricks API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Databricks embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        // List available serving endpoints
        let response = self
            .client
            .get(self.get_base_url())
            .header("Authorization", format!("Bearer {}", self.token))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Databricks models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Databricks API error {}: {}", status, error_text));
        }

        let endpoints: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Databricks endpoints response: {}", e))?;

        // Convert to OpenAI models format
        if let Some(endpoints_array) = endpoints.get("endpoints").and_then(|e| e.as_array()) {
            let models: Vec<Value> = endpoints_array
                .iter()
                .map(|endpoint| {
                    let name = endpoint
                        .get("name")
                        .and_then(|n| n.as_str())
                        .unwrap_or("unknown");
                    json!({
                        "id": name,
                        "object": "model",
                        "created": 1677610602,
                        "owned_by": "databricks",
                        "permission": [],
                        "root": name,
                        "parent": null,
                        "databricks_metadata": endpoint
                    })
                })
                .collect();

            Ok(json!({
                "object": "list",
                "data": models
            }))
        } else {
            // Return supported models if endpoint listing fails
            let models = Self::supported_models()
                .iter()
                .map(|&model| {
                    json!({
                        "id": model,
                        "object": "model",
                        "created": 1677610602,
                        "owned_by": "databricks",
                        "permission": [],
                        "root": model,
                        "parent": null
                    })
                })
                .collect::<Vec<_>>();

            Ok(json!({
                "object": "list",
                "data": models
            }))
        }
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "databricks",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": self.supports_streaming(),
            "supports_tools": self.supports_tools(),
            "supports_embeddings": self.supports_embeddings(),
            "is_foundation_model": self.is_foundation_model(),
            "enterprise_ready": true,
            "workspace_url": self.workspace_url,
            "model_family": self.get_model_family()
        })
    }

    fn get_provider_name(&self) -> &str {
        "databricks"
    }
}

impl DatabricksProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "databricks-dbrx-instruct" => 32768,
            id if id.contains("llama-3-1-405b") => 131072,
            id if id.contains("llama-3-1-70b") => 131072,
            id if id.contains("llama-3-1-8b") => 131072,
            id if id.contains("llama-3-70b") => 8192,
            id if id.contains("llama-3-8b") => 8192,
            id if id.contains("mixtral") => 32768,
            id if id.contains("mpt-30b") => 8192,
            id if id.contains("mpt-7b") => 8192,
            _ => 4096, // Default
        }
    }

    fn supports_streaming(&self) -> bool {
        self.is_foundation_model() && !self.supports_embeddings()
    }

    fn supports_tools(&self) -> bool {
        self.is_foundation_model()
            && (self.model_id.contains("llama") || self.model_id.contains("dbrx"))
    }

    fn supports_embeddings(&self) -> bool {
        self.model_id.contains("bge") || self.model_id.contains("gte")
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.contains("dbrx") {
            "dbrx"
        } else if self.model_id.contains("llama") {
            "llama"
        } else if self.model_id.contains("mixtral") {
            "mixtral"
        } else if self.model_id.contains("mpt") {
            "mpt"
        } else if self.model_id.contains("bge") {
            "bge"
        } else if self.model_id.contains("gte") {
            "gte"
        } else if self.model_id.contains("stable-diffusion") {
            "stable_diffusion"
        } else if self.model_id.contains("whisper") {
            "whisper"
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
        let token = "test-token".to_string();
        let workspace_url = "https://my-workspace.databricks.com".to_string();

        let provider = DatabricksProvider::from_model_string(
            "databricks/databricks-dbrx-instruct",
            token.clone(),
            workspace_url.clone(),
        )
        .unwrap();
        assert_eq!(provider.model_id, "databricks-dbrx-instruct");
        assert!(provider.is_foundation_model());

        let provider =
            DatabricksProvider::from_model_string("my-custom-llama", token, workspace_url).unwrap();
        assert_eq!(provider.model_id, "my-custom-llama");
        assert!(!provider.is_foundation_model());
    }

    #[test]
    fn test_capabilities() {
        let provider = DatabricksProvider::new(
            "token".to_string(),
            "https://workspace.databricks.com".to_string(),
            "databricks-dbrx-instruct".to_string(),
        );
        assert!(provider.is_foundation_model());
        assert!(provider.supports_streaming());
        assert!(provider.supports_tools());
        assert!(!provider.supports_embeddings());
        assert_eq!(provider.get_max_tokens(), 32768);

        let provider = DatabricksProvider::new(
            "token".to_string(),
            "https://workspace.databricks.com".to_string(),
            "databricks-bge-large-en".to_string(),
        );
        assert!(provider.supports_embeddings());
        assert!(!provider.supports_streaming());
        assert_eq!(provider.get_model_family(), "bge");
    }

    #[test]
    fn test_supported_models() {
        let models = DatabricksProvider::supported_models();
        assert!(models.contains(&"databricks-dbrx-instruct"));
        assert!(models.contains(&"databricks-meta-llama-3-1-405b-instruct"));
        assert!(models.contains(&"databricks-bge-large-en"));
        assert!(models.len() > 15);
    }

    #[test]
    fn test_endpoint_urls() {
        let provider = DatabricksProvider::new(
            "token".to_string(),
            "https://my-workspace.databricks.com".to_string(),
            "databricks-dbrx-instruct".to_string(),
        );

        let expected_url = "https://my-workspace.databricks.com/serving-endpoints/databricks-dbrx-instruct/invocations";
        assert_eq!(provider.get_endpoint_url(), expected_url);
    }
}
