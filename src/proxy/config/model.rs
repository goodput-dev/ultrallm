//! Model and router configuration types.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Model configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelConfig {
    /// Model name/identifier
    pub model_name: String,

    /// Provider type (openai, anthropic, etc.)
    pub litellm_params: LiteLLMParams,

    /// Model-specific parameters
    pub model_info: Option<ModelInfo>,

    /// Rate limiting for this model
    pub rpm: Option<u32>,
    pub tpm: Option<u32>,

    /// Tags for filtering (e.g., ["production", "fast", "us-east"])
    pub tags: Option<Vec<String>>,
}

/// LiteLLM parameters for provider configuration
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LiteLLMParams {
    /// Model identifier for the provider (e.g., "openai/gpt-4", "azure/my-deployment")
    pub model: String,

    /// API key for the provider
    pub api_key: Option<String>,

    /// API base URL
    pub api_base: Option<String>,

    /// API version (required for Azure OpenAI)
    pub api_version: Option<String>,

    /// Requests per minute limit for this deployment
    pub rpm: Option<u32>,

    /// Tokens per minute limit for this deployment
    pub tpm: Option<u32>,

    /// Deployment priority (lower = higher priority, for load balancing)
    pub order: Option<i32>,

    /// Request timeout in seconds
    pub timeout: Option<u64>,

    /// Streaming request timeout in seconds
    pub stream_timeout: Option<u64>,

    /// Weight for weighted load balancing
    pub weight: Option<f64>,

    /// AWS access key ID (for Bedrock/SageMaker)
    pub aws_access_key_id: Option<String>,

    /// AWS secret access key (for Bedrock/SageMaker)
    pub aws_secret_access_key: Option<String>,

    /// AWS region name (for Bedrock/SageMaker)
    pub aws_region_name: Option<String>,

    /// AWS session token (for Bedrock/SageMaker with temporary credentials)
    pub aws_session_token: Option<String>,

    /// Google Vertex AI project ID
    pub vertex_project: Option<String>,

    /// Google Vertex AI location (e.g., "us-central1")
    pub vertex_location: Option<String>,

    /// Provider-specific additional parameters
    #[serde(flatten)]
    pub additional_params: HashMap<String, serde_json::Value>,
}

/// Model information and capabilities
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelInfo {
    /// Deployment id (LiteLLM `model_info.id`); used for cooldowns and load tracking.
    #[serde(default)]
    pub id: Option<String>,
    pub max_tokens: Option<u32>,
    pub input_cost_per_token: Option<f64>,
    pub output_cost_per_token: Option<f64>,
    pub supports_streaming: Option<bool>,
    pub supports_function_calling: Option<bool>,
    pub supports_vision: Option<bool>,
}

