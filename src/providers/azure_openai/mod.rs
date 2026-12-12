//! Azure OpenAI provider implementation
//!
//! Supports Azure OpenAI Service deployments with proper endpoint formatting
//! and API versioning.

use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::{openai_models::ChatCompletionRequest, ProviderTrait};

/// Azure OpenAI provider client
pub struct AzureOpenAIProvider {
    client: Client,
    api_key: String,
    api_base: String,
    deployment_name: String,
    api_version: String,
}

impl AzureOpenAIProvider {
    /// Create a new Azure OpenAI provider client
    ///
    /// # Arguments
    /// * `api_key` - Azure OpenAI API key
    /// * `api_base` - Azure resource endpoint (e.g., "https://my-resource.openai.azure.com")
    /// * `deployment_name` - The deployment name in Azure
    /// * `api_version` - API version (e.g., "2024-02-15-preview")
    pub fn new(
        api_key: String,
        api_base: String,
        deployment_name: String,
        api_version: Option<String>,
    ) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(60))
            .build()
            .expect("Failed to create HTTP client");

        // Default API version if not specified
        let api_version = api_version.unwrap_or_else(|| "2024-02-15-preview".to_string());

        // Ensure api_base doesn't have trailing slash
        let api_base = api_base.trim_end_matches('/').to_string();

        Self {
            client,
            api_key,
            api_base,
            deployment_name,
            api_version,
        }
    }

    /// Create from model string format: "azure/deployment-name"
    pub fn from_model_string(
        model: &str,
        api_key: String,
        api_base: String,
        api_version: Option<String>,
    ) -> Result<Self> {
        // Extract deployment name from model string
        // Format: "azure/deployment-name" or just "deployment-name"
        let deployment_name = if model.starts_with("azure/") {
            model.strip_prefix("azure/").unwrap_or(model)
        } else {
            model
        };

        Ok(Self::new(
            api_key,
            api_base,
            deployment_name.to_string(),
            api_version,
        ))
    }

    /// Get the chat completions endpoint URL
    fn get_chat_completions_url(&self) -> String {
        format!(
            "{}/openai/deployments/{}/chat/completions?api-version={}",
            self.api_base, self.deployment_name, self.api_version
        )
    }

    /// Get the embeddings endpoint URL
    fn get_embeddings_url(&self) -> String {
        format!(
            "{}/openai/deployments/{}/embeddings?api-version={}",
            self.api_base, self.deployment_name, self.api_version
        )
    }

    /// Make a chat completion request
    pub async fn chat_completion_internal(&self, request: ChatCompletionRequest) -> Result<Value> {
        let url = self.get_chat_completions_url();

        let response = self
            .client
            .post(&url)
            .header("api-key", &self.api_key)
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send chat completion request to Azure OpenAI")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read response bytes from Azure OpenAI")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "Azure OpenAI API request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let chat_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse chat completion response from Azure OpenAI")?;

        Ok(chat_response)
    }

    /// Create embeddings
    pub async fn create_embeddings(
        &self,
        input: Vec<String>,
        model: Option<&str>,
    ) -> Result<Value> {
        let url = self.get_embeddings_url();

        let request = json!({
            "input": input,
            "model": model.unwrap_or("text-embedding-ada-002")
        });

        let response = self
            .client
            .post(&url)
            .header("api-key", &self.api_key)
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send embeddings request to Azure OpenAI")?;

        let status = response.status();
        let response_bytes = response
            .bytes()
            .await
            .context("Failed to read embeddings response from Azure OpenAI")?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "Azure OpenAI embeddings request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let embeddings_response: Value = serde_json::from_slice(&response_bytes)
            .context("Failed to parse embeddings response from Azure OpenAI")?;

        Ok(embeddings_response)
    }
}

#[async_trait]
impl ProviderTrait for AzureOpenAIProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // Convert to ChatCompletionRequest format
        let mut request = ChatCompletionRequest {
            model: self.deployment_name.clone(), // Use deployment name as model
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

        // Ensure streaming is disabled
        request.stream = Some(false);

        self.chat_completion_internal(request).await
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let request = ChatCompletionRequest {
            model: self.deployment_name.clone(),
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
            .header("api-key", &self.api_key)
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send streaming chat completion request to Azure OpenAI")?;

        if !response.status().is_success() {
            return Err(anyhow::anyhow!(
                "Azure OpenAI streaming request failed with status {}",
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
        // Azure OpenAI doesn't have a list models endpoint like OpenAI
        // Return information about this deployment
        Ok(json!({
            "object": "list",
            "data": [{
                "id": self.deployment_name,
                "object": "model",
                "owned_by": "azure-openai"
            }]
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "azure_openai",
            "api_base": self.api_base,
            "deployment": self.deployment_name,
            "api_version": self.api_version,
            "supports_streaming": true,
            "supports_function_calling": true,
            "supports_vision": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "azure_openai"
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
        let provider = AzureOpenAIProvider::from_model_string(
            "azure/gpt-4-deployment",
            "test-key".to_string(),
            "https://test.openai.azure.com".to_string(),
            Some("2024-02-15-preview".to_string()),
        )
        .unwrap();

        assert_eq!(provider.deployment_name, "gpt-4-deployment");
        assert_eq!(provider.api_version, "2024-02-15-preview");
    }

    #[test]
    fn test_url_construction() {
        let provider = AzureOpenAIProvider::new(
            "test-key".to_string(),
            "https://myresource.openai.azure.com".to_string(),
            "gpt-4-turbo".to_string(),
            Some("2024-02-15-preview".to_string()),
        );

        let url = provider.get_chat_completions_url();
        assert_eq!(
            url,
            "https://myresource.openai.azure.com/openai/deployments/gpt-4-turbo/chat/completions?api-version=2024-02-15-preview"
        );
    }

    #[test]
    fn test_trailing_slash_removal() {
        let provider = AzureOpenAIProvider::new(
            "test-key".to_string(),
            "https://myresource.openai.azure.com/".to_string(),
            "gpt-4".to_string(),
            None,
        );

        assert_eq!(provider.api_base, "https://myresource.openai.azure.com");
    }
}
