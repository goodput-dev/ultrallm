//! Provider factory implementations
//!
//! Each factory creates a specific provider from a ProviderConfig.
//! Simple providers use the register_simple_provider! macro.

use anyhow::{anyhow, Result};
use std::sync::Arc;

use super::{ProviderConfig, ProviderFactoryTrait, ProviderRequirements, Requirement};
use crate::providers::ProviderTrait;

// Import providers with custom implementations
use crate::providers::{
    ai21::AI21Provider, aleph_alpha::AlephAlphaProvider, anthropic::AnthropicProvider,
    anyscale::AnyscaleProvider, azure_openai::AzureOpenAIProvider, bedrock::BedrockProvider,
    cloudflare::CloudflareProvider, cohere::CohereProvider, databricks::DatabricksProvider,
    google_ai_studio::GoogleAIStudioProvider, huggingface::HuggingFaceProvider,
    nvidia_nim::NvidiaNIMProvider, ollama::OllamaProvider, openai::OpenAIProvider,
    openai_compatible::OpenAICompatibleProvider, qianfan::QianfanProvider,
    replicate::ReplicateProvider, sagemaker::SageMakerProvider, together::TogetherProvider,
    vertex_ai::VertexAIProvider, voyage::VoyageProvider, writer::WriterProvider,
    zhipu::ZhipuProvider,
};

// Import providers using the generic OpenAI-compatible base
use crate::providers::openai_compat_base::{
    DeepInfraProvider, DeepseekProvider, FireworksProvider, GroqProvider, MistralProvider,
    OpenRouterProvider, PerplexityProvider, VllmProvider, XaiProvider,
};

// Re-use the macro from parent module
macro_rules! register_simple_provider {
    ($factory_name:ident, $provider_name:expr, $prefixes:expr, $provider_type:ident, $config_type:ident) => {
        pub struct $factory_name;
        impl ProviderFactoryTrait for $factory_name {
            fn name(&self) -> &'static str {
                $provider_name
            }
            fn prefixes(&self) -> &'static [&'static str] {
                $prefixes
            }
            fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
                let api_key = config
                    .api_key
                    .clone()
                    .ok_or_else(|| anyhow!("API key required for {} provider", $provider_name))?;
                let provider = $provider_type::create_from_model_string(&config.model, api_key)?;
                Ok(Arc::new(provider))
            }
            fn requirements(&self) -> ProviderRequirements {
                ProviderRequirements::api_key_required()
            }
        }
    };
}

// ============================================================================
// Provider Factory Implementations
// ============================================================================

/// OpenAI Provider Factory
pub struct OpenAIProviderFactory;

impl ProviderFactoryTrait for OpenAIProviderFactory {
    fn name(&self) -> &'static str {
        "openai"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["openai/", "gpt-", "o1-", "o3-", "text-embedding-"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for OpenAI provider"))?;
        let provider = OpenAIProvider::new(api_key, config.api_base.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required().with_api_base(Requirement::Optional)
    }
}

/// Anthropic Provider Factory
pub struct AnthropicProviderFactory;

impl ProviderFactoryTrait for AnthropicProviderFactory {
    fn name(&self) -> &'static str {
        "anthropic"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["anthropic/", "claude-"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Anthropic provider"))?;
        let provider = AnthropicProvider::new(api_key, config.api_base.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required().with_api_base(Requirement::Optional)
    }
}

/// Azure OpenAI Provider Factory
pub struct AzureOpenAIProviderFactory;

impl ProviderFactoryTrait for AzureOpenAIProviderFactory {
    fn name(&self) -> &'static str {
        "azure_openai"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["azure/", "azure_openai/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Azure OpenAI provider"))?;
        let api_base = config
            .api_base
            .clone()
            .ok_or_else(|| anyhow!("API base URL required for Azure OpenAI provider"))?;
        let api_version = config.additional_params.get("api_version").cloned();
        let provider =
            AzureOpenAIProvider::from_model_string(&config.model, api_key, api_base, api_version)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
            .with_api_base(Requirement::Required)
            .with_param("api_version", Requirement::Optional)
    }
}

// Providers using generic OpenAI-compatible base (generated via macro)
register_simple_provider!(
    GroqProviderFactory,
    "groq",
    &["groq/"],
    GroqProvider,
    GroqConfig
);

register_simple_provider!(
    MistralProviderFactory,
    "mistral",
    &["mistral/"],
    MistralProvider,
    MistralConfig
);

/// Cohere Provider Factory
pub struct CohereProviderFactory;

impl ProviderFactoryTrait for CohereProviderFactory {
    fn name(&self) -> &'static str {
        "cohere"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["cohere/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Cohere provider"))?;
        let provider = CohereProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

