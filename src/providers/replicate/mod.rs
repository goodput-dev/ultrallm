//! Replicate AI provider for UltraLLM

use crate::providers::{openai_models::ChatCompletionRequest, ProviderTrait};
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Replicate AI provider
pub struct ReplicateProvider {
    client: Client,
    api_token: String,
    model_id: String,
    version_id: Option<String>,
}

impl ReplicateProvider {
    /// Create a new Replicate provider
    pub fn new(api_token: String, model_id: String, version_id: Option<String>) -> Self {
        let client = Client::new();

        Self {
            client,
            api_token,
            model_id,
            version_id,
        }
    }

    /// Create from model string: replicate/meta/llama-2-70b-chat:02e509c789964a7ea8736978a43525956ef40397be9033abf9fd2badfe68c9e3
    pub fn from_model_string(model: &str, api_token: String) -> Result<Self> {
        if !model.starts_with("replicate/") {
            anyhow::bail!("Model string must start with 'replicate/'");
        }

        let model_path = model.strip_prefix("replicate/").unwrap();

        // Parse format: owner/name:version or owner/name
        if let Some((model_part, version)) = model_path.split_once(':') {
            Ok(Self::new(
                api_token,
                model_part.to_string(),
                Some(version.to_string()),
            ))
        } else {
            Ok(Self::new(api_token, model_path.to_string(), None))
        }
    }

    /// Build the predictions endpoint URL
    fn build_predictions_url(&self) -> String {
        "https://api.replicate.com/v1/predictions".to_string()
    }

    /// Build the deployments endpoint URL (for custom deployments)
    fn build_deployments_url(&self, deployment_owner: &str, deployment_name: &str) -> String {
        format!(
            "https://api.replicate.com/v1/deployments/{}/{}/predictions",
            deployment_owner, deployment_name
        )
    }

    /// Convert OpenAI request to Replicate format
    fn convert_request_to_replicate(&self, request: &ChatCompletionRequest) -> Result<Value> {
        // Build the prompt from messages
        let mut prompt = String::new();

        for message in &request.messages {
            let content = message.content.as_deref().unwrap_or("");
            match message.role.as_str() {
                "system" => {
                    prompt.push_str(&format!("System: {}\n\n", content));
                }
                "user" => {
                    prompt.push_str(&format!("Human: {}\n\n", content));
                }
                "assistant" => {
                    prompt.push_str(&format!("Assistant: {}\n\n", content));
                }
                _ => {
                    prompt.push_str(&format!("{}: {}\n\n", message.role, content));
                }
            }
        }

        // Remove trailing newlines
        prompt = prompt.trim_end().to_string();

        let mut input = json!({
            "prompt": prompt
        });

        // Add optional parameters
        if let Some(max_tokens) = request.max_tokens {
            input["max_new_tokens"] = json!(max_tokens);
        }

        if let Some(temperature) = request.temperature {
            input["temperature"] = json!(temperature);
        }

        if let Some(top_p) = request.top_p {
            input["top_p"] = json!(top_p);
        }

        // Replicate specific parameters
        if let Some(top_k) = request.extra_params.get("top_k") {
            input["top_k"] = top_k.clone();
        }

        if let Some(repetition_penalty) = request.extra_params.get("repetition_penalty") {
            input["repetition_penalty"] = repetition_penalty.clone();
        }

        if let Some(min_tokens) = request.extra_params.get("min_tokens") {
            input["min_tokens"] = min_tokens.clone();
        }

        if let Some(seed) = request.extra_params.get("seed") {
            input["seed"] = seed.clone();
        }

        // Build the final request
        let mut body = json!({
            "input": input
        });

        // Add version if specified
        if let Some(ref version) = self.version_id {
            body["version"] = json!(version);
        } else {
            // Use model format for the latest version
            body["version"] = json!(format!("{}:latest", self.model_id));
        }

        // Add webhook URL if provided
        if let Some(webhook_url) = request.extra_params.get("webhook") {
            body["webhook"] = webhook_url.clone();
        }

        Ok(body)
    }

