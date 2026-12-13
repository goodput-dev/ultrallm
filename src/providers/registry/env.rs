//! Standard environment variables per provider (LiteLLM behaviour).
//!
//! When a deployment does not set `api_key` / `api_base` / `api_version` /
//! AWS / Vertex parameters, LiteLLM reads the provider's standard environment
//! variables. The names below follow LiteLLM's documentation and source
//! (docs.litellm.ai/docs/providers/<name>, checked 2026-12-12).

use super::ProviderConfig;

/// Environment variables read for the API key, in order of preference.
pub fn key_vars(provider: &str) -> &'static [&'static str] {
    match provider {
        "openai" => &["OPENAI_API_KEY"],
        "azure_openai" => &["AZURE_API_KEY", "AZURE_OPENAI_API_KEY"],
        "anthropic" => &["ANTHROPIC_API_KEY"],
        "groq" => &["GROQ_API_KEY"],
        "mistral" => &["MISTRAL_API_KEY"],
        "cohere" => &["COHERE_API_KEY", "CO_API_KEY"],
        "together_ai" => &[
            "TOGETHERAI_API_KEY",
            "TOGETHER_AI_API_KEY",
            "TOGETHER_API_KEY",
        ],
        "fireworks_ai" => &[
            "FIREWORKS_AI_API_KEY",
            "FIREWORKS_API_KEY",
            "FIREWORKSAI_API_KEY",
        ],
        "deepseek" => &["DEEPSEEK_API_KEY"],
        "xai" => &["XAI_API_KEY"],
        "openrouter" => &["OPENROUTER_API_KEY", "OR_API_KEY"],
        "google_ai_studio" => &["GEMINI_API_KEY"],
        "ollama" => &["OLLAMA_API_KEY"],
        "vllm" => &["HOSTED_VLLM_API_KEY"],
        "perplexity" => &["PERPLEXITYAI_API_KEY", "PERPLEXITY_API_KEY"],
        "deepinfra" => &["DEEPINFRA_API_KEY"],
        "nvidia_nim" => &["NVIDIA_NIM_API_KEY"],
        "cerebras" => &["CEREBRAS_API_KEY"],
        "sambanova" => &["SAMBANOVA_API_KEY"],
        "voyage" => &["VOYAGE_API_KEY"],
        "jina" => &["JINA_AI_API_KEY", "JINA_API_KEY"],
        "huggingface" => &["HUGGINGFACE_API_KEY", "HF_TOKEN"],
        "replicate" => &["REPLICATE_API_KEY", "REPLICATE_API_TOKEN"],
        "anyscale" => &["ANYSCALE_API_KEY"],
        "ai21" => &["AI21_API_KEY"],
        "databricks" => &["DATABRICKS_API_KEY"],
        "cloudflare" => &["CLOUDFLARE_API_KEY"],
        "moonshot" => &["MOONSHOT_API_KEY"],
        "qwen" => &["DASHSCOPE_API_KEY"],
        "minimax" => &["MINIMAX_API_KEY"],
        "baseten" => &["BASETEN_API_KEY"],
        // Bedrock API keys (bearer); SigV4 credentials are read separately.
        "bedrock" => &["AWS_BEARER_TOKEN_BEDROCK"],
        _ => &[],
    }
}

/// Environment variables read for the API base, in order of preference.
pub fn base_vars(provider: &str) -> &'static [&'static str] {
    match provider {
        "openai" => &["OPENAI_API_BASE", "OPENAI_BASE_URL"],
        "azure_openai" => &["AZURE_API_BASE", "AZURE_OPENAI_ENDPOINT"],
        "anthropic" => &["ANTHROPIC_API_BASE", "ANTHROPIC_BASE_URL"],
        "groq" => &["GROQ_API_BASE"],
        "mistral" => &["MISTRAL_API_BASE"],
        "cohere" => &["COHERE_API_BASE"],
        "together_ai" => &["TOGETHERAI_API_BASE", "TOGETHER_AI_API_BASE"],
        "fireworks_ai" => &["FIREWORKS_AI_API_BASE", "FIREWORKS_API_BASE"],
        "deepseek" => &["DEEPSEEK_API_BASE"],
        "xai" => &["XAI_API_BASE"],
        "openrouter" => &["OPENROUTER_API_BASE"],
        "google_ai_studio" => &["GEMINI_API_BASE"],
        "ollama" => &["OLLAMA_API_BASE"],
        "vllm" => &["HOSTED_VLLM_API_BASE"],
        "nvidia_nim" => &["NVIDIA_NIM_API_BASE"],
        "databricks" => &["DATABRICKS_API_BASE"],
        _ => &[],
    }
}

fn first(lookup: &dyn Fn(&str) -> Option<String>, vars: &[&str]) -> Option<String> {
    vars.iter()
        .find_map(|v| lookup(v).filter(|s| !s.trim().is_empty()))
}

