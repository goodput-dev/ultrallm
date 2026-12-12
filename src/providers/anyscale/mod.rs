//! Anyscale Endpoints provider for UltraLLM

use crate::providers::{openai_models::ChatCompletionRequest, ProviderTrait};
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Anyscale Endpoints provider
pub struct AnyscaleProvider {
    client: Client,
    api_key: String,
    model_id: String,
    base_url: String,
}

impl AnyscaleProvider {
    /// Create a new Anyscale provider
    pub fn new(api_key: String, model_id: String, base_url: Option<String>) -> Self {
        let client = Client::new();
        let base_url =
            base_url.unwrap_or_else(|| "https://api.endpoints.anyscale.com/v1".to_string());

        Self {
            client,
            api_key,
            model_id,
            base_url,
        }
    }

    /// Create from model string: anyscale/meta-llama/Llama-2-7b-chat-hf
    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        if !model.starts_with("anyscale/") {
            anyhow::bail!("Model string must start with 'anyscale/'");
        }

        let model_id = model.strip_prefix("anyscale/").unwrap().to_string();

        // Check if there's a custom base URL in environment
        let base_url = std::env::var("ANYSCALE_BASE_URL").ok();

        Ok(Self::new(api_key, model_id, base_url))
    }

    /// Build the chat completions endpoint URL
    fn build_chat_completions_url(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    /// Build the embeddings endpoint URL
    fn build_embeddings_url(&self) -> String {
        format!("{}/embeddings", self.base_url)
    }

    /// Convert OpenAI request to Anyscale format
    fn convert_request_to_anyscale(&self, request: &ChatCompletionRequest) -> Result<Value> {
        let mut messages = Vec::new();

        for message in &request.messages {
            messages.push(json!({
                "role": message.role,
                "content": message.content.as_deref().unwrap_or("")
            }));
        }

        let mut body = json!({
            "model": self.model_id,
            "messages": messages
        });

        // Add optional parameters
        if let Some(max_tokens) = request.max_tokens {
            body["max_tokens"] = json!(max_tokens);
        }

        if let Some(temperature) = request.temperature {
            body["temperature"] = json!(temperature);
        }

        if let Some(top_p) = request.top_p {
            body["top_p"] = json!(top_p);
        }

        if let Some(frequency_penalty) = request.frequency_penalty {
            body["frequency_penalty"] = json!(frequency_penalty);
        }

        if let Some(presence_penalty) = request.presence_penalty {
            body["presence_penalty"] = json!(presence_penalty);
        }

        if let Some(stop) = &request.stop {
            body["stop"] = json!(stop);
        }

        if let Some(stream) = request.stream {
            body["stream"] = json!(stream);
        }

        // Anyscale specific parameters
        if let Some(top_k) = request.extra_params.get("top_k") {
            body["top_k"] = top_k.clone();
        }

        if let Some(repetition_penalty) = request.extra_params.get("repetition_penalty") {
            body["repetition_penalty"] = repetition_penalty.clone();
        }

        if let Some(seed) = request.extra_params.get("seed") {
            body["seed"] = seed.clone();
        }

        // Add function calling support if present
        if let Some(tools) = &request.tools {
            body["tools"] = json!(tools);
        }

        if let Some(tool_choice) = &request.tool_choice {
            body["tool_choice"] = json!(tool_choice);
        }

        Ok(body)
    }

    /// Convert Anyscale response to OpenAI format
    fn convert_response_from_anyscale(
        &self,
        response: Value,
        original_model: &str,
    ) -> Result<Value> {
        // Anyscale uses OpenAI-compatible format, so minimal conversion needed
        let mut openai_response = response;

        // Ensure the model field reflects the original request
        openai_response["model"] = json!(original_model);

        // Add ID if missing
        if openai_response.get("id").is_none() {
            openai_response["id"] = json!(format!("chatcmpl-{}", uuid::Uuid::new_v4()));
        }

        // Add created timestamp if missing
        if openai_response.get("created").is_none() {
            openai_response["created"] = json!(chrono::Utc::now().timestamp());
        }

        // Ensure object type is correct
        openai_response["object"] = json!("chat.completion");

        Ok(openai_response)
    }

    /// Make a chat completion request
    pub async fn chat_completion(&self, request: ChatCompletionRequest) -> Result<Value> {
        let original_model = request.model.clone();
        let anyscale_request = self.convert_request_to_anyscale(&request)?;
        let url = self.build_chat_completions_url();

        tracing::debug!("Making Anyscale request to: {}", url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&anyscale_request)
            .send()
            .await
            .context("Failed to send request to Anyscale")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Anyscale response")?;

        if !status.is_success() {
            let error_message = format!("Anyscale API error ({}): {}", status, response_text);
            anyhow::bail!(error_message);
        }

        let anyscale_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Anyscale response as JSON")?;

        let openai_response =
            self.convert_response_from_anyscale(anyscale_response, &original_model)?;

        Ok(openai_response)
    }

    /// Create embeddings using Anyscale
    pub async fn create_embeddings(&self, input: Vec<String>) -> Result<Value> {
        let url = self.build_embeddings_url();

        let request = json!({
            "model": self.model_id,
            "input": input
        });

        tracing::debug!("Making Anyscale embeddings request to: {}", url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send embeddings request to Anyscale")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Anyscale embeddings response")?;

        if !status.is_success() {
            let error_message = format!(
                "Anyscale embeddings API error ({}): {}",
                status, response_text
            );
            anyhow::bail!(error_message);
        }

        let embeddings_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Anyscale embeddings response as JSON")?;

        Ok(embeddings_response)
    }

    /// List available models
    pub async fn list_models(&self) -> Result<Value> {
        let url = format!("{}/models", self.base_url);

        tracing::debug!("Making Anyscale models request to: {}", url);

        let response = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .context("Failed to send models request to Anyscale")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Anyscale models response")?;

        if !status.is_success() {
            let error_message =
                format!("Anyscale models API error ({}): {}", status, response_text);
            anyhow::bail!(error_message);
        }

        let models_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Anyscale models response as JSON")?;

        Ok(models_response)
    }

    /// Get model info for a specific model
    pub async fn get_model_info(&self, model_id: &str) -> Result<Value> {
        let url = format!("{}/models/{}", self.base_url, model_id);

        tracing::debug!("Making Anyscale model info request to: {}", url);

        let response = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .context("Failed to send model info request to Anyscale")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Anyscale model info response")?;

        if !status.is_success() {
            let error_message = format!(
                "Anyscale model info API error ({}): {}",
                status, response_text
            );
            anyhow::bail!(error_message);
        }

        let model_info_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Anyscale model info response as JSON")?;

        Ok(model_info_response)
    }

    /// Check service health
    pub async fn health_check(&self) -> Result<bool> {
        let url = format!("{}/models", self.base_url);

        match self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
        {
            Ok(response) => Ok(response.status().is_success()),
            Err(_) => Ok(false),
        }
    }
}

