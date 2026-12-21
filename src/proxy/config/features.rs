//! Feature configuration types (metrics, caching, webhooks, rate limiting,
//! plugins, callbacks, secrets, etc.).

#[cfg(feature = "plugins")]
use crate::plugins;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Metrics configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsConfig {
    /// Primary telemetry backend type: "prometheus", "opentelemetry", "both", or "none"
    pub backend: Option<String>,

    /// Enable Prometheus metrics
    pub prometheus: Option<PrometheusConfig>,

    /// Enable OpenTelemetry
    pub opentelemetry: Option<OpenTelemetryConfig>,

    /// Custom metrics backends
    pub backends: Option<Vec<String>>,
}

/// Prometheus metrics configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrometheusConfig {
    pub enabled: bool,
    pub endpoint: Option<String>,
    pub namespace: Option<String>,
}

/// OpenTelemetry configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenTelemetryConfig {
    pub enabled: bool,
    pub endpoint: Option<String>,
    pub service_name: Option<String>,
}

/// ultrallm's own `caching:` section. LiteLLM's `litellm_settings.cache` /
/// `cache_params` are also read (see `crate::proxy::cache::settings`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachingConfig {
    /// Cache type: `memory`, `redis` or `disk` (`none` / `disabled` turn caching off)
    pub cache_type: String,

    /// Redis configuration if using Redis cache
    pub redis: Option<RedisConfig>,

    /// Default TTL for cached responses
    pub default_ttl: Option<u64>,

    /// Match similar (not only identical) requests. Needs `embedding_model`.
    /// Supported with `memory` (in-process) and `redis` (Redis Stack / RediSearch).
    pub semantic_caching: Option<bool>,

    /// Model group (a `model_name` in `model_list`) used to embed prompts for
    /// semantic caching
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding_model: Option<String>,

    /// Cosine similarity a cached prompt needs to be served (0.0 - 1.0, default 0.8)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity_threshold: Option<f64>,

    /// Prefix for every cache key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,

    /// Entry cap for the in-memory backends (default 1000)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_entries: Option<usize>,

    /// Directory for the `disk` backend
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_cache_dir: Option<String>,
}

/// Redis cache configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedisConfig {
    pub url: String,
    pub db: Option<u32>,
    pub pool_size: Option<u32>,
}

/// Webhook configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookConfig {
    pub url: String,
    pub events: Vec<String>,
    pub secret: Option<String>,
    pub headers: Option<HashMap<String, String>>,
}

/// Rate limiting configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimitConfig {
    /// Global requests per minute
    pub global_rpm: Option<u32>,

    /// Global tokens per minute
    pub global_tpm: Option<u32>,

    /// Per-user rate limits
    pub per_user: Option<UserRateLimit>,

    /// Rate limit storage backend
    pub storage: Option<String>,
}

/// Per-user rate limiting
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserRateLimit {
    pub rpm: Option<u32>,
    pub tpm: Option<u32>,
}

/// Plugin system configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginsConfig {
    /// Enable plugin system
    #[serde(default)]
    pub enabled: bool,

    /// Plugin directory path
    pub directory: Option<String>,

    /// Explicit plugin configurations (overrides auto-discovery)
    #[cfg(feature = "plugins")]
    pub plugins: Option<Vec<plugins::PluginConfig>>,

    #[cfg(not(feature = "plugins"))]
    pub plugins: Option<Vec<serde_json::Value>>,
}

// =============================================================================
// LiteLLM-Compatible Configuration Sections
// =============================================================================

/// LiteLLM settings for global proxy behavior
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LiteLLMSettings {
    /// Global request timeout in seconds
    pub request_timeout: Option<u64>,

    /// Enable verbose logging
    pub set_verbose: Option<bool>,

    /// Output logs in JSON format
    pub json_logs: Option<bool>,

    /// Drop unsupported parameters instead of erroring
    pub drop_params: Option<bool>,

    /// Number of retries on failure
    pub num_retries: Option<u32>,

    /// Success callback destinations (e.g., ["langfuse", "prometheus"])
    pub success_callback: Option<Vec<String>>,

    /// Failure callback destinations (e.g., ["sentry"])
    pub failure_callback: Option<Vec<String>>,

    /// Enable caching
    pub cache: Option<bool>,

    /// Cache parameters
    pub cache_params: Option<CacheParams>,

    /// Force IPv4 for all LLM provider requests
    pub force_ipv4: Option<bool>,

    /// Disable logging of message content (keeps metadata)
    pub turn_off_message_logging: Option<bool>,

    /// Redact API key information from logs and callbacks
    pub redact_user_api_key_info: Option<bool>,

    /// Callbacks that receive both successful and failed requests (LiteLLM's
    /// `litellm_settings.callbacks`, e.g. ["otel", "prometheus"])
    #[serde(default)]
    pub callbacks: Option<Vec<String>>,
}

