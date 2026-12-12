//! Baidu Qianfan (ERNIE) provider implementation
//! Major Chinese LLM with OAuth 2.0 authentication

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use crate::providers::ProviderTrait;

/// Cached OAuth token
struct CachedToken {
    token: String,
    expires_at: Instant,
}

/// Baidu Qianfan provider for ERNIE models
pub struct QianfanProvider {
    client: Client,
    access_key: String,
    secret_key: String,
    model_id: String,
    cached_token: RwLock<Option<CachedToken>>,
}

/// Qianfan OAuth token response
#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

/// Qianfan chat request format
#[derive(Debug, Serialize)]
struct QianfanChatRequest {
    messages: Vec<QianfanMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    penalty_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
struct QianfanMessage {
    role: String,
    content: String,
}

/// Qianfan chat response
#[derive(Debug, Deserialize)]
struct QianfanChatResponse {
    id: String,
    result: String,
    is_truncated: bool,
    finish_reason: String,
    usage: QianfanUsage,
}

#[derive(Debug, Deserialize)]
struct QianfanUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

impl QianfanProvider {
    pub fn new(access_key: String, secret_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            access_key,
            secret_key,
            model_id,
            cached_token: RwLock::new(None),
        }
    }

    pub fn from_model_string(model: &str, access_key: String, secret_key: String) -> Result<Self> {
        let model_id = if model.starts_with("qianfan/") {
            model.strip_prefix("qianfan/").unwrap().to_string()
        } else if model.starts_with("ernie/") {
            model.strip_prefix("ernie/").unwrap().to_string()
        } else if model.starts_with("baidu/") {
            model.strip_prefix("baidu/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(access_key, secret_key, model_id))
    }

    /// Get or refresh the OAuth access token
    async fn get_access_token(&self) -> Result<String> {
        // Check if we have a valid cached token
        {
            let cache = self.cached_token.read().unwrap();
            if let Some(ref cached) = *cache {
                if cached.expires_at > Instant::now() {
                    return Ok(cached.token.clone());
                }
            }
        }

        // Fetch a new token
        let token_url = format!(
            "https://aip.baidubce.com/oauth/2.0/token?grant_type=client_credentials&client_id={}&client_secret={}",
            self.access_key, self.secret_key
        );

        let response = self
            .client
            .post(&token_url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send()
            .await
            .map_err(|e| anyhow!("Failed to get Qianfan access token: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Qianfan OAuth error {}: {}", status, error_text));
        }

        let token_response: TokenResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse token response: {}", e))?;

        // Cache the token (subtract 60 seconds for safety margin)
        let expires_at =
            Instant::now() + Duration::from_secs(token_response.expires_in.saturating_sub(60));
        let token = token_response.access_token.clone();

        {
            let mut cache = self.cached_token.write().unwrap();
            *cache = Some(CachedToken {
                token: token.clone(),
                expires_at,
            });
        }

        Ok(token)
    }

    fn get_api_endpoint(&self) -> &str {
        // Different models have different endpoints
        match self.model_id.as_str() {
            "ernie-4.0" | "ernie-4" => "https://aip.baidubce.com/rpc/2.0/ai_custom/v1/wenxinworkshop/chat/completions_pro",
            "ernie-4.0-turbo" => "https://aip.baidubce.com/rpc/2.0/ai_custom/v1/wenxinworkshop/chat/ernie-4.0-turbo-8k",
            "ernie-3.5" | "ernie-3.5-turbo" => "https://aip.baidubce.com/rpc/2.0/ai_custom/v1/wenxinworkshop/chat/completions",
            "ernie-speed" => "https://aip.baidubce.com/rpc/2.0/ai_custom/v1/wenxinworkshop/chat/ernie_speed",
            "ernie-lite" => "https://aip.baidubce.com/rpc/2.0/ai_custom/v1/wenxinworkshop/chat/ernie-lite-8k",
            "ernie-tiny" => "https://aip.baidubce.com/rpc/2.0/ai_custom/v1/wenxinworkshop/chat/ernie-tiny-8k",
            _ => "https://aip.baidubce.com/rpc/2.0/ai_custom/v1/wenxinworkshop/chat/completions",
        }
    }

    /// List of supported Qianfan models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // ERNIE 4.0 series
            "ernie-4.0",
            "ernie-4",
            "ernie-4.0-turbo",
            "ernie-4.0-8k",
            // ERNIE 3.5 series
            "ernie-3.5",
            "ernie-3.5-turbo",
            "ernie-3.5-8k",
            // Lightweight models
            "ernie-speed",
            "ernie-lite",
            "ernie-tiny",
            // Legacy
            "ernie-bot",
            "ernie-bot-turbo",
        ]
    }

    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "ernie-4.0" | "ernie-4" | "ernie-4.0-turbo" => 4096,
            "ernie-3.5" | "ernie-3.5-turbo" => 4096,
            "ernie-speed" | "ernie-lite" | "ernie-tiny" => 4096,
            _ => 4096,
        }
    }

    fn get_context_window(&self) -> u32 {
        match self.model_id.as_str() {
            "ernie-4.0" | "ernie-4" => 8192,
            "ernie-4.0-turbo" | "ernie-4.0-8k" => 8192,
            "ernie-3.5" | "ernie-3.5-turbo" | "ernie-3.5-8k" => 8192,
            "ernie-speed" | "ernie-lite" | "ernie-tiny" => 8192,
            _ => 8192,
        }
    }

    /// Convert OpenAI-style messages to Qianfan format
    fn convert_messages(&self, messages: &Value) -> Result<(Vec<QianfanMessage>, Option<String>)> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        let mut qianfan_messages = Vec::new();
        let mut system_prompt = None;

        for msg in messages_array {
            let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");

            if role == "system" {
                // Qianfan uses a separate system field
                system_prompt = Some(content.to_string());
            } else {
                qianfan_messages.push(QianfanMessage {
                    role: role.to_string(),
                    content: content.to_string(),
                });
            }
        }

        Ok((qianfan_messages, system_prompt))
    }
}

