//! Google Vertex AI provider implementation
//! Enterprise-grade AI with Gemini and other Google models

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// Vertex AI provider
pub struct VertexAIProvider {
    client: Client,
    project_id: String,
    location: String,
    model_id: String,
    access_token: String,
}

#[derive(Debug, Serialize)]
struct VertexAIRequest {
    instances: Vec<VertexAIInstance>,
    parameters: Option<VertexAIParameters>,
}

#[derive(Debug, Serialize)]
struct VertexAIInstance {
    messages: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<String>,
}

#[derive(Debug, Serialize)]
struct VertexAIParameters {
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_k: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    candidate_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_sequences: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct VertexAIResponse {
    predictions: Vec<VertexAIPrediction>,
    #[serde(default)]
    metadata: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct VertexAIPrediction {
    candidates: Vec<VertexAICandidate>,
    #[serde(default)]
    usage_metadata: Option<VertexAIUsage>,
}

#[derive(Debug, Deserialize)]
struct VertexAICandidate {
    content: VertexAIContent,
    #[serde(default)]
    finish_reason: Option<String>,
    #[serde(default)]
    safety_ratings: Option<Vec<Value>>,
}

#[derive(Debug, Deserialize)]
struct VertexAIContent {
    parts: Vec<VertexAIPart>,
    role: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VertexAIPart {
    text: Option<String>,
    #[serde(default)]
    function_call: Option<Value>,
    #[serde(default)]
    function_response: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct VertexAIUsage {
    prompt_token_count: Option<u32>,
    candidates_token_count: Option<u32>,
    total_token_count: Option<u32>,
}

impl VertexAIProvider {
    pub fn new(
        project_id: String,
        location: String,
        model_id: String,
        access_token: String,
    ) -> Self {
        Self {
            client: Client::new(),
            project_id,
            location,
            model_id,
            access_token,
        }
    }

    pub fn from_model_string(
        model: &str,
        project_id: String,
        location: String,
        access_token: String,
    ) -> Result<Self> {
        let model_id = if model.starts_with("vertex_ai/") {
            model.strip_prefix("vertex_ai/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(project_id, location, model_id, access_token))
    }

    fn get_base_url(&self) -> String {
        format!(
            "https://{}-aiplatform.googleapis.com/v1/projects/{}/locations/{}/publishers/google/models",
            self.location, self.project_id, self.location
        )
    }

    /// List of supported Vertex AI models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Gemini models
            "gemini-1.5-pro",
            "gemini-1.5-pro-preview",
            "gemini-1.5-flash",
            "gemini-1.5-flash-preview",
            "gemini-1.0-pro",
            "gemini-1.0-pro-vision",
            "gemini-pro",
            "gemini-pro-vision",
            // PaLM models
            "text-bison",
            "text-bison-32k",
            "text-unicorn",
            "chat-bison",
            "chat-bison-32k",
            "codechat-bison",
            "codechat-bison-32k",
            // Codey models
            "code-bison",
            "code-bison-32k",
            "code-gecko",
            // Embedding models
            "textembedding-gecko",
            "textembedding-gecko-multilingual",
            "textembedding-gecko-003",
            "text-embedding-004",
            "text-multilingual-embedding-002",
        ]
    }

    fn convert_openai_to_vertex_messages(&self, messages: &Value) -> Result<Vec<Value>> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        let mut vertex_messages = Vec::new();

        for msg in messages_array {
            let role = msg
                .get("role")
                .and_then(|r| r.as_str())
                .ok_or_else(|| anyhow!("Message must have a role"))?;

            let content = msg
                .get("content")
                .and_then(|c| c.as_str())
                .ok_or_else(|| anyhow!("Message must have content"))?;

            // Convert OpenAI roles to Vertex AI roles
            let vertex_role = match role {
                "system" => "user", // Vertex AI doesn't have system role, treat as user
                "user" => "user",
                "assistant" => "model",
                _ => "user", // Default fallback
            };

            vertex_messages.push(json!({
                "author": vertex_role,
                "content": content
            }));
        }

        Ok(vertex_messages)
    }

    fn convert_vertex_to_openai_response(&self, response: VertexAIResponse) -> Value {
        if let Some(prediction) = response.predictions.first() {
            if let Some(candidate) = prediction.candidates.first() {
                let content = candidate
                    .content
                    .parts
                    .first()
                    .and_then(|part| part.text.as_ref())
                    .cloned()
                    .unwrap_or_default();

                let usage = prediction.usage_metadata.as_ref();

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
                        "finish_reason": candidate.finish_reason.as_ref().unwrap_or(&"stop".to_string())
                    }],
                    "usage": {
                        "prompt_tokens": usage.and_then(|u| u.prompt_token_count).unwrap_or(0),
                        "completion_tokens": usage.and_then(|u| u.candidates_token_count).unwrap_or(0),
                        "total_tokens": usage.and_then(|u| u.total_token_count).unwrap_or(0)
                    },
                    "vertex_metadata": {
                        "safety_ratings": candidate.safety_ratings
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
}

#[async_trait]
impl ProviderTrait for VertexAIProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let vertex_messages = self.convert_openai_to_vertex_messages(&messages)?;

        let parameters = VertexAIParameters {
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            max_output_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            top_p: params.get("top_p").and_then(|v| v.as_f64()),
            top_k: params
                .get("top_k")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            candidate_count: Some(1),
            stop_sequences: params.get("stop").and_then(|v| v.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            }),
        };

        let request = VertexAIRequest {
            instances: vec![VertexAIInstance {
                messages: vertex_messages,
                context: None,
            }],
            parameters: Some(parameters),
        };

        let url = if self.model_id.starts_with("gemini") {
            format!("{}:generateContent", self.get_base_url())
        } else {
            format!("{}:predict", self.get_base_url())
        };

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.access_token))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Vertex AI: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Vertex AI API error {}: {}", status, error_text));
        }