register_simple_provider!(
    PerplexityProviderFactory,
    "perplexity",
    &["perplexity/"],
    PerplexityProvider,
    PerplexityConfig
);

/// Together AI Provider Factory
pub struct TogetherProviderFactory;

impl ProviderFactoryTrait for TogetherProviderFactory {
    fn name(&self) -> &'static str {
        "together_ai"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["together_ai/", "together/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Together AI provider"))?;
        let provider = TogetherProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Replicate Provider Factory
pub struct ReplicateProviderFactory;

impl ProviderFactoryTrait for ReplicateProviderFactory {
    fn name(&self) -> &'static str {
        "replicate"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["replicate/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API token required for Replicate provider"))?;
        let provider = ReplicateProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Anyscale Provider Factory
pub struct AnyscaleProviderFactory;

impl ProviderFactoryTrait for AnyscaleProviderFactory {
    fn name(&self) -> &'static str {
        "anyscale"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["anyscale/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Anyscale provider"))?;
        let provider = AnyscaleProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

register_simple_provider!(
    FireworksProviderFactory,
    "fireworks_ai",
    &["fireworks_ai/", "fireworks/"],
    FireworksProvider,
    FireworksConfig
);

/// AI21 Provider Factory
pub struct AI21ProviderFactory;

impl ProviderFactoryTrait for AI21ProviderFactory {
    fn name(&self) -> &'static str {
        "ai21"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["ai21/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for AI21 provider"))?;
        let provider = AI21Provider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

register_simple_provider!(
    OpenRouterProviderFactory,
    "openrouter",
    &["openrouter/"],
    OpenRouterProvider,
    OpenRouterConfig
);

register_simple_provider!(
    DeepInfraProviderFactory,
    "deepinfra",
    &["deepinfra/"],
    DeepInfraProvider,
    DeepInfraConfig
);
register_simple_provider!(
    DeepseekProviderFactory,
    "deepseek",
    &["deepseek/"],
    DeepseekProvider,
    DeepseekConfig
);
register_simple_provider!(XaiProviderFactory, "xai", &["xai/"], XaiProvider, XaiConfig);

/// Ollama Provider Factory
pub struct OllamaProviderFactory;

impl ProviderFactoryTrait for OllamaProviderFactory {
    fn name(&self) -> &'static str {
        "ollama"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["ollama/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let provider = OllamaProvider::from_model_string(&config.model, config.api_base.clone())?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default().with_api_base(Requirement::Optional)
    }
}

/// VLLM Provider Factory
pub struct VLLMProviderFactory;

impl ProviderFactoryTrait for VLLMProviderFactory {
    fn name(&self) -> &'static str {
        "vllm"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["vllm/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config.api_key.clone().unwrap_or_default();
        let provider = VllmProvider::create_from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default().with_api_base(Requirement::Optional)
    }
}

/// Vertex AI Provider Factory
pub struct VertexAIProviderFactory;

impl ProviderFactoryTrait for VertexAIProviderFactory {
    fn name(&self) -> &'static str {
        "vertex_ai"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["vertex_ai/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let access_token = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("Access token required for Vertex AI provider"))?;
        let project_id = config
            .additional_params
            .get("project_id")
            .ok_or_else(|| anyhow!("Project ID required for Vertex AI provider"))?;
        let default_location = "us-central1".to_string();
        let location = config
            .additional_params
            .get("location")
            .unwrap_or(&default_location);

        let provider = VertexAIProvider::from_model_string(
            &config.model,
            project_id.clone(),
            location.clone(),
            access_token,
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
            .with_param("project_id", Requirement::Required)
            .with_param("location", Requirement::Optional)
    }
}

/// Bedrock Provider Factory
pub struct BedrockProviderFactory;

impl ProviderFactoryTrait for BedrockProviderFactory {
    fn name(&self) -> &'static str {
        "bedrock"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["bedrock/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let access_key_id = config
            .additional_params
            .get("access_key_id")
            .ok_or_else(|| anyhow!("Access key ID required for Bedrock provider"))?;
        let secret_access_key = config
            .additional_params
            .get("secret_access_key")
            .ok_or_else(|| anyhow!("Secret access key required for Bedrock provider"))?;
        let default_region = "us-east-1".to_string();
        let region = config
            .additional_params
            .get("region")
            .unwrap_or(&default_region);
        let session_token = config.additional_params.get("session_token").cloned();

        let provider = BedrockProvider::from_model_string(
            &config.model,
            region.clone(),
            access_key_id.clone(),
            secret_access_key.clone(),
            session_token,
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default()
            .with_param("access_key_id", Requirement::Required)
            .with_param("secret_access_key", Requirement::Required)
            .with_param("region", Requirement::Optional)
            .with_param("session_token", Requirement::Optional)
    }
}

/// Databricks Provider Factory
pub struct DatabricksProviderFactory;

impl ProviderFactoryTrait for DatabricksProviderFactory {
    fn name(&self) -> &'static str {
        "databricks"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["databricks/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let token = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("Token required for Databricks provider"))?;
        let workspace_url = config
            .api_base
            .clone()
            .ok_or_else(|| anyhow!("Workspace URL required for Databricks provider"))?;
        let provider = DatabricksProvider::from_model_string(&config.model, token, workspace_url)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required().with_api_base(Requirement::Required)
    }
}

/// Voyage Provider Factory
pub struct VoyageProviderFactory;

impl ProviderFactoryTrait for VoyageProviderFactory {
    fn name(&self) -> &'static str {
        "voyage"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["voyage/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Voyage provider"))?;
        let provider = VoyageProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// NVIDIA NIM Provider Factory
pub struct NvidiaNIMProviderFactory;

impl ProviderFactoryTrait for NvidiaNIMProviderFactory {
    fn name(&self) -> &'static str {
        "nvidia_nim"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["nvidia_nim/", "nvidia/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for NVIDIA NIM provider"))?;
        let provider =
            NvidiaNIMProvider::from_model_string(&config.model, api_key, config.api_base.clone())?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required().with_api_base(Requirement::Optional)
    }
}

