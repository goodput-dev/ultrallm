//! Generic base for OpenAI-compatible providers
//!
//! Many LLM providers expose an OpenAI-compatible API with identical request/response
//! formats and only differ in base URL, auth, and model names. This module provides
//! a single `ProviderTrait` implementation that covers all of them.
//!
//! To add a new OpenAI-compatible provider, implement [`OpenAICompatibleConfig`] and
//! create a type alias or thin wrapper.

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};
use std::collections::HashMap;

use super::error::ProviderError;
use super::helpers::{
    bearer, join_url, normalize_rerank_response, openai_audio_form, openai_chat_body,
    openai_embedding_body, openai_model_body, rerank_body, send_checked, send_json, send_raw,
    RequestOptions,
};
use super::http_client;
use super::openai_models::OpenAIResponse;
use super::registry::ProviderConfig;
use super::{AudioFile, ProviderTrait, RawResponse};

/// Configuration trait for OpenAI-compatible providers.
///
/// Implement this trait to define a new provider. The base handles all HTTP
/// communication, parameter extraction, error handling, and streaming.
pub trait OpenAICompatibleConfig: Send + Sync {
    /// Provider name (e.g., "groq", "deepseek")
    fn provider_name(&self) -> &str;

    /// Base URL for the API (e.g., "https://api.groq.com/openai/v1")
    fn base_url(&self) -> &str;

    /// Model prefixes to strip (e.g., &["groq/"])
    fn prefixes(&self) -> &[&str];

    /// Whether streaming is supported
    fn supports_streaming(&self) -> bool {
        true
    }

    /// Whether embeddings are supported
    fn supports_embeddings(&self) -> bool {
        false
    }

    /// Whether tool/function calling is supported
    fn supports_tools(&self) -> bool {
        true
    }

    /// Get max tokens for a specific model ID
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        8192
    }

    /// List of known/supported model identifiers
    fn supported_models(&self) -> Vec<&'static str> {
        vec![]
    }

    /// Additional model info fields for `get_model_info()`
    fn extra_model_info(&self, _model_id: &str) -> Option<Value> {
        None
    }

    /// Whether `POST {base}/rerank` (Cohere-style body) is supported.
    fn supports_rerank(&self) -> bool {
        false
    }

    /// Rerank request field for the result count (`top_n`; Voyage: `top_k`).
    fn rerank_top_field(&self) -> &str {
        "top_n"
    }

    /// The embeddings request body (default: OpenAI's).
    fn embedding_body(&self, model: &str, input: Value, params: &HashMap<String, Value>) -> Value {
        openai_embedding_body(model, input, params)
    }
}

/// Generic OpenAI-compatible provider.
///
/// Holds the HTTP client, API key, model ID, base URL, per-deployment request
/// options and a config that defines provider-specific behavior (default URL,
/// name, capabilities).
pub struct GenericOpenAIProvider<C: OpenAICompatibleConfig> {
    client: &'static Client,
    api_key: String,
    model_id: String,
    base_url: String,
    opts: RequestOptions,
    config: C,
}

impl<C: OpenAICompatibleConfig> GenericOpenAIProvider<C> {
    /// Create a new provider instance at the config's default base URL.
    pub fn new(api_key: String, model_id: String, config: C) -> Self {
        Self {
            client: http_client::get_client(),
            api_key,
            model_id,
            base_url: config.base_url().to_string(),
            opts: RequestOptions::default(),
            config,
        }
    }

    /// Create a provider by parsing a model string and stripping known prefixes.
    pub fn from_model_string(model: &str, api_key: String, config: C) -> Result<Self> {
        let model_id = super::helpers::parse_model_id(model, config.prefixes());
        Ok(Self::new(api_key, model_id, config))
    }

