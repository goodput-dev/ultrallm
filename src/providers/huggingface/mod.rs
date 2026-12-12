//! Hugging Face Inference API provider for UltraLLM

use crate::providers::openai_models::ChatCompletionRequest;
use crate::providers::ProviderTrait;
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Hugging Face Inference API provider
pub struct HuggingFaceProvider {
    client: Client,
    api_key: String,
    model_id: String,
    endpoint_url: Option<String>, // For custom endpoints
}

impl HuggingFaceProvider {
    /// Create a new Hugging Face provider
    pub fn new(api_key: String, model_id: String, endpoint_url: Option<String>) -> Self {
        let client = Client::new();

        Self {
            client,
            api_key,
            model_id,
            endpoint_url,
        }
    }

    /// Create from model string: huggingface/microsoft/DialoGPT-medium
    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("huggingface/") {
            model.strip_prefix("huggingface/").unwrap().to_string()
        } else {
            anyhow::bail!("Model string must start with 'huggingface/'");
        };

        Ok(Self::new(api_key, model_id, None))
    }

    /// Build the inference API endpoint URL
    fn build_endpoint_url(&self) -> String {
        if let Some(custom_url) = &self.endpoint_url {
            custom_url.clone()
        } else {
            format!(
                "https://api-inference.huggingface.co/models/{}",
                self.model_id
            )
        }
    }

    /// Convert OpenAI request to Hugging Face format
    fn convert_request_to_hf(&self, request: &ChatCompletionRequest) -> Result<Value> {
        // Check if this is a text generation model or a conversational model
        let is_conversational = self.is_conversational_model();

        if is_conversational {
            // Use conversational format
            let mut conversation = json!({
                "past_user_inputs": [],
                "generated_responses": []
            });

            let mut user_inputs = Vec::new();
            let mut generated_responses = Vec::new();

            // Process messages to extract conversation history
            for (i, message) in request.messages.iter().enumerate() {
                match message.role.as_str() {
                    "user" => {
                        if let Some(content) = &message.content {
                            user_inputs.push(content.clone());
                        }
                    }
                    "assistant" => {
                        if let Some(content) = &message.content {
                            generated_responses.push(content.clone());
                        }
                    }
                    "system" => {
                        // For system messages, prepend to the first user message
                        if i == 0 && !request.messages.is_empty() {
                            // Add system context to conversation
                            user_inputs.insert(
                                0,
                                format!("System: {}", message.content.as_deref().unwrap_or("")),
                            );
                        }
                    }
                    _ => {}
                }
            }

            // The last user message becomes the current text
            let text = user_inputs.pop().unwrap_or_default();

            conversation["past_user_inputs"] = json!(user_inputs);
            conversation["generated_responses"] = json!(generated_responses);
            conversation["text"] = json!(text);

            // Add generation parameters
            let mut parameters = json!({});
            if let Some(max_tokens) = request.max_tokens {
                parameters["max_length"] = json!(max_tokens);
            }
            if let Some(temperature) = request.temperature {
                parameters["temperature"] = json!(temperature);
            }
            if let Some(top_p) = request.top_p {
                parameters["top_p"] = json!(top_p);
            }

            if !parameters.is_null() && !parameters.as_object().unwrap().is_empty() {
                conversation["parameters"] = parameters;
            }

            Ok(conversation)
        } else {
            // Use text generation format
            let prompt = self.build_prompt_from_messages(&request.messages);

            let mut body = json!({
                "inputs": prompt
            });

            // Add generation parameters
            let mut parameters = json!({});
            if let Some(max_tokens) = request.max_tokens {
                parameters["max_new_tokens"] = json!(max_tokens);
            }
            if let Some(temperature) = request.temperature {
                parameters["temperature"] = json!(temperature);
            }
            if let Some(top_p) = request.top_p {
                parameters["top_p"] = json!(top_p);
            }
            if let Some(stop) = &request.stop {
                parameters["stop_sequences"] = json!(stop);
            }

            // Add common parameters
            parameters["return_full_text"] = json!(false);
            parameters["do_sample"] = json!(request.temperature.unwrap_or(0.0) > 0.0);

            body["parameters"] = parameters;

            Ok(body)
        }
    }

    /// Convert Hugging Face response to OpenAI format
    fn convert_response_from_hf(&self, response: Value, original_model: &str) -> Result<Value> {
        let is_conversational = self.is_conversational_model();

        let content = if is_conversational {
            // Conversational response format
            response
                .get("generated_text")
                .and_then(|text| text.as_str())
                .unwrap_or("")
        } else {
            // Text generation response format
            if let Some(generated_array) = response.as_array() {
                generated_array
                    .first()
                    .and_then(|item| item.get("generated_text"))
                    .and_then(|text| text.as_str())
                    .unwrap_or("")
            } else if let Some(generated_text) = response.get("generated_text") {
                generated_text.as_str().unwrap_or("")
            } else {
                ""
            }
        };

        Ok(json!({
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
                "prompt_tokens": 0, // HF doesn't provide token counts
                "completion_tokens": 0,
                "total_tokens": 0
            }
        }))
    }

    /// Build prompt from messages for text generation models
    fn build_prompt_from_messages(
        &self,
        messages: &[crate::providers::openai_models::ChatMessage],
    ) -> String {
        let mut prompt = String::new();

        for message in messages {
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

        // Add assistant prompt for completion
        prompt.push_str("Assistant:");

        prompt
    }

    /// Check if the model is a conversational model
    fn is_conversational_model(&self) -> bool {
        // Common conversational model patterns
        let conversational_patterns = [
            "dialo",
            "blender",
            "conversation",
            "chat",
            "convai",
            "persona",
            "empathetic",
            "wizard",
        ];

        let model_lower = self.model_id.to_lowercase();
        conversational_patterns
            .iter()
            .any(|pattern| model_lower.contains(pattern))
    }

    /// Make a chat completion request
    pub async fn chat_completion(&self, request: ChatCompletionRequest) -> Result<Value> {
        let original_model = request.model.clone();
        let hf_request = self.convert_request_to_hf(&request)?;
        let url = self.build_endpoint_url();

        tracing::debug!("Making Hugging Face request to: {}", url);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&hf_request)
            .send()
            .await
            .context("Failed to send request to Hugging Face")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Hugging Face response")?;

        if !status.is_success() {
            let error_message = format!("Hugging Face API error ({}): {}", status, response_text);
            anyhow::bail!(error_message);
        }

        let hf_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Hugging Face response as JSON")?;

        let openai_response = self.convert_response_from_hf(hf_response, &original_model)?;

        Ok(openai_response)
    }
}

