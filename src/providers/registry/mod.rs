//! Provider Registry Pattern
//!
//! Dynamic provider registration with trait-based factory pattern.
//! Replaces the monolithic match statement in factory.rs with a more
//! extensible and maintainable approach.

use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::sync::Arc;

use super::ProviderTrait;

/// Everything a deployment's `litellm_params` says about how to reach the
/// provider. Built by `ModelRouter::provider_config_for` from a LiteLLM
/// `model_list` entry; typed fields for the parameters LiteLLM documents,
/// and every other key in `additional_params` as JSON (not stringified).
///
/// Missing credentials and endpoints are filled from the provider's standard
/// environment variables (see [`env`]) when the provider is created.
#[derive(Debug, Clone, Default)]
pub struct ProviderConfig {
    /// Explicit provider (LiteLLM `custom_llm_provider`, or a registry name).
    /// Empty means: detect from the model prefix.
    pub provider_type: String,
    /// The deployment's model, as written in `litellm_params.model`
    /// (e.g. `openai/gpt-4o`, `azure/my-deployment`, `openrouter/anthropic/claude-3.5-sonnet`).
    pub model: String,
    pub api_key: Option<String>,
    pub api_base: Option<String>,
    pub api_version: Option<String>,
    /// OpenAI organization (`OpenAI-Organization` header).
    pub organization: Option<String>,
    /// Upstream timeout for non-streaming calls.
    pub timeout: Option<std::time::Duration>,
    /// Upstream timeout for streaming calls (time to response headers).
    pub stream_timeout: Option<std::time::Duration>,
    /// Extra headers sent on every upstream request (`extra_headers` / `headers`).
    pub extra_headers: HashMap<String, String>,
    pub aws_access_key_id: Option<String>,
    pub aws_secret_access_key: Option<String>,
    pub aws_session_token: Option<String>,
    pub aws_region_name: Option<String>,
    pub aws_bedrock_runtime_endpoint: Option<String>,
    pub vertex_project: Option<String>,
    pub vertex_location: Option<String>,
    /// Service-account JSON, or a path to it.
    pub vertex_credentials: Option<String>,
    /// Entra ID bearer token for Azure OpenAI (instead of `api-key`).
    pub azure_ad_token: Option<String>,
    /// LiteLLM `custom_llm_provider`, verbatim.
    pub custom_llm_provider: Option<String>,
    /// Every other `litellm_params` key, as JSON.
    pub additional_params: HashMap<String, serde_json::Value>,
}

impl ProviderConfig {
    /// A config for `model` with nothing else set.
    pub fn for_model(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            ..Default::default()
        }
    }

    /// An `additional_params` value as a plain string (strings unquoted,
    /// numbers and booleans formatted; objects/arrays as JSON).
    pub fn param_str(&self, key: &str) -> Option<String> {
        self.additional_params.get(key).and_then(|v| match v {
            serde_json::Value::Null => None,
            serde_json::Value::String(s) => Some(s.clone()),
            other => Some(other.to_string()),
        })
    }

    /// The first of `keys` present in `additional_params`, as a string.
    pub fn param_any(&self, keys: &[&str]) -> Option<String> {
        keys.iter().find_map(|k| self.param_str(k))
    }

    /// `api_key`, or an error naming the provider and the env vars it reads.
    pub fn require_api_key(&self, provider: &str) -> Result<String> {
        self.api_key
            .clone()
            .filter(|k| !k.is_empty())
            .ok_or_else(|| {
                let vars = env::key_vars(provider);
                if vars.is_empty() {
                    anyhow!("API key required for {provider} provider (set litellm_params.api_key)")
                } else {
                    anyhow!(
                    "API key required for {provider} provider (set litellm_params.api_key or {})",
                    vars.join(" / ")
                )
                }
            })
    }
}

/// Requirement level for provider parameters
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    Required,
    Optional,
}

/// Provider parameter requirements
#[derive(Debug, Clone, Default)]
pub struct ProviderRequirements {
    pub api_key: Option<Requirement>,
    pub api_base: Option<Requirement>,
    pub additional: HashMap<String, Requirement>,
}

impl ProviderRequirements {
    pub fn api_key_required() -> Self {
        Self {
            api_key: Some(Requirement::Required),
            ..Default::default()
        }
    }

    pub fn with_api_base(mut self, requirement: Requirement) -> Self {
        self.api_base = Some(requirement);
        self
    }

    pub fn with_param(mut self, name: &str, requirement: Requirement) -> Self {
        self.additional.insert(name.to_string(), requirement);
        self
    }
}

/// Factory trait for creating provider instances
pub trait ProviderFactoryTrait: Send + Sync {
    /// Provider name (e.g., "openai", "anthropic")
    fn name(&self) -> &'static str;

    /// Model prefixes this factory handles (e.g., ["openai/", "gpt-"])
    fn prefixes(&self) -> &'static [&'static str];

    /// Create a provider instance from config
    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>>;

    /// Get required/optional parameters
    fn requirements(&self) -> ProviderRequirements;
}