/// `litellm_settings.cache_params`, as documented at
/// <https://docs.litellm.ai/docs/proxy/caching>. Keys ultrallm does not act on are
/// collected in `other` and reported at startup.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CacheParams {
    /// `local`, `redis`, `redis-semantic`, `qdrant-semantic`, `s3` or `disk`
    #[serde(rename = "type")]
    pub cache_type: Option<String>,

    /// `default_on` (default) or `default_off` (cache only when the request sends
    /// `cache: {"use-cache": true}`)
    pub mode: Option<String>,

    /// TTL in seconds for stored responses
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub ttl: Option<u64>,

    /// TTL for the `local` backend (overrides `ttl`)
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub default_in_memory_ttl: Option<u64>,

    /// TTL for the Redis backends (overrides `ttl`)
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub default_in_redis_ttl: Option<u64>,

    /// Redis host
    pub host: Option<String>,

    /// Redis port (a number or a numeric string)
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub port: Option<u64>,

    /// Redis password
    pub password: Option<String>,

    /// Redis username (ACL)
    pub username: Option<String>,

    /// Full Redis URL (`redis://` or `rediss://`); used instead of host/port
    #[serde(alias = "redis_url")]
    pub url: Option<String>,

    /// Use TLS (`rediss://`) when building the URL from host/port
    pub ssl: Option<bool>,

    /// Namespace for cache keys
    pub namespace: Option<String>,

    /// Call types to cache (LiteLLM names, e.g. `acompletion`)
    pub supported_call_types: Option<Vec<String>>,

    /// `key` (default) or `team`: which caller identity partitions the exact cache
    pub exact_cache_scope: Option<String>,

    /// Skip the cache for requests with more than this many messages
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub max_messages: Option<u64>,

    /// Similarity threshold for semantic caching (0.0 - 1.0)
    pub similarity_threshold: Option<f64>,

    /// Embedding model group for `redis-semantic`
    pub redis_semantic_cache_embedding_model: Option<String>,

    /// RediSearch index name for `redis-semantic`
    pub redis_semantic_cache_index_name: Option<String>,

    /// Qdrant REST URL for `qdrant-semantic` (e.g. `http://localhost:6333`)
    pub qdrant_api_base: Option<String>,

    /// Qdrant API key
    pub qdrant_api_key: Option<String>,

    /// Qdrant collection for `qdrant-semantic`
    pub qdrant_collection_name: Option<String>,

    /// Embedding model group for `qdrant-semantic`
    pub qdrant_semantic_cache_embedding_model: Option<String>,

    /// Vector size of the Qdrant collection (default: the embedding's length)
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub qdrant_semantic_cache_vector_size: Option<u64>,

    /// S3 bucket for `s3`
    pub s3_bucket_name: Option<String>,

    /// S3 region (default `us-east-1`)
    pub s3_region_name: Option<String>,

    /// S3-compatible endpoint (MinIO, R2, ...); path-style addressing is used
    pub s3_endpoint_url: Option<String>,

    /// S3 access key id (default: `AWS_ACCESS_KEY_ID`)
    pub s3_aws_access_key_id: Option<String>,

    /// S3 secret key (default: `AWS_SECRET_ACCESS_KEY`)
    pub s3_aws_secret_access_key: Option<String>,

    /// S3 session token (default: `AWS_SESSION_TOKEN`)
    pub s3_aws_session_token: Option<String>,

    /// Key prefix inside the bucket
    pub s3_path: Option<String>,

    /// Directory for the `disk` backend
    pub disk_cache_dir: Option<String>,

    /// Every other key (reported as ignored at startup)
    #[serde(flatten)]
    pub other: HashMap<String, serde_json::Value>,
}