    /// Create a provider for a deployment: the model with this provider's
    /// prefix stripped, the deployment's `api_base` (else the provider's
    /// default), key, timeouts and extra headers.
    pub fn from_provider_config(
        cfg: &ProviderConfig,
        config: C,
        require_key: bool,
    ) -> Result<Self> {
        let api_key = if require_key {
            cfg.require_api_key(config.provider_name())?
        } else {
            cfg.api_key.clone().unwrap_or_default()
        };
        let model_id = super::helpers::parse_model_id(&cfg.model, config.prefixes());
        let base_url = cfg
            .api_base
            .clone()
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| config.base_url().to_string())
            .trim_end_matches('/')
            .to_string();
        let mut opts = RequestOptions::from_config(cfg);
        if let Some(org) = &cfg.organization {
            opts = opts.with_header("OpenAI-Organization", org.clone());
        }
        Ok(Self {
            client: http_client::get_client(),
            api_key,
            model_id,
            base_url,
            opts,
            config,
        })
    }

    /// The model sent upstream.
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    /// The base URL requests go to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn url(&self, path: &str) -> String {
        join_url(&self.base_url, path)
    }

    fn post(&self, path: &str, body: &Value) -> reqwest::RequestBuilder {
        bearer(self.client.post(self.url(path)), &self.api_key).json(body)
    }
}

#[async_trait]
impl<C: OpenAICompatibleConfig + 'static> ProviderTrait for GenericOpenAIProvider<C> {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        // The deployment decides the upstream model; a `model` in params is
        // the client-facing model group name and is never sent.
        let request = openai_chat_body(&self.model_id, messages, &params, false);
        let raw = send_json(
            self.post("chat/completions", &request),
            &self.opts,
            self.config.provider_name(),
        )
        .await?;

        // Parse through OpenAIResponse to validate structure, then re-serialize
        let _parsed: OpenAIResponse = serde_json::from_value(raw.clone()).map_err(|e| {
            anyhow::anyhow!(
                "Failed to parse {} response: {}",
                self.config.provider_name(),
                e
            )
        })?;

        Ok(raw)
    }

    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        if !self.config.supports_streaming() {
            return Ok(None);
        }
        let request = openai_chat_body(&self.model_id, messages, &params, true);
        send_checked(
            self.post("chat/completions", &request),
            &self.opts,
            self.config.provider_name(),
            true,
        )
        .await
        .map(Some)
    }

    async fn embedding(&self, input: Value, params: HashMap<String, Value>) -> Result<Value> {
        if !self.config.supports_embeddings() {
            return Err(ProviderError::Unsupported(format!(
                "{} does not support embeddings",
                self.config.provider_name()
            ))
            .into());
        }
        let body = self.config.embedding_body(&self.model_id, input, &params);
        send_json(
            self.post("embeddings", &body),
            &self.opts,
            self.config.provider_name(),
        )
        .await
    }

    async fn rerank(
        &self,
        query: String,
        documents: Vec<Value>,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        if !self.config.supports_rerank() {
            return Err(ProviderError::Unsupported(format!(
                "{} does not support rerank",
                self.config.provider_name()
            ))
            .into());
        }
        let body = rerank_body(
            &self.model_id,
            &query,
            &documents,
            &params,
            self.config.rerank_top_field(),
        );
        let resp = send_json(
            self.post("rerank", &body),
            &self.opts,
            self.config.provider_name(),
        )
        .await?;
        Ok(normalize_rerank_response(
            &resp,
            &documents,
            &params,
            &self.model_id,
        ))
    }

    async fn image_generation(&self, params: HashMap<String, Value>) -> Result<Value> {
        let body = openai_model_body(&self.model_id, &params);
        send_json(
            self.post("images/generations", &body),
            &self.opts,
            self.config.provider_name(),
        )
        .await
    }

    async fn audio_speech(&self, params: HashMap<String, Value>) -> Result<RawResponse> {
        let body = openai_model_body(&self.model_id, &params);
        send_raw(
            self.post("audio/speech", &body),
            &self.opts,
            self.config.provider_name(),
        )
        .await
    }

    async fn audio_transcription(
        &self,
        translate: bool,
        file: AudioFile,
        fields: Vec<(String, String)>,
    ) -> Result<RawResponse> {
        let op = if translate {
            "audio/translations"
        } else {
            "audio/transcriptions"
        };
        let form = openai_audio_form(&self.model_id, file, fields)?;
        send_raw(
            bearer(self.client.post(self.url(op)), &self.api_key).multipart(form),
            &self.opts,
            self.config.provider_name(),
        )
        .await
    }

    async fn list_models(&self) -> Result<Value> {
        let builder = bearer(self.client.get(self.url("models")), &self.api_key);
        send_json(builder, &self.opts, self.config.provider_name()).await
    }

    fn get_model_info(&self) -> Value {
        let mut info = json!({
            "id": self.model_id,
            "provider": self.config.provider_name(),
            "max_tokens": self.config.get_max_tokens(&self.model_id),
            "supports_streaming": self.config.supports_streaming(),
            "supports_tools": self.config.supports_tools(),
            "supports_system_messages": true,
        });

        if let Some(extra) = self.config.extra_model_info(&self.model_id) {
            if let (Some(base_map), Some(extra_map)) = (info.as_object_mut(), extra.as_object()) {
                for (k, v) in extra_map {
                    base_map.insert(k.clone(), v.clone());
                }
            }
        }

        info
    }

    fn get_provider_name(&self) -> &str {
        self.config.provider_name()
    }

    fn supports_streaming(&self) -> bool {
        self.config.supports_streaming()
    }
}

