//! Cohere provider implementation
//! Enterprise-grade models with advanced RAG and embedding capabilities

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

use crate::providers::ProviderTrait;

/// Cohere provider
pub struct CohereProvider {
    client: Client,
    api_key: String,
    model_id: String,
}

#[derive(Debug, Serialize)]
struct CohereChatRequest {
    model: String,
    message: String,
    chat_history: Option<Vec<CohereMessage>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    p: Option<f64>, // top_p
    #[serde(skip_serializing_if = "Option::is_none")]
    k: Option<u32>, // top_k
    #[serde(skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_results: Option<Vec<Value>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CohereMessage {
    role: String,
    message: String,
}

#[derive(Debug, Deserialize)]
struct CohereChatResponse {
    text: String,
    generation_id: Option<String>,
    citations: Option<Vec<Value>>,
    documents: Option<Vec<Value>>,
    is_search_required: Option<bool>,
    search_queries: Option<Vec<Value>>,
    search_results: Option<Vec<Value>>,
    finish_reason: Option<String>,
    tool_calls: Option<Vec<Value>>,
    chat_history: Option<Vec<CohereMessage>>,
    meta: Option<Value>,
}

#[derive(Debug, Serialize)]
struct CohereEmbedRequest {
    model: String,
    texts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    embedding_types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncate: Option<String>,
}

#[derive(Debug, Serialize)]
struct CohereRerankRequest {
    model: String,
    query: String,
    documents: Vec<CohereRerankDocument>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_n: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    return_documents: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_chunks_per_doc: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum CohereRerankDocument {
    Text(String),
    Object { text: String },
}

#[derive(Debug, Deserialize)]
struct CohereRerankResponse {
    id: Option<String>,
    results: Vec<CohereRerankResult>,
    meta: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct CohereRerankResult {
    index: usize,
    relevance_score: f64,
    document: Option<Value>,
}

impl CohereProvider {
    pub fn new(api_key: String, model_id: String) -> Self {
        Self {
            client: Client::new(),
            api_key,
            model_id,
        }
    }

    pub fn from_model_string(model: &str, api_key: String) -> Result<Self> {
        let model_id = if model.starts_with("cohere/") {
            model.strip_prefix("cohere/").unwrap().to_string()
        } else {
            model.to_string()
        };
        Ok(Self::new(api_key, model_id))
    }

    fn get_base_url(&self) -> &str {
        "https://api.cohere.ai/v1"
    }

    /// List of supported Cohere models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            // Chat models
            "command-r-plus",
            "command-r",
            "command",
            "command-nightly",
            "command-light",
            "command-light-nightly",
            // Embedding models
            "embed-english-v3.0",
            "embed-multilingual-v3.0",
            "embed-english-v2.0",
            "embed-english-light-v2.0",
            "embed-multilingual-v2.0",
            // Rerank models
            "rerank-english-v3.0",
            "rerank-multilingual-v3.0",
            "rerank-english-v2.0",
            "rerank-multilingual-v2.0",
            // Legacy models
            "large",
            "medium",
            "small",
        ]
    }

    fn convert_openai_to_cohere_messages(
        &self,
        messages: &Value,
    ) -> Result<(String, Option<Vec<CohereMessage>>)> {
        let messages_array = messages
            .as_array()
            .ok_or_else(|| anyhow!("Messages must be an array"))?;

        if messages_array.is_empty() {
            return Err(anyhow!("Messages array cannot be empty"));
        }

        let mut chat_history = Vec::new();
        let mut current_message = String::new();

        for (i, msg) in messages_array.iter().enumerate() {
            let role = msg
                .get("role")
                .and_then(|r| r.as_str())
                .ok_or_else(|| anyhow!("Message must have a role"))?;

            let content = msg
                .get("content")
                .and_then(|c| c.as_str())
                .ok_or_else(|| anyhow!("Message must have content"))?;

            if i == messages_array.len() - 1 {
                // Last message becomes the current message
                current_message = content.to_string();
            } else {
                // Convert OpenAI roles to Cohere roles
                let cohere_role = match role {
                    "system" => "SYSTEM",
                    "user" => "USER",
                    "assistant" => "CHATBOT",
                    _ => "USER", // Default fallback
                };

                chat_history.push(CohereMessage {
                    role: cohere_role.to_string(),
                    message: content.to_string(),
                });
            }
        }

        Ok((
            current_message,
            if chat_history.is_empty() {
                None
            } else {
                Some(chat_history)
            },
        ))
    }