/// HuggingFace Provider Factory
pub struct HuggingFaceProviderFactory;

impl ProviderFactoryTrait for HuggingFaceProviderFactory {
    fn name(&self) -> &'static str {
        "huggingface"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["huggingface/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for HuggingFace provider"))?;
        let provider = HuggingFaceProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// SageMaker Provider Factory
pub struct SageMakerProviderFactory;

impl ProviderFactoryTrait for SageMakerProviderFactory {
    fn name(&self) -> &'static str {
        "sagemaker"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["sagemaker/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let access_key_id = config
            .additional_params
            .get("aws_access_key_id")
            .or_else(|| config.additional_params.get("access_key_id"))
            .ok_or_else(|| anyhow!("AWS access key ID required for SageMaker provider"))?
            .clone();
        let secret_access_key = config
            .additional_params
            .get("aws_secret_access_key")
            .or_else(|| config.additional_params.get("secret_access_key"))
            .ok_or_else(|| anyhow!("AWS secret access key required for SageMaker provider"))?
            .clone();
        let default_region = "us-east-1".to_string();
        let region = config
            .additional_params
            .get("aws_region_name")
            .or_else(|| config.additional_params.get("region"))
            .unwrap_or(&default_region)
            .clone();
        let session_token = config
            .additional_params
            .get("aws_session_token")
            .or_else(|| config.additional_params.get("session_token"))
            .cloned();
        let inference_component = config
            .additional_params
            .get("inference_component_name")
            .cloned();

        let provider = SageMakerProvider::from_model_string(
            &config.model,
            region,
            access_key_id,
            secret_access_key,
            session_token,
            inference_component,
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default()
            .with_param("aws_access_key_id", Requirement::Required)
            .with_param("aws_secret_access_key", Requirement::Required)
            .with_param("aws_region_name", Requirement::Optional)
            .with_param("aws_session_token", Requirement::Optional)
            .with_param("inference_component_name", Requirement::Optional)
    }
}

/// Cloudflare Provider Factory
pub struct CloudflareProviderFactory;

impl ProviderFactoryTrait for CloudflareProviderFactory {
    fn name(&self) -> &'static str {
        "cloudflare"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["cloudflare/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_token = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API token required for Cloudflare Workers AI provider"))?;
        let account_id = config
            .additional_params
            .get("account_id")
            .or_else(|| config.additional_params.get("cloudflare_account_id"))
            .ok_or_else(|| anyhow!("Account ID required for Cloudflare Workers AI provider"))?
            .clone();

        let provider = CloudflareProvider::from_model_string(&config.model, account_id, api_token)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required().with_param("account_id", Requirement::Required)
    }
}

// ============================================================================
// OpenAI-Compatible Provider Factories
// ============================================================================

/// LM Studio Provider Factory
pub struct LMStudioProviderFactory;

impl ProviderFactoryTrait for LMStudioProviderFactory {
    fn name(&self) -> &'static str {
        "lm_studio"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["lm_studio/", "lmstudio/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let provider = OpenAICompatibleProvider::from_model_string(
            &config.model,
            config.api_key.clone(),
            config.api_base.clone(),
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default().with_api_base(Requirement::Optional)
    }
}