        let vertex_response: VertexAIResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Vertex AI response: {}", e))?;

        Ok(self.convert_vertex_to_openai_response(vertex_response))
    }

    async fn embedding(&self, input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        let instances = if let Some(text) = input.as_str() {
            vec![json!({"content": text})]
        } else if let Some(array) = input.as_array() {
            array
                .iter()
                .map(|v| json!({"content": v.as_str().unwrap_or("")}))
                .collect()
        } else {
            return Err(anyhow!("Input must be a string or array of strings"));
        };

        let request = json!({
            "instances": instances
        });

        let embed_model = if self.model_id.contains("embedding") {
            self.model_id.clone()
        } else {
            "textembedding-gecko".to_string()
        };

        let url = format!("{}/{}:predict", self.get_base_url(), embed_model);

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.access_token))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Vertex AI: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Vertex AI API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Vertex AI embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn list_models(&self) -> Result<Value> {
        // Vertex AI model listing requires complex API calls, return supported models
        let models = Self::supported_models()
            .iter()
            .map(|&model| {
                json!({
                    "id": model,
                    "object": "model",
                    "created": 1677610602,
                    "owned_by": "google",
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
            "provider": "vertex_ai",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": false, // Streaming requires different API
            "supports_vision": self.supports_vision(),
            "supports_code": self.supports_code(),
            "supports_safety_settings": true,
            "location": self.location,
            "project_id": self.project_id
        })
    }

    fn get_provider_name(&self) -> &str {
        "vertex_ai"
    }
}

impl VertexAIProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "gemini-1.5-pro" | "gemini-1.5-pro-preview" => 8192,
            "gemini-1.5-flash" | "gemini-1.5-flash-preview" => 8192,
            "gemini-1.0-pro" | "gemini-pro" => 8192,
            "text-bison-32k" | "chat-bison-32k" | "codechat-bison-32k" | "code-bison-32k" => 32768,
            "text-bison" | "chat-bison" | "codechat-bison" | "code-bison" => 8192,
            "text-unicorn" => 1024,
            _ => 2048, // Default
        }
    }

    fn supports_vision(&self) -> bool {
        matches!(
            self.model_id.as_str(),
            "gemini-1.0-pro-vision" | "gemini-pro-vision"
        )
    }

    fn supports_code(&self) -> bool {
        self.model_id.contains("code") || self.model_id.contains("gemini")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let provider = VertexAIProvider::from_model_string(
            "vertex_ai/gemini-1.5-pro",
            "test-project".to_string(),
            "us-central1".to_string(),
            "test-token".to_string(),
        )
        .unwrap();
        assert_eq!(provider.model_id, "gemini-1.5-pro");
        assert_eq!(provider.project_id, "test-project");
        assert_eq!(provider.location, "us-central1");
    }

    #[test]
    fn test_capabilities() {
        let provider = VertexAIProvider::new(
            "test".to_string(),
            "us-central1".to_string(),
            "gemini-1.0-pro-vision".to_string(),
            "token".to_string(),
        );
        assert!(provider.supports_vision());
        assert!(provider.supports_code());

        let provider = VertexAIProvider::new(
            "test".to_string(),
            "us-central1".to_string(),
            "text-bison".to_string(),
            "token".to_string(),
        );
        assert!(!provider.supports_vision());
        assert!(!provider.supports_code());
    }

    #[test]
    fn test_supported_models() {
        let models = VertexAIProvider::supported_models();
        assert!(models.contains(&"gemini-1.5-pro"));
        assert!(models.contains(&"text-bison"));
        assert!(models.len() > 20);
    }
}