/// Accept an unsigned integer given as a number or a numeric string
/// (`port: os.environ/REDIS_PORT` resolves to either).
fn de_opt_u64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    match Option::<serde_json::Value>::deserialize(deserializer)? {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Number(n)) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
            .map(Some)
            .ok_or_else(|| D::Error::custom(format!("expected a non-negative number, got {n}"))),
        Some(serde_json::Value::String(s)) => s
            .trim()
            .parse::<u64>()
            .map(Some)
            .map_err(|_| D::Error::custom(format!("expected a number, got {s:?}"))),
        Some(other) => Err(D::Error::custom(format!("expected a number, got {other}"))),
    }
}

/// General settings (LiteLLM proxy compatibility)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GeneralSettings {
    /// Master API key for admin operations (should start with "sk-")
    pub master_key: Option<String>,

    /// Database connection URL
    pub database_url: Option<String>,

    /// Database connection pool limit
    pub database_connection_pool_limit: Option<u32>,

    /// Database connection timeout in seconds
    pub database_connection_timeout: Option<u64>,

    /// Maximum parallel requests globally
    pub max_parallel_requests: Option<u32>,

    /// Alerting destinations (e.g., ["slack", "email"])
    pub alerting: Option<Vec<String>>,

    /// Alert threshold percentage
    pub alerting_threshold: Option<u32>,

    /// Custom pricing file path
    pub custom_pricing: Option<String>,

    /// Batch write spend updates interval in seconds
    pub proxy_batch_write_at: Option<u64>,

    // =========================================================================
    // New LiteLLM Parity Fields
    // =========================================================================
    /// Default model for chat completions when not specified
    pub completion_model: Option<String>,

    /// Default model for embeddings when not specified
    pub embedding_model: Option<String>,

    /// Default model for moderations when not specified
    pub moderation_model: Option<String>,

    /// Default model for image generation when not specified
    pub image_generation_model: Option<String>,

    /// Maximum request body size in MB (default: 100)
    pub max_request_size_mb: Option<u32>,

    /// Maximum response size in MB (default: 100)
    pub max_response_size_mb: Option<u32>,

    /// Enable background health monitoring of model deployments
    pub background_health_checks: Option<bool>,

    /// Health check interval in seconds (default: 60)
    pub health_check_interval: Option<u64>,

    /// Show rate limit details in health checks
    pub health_check_details: Option<bool>,

    /// Disable writing spend logs to database
    pub disable_spend_logs: Option<bool>,

    /// Disable all spend updates (logs + aggregates)
    pub disable_spend_updates: Option<bool>,

    /// Delete request logs older than this (`30d`, `24h`, `1w`, `1mo`). Unset: keep
    /// them until the operator deletes them. See `proxy::database::retention`.
    #[serde(default)]
    pub maximum_spend_logs_retention_period: Option<String>,

    /// Time between retention sweeps (default `1d`).
    #[serde(default)]
    pub maximum_spend_logs_retention_interval: Option<String>,

    /// Routes allowed for non-admin users (if set, only these routes accessible)
    pub allowed_routes: Option<Vec<String>>,

    /// Routes restricted to admin users only
    pub admin_only_routes: Option<Vec<String>>,

    /// Restrict admin UI access to admins only ("all" or "admin")
    pub ui_access_mode: Option<String>,

    /// Custom pass-through endpoints
    pub pass_through_endpoints: Option<Vec<PassThroughEndpoint>>,
}

/// Pass-through endpoint configuration (`general_settings.pass_through_endpoints`,
/// LiteLLM-compatible). See docs/PASS_THROUGH.md.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PassThroughEndpoint {
    /// Path the endpoint is served at on the proxy (e.g. "/v1/rerank-custom")
    pub path: String,

    /// Target URL requests are forwarded to
    pub target: String,

    /// HTTP methods allowed (GET, POST, etc.); all methods when unset
    pub methods: Option<Vec<String>>,

    /// Client headers to forward: `true` forwards all of them (LiteLLM), a list forwards
    /// only the named ones. Unset/`false`: only `headers` and `x-pass-*` headers are sent.
    pub forward_headers: Option<ForwardHeaders>,

    /// Headers added to every forwarded request (e.g. the target's API key)
    pub headers: Option<HashMap<String, String>>,

    /// LiteLLM `auth`: require a valid proxy key. ultrallm defaults to `true`; set
    /// `auth: false` to forward unauthenticated requests.
    pub auth: Option<bool>,

    /// Older ultrallm name for `auth`, used when `auth` is unset
    pub require_auth: Option<bool>,

    /// Also serve and forward sub-paths (`<path>/...` -> `<target>/...`)
    pub include_subpath: Option<bool>,

    /// Upstream timeout in seconds (default 600)
    pub timeout: Option<f64>,

    /// Query parameters added to the target URL unless the client sends them
    pub default_query_params: Option<HashMap<String, serde_json::Value>>,
}

