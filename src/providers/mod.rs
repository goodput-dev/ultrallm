//! Providers module for UltraLLM
#![allow(dead_code)]

use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;

pub mod ai21;
pub mod anthropic;
pub mod anyscale;
pub mod aws_sigv4;
pub mod azure_openai;
pub mod bedrock;
pub mod cloudflare;
pub mod cohere;
pub mod databricks;
pub mod deepinfra;
pub mod deepseek;
pub mod error;
pub mod fireworks;
pub mod groq;
pub mod helpers;
pub mod http_client;
pub mod huggingface;
pub mod mistral;
pub mod nvidia_nim;
pub mod ollama;
pub mod openai;
pub mod openai_compat_base;
pub mod openai_compatible;
pub mod openai_models;
pub mod openrouter;
pub mod oracle_oci;
pub mod perplexity;
pub mod registry;
pub mod replicate;
pub mod sagemaker;
pub mod salesforce;
pub mod snowflake;
pub mod together;
pub mod vertex_ai;
pub mod vllm;
pub mod voyage;
pub mod watsonx;
pub mod xai;
// New providers
pub mod aleph_alpha;
pub mod google_ai_studio;
pub mod qianfan;
pub mod writer;
pub mod zhipu;
// Multi-modal providers (image/audio)
pub mod deepgram;
pub mod elevenlabs;
pub mod fal_ai;
pub mod stability_ai;
// Subscription (OAuth sign-in) providers
pub mod chatgpt;
pub mod copilot;
pub mod supergrok;

// Re-export registry components for easier access
pub use registry::{
    ProviderConfig, ProviderFactoryTrait, ProviderRegistry, ProviderRequirements, Requirement,
};

/// An uploaded audio file for transcription or translation.
#[derive(Debug, Clone)]
pub struct AudioFile {
    pub bytes: Vec<u8>,
    pub filename: String,
    pub content_type: Option<String>,
}

/// A non-JSON (or passthrough) upstream answer: audio bytes, text/SRT/VTT
/// transcripts, or JSON kept as returned.
#[derive(Debug, Clone)]
pub struct RawResponse {
    pub content_type: String,
    pub body: Vec<u8>,
}

fn unsupported<T>(provider: &str, what: &str) -> Result<T> {
    Err(error::ProviderError::Unsupported(format!(
        "{what} is not supported by provider {provider}"
    ))
    .into())
}

/// Trait for all LLM providers
#[async_trait]
pub trait ProviderTrait: Send + Sync {
    /// `POST /images/generations`: `params` is the client's OpenAI request
    /// (its `model` is replaced by the deployment's model).
    async fn image_generation(&self, _params: HashMap<String, Value>) -> Result<Value> {
        unsupported(self.get_provider_name(), "image generation")
    }

    /// `POST /audio/speech`: returns the audio bytes and their content type.
    async fn audio_speech(&self, _params: HashMap<String, Value>) -> Result<RawResponse> {
        unsupported(self.get_provider_name(), "text-to-speech")
    }

    /// `POST /audio/transcriptions` (or `/audio/translations` when
    /// `translate`): the file plus the other multipart form fields.
    async fn audio_transcription(
        &self,
        _translate: bool,
        _file: AudioFile,
        _fields: Vec<(String, String)>,
    ) -> Result<RawResponse> {
        unsupported(self.get_provider_name(), "audio transcription")
    }

    /// Generate a chat completion
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value>;

    /// Generate a streaming chat completion (optional)
    /// Returns a reqwest::Response for SSE streaming
    /// Default implementation returns None (not supported)
    async fn chat_completion_stream(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        Ok(None)
    }

    /// Generate a legacy text completion (non-chat format)
    /// Default implementation converts to chat format and back
    async fn text_completion(
        &self,
        prompt: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // Convert prompt to chat format
        let prompt_str = match &prompt {
            Value::String(s) => s.clone(),
            Value::Array(arr) => arr
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => prompt.to_string(),
        };

        let messages = serde_json::json!([
            {"role": "user", "content": prompt_str}
        ]);

        // Call chat completion
        let chat_response = self.chat_completion(messages, params).await?;

        // Convert chat response to completion format
        let id = chat_response
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("cmpl-default")
            .to_string();
        let model = chat_response
            .get("model")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let created = chat_response
            .get("created")
            .and_then(|v| v.as_i64())
            .unwrap_or_else(|| chrono::Utc::now().timestamp());

        // Extract text from chat response choices
        let choices: Vec<Value> = chat_response
            .get("choices")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .map(|(idx, choice)| {
                        let text = choice
                            .get("message")
                            .and_then(|m| m.get("content"))
                            .and_then(|c| c.as_str())
                            .unwrap_or("");
                        let finish_reason = choice
                            .get("finish_reason")
                            .and_then(|f| f.as_str())
                            .unwrap_or("stop");
                        serde_json::json!({
                            "text": text,
                            "index": idx,
                            "logprobs": null,
                            "finish_reason": finish_reason
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let usage = chat_response
            .get("usage")
            .cloned()
            .unwrap_or(serde_json::json!({
                "prompt_tokens": 0,
                "completion_tokens": 0,
                "total_tokens": 0
            }));

        Ok(serde_json::json!({
            "id": id,
            "object": "text_completion",
            "created": created,
            "model": model,
            "choices": choices,
            "usage": usage
        }))
    }

    /// Generate embeddings
    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value>;

    /// Rerank documents based on relevance to a query
    /// Default implementation returns an error indicating reranking is not supported
    async fn rerank(
        &self,
        _query: String,
        _documents: Vec<Value>,
        _params: HashMap<String, Value>,
    ) -> Result<Value> {
        Err(anyhow::anyhow!(
            "Reranking is not supported by provider {}",
            self.get_provider_name()
        ))
    }

    /// List available models
    async fn list_models(&self) -> Result<Value>;

    /// Get model information
    fn get_model_info(&self) -> Value;

    /// Get provider name
    fn get_provider_name(&self) -> &str;

    /// Check if provider supports streaming
    fn supports_streaming(&self) -> bool {
        false
    }
}