// ============================================================================
// Concrete provider configs — each is a zero-size struct with trait impl
// ============================================================================

/// Groq: Fast inference with OpenAI-compatible API
pub struct GroqConfig;
impl OpenAICompatibleConfig for GroqConfig {
    fn provider_name(&self) -> &str {
        "groq"
    }
    fn base_url(&self) -> &str {
        "https://api.groq.com/openai/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["groq/"]
    }
    fn get_max_tokens(&self, model_id: &str) -> u32 {
        match model_id {
            m if m.starts_with("llama-3.1") => 131072,
            m if m.starts_with("llama-3.2-90b") | m.starts_with("llama-3.2-11b") => 131072,
            "mixtral-8x7b-32768" => 32768,
            _ => 8192,
        }
    }
    fn supported_models(&self) -> Vec<&'static str> {
        vec![
            "llama-3.1-405b-reasoning",
            "llama-3.1-70b-versatile",
            "llama-3.1-8b-instant",
            "llama-3.2-90b-text-preview",
            "llama-3.2-11b-text-preview",
            "llama-3.2-3b-preview",
            "llama-3.2-1b-preview",
            "llama3-groq-70b-8192-tool-use-preview",
            "llama3-groq-8b-8192-tool-use-preview",
            "mixtral-8x7b-32768",
            "gemma-7b-it",
            "gemma2-9b-it",
        ]
    }
}

/// Deepseek: Reasoning and coding models
pub struct DeepseekConfig;
impl OpenAICompatibleConfig for DeepseekConfig {
    fn provider_name(&self) -> &str {
        "deepseek"
    }
    fn base_url(&self) -> &str {
        "https://api.deepseek.com/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["deepseek/"]
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        128000
    }
    fn supported_models(&self) -> Vec<&'static str> {
        vec!["deepseek-chat", "deepseek-coder", "deepseek-reasoner"]
    }
}

/// xAI: Grok models
pub struct XaiConfig;
impl OpenAICompatibleConfig for XaiConfig {
    fn provider_name(&self) -> &str {
        "xai"
    }
    fn base_url(&self) -> &str {
        "https://api.x.ai/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["xai/"]
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        128000
    }
    fn supported_models(&self) -> Vec<&'static str> {
        vec!["grok-2", "grok-2-vision", "grok-2-mini", "grok-beta"]
    }
    fn extra_model_info(&self, model_id: &str) -> Option<Value> {
        Some(json!({
            "supports_vision": model_id.contains("vision"),
        }))
    }
}

/// DeepInfra: Open-source model hosting
pub struct DeepInfraConfig;
impl OpenAICompatibleConfig for DeepInfraConfig {
    fn provider_name(&self) -> &str {
        "deepinfra"
    }
    fn base_url(&self) -> &str {
        "https://api.deepinfra.com/v1/openai"
    }
    fn prefixes(&self) -> &[&str] {
        &["deepinfra/"]
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        128000
    }
    fn supported_models(&self) -> Vec<&'static str> {
        vec![
            "meta-llama/Meta-Llama-3.1-405B-Instruct",
            "meta-llama/Meta-Llama-3.1-70B-Instruct",
            "meta-llama/Meta-Llama-3.1-8B-Instruct",
            "mistralai/Mixtral-8x7B-Instruct-v0.1",
            "mistralai/Mistral-7B-Instruct-v0.3",
        ]
    }
}

