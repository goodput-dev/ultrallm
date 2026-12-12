//! IBM WatsonX Provider
//!
//! Provides integration with IBM WatsonX AI foundation models.
//! Uses IAM OAuth2 token authentication with automatic refresh.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use crate::providers::ProviderTrait;

const WATSONX_DEFAULT_URL: &str = "https://us-south.ml.cloud.ibm.com";
const IAM_TOKEN_URL: &str = "https://iam.cloud.ibm.com/identity/token";

/// WatsonX provider for IBM foundation models
pub struct WatsonXProvider {
    client: Client,
    api_key: String,
    base_url: String,
    project_id: String,
    model_id: String,
    access_token: Arc<RwLock<String>>,
    token_expiry: Arc<RwLock<Instant>>,
}

/// IAM token response
#[derive(Debug, Deserialize)]
struct IamTokenResponse {
    access_token: String,
    token_type: String,
    expires_in: u64,
    expiration: u64,
}

/// WatsonX generation request
#[derive(Debug, Serialize)]
struct WatsonXGenerationRequest {
    model_id: String,
    input: String,
    project_id: String,
    parameters: WatsonXParameters,
}

/// WatsonX generation parameters
#[derive(Debug, Serialize, Default)]
struct WatsonXParameters {
    #[serde(skip_serializing_if = "Option::is_none")]
    max_new_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_new_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    random_seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repetition_penalty: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_sequences: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    decoding_method: Option<String>,
}

/// WatsonX generation response
#[derive(Debug, Deserialize)]
struct WatsonXGenerationResponse {
    model_id: String,
    created_at: String,
    results: Vec<WatsonXResult>,
}

/// WatsonX generation result
#[derive(Debug, Deserialize)]
struct WatsonXResult {
    generated_text: String,
    generated_token_count: Option<u64>,
    input_token_count: Option<u64>,
    stop_reason: Option<String>,
}

/// WatsonX chat request (for chat models)
#[derive(Debug, Serialize)]
struct WatsonXChatRequest {
    model_id: String,
    project_id: String,
    messages: Vec<WatsonXMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
}

/// WatsonX chat message
#[derive(Debug, Serialize, Deserialize)]
struct WatsonXMessage {
    role: String,
    content: String,
}

/// WatsonX chat response
#[derive(Debug, Deserialize)]
struct WatsonXChatResponse {
    id: Option<String>,
    model_id: String,
    created: Option<i64>,
    choices: Vec<WatsonXChoice>,
    usage: Option<WatsonXUsage>,
}

/// WatsonX chat choice
#[derive(Debug, Deserialize)]
struct WatsonXChoice {
    index: u32,
    message: WatsonXMessage,
    finish_reason: Option<String>,
}

/// WatsonX usage
#[derive(Debug, Deserialize)]
struct WatsonXUsage {
    prompt_tokens: u64,
    completion_tokens: u64,
    total_tokens: u64,
}

impl WatsonXProvider {
    /// Create a new WatsonX provider
    pub async fn new(
        api_key: String,
        project_id: String,
        model_id: String,
        base_url: Option<String>,
    ) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .context("Failed to create HTTP client for WatsonX")?;

        let provider = Self {
            client,
            api_key,
            base_url: base_url.unwrap_or_else(|| WATSONX_DEFAULT_URL.to_string()),
            project_id,
            model_id,
            access_token: Arc::new(RwLock::new(String::new())),
            token_expiry: Arc::new(RwLock::new(Instant::now())),
        };

        // Get initial token
        provider.refresh_token().await?;

