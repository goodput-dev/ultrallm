//! AWS Bedrock provider implementation
//! Enterprise-scale foundation models on AWS

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// AWS Bedrock provider
pub struct BedrockProvider {
    client: Client,
    region: String,
    model_id: String,
    access_key_id: String,
    secret_access_key: String,
    session_token: Option<String>,
}

#[derive(Debug, Serialize)]
struct BedrockRequest {
    #[serde(flatten)]
    model_specific: Value,
}

#[derive(Debug, Deserialize)]
struct BedrockResponse {
    #[serde(flatten)]
    model_specific: Value,
}

impl BedrockProvider {
    pub fn new(
        region: String,
        model_id: String,
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
    ) -> Self {
        Self {
            client: Client::new(),
            region,
            model_id,
            access_key_id,
            secret_access_key,
            session_token,
        }
    }

    pub fn from_model_string(
        model: &str,
        region: String,
        access_key_id: String,
        secret_access_key: String,
        session_token: Option<String>,
    ) -> Result<Self> {
        let model_id = if model.starts_with("bedrock/") {
            model.strip_prefix("bedrock/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(
            region,
            model_id,
            access_key_id,
            secret_access_key,
            session_token,
        ))
    }

    fn get_base_url(&self) -> String {
        format!("https://bedrock-runtime.{}.amazonaws.com", self.region)
    }

