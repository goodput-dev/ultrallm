//! Salesforce Einstein GPT Provider
//!
//! Provides integration with Salesforce Einstein AI/GPT models.
//! Uses OAuth 2.0 JWT Bearer Flow for authentication.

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

/// Salesforce Einstein GPT provider
pub struct SalesforceEinsteinProvider {
    client: Client,
    instance_url: String,
    client_id: String,
    access_token: Arc<RwLock<String>>,
    token_expiry: Arc<RwLock<Instant>>,
    model_api_name: String,
}

/// OAuth token response
#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    token_type: String,
    instance_url: String,
    #[serde(default)]
    expires_in: Option<u64>,
}

/// Einstein generation request
#[derive(Debug, Serialize)]
struct EinsteinGenerationRequest {
    prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_sequences: Option<Vec<String>>,
}

/// Einstein chat request
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EinsteinChatRequest {
    messages: Vec<EinsteinMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
}

/// Einstein message
#[derive(Debug, Serialize, Deserialize)]
struct EinsteinMessage {
    role: String,
    content: String,
}

/// Einstein generation response
#[derive(Debug, Deserialize)]
struct EinsteinGenerationResponse {
    id: Option<String>,
    generation: GenerationContent,
}

/// Generation content
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenerationContent {
    generated_text: String,
    #[serde(default)]
    parameters: Option<Value>,
}

/// Einstein chat response
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EinsteinChatResponse {
    id: Option<String>,
    generation: ChatGeneration,
    #[serde(default)]
    prompt_tokens: Option<u64>,
    #[serde(default)]
    generation_tokens: Option<u64>,
}

/// Chat generation content
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatGeneration {
    role: String,
    content: String,
}

/// Error response
#[derive(Debug, Deserialize)]
struct EinsteinErrorResponse {
    message: Option<String>,
    #[serde(rename = "errorCode")]
    error_code: Option<String>,
}

impl SalesforceEinsteinProvider {
    /// Create a new Salesforce Einstein provider with access token
    pub fn new(instance_url: String, access_token: String, model_api_name: String) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .context("Failed to create HTTP client for Salesforce Einstein")?;

        // Token expires in 30 minutes by default, we'll refresh at 25 minutes
        let token_expiry = Instant::now() + Duration::from_secs(25 * 60);

        Ok(Self {
            client,
            instance_url,
            client_id: String::new(), // Not needed when using direct access token
            access_token: Arc::new(RwLock::new(access_token)),
            token_expiry: Arc::new(RwLock::new(token_expiry)),
            model_api_name,
        })
    }

    /// Create a new provider with OAuth credentials
    pub async fn with_oauth(
        instance_url: String,
        client_id: String,
        client_secret: String,
        username: String,
        password: String,
        security_token: String,
        model_api_name: String,
    ) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .context("Failed to create HTTP client for Salesforce Einstein")?;

        let provider = Self {
            client,
            instance_url: instance_url.clone(),
            client_id: client_id.clone(),
            access_token: Arc::new(RwLock::new(String::new())),
            token_expiry: Arc::new(RwLock::new(Instant::now())),
            model_api_name,
        };

        // Get initial token using password flow
        provider
            .refresh_token_password_flow(
                &client_id,
                &client_secret,
                &username,
                &password,
                &security_token,
            )
            .await?;

        Ok(provider)
    }

    /// Create from environment variables
    pub async fn from_env() -> Result<Self> {
        let instance_url =
            std::env::var("SALESFORCE_INSTANCE_URL").context("SALESFORCE_INSTANCE_URL not set")?;

        let model_api_name = std::env::var("SALESFORCE_MODEL")
            .unwrap_or_else(|_| "sfdc_ai__DefaultOpenAIGPT4".to_string());

        // Check for direct access token first
        if let Ok(access_token) = std::env::var("SALESFORCE_ACCESS_TOKEN") {
            return Self::new(instance_url, access_token, model_api_name);
        }

        // Otherwise, use OAuth credentials
        let client_id =
            std::env::var("SALESFORCE_CLIENT_ID").context("SALESFORCE_CLIENT_ID not set")?;
        let client_secret = std::env::var("SALESFORCE_CLIENT_SECRET")
            .context("SALESFORCE_CLIENT_SECRET not set")?;
        let username =
            std::env::var("SALESFORCE_USERNAME").context("SALESFORCE_USERNAME not set")?;
        let password =
            std::env::var("SALESFORCE_PASSWORD").context("SALESFORCE_PASSWORD not set")?;
        let security_token = std::env::var("SALESFORCE_SECURITY_TOKEN").unwrap_or_default();

        Self::with_oauth(
            instance_url,
            client_id,
            client_secret,
            username,
            password,
            security_token,
            model_api_name,
        )
        .await
    }

    /// Refresh token using password flow
    async fn refresh_token_password_flow(
        &self,
        client_id: &str,
        client_secret: &str,
        username: &str,
        password: &str,
        security_token: &str,
    ) -> Result<()> {
        let token_url = format!("{}/services/oauth2/token", self.instance_url);

        let params = [
            ("grant_type", "password"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("username", username),
            ("password", &format!("{}{}", password, security_token)),
        ];

        let response = self
            .client
            .post(&token_url)
            .form(&params)
            .send()
            .await
            .context("Failed to request Salesforce OAuth token")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Salesforce OAuth error ({}): {}",
                status,
                error_text
            ));
        }

        let token_response: OAuthTokenResponse = response
            .json()
            .await
            .context("Failed to parse Salesforce OAuth response")?;

        // Update token (expires in ~30 minutes, refresh at 25 minutes)
        let expiry = Instant::now()
            + Duration::from_secs(token_response.expires_in.unwrap_or(30 * 60) - 300);

        {
            let mut token = self.access_token.write().await;
            *token = token_response.access_token;
        }

        {
            let mut exp = self.token_expiry.write().await;
            *exp = expiry;
        }

        tracing::debug!("Salesforce Einstein OAuth token refreshed");

        Ok(())
    }

    /// Ensure we have a valid token
    async fn ensure_valid_token(&self) -> Result<String> {
        let is_expired = {
            let expiry = self.token_expiry.read().await;
            Instant::now() >= *expiry
        };

        if is_expired {
            // For now, we can't auto-refresh without credentials
            // In a full implementation, store credentials and refresh
            tracing::warn!("Salesforce token may be expired - manual refresh may be required");
        }

        let token = self.access_token.read().await;
        if token.is_empty() {
            return Err(anyhow!("No access token available"));
        }
        Ok(token.clone())
    }

    /// Convert OpenAI messages to Einstein format
    fn convert_messages(&self, messages: &Value) -> Result<Vec<EinsteinMessage>> {
        let messages_arr = messages
            .as_array()
            .ok_or_else(|| anyhow!("messages must be an array"))?;

        let mut einstein_messages = Vec::new();

        for msg in messages_arr {
            let role = msg["role"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing role"))?;
            let content = msg["content"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing content"))?;

            // Map OpenAI roles to Einstein roles
            let einstein_role = role;

            einstein_messages.push(EinsteinMessage {
                role: einstein_role.to_string(),
                content: content.to_string(),
            });
        }

        Ok(einstein_messages)
    }

    /// Convert messages to a single prompt string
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
                    prompt.push_str(&format!("Instructions: {}\n\n", content));
                }
                "user" => {
                    prompt.push_str(&format!("User: {}\n\n", content));
                }
                "assistant" => {
                    prompt.push_str(&format!("Assistant: {}\n\n", content));
                }
                _ => {
                    prompt.push_str(&format!("{}: {}\n\n", role, content));
                }
            }
        }

        Ok(prompt)
    }
}