#[async_trait]
impl ProviderTrait for AnyscaleProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // Convert to ChatCompletionRequest format
        let request = ChatCompletionRequest {
            model: self.model_id.clone(),
            messages: serde_json::from_value(messages)?,
            temperature: params
                .get("temperature")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            top_p: params
                .get("top_p")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            n: None,
            stream: params.get("stream").and_then(|v| v.as_bool()),
            stop: params
                .get("stop")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            presence_penalty: None,
            frequency_penalty: None,
            logit_bias: None,
            user: None,
            tools: params
                .get("tools")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            tool_choice: params
                .get("tool_choice")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            parallel_tool_calls: None,
            extra_params: params.clone(),
        };

        self.chat_completion(request).await
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        anyhow::bail!("Anyscale does not support embedding through this interface")
    }

    async fn list_models(&self) -> Result<Value> {
        self.list_models().await
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "anyscale",
            "model_id": self.model_id,
            "supports_streaming": true,
            "supports_function_calling": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "anyscale"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_string_parsing() {
        let provider = AnyscaleProvider::from_model_string(
            "anyscale/meta-llama/Llama-2-7b-chat-hf",
            "test-key".to_string(),
        )
        .unwrap();

        assert_eq!(provider.model_id, "meta-llama/Llama-2-7b-chat-hf");
        assert_eq!(provider.api_key, "test-key");
        assert_eq!(provider.base_url, "https://api.endpoints.anyscale.com/v1");
    }

    #[test]
    fn test_invalid_model_string() {
        let result = AnyscaleProvider::from_model_string("invalid/model", "test-key".to_string());

        assert!(result.is_err());
    }

    #[test]
    fn test_custom_base_url() {
        let provider = AnyscaleProvider::new(
            "test-key".to_string(),
            "test-model".to_string(),
            Some("https://custom.anyscale.com/v1".to_string()),
        );

        assert_eq!(provider.base_url, "https://custom.anyscale.com/v1");
    }

    #[test]
    fn test_endpoint_urls() {
        let provider =
            AnyscaleProvider::new("test-key".to_string(), "test-model".to_string(), None);

        assert_eq!(
            provider.build_chat_completions_url(),
            "https://api.endpoints.anyscale.com/v1/chat/completions"
        );
        assert_eq!(
            provider.build_embeddings_url(),
            "https://api.endpoints.anyscale.com/v1/embeddings"
        );
    }
}