/// Router settings (LiteLLM compatible)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RouterSettings {
    /// Routing strategy: "simple-shuffle", "least-busy", "usage-based-routing", "latency-based-routing"
    pub routing_strategy: Option<String>,

    /// Per-model fallbacks: `{model_name: [fallback model_names]}`. LiteLLM's list of
    /// one-key maps is normalised into this by the config loader.
    #[serde(default)]
    pub fallbacks: Option<HashMap<String, Vec<String>>>,

    /// Fallbacks for any model without its own entry in `fallbacks`
    /// (LiteLLM: `litellm_settings.default_fallbacks`).
    #[serde(default)]
    pub default_fallbacks: Option<Vec<String>>,

    /// Enable automatic retries
    pub retry_policy: Option<RetryPolicy>,

    /// Request timeout per model in seconds
    pub timeout: Option<u64>,

    /// Number of retries on failure
    pub num_retries: Option<u32>,

    /// Model group aliasing (route requests from one model to another)
    pub model_group_alias: Option<HashMap<String, String>>,

    /// Aliases that resolve but are not listed by `/v1/models` (LiteLLM:
    /// `model_group_alias: {alias: {model: ..., hidden: true}}`).
    #[serde(default)]
    pub hidden_model_group_aliases: Option<Vec<String>>,

    /// Cooldown time in seconds for failed deployments
    pub cooldown_time: Option<u64>,

    /// Number of allowed failures before cooldown
    pub allowed_fails: Option<u32>,

    /// Most fallback model groups tried per request (LiteLLM default: 5)
    #[serde(default)]
    pub max_fallbacks: Option<usize>,

    /// Never put deployments into cooldown
    #[serde(default)]
    pub disable_cooldowns: Option<bool>,

    /// Per-error-type retry configuration
    pub allowed_fails_policy: Option<AllowedFailsPolicy>,

    /// Health check interval in seconds
    pub health_check_interval: Option<u64>,

    /// Redis host for distributed state (multi-instance deployments)
    pub redis_host: Option<String>,

    /// Redis port
    pub redis_port: Option<u16>,

    /// Redis password
    pub redis_password: Option<String>,

    /// Redis database number
    pub redis_db: Option<u32>,

    /// Content policy fallbacks (model -> fallback models on content policy violation)
    pub content_policy_fallbacks: Option<HashMap<String, Vec<String>>>,

    /// Context window fallbacks (model -> fallback models on context length exceeded)
    pub context_window_fallbacks: Option<HashMap<String, Vec<String>>>,

    // =========================================================================
    // New LiteLLM Parity Fields
    // =========================================================================
    /// Enable tag-based filtering for model selection
    pub enable_tag_filtering: Option<bool>,

    /// With several plain request tags, a deployment needs any one of them (`true`, the
    /// default) or all of them (`false`).
    #[serde(default)]
    pub tag_filtering_match_any: Option<bool>,

    /// Group models for shared caching (model_name -> group_name). Also accepts
    /// LiteLLM's list form, `[["gpt-4o", "azure-gpt-4o"], ...]`.
    #[serde(default, deserialize_with = "de_caching_groups")]
    pub caching_groups: Option<HashMap<String, String>>,

    /// HTTP client connection TTL in seconds (default: 300)
    pub client_ttl: Option<u64>,

    // =========================================================================
    // Semantic Routing Configuration
    // =========================================================================
    /// Enable semantic/intent-based routing
    pub semantic_routing: Option<SemanticRoutingConfigYaml>,

    /// Session affinity (`X-Model-Affinity` / `X-Session-Id`). On by default with Plano's
    /// defaults; `enabled: false` turns it off.
    #[serde(default)]
    pub session_affinity: Option<SessionAffinitySettings>,
}

/// `router_settings.session_affinity`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionAffinitySettings {
    /// Honour the session headers (default `true`).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Seconds a pin stays valid after it was last used (Plano's default: 600).
    #[serde(default = "default_ttl")]
    pub session_ttl_seconds: u64,
    /// Most sessions kept; the least recently used is dropped first.
    #[serde(default = "default_max_entries")]
    pub session_max_entries: usize,
    /// Route afresh on each new user turn, never inside a tool loop.
    #[serde(default)]
    pub route_on_user_only: bool,
}

fn default_true() -> bool {
    true
}
fn default_ttl() -> u64 {
    600
}
fn default_max_entries() -> usize {
    10_000
}

impl Default for SessionAffinitySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            session_ttl_seconds: default_ttl(),
            session_max_entries: default_max_entries(),
            route_on_user_only: false,
        }
    }
}

/// YAML configuration for semantic routing
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticRoutingConfigYaml {
    /// Enable semantic routing
    pub enabled: bool,

    /// Embedding provider configuration
    pub embedding: EmbeddingConfigYaml,

    /// Hybrid embedding configuration (optional)
    pub hybrid_embedding: Option<HybridEmbeddingConfigYaml>,

    /// Default similarity threshold for intent matching
    pub default_similarity_threshold: Option<f32>,

    /// Minimum confidence required for intent match
    pub min_confidence: Option<f32>,

    /// Enable complexity-based model selection
    pub use_complexity: Option<bool>,

    /// Default model when no intent matches
    pub default_model: Option<String>,

    /// Models to use for each complexity level
    pub default_by_complexity: Option<HashMap<String, String>>,
}

/// Embedding provider configuration in YAML
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingConfigYaml {
    /// Provider type: "local", "openai", "ollama", "voyage", "cohere"
    pub provider: String,

    /// Model name (e.g., "all-MiniLM-L6-v2" for local, "text-embedding-3-small" for OpenAI)
    pub model: String,

    /// API key for cloud providers (can use ${ENV_VAR} syntax)
    pub api_key: Option<String>,

    /// API base URL for custom endpoints
    pub api_base: Option<String>,

    /// Cache computed embeddings
    pub cache_embeddings: Option<bool>,

    /// Embedding cache TTL in seconds
    pub cache_ttl: Option<u64>,

    /// Number of threads for local inference
    pub num_threads: Option<usize>,
}

