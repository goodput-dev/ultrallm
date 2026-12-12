//! Snowflake Cortex Provider
//!
//! Provides integration with Snowflake Cortex LLM functions.
//! Uses JWT-based authentication with Snowflake.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::ProviderTrait;

/// Snowflake Cortex provider for Snowflake-hosted LLMs
pub struct SnowflakeCortexProvider {
    client: Client,
    account_identifier: String,
    auth_token: String,
    model_id: String,
    database: Option<String>,
    schema: Option<String>,
}

/// Snowflake Cortex completion request
#[derive(Debug, Serialize)]
struct CortexCompletionRequest {
    model: String,
    messages: Vec<CortexMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
}

/// Snowflake Cortex message
#[derive(Debug, Serialize, Deserialize)]
struct CortexMessage {
    role: String,
    content: String,
}

/// Snowflake Cortex completion response
#[derive(Debug, Deserialize)]
struct CortexCompletionResponse {
    id: Option<String>,
    model: String,
    choices: Vec<CortexChoice>,
    usage: Option<CortexUsage>,
}

/// Snowflake Cortex choice
#[derive(Debug, Deserialize)]
struct CortexChoice {
    index: u32,
    message: CortexMessage,
    finish_reason: Option<String>,
}

/// Snowflake Cortex usage
#[derive(Debug, Deserialize)]
struct CortexUsage {
    prompt_tokens: u64,
    completion_tokens: u64,
    total_tokens: u64,
}

/// Available Cortex models
const CORTEX_MODELS: &[&str] = &[
    "mistral-large",
    "mistral-large2",
    "snowflake-arctic",
    "llama3.1-8b",
    "llama3.1-70b",
    "llama3.1-405b",
    "llama3.2-1b",
    "llama3.2-3b",
    "mixtral-8x7b",
    "reka-core",
    "reka-flash",
    "jamba-1.5-mini",
    "jamba-1.5-large",
];

impl SnowflakeCortexProvider {
    /// Create a new Snowflake Cortex provider
    pub fn new(
        account_identifier: String,
        auth_token: String,
        model_id: String,
        database: Option<String>,
        schema: Option<String>,
    ) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .context("Failed to create HTTP client for Snowflake Cortex")?;

        Ok(Self {
            client,
            account_identifier,
            auth_token,
            model_id,
            database,
            schema,
        })
    }

    /// Create from environment variables
    pub fn from_env() -> Result<Self> {
        let account_identifier =
            std::env::var("SNOWFLAKE_ACCOUNT").context("SNOWFLAKE_ACCOUNT not set")?;

        let auth_token = std::env::var("SNOWFLAKE_TOKEN")
            .or_else(|_| std::env::var("SNOWFLAKE_JWT"))
            .context("SNOWFLAKE_TOKEN or SNOWFLAKE_JWT not set")?;

        let model_id =
            std::env::var("SNOWFLAKE_MODEL").unwrap_or_else(|_| "mistral-large".to_string());

        let database = std::env::var("SNOWFLAKE_DATABASE").ok();
        let schema = std::env::var("SNOWFLAKE_SCHEMA").ok();

        Self::new(account_identifier, auth_token, model_id, database, schema)
    }

    /// Get the Cortex API URL
    fn get_api_url(&self) -> String {
        format!(
            "https://{}.snowflakecomputing.com/api/v2/cortex/inference:complete",
            self.account_identifier
        )
    }

    /// Convert OpenAI messages to Cortex format
    fn convert_messages(&self, messages: &Value) -> Result<Vec<CortexMessage>> {
        let messages_arr = messages
            .as_array()
            .ok_or_else(|| anyhow!("messages must be an array"))?;

        let mut cortex_messages = Vec::new();

        for msg in messages_arr {
            let role = msg["role"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing role"))?;
            let content = msg["content"]
                .as_str()
                .ok_or_else(|| anyhow!("message missing content"))?;

            cortex_messages.push(CortexMessage {
                role: role.to_string(),
                content: content.to_string(),
            });
        }

        Ok(cortex_messages)
    }
}