        Ok(provider)
    }

    /// Create from environment variables
    pub async fn from_env() -> Result<Self> {
        let api_key = std::env::var("WATSONX_API_KEY")
            .or_else(|_| std::env::var("IBM_API_KEY"))
            .context("WATSONX_API_KEY or IBM_API_KEY not set")?;

        let project_id =
            std::env::var("WATSONX_PROJECT_ID").context("WATSONX_PROJECT_ID not set")?;

        let model_id = std::env::var("WATSONX_MODEL_ID")
            .unwrap_or_else(|_| "ibm/granite-13b-chat-v2".to_string());

        let base_url = std::env::var("WATSONX_URL").ok();

        Self::new(api_key, project_id, model_id, base_url).await
    }

    /// Refresh the IAM access token
    async fn refresh_token(&self) -> Result<()> {
        let params = [
            ("grant_type", "urn:ibm:params:oauth:grant-type:apikey"),
            ("apikey", &self.api_key),
        ];

        let response = self
            .client
            .post(IAM_TOKEN_URL)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .form(&params)
            .send()
            .await
            .context("Failed to request IAM token")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "IAM token request failed ({}): {}",
                status,
                error_text
            ));
        }

        let token_response: IamTokenResponse = response
            .json()
            .await
            .context("Failed to parse IAM token response")?;

        // Update token and expiry (refresh 5 minutes before actual expiry)
        let expiry = Instant::now() + Duration::from_secs(token_response.expires_in - 300);

        {
            let mut token = self.access_token.write().await;
            *token = token_response.access_token;
        }

        {
            let mut exp = self.token_expiry.write().await;
            *exp = expiry;
        }

        tracing::debug!(
            "WatsonX IAM token refreshed, expires in {} seconds",
            token_response.expires_in
        );

        Ok(())
    }

    /// Ensure we have a valid token
    async fn ensure_valid_token(&self) -> Result<String> {
        let is_expired = {
            let expiry = self.token_expiry.read().await;
            Instant::now() >= *expiry
        };

        if is_expired {
            self.refresh_token().await?;
        }

        let token = self.access_token.read().await;
        Ok(token.clone())
    }

    /// Convert OpenAI messages to WatsonX format
    fn convert_messages(&self, messages: &Value) -> Result<Vec<WatsonXMessage>> {
        let messages_arr = messages
            .as_array()
            .ok_or_else(|| anyhow!("messages must be an array"))?;

        let mut watsonx_messages = Vec::new();

        for msg in messages_arr {
            let role = msg["role"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing role"))?;
            let content = msg["content"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing content"))?;

            // Map OpenAI roles to WatsonX roles
            let watsonx_role = role;

            watsonx_messages.push(WatsonXMessage {
                role: watsonx_role.to_string(),
                content: content.to_string(),
            });
        }

        Ok(watsonx_messages)
    }

    /// Convert messages to a single prompt string for text generation
    fn messages_to_prompt(&self, messages: &Value) -> Result<String> {
        let messages_arr = messages
            .as_array()
            .ok_or_else(|| anyhow!("messages must be an array"))?;

        let mut prompt = String::new();

        for msg in messages_arr {
            let role = msg["role"].as_str().unwrap_or("user");
            let content = msg["content"].as_str().unwrap_or("");

            match role {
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
                    prompt.push_str(&format!("{}: {}\n\n", role, content));
                }
            }
        }

        prompt.push_str("Assistant: ");
        Ok(prompt)
    }

    /// Check if the model supports chat format
    fn supports_chat(&self) -> bool {
        self.model_id.contains("chat")
            || self.model_id.contains("instruct")
            || self.model_id.contains("llama")
            || self.model_id.contains("mixtral")
    }
}