/// TGI Provider Factory
pub struct TGIProviderFactory;

impl ProviderFactoryTrait for TGIProviderFactory {
    fn name(&self) -> &'static str {
        "tgi"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["tgi/", "text_generation_inference/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let provider = OpenAICompatibleProvider::from_model_string(
            &config.model,
            config.api_key.clone(),
            config.api_base.clone(),
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default().with_api_base(Requirement::Optional)
    }
}

/// Xinference Provider Factory
pub struct XinferenceProviderFactory;

impl ProviderFactoryTrait for XinferenceProviderFactory {
    fn name(&self) -> &'static str {
        "xinference"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["xinference/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let provider = OpenAICompatibleProvider::from_model_string(
            &config.model,
            config.api_key.clone(),
            config.api_base.clone(),
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default().with_api_base(Requirement::Optional)
    }
}

/// LocalAI Provider Factory
pub struct LocalAIProviderFactory;

impl ProviderFactoryTrait for LocalAIProviderFactory {
    fn name(&self) -> &'static str {
        "local_ai"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["local_ai/", "localai/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let provider = OpenAICompatibleProvider::from_model_string(
            &config.model,
            config.api_key.clone(),
            config.api_base.clone(),
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default().with_api_base(Requirement::Optional)
    }
}

/// Cerebras Provider Factory
pub struct CerebrasProviderFactory;