#[async_trait]
impl ProviderTrait for QianfanProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let access_token = self.get_access_token().await?;
        let (qianfan_messages, system_prompt) = self.convert_messages(&messages)?;

        let request = QianfanChatRequest {
            messages: qianfan_messages,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            penalty_score: params.get("frequency_penalty").and_then(|v| v.as_f64()),
            system: system_prompt,
            stream: Some(false),
            max_output_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
        };

        let url = format!("{}?access_token={}", self.get_api_endpoint(), access_token);

        let response = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Qianfan: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Qianfan API error {}: {}", status, error_text));
        }

        let qf_response: QianfanChatResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Qianfan response: {}", e))?;

        // Convert to OpenAI-compatible format
        Ok(json!({
            "id": qf_response.id,
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": self.model_id,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": qf_response.result
                },
                "finish_reason": qf_response.finish_reason
            }],
            "usage": {
                "prompt_tokens": qf_response.usage.prompt_tokens,
                "completion_tokens": qf_response.usage.completion_tokens,
                "total_tokens": qf_response.usage.total_tokens
            }
        }))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!(
            "Qianfan embeddings require a separate endpoint configuration"
        ))
    }

    async fn list_models(&self) -> Result<Value> {
        // Return static list
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| json!({
                "id": m,
                "object": "model",
                "owned_by": "baidu"
            })).collect::<Vec<_>>()
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "qianfan",
            "max_tokens": self.get_max_tokens(),
            "context_window": self.get_context_window(),
            "supports_streaming": true,
            "supports_tools": false,
            "supports_vision": false,
            "supports_system_messages": true,
            "auth_type": "oauth2"
        })
    }

    fn get_provider_name(&self) -> &str {
        "qianfan"
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let access_token = self.get_access_token().await?;
        let (qianfan_messages, system_prompt) = self.convert_messages(&messages)?;

        let request = QianfanChatRequest {
            messages: qianfan_messages,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            penalty_score: params.get("frequency_penalty").and_then(|v| v.as_f64()),
            system: system_prompt,
            stream: Some(true),
            max_output_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
        };

        let url = format!("{}?access_token={}", self.get_api_endpoint(), access_token);

        let response = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send streaming request to Qianfan: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!(
                "Qianfan streaming error {}: {}",
                status,
                error_text
            ));
        }

        Ok(Some(response))
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let ak = "test-ak".to_string();
        let sk = "test-sk".to_string();

        // Test qianfan/ prefix
        let provider =
            QianfanProvider::from_model_string("qianfan/ernie-4.0", ak.clone(), sk.clone())
                .unwrap();
        assert_eq!(provider.model_id, "ernie-4.0");

        // Test ernie/ prefix
        let provider =
            QianfanProvider::from_model_string("ernie/ernie-3.5", ak.clone(), sk.clone()).unwrap();
        assert_eq!(provider.model_id, "ernie-3.5");

        // Test baidu/ prefix
        let provider =
            QianfanProvider::from_model_string("baidu/ernie-speed", ak.clone(), sk.clone())
                .unwrap();
        assert_eq!(provider.model_id, "ernie-speed");

        // Test direct model name
        let provider = QianfanProvider::from_model_string("ernie-lite", ak, sk).unwrap();
        assert_eq!(provider.model_id, "ernie-lite");
    }

    #[test]
    fn test_supported_models() {
        let models = QianfanProvider::supported_models();
        assert!(models.contains(&"ernie-4.0"));
        assert!(models.contains(&"ernie-3.5"));
        assert!(models.contains(&"ernie-speed"));
    }

    #[test]
    fn test_convert_messages() {
        let provider =
            QianfanProvider::new("ak".to_string(), "sk".to_string(), "ernie-4.0".to_string());

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Hello!"},
            {"role": "assistant", "content": "Hi!"},
            {"role": "user", "content": "How are you?"}
        ]);

        let (qf_messages, system) = provider.convert_messages(&messages).unwrap();

        assert_eq!(system, Some("You are a helpful assistant.".to_string()));
        assert_eq!(qf_messages.len(), 3); // Excludes system message
        assert_eq!(qf_messages[0].role, "user");
        assert_eq!(qf_messages[0].content, "Hello!");
    }
}