#[async_trait]
impl ProviderTrait for SnowflakeCortexProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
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
            .unwrap_or_else(|| self.model_id.clone());

        let cortex_messages = self.convert_messages(&messages)?;

        let request = CortexCompletionRequest {
            model: model.clone(),
            messages: cortex_messages,
            max_tokens,
            temperature,
            top_p,
        };

        let url = self.get_api_url();

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.auth_token))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send Snowflake Cortex request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Snowflake Cortex error ({}): {}",
                status,
                error_text
            ));
        }

        let cortex_response: CortexCompletionResponse = response
            .json()
            .await
            .context("Failed to parse Snowflake Cortex response")?;

        // Convert to OpenAI format
        let choices: Vec<Value> = cortex_response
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

        let usage = cortex_response.usage.map(|u| {
            json!({
                "prompt_tokens": u.prompt_tokens,
                "completion_tokens": u.completion_tokens,
                "total_tokens": u.total_tokens,
            })
        });

        Ok(json!({
            "id": cortex_response.id.unwrap_or_else(|| format!("cortex-{}", uuid::Uuid::new_v4())),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": model,
            "choices": choices,
            "usage": usage,
        }))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("e5-base-v2");

        // Convert input to array of strings
        let inputs: Vec<String> = match &input {
            Value::String(s) => vec![s.clone()],
            Value::Array(arr) => arr
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => return Err(anyhow!("Invalid input format for embeddings")),
        };

        let url = format!(
            "https://{}.snowflakecomputing.com/api/v2/cortex/inference:embed",
            self.account_identifier
        );

        let request = json!({
            "model": model,
            "inputs": inputs,
        });

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.auth_token))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to send Snowflake Cortex embeddings request")?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!(
                "Snowflake Cortex embeddings error ({}): {}",
                status,
                error_text
            ));
        }

        let cortex_response: Value = response.json().await?;

        // Extract embeddings
        let embeddings_data = cortex_response["data"]
            .as_array()
            .ok_or_else(|| anyhow!("No data in embeddings response"))?;

        let embeddings: Vec<Value> = embeddings_data
            .iter()
            .enumerate()
            .map(|(i, e)| {
                json!({
                    "object": "embedding",
                    "index": i,
                    "embedding": e["embedding"],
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
        // Return static list of available Cortex models
        let models: Vec<Value> = CORTEX_MODELS
            .iter()
            .map(|model| {
                json!({
                    "id": model,
                    "object": "model",
                    "created": chrono::Utc::now().timestamp(),
                    "owned_by": "snowflake",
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
            "provider": "snowflake",
            "account": self.account_identifier,
            "database": self.database,
            "schema": self.schema,
        })
    }

    fn get_provider_name(&self) -> &str {
        "snowflake"
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_convert_messages() {
        let provider = SnowflakeCortexProvider {
            client: Client::new(),
            account_identifier: "test".to_string(),
            auth_token: "test".to_string(),
            model_id: "mistral-large".to_string(),
            database: None,
            schema: None,
        };

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Hello!"},
        ]);

        let converted = provider.convert_messages(&messages).unwrap();
        assert_eq!(converted.len(), 2);
        assert_eq!(converted[0].role, "system");
        assert_eq!(converted[1].role, "user");
    }

    #[test]
    fn test_api_url() {
        let provider = SnowflakeCortexProvider {
            client: Client::new(),
            account_identifier: "myorg-myaccount".to_string(),
            auth_token: "test".to_string(),
            model_id: "mistral-large".to_string(),
            database: None,
            schema: None,
        };

        let url = provider.get_api_url();
        assert_eq!(
            url,
            "https://myorg-myaccount.snowflakecomputing.com/api/v2/cortex/inference:complete"
        );
    }

    #[test]
    fn test_cortex_models() {
        assert!(CORTEX_MODELS.contains(&"mistral-large"));
        assert!(CORTEX_MODELS.contains(&"llama3.1-70b"));
    }
}