#[async_trait]
impl ProviderTrait for HuggingFaceProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let model = params
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.model_id.clone());

        let request = ChatCompletionRequest {
            model,
            messages: serde_json::from_value(messages)?,
            temperature: params
                .get("temperature")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            top_p: params
                .get("top_p")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            n: params.get("n").and_then(|v| v.as_u64().map(|n| n as u32)),
            stream: Some(false),
            stop: params
                .get("stop")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            presence_penalty: params
                .get("presence_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            frequency_penalty: params
                .get("frequency_penalty")
                .and_then(|v| v.as_f64().map(|f| f as f32)),
            logit_bias: params
                .get("logit_bias")
                .and_then(|v| serde_json::from_value(v.clone()).ok()),
            user: params
                .get("user")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            tools: None,
            tool_choice: None,
            parallel_tool_calls: None,
            extra_params: params.clone(),
        };

        HuggingFaceProvider::chat_completion(self, request).await
    }

    async fn chat_completion_stream(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        // HuggingFace Inference API doesn't support streaming by default
        Ok(None)
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let input_text = if let Some(s) = input.as_str() {
            s.to_string()
        } else if let Some(arr) = input.as_array() {
            arr.first()
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        } else {
            return Err(anyhow::anyhow!("Invalid input format for embeddings"));
        };

        let url = format!(
            "https://api-inference.huggingface.co/pipeline/feature-extraction/{}",
            self.model_id
        );

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&json!({ "inputs": input_text }))
            .send()
            .await
            .context("Failed to send embeddings request to Hugging Face")?;

        let status = response.status();
        let response_bytes = response.bytes().await?;

        if !status.is_success() {
            let error_text = String::from_utf8_lossy(&response_bytes);
            return Err(anyhow::anyhow!(
                "Hugging Face embeddings request failed with status {}: {}",
                status,
                error_text
            ));
        }

        let embeddings: Value = serde_json::from_slice(&response_bytes)?;

        // Convert to OpenAI embeddings format
        Ok(json!({
            "object": "list",
            "data": [{
                "object": "embedding",
                "index": 0,
                "embedding": embeddings
            }],
            "model": self.model_id,
            "usage": {
                "prompt_tokens": 0,
                "total_tokens": 0
            }
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        // Return a static list of popular HuggingFace models
        Ok(json!({
            "object": "list",
            "data": [
                {"id": "huggingface/meta-llama/Llama-2-7b-chat-hf", "object": "model", "owned_by": "huggingface"},
                {"id": "huggingface/meta-llama/Llama-2-13b-chat-hf", "object": "model", "owned_by": "huggingface"},
                {"id": "huggingface/mistralai/Mistral-7B-Instruct-v0.2", "object": "model", "owned_by": "huggingface"},
                {"id": "huggingface/microsoft/DialoGPT-medium", "object": "model", "owned_by": "huggingface"},
                {"id": "huggingface/facebook/blenderbot-400M-distill", "object": "model", "owned_by": "huggingface"},
                {"id": "huggingface/sentence-transformers/all-MiniLM-L6-v2", "object": "model", "owned_by": "huggingface"}
            ]
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": "huggingface",
            "model_id": self.model_id,
            "supports_streaming": false,
            "supports_function_calling": false,
            "supports_vision": false
        })
    }

    fn get_provider_name(&self) -> &str {
        "huggingface"
    }

    fn supports_streaming(&self) -> bool {
        false
    }
}

/// Hugging Face Endpoints provider (for custom endpoints)
pub struct HuggingFaceEndpointsProvider {
    client: Client,
    api_key: String,
    endpoint_url: String,
}

impl HuggingFaceEndpointsProvider {
    /// Create a new Hugging Face Endpoints provider
    pub fn new(api_key: String, endpoint_url: String) -> Self {
        let client = Client::new();

        Self {
            client,
            api_key,
            endpoint_url,
        }
    }

    /// Create from model string: huggingface_endpoints/your-endpoint-name
    pub fn from_model_string(model: &str, api_key: String, endpoint_url: String) -> Result<Self> {
        if !model.starts_with("huggingface_endpoints/") {
            anyhow::bail!("Model string must start with 'huggingface_endpoints/'");
        }

        Ok(Self::new(api_key, endpoint_url))
    }

    /// Make a chat completion request to the custom endpoint
    pub async fn chat_completion(&self, request: ChatCompletionRequest) -> Result<Value> {
        let original_model = request.model.clone();

        // Convert to text generation format (most common for custom endpoints)
        let prompt = self.build_prompt_from_messages(&request.messages);

        let mut body = json!({
            "inputs": prompt
        });

        // Add generation parameters
        let mut parameters = json!({});
        if let Some(max_tokens) = request.max_tokens {
            parameters["max_new_tokens"] = json!(max_tokens);
        }
        if let Some(temperature) = request.temperature {
            parameters["temperature"] = json!(temperature);
        }
        if let Some(top_p) = request.top_p {
            parameters["top_p"] = json!(top_p);
        }

        parameters["return_full_text"] = json!(false);
        body["parameters"] = parameters;

        tracing::debug!(
            "Making Hugging Face Endpoints request to: {}",
            self.endpoint_url
        );

        let response = self
            .client
            .post(&self.endpoint_url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await
            .context("Failed to send request to Hugging Face Endpoints")?;

        let status = response.status();
        let response_text = response
            .text()
            .await
            .context("Failed to read Hugging Face Endpoints response")?;

        if !status.is_success() {
            let error_message = format!(
                "Hugging Face Endpoints API error ({}): {}",
                status, response_text
            );
            anyhow::bail!(error_message);
        }

        let hf_response: Value = serde_json::from_str(&response_text)
            .context("Failed to parse Hugging Face Endpoints response as JSON")?;

        // Convert response
        let content = if let Some(generated_array) = hf_response.as_array() {
            generated_array
                .first()
                .and_then(|item| item.get("generated_text"))
                .and_then(|text| text.as_str())
                .unwrap_or("")
        } else if let Some(generated_text) = hf_response.get("generated_text") {
            generated_text.as_str().unwrap_or("")
        } else {
            ""
        };

        Ok(json!({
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
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0
            }
        }))
    }

    /// Build prompt from messages
    fn build_prompt_from_messages(
        &self,
        messages: &[crate::providers::openai_models::ChatMessage],
    ) -> String {
        let mut prompt = String::new();

        for message in messages {
            match message.role.as_str() {
                "system" => {
                    prompt.push_str(&format!(
                        "System: {}\n\n",
                        message.content.as_deref().unwrap_or("")
                    ));
                }
                "user" => {
                    prompt.push_str(&format!(
                        "Human: {}\n\n",
                        message.content.as_deref().unwrap_or("")
                    ));
                }
                "assistant" => {
                    prompt.push_str(&format!(
                        "Assistant: {}\n\n",
                        message.content.as_deref().unwrap_or("")
                    ));
                }
                _ => {
                    prompt.push_str(&format!(
                        "{}: {}\n\n",
                        message.role,
                        message.content.as_deref().unwrap_or("")
                    ));
                }
            }
        }

        prompt.push_str("Assistant:");
        prompt
    }
}