impl ProviderFactoryTrait for CerebrasProviderFactory {
    fn name(&self) -> &'static str {
        "cerebras"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["cerebras/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Cerebras provider"))?;
        let provider = OpenAICompatibleProvider::cerebras(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// OctoAI Provider Factory
pub struct OctoAIProviderFactory;

impl ProviderFactoryTrait for OctoAIProviderFactory {
    fn name(&self) -> &'static str {
        "octoai"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["octoai/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for OctoAI provider"))?;
        let provider = OpenAICompatibleProvider::octoai(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Sambanova Provider Factory
pub struct SambanovaProviderFactory;

impl ProviderFactoryTrait for SambanovaProviderFactory {
    fn name(&self) -> &'static str {
        "sambanova"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["sambanova/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Sambanova provider"))?;
        let provider = OpenAICompatibleProvider::sambanova(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

// ============================================================================
// Chinese LLM Provider Factories
// ============================================================================

/// Qwen (Alibaba DashScope) Provider Factory
pub struct QwenProviderFactory;

impl ProviderFactoryTrait for QwenProviderFactory {
    fn name(&self) -> &'static str {
        "qwen"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["qwen/", "dashscope/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Qwen/DashScope provider"))?;
        let provider = OpenAICompatibleProvider::qwen(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Moonshot (Kimi) Provider Factory
pub struct MoonshotProviderFactory;

impl ProviderFactoryTrait for MoonshotProviderFactory {
    fn name(&self) -> &'static str {
        "moonshot"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["moonshot/", "kimi/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Moonshot/Kimi provider"))?;
        let provider = OpenAICompatibleProvider::moonshot(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Baichuan Provider Factory
pub struct BaichuanProviderFactory;

impl ProviderFactoryTrait for BaichuanProviderFactory {
    fn name(&self) -> &'static str {
        "baichuan"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["baichuan/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Baichuan provider"))?;
        let provider = OpenAICompatibleProvider::baichuan(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// MiniMax Provider Factory
pub struct MiniMaxProviderFactory;

impl ProviderFactoryTrait for MiniMaxProviderFactory {
    fn name(&self) -> &'static str {
        "minimax"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["minimax/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for MiniMax provider"))?;
        let provider = OpenAICompatibleProvider::minimax(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Yi (01.AI) Provider Factory
pub struct YiProviderFactory;

impl ProviderFactoryTrait for YiProviderFactory {
    fn name(&self) -> &'static str {
        "yi"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["yi/", "01ai/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Yi/01.AI provider"))?;
        let provider = OpenAICompatibleProvider::yi(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

// ============================================================================
// Inference Platform Provider Factories
// ============================================================================

/// Lepton AI Provider Factory
pub struct LeptonProviderFactory;

impl ProviderFactoryTrait for LeptonProviderFactory {
    fn name(&self) -> &'static str {
        "lepton"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["lepton/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Lepton AI provider"))?;
        let provider = OpenAICompatibleProvider::lepton(
            api_key,
            config.model.clone(),
            config.api_base.clone(),
        );
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required().with_api_base(Requirement::Optional)
    }
}

/// Baseten Provider Factory
pub struct BasetenProviderFactory;

impl ProviderFactoryTrait for BasetenProviderFactory {
    fn name(&self) -> &'static str {
        "baseten"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["baseten/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Baseten provider"))?;
        let provider = OpenAICompatibleProvider::baseten(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Upstage (Solar) Provider Factory
pub struct UpstageProviderFactory;

impl ProviderFactoryTrait for UpstageProviderFactory {
    fn name(&self) -> &'static str {
        "upstage"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["upstage/", "solar/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Upstage provider"))?;
        let provider = OpenAICompatibleProvider::upstage(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

// ============================================================================
// Cloud API Provider Factories
// ============================================================================

/// Reka AI Provider Factory
pub struct RekaProviderFactory;

impl ProviderFactoryTrait for RekaProviderFactory {
    fn name(&self) -> &'static str {
        "reka"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["reka/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Reka AI provider"))?;
        let provider = OpenAICompatibleProvider::reka(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Jina AI Provider Factory (Embeddings/Reranking only)
pub struct JinaProviderFactory;

impl ProviderFactoryTrait for JinaProviderFactory {
    fn name(&self) -> &'static str {
        "jina"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["jina/", "jina_ai/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Jina AI provider"))?;
        let provider = OpenAICompatibleProvider::jina(api_key, config.model.clone());
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

// ============================================================================
// Custom Provider Factories (Google AI Studio, Writer, Zhipu, Aleph Alpha, Qianfan)
// ============================================================================

/// Google AI Studio (Gemini) Provider Factory
pub struct GoogleAIStudioProviderFactory;

impl ProviderFactoryTrait for GoogleAIStudioProviderFactory {
    fn name(&self) -> &'static str {
        "google_ai_studio"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["google_ai_studio/", "gemini/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Google AI Studio provider"))?;
        let provider = GoogleAIStudioProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Writer AI (Palmyra) Provider Factory
pub struct WriterProviderFactory;

impl ProviderFactoryTrait for WriterProviderFactory {
    fn name(&self) -> &'static str {
        "writer"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["writer/", "palmyra/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Writer provider"))?;
        let provider = WriterProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Zhipu AI (ChatGLM) Provider Factory
pub struct ZhipuProviderFactory;

impl ProviderFactoryTrait for ZhipuProviderFactory {
    fn name(&self) -> &'static str {
        "zhipu"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["zhipu/", "chatglm/", "glm/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Zhipu AI provider"))?;
        let provider = ZhipuProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Aleph Alpha (Luminous) Provider Factory
pub struct AlephAlphaProviderFactory;

impl ProviderFactoryTrait for AlephAlphaProviderFactory {
    fn name(&self) -> &'static str {
        "aleph_alpha"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["aleph_alpha/", "luminous/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("API key required for Aleph Alpha provider"))?;
        let provider = AlephAlphaProvider::from_model_string(&config.model, api_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required()
    }
}

/// Baidu Qianfan (ERNIE) Provider Factory
pub struct QianfanProviderFactory;

impl ProviderFactoryTrait for QianfanProviderFactory {
    fn name(&self) -> &'static str {
        "qianfan"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["qianfan/", "ernie/", "baidu/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let access_key = config
            .api_key
            .clone()
            .ok_or_else(|| anyhow!("Access key required for Qianfan provider"))?;
        let secret_key = config
            .additional_params
            .get("secret_key")
            .or_else(|| config.additional_params.get("sk"))
            .ok_or_else(|| anyhow!("Secret key required for Qianfan provider"))?
            .clone();
        let provider = QianfanProvider::from_model_string(&config.model, access_key, secret_key)?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::api_key_required().with_param("secret_key", Requirement::Required)
    }
}

/// Generic OpenAI-Compatible Provider Factory
pub struct OpenAICompatibleProviderFactory;

impl ProviderFactoryTrait for OpenAICompatibleProviderFactory {
    fn name(&self) -> &'static str {
        "openai_compatible"
    }

    fn prefixes(&self) -> &'static [&'static str] {
        &["openai_compatible/"]
    }

    fn create(&self, config: &ProviderConfig) -> Result<Arc<dyn ProviderTrait>> {
        let api_base = config
            .api_base
            .clone()
            .ok_or_else(|| anyhow!("API base URL required for OpenAI-compatible provider"))?;
        let provider = OpenAICompatibleProvider::from_model_string(
            &config.model,
            config.api_key.clone(),
            Some(api_base),
        )?;
        Ok(Arc::new(provider))
    }

    fn requirements(&self) -> ProviderRequirements {
        ProviderRequirements::default().with_api_base(Requirement::Required)
    }
}
