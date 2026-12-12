//! Together AI provider for UltraLLM

use crate::providers::{openai_models::ChatCompletionRequest, ProviderTrait};
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Together AI provider
pub struct TogetherProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

impl TogetherProvider {
    /// Create a new Together AI provider
    pub fn new(api_key: String, model_id: String) -> Self {
        let client = Client::new();

        Self {
            client,
            api_key,
            model_id,
        }
    }

    /// Create from model string: together/mistralai/Mistral-7B-Instruct-v0.1
    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("together/") {
            model.strip_prefix("together/").unwrap().to_string()
        } else {
            anyhow::bail!("Model string must start with 'together/'");
        };

        Ok(Self::new(api_key, model_id))
    }

    /// Build the endpoint URL
    fn build_endpoint_url(&self) -> String {
        "https://api.together.xyz/v1/chat/completions".to_string()
    }

    /// Convert OpenAI request to Together AI format
    fn convert_request_to_together(&self, request: &ChatCompletionRequest) -> Result<Value> {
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

        if let Some(stop) = &request.stop {
            body["stop"] = json!(stop);
        }

        if let Some(stream) = request.stream {
            body["stream"] = json!(stream);
        }

        // Together AI specific parameters
        if let Some(repetition_penalty) = request.extra_params.get("repetition_penalty") {
            body["repetition_penalty"] = repetition_penalty.clone();
        }

        if let Some(top_k) = request.extra_params.get("top_k") {
            body["top_k"] = top_k.clone();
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

    /// Convert Together AI response to OpenAI format
    fn convert_response_from_together(
        &self,
        response: Value,
        original_model: &str,
    ) -> Result<Value> {
        // Together AI uses OpenAI-compatible format, so minimal conversion needed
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
        let together_request = self.convert_request_to_together(&request)?;
        let url = self.build_endpoint_url();

        tracing::debug!("Making Together AI request to: {}", url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&together_request)
            .send()
            .await
            .context("Failed to send request to Together AI")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Together AI response")?;

        if !status.is_success() {
            let error_message = format!("Together AI API error ({}): {}", status, response_text);
            anyhow::bail!(error_message);
        }

        let together_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Together AI response as JSON")?;

        let openai_response =
            self.convert_response_from_together(together_response, &original_model)?;

        Ok(openai_response)
    }

    /// Create embeddings (Together AI supports some embedding models)
    pub async fn create_embeddings(&self, input: Vec<String>) -> Result<Value> {
        let url = "https://api.together.xyz/v1/embeddings";

        let request = json!({
            "model": self.model_id,
            "input": input
        });

        tracing::debug!("Making Together AI embeddings request to: {}", url);

        let response = self
            .client
            .post(url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send embeddings request to Together AI")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Together AI embeddings response")?;

        if !status.is_success() {
            let error_message = format!(
                "Together AI embeddings API error ({}): {}",
                status, response_text
            );
            anyhow::bail!(error_message);
        }

        let embeddings_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Together AI embeddings response as JSON")?;

        Ok(embeddings_response)
    }

    /// List available models
    pub async fn list_models(&self) -> Result<Value> {
        let url = "https://api.together.xyz/v1/models";

        tracing::debug!("Making Together AI models request to: {}", url);

        let response = self
            .client
            .get(url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .context("Failed to send models request to Together AI")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Together AI models response")?;

        if !status.is_success() {
            let error_message = format!(
                "Together AI models API error ({}): {}",
                status, response_text
            );
            anyhow::bail!(error_message);
        }

        let models_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Together AI models response as JSON")?;

        Ok(models_response)
    }
}

#[async_trait]
impl ProviderTrait for TogetherProvider {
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

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let input_strings: Vec<String> = serde_json::from_value(input)?;
        self.create_embeddings(input_strings).await
    }

    async fn list_models(&self) -> Result<Value> {
        self.list_models().await
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "together",
            "model_id": self.model_id,
            "supports_streaming": true,
            "supports_function_calling": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "together"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_string_parsing() {
        let provider = TogetherProvider::from_model_string(
            "together/mistralai/Mistral-7B-Instruct-v0.1",
            "test-key".to_string(),
        )
        .unwrap();

        assert_eq!(provider.model_id, "mistralai/Mistral-7B-Instruct-v0.1");
        assert_eq!(provider.api_key, "test-key");
    }

    #[test]
    fn test_invalid_model_string() {
        let result = TogetherProvider::from_model_string("invalid/model", "test-key".to_string());

        assert!(result.is_err());
    }

    #[test]
    fn test_endpoint_url() {
        let provider = TogetherProvider::new("test-key".to_string(), "test-model".to_string());
        assert_eq!(
            provider.build_endpoint_url(),
            "https://api.together.xyz/v1/chat/completions"
        );
    }
}