#[async_trait]
impl ProviderTrait for WatsonXProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let access_token = self.ensure_valid_token().await?;

        // Extract parameters
        let max_tokens = params
            .get("max_tokens")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
            .unwrap_or(1024);

        let temperature = params
            .get("temperature")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32);

        let top_p = params
            .get("top_p")
            .and_then(|v| v.as_f64())
            .map(|v| v as f32);

        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());

        // Use chat endpoint if model supports it
        if self.supports_chat() {
            let watsonx_messages = self.convert_messages(&messages)?;

            let request = WatsonXChatRequest {
                model_id: model.clone(),
                project_id: self.project_id.clone(),
                messages: watsonx_messages,
                max_tokens: Some(max_tokens),
                temperature,
                top_p,
            };

            let url = format!("{}/ml/v1/text/chat?version=2024-03-14", self.base_url);

            let response = self
                .client
                .post(&url)
                .header("Authorization", format!("Bearer {}", access_token))
                .header("Content-Type", "application/json")
                .json(&request)
                .send()
                .await
                .context("Failed to send WatsonX chat request")?;

            if !response.status().is_success() {
                let status = response.status();
                let error_text = response.text().await.unwrap_or_default();
                return Err(anyhow!("WatsonX chat error ({}): {}", status, error_text));
            }

            let watsonx_response: WatsonXChatResponse = response
                .json()
                .await
                .context("Failed to parse WatsonX chat response")?;

            // Convert to OpenAI format
            let choices: Vec<Value> = watsonx_response
                .choices
                .iter()
                .map(|choice| {
                    json!({
                        "index": choice.index,
                        "message": {
                            "role": choice.message.role,
                            "content": choice.message.content,
                        },
                        "finish_reason": choice.finish_reason.as_deref().unwrap_or("stop"),
                    })
                })
                .collect();

            let usage = watsonx_response.usage.map(|u| {
                json!({
                    "prompt_tokens": u.prompt_tokens,
                    "completion_tokens": u.completion_tokens,
                    "total_tokens": u.total_tokens,
                })
            });

            return Ok(json!({
                "id": watsonx_response.id.unwrap_or_else(|| format!("watsonx-{}", uuid::Uuid::new_v4())),
                "object": "chat.completion",
                "created": watsonx_response.created.unwrap_or_else(|| chrono::Utc::now().timestamp()),
                "model": model,
                "choices": choices,
                "usage": usage,
            }));
        }

        // Fall back to text generation for non-chat models
        let prompt = self.messages_to_prompt(&messages)?;

        let request = WatsonXGenerationRequest {
            model_id: model.clone(),
            project_id: self.project_id.clone(),
            input: prompt,
            parameters: WatsonXParameters {
                max_new_tokens: Some(max_tokens),
                temperature,
                top_p,
                ..Default::default()
            },
        };

        let url = format!("{}/ml/v1/text/generation?version=2024-03-14", self.base_url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send WatsonX generation request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "WatsonX generation error ({}): {}",
                status,
                error_text
            ));
        }

        let watsonx_response: WatsonXGenerationResponse = response
            .json()
            .await
            .context("Failed to parse WatsonX generation response")?;

        // Convert to OpenAI format
        let result = watsonx_response
            .results
            .first()
            .ok_or_else(|| anyhow!("No results in WatsonX response"))?;

        let prompt_tokens = result.input_token_count.unwrap_or(0);
        let completion_tokens = result.generated_token_count.unwrap_or(0);

        Ok(json!({
            "id": format!("watsonx-{}", uuid::Uuid::new_v4()),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": model,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": result.generated_text,
                },
                "finish_reason": result.stop_reason.as_deref().unwrap_or("stop"),
            }],
            "usage": {
                "prompt_tokens": prompt_tokens,
                "completion_tokens": completion_tokens,
                "total_tokens": prompt_tokens + completion_tokens,
            },
        }))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let access_token = self.ensure_valid_token().await?;

        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("ibm/slate-125m-english-rtrvr");

        // Convert input to array of strings
        let inputs: Vec<String> = match &input {
            Value::String(s) => vec![s.clone()],
            Value::Array(arr) => arr
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => return Err(anyhow!("Invalid input format for embeddings")),
        };

        let request = json!({
            "model_id": model,
            "project_id": self.project_id,
            "inputs": inputs,
        });

        let url = format!("{}/ml/v1/text/embeddings?version=2024-03-14", self.base_url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send WatsonX embeddings request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "WatsonX embeddings error ({}): {}",
                status,
                error_text
            ));
        }

        let watsonx_response: Value = response.json().await?;

        // Extract embeddings from response
        let results = watsonx_response["results"]
            .as_array()
            .ok_or_else(|| anyhow!("No results in embeddings response"))?;

        let embeddings: Vec<Value> = results
            .iter()
            .enumerate()
            .map(|(i, r)| {
                json!({
                    "object": "embedding",
                    "index": i,
                    "embedding": r["embedding"],
                })
            })
            .collect();

        Ok(json!({
            "object": "list",
            "data": embeddings,
            "model": model,
            "usage": {
                "prompt_tokens": inputs.iter().map(|s| s.split_whitespace().count()).sum::<usize>(),
                "total_tokens": inputs.iter().map(|s| s.split_whitespace().count()).sum::<usize>(),
            },
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        let access_token = self.ensure_valid_token().await?;

        let url = format!(
            "{}/ml/v1/foundation_model_specs?version=2024-03-14",
            self.base_url
        );

        let response = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .send()
            .await
            .context("Failed to list WatsonX models")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "WatsonX list models error ({}): {}",
                status,
                error_text
            ));
        }

        let watsonx_response: Value = response.json().await?;

        // Convert to OpenAI format
        let resources = watsonx_response["resources"]
            .as_array()
            .ok_or_else(|| anyhow!("No resources in models response"))?;

        let models: Vec<Value> = resources
            .iter()
            .map(|r| {
                json!({
                    "id": r["model_id"],
                    "object": "model",
                    "created": chrono::Utc::now().timestamp(),
                    "owned_by": "ibm",
                })
            })
            .collect();

        Ok(json!({
            "object": "list",
            "data": models,
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "model_id": self.model_id,
            "provider": "watsonx",
            "project_id": self.project_id,
            "base_url": self.base_url,
        })
    }

    fn get_provider_name(&self) -> &str {
        "watsonx"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_messages_to_prompt() {
        let provider = WatsonXProvider {
            client: Client::new(),
            api_key: "test".to_string(),
            base_url: WATSONX_DEFAULT_URL.to_string(),
            project_id: "test".to_string(),
            model_id: "test".to_string(),
            access_token: Arc::new(RwLock::new(String::new())),
            token_expiry: Arc::new(RwLock::new(Instant::now())),
        };

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Hello!"},
        ]);

        let prompt = provider.messages_to_prompt(&messages).unwrap();
        assert!(prompt.contains("System: You are a helpful assistant."));
        assert!(prompt.contains("Human: Hello!"));
        assert!(prompt.ends_with("Assistant: "));
    }

    #[test]
    fn test_supports_chat() {
        let chat_provider = WatsonXProvider {
            client: Client::new(),
            api_key: "test".to_string(),
            base_url: WATSONX_DEFAULT_URL.to_string(),
            project_id: "test".to_string(),
            model_id: "ibm/granite-13b-chat-v2".to_string(),
            access_token: Arc::new(RwLock::new(String::new())),
            token_expiry: Arc::new(RwLock::new(Instant::now())),
        };

        assert!(chat_provider.supports_chat());

        let base_provider = WatsonXProvider {
            client: Client::new(),
            api_key: "test".to_string(),
            base_url: WATSONX_DEFAULT_URL.to_string(),
            project_id: "test".to_string(),
            model_id: "ibm/granite-13b-base".to_string(),
            access_token: Arc::new(RwLock::new(String::new())),
            token_expiry: Arc::new(RwLock::new(Instant::now())),
        };

        assert!(!base_provider.supports_chat());
    }
}
