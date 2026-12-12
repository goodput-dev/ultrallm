//! NVIDIA NIM (NVIDIA Inference Microservice) provider implementation
//!
//! Supports NVIDIA's hosted inference API for various models including:
//! - nvidia/llama-3.1-nemotron-70b-instruct
//! - nvidia/mixtral-8x22b-instruct-v01
//! - meta/llama-3.1-405b-instruct
//! - meta/llama-3.2-3b-instruct
//! - And many more from the NVIDIA API catalog

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::{openai_models::ChatCompletionRequest, ProviderTrait};

/// Default NVIDIA NIM API endpoint
const NVIDIA_NIM_BASE_URL: &str = "https://integrate.api.nvidia.com/v1";

/// NVIDIA NIM provider client
pub struct NvidiaNIMProvider {
    client: Client,
    api_key: String,
    base_url: String,
    model_id: String,
}

impl NvidiaNIMProvider {
    /// Create a new NVIDIA NIM provider client
    pub fn new(api_key: String, model_id: String, base_url: Option<String>) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(120))
            .build()
            .expect("Failed to create HTTP client");

        let base_url = base_url
            .unwrap_or_else(|| NVIDIA_NIM_BASE_URL.to_string())
            .trim_end_matches('/')
            .to_string();

        Self {
            client,
            api_key,
            base_url,
            model_id,
        }
    }

    /// Create from model string format
    /// Formats: "nvidia_nim/model-name", "nvidia/model-name"
    pub fn from_model_string(
        model: &str,
        api_key: String,
        base_url: Option<String>,
    ) -> Result<Self> {
        let model_id = if model.starts_with("nvidia_nim/") {
            model.strip_prefix("nvidia_nim/").unwrap()
        } else if model.starts_with("nvidia/") {
            model.strip_prefix("nvidia/").unwrap()
        } else {
            model
        };

        Ok(Self::new(api_key, model_id.to_string(), base_url))
    }

    /// Get chat completions URL
    fn get_chat_completions_url(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    /// Get embeddings URL
    fn get_embeddings_url(&self) -> String {
        format!("{}/embeddings", self.base_url)
    }

    /// Make a chat completion request
    async fn chat_completion_internal(&self, request: ChatCompletionRequest) -> Result<Value> {
        let url = self.get_chat_completions_url();

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send chat completion request to NVIDIA NIM")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read response from NVIDIA NIM")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "NVIDIA NIM API request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let chat_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse chat completion response from NVIDIA NIM")?;

        Ok(chat_response)
    }

    /// Create embeddings
    pub async fn create_embeddings(
        &self,
        input: Vec<String>,
        model: Option<&str>,
    ) -> Result<Value> {
        let url = self.get_embeddings_url();

        // NVIDIA uses specific embedding models
        let embedding_model = model.unwrap_or("nvidia/nv-embedqa-e5-v5");

        let request = json!({
            "input": input,
            "model": embedding_model,
            "input_type": "query"
        });

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send embeddings request to NVIDIA NIM")?;

        let status = response.status();
        let response_bytes = response.bytes().await?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "NVIDIA NIM embeddings request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let embeddings_response: Value = serde_json::from_slice(&response_bytes)?;
        Ok(embeddings_response)
    }
}