    fn convert_cohere_to_openai_response(&self, response: CohereChatResponse) -> Value {
        json!({
            "id": response.generation_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            "object": "chat.completion",
            "created": chrono::Utc::now().timestamp(),
            "model": self.model_id,
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "content": response.text,
                    "tool_calls": response.tool_calls
                },
                "finish_reason": response.finish_reason.unwrap_or("stop".to_string())
            }],
            "usage": {
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0
            },
            "cohere_metadata": {
                "citations": response.citations,
                "documents": response.documents,
                "is_search_required": response.is_search_required,
                "search_queries": response.search_queries,
                "search_results": response.search_results
            }
        })
    }
}

#[async_trait]
impl ProviderTrait for CohereProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let (message, chat_history) = self.convert_openai_to_cohere_messages(&messages)?;

        let request = CohereChatRequest {
            model: self.model_id.clone(),
            message,
            chat_history,
            temperature: params.get("temperature").and_then(|v| v.as_f64()),
            max_tokens: params
                .get("max_tokens")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            p: params.get("top_p").and_then(|v| v.as_f64()),
            k: params
                .get("top_k")
                .and_then(|v| v.as_u64().map(|n| n as u32)),
            stream: params.get("stream").and_then(|v| v.as_bool()),
            tools: params.get("tools").and_then(|v| v.as_array().cloned()),
            tool_results: params
                .get("tool_results")
                .and_then(|v| v.as_array().cloned()),
        };

        let response = self
            .client
            .post(format!("{}/chat", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send request to Cohere: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Cohere API error {}: {}", status, error_text));
        }

        let cohere_response: CohereChatResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Cohere response: {}", e))?;

        Ok(self.convert_cohere_to_openai_response(cohere_response))
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        let texts = if let Some(text) = input.as_str() {
            vec![text.to_string()]
        } else if let Some(array) = input.as_array() {
            array
                .iter()
                .map(|v| v.as_str().unwrap_or("").to_string())
                .collect()
        } else {
            return Err(anyhow!("Input must be a string or array of strings"));
        };

        let embed_model = if self.model_id.starts_with("embed-") {
            self.model_id.clone()
        } else {
            "embed-english-v3.0".to_string() // Default embedding model
        };

        let request = CohereEmbedRequest {
            model: embed_model,
            texts,
            input_type: params
                .get("input_type")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            embedding_types: params
                .get("embedding_types")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                }),
            truncate: params
                .get("truncate")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        };

        let response = self
            .client
            .post(format!("{}/embed", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send embedding request to Cohere: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Cohere API error {}: {}", status, error_text));
        }

        let embedding_response: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Cohere embedding response: {}", e))?;

        Ok(embedding_response)
    }

    async fn rerank(
        &self,
        query: String,
        documents: Vec<Value>,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // Convert documents to Cohere format
        let cohere_docs: Vec<CohereRerankDocument> = documents
            .iter()
            .map(|doc| {
                if let Some(text) = doc.as_str() {
                    CohereRerankDocument::Text(text.to_string())
                } else if let Some(text) = doc.get("text").and_then(|v| v.as_str()) {
                    CohereRerankDocument::Object {
                        text: text.to_string(),
                    }
                } else {
                    // Fallback: serialize the whole document as text
                    CohereRerankDocument::Text(doc.to_string())
                }
            })
            .collect();

        // Determine the rerank model to use
        let rerank_model = if self.model_id.starts_with("rerank-") {
            self.model_id.clone()
        } else {
            "rerank-english-v3.0".to_string() // Default rerank model
        };

        let request = CohereRerankRequest {
            model: rerank_model,
            query,
            documents: cohere_docs,
            top_n: params
                .get("top_n")
                .and_then(|v| v.as_u64().map(|n| n as usize)),
            return_documents: params.get("return_documents").and_then(|v| v.as_bool()),
            max_chunks_per_doc: params
                .get("max_chunks_per_doc")
                .and_then(|v| v.as_u64().map(|n| n as usize)),
        };

        let response = self
            .client
            .post(format!("{}/rerank", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|e| anyhow!("Failed to send rerank request to Cohere: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Cohere API error {}: {}", status, error_text));
        }

        let rerank_response: CohereRerankResponse = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Cohere rerank response: {}", e))?;

        // Convert to OpenAI-compatible format
        let results: Vec<Value> = rerank_response
            .results
            .into_iter()
            .map(|r| {
                json!({
                    "index": r.index,
                    "relevance_score": r.relevance_score,
                    "document": r.document
                })
            })
            .collect();

        Ok(json!({
            "id": rerank_response.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
            "model": self.model_id,
            "results": results,
            "meta": rerank_response.meta
        }))
    }

    async fn list_models(&self) -> Result<Value> {
        let response = self
            .client
            .get(format!("{}/models", self.get_base_url()))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .send()
            .await
            .map_err(|e| anyhow!("Failed to list Cohere models: {}", e))?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            return Err(anyhow!("Cohere API error {}: {}", status, error_text));
        }

        let models: Value = response
            .json()
            .await
            .map_err(|e| anyhow!("Failed to parse Cohere models response: {}", e))?;

        Ok(models)
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": self.model_id,
            "provider": "cohere",
            "max_tokens": self.get_max_tokens(),
            "supports_streaming": true,
            "supports_tools": self.supports_tools(),
            "supports_rag": self.supports_rag(),
            "supports_citations": self.supports_citations(),
            "supports_search": self.supports_search()
        })
    }

    fn get_provider_name(&self) -> &str {
        "cohere"
    }
}