/// Fill the fields a deployment left unset from the provider's environment
/// variables. Values set in the deployment always win.
pub fn with_env_defaults(
    provider: &str,
    mut config: ProviderConfig,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> ProviderConfig {
    if config.api_key.as_deref().is_none_or(str::is_empty) {
        config.api_key = first(lookup, key_vars(provider)).or(config.api_key);
    }
    if config.api_base.as_deref().is_none_or(str::is_empty) {
        config.api_base = first(lookup, base_vars(provider)).or(config.api_base);
    }
    match provider {
        "openai" => {
            if config.organization.is_none() {
                config.organization = first(lookup, &["OPENAI_ORGANIZATION"]);
            }
        }
        "azure_openai" => {
            if config.api_version.is_none() {
                config.api_version = first(lookup, &["AZURE_API_VERSION", "OPENAI_API_VERSION"]);
            }
            if config.azure_ad_token.is_none() {
                config.azure_ad_token = first(lookup, &["AZURE_AD_TOKEN"]);
            }
        }
        "bedrock" | "sagemaker" => {
            if config.aws_access_key_id.is_none() {
                config.aws_access_key_id = first(lookup, &["AWS_ACCESS_KEY_ID"]);
            }
            if config.aws_secret_access_key.is_none() {
                config.aws_secret_access_key = first(lookup, &["AWS_SECRET_ACCESS_KEY"]);
            }
            if config.aws_session_token.is_none() {
                config.aws_session_token = first(lookup, &["AWS_SESSION_TOKEN"]);
            }
            if config.aws_region_name.is_none() {
                config.aws_region_name = first(
                    lookup,
                    &["AWS_REGION_NAME", "AWS_REGION", "AWS_DEFAULT_REGION"],
                );
            }
            if config.aws_bedrock_runtime_endpoint.is_none() {
                config.aws_bedrock_runtime_endpoint =
                    first(lookup, &["AWS_BEDROCK_RUNTIME_ENDPOINT"]);
            }
        }
        "vertex_ai" => {
            if config.vertex_project.is_none() {
                config.vertex_project = first(
                    lookup,
                    &["VERTEXAI_PROJECT", "VERTEX_PROJECT", "GOOGLE_CLOUD_PROJECT"],
                );
            }
            if config.vertex_location.is_none() {
                config.vertex_location = first(lookup, &["VERTEXAI_LOCATION", "VERTEX_LOCATION"]);
            }
            if config.vertex_credentials.is_none() {
                config.vertex_credentials = first(
                    lookup,
                    &["VERTEXAI_CREDENTIALS", "GOOGLE_APPLICATION_CREDENTIALS"],
                );
            }
        }
        _ => {}
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn deployment_values_win_over_env() {
        let mut cfg = ProviderConfig::for_model("groq/llama");
        cfg.api_key = Some("from-config".into());
        let out = with_env_defaults("groq", cfg, &env(&[("GROQ_API_KEY", "from-env")]));
        assert_eq!(out.api_key.as_deref(), Some("from-config"));
    }

    #[test]
    fn keys_and_bases_from_env() {
        let lookup = env(&[
            ("TOGETHER_API_KEY", "t"),
            ("CO_API_KEY", "c"),
            ("FIREWORKS_API_KEY", "f"),
            ("HOSTED_VLLM_API_BASE", "http://vllm:8000/v1"),
            ("HOSTED_VLLM_API_KEY", "v"),
            ("OLLAMA_API_BASE", "http://ollama:11434"),
            ("OPENROUTER_API_KEY", "o"),
        ]);
        let f = |p: &str| with_env_defaults(p, ProviderConfig::for_model("m"), &lookup);
        assert_eq!(f("together_ai").api_key.as_deref(), Some("t"));
        assert_eq!(f("cohere").api_key.as_deref(), Some("c"));
        assert_eq!(f("fireworks_ai").api_key.as_deref(), Some("f"));
        assert_eq!(f("vllm").api_base.as_deref(), Some("http://vllm:8000/v1"));
        assert_eq!(f("vllm").api_key.as_deref(), Some("v"));
        assert_eq!(f("ollama").api_base.as_deref(), Some("http://ollama:11434"));
        assert_eq!(f("openrouter").api_key.as_deref(), Some("o"));
        assert_eq!(f("groq").api_key, None);
    }

    #[test]
    fn azure_aws_vertex_from_env() {
        let lookup = env(&[
            ("AZURE_API_KEY", "ak"),
            ("AZURE_API_BASE", "https://r.openai.azure.com"),
            ("AZURE_API_VERSION", "2024-10-21"),
            ("AWS_ACCESS_KEY_ID", "AKID"),
            ("AWS_SECRET_ACCESS_KEY", "SECRET"),
            ("AWS_REGION", "eu-west-1"),
            ("VERTEXAI_PROJECT", "proj"),
            ("GOOGLE_APPLICATION_CREDENTIALS", "/tmp/sa.json"),
        ]);
        let az = with_env_defaults(
            "azure_openai",
            ProviderConfig::for_model("azure/d"),
            &lookup,
        );
        assert_eq!(az.api_key.as_deref(), Some("ak"));
        assert_eq!(az.api_base.as_deref(), Some("https://r.openai.azure.com"));
        assert_eq!(az.api_version.as_deref(), Some("2024-10-21"));
        let br = with_env_defaults("bedrock", ProviderConfig::for_model("bedrock/x"), &lookup);
        assert_eq!(br.aws_access_key_id.as_deref(), Some("AKID"));
        assert_eq!(br.aws_region_name.as_deref(), Some("eu-west-1"));
        let vx = with_env_defaults(
            "vertex_ai",
            ProviderConfig::for_model("vertex_ai/g"),
            &lookup,
        );
        assert_eq!(vx.vertex_project.as_deref(), Some("proj"));
        assert_eq!(vx.vertex_credentials.as_deref(), Some("/tmp/sa.json"));
    }
}