impl PassThroughEndpoint {
    /// Whether a valid proxy key is required (default: yes).
    pub fn requires_auth(&self) -> bool {
        self.auth.or(self.require_auth).unwrap_or(true)
    }
}

/// `forward_headers` of a pass-through endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ForwardHeaders {
    /// LiteLLM form: `true` forwards every client header
    All(bool),
    /// Forward only these client headers
    Only(Vec<String>),
}

/// Guardrail configuration (LiteLLM compatible)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailConfig {
    /// Guardrail name/identifier
    pub guardrail_name: String,

    /// LiteLLM params for the guardrail
    pub litellm_params: GuardrailParams,
}

/// Guardrail parameters
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailParams {
    /// Guardrail type: "openai_moderation", "lakera", "azure_content_safety", "presidio", etc.
    pub guardrail: String,

    /// Execution mode: "pre_call", "post_call", "during_call", "logging_only", or a
    /// list of them (`mode: [pre_call, post_call]`). Defaults to `pre_call`.
    #[serde(default)]
    pub mode: GuardrailModeSpec,

    /// Enable by default for all requests
    #[serde(default)]
    pub default_on: bool,

    /// API key for third-party guardrails
    pub api_key: Option<String>,

    /// Custom endpoint for guardrail API
    pub api_base: Option<String>,

    /// Categories to check (for moderation APIs)
    pub categories: Option<Vec<String>>,

    /// Confidence/severity threshold
    pub threshold: Option<f64>,

    /// Provider-specific additional parameters
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

/// `mode` of a guardrail: one mode or a list (LiteLLM accepts both).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum GuardrailModeSpec {
    One(String),
    Many(Vec<String>),
}

impl Default for GuardrailModeSpec {
    fn default() -> Self {
        Self::One("pre_call".to_string())
    }
}

impl GuardrailModeSpec {
    /// The parsed modes; an unknown or empty mode is an error.
    pub fn modes(&self) -> anyhow::Result<Vec<crate::proxy::guardrails::GuardrailMode>> {
        let raw: Vec<&str> = match self {
            Self::One(m) => vec![m.as_str()],
            Self::Many(ms) => ms.iter().map(String::as_str).collect(),
        };
        if raw.is_empty() {
            anyhow::bail!("`mode` is empty");
        }
        let mut out = Vec::new();
        for m in raw {
            let mode = crate::proxy::guardrails::GuardrailMode::parse(m).ok_or_else(|| {
                anyhow::anyhow!(
                    "unknown mode '{m}' (pre_call, during_call, post_call, logging_only)"
                )
            })?;
            if !out.contains(&mode) {
                out.push(mode);
            }
        }
        Ok(out)
    }
}

/// Callbacks configuration
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CallbacksConfig {
    /// Langfuse callback configuration
    pub langfuse: Option<LangfuseConfig>,

    /// LangSmith callback configuration
    pub langsmith: Option<LangSmithConfig>,

    /// OpenTelemetry callback configuration
    pub opentelemetry: Option<OTelCallbackConfig>,

    /// Custom webhook callbacks
    pub webhooks: Option<Vec<WebhookCallbackConfig>>,

    /// Datadog APM configuration
    pub datadog: Option<DatadogConfig>,

    /// Sentry error tracking configuration
    pub sentry: Option<SentryConfig>,
}

