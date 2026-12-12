//! AI21 Labs provider implementation
//! Advanced language models with enterprise features

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// AI21 Labs provider
pub struct AI21Provider {
    client: Client,
    api_key: String,
    model_id: String,
}

#[derive(Debug, Serialize)]
struct AI21ChatRequest {
    model: String,
    messages: Vec<AI21Message>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
struct AI21Message {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct AI21ChatResponse {
    choices: Vec<AI21Choice>,
    usage: Option<AI21Usage>,
}

#[derive(Debug, Deserialize)]
struct AI21Choice {
    message: AI21ResponseMessage,
    finish_reason: Option<String>,
    index: u32,
}

#[derive(Debug, Deserialize)]
struct AI21ResponseMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct AI21Usage {
    prompt_tokens: Option<u32>,
    completion_tokens: Option<u32>,
    total_tokens: Option<u32>,
}

impl AI21Provider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("ai21/") {
            model.strip_prefix("ai21/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.ai21.com/studio/v1"
    }

    /// List of supported AI21 models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Jamba models
            "jamba-1.5-large",
            "jamba-1.5-mini",
            "jamba-instruct",
            "jamba-instruct-preview",
            // Jurassic models
            "j2-ultra",
            "j2-mid",
            "j2-light",
            // Task-specific models
            "summarize",
            "paraphrase",
            "grammatical-error-corrections",
            "answer-generation",
            "contextual-answers",
        ]
    }

    fn convert_openai_to_ai21_messages(&self, messages: &Value) -> Result<Vec<AI21Message>> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        let mut ai21_messages = Vec::new();

        for msg in messages_array {
            let role = msg
                .get("role")
                .and_then(|r| r.as_str())
                .ok_or_else(|| anyhow!("Message must have a role"))?;

            let content = msg
                .get("content")
                .and_then(|c| c.as_str())
                .ok_or_else(|| anyhow!("Message must have content"))?;

            // AI21 supports user and assistant roles
            let ai21_role = match role {
                "system" => "user", // Combine system with user message
                "user" => "user",
                "assistant" => "assistant",
                _ => "user", // Default fallback
            };

            ai21_messages.push(AI21Message {
                role: ai21_role.to_string(),
                content: content.to_string(),
            });
        }

        Ok(ai21_messages)
    }

    fn convert_ai21_to_openai_response(&self, response: AI21ChatResponse) -> Value {
        let choices: Vec<Value> = response
            .choices
            .into_iter()
            .map(|choice| {
                json!({
                    "index": choice.index,
                    "message": {
                        "role": choice.message.role,
                        "content": choice.message.content
                    },
                    "finish_reason": choice.finish_reason.unwrap_or("stop".to_string())
                })
            })
            .collect();

        json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": self.model_id,
            "choices": choices,
            "usage": {
                "prompt_tokens": response.usage.as_ref().and_then(|u| u.prompt_tokens).unwrap_or(0),
                "completion_tokens": response.usage.as_ref().and_then(|u| u.completion_tokens).unwrap_or(0),
                "total_tokens": response.usage.as_ref().and_then(|u| u.total_tokens).unwrap_or(0)
            }
        })
    }
}

