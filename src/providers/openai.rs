//! OpenAI provider implementation

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use super::{openai_models::ChatCompletionRequest, ProviderTrait};

/// OpenAI provider client
pub struct OpenAIProvider {
    client: Client,
    api_key: String,
    api_base: String,
}

impl OpenAIProvider {
    /// Create a new OpenAI provider client
    pub fn new(api_key: String, api_base: Option<String>) -> Self {
        // Create a client with connection pooling
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(30))
            .build()
            .expect("Failed to create HTTP client");

        let api_base = api_base.unwrap_or_else(|| "https://api.openai.com/v1".to_string());

        Self {
            client,
            api_key,
            api_base,
        }
    }

    /// Make a chat completion request
    pub async fn chat_completion(&self, request: ChatCompletionRequest) -> Result<Value> {
        let url = format!("{}/chat/completions", self.api_base);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send chat completion request to OpenAI")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read response bytes from OpenAI")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "OpenAI API request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let chat_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse chat completion response from OpenAI")?;

        Ok(chat_response)
    }

    /// Create embeddings
    pub async fn create_embeddings(&self, input: Vec<String>) -> Result<Value> {
        let url = format!("{}/embeddings", self.api_base);

        let request = json!({
            "model": "text-embedding-ada-002",
            "input": input
        });

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send embeddings request to OpenAI")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read embeddings response from OpenAI")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "OpenAI embeddings request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let embeddings_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse embeddings response from OpenAI")?;

        Ok(embeddings_response)
    }

    /// List available models
    pub async fn list_models(&self) -> Result<Value> {
        let url = format!("{}/models", self.api_base);

        let response = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .context("Failed to send list models request to OpenAI")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read models response from OpenAI")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "OpenAI list models request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let models_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse models response from OpenAI")?;

        Ok(models_response)
    }
}

#[async_trait]
impl ProviderTrait for OpenAIProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("gpt-4o-mini")
            .to_string();
        let body = super::helpers::openai_chat_body(&model, messages, &params, false);
        let url = format!("{}/chat/completions", self.api_base);
        super::helpers::send_and_parse(
            &self.client,
            &url,
            &self.api_key,
            &body,
            "openai",
            "chat completion",
        )
        .await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("gpt-4o-mini")
            .to_string();
        let body = super::helpers::openai_chat_body(&model, messages, &params, true);
        let url = format!("{}/chat/completions", self.api_base);
        super::helpers::send_streaming(&self.client, &url, &self.api_key, &body, "openai").await
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let input_strings: Vec<String> = if let Some(s) = input.as_str() {
            vec![s.to_string()]
        } else {
            serde_json::from_value(input)?
        };

        self.create_embeddings(input_strings).await
    }

    async fn list_models(&self) -> Result<Value> {
        self.list_models().await
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "openai",
            "api_base": self.api_base,
            "supports_streaming": true,
            "supports_function_calling": true,
            "supports_vision": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "openai"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}
