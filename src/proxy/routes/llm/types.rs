//! Request/response type definitions for LLM API endpoints

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::proxy::server::AppState;

/// Chat completion request (OpenAI format with extensions)
#[derive(Deserialize, ToSchema, Clone)]
pub struct ChatCompletionRequest {
    /// Model to use. If not specified, uses the default completion model from config.
    #[serde(default)]
    pub model: Option<String>,
    pub messages: Value,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u32>,
    pub top_p: Option<f64>,
    pub frequency_penalty: Option<f64>,
    pub presence_penalty: Option<f64>,
    pub stop: Option<Value>,
    pub stream: Option<bool>,
    pub tools: Option<Value>,
    pub tool_choice: Option<Value>,
    /// Custom metadata for routing and logging (UltraLLM extension)
    #[serde(default)]
    pub metadata: Option<HashMap<String, Value>>,
    /// Episode ID for feedback tracking (UltraLLM extension)
    pub episode_id: Option<Uuid>,
    /// User identifier for conditional routing (UltraLLM extension)
    pub user: Option<String>,
    /// Guardrails to run for this request, by `guardrail_name` (LiteLLM: a list of
    /// names, or an object keyed by name). Not forwarded upstream.
    #[serde(default)]
    pub guardrails: Option<Value>,
}

impl ChatCompletionRequest {
    /// Get the model to use, falling back to the default from config
    pub fn get_model(&self, state: &AppState) -> String {
        self.model.clone().unwrap_or_else(|| {
            state
                .config
                .general_settings
                .as_ref()
                .and_then(|s| s.completion_model.clone())
                .unwrap_or_else(|| "gpt-3.5-turbo".to_string())
        })
    }
}

/// Chat completion response (OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct ChatCompletionResponse {
    pub id: String,
    pub object: String,
    pub created: i64,
    pub model: String,
    pub choices: Vec<ChatChoice>,
    pub usage: Usage,
}

/// Chat choice
#[derive(Serialize, ToSchema)]
pub struct ChatChoice {
    pub index: i32,
    pub message: ChatMessage,
    pub finish_reason: Option<String>,
}

/// Chat message
#[derive(Serialize, ToSchema)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

/// Usage statistics
#[derive(Serialize, ToSchema)]
pub struct Usage {
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    pub total_tokens: i32,
}

/// Embedding request (OpenAI format)
#[derive(Deserialize, ToSchema, Clone)]
pub struct EmbeddingRequest {
    /// Model to use. If not specified, uses the default embedding model from config.
    #[serde(default)]
    pub model: Option<String>,
    pub input: Value,
    pub encoding_format: Option<String>,
    pub dimensions: Option<i32>,
}

impl EmbeddingRequest {
    /// Get the model to use, falling back to the default from config
    pub fn get_model(&self, state: &AppState) -> String {
        self.model.clone().unwrap_or_else(|| {
            state
                .config
                .general_settings
                .as_ref()
                .and_then(|s| s.embedding_model.clone())
                .unwrap_or_else(|| "text-embedding-ada-002".to_string())
        })
    }
}

/// Embedding response (OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct EmbeddingResponse {
    pub object: String,
    pub data: Vec<EmbeddingData>,
    pub model: String,
    pub usage: EmbeddingUsage,
}

/// Embedding data
#[derive(Serialize, ToSchema)]
pub struct EmbeddingData {
    pub object: String,
    pub embedding: Vec<f64>,
    pub index: i32,
}

/// Embedding usage
#[derive(Serialize, ToSchema)]
pub struct EmbeddingUsage {
    pub prompt_tokens: i32,
    pub total_tokens: i32,
}

/// Rerank request (Cohere/LiteLLM compatible)
#[derive(Deserialize, ToSchema, Clone)]
pub struct RerankRequest {
    /// Model to use for reranking. If not specified, uses the default rerank model.
    #[serde(default)]
    pub model: Option<String>,
    /// The query to rerank documents against
    pub query: String,
    /// List of documents to rerank (strings or objects with 'text' field)
    pub documents: Vec<Value>,
    /// Return top N results (optional, defaults to all)
    pub top_n: Option<usize>,
    /// Whether to return the document content in results
    pub return_documents: Option<bool>,
    /// Maximum chunks per document (for long documents)
    pub max_chunks_per_doc: Option<usize>,
}

impl RerankRequest {
    /// Get the model to use, falling back to the default from config
    pub fn get_model(&self, _state: &AppState) -> String {
        self.model
            .clone()
            .unwrap_or_else(|| "rerank-english-v3.0".to_string())
    }
}