impl CohereProvider {
    fn get_max_tokens(&self) -> u32 {
        match self.model_id.as_str() {
            "command-r-plus" => 128000,
            "command-r" => 128000,
            "command" | "command-nightly" => 4096,
            "command-light" | "command-light-nightly" => 4096,
            _ => 2048, // Default for older models
        }
    }

    fn supports_tools(&self) -> bool {
        matches!(
            self.model_id.as_str(),
            "command-r-plus" | "command-r" | "command" | "command-nightly"
        )
    }

    fn supports_rag(&self) -> bool {
        matches!(self.model_id.as_str(), "command-r-plus" | "command-r")
    }

    fn supports_citations(&self) -> bool {
        matches!(self.model_id.as_str(), "command-r-plus" | "command-r")
    }

    fn supports_search(&self) -> bool {
        matches!(self.model_id.as_str(), "command-r-plus" | "command-r")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        let api_key = "test-key".to_string();

        let provider =
            CohereProvider::from_model_string("cohere/command-r-plus", api_key.clone()).unwrap();
        assert_eq!(provider.model_id, "command-r-plus");

        let provider = CohereProvider::from_model_string("embed-english-v3.0", api_key).unwrap();
        assert_eq!(provider.model_id, "embed-english-v3.0");
    }

    #[test]
    fn test_message_conversion() {
        let provider = CohereProvider::new("test".to_string(), "command-r".to_string());

        let messages = json!([
            {"role": "user", "content": "Hello"},
            {"role": "assistant", "content": "Hi there!"},
            {"role": "user", "content": "How are you?"}
        ]);

        let (message, history) = provider
            .convert_openai_to_cohere_messages(&messages)
            .unwrap();
        assert_eq!(message, "How are you?");
        assert!(history.is_some());
        assert_eq!(history.unwrap().len(), 2);
    }

    #[test]
    fn test_capabilities() {
        let provider = CohereProvider::new("test".to_string(), "command-r-plus".to_string());
        assert!(provider.supports_tools());
        assert!(provider.supports_rag());
        assert!(provider.supports_citations());
        assert_eq!(provider.get_max_tokens(), 128000);

        let provider = CohereProvider::new("test".to_string(), "command-light".to_string());
        assert!(!provider.supports_rag());
        assert!(!provider.supports_citations());
    }
}
