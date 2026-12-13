//! Provider wrapper for direct provider access

use napi::bindgen_prelude::*;
use napi_derive::napi;
use std::collections::HashMap;
use std::sync::Arc;

use crate::error::into_napi_result;
use crate::types::{messages_to_json, Choice, CompletionResponse, Message, Usage};

/// A provider instance for direct LLM access
#[napi]
pub struct Provider {
    inner: Arc<dyn ultrallm::providers::ProviderTrait>,
    model_name: String,
    provider_name: String,
}

#[napi]
impl Provider {
    /// Create a new provider instance
    ///
    /// # Arguments
    /// * `model` - Model identifier in format "provider/model" (e.g., "openai/gpt-4")
    /// * `api_key` - Optional API key (uses environment variable if not provided)
    /// * `api_base` - Optional custom API base URL
    #[napi(constructor)]
    pub fn new(model: String, api_key: Option<String>, api_base: Option<String>) -> Result<Self> {
        // Parse provider and model from string
        let (provider_name, model_name) = if let Some((p, m)) = model.split_once('/') {
            (p.to_string(), m.to_string())
        } else {
            ("openai".to_string(), model.clone())
        };

        let config = ultrallm::providers::registry::ProviderConfig {
            provider_type: provider_name.clone(),
            model: model_name.clone(),
            api_key,
            api_base,
            additional_params: HashMap::new(),
            ..Default::default()
        };

        let registry = ultrallm::providers::registry::ProviderRegistry::with_defaults();
        let inner = into_napi_result(registry.create_provider(&config))?;

        Ok(Self {
            inner,
            model_name,
            provider_name,
        })
    }

    /// Get the provider name
    #[napi(getter)]
    pub fn provider(&self) -> String {
        self.provider_name.clone()
    }

    /// Get the model name
    #[napi(getter)]
    pub fn model(&self) -> String {
        self.model_name.clone()
    }

    /// Execute a chat completion
    ///
    /// # Arguments
    /// * `messages` - List of message objects with role and content
    /// * `temperature` - Optional temperature parameter
    /// * `max_tokens` - Optional max tokens parameter
    #[napi]
    pub async fn chat_completion(
        &self,
        messages: Vec<Message>,
        temperature: Option<f64>,
        max_tokens: Option<u32>,
    ) -> Result<CompletionResponse> {
        let messages_json = messages_to_json(&messages);
        let messages_value = serde_json::Value::Array(messages_json);

        let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
        provider_params.insert("model".to_string(), serde_json::json!(&self.model_name));
        if let Some(temp) = temperature {
            provider_params.insert("temperature".to_string(), serde_json::json!(temp));
        }
        if let Some(max_tok) = max_tokens {
            provider_params.insert("max_tokens".to_string(), serde_json::json!(max_tok));
        }

        let response = into_napi_result(
            self.inner
                .chat_completion(messages_value, provider_params)
                .await,
        )?;

        // Parse response
        let id = response["id"].as_str().unwrap_or("").to_string();
        let response_model = response["model"]
            .as_str()
            .unwrap_or(&self.model_name)
            .to_string();
        let created = response["created"].as_u64().unwrap_or(0) as u32;

        let choices: Vec<Choice> = response["choices"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .map(|(i, choice)| Choice {
                        index: i as u32,
                        message: Message {
                            role: choice["message"]["role"]
                                .as_str()
                                .unwrap_or("assistant")
                                .to_string(),
                            content: choice["message"]["content"]
                                .as_str()
                                .unwrap_or("")
                                .to_string(),
                            name: choice["message"]["name"].as_str().map(|s| s.to_string()),
                        },
                        finish_reason: choice["finish_reason"].as_str().map(|s| s.to_string()),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let usage = Usage {
            prompt_tokens: response["usage"]["prompt_tokens"].as_u64().unwrap_or(0) as u32,
            completion_tokens: response["usage"]["completion_tokens"].as_u64().unwrap_or(0) as u32,
            total_tokens: response["usage"]["total_tokens"].as_u64().unwrap_or(0) as u32,
        };

        Ok(CompletionResponse {
            id,
            model: response_model,
            choices,
            usage,
            created,
        })
    }
}