/// Registry holding all provider factories
pub struct ProviderRegistry {
    factories: HashMap<String, Arc<dyn ProviderFactoryTrait>>,
    prefix_map: Vec<(String, String)>, // (prefix, provider_name) - sorted by prefix length desc
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ProviderRegistry {
    /// Create a new empty registry
    pub fn new() -> Self {
        Self {
            factories: HashMap::new(),
            prefix_map: Vec::new(),
        }
    }

    /// Register a provider factory
    pub fn register(&mut self, factory: Arc<dyn ProviderFactoryTrait>) {
        let name = factory.name().to_string();
        for prefix in factory.prefixes() {
            self.prefix_map.push((prefix.to_string(), name.clone()));
        }
        self.factories.insert(name, factory);

        // Sort prefix_map by prefix length (longest first) for correct matching
        self.prefix_map
            .sort_by_key(|entry| std::cmp::Reverse(entry.0.len()));
    }

    /// Create a provider instance from configuration
    pub fn create_provider(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        self.create_provider_with_env(config, &|name| std::env::var(name).ok())
    }

    /// Which registered provider handles `config`: `provider_type`, else
    /// `custom_llm_provider`, else the model prefix (longest match).
    /// LiteLLM provider names (`azure`, `gemini`, `hosted_vllm`, ...) are
    /// mapped to the registry's names.
    pub fn resolve_provider_name(&self, config: &ProviderConfig) -> Result<String> {
        let explicit = Some(config.provider_type.as_str())
            .filter(|s| !s.is_empty())
            .or(config
                .custom_llm_provider
                .as_deref()
                .filter(|s| !s.is_empty()));
        match explicit {
            Some(name) => Ok(canonical_provider_name(name).to_string()),
            None => self.detect_provider(&config.model),
        }
    }

    /// [`Self::create_provider`] with an explicit environment lookup (for tests).
    pub fn create_provider_with_env(
        &self,
        config: &ProviderConfig,
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Arc<dyn ProviderTrait>> {
        let provider_name = self.resolve_provider_name(config)?;
        // Factories strip their own prefixes (one level, as LiteLLM does), so
        // `openrouter/anthropic/claude-3.5-sonnet` reaches OpenRouter as
        // `anthropic/claude-3.5-sonnet`, and with `custom_llm_provider: openai`
        // a model `meta-llama/Llama-3` is sent as is.
        let config = env::with_env_defaults(&provider_name, config.clone(), lookup);

        let factory = self.factories.get(&provider_name).ok_or_else(|| {
            anyhow!(
                "Unknown provider: {}. Available: {:?}",
                provider_name,
                self.factories.keys().collect::<Vec<_>>()
            )
        })?;

        factory.create(&config)
    }

    /// Detect provider from model string
    fn detect_provider(&self, model: &str) -> Result<String> {
        for (prefix, name) in &self.prefix_map {
            if model.starts_with(prefix) {
                return Ok(name.clone());
            }
        }
        Err(anyhow!(
            "Cannot detect provider for model: {}. No matching prefix found.",
            model
        ))
    }

    /// Get a factory by provider name
    pub fn get_factory(&self, name: &str) -> Option<&Arc<dyn ProviderFactoryTrait>> {
        self.factories.get(name)
    }

    /// List all registered provider names
    pub fn providers(&self) -> Vec<&str> {
        self.factories.keys().map(|s| s.as_str()).collect()
    }

    /// Check if a provider is registered
    pub fn has_provider(&self, name: &str) -> bool {
        self.factories.contains_key(name)
    }

    /// Create registry with all built-in providers
    pub fn with_defaults() -> Self {
        let mut registry = Self::new();

        // Core providers
        registry.register(Arc::new(OpenAIProviderFactory));
        registry.register(Arc::new(AnthropicProviderFactory));
        registry.register(Arc::new(AzureOpenAIProviderFactory));
        registry.register(Arc::new(GroqProviderFactory));
        registry.register(Arc::new(MistralProviderFactory));
        registry.register(Arc::new(CohereProviderFactory));
        registry.register(Arc::new(PerplexityProviderFactory));
        registry.register(Arc::new(TogetherProviderFactory));
        registry.register(Arc::new(ReplicateProviderFactory));
        registry.register(Arc::new(AnyscaleProviderFactory));
        registry.register(Arc::new(FireworksProviderFactory));
        registry.register(Arc::new(AI21ProviderFactory));
        registry.register(Arc::new(OpenRouterProviderFactory));
        registry.register(Arc::new(DeepInfraProviderFactory));
        registry.register(Arc::new(OllamaProviderFactory));
        registry.register(Arc::new(VLLMProviderFactory));
        registry.register(Arc::new(VertexAIProviderFactory));
        registry.register(Arc::new(BedrockProviderFactory));
        registry.register(Arc::new(DatabricksProviderFactory));
        registry.register(Arc::new(VoyageProviderFactory));
        registry.register(Arc::new(NvidiaNIMProviderFactory));
        registry.register(Arc::new(HuggingFaceProviderFactory));
        registry.register(Arc::new(SageMakerProviderFactory));
        registry.register(Arc::new(CloudflareProviderFactory));
        registry.register(Arc::new(DeepseekProviderFactory));
        registry.register(Arc::new(XaiProviderFactory));

        // Custom providers (Google AI Studio, Writer, Zhipu, Aleph Alpha, Qianfan)
        registry.register(Arc::new(GoogleAIStudioProviderFactory));
        registry.register(Arc::new(WriterProviderFactory));
        registry.register(Arc::new(ZhipuProviderFactory));
        registry.register(Arc::new(AlephAlphaProviderFactory));
        registry.register(Arc::new(QianfanProviderFactory));

        // OpenAI-compatible providers
        registry.register(Arc::new(LMStudioProviderFactory));
        registry.register(Arc::new(TGIProviderFactory));
        registry.register(Arc::new(XinferenceProviderFactory));
        registry.register(Arc::new(LocalAIProviderFactory));
        registry.register(Arc::new(CerebrasProviderFactory));
        registry.register(Arc::new(OctoAIProviderFactory));
        registry.register(Arc::new(SambanovaProviderFactory));

        // Chinese LLM providers
        registry.register(Arc::new(QwenProviderFactory));
        registry.register(Arc::new(MoonshotProviderFactory));
        registry.register(Arc::new(BaichuanProviderFactory));
        registry.register(Arc::new(MiniMaxProviderFactory));
        registry.register(Arc::new(YiProviderFactory));

        // Inference platforms
        registry.register(Arc::new(LeptonProviderFactory));
        registry.register(Arc::new(BasetenProviderFactory));
        registry.register(Arc::new(UpstageProviderFactory));

        // Cloud APIs
        registry.register(Arc::new(RekaProviderFactory));
        registry.register(Arc::new(JinaProviderFactory));

        // Generic OpenAI-compatible (must be last)
        registry.register(Arc::new(OpenAICompatibleProviderFactory));

        registry
    }
}

/// Map a LiteLLM provider name (`custom_llm_provider` values and model
/// prefixes) to the registry's provider name.
pub fn canonical_provider_name(name: &str) -> &str {
    match name {
        "azure" | "azure_ai_openai" => "azure_openai",
        "gemini" => "google_ai_studio",
        "cohere_chat" => "cohere",
        "ollama_chat" => "ollama",
        "hosted_vllm" => "vllm",
        "custom_openai" | "text-completion-openai" => "openai",
        "together" => "together_ai",
        "fireworks" => "fireworks_ai",
        "vertex_ai_beta" => "vertex_ai",
        "nvidia" => "nvidia_nim",
        other => other,
    }
}

pub mod env;
pub mod factories;
pub use factories::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_registry_creation() {
        let registry = ProviderRegistry::with_defaults();
        assert!(registry.has_provider("openai"));
        assert!(registry.has_provider("anthropic"));
        assert!(registry.has_provider("groq"));
        // New providers
        assert!(registry.has_provider("qwen"));
        assert!(registry.has_provider("moonshot"));
        assert!(registry.has_provider("minimax"));
        assert!(registry.has_provider("lepton"));
        assert!(registry.has_provider("upstage"));
        assert!(registry.has_provider("jina"));
        assert!(registry.providers().len() >= 40); // Updated count with new providers
    }

    #[test]
    fn test_provider_detection() {
        let registry = ProviderRegistry::with_defaults();

        // Test prefix matching
        assert_eq!(registry.detect_provider("openai/gpt-4").unwrap(), "openai");
        assert_eq!(
            registry.detect_provider("groq/llama-3.1-70b").unwrap(),
            "groq"
        );
        assert_eq!(
            registry.detect_provider("anthropic/claude-3-opus").unwrap(),
            "anthropic"
        );

        // Test model name patterns
        assert_eq!(registry.detect_provider("gpt-4").unwrap(), "openai");
        assert_eq!(
            registry.detect_provider("claude-3-opus").unwrap(),
            "anthropic"
        );
    }

    #[test]
    fn test_longest_prefix_matching() {
        let registry = ProviderRegistry::with_defaults();

        // azure/ should match azure_openai, not be confused with other providers
        assert_eq!(
            registry.detect_provider("azure/my-deployment").unwrap(),
            "azure_openai"
        );
        assert_eq!(
            registry
                .detect_provider("azure_openai/my-deployment")
                .unwrap(),
            "azure_openai"
        );
    }

    #[test]
    fn test_provider_requirements() {
        let registry = ProviderRegistry::with_defaults();

        let openai_factory = registry.get_factory("openai").unwrap();
        let reqs = openai_factory.requirements();
        assert_eq!(reqs.api_key, Some(Requirement::Required));
        assert_eq!(reqs.api_base, Some(Requirement::Optional));

        let bedrock_factory = registry.get_factory("bedrock").unwrap();
        let reqs = bedrock_factory.requirements();
        assert_eq!(
            reqs.additional.get("access_key_id"),
            Some(&Requirement::Required)
        );
        assert_eq!(
            reqs.additional.get("secret_access_key"),
            Some(&Requirement::Required)
        );
    }
}