/// Hybrid embedding configuration in YAML
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HybridEmbeddingConfigYaml {
    /// Local provider configuration
    pub local_provider: Option<EmbeddingConfigYaml>,

    /// API provider configuration
    pub api_provider: EmbeddingConfigYaml,

    /// Hybrid strategy: "local_first", "api_first", "adaptive", "load_balance"
    pub strategy: String,

    /// For adaptive strategy: max text length for local inference
    pub local_max_length: Option<usize>,

    /// For adaptive strategy: timeout for local inference in ms
    pub local_timeout_ms: Option<u64>,

    /// For load_balance strategy: weight for local provider (0.0-1.0)
    pub local_weight: Option<f32>,
}

/// Failures of each error type a deployment may have in a minute before it is cooled
/// down. Accepts LiteLLM's names (`RateLimitErrorAllowedFails`, ...).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AllowedFailsPolicy {
    #[serde(alias = "BadRequestErrorAllowedFails")]
    pub bad_request_error: Option<u32>,
    #[serde(alias = "AuthenticationErrorAllowedFails")]
    pub auth_error: Option<u32>,
    #[serde(alias = "TimeoutErrorAllowedFails")]
    pub timeout_error: Option<u32>,
    #[serde(alias = "RateLimitErrorAllowedFails")]
    pub rate_limit_error: Option<u32>,
    #[serde(alias = "ContentPolicyViolationErrorAllowedFails")]
    pub content_policy_error: Option<u32>,
    #[serde(alias = "InternalServerErrorAllowedFails")]
    pub api_error: Option<u32>,
}

/// Retry policy. Accepts both ultrallm's form (`max_retries`, `backoff_factor`,
/// `max_backoff`) and LiteLLM's per-exception retry counts (`RateLimitErrorRetries`, ...).
/// A per-exception count, when set, replaces `num_retries` for that kind of error.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RetryPolicy {
    /// Total attempts per model (ultrallm form); prefer `router_settings.num_retries`.
    pub max_retries: Option<u32>,
    /// Exponential backoff base in seconds (default 1.0 -> 0.5s, 1s, 2s, ...).
    pub backoff_factor: Option<f64>,
    /// Upper bound for one backoff sleep, in seconds.
    pub max_backoff: Option<u64>,
    #[serde(rename = "BadRequestErrorRetries")]
    pub bad_request_error_retries: Option<u32>,
    #[serde(rename = "AuthenticationErrorRetries")]
    pub authentication_error_retries: Option<u32>,
    #[serde(rename = "TimeoutErrorRetries")]
    pub timeout_error_retries: Option<u32>,
    #[serde(rename = "RateLimitErrorRetries")]
    pub rate_limit_error_retries: Option<u32>,
    #[serde(rename = "ContentPolicyViolationErrorRetries")]
    pub content_policy_violation_error_retries: Option<u32>,
    #[serde(rename = "InternalServerErrorRetries")]
    pub internal_server_error_retries: Option<u32>,
}

/// `caching_groups` as a `model_name -> group` map, or as LiteLLM's list of model-name
/// tuples (each tuple becomes one group named after its members).
fn de_caching_groups<'de, D>(deserializer: D) -> Result<Option<HashMap<String, String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Object(_) => serde_json::from_value(value)
            .map(Some)
            .map_err(D::Error::custom),
        serde_json::Value::Array(groups) => {
            let mut map = HashMap::new();
            for group in groups {
                let members: Vec<String> = serde_json::from_value(group).map_err(|e| {
                    D::Error::custom(format!(
                        "caching_groups entries must be lists of model names: {e}"
                    ))
                })?;
                let name = members.join(",");
                for m in members {
                    map.insert(m, name.clone());
                }
            }
            Ok(Some(map))
        }
        other => Err(D::Error::custom(format!(
            "caching_groups must be a map or a list of model-name lists, got {other}"
        ))),
    }
}