/// Langfuse callback configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LangfuseConfig {
    /// Enable Langfuse
    #[serde(default)]
    pub enabled: bool,

    /// Langfuse public key
    pub public_key: Option<String>,

    /// Langfuse secret key
    pub secret_key: Option<String>,

    /// Langfuse host (default: https://cloud.langfuse.com)
    pub host: Option<String>,

    /// Batch size for event submission
    pub batch_size: Option<usize>,

    /// Flush interval in milliseconds
    pub flush_interval_ms: Option<u64>,
}

/// LangSmith callback configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LangSmithConfig {
    /// Enable LangSmith
    #[serde(default)]
    pub enabled: bool,

    /// LangSmith API key (starts with lsv2_)
    pub api_key: Option<String>,

    /// LangSmith API URL (default: https://api.smith.langchain.com)
    pub api_url: Option<String>,

    /// Project name for organizing runs
    pub project_name: Option<String>,

    /// Batch size for run submission
    pub batch_size: Option<usize>,

    /// Flush interval in milliseconds
    pub flush_interval_ms: Option<u64>,
}

/// OpenTelemetry callback configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OTelCallbackConfig {
    /// Enable OpenTelemetry
    #[serde(default)]
    pub enabled: bool,

    /// Exporter type: "otlp_grpc", "otlp_http", "jaeger", "zipkin"
    pub exporter: Option<String>,

    /// Exporter endpoint
    pub endpoint: Option<String>,

    /// Service name
    pub service_name: Option<String>,

    /// Additional headers
    pub headers: Option<HashMap<String, String>>,
}

/// Webhook callback configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookCallbackConfig {
    /// Webhook URL
    pub url: String,

    /// Events to trigger on
    pub events: Vec<String>,

    /// HMAC secret for signature verification
    pub secret: Option<String>,

    /// Additional headers
    pub headers: Option<HashMap<String, String>>,
}

/// Datadog APM configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatadogConfig {
    /// Enable Datadog integration
    #[serde(default)]
    pub enabled: bool,

    /// Datadog API key
    pub api_key: Option<String>,

    /// Datadog site (datadoghq.com, datadoghq.eu, etc.)
    pub site: Option<String>,

    /// Service name for traces
    pub service_name: Option<String>,

    /// Environment tag (e.g., "production", "staging")
    pub env: Option<String>,

    /// Version tag
    pub version: Option<String>,

    /// Batch size for sending spans (default: 100)
    pub batch_size: Option<usize>,
}

/// Sentry error tracking configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SentryConfig {
    /// Enable Sentry integration
    #[serde(default)]
    pub enabled: bool,

    /// Sentry DSN (Data Source Name)
    pub dsn: Option<String>,

    /// Environment name
    pub environment: Option<String>,

    /// Release version
    pub release: Option<String>,

    /// Sample rate for transactions (0.0 to 1.0)
    pub sample_rate: Option<f64>,

    /// Traces sample rate (0.0 to 1.0)
    pub traces_sample_rate: Option<f64>,
}

/// Secrets management configuration
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SecretsConfig {
    /// Cache TTL for secrets in seconds
    pub cache_ttl: Option<u64>,

    /// Secret refresh configuration
    pub refresh: Option<SecretRefreshConfig>,

    /// Secret provider configurations
    pub providers: Option<Vec<SecretProviderConfig>>,
}

/// Secret refresh configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretRefreshConfig {
    /// Enable automatic refresh
    #[serde(default)]
    pub enabled: bool,

    /// Refresh interval in seconds
    pub interval: Option<u64>,
}

/// Secret provider configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretProviderConfig {
    /// Provider type: "vault", "aws", "azure", "gcp", "env"
    #[serde(rename = "type")]
    pub provider_type: String,

    /// Enable this provider
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Provider-specific configuration
    #[serde(flatten)]
    pub config: HashMap<String, serde_json::Value>,
}

fn default_true() -> bool {
    true
}

/// Semantic caching configuration
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SemanticCachingConfig {
    /// Enable semantic caching
    #[serde(default)]
    pub enabled: bool,

    /// Similarity threshold (0.0 - 1.0, higher = more strict)
    pub similarity_threshold: Option<f64>,

    /// Embedding provider: "openai", "voyage", "cohere", "ollama"
    pub embedding_provider: Option<String>,

    /// Embedding model name
    pub embedding_model: Option<String>,

    /// API key for embedding provider
    pub embedding_api_key: Option<String>,

    /// Maximum cache entries
    pub max_entries: Option<u64>,
}