#[async_trait]
impl ProviderTrait for AI21Provider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let ai21_messages = self.convert_openai_to_ai21_messages(&messages)?;

        let request = AI21ChatRequest {
            model: self.model_id.clone(),
            messages: ai21_messages,
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            stop: params.get("stop").and_then(|v| v.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            }),
            stream: params.get("stream").and_then(|v| v.as_bool()),
        };

        let endpoint = if self.model_id.starts_with("jamba") {
            "chat/completions"
        } else {
            &format!("{}/complete", self.model_id) // For legacy Jurassic models
        };

        let response = self
            .client
            .post(format!("{}/{}", self.get_base_url(), endpoint))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to AI21: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("AI21 API error {}: {}", status, error_text));
        }

        if self.model_id.starts_with("jamba") {
            // New chat completions format
            let ai21_response: AI21ChatResponse = response
                .json()
                .await
                .map_err(|e| anyhow!("Failed to parse AI21 response: {}", e))?;

            Ok(self.convert_ai21_to_openai_response(ai21_response))
        } else {
            // Legacy format for Jurassic models
            let response_value: Value = response
                .json()
                .await
                .map_err(|e| anyhow!("Failed to parse AI21 response: {}", e))?;

            // Convert legacy format to OpenAI format
            if let Some(completions) = response_value.get("completions").and_then(|c| c.as_array())
            {
                let text = completions
                    .first()
                    .and_then(|comp| {
                        comp.get("data")
                            .and_then(|d| d.get("text"))
                            .and_then(|t| t.as_str())
                    })
                    .unwrap_or("");

                Ok(json!({
                    "id": uuid::Uuid::new_v4().to_string(),
                    "object": "chat.completion",
                    "created": chrono::Utc::now().timestamp(),
                    "model": self.model_id,
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": text
                        },
                        "finish_reason": "stop"
                    }],
                    "usage": {
                        "prompt_tokens": 0,
                        "completion_tokens": 0,
                        "total_tokens": 0
                    }
                }))
            } else {
                Ok(response_value)
            }
        }
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("AI21 does not support embeddings"))
    }

    async fn list_models(&self) -> Result<Value> {
        // AI21 doesn't have a public models endpoint, return supported models
        let models = Self::supported_models()
            .iter()
            .map(|&model| {
                json!({
                    "id": model,
                    "object": "model",
                    "created": 1677610602,
                    "owned_by": "ai21",
                    "permission": [],
                    "root": model,
                    "parent": null,
                    "capabilities": {
                        "chat": model.starts_with("jamba"),
                        "completion": !model.starts_with("jamba"),
                        "task_specific": matches!(model, "summarize" | "paraphrase" | "grammatical-error-corrections" | "answer-generation" | "contextual-answers")
                    }
                })
            })
            .collect::<Vec<_>>();

        Ok(json!({
            "object": "list",
            "data": models
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "ai21",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": self.supports_streaming(),
            "supports_chat": self.supports_chat(),
            "supports_completion": self.supports_completion(),
            "task_specific": self.is_task_specific(),
            "model_family": self.get_model_family()
        })
    }

    fn get_provider_name(&self) -> &str {
        "ai21"
    }
}

impl AI21Provider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "jamba-1.5-large" => 256000,
            "jamba-1.5-mini" => 256000,
            "jamba-instruct" => 256000,
            "jamba-instruct-preview" => 256000,
            "j2-ultra" => 8192,
            "j2-mid" => 8192,
            "j2-light" => 8192,
            _ => 4096, // Default for task-specific models
        }
    }

    fn supports_streaming(&self) -> bool {
        self.model_id.starts_with("jamba") || self.model_id.starts_with("j2")
    }

    fn supports_chat(&self) -> bool {
        self.model_id.starts_with("jamba")
    }

    fn supports_completion(&self) -> bool {
        self.model_id.starts_with("j2") || self.is_task_specific()
    }

    fn is_task_specific(&self) -> bool {
        matches!(
            self.model_id.as_str(),
            "summarize"
                | "paraphrase"
                | "grammatical-error-corrections"
                | "answer-generation"
                | "contextual-answers"
        )
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.starts_with("jamba") {
            "jamba"
        } else if self.model_id.starts_with("j2") {
            "jurassic"
        } else if self.is_task_specific() {
            "task_specific"
        } else {
            "unknown"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        let provider =
            AI21Provider::from_model_string("ai21/jamba-1.5-large", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "jamba-1.5-large");

        let provider = AI21Provider::from_model_string("j2-ultra", api_key).unwrap();
        assert_eq!(provider.model_id, "j2-ultra");
    }

    #[test]
    fn test_capabilities() {
        let provider = AI21Provider::new("test".to_string(), "jamba-1.5-large".to_string());
        assert!(provider.supports_chat());
        assert!(provider.supports_streaming());
        assert!(!provider.is_task_specific());
        assert_eq!(provider.get_max_tokens(), 256000);

        let provider = AI21Provider::new("test".to_string(), "j2-ultra".to_string());
        assert!(!provider.supports_chat());
        assert!(provider.supports_completion());
        assert!(!provider.is_task_specific());

        let provider = AI21Provider::new("test".to_string(), "summarize".to_string());
        assert!(!provider.supports_chat());
        assert!(provider.supports_completion());
        assert!(provider.is_task_specific());
    }

    #[test]
    fn test_message_conversion() {
        let provider = AI21Provider::new("test".to_string(), "jamba-1.5-large".to_string());

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant"},
            {"role": "user", "content": "Hello"},
            {"role": "assistant", "content": "Hi there!"}
        ]);

        let ai21_messages = provider.convert_openai_to_ai21_messages(&messages).unwrap();
        assert_eq!(ai21_messages.len(), 3);
        assert_eq!(ai21_messages[0].role, "user"); // system converted to user
        assert_eq!(ai21_messages[1].role, "user");
        assert_eq!(ai21_messages[2].role, "assistant");
    }

    #[test]
    fn test_supported_models() {
        let models = AI21Provider::supported_models();
        assert!(models.contains(&"jamba-1.5-large"));
        assert!(models.contains(&"j2-ultra"));
        assert!(models.contains(&"summarize"));
        assert!(models.len() > 8);
    }
}