/// Fireworks AI: Fast inference platform
pub struct FireworksConfig;
impl OpenAICompatibleConfig for FireworksConfig {
    fn provider_name(&self) -> &str {
        "fireworks_ai"
    }
    fn base_url(&self) -> &str {
        "https://api.fireworks.ai/inference/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["fireworks_ai/", "fireworks/"]
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn get_max_tokens(&self, model_id: &str) -> u32 {
        match model_id {
            m if m.contains("llama-v3p1") => 131072,
            m if m.contains("llama-v3") => 8192,
            m if m.contains("mixtral") => 32768,
            m if m.contains("qwen") => 32768,
            _ => 8192,
        }
    }
    fn supported_models(&self) -> Vec<&'static str> {
        vec![
            "accounts/fireworks/models/llama-v3p1-405b-instruct",
            "accounts/fireworks/models/llama-v3p1-70b-instruct",
            "accounts/fireworks/models/llama-v3p1-8b-instruct",
            "accounts/fireworks/models/mixtral-8x7b-instruct",
            "accounts/fireworks/models/firefunction-v2",
        ]
    }
}

/// Perplexity: Search-augmented LLM
pub struct PerplexityConfig;
impl OpenAICompatibleConfig for PerplexityConfig {
    fn provider_name(&self) -> &str {
        "perplexity"
    }
    fn base_url(&self) -> &str {
        "https://api.perplexity.ai"
    }
    fn prefixes(&self) -> &[&str] {
        &["perplexity/"]
    }
    fn supports_tools(&self) -> bool {
        false
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        128000
    }
    fn supported_models(&self) -> Vec<&'static str> {
        vec![
            "llama-3.1-sonar-small-128k-online",
            "llama-3.1-sonar-large-128k-online",
            "llama-3.1-sonar-huge-128k-online",
            "llama-3.1-sonar-small-128k-chat",
            "llama-3.1-sonar-large-128k-chat",
        ]
    }
}

/// Mistral AI: European LLM provider
pub struct MistralConfig;
impl OpenAICompatibleConfig for MistralConfig {
    fn provider_name(&self) -> &str {
        "mistral"
    }
    fn base_url(&self) -> &str {
        "https://api.mistral.ai/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["mistral/"]
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn get_max_tokens(&self, model_id: &str) -> u32 {
        match model_id {
            m if m.contains("large") => 128000,
            m if m.contains("medium") => 32768,
            m if m.contains("codestral") => 32768,
            _ => 32768,
        }
    }
    fn supported_models(&self) -> Vec<&'static str> {
        vec![
            "mistral-large-latest",
            "mistral-medium-latest",
            "mistral-small-latest",
            "open-mistral-7b",
            "open-mixtral-8x7b",
            "open-mixtral-8x22b",
            "codestral-latest",
            "mistral-embed",
        ]
    }
}

/// OpenRouter: Multi-provider router
pub struct OpenRouterConfig;
impl OpenAICompatibleConfig for OpenRouterConfig {
    fn provider_name(&self) -> &str {
        "openrouter"
    }
    fn base_url(&self) -> &str {
        "https://openrouter.ai/api/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["openrouter/"]
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        128000
    }
}

/// vLLM: Self-hosted inference server
pub struct VllmConfig;
impl OpenAICompatibleConfig for VllmConfig {
    fn provider_name(&self) -> &str {
        "vllm"
    }
    fn base_url(&self) -> &str {
        "http://localhost:8000/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["hosted_vllm/", "vllm/"]
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        128000
    }
}