    /// List of supported Bedrock models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Anthropic Claude models
            "anthropic.claude-3-5-sonnet-20241022-v2:0",
            "anthropic.claude-3-5-sonnet-20240620-v1:0",
            "anthropic.claude-3-5-haiku-20241022-v1:0",
            "anthropic.claude-3-opus-20240229-v1:0",
            "anthropic.claude-3-sonnet-20240229-v1:0",
            "anthropic.claude-3-haiku-20240307-v1:0",
            "anthropic.claude-v2:1",
            "anthropic.claude-v2",
            "anthropic.claude-instant-v1",
            // Amazon Titan models
            "amazon.titan-text-premier-v1:0",
            "amazon.titan-text-express-v1",
            "amazon.titan-text-lite-v1",
            "amazon.titan-embed-text-v1",
            "amazon.titan-embed-text-v2:0",
            "amazon.titan-embed-image-v1",
            "amazon.titan-image-generator-v1",
            "amazon.titan-image-generator-v2:0",
            // AI21 Labs Jurassic models
            "ai21.j2-ultra-v1",
            "ai21.j2-mid-v1",
            "ai21.jamba-instruct-v1:0",
            // Cohere Command models
            "cohere.command-text-v14",
            "cohere.command-light-text-v14",
            "cohere.command-r-v1:0",
            "cohere.command-r-plus-v1:0",
            "cohere.embed-english-v3",
            "cohere.embed-multilingual-v3",
            // Meta Llama models
            "meta.llama2-13b-chat-v1",
            "meta.llama2-70b-chat-v1",
            "meta.llama3-8b-instruct-v1:0",
            "meta.llama3-70b-instruct-v1:0",
            "meta.llama3-1-8b-instruct-v1:0",
            "meta.llama3-1-70b-instruct-v1:0",
            "meta.llama3-1-405b-instruct-v1:0",
            // Mistral models
            "mistral.mistral-7b-instruct-v0:2",
            "mistral.mixtral-8x7b-instruct-v0:1",
            "mistral.mistral-large-2402-v1:0",
            "mistral.mistral-large-2407-v1:0",
            "mistral.mistral-small-2402-v1:0",
            // Stability AI models
            "stability.stable-diffusion-xl-v1",
            "stability.sd3-large-v1:0",
            "stability.stable-image-ultra-v1:0",
            "stability.stable-image-core-v1:0",
        ]
    }

    fn prepare_anthropic_request(
        &self,
        messages: &Value,
        params: &HashMap<String, Value>,
    ) -> Result<Value> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        let mut anthropic_messages = Vec::new();
        let mut system_prompt = None;

        for msg in messages_array {
            let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("user");
            let content = msg.get("content").and_then(|c| c.as_str()).unwrap_or("");

            if role == "system" {
                system_prompt = Some(content);
            } else {
                anthropic_messages.push(json!({
                    "role": role,
                    "content": content
                }));
            }
        }

        let mut request = json!({
            "messages": anthropic_messages,
            "max_tokens": params.get("max_tokens").and_then(|v| v.as_u64()).unwrap_or(1000),
            "anthropic_version": "bedrock-2023-05-31"
        });

        if let Some(system) = system_prompt {
            request["system"] = json!(system);
        }

        if let Some(temp) = params.get("temperature").and_then(|v| v.as_f64()) {
            request["temperature"] = json!(temp);
        }

        if let Some(top_p) = params.get("top_p").and_then(|v| v.as_f64()) {
            request["top_p"] = json!(top_p);
        }

        Ok(request)
    }

    fn prepare_llama_request(
        &self,
        messages: &Value,
        params: &HashMap<String, Value>,
    ) -> Result<Value> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        // Convert messages to Llama prompt format
        let mut prompt = String::new();
        for msg in messages_array {
            let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("user");
            let content = msg.get("content").and_then(|c| c.as_str()).unwrap_or("");

            match role {
                "system" => prompt.push_str(&format!("<<SYS>>\n{}\n<</SYS>>\n\n", content)),
                "user" => prompt.push_str(&format!("[INST] {} [/INST] ", content)),
                "assistant" => prompt.push_str(&format!("{} ", content)),
                _ => {}
            }
        }

        Ok(json!({
            "prompt": prompt,
            "max_gen_len": params.get("max_tokens").and_then(|v| v.as_u64()).unwrap_or(1000),
            "temperature": params.get("temperature").and_then(|v| v.as_f64()).unwrap_or(0.7),
            "top_p": params.get("top_p").and_then(|v| v.as_f64()).unwrap_or(0.9)
        }))
    }

    fn prepare_titan_request(
        &self,
        messages: &Value,
        params: &HashMap<String, Value>,
    ) -> Result<Value> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        // Combine all messages into a single prompt for Titan
        let mut prompt = String::new();
        for msg in messages_array {
            let content = msg.get("content").and_then(|c| c.as_str()).unwrap_or("");
            prompt.push_str(content);
            prompt.push('\n');
        }

        Ok(json!({
            "inputText": prompt.trim(),
            "textGenerationConfig": {
                "maxTokenCount": params.get("max_tokens").and_then(|v| v.as_u64()).unwrap_or(1000),
                "temperature": params.get("temperature").and_then(|v| v.as_f64()).unwrap_or(0.7),
                "topP": params.get("top_p").and_then(|v| v.as_f64()).unwrap_or(0.9),
                "stopSequences": []
            }
        }))
    }

    fn convert_bedrock_to_openai_response(&self, response: Value) -> Value {
        // Handle different model response formats
        if self.model_id.contains("anthropic") {
            if let Some(content) = response
                .get("content")
                .and_then(|c| c.as_array())
                .and_then(|arr| arr.first())
                .and_then(|item| item.get("text"))
                .and_then(|t| t.as_str())
            {
                return json!({
                    "id": uuid::Uuid::new_v4().to_string(),
                    "object": "chat.completion",
                    "created": chrono::Utc::now().timestamp(),
                    "model": self.model_id,
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": content
                        },
                        "finish_reason": response.get("stop_reason").and_then(|r| r.as_str()).unwrap_or("stop")
                    }],
                    "usage": {
                        "prompt_tokens": response.get("usage").and_then(|u| u.get("input_tokens")).and_then(|t| t.as_u64()).unwrap_or(0),
                        "completion_tokens": response.get("usage").and_then(|u| u.get("output_tokens")).and_then(|t| t.as_u64()).unwrap_or(0),
                        "total_tokens": 0
                    }
                });
            }
        } else if self.model_id.contains("llama") {
            if let Some(generation) = response.get("generation").and_then(|g| g.as_str()) {
                return json!({
                    "id": uuid::Uuid::new_v4().to_string(),
                    "object": "chat.completion",
                    "created": chrono::Utc::now().timestamp(),
                    "model": self.model_id,
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": generation
                        },
                        "finish_reason": response.get("stop_reason").and_then(|r| r.as_str()).unwrap_or("stop")
                    }],
                    "usage": {
                        "prompt_tokens": response.get("prompt_token_count").and_then(|t| t.as_u64()).unwrap_or(0),
                        "completion_tokens": response.get("generation_token_count").and_then(|t| t.as_u64()).unwrap_or(0),
                        "total_tokens": 0
                    }
                });
            }
        } else if self.model_id.contains("titan") {
            if let Some(results) = response
                .get("results")
                .and_then(|r| r.as_array())
                .and_then(|arr| arr.first())
                .and_then(|item| item.get("outputText"))
                .and_then(|t| t.as_str())
            {
                return json!({
                    "id": uuid::Uuid::new_v4().to_string(),
                    "object": "chat.completion",
                    "created": chrono::Utc::now().timestamp(),
                    "model": self.model_id,
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": results
                        },
                        "finish_reason": "stop"
                    }],
                    "usage": {
                        "prompt_tokens": response.get("inputTextTokenCount").and_then(|t| t.as_u64()).unwrap_or(0),
                        "completion_tokens": 0,
                        "total_tokens": 0
                    }
                });
            }
        }

        // Fallback response
        json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": self.model_id,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": "No response generated"
                },
                "finish_reason": "error"
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0
            }
        })
    }

    async fn sign_request(&self, _url: &str, _payload: &str) -> Result<HashMap<String, String>> {
        // In a real implementation, this would use AWS Signature V4
        // For now, return basic headers
        let mut headers = HashMap::new();
        headers.insert("Content-Type".to_string(), "application/json".to_string());
        headers.insert(
            "Authorization".to_string(),
            format!("AWS4-HMAC-SHA256 Credential={}/...", self.access_key_id),
        );
        Ok(headers)
    }
}