    /// Convert Replicate response to OpenAI format
    fn convert_response_from_replicate(
        &self,
        response: Value,
        original_model: &str,
    ) -> Result<Value> {
        let output = response
            .get("output")
            .context("No output in Replicate response")?;

        // Handle different output formats
        let content = match output {
            Value::String(s) => s.clone(),
            Value::Array(arr) => {
                // Join array elements
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join("")
            }
            _ => {
                return Err(anyhow::anyhow!("Unexpected output format from Replicate"));
            }
        };

        // Create OpenAI-compatible response
        let openai_response = json!({
            "id": format!("chatcmpl-{}", uuid::Uuid::new_v4()),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": original_model,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": content
                },
                "finish_reason": "stop"
            }],
            "usage": {
                "prompt_tokens": 0, // Replicate doesn't provide token counts
                "completion_tokens": 0,
                "total_tokens": 0
            }
        });

        Ok(openai_response)
    }

    /// Make a chat completion request
    pub async fn chat_completion(&self, request: ChatCompletionRequest) -> Result<Value> {
        let original_model = request.model.clone();
        let replicate_request = self.convert_request_to_replicate(&request)?;
        let url = self.build_predictions_url();

        tracing::debug!("Making Replicate request to: {}", url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Token {}", self.api_token))
            .header("Content-Type", "application/json")
            .json(&replicate_request)
            .send()
            .await
            .context("Failed to send request to Replicate")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Replicate response")?;

        if !status.is_success() {
            let error_message = format!("Replicate API error ({}): {}", status, response_text);
            anyhow::bail!(error_message);
        }

        let replicate_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Replicate response as JSON")?;

        // Check if we need to poll for completion
        if let Some(status) = replicate_response.get("status").and_then(|s| s.as_str()) {
            match status {
                "starting" | "processing" => {
                    // For synchronous completion, we need to poll
                    if let Some(urls) = replicate_response.get("urls") {
                        if let Some(get_url) = urls.get("get").and_then(|u| u.as_str()) {
                            return self.poll_for_completion(get_url, &original_model).await;
                        }
                    }
                }
                "succeeded" => {
                    return self
                        .convert_response_from_replicate(replicate_response, &original_model);
                }
                "failed" | "canceled" => {
                    let error = replicate_response
                        .get("error")
                        .and_then(|e| e.as_str())
                        .unwrap_or("Unknown error");
                    anyhow::bail!("Replicate prediction failed: {}", error);
                }
                _ => {
                    anyhow::bail!("Unknown Replicate status: {}", status);
                }
            }
        }

        // If we reach here, try to convert the response directly
        self.convert_response_from_replicate(replicate_response, &original_model)
    }

    /// Poll for prediction completion
    async fn poll_for_completion(&self, get_url: &str, original_model: &str) -> Result<Value> {
        let max_retries = 60; // 5 minutes with 5-second intervals
        let retry_interval = std::time::Duration::from_secs(5);

        for _ in 0..max_retries {
            tokio::time::sleep(retry_interval).await;

            let response = self
                .client
                .get(get_url)
                .header("Authorization", format!("Token {}", self.api_token))
                .send()
                .await
                .context("Failed to poll Replicate prediction")?;

            let status = response.status();
            let response_text = response
                .text()
                .await
                .context("Failed to read Replicate polling response")?;

            if !status.is_success() {
                continue; // Retry on HTTP errors
            }

            let poll_response: Value = serde_json::from_str(&response_text)
                .context("Failed to parse Replicate polling response as JSON")?;

            if let Some(status) = poll_response.get("status").and_then(|s| s.as_str()) {
                match status {
                    "succeeded" => {
                        return self.convert_response_from_replicate(poll_response, original_model);
                    }
                    "failed" | "canceled" => {
                        let error = poll_response
                            .get("error")
                            .and_then(|e| e.as_str())
                            .unwrap_or("Unknown error");
                        anyhow::bail!("Replicate prediction failed: {}", error);
                    }
                    "starting" | "processing" => {
                        // Continue polling
                        continue;
                    }
                    _ => {
                        tracing::warn!("Unknown Replicate status during polling: {}", status);
                        continue;
                    }
                }
            }
        }

        anyhow::bail!("Replicate prediction timed out after polling")
    }

    /// Create a deployment prediction (for custom deployments)
    pub async fn create_deployment_prediction(
        &self,
        deployment_owner: &str,
        deployment_name: &str,
        request: ChatCompletionRequest,
    ) -> Result<Value> {
        let original_model = request.model.clone();
        let replicate_request = self.convert_request_to_replicate(&request)?;
        let url = self.build_deployments_url(deployment_owner, deployment_name);

        tracing::debug!("Making Replicate deployment request to: {}", url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Token {}", self.api_token))
            .header("Content-Type", "application/json")
            .json(&replicate_request)
            .send()
            .await
            .context("Failed to send request to Replicate deployment")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Replicate deployment response")?;

        if !status.is_success() {
            let error_message = format!(
                "Replicate deployment API error ({}): {}",
                status, response_text
            );
            anyhow::bail!(error_message);
        }

        let replicate_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Replicate deployment response as JSON")?;

        // Handle polling for deployments as well
        if let Some(status) = replicate_response.get("status").and_then(|s| s.as_str()) {
            match status {
                "starting" | "processing" => {
                    if let Some(urls) = replicate_response.get("urls") {
                        if let Some(get_url) = urls.get("get").and_then(|u| u.as_str()) {
                            return self.poll_for_completion(get_url, &original_model).await;
                        }
                    }
                }
                "succeeded" => {
                    return self
                        .convert_response_from_replicate(replicate_response, &original_model);
                }
                "failed" | "canceled" => {
                    let error = replicate_response
                        .get("error")
                        .and_then(|e| e.as_str())
                        .unwrap_or("Unknown error");
                    anyhow::bail!("Replicate deployment prediction failed: {}", error);
                }
                _ => {
                    anyhow::bail!("Unknown Replicate deployment status: {}", status);
                }
            }
        }

        self.convert_response_from_replicate(replicate_response, &original_model)
    }

    /// List available models
    pub async fn list_models(&self) -> Result<Value> {
        let url = "https://api.replicate.com/v1/models";

        tracing::debug!("Making Replicate models request to: {}", url);

        let response = self
            .client
            .get(url)
            .header("Authorization", format!("Token {}", self.api_token))
            .send()
            .await
            .context("Failed to send models request to Replicate")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Replicate models response")?;

        if !status.is_success() {
            let error_message =
                format!("Replicate models API error ({}): {}", status, response_text);
            anyhow::bail!(error_message);
        }

        let models_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Replicate models response as JSON")?;

        Ok(models_response)
    }
}

#[async_trait]
impl ProviderTrait for ReplicateProvider {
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
            tools: None,
            tool_choice: None,
            parallel_tool_calls: None,
            extra_params: params.clone(),
        };

        self.chat_completion(request).await
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        anyhow::bail!("Replicate does not support embedding through this interface")
    }

    async fn list_models(&self) -> Result<Value> {
        self.list_models().await
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "replicate",
            "model_id": self.model_id,
            "version_id": self.version_id,
            "supports_streaming": true
        })
    }

    fn get_provider_name(&self) -> &str {
        "replicate"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_string_parsing() {
        let provider = ReplicateProvider::from_model_string(
            "replicate/meta/llama-2-70b-chat:02e509c789964a7ea8736978a43525956ef40397be9033abf9fd2badfe68c9e3",
            "test-token".to_string(),
        ).unwrap();

        assert_eq!(provider.model_id, "meta/llama-2-70b-chat");
        assert_eq!(
            provider.version_id,
            Some("02e509c789964a7ea8736978a43525956ef40397be9033abf9fd2badfe68c9e3".to_string())
        );
        assert_eq!(provider.api_token, "test-token");
    }

    #[test]
    fn test_model_string_without_version() {
        let provider = ReplicateProvider::from_model_string(
            "replicate/meta/llama-2-70b-chat",
            "test-token".to_string(),
        )
        .unwrap();

        assert_eq!(provider.model_id, "meta/llama-2-70b-chat");
        assert_eq!(provider.version_id, None);
    }

    #[test]
    fn test_invalid_model_string() {
        let result =
            ReplicateProvider::from_model_string("invalid/model", "test-token".to_string());

        assert!(result.is_err());
    }

    #[test]
    fn test_predictions_url() {
        let provider =
            ReplicateProvider::new("test-token".to_string(), "test-model".to_string(), None);
        assert_eq!(
            provider.build_predictions_url(),
            "https://api.replicate.com/v1/predictions"
        );
    }

    #[test]
    fn test_deployments_url() {
        let provider =
            ReplicateProvider::new("test-token".to_string(), "test-model".to_string(), None);
        assert_eq!(
            provider.build_deployments_url("owner", "deployment"),
            "https://api.replicate.com/v1/deployments/owner/deployment/predictions"
        );
    }
}