/// Together AI: open models, OpenAI-compatible API
pub struct TogetherConfig;
impl OpenAICompatibleConfig for TogetherConfig {
    fn provider_name(&self) -> &str {
        "together_ai"
    }
    fn base_url(&self) -> &str {
        "https://api.together.xyz/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["together_ai/", "together/"]
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn supports_rerank(&self) -> bool {
        true
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        128000
    }
}

/// Jina AI: OpenAI-style `/v1/embeddings` and Cohere-style `/v1/rerank`
/// (<https://api.jina.ai/redoc>).
pub struct JinaConfig;
impl OpenAICompatibleConfig for JinaConfig {
    fn provider_name(&self) -> &str {
        "jina"
    }
    fn base_url(&self) -> &str {
        "https://api.jina.ai/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["jina_ai/", "jina/"]
    }
    fn supports_streaming(&self) -> bool {
        false
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn supports_rerank(&self) -> bool {
        true
    }
}

/// Voyage AI: `/v1/embeddings` (`input_type`, `output_dimension`) and
/// `/v1/rerank` (`top_k`) (<https://docs.voyageai.com/reference>).
pub struct VoyageConfig;
impl OpenAICompatibleConfig for VoyageConfig {
    fn provider_name(&self) -> &str {
        "voyage"
    }
    fn base_url(&self) -> &str {
        "https://api.voyageai.com/v1"
    }
    fn prefixes(&self) -> &[&str] {
        &["voyage/"]
    }
    fn supports_streaming(&self) -> bool {
        false
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn supports_rerank(&self) -> bool {
        true
    }
    fn rerank_top_field(&self) -> &str {
        "top_k"
    }
    fn embedding_body(&self, model: &str, input: Value, params: &HashMap<String, Value>) -> Value {
        let mut body = openai_embedding_body(model, input, params);
        if let Some(obj) = body.as_object_mut() {
            if let Some(d) = obj.remove("dimensions") {
                obj.insert("output_dimension".into(), d);
            }
            // Voyage accepts only `base64` (or no) encoding_format.
            if obj.get("encoding_format").and_then(Value::as_str) == Some("float") {
                obj.remove("encoding_format");
            }
        }
        body
    }
}

/// Google AI Studio (Gemini API) through its documented OpenAI-compatible
/// endpoint (<https://ai.google.dev/gemini-api/docs/openai>): chat,
/// streaming, tools and embeddings with `Authorization: Bearer <GEMINI_API_KEY>`.
pub struct GeminiConfig;
impl OpenAICompatibleConfig for GeminiConfig {
    fn provider_name(&self) -> &str {
        "google_ai_studio"
    }
    fn base_url(&self) -> &str {
        "https://generativelanguage.googleapis.com/v1beta/openai"
    }
    fn prefixes(&self) -> &[&str] {
        &["gemini/", "google_ai_studio/"]
    }
    fn supports_embeddings(&self) -> bool {
        true
    }
    fn get_max_tokens(&self, _model_id: &str) -> u32 {
        1_048_576
    }
}

/// A Gemini `api_base` written LiteLLM's way (`https://generativelanguage.googleapis.com`)
/// or as the OpenAI-compatible base; returns the OpenAI-compatible base.
pub fn gemini_openai_base(api_base: &str) -> String {
    let base = api_base.trim_end_matches('/');
    if base.ends_with("/openai") {
        base.to_string()
    } else if base.ends_with("/v1beta") {
        format!("{base}/openai")
    } else {
        format!("{base}/v1beta/openai")
    }
}

// ============================================================================
// Type aliases for convenient usage
// ============================================================================

pub type GroqProvider = GenericOpenAIProvider<GroqConfig>;
pub type DeepseekProvider = GenericOpenAIProvider<DeepseekConfig>;
pub type XaiProvider = GenericOpenAIProvider<XaiConfig>;
pub type DeepInfraProvider = GenericOpenAIProvider<DeepInfraConfig>;
pub type FireworksProvider = GenericOpenAIProvider<FireworksConfig>;
pub type PerplexityProvider = GenericOpenAIProvider<PerplexityConfig>;
pub type MistralProvider = GenericOpenAIProvider<MistralConfig>;
pub type OpenRouterProvider = GenericOpenAIProvider<OpenRouterConfig>;
pub type VllmProvider = GenericOpenAIProvider<VllmConfig>;
pub type TogetherAIProvider = GenericOpenAIProvider<TogetherConfig>;
pub type JinaProvider = GenericOpenAIProvider<JinaConfig>;
pub type VoyageAIProvider = GenericOpenAIProvider<VoyageConfig>;
pub type GeminiProvider = GenericOpenAIProvider<GeminiConfig>;

// ============================================================================
// Convenience constructors for each provider type alias
// ============================================================================

impl GroqProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, GroqConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, GroqConfig)
    }
}