#[async_trait]
impl ProviderTrait for SalesforceEinsteinProvider {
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
            .map(|v| v as u32);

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
            .unwrap_or_else(|| self.model_api_name.clone());

        // Try chat endpoint first
        let einstein_messages = self.convert_messages(&messages)?;

        let chat_request = EinsteinChatRequest {
            messages: einstein_messages,
            max_tokens,
            temperature,
            top_p,
        };

        let url = format!(
            "{}/services/data/v60.0/einstein/llm/prompt/chat/generations",
            self.instance_url
        );

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", "application/json")
            .header("x-sfdc-app-context", "Einstein")
            .header("x-model-api-name", &model)
            .json(&chat_request)
            .send()
            .await;

        match response {
            Ok(resp) if resp.status().is_success() => {
                let einstein_response: EinsteinChatResponse = resp
                    .json()
                    .await
                    .context("Failed to parse Einstein chat response")?;

                let prompt_tokens = einstein_response.prompt_tokens.unwrap_or(0);
                let completion_tokens = einstein_response.generation_tokens.unwrap_or(0);

                return Ok(json!({
                    "id": einstein_response.id.unwrap_or_else(|| format!("einstein-{}", uuid::Uuid::new_v4())),
                    "object": "chat.completion",
                    "created": chrono::Utc::now().timestamp(),
                    "model": model,
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": einstein_response.generation.role,
                            "content": einstein_response.generation.content,
                        },
                        "finish_reason": "stop",
                    }],
                    "usage": {
                        "prompt_tokens": prompt_tokens,
                        "completion_tokens": completion_tokens,
                        "total_tokens": prompt_tokens + completion_tokens,
                    },
                }));
            }
            Ok(resp) => {
                let status = resp.status();
                let error_text = resp.text().await.unwrap_or_default();
                tracing::warn!(
                    "Chat endpoint failed ({}), trying generation endpoint: {}",
                    status,
                    error_text
                );
            }
            Err(e) => {
                tracing::warn!("Chat endpoint failed: {}, trying generation endpoint", e);
            }
        }

        // Fallback to generation endpoint
        let prompt = self.messages_to_prompt(&messages)?;

        let gen_request = EinsteinGenerationRequest {
            prompt,
            max_tokens,
            temperature,
            top_p,
            stop_sequences: None,
        };

        let url = format!(
            "{}/services/data/v60.0/einstein/llm/prompt/generations",
            self.instance_url
        );

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", "application/json")
            .header("x-sfdc-app-context", "Einstein")
            .header("x-model-api-name", &model)
            .json(&gen_request)
            .send()
            .await
            .context("Failed to send Einstein generation request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Einstein generation error ({}): {}",
                status,
                error_text
            ));
        }

        let einstein_response: EinsteinGenerationResponse = response
            .json()
            .await
            .context("Failed to parse Einstein generation response")?;

        Ok(json!({
            "id": einstein_response.id.unwrap_or_else(|| format!("einstein-{}", uuid::Uuid::new_v4())),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": model,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": einstein_response.generation.generated_text,
                },
                "finish_reason": "stop",
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0,
            },
        }))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let access_token = self.ensure_valid_token().await?;

        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("sfdc_ai__DefaultOpenAIEmbedding");

        // Convert input to array of strings
        let inputs: Vec<String> = match &input {
            Value::String(s) => vec![s.clone()],
            Value::Array(arr) => arr
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => return Err(anyhow!("Invalid input format for embeddings")),
        };

        // Einstein embeddings endpoint
        let url = format!(
            "{}/services/data/v60.0/einstein/llm/prompt/embeddings",
            self.instance_url
        );

        let request = json!({
            "prompts": inputs,
        });

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", "application/json")
            .header("x-sfdc-app-context", "Einstein")
            .header("x-model-api-name", model)
            .json(&request)
            .send()
            .await
            .context("Failed to send Einstein embeddings request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Einstein embeddings error ({}): {}",
                status,
                error_text
            ));
        }

        let einstein_response: Value = response.json().await?;

        // Extract embeddings
        let embeddings_data = einstein_response["embeddings"]
            .as_array()
            .ok_or_else(|| anyhow!("No embeddings in response"))?;

        let embeddings: Vec<Value> = embeddings_data
            .iter()
            .enumerate()
            .map(|(i, e)| {
                json!({
                    "object": "embedding",
                    "index": i,
                    "embedding": e,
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

        // Try to list available Einstein models
        let url = format!(
            "{}/services/data/v60.0/einstein/llm/models",
            self.instance_url
        );

        let response = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .send()
            .await;

        match response {
            Ok(resp) if resp.status().is_success() => {
                let einstein_response: Value = resp.json().await?;

                let empty_vec = Vec::new();
                let models_data = einstein_response["models"].as_array().unwrap_or(&empty_vec);

                let models: Vec<Value> = models_data
                    .iter()
                    .map(|m| {
                        json!({
                            "id": m["apiName"].as_str().unwrap_or("unknown"),
                            "object": "model",
                            "created": chrono::Utc::now().timestamp(),
                            "owned_by": "salesforce",
                        })
                    })
                    .collect();

                Ok(json!({
                    "object": "list",
                    "data": models,
                }))
            }
            _ => {
                // Return static list if API fails
                Ok(json!({
                    "object": "list",
                    "data": [
                        {"id": "sfdc_ai__DefaultOpenAIGPT4", "object": "model", "owned_by": "salesforce"},
                        {"id": "sfdc_ai__DefaultOpenAIGPT35", "object": "model", "owned_by": "salesforce"},
                        {"id": "sfdc_ai__DefaultOpenAIEmbedding", "object": "model", "owned_by": "salesforce"},
                    ],
                }))
            }
        }
    }

    fn get_model_info(&self) -> Value {
        json!({
            "model_api_name": self.model_api_name,
            "provider": "salesforce",
            "instance_url": self.instance_url,
        })
    }

    fn get_provider_name(&self) -> &str {
        "salesforce"
    }

    fn supports_streaming(&self) -> bool {
        false // Einstein GPT doesn't currently support streaming
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_messages_to_prompt() {
        let provider = SalesforceEinsteinProvider {
            client: Client::new(),
            instance_url: "https://test.salesforce.com".to_string(),
            client_id: String::new(),
            access_token: Arc::new(RwLock::new("test".to_string())),
            token_expiry: Arc::new(RwLock::new(Instant::now() + Duration::from_secs(3600))),
            model_api_name: "test".to_string(),
        };

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Hello!"},
        ]);

        let prompt = provider.messages_to_prompt(&messages).unwrap();
        assert!(prompt.contains("Instructions: You are a helpful assistant."));
        assert!(prompt.contains("User: Hello!"));
    }

    #[test]
    fn test_convert_messages() {
        let provider = SalesforceEinsteinProvider {
            client: Client::new(),
            instance_url: "https://test.salesforce.com".to_string(),
            client_id: String::new(),
            access_token: Arc::new(RwLock::new("test".to_string())),
            token_expiry: Arc::new(RwLock::new(Instant::now() + Duration::from_secs(3600))),
            model_api_name: "test".to_string(),
        };

        let messages = json!([
            {"role": "system", "content": "System prompt"},
            {"role": "user", "content": "User message"},
        ]);

        let converted = provider.convert_messages(&messages).unwrap();
        assert_eq!(converted.len(), 2);
        assert_eq!(converted[0].role, "system");
        assert_eq!(converted[1].role, "user");
    }
}
