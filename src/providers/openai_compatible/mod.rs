//! Generic OpenAI-compatible provider implementation
//!
//! This provider supports any backend that implements the OpenAI API format:
//! - LM Studio
//! - Text Generation Inference (TGI)
//! - Xinference
//! - LocalAI
//! - Cerebras
//! - OctoAI
//! - Sambanova
//! - Qwen (Alibaba DashScope)
//! - Moonshot (Kimi)
//! - Baichuan
//! - MiniMax
//! - Yi (01.AI)
//! - Lepton AI
//! - Baseten
//! - Upstage
//! - Reka AI
//! - Jina AI (embeddings/reranking)
//! - Any custom OpenAI-compatible server

mod constructors;
mod provider_type;

pub use provider_type::CompatibleProviderType;

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::ProviderTrait;

/// Generic OpenAI-compatible provider client
pub struct OpenAICompatibleProvider {
    client: Client,
    api_key: Option<String>,
    base_url: String,
    model_id: String,
    provider_type: CompatibleProviderType,
}

impl OpenAICompatibleProvider {
    /// Create a new OpenAI-compatible provider
    pub fn new(
        base_url: String,
        model_id: String,
        api_key: Option<String>,
        provider_type: CompatibleProviderType,
    ) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(120)) // Longer timeout for local inference
            .build()
            .expect("Failed to create HTTP client");

        // Ensure base_url doesn't have trailing slash
        let base_url = base_url.trim_end_matches('/').to_string();

        Self {
            client,
            api_key,
            base_url,
            model_id,
            provider_type,
        }
    }

    /// Create from model string format
    /// Formats: "lm_studio/model", "tgi/model", "xinference/model", "cerebras/model", etc.
    pub fn from_model_string(
        model: &str,
        api_key: Option<String>,
        api_base: Option<String>,
    ) -> Result<Self> {
        let (provider_type, model_id) = Self::parse_model_string(model)?;

        // Handle dynamic URL for Lepton (https://{model}.lepton.run/api/v1)
        let base_url = api_base.or_else(|| {
            if provider_type == CompatibleProviderType::Lepton {
                // Lepton uses model-specific subdomains
                Some(format!("https://{}.lepton.run/api/v1", model_id))
            } else {
                provider_type.default_base_url().map(|s| s.to_string())
            }
        });

        let base_url = base_url.ok_or_else(|| {
            anyhow::anyhow!("Base URL required for {} provider", provider_type.name())
        })?;

        // Validate API key requirement
        if provider_type.requires_api_key() && api_key.is_none() {
            return Err(anyhow::anyhow!(
                "API key required for {} provider",
                provider_type.name()
            ));
        }

        Ok(Self::new(base_url, model_id, api_key, provider_type))
    }

    /// Get chat completions URL
    fn get_chat_completions_url(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    /// Get embeddings URL
    fn get_embeddings_url(&self) -> String {
        format!("{}/embeddings", self.base_url)
    }

    /// Get models URL
    fn get_models_url(&self) -> String {
        format!("{}/models", self.base_url)
    }

    /// Build request with optional authentication
    fn build_request(&self, url: &str) -> reqwest::RequestBuilder {
        let mut request = self.client.post(url);

        if let Some(ref api_key) = self.api_key {
            // Use provider-specific auth header format
            let auth_format = self.provider_type.auth_header_format();
            request = request.header("Authorization", format!("{} {}", auth_format, api_key));
        }

        request.header("Content-Type", "application/json")
    }

    /// Make a chat completion request
    async fn chat_completion_internal<T: serde::Serialize + Sync>(
        &self,
        request: &T,
    ) -> Result<Value> {
        let url = self.get_chat_completions_url();

        let response = self
            .build_request(&url)
            .json(request)
            .send()
            .await
            .context(format!(
                "Failed to send chat completion request to {}",
                self.provider_type.name()
            ))?;

        let status = response.status();
        let response_bytes = response.bytes().await.context(format!(
            "Failed to read response from {}",
            self.provider_type.name()
        ))?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes).into_owned();
            return Err(crate::providers::error::ProviderError::from_status(
                self.provider_type.name(),
                status.as_u16(),
                error_text,
            )
            .into());
        }

        let chat_response: Value = serde_json::from_slice(&response_bytes).context(format!(
            "Failed to parse chat completion response from {}",
            self.provider_type.name()
        ))?;

        Ok(chat_response)
    }
}

#[async_trait]
impl ProviderTrait for OpenAICompatibleProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // Check if provider supports chat completions
        if !self.provider_type.supports_chat() {
            return Err(anyhow::anyhow!(
                "{} provider does not support chat completions. Use the embedding endpoint instead.",
                self.provider_type.name()
            ));
        }
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());
        let body = crate::providers::helpers::openai_chat_body(&model, messages, &params, false);
        self.chat_completion_internal(&body).await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        if !self.provider_type.supports_chat() {
            return Err(anyhow::anyhow!(
                "{} provider does not support chat completions or streaming.",
                self.provider_type.name()
            ));
        }
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());
        let body = crate::providers::helpers::openai_chat_body(&model, messages, &params, true);
        let url = self.get_chat_completions_url();
        let response = self
            .build_request(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                crate::providers::error::ProviderError::NetworkError(format!(
                    "{}: {}",
                    self.provider_type.name(),
                    e
                ))
            })?;
        if !response.status().is_success() {
            let status = response.status().as_u16();
            let text = response.text().await.unwrap_or_default();
            return Err(crate::providers::error::ProviderError::from_status(
                self.provider_type.name(),
                status,
                text,
            )
            .into());
        }
        Ok(Some(response))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let url = self.get_embeddings_url();

        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or(&self.model_id);

        let request = json!({
            "model": model,
            "input": input
        });

        let response = self
            .build_request(&url)
            .json(&request)
            .send()
            .await
            .context(format!(
                "Failed to send embeddings request to {}",
                self.provider_type.name()
            ))?;

        let status = response.status();
        let response_bytes = response.bytes().await?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "{} embeddings request failed with status {}: {}",
                self.provider_type.name(),
                status,
                error_text
            ));
        }

        let embeddings_response: Value = serde_json::from_slice(&response_bytes)?;
        Ok(embeddings_response)
    }

    async fn list_models(&self) -> Result<Value> {
        let url = self.get_models_url();

        let mut request = self.client.get(&url);
        if let Some(ref api_key) = self.api_key {
            request = request.header("Authorization", format!("Bearer {}", api_key));
        }

        let response = request.send().await.context(format!(
            "Failed to list models from {}",
            self.provider_type.name()
        ))?;

        let status = response.status();
        let response_bytes = response.bytes().await?;

        if !status.is_success() {
            // Return a default response for providers that don't support model listing
            return Ok(json!({
                "object": "list",
                "data": [{
                    "id": self.model_id,
                    "object": "model",
                    "owned_by": self.provider_type.name()
                }]
            }));
        }

        let models_response: Value = serde_json::from_slice(&response_bytes)?;
        Ok(models_response)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": self.provider_type.name(),
            "base_url": self.base_url,
            "model_id": self.model_id,
            "supports_streaming": true,
            "supports_function_calling": self.provider_type != CompatibleProviderType::TGI,
            "requires_api_key": self.provider_type.requires_api_key()
        })
    }

    fn get_provider_name(&self) -> &str {
        self.provider_type.name()
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}