impl DeepseekProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, DeepseekConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, DeepseekConfig)
    }
}

impl XaiProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, XaiConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, XaiConfig)
    }
}

impl DeepInfraProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, DeepInfraConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, DeepInfraConfig)
    }
}

impl FireworksProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, FireworksConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, FireworksConfig)
    }
}

impl PerplexityProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, PerplexityConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, PerplexityConfig)
    }
}

impl MistralProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, MistralConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, MistralConfig)
    }
}

impl OpenRouterProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, OpenRouterConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, OpenRouterConfig)
    }
}

impl VllmProvider {
    pub fn create(api_key: String, model_id: String) -> Self {
        Self::new(api_key, model_id, VllmConfig)
    }
    pub fn create_from_model_string(model: &str, api_key: String) -> Result<Self> {
        Self::from_model_string(model, api_key, VllmConfig)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_bases() {
        for b in [
            "https://generativelanguage.googleapis.com",
            "https://generativelanguage.googleapis.com/v1beta",
            "https://generativelanguage.googleapis.com/v1beta/openai/",
        ] {
            assert_eq!(
                gemini_openai_base(b),
                "https://generativelanguage.googleapis.com/v1beta/openai"
            );
        }
    }

    #[test]
    fn test_groq_config() {
        let config = GroqConfig;
        assert_eq!(config.provider_name(), "groq");
        assert_eq!(config.base_url(), "https://api.groq.com/openai/v1");
        assert!(config.supports_streaming());
        assert!(!config.supports_embeddings());
        assert!(config.supports_tools());
    }

    #[test]
    fn test_groq_max_tokens() {
        let config = GroqConfig;
        assert_eq!(config.get_max_tokens("llama-3.1-70b-versatile"), 131072);
        assert_eq!(config.get_max_tokens("mixtral-8x7b-32768"), 32768);
        assert_eq!(config.get_max_tokens("unknown-model"), 8192);
    }

    #[test]
    fn test_deepseek_config() {
        let config = DeepseekConfig;
        assert_eq!(config.provider_name(), "deepseek");
        assert_eq!(config.get_max_tokens("deepseek-chat"), 128000);
    }

    #[test]
    fn test_xai_extra_model_info() {
        let config = XaiConfig;
        let info = config.extra_model_info("grok-2-vision").unwrap();
        assert_eq!(info["supports_vision"], true);
        let info = config.extra_model_info("grok-2").unwrap();
        assert_eq!(info["supports_vision"], false);
    }

    #[test]
    fn test_provider_creation() {
        let provider = GroqProvider::create("test-key".to_string(), "llama-3.1-70b".to_string());
        assert_eq!(provider.get_provider_name(), "groq");
        assert!(provider.supports_streaming());
    }

    #[test]
    fn test_provider_from_model_string() {
        let provider =
            GroqProvider::create_from_model_string("groq/llama-3.1-70b", "test-key".to_string())
                .unwrap();
        assert_eq!(provider.model_id, "llama-3.1-70b");

        let provider =
            GroqProvider::create_from_model_string("llama-3.1-70b", "test-key".to_string())
                .unwrap();
        assert_eq!(provider.model_id, "llama-3.1-70b");
    }

    #[test]
    fn test_model_info() {
        let provider = XaiProvider::create("test-key".to_string(), "grok-2-vision".to_string());
        let info = provider.get_model_info();
        assert_eq!(info["provider"], "xai");
        assert_eq!(info["supports_vision"], true);
        assert_eq!(info["supports_streaming"], true);
    }
}