/// Rerank response
#[derive(Serialize, ToSchema)]
pub struct RerankResponse {
    pub id: String,
    pub model: String,
    pub results: Vec<RerankResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

/// Individual rerank result
#[derive(Serialize, ToSchema)]
pub struct RerankResult {
    pub index: usize,
    pub relevance_score: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<Value>,
}

/// Text completion request (legacy OpenAI format)
#[derive(Deserialize, ToSchema, Clone)]
pub struct CompletionRequest {
    /// Model to use. If not specified, uses the default completion model from config.
    #[serde(default)]
    pub model: Option<String>,
    /// The prompt(s) to generate completions for (string or array of strings)
    pub prompt: Value,
    /// Maximum number of tokens to generate
    pub max_tokens: Option<u32>,
    /// Sampling temperature (0-2)
    pub temperature: Option<f64>,
    /// Top-p nucleus sampling
    pub top_p: Option<f64>,
    /// Number of completions to generate
    pub n: Option<u32>,
    /// Whether to stream partial results
    pub stream: Option<bool>,
    /// Include log probabilities on the logprobs most likely tokens
    pub logprobs: Option<u32>,
    /// Echo back the prompt in addition to the completion
    pub echo: Option<bool>,
    /// Stop sequences
    pub stop: Option<Value>,
    /// Presence penalty (-2.0 to 2.0)
    pub presence_penalty: Option<f64>,
    /// Frequency penalty (-2.0 to 2.0)
    pub frequency_penalty: Option<f64>,
    /// Generate best_of completions and return the best
    pub best_of: Option<u32>,
    /// The suffix that comes after a completion of inserted text
    pub suffix: Option<String>,
    /// A unique identifier representing your end-user
    pub user: Option<String>,
    /// Guardrails to run for this request, by name (LiteLLM). Not forwarded upstream.
    #[serde(default)]
    pub guardrails: Option<Value>,
    /// Request metadata; `metadata.guardrails` also selects guardrails.
    #[serde(default)]
    pub metadata: Option<Value>,
}

impl CompletionRequest {
    /// Get the model to use, falling back to the default from config
    pub fn get_model(&self, state: &AppState) -> String {
        self.model.clone().unwrap_or_else(|| {
            state
                .config
                .general_settings
                .as_ref()
                .and_then(|s| s.completion_model.clone())
                .unwrap_or_else(|| "gpt-3.5-turbo-instruct".to_string())
        })
    }
}

/// Text completion response (legacy OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct CompletionResponse {
    pub id: String,
    pub object: String,
    pub created: i64,
    pub model: String,
    pub choices: Vec<CompletionChoice>,
    pub usage: Usage,
}

/// Completion choice
#[derive(Serialize, ToSchema)]
pub struct CompletionChoice {
    pub text: String,
    pub index: u32,
    pub logprobs: Option<Value>,
    pub finish_reason: Option<String>,
}

/// Model information
#[derive(Serialize, ToSchema)]
pub struct ModelInfo {
    pub id: String,
    pub object: String,
    pub created: i64,
    pub owned_by: String,
}

/// List models response
#[derive(Serialize, ToSchema)]
pub struct ListModelsResponse {
    pub object: String,
    pub data: Vec<ModelInfo>,
}

// ============================================================================
// Moderation Types (OpenAI-compatible)
// ============================================================================

/// Moderation request (OpenAI format)
#[derive(Deserialize, ToSchema, Clone)]
pub struct ModerationRequest {
    /// The input text to classify (string or array of strings)
    pub input: Value,
    /// Model to use for moderation (optional, defaults to text-moderation-latest)
    pub model: Option<String>,
}

impl ModerationRequest {
    /// Get the model to use, falling back to the default from config
    pub fn get_model(&self, state: &AppState) -> String {
        self.model.clone().unwrap_or_else(|| {
            state
                .config
                .general_settings
                .as_ref()
                .and_then(|s| s.moderation_model.clone())
                .unwrap_or_else(|| "text-moderation-latest".to_string())
        })
    }
}

/// Moderation response (OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct ModerationResponse {
    /// Unique identifier for the moderation request
    pub id: String,
    /// Model used for moderation
    pub model: String,
    /// Array of moderation results for each input
    pub results: Vec<ModerationResult>,
}

/// Individual moderation result
#[derive(Serialize, ToSchema)]
pub struct ModerationResult {
    /// Whether any category was flagged
    pub flagged: bool,
    /// Boolean flags for each category
    pub categories: ModerationCategories,
    /// Confidence scores for each category (0.0 - 1.0)
    pub category_scores: ModerationCategoryScores,
}

/// Moderation category flags (OpenAI format)
#[derive(Serialize, ToSchema, Default)]
pub struct ModerationCategories {
    pub hate: bool,
    #[serde(rename = "hate/threatening")]
    pub hate_threatening: bool,
    pub harassment: bool,
    #[serde(rename = "harassment/threatening")]
    pub harassment_threatening: bool,
    #[serde(rename = "self-harm")]
    pub self_harm: bool,
    #[serde(rename = "self-harm/intent")]
    pub self_harm_intent: bool,
    #[serde(rename = "self-harm/instructions")]
    pub self_harm_instructions: bool,
    pub sexual: bool,
    #[serde(rename = "sexual/minors")]
    pub sexual_minors: bool,
    pub violence: bool,
    #[serde(rename = "violence/graphic")]
    pub violence_graphic: bool,
}

/// Moderation category scores (OpenAI format)
#[derive(Serialize, ToSchema, Default)]
pub struct ModerationCategoryScores {
    pub hate: f64,
    #[serde(rename = "hate/threatening")]
    pub hate_threatening: f64,
    pub harassment: f64,
    #[serde(rename = "harassment/threatening")]
    pub harassment_threatening: f64,
    #[serde(rename = "self-harm")]
    pub self_harm: f64,
    #[serde(rename = "self-harm/intent")]
    pub self_harm_intent: f64,
    #[serde(rename = "self-harm/instructions")]
    pub self_harm_instructions: f64,
    pub sexual: f64,
    #[serde(rename = "sexual/minors")]
    pub sexual_minors: f64,
    pub violence: f64,
    #[serde(rename = "violence/graphic")]
    pub violence_graphic: f64,
}
