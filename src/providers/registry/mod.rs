//! Provider Registry Pattern
//!
//! Dynamic provider registration with trait-based factory pattern.
//! Replaces the monolithic match statement in factory.rs with a more
//! extensible and maintainable approach.

use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::sync::Arc;

use super::ProviderTrait;

/// Provider configuration for creating provider instances
#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub provider_type: String,
    pub model: String,
    pub api_key: Option<String>,
    pub api_base: Option<String>,
    pub additional_params: HashMap<String, String>,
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
        let provider_name = if !config.provider_type.is_empty() {
            config.provider_type.clone()
        } else {
            self.detect_provider(&config.model)?
        };

        let factory = self.factories.get(&provider_name).ok_or_else(|| {
            anyhow!(
                "Unknown provider: {}. Available: {:?}",
                provider_name,
                self.factories.keys().collect::<Vec<_>>()
            )
        })?;

        factory.create(config)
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