#[async_trait]
impl ProviderTrait for NvidiaNIMProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());

        let mut request = ChatCompletionRequest {
            model,
            messages: serde_json::from_value(messages)?,
            temperature: params
                .get("temperature")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            top_p: params
                .get("top_p")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            n: params.get("n").and_then(|v| v.as_u64().map(|n| n as u32)),
            stream: Some(false),
            stop: params
                .get("stop")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            presence_penalty: params
                .get("presence_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            frequency_penalty: params
                .get("frequency_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            logit_bias: params
                .get("logit_bias")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            user: params
                .get("user")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            tools: params
                .get("tools")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            tool_choice: params
                .get("tool_choice")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            parallel_tool_calls: params.get("parallel_tool_calls").and_then(|v| v.as_bool()),
            extra_params: params.clone(),
        };

        request.stream = Some(false);
        self.chat_completion_internal(request).await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());

        let request = ChatCompletionRequest {
            model,
            messages: serde_json::from_value(messages)?,
            temperature: params
                .get("temperature")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            top_p: params
                .get("top_p")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            n: params.get("n").and_then(|v| v.as_u64().map(|n| n as u32)),
            stream: Some(true),
            stop: params
                .get("stop")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            presence_penalty: params
                .get("presence_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            frequency_penalty: params
                .get("frequency_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            logit_bias: params
                .get("logit_bias")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            user: params
                .get("user")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            tools: params
                .get("tools")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            tool_choice: params
                .get("tool_choice")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            parallel_tool_calls: params.get("parallel_tool_calls").and_then(|v| v.as_bool()),
            extra_params: params.clone(),
        };

        let url = self.get_chat_completions_url();

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send streaming request to NVIDIA NIM")?;

        if !response.status().is_success() {
            return Err(anyhow::anyhow!(
                "NVIDIA NIM streaming request failed with status {}",
                response.status()
            ));
        }

        Ok(Some(response))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let input_strings: Vec<String> = if let Some(s) = input.as_str() {
            vec![s.to_string()]
        } else {
            serde_json::from_value(input)?
        };

        let model = params.get("model").and_then(|v| v.as_str());
        self.create_embeddings(input_strings, model).await
    }

    async fn list_models(&self) -> Result<Value> {
        // NVIDIA API catalog has many models, return commonly used ones
        Ok(json!({
            "object": "list",
            "data": [
                {"id": "nvidia/llama-3.1-nemotron-70b-instruct", "object": "model", "owned_by": "nvidia"},
                {"id": "nvidia/mixtral-8x22b-instruct-v01", "object": "model", "owned_by": "nvidia"},
                {"id": "meta/llama-3.1-405b-instruct", "object": "model", "owned_by": "nvidia"},
                {"id": "meta/llama-3.1-70b-instruct", "object": "model", "owned_by": "nvidia"},
                {"id": "meta/llama-3.2-3b-instruct", "object": "model", "owned_by": "nvidia"},
                {"id": "google/gemma-2-27b-it", "object": "model", "owned_by": "nvidia"},
                {"id": "microsoft/phi-3-medium-128k-instruct", "object": "model", "owned_by": "nvidia"},
                {"id": "nvidia/nv-embedqa-e5-v5", "object": "model", "owned_by": "nvidia"}
            ]
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "nvidia_nim",
            "base_url": self.base_url,
            "model_id": self.model_id,
            "supports_streaming": true,
            "supports_function_calling": true,
            "supports_vision": false
        })
    }

    fn get_provider_name(&self) -> &str {
        "nvidia_nim"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_model_string() {
        let provider = NvidiaNIMProvider::from_model_string(
            "nvidia_nim/llama-3.1-nemotron-70b",
            "test-key".to_string(),
            None,
        )
        .unwrap();

        assert_eq!(provider.model_id, "llama-3.1-nemotron-70b");
        assert_eq!(provider.base_url, NVIDIA_NIM_BASE_URL);
    }

    #[test]
    fn test_from_model_string_nvidia_prefix() {
        let provider = NvidiaNIMProvider::from_model_string(
            "nvidia/llama-3.1-70b-instruct",
            "test-key".to_string(),
            None,
        )
        .unwrap();

        assert_eq!(provider.model_id, "llama-3.1-70b-instruct");
    }

    #[test]
    fn test_custom_base_url() {
        let provider = NvidiaNIMProvider::new(
            "test-key".to_string(),
            "test-model".to_string(),
            Some("https://custom.nvidia.com/v1".to_string()),
        );

        assert_eq!(provider.base_url, "https://custom.nvidia.com/v1");
    }
}