#[async_trait]
impl ProviderTrait for BedrockProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let request_body = if self.model_id.contains("anthropic") {
            self.prepare_anthropic_request(&messages, &params)?
        } else if self.model_id.contains("llama") {
            self.prepare_llama_request(&messages, &params)?
        } else if self.model_id.contains("titan") {
            self.prepare_titan_request(&messages, &params)?
        } else {
            return Err(anyhow!("Unsupported Bedrock model: {}", self.model_id));
        };

        let url = format!("{}/model/{}/invoke", self.get_base_url(), self.model_id);
        let payload = serde_json::to_string(&request_body)?;
        let headers = self.sign_request(&url, &payload).await?;

        let mut request_builder = self.client.post(&url);
        for (key, value) in headers {
            request_builder = request_builder.header(&key, &value);
        }

        let response = request_builder
            .body(payload)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Bedrock: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Bedrock API error {}: {}", status, error_text));
        }

        let bedrock_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Bedrock response: {}", e))?;

        Ok(self.convert_bedrock_to_openai_response(bedrock_response))
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        if !self.model_id.contains("embed") {
            return Err(anyhow!(
                "Model {} does not support embeddings",
                self.model_id
            ));
        }

        let request_body = if let Some(text) = input.as_str() {
            json!({"inputText": text})
        } else {
            return Err(anyhow!("Input must be a string for Bedrock embeddings"));
        };

        let url = format!("{}/model/{}/invoke", self.get_base_url(), self.model_id);
        let payload = serde_json::to_string(&request_body)?;
        let headers = self.sign_request(&url, &payload).await?;

        let mut request_builder = self.client.post(&url);
        for (key, value) in headers {
            request_builder = request_builder.header(&key, &value);
        }

        let response = request_builder
            .body(payload)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Bedrock: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Bedrock API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Bedrock embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        // Return supported models as Bedrock doesn't have a simple list endpoint
        let models = Self::supported_models()
            .iter()
            .map(|&model| {
                json!({
                    "id": model,
                    "object": "model",
                    "created": 1677610602,
                    "owned_by": "amazon-bedrock",
                    "permission": [],
                    "root": model,
                    "parent": null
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
            "provider": "bedrock",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": false, // Streaming requires different API
            "supports_embeddings": self.supports_embeddings(),
            "supports_images": self.supports_images(),
            "region": self.region,
            "model_family": self.get_model_family()
        })
    }

    fn get_provider_name(&self) -> &str {
        "bedrock"
    }
}

impl BedrockProvider {
    fn get_max_tokens(&self) -> u32 {
        if self.model_id.contains("claude-3") {
            200000
        } else if self.model_id.contains("claude") {
            100000
        } else if self.model_id.contains("llama3-1-405b") {
            131072
        } else if self.model_id.contains("llama") {
            4096
        } else if self.model_id.contains("titan") {
            8000
        } else if self.model_id.contains("mistral-large") {
            32000
        } else {
            2048 // Default
        }
    }

    fn supports_embeddings(&self) -> bool {
        self.model_id.contains("embed")
    }

    fn supports_images(&self) -> bool {
        self.model_id.contains("image") || self.model_id.contains("stable-diffusion")
    }

    fn get_model_family(&self) -> &str {
        if self.model_id.contains("anthropic") {
            "anthropic"
        } else if self.model_id.contains("amazon") {
            "amazon"
        } else if self.model_id.contains("meta") {
            "meta"
        } else if self.model_id.contains("mistral") {
            "mistral"
        } else if self.model_id.contains("cohere") {
            "cohere"
        } else if self.model_id.contains("ai21") {
            "ai21"
        } else if self.model_id.contains("stability") {
            "stability"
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
        let provider = BedrockProvider::from_model_string(
            "bedrock/anthropic.claude-3-5-sonnet-20241022-v2:0",
            "us-east-1".to_string(),
            "access_key".to_string(),
            "secret_key".to_string(),
            None,
        )
        .unwrap();
        assert_eq!(
            provider.model_id,
            "anthropic.claude-3-5-sonnet-20241022-v2:0"
        );
        assert_eq!(provider.region, "us-east-1");
    }

    #[test]
    fn test_capabilities() {
        let provider = BedrockProvider::new(
            "us-east-1".to_string(),
            "amazon.titan-embed-text-v1".to_string(),
            "key".to_string(),
            "secret".to_string(),
            None,
        );
        assert!(provider.supports_embeddings());
        assert!(!provider.supports_images());
        assert_eq!(provider.get_model_family(), "amazon");

        let provider = BedrockProvider::new(
            "us-east-1".to_string(),
            "anthropic.claude-3-5-sonnet-20241022-v2:0".to_string(),
            "key".to_string(),
            "secret".to_string(),
            None,
        );
        assert_eq!(provider.get_max_tokens(), 200000);
        assert_eq!(provider.get_model_family(), "anthropic");
    }

    #[test]
    fn test_supported_models() {
        let models = BedrockProvider::supported_models();
        assert!(models.contains(&"anthropic.claude-3-5-sonnet-20241022-v2:0"));
        assert!(models.contains(&"amazon.titan-text-express-v1"));
        assert!(models.len() > 40);
    }
}
