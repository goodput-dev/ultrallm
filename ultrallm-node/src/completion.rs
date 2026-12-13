//! Completion functions for LLM inference

use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::error::into_napi_result;
use crate::types::{
    build_request_json, Choice, CompletionOptions, CompletionResponse, Message, Usage,
};

/// Parse model string in format "provider/model" or just "model"
fn parse_model_string(model: &str) -> (String, String) {
    if let Some((provider, model_name)) = model.split_once('/') {
        (provider.to_string(), model_name.to_string())
    } else {
        // Default to OpenAI if no provider specified
        ("openai".to_string(), model.to_string())
    }
}

/// Async completion function
///
/// # Arguments
/// * `options` - Completion options including model, messages, and parameters
///
/// # Returns
/// CompletionResponse with the model's response
#[napi]
pub async fn completion(options: CompletionOptions) -> Result<CompletionResponse> {
    let (provider_name, model_name) = parse_model_string(&options.model);

    let result = execute_completion(&provider_name, &model_name, &options).await;
    into_napi_result(result)
}

/// Execute a completion request
async fn execute_completion(
    provider_name: &str,
    model_name: &str,
    options: &CompletionOptions,
) -> anyhow::Result<CompletionResponse> {
    use std::collections::HashMap;

    // Create provider configuration
    let provider_config = ultrallm::providers::registry::ProviderConfig {
        provider_type: provider_name.to_string(),
        model: model_name.to_string(),
        api_key: options.api_key.clone(),
        api_base: None,
        additional_params: HashMap::new(),
        ..Default::default()
    };

    // Create provider instance
    let registry = ultrallm::providers::registry::ProviderRegistry::with_defaults();
    let provider = registry.create_provider(&provider_config)?;

    // Build messages JSON value
    let messages_json = build_request_json(options, model_name);

    // Build params for the provider
    let mut provider_params: HashMap<String, serde_json::Value> = HashMap::new();
    provider_params.insert("model".to_string(), serde_json::json!(model_name));
    if let Some(temp) = options.temperature {
        provider_params.insert("temperature".to_string(), serde_json::json!(temp));
    }
    if let Some(max_tok) = options.max_tokens {
        provider_params.insert("max_tokens".to_string(), serde_json::json!(max_tok));
    }

    // Execute completion
    let response = provider
        .chat_completion(messages_json, provider_params)
        .await?;

    // Parse response
    let id = response["id"].as_str().unwrap_or("").to_string();
    let model = response["model"].as_str().unwrap_or(model_name).to_string();
    let created = response["created"].as_u64().unwrap_or(0) as u32;

    // Parse choices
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

    // Parse usage
    let usage = Usage {
        prompt_tokens: response["usage"]["prompt_tokens"].as_u64().unwrap_or(0) as u32,
        completion_tokens: response["usage"]["completion_tokens"].as_u64().unwrap_or(0) as u32,
        total_tokens: response["usage"]["total_tokens"].as_u64().unwrap_or(0) as u32,
    };

    Ok(CompletionResponse {
        id,
        model,
        choices,
        usage,
        created,
    })
}
