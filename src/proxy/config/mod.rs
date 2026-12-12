//! Proxy configuration management
//!
//! Handles YAML configuration parsing and validation for the proxy server.
//! Maintains compatibility with LiteLLM configuration format.

pub mod auth;
pub mod database;
pub mod features;
pub mod model;
pub mod security;
pub mod server;

// Re-export all public types so they remain accessible as `crate::proxy::config::TypeName`.
pub use auth::{AuthConfig, OidcConfig, SamlConfig, SsoConfig};
pub use database::{DatabaseConfig, PoolConfig};
pub use features::{
    CacheParams, CachingConfig, CallbacksConfig, DatadogConfig, GeneralSettings, GuardrailConfig,
    GuardrailParams, LangSmithConfig, LangfuseConfig, LiteLLMSettings, MetricsConfig,
    OTelCallbackConfig, OpenTelemetryConfig, PassThroughEndpoint, PluginsConfig, PrometheusConfig,
    RateLimitConfig, RedisConfig, SecretProviderConfig, SecretRefreshConfig, SecretsConfig,
    SemanticCachingConfig, SentryConfig, UserRateLimit, WebhookCallbackConfig, WebhookConfig,
};
pub use model::{
    AllowedFailsPolicy, EmbeddingConfigYaml, HybridEmbeddingConfigYaml, LiteLLMParams, ModelConfig,
    ModelInfo, RetryPolicy, RouterSettings, SemanticRoutingConfigYaml,
};
pub use security::{AuditConfig, SecurityConfig};
pub use server::{ServerConfig, SslConfig};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Main proxy configuration structure (LiteLLM compatible)
///
/// This configuration supports both pure LiteLLM configs and UltraLLM-extended configs.
/// UltraLLM-specific sections use the `ultrallm_` prefix and are optional.
/// For backward compatibility, non-prefixed names (database, server, auth) are also accepted.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyConfig {
    // ==========================================================================
    // LiteLLM-Compatible Top-Level Sections
    // ==========================================================================
    /// Model router configuration (LiteLLM: model_list)
    pub model_list: Vec<ModelConfig>,

    /// LiteLLM settings for global proxy behavior
    #[serde(default)]
    pub litellm_settings: Option<LiteLLMSettings>,

    /// General settings (LiteLLM proxy compatibility)
    #[serde(default)]
    pub general_settings: Option<GeneralSettings>,

    /// Router settings (LiteLLM: router_settings)
    pub router_settings: Option<RouterSettings>,

    /// Guardrails configuration (LiteLLM: guardrails)
    pub guardrails: Option<Vec<GuardrailConfig>>,

    /// Callbacks configuration
    pub callbacks: Option<CallbacksConfig>,

    /// Bucket logging configuration (S3/GCS audit logs)
    pub bucket_logging: Option<crate::proxy::logging::BucketLoggingConfig>,

    /// Secrets management configuration
    pub secrets: Option<SecretsConfig>,

    // ==========================================================================
    // UltraLLM-Specific Sections (extended functionality)
    // All UltraLLM sections are OPTIONAL with sensible defaults.
    // They use the `ultrallm_` prefix, with aliases for backward compatibility.
    // ==========================================================================
    /// Database configuration (UltraLLM extension)
    /// Optional - defaults to SQLite in-memory if not specified.
    /// LiteLLM users can use general_settings.database_url instead.
    #[serde(default, alias = "database")]
    pub ultrallm_database: Option<DatabaseConfig>,

    /// Server configuration (UltraLLM extension)
    /// Optional - defaults to 0.0.0.0:4000.
    /// LiteLLM users can use CLI flags (--host, --port) instead.
    #[serde(default, alias = "server")]
    pub ultrallm_server: Option<ServerConfig>,

    /// Authentication configuration (UltraLLM extension)
    /// Optional - JWT secret auto-generated, master_key from general_settings or env.
    /// LiteLLM users can use general_settings.master_key instead.
    #[serde(default, alias = "auth")]
    pub ultrallm_auth: Option<AuthConfig>,

    /// Metrics configuration
    pub metrics: Option<MetricsConfig>,

    /// Caching configuration (enhanced with semantic caching)
    pub caching: Option<CachingConfig>,

    /// Webhook configuration (legacy, prefer callbacks section)
    pub webhooks: Option<Vec<WebhookConfig>>,

    /// Rate limiting configuration
    pub rate_limiting: Option<RateLimitConfig>,

    /// Plugin system configuration (UltraLLM extension)
    #[serde(default, alias = "plugins")]
    pub ultrallm_plugins: Option<PluginsConfig>,

    /// SSO configuration (UltraLLM extension, can be set at top level or in auth section)
    #[serde(default, alias = "sso")]
    pub ultrallm_sso: Option<SsoConfig>,

    /// Security / trust controls: air-gap (offline), FIPS, audit lineage (UltraLLM).
    #[serde(default, alias = "security")]
    pub ultrallm_security: Option<SecurityConfig>,
}

impl ProxyConfig {
    /// Load configuration from YAML file with environment variable substitution
    pub async fn from_file(path: &str) -> Result<Self> {
        let content = tokio::fs::read_to_string(path).await?;
        let expanded_content = Self::expand_env_vars(&content)?;
        let mut config: ProxyConfig = serde_saphyr::from_str(&expanded_content)?;
        // Resolve fills defaults and applies overrides
        config.resolve()?;
        config.validate()?;
        Ok(config)
    }

    /// Load configuration from YAML string with environment variable substitution
    pub fn from_yaml(yaml: &str) -> Result<Self> {
        let expanded_content = Self::expand_env_vars(yaml)?;
        let mut config: ProxyConfig = serde_saphyr::from_str(&expanded_content)?;
        // Resolve fills defaults and applies overrides
        config.resolve()?;
        config.validate()?;
        Ok(config)
    }

    /// Load configuration from environment variables only (for containerized deployments)
    pub fn from_env() -> Result<Self> {
        let mut config = Self::default_dev(); // Start with sensible defaults

        // Database configuration (using ultrallm_ prefixed fields)
        if let Ok(db_url) =
            std::env::var("DATABASE_URL").or_else(|_| std::env::var("LITELLM_DATABASE_URL"))
        {
            if let Some(ref mut db) = config.ultrallm_database {
                db.url = db_url.clone();
                // Auto-detect database type from URL
                if db_url.starts_with("postgres") {
                    db.db_type = "postgres".to_string();
                } else if db_url.starts_with("sqlite") {
                    db.db_type = "sqlite".to_string();
                }
            }
        }

        if let Ok(db_type) = std::env::var("DB_TYPE") {
            if let Some(ref mut db) = config.ultrallm_database {
                db.db_type = db_type;
            }
        }

        // Server configuration
        if let Ok(host) = std::env::var("HOST")
            .or_else(|_| std::env::var("LITELLM_HOST"))
            .or_else(|_| std::env::var("SERVER_HOST"))
        {
            if let Some(ref mut server) = config.ultrallm_server {
                server.host = host;
            }
        }

        if let Ok(port) = std::env::var("PORT")
            .or_else(|_| std::env::var("LITELLM_PORT"))
            .or_else(|_| std::env::var("SERVER_PORT"))
        {
            if let Some(ref mut server) = config.ultrallm_server {
                server.port = port.parse()?;
            }
        }

        if let Ok(enable_cors) = std::env::var("ENABLE_CORS") {
            if let Some(ref mut server) = config.ultrallm_server {
                server.enable_cors = Some(enable_cors.parse()?);
            }
        }

        if let Ok(enable_swagger) = std::env::var("ENABLE_SWAGGER") {
            if let Some(ref mut server) = config.ultrallm_server {
                server.enable_swagger = Some(enable_swagger.parse()?);
            }
        }

        // Authentication configuration
        if let Ok(jwt_secret) = std::env::var("JWT_SECRET") {
            if let Some(ref mut auth) = config.ultrallm_auth {
                auth.jwt_secret = jwt_secret;
            }
        }

        if let Ok(master_key) =
            std::env::var("MASTER_KEY").or_else(|_| std::env::var("LITELLM_MASTER_KEY"))
        {
            if let Some(ref mut auth) = config.ultrallm_auth {
                auth.master_key = Some(master_key);
            }
        }

        if let Ok(token_expiry) = std::env::var("TOKEN_EXPIRY") {
            if let Some(ref mut auth) = config.ultrallm_auth {
                auth.token_expiry = Some(token_expiry.parse()?);
            }
        }

        // Redis caching configuration
        if let Ok(redis_url) = std::env::var("REDIS_URL") {
            if config.caching.is_none() {
                config.caching = Some(CachingConfig {
                    cache_type: "redis".to_string(),
                    redis: Some(RedisConfig {
                        url: redis_url,
                        db: None,
                        pool_size: None,
                    }),
                    default_ttl: Some(300),
                    semantic_caching: Some(false),
                });
            } else if let Some(ref mut caching) = config.caching {
                caching.cache_type = "redis".to_string();
                caching.redis = Some(RedisConfig {
                    url: redis_url,
                    db: None,
                    pool_size: None,
                });
            }
        }

        // Prometheus metrics
        if let Ok(prometheus_enabled) = std::env::var("PROMETHEUS_ENABLED") {
            if let Some(ref mut metrics) = config.metrics {
                if let Some(ref mut prom) = metrics.prometheus {
                    prom.enabled = prometheus_enabled.parse()?;
                }
            }
        }

        config.validate()?;
        Ok(config)
    }

    /// Expand environment variables in supported formats:
    /// - LiteLLM format: os.environ/VAR_NAME
    /// - Shell format: ${VAR_NAME}
    /// - Shell format with default: ${VAR_NAME:-default}
    fn expand_env_vars(content: &str) -> Result<String> {
        fn replace_captures<F>(content: &str, re: &regex::Regex, mut f: F) -> Result<String>
        where
            F: FnMut(&regex::Captures) -> Result<String>,
        {
            let mut out = String::with_capacity(content.len());
            let mut last = 0;
            for caps in re.captures_iter(content) {
                let mat = caps.get(0).ok_or_else(|| {
                    anyhow::anyhow!("Invalid capture group while expanding env vars")
                })?;
                out.push_str(&content[last..mat.start()]);
                out.push_str(&f(&caps)?);
                last = mat.end();
            }
            out.push_str(&content[last..]);
            Ok(out)
        }

        // Compile once for all lines.
        let litellm_re = regex::Regex::new(r"os\.environ/([A-Za-z_][A-Za-z0-9_]*)")?;
        let shell_re = regex::Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-([^}]*))?\}")?;

        // Apply substitution line-by-line so fully-commented YAML lines are
        // left untouched (common in sample configs).
        let mut expanded_lines = Vec::new();
        for line in content.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with('#') {
                expanded_lines.push(line.to_string());
                continue;
            }

            let expanded_litellm = replace_captures(line, &litellm_re, |caps| {
                let var_name = caps
                    .get(1)
                    .ok_or_else(|| anyhow::anyhow!("Missing environment variable name"))?
                    .as_str();
                std::env::var(var_name).map_err(|_| {
                    anyhow::anyhow!(
                        "Environment variable {} not found (referenced as os.environ/{})",
                        var_name,
                        var_name
                    )
                })
            })?;

            let expanded_shell = replace_captures(&expanded_litellm, &shell_re, |caps| {
                let var_name = caps
                    .get(1)
                    .ok_or_else(|| anyhow::anyhow!("Missing environment variable name"))?
                    .as_str();
                let default = caps.get(2).map(|m| m.as_str());

                match std::env::var(var_name) {
                    Ok(value) => Ok(value),
                    Err(_) => {
                        if let Some(default_value) = default {
                            Ok(default_value.to_string())
                        } else {
                            Err(anyhow::anyhow!(
                                "Environment variable {} not found (referenced as ${{{}}})",
                                var_name,
                                var_name
                            ))
                        }
                    }
                }
            })?;

            expanded_lines.push(expanded_shell);
        }

        Ok(expanded_lines.join("\n"))
    }

    /// Apply environment variable overrides to configuration
    ///
    /// Environment variable precedence (highest to lowest):
    /// - Standard names: MASTER_KEY, DATABASE_URL, HOST, PORT
    /// - LiteLLM names: LITELLM_MASTER_KEY, LITELLM_DATABASE_URL, LITELLM_HOST, LITELLM_PORT
    /// - UltraLLM names (deprecated): ULTRALLM_MASTER_KEY, SERVER_HOST, SERVER_PORT
    fn apply_env_overrides(&mut self) -> Result<()> {
        // Helper to get env var with fallbacks and deprecation warnings
        fn get_env_with_fallback(
            primary: &str,
            fallbacks: &[&str],
            deprecated: &[&str],
        ) -> Option<String> {
            // Try primary
            if let Ok(val) = std::env::var(primary) {
                return Some(val);
            }
            // Try fallbacks
            for fb in fallbacks {
                if let Ok(val) = std::env::var(fb) {
                    return Some(val);
                }
            }
            // Try deprecated (with warning)
            for dep in deprecated {
                if let Ok(val) = std::env::var(dep) {
                    tracing::warn!("{} is deprecated. Use {} instead.", dep, primary);
                    return Some(val);
                }
            }
            None
        }

        // Ensure sections exist
        if self.ultrallm_database.is_none() {
            self.ultrallm_database = Some(DatabaseConfig::default());
        }
        if self.ultrallm_server.is_none() {
            self.ultrallm_server = Some(ServerConfig::default());
        }
        if self.ultrallm_auth.is_none() {
            self.ultrallm_auth = Some(AuthConfig::default());
        }

        // Database URL: DATABASE_URL > LITELLM_DATABASE_URL
        if let Some(db_url) = get_env_with_fallback("DATABASE_URL", &["LITELLM_DATABASE_URL"], &[])
        {
            if let Some(ref mut db) = self.ultrallm_database {
                db.url = db_url.clone();
                // Auto-detect database type from URL
                if db_url.starts_with("postgres") {
                    db.db_type = "postgres".to_string();
                } else if db_url.starts_with("sqlite") {
                    db.db_type = "sqlite".to_string();
                }
            }
        }

        if let Ok(db_type) = std::env::var("DB_TYPE") {
            if let Some(ref mut db) = self.ultrallm_database {
                db.db_type = db_type;
            }
        }

        // Server host: HOST > LITELLM_HOST > SERVER_HOST (deprecated)
        if let Some(host) =
            get_env_with_fallback("HOST", &["LITELLM_HOST"], &["SERVER_HOST", "ULTRALLM_HOST"])
        {
            if let Some(ref mut server) = self.ultrallm_server {
                server.host = host;
            }
        }

        // Server port: PORT > LITELLM_PORT > SERVER_PORT (deprecated)
        if let Some(port_str) =
            get_env_with_fallback("PORT", &["LITELLM_PORT"], &["SERVER_PORT", "ULTRALLM_PORT"])
        {
            if let Some(ref mut server) = self.ultrallm_server {
                server.port = port_str.parse()?;
            }
        }

        if let Ok(enable_cors) = std::env::var("ENABLE_CORS") {
            if let Some(ref mut server) = self.ultrallm_server {
                server.enable_cors = Some(enable_cors.parse()?);
            }
        }

        // JWT secret
        if let Ok(jwt_secret) = std::env::var("JWT_SECRET") {
            if let Some(ref mut auth) = self.ultrallm_auth {
                auth.jwt_secret = jwt_secret;
            }
        }

        // Master key: MASTER_KEY > LITELLM_MASTER_KEY > ULTRALLM_MASTER_KEY (deprecated)
        if let Some(master_key) = get_env_with_fallback(
            "MASTER_KEY",
            &["LITELLM_MASTER_KEY"],
            &["ULTRALLM_MASTER_KEY"],
        ) {
            if let Some(ref mut auth) = self.ultrallm_auth {
                auth.master_key = Some(master_key);
            }
        }

        // First user admin setting
        if let Ok(first_user_admin) = std::env::var("ULTRALLM_FIRST_USER_ADMIN") {
            if let Some(ref mut auth) = self.ultrallm_auth {
                auth.first_user_is_admin = Some(
                    first_user_admin.eq_ignore_ascii_case("true")
                        || first_user_admin.eq_ignore_ascii_case("1")
                        || first_user_admin.eq_ignore_ascii_case("yes"),
                );
            }
        }

        // Redis override
        if let Ok(redis_url) = std::env::var("REDIS_URL") {
            if self.caching.is_none() {
                self.caching = Some(CachingConfig {
                    cache_type: "redis".to_string(),
                    redis: Some(RedisConfig {
                        url: redis_url,
                        db: None,
                        pool_size: None,
                    }),
                    default_ttl: Some(300),
                    semantic_caching: Some(false),
                });
            } else if let Some(ref mut caching) = self.caching {
                caching.cache_type = "redis".to_string();
                if caching.redis.is_none() {
                    caching.redis = Some(RedisConfig {
                        url: redis_url,
                        db: None,
                        pool_size: None,
                    });
                } else if let Some(ref mut redis) = caching.redis {
                    redis.url = redis_url;
                }
            }
        }

        Ok(())
    }

    /// Validate configuration (should be called after resolve())
    pub fn validate(&self) -> Result<()> {
        // Get resolved configs using accessor methods
        let database = self.database();
        let server = self.server();
        let auth = self.auth();

        // Validate database configuration
        if database.url.is_empty() {
            return Err(anyhow::anyhow!("Database URL cannot be empty"));
        }

        // Validate server configuration
        if server.port == 0 {
            return Err(anyhow::anyhow!("Server port must be greater than 0"));
        }

        // Validate authentication configuration
        if auth.jwt_secret.is_empty() {
            return Err(anyhow::anyhow!("JWT secret cannot be empty"));
        }

        // Security: Require minimum JWT secret length for production security
        const MIN_JWT_SECRET_LENGTH: usize = 32;
        if auth.jwt_secret.len() < MIN_JWT_SECRET_LENGTH {
            return Err(anyhow::anyhow!(
                "JWT secret must be at least {} characters for security. Current length: {}",
                MIN_JWT_SECRET_LENGTH,
                auth.jwt_secret.len()
            ));
        }

        // SECURITY: Reject known weak secrets unless explicitly allowed
        let weak_secrets = [
            "dev-secret-change-in-production",
            "dev-only",
            "secret",
            "jwt-secret",
            "change-me",
            "insecure",
            "test",
        ];
        let allow_insecure = std::env::var("ALLOW_INSECURE_SECRETS")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);

        if weak_secrets
            .iter()
            .any(|s| auth.jwt_secret.to_lowercase().contains(s))
        {
            if allow_insecure {
                tracing::warn!(
                    "JWT secret contains a weak/default value. This is INSECURE and should never \
                     be used in production! Set ALLOW_INSECURE_SECRETS=false and use a strong secret."
                );
            } else {
                return Err(anyhow::anyhow!(
                    "JWT secret contains a weak/default value ('{}...'). \
                     Use a cryptographically random secret: openssl rand -base64 32. \
                     To override (NOT for production): set ALLOW_INSECURE_SECRETS=true",
                    &auth.jwt_secret[..auth.jwt_secret.len().min(10)]
                ));
            }
        }

        // Validate master key if provided
        if let Some(ref master_key) = auth.master_key {
            const MIN_MASTER_KEY_LENGTH: usize = 32;
            if master_key.len() < MIN_MASTER_KEY_LENGTH {
                return Err(anyhow::anyhow!(
                    "Master key must be at least {} characters for security. Current length: {}",
                    MIN_MASTER_KEY_LENGTH,
                    master_key.len()
                ));
            }

            // SECURITY: Reject known weak master keys unless explicitly allowed
            if master_key.to_lowercase().contains("dev")
                || master_key.to_lowercase().contains("test")
                || master_key.to_lowercase().contains("change")
            {
                if allow_insecure {
                    tracing::warn!(
                        "Master key contains a development/test value. This is INSECURE! \
                         Use a cryptographically random key in production."
                    );
                } else {
                    return Err(anyhow::anyhow!(
                        "Master key contains a weak/development value. \
                         Generate a secure key: echo \"sk-$(openssl rand -base64 24)\". \
                         To override (NOT for production): set ALLOW_INSECURE_SECRETS=true"
                    ));
                }
            }
        }

        // Validate models
        if self.model_list.is_empty() {
            return Err(anyhow::anyhow!("At least one model must be configured"));
        }

        for model in &self.model_list {
            if model.model_name.is_empty() {
                return Err(anyhow::anyhow!("Model name cannot be empty"));
            }
            if model.litellm_params.model.is_empty() {
                return Err(anyhow::anyhow!("LiteLLM model parameter cannot be empty"));
            }
        }

        Ok(())
    }

    /// Get default configuration for development
    pub fn default_dev() -> Self {
        Self {
            // LiteLLM-compatible sections
            model_list: vec![ModelConfig {
                model_name: "gpt-3.5-turbo".to_string(),
                litellm_params: LiteLLMParams {
                    model: "openai/gpt-3.5-turbo".to_string(),
                    api_key: None,
                    api_base: None,
                    api_version: None,
                    rpm: None,
                    tpm: None,
                    order: None,
                    timeout: None,
                    stream_timeout: None,
                    weight: None,
                    aws_access_key_id: None,
                    aws_secret_access_key: None,
                    aws_region_name: None,
                    aws_session_token: None,
                    vertex_project: None,
                    vertex_location: None,
                    additional_params: HashMap::new(),
                },
                model_info: Some(ModelInfo {
                    max_tokens: Some(4096),
                    input_cost_per_token: Some(0.0015),
                    output_cost_per_token: Some(0.002),
                    supports_streaming: Some(true),
                    supports_function_calling: Some(true),
                    supports_vision: Some(false),
                }),
                rpm: Some(1000),
                tpm: Some(10000),
                tags: None,
            }],
            litellm_settings: Some(LiteLLMSettings {
                request_timeout: Some(600),
                set_verbose: Some(false),
                json_logs: Some(false),
                drop_params: Some(true),
                num_retries: Some(2),
                success_callback: None,
                failure_callback: None,
                default_fallbacks: None,
                context_window_fallbacks: None,
                cache: Some(false),
                cache_params: None,
                force_ipv4: None,
                turn_off_message_logging: None,
                redact_user_api_key_info: None,
                callbacks: None,
            }),
            general_settings: Some(GeneralSettings {
                // SECURITY: No default master key - must be set via MASTER_KEY env var or config
                master_key: std::env::var("MASTER_KEY").ok(),
                database_url: None,
                database_connection_pool_limit: Some(10),
                database_connection_timeout: Some(60),
                max_parallel_requests: Some(100),
                alerting: None,
                alerting_threshold: None,
                custom_pricing: None,
                proxy_batch_write_at: Some(60),
                completion_model: None,
                embedding_model: None,
                moderation_model: None,
                image_generation_model: None,
                max_request_size_mb: None,
                max_response_size_mb: None,
                background_health_checks: None,
                health_check_interval: None,
                health_check_details: None,
                disable_spend_logs: None,
                disable_spend_updates: None,
                allowed_routes: None,
                admin_only_routes: None,
                ui_access_mode: None,
                pass_through_endpoints: None,
            }),
            router_settings: Some(RouterSettings {
                routing_strategy: Some("simple-shuffle".to_string()),
                fallbacks: None,
                retry_policy: Some(RetryPolicy {
                    max_retries: 3,
                    backoff_factor: Some(2.0),
                    max_backoff: Some(60),
                }),
                timeout: Some(120),
                num_retries: Some(2),
                model_group_alias: None,
                cooldown_time: Some(30),
                allowed_fails: Some(3),
                allowed_fails_policy: None,
                health_check_interval: Some(60),
                redis_host: None,
                redis_port: None,
                redis_password: None,
                redis_db: None,
                content_policy_fallbacks: None,
                context_window_fallbacks: None,
                enable_tag_filtering: None,
                caching_groups: None,
                client_ttl: None,
                semantic_routing: None,
            }),
            guardrails: None,
            callbacks: None,
            bucket_logging: None,
            secrets: None,

            // UltraLLM-specific sections (using new ultrallm_ prefixed names)
            ultrallm_database: Some(DatabaseConfig {
                db_type: "sqlite".to_string(),
                url: "sqlite:./proxy.db".to_string(),
                pool: Some(PoolConfig {
                    max_connections: Some(10),
                    min_connections: Some(1),
                    connect_timeout: Some(30),
                    idle_timeout: Some(300),
                }),
            }),
            ultrallm_server: Some(ServerConfig {
                host: "127.0.0.1".to_string(),
                port: 4000,
                enable_cors: Some(true),
                // Empty for dev (allows any origin with warning) - MUST be set in production
                cors_allowed_origins: vec![],
                ssl: None,
                timeout: Some(300),
                enable_swagger: Some(true),
                enable_redoc: Some(true),
                trusted_proxies: vec![],
                trusted_proxy_hops: Some(1),
            }),
            ultrallm_auth: Some(AuthConfig {
                // SECURITY: JWT secret must be set via JWT_SECRET env var
                // Use a 32+ char random string: openssl rand -base64 32
                jwt_secret: std::env::var("JWT_SECRET")
                    .unwrap_or_else(|_| "INSECURE-DEV-ONLY-JWT-SECRET-CHANGE-ME-32C".to_string()),
                token_expiry: Some(3600),
                enable_api_keys: Some(true),
                // SECURITY: No default master key - must be set via MASTER_KEY env var
                master_key: std::env::var("MASTER_KEY").ok(),
                first_user_is_admin: Some(true), // Enabled for dev mode only
                admin_bootstrap_mode: Some("disabled".to_string()),
                sso: None,
            }),
            metrics: Some(MetricsConfig {
                backend: Some("prometheus".to_string()),
                prometheus: Some(PrometheusConfig {
                    enabled: true,
                    endpoint: Some("/metrics".to_string()),
                    namespace: Some("ultrallm".to_string()),
                }),
                opentelemetry: None,
                backends: None,
            }),
            caching: Some(CachingConfig {
                cache_type: "memory".to_string(),
                redis: None,
                default_ttl: Some(300),
                semantic_caching: Some(false),
            }),
            webhooks: None,
            rate_limiting: Some(RateLimitConfig {
                global_rpm: Some(10000),
                global_tpm: Some(100000),
                per_user: Some(UserRateLimit {
                    rpm: Some(100),
                    tpm: Some(1000),
                }),
                storage: Some("memory".to_string()),
            }),
            ultrallm_plugins: None,
            ultrallm_sso: None,
            ultrallm_security: None,
        }
    }

    /// Resolved security config (defaults: everything off).
    pub fn security(&self) -> SecurityConfig {
        self.ultrallm_security.clone().unwrap_or_default()
    }

    /// Enforce air-gapped mode: if `security.offline` is set, fail closed when the
    /// config references anything that reaches an external network. Conservative by
    /// design — better to refuse startup than to silently leak in an air-gapped deploy.
    pub fn enforce_airgap(&self) -> Result<()> {
        if !self.security().offline {
            return Ok(());
        }
        let mut violations: Vec<&str> = Vec::new();

        // External observability callbacks (langfuse/datadog/sentry/langsmith) all egress.
        if self.callbacks.is_some() {
            violations.push("callbacks (external observability endpoints)");
        }
        // litellm_settings callback lists that export over the network.
        if let Some(settings) = &self.litellm_settings {
            let egress = [
                &settings.success_callback,
                &settings.failure_callback,
                &settings.callbacks,
            ]
            .into_iter()
            .flatten()
            .flatten()
            .any(|name| !name.trim().eq_ignore_ascii_case("prometheus"));
            if egress {
                violations.push(
                    "litellm_settings success_callback/failure_callback/callbacks (external observability endpoints)",
                );
            }
        }
        // Bucket logging ships request/response bodies to S3/GCS/Azure.
        if self.bucket_logging.is_some() {
            violations.push("bucket_logging (S3/GCS/Azure egress)");
        }
        // External secret managers reach out; env/kubernetes are local and allowed.
        if let Some(secrets) = &self.secrets {
            if let Some(providers) = &secrets.providers {
                for p in providers {
                    let t = p.provider_type.to_lowercase();
                    if matches!(t.as_str(), "vault" | "aws" | "azure" | "gcp") {
                        violations.push("secrets provider (vault/aws/azure/gcp egress)");
                        break;
                    }
                }
            }
        }
        if violations.is_empty() {
            tracing::info!(
                "Air-gapped mode active: no egress-implying configuration detected. Note: \
                 provider api_base URLs, cloud embedding providers, and metrics exporters are \
                 not validated here — ensure they point only to in-boundary endpoints."
            );
            Ok(())
        } else {
            Err(anyhow::anyhow!(
                "Air-gapped mode (security.offline) refuses startup — config has egress-implying \
                 settings: {}. Remove them or disable offline mode.",
                violations.join(", ")
            ))
        }
    }

    // ==========================================================================
    // Accessor Methods for UltraLLM sections (resolves Option with defaults)
    // ==========================================================================

    /// Get database configuration (returns default if not configured)
    pub fn database(&self) -> DatabaseConfig {
        self.ultrallm_database.clone().unwrap_or_default()
    }

    /// Get server configuration (returns default if not configured)
    pub fn server(&self) -> ServerConfig {
        self.ultrallm_server.clone().unwrap_or_default()
    }

    /// Get auth configuration (returns default if not configured)
    pub fn auth(&self) -> AuthConfig {
        self.ultrallm_auth.clone().unwrap_or_default()
    }

    /// Get SSO configuration (returns None if not configured)
    pub fn sso(&self) -> Option<SsoConfig> {
        self.ultrallm_sso.clone()
    }

    /// Get plugins configuration (returns None if not configured)
    pub fn plugins(&self) -> Option<PluginsConfig> {
        self.ultrallm_plugins.clone()
    }

    /// Resolve configuration by filling defaults and applying overrides.
    /// This should be called after loading config but before validation.
    ///
    /// Resolution order:
    /// 1. Fill missing UltraLLM sections with defaults
    /// 2. Apply general_settings overrides (LiteLLM compatibility)
    /// 3. Apply environment variable overrides
    /// 4. Generate JWT secret if not provided
    pub fn resolve(&mut self) -> Result<()> {
        // 1. Fill missing sections with defaults
        if self.ultrallm_database.is_none() {
            self.ultrallm_database = Some(DatabaseConfig::default());
        }
        if self.ultrallm_server.is_none() {
            self.ultrallm_server = Some(ServerConfig::default());
        }
        if self.ultrallm_auth.is_none() {
            self.ultrallm_auth = Some(AuthConfig::default());
        }

        // 2. Apply general_settings overrides (LiteLLM compatibility)
        self.apply_general_settings_overrides()?;

        // 3. Apply environment variable overrides
        self.apply_env_overrides()?;

        // 4. Generate JWT secret if not provided
        self.ensure_jwt_secret()?;

        Ok(())
    }

    /// Apply general_settings values to UltraLLM sections (LiteLLM compatibility)
    fn apply_general_settings_overrides(&mut self) -> Result<()> {
        if let Some(ref general) = self.general_settings {
            // database_url -> ultrallm_database.url
            if let Some(ref db_url) = general.database_url {
                if let Some(ref mut db) = self.ultrallm_database {
                    db.url = db_url.clone();
                    // Auto-detect database type from URL
                    if db_url.starts_with("postgres") {
                        db.db_type = "postgres".to_string();
                    } else if db_url.starts_with("sqlite") {
                        db.db_type = "sqlite".to_string();
                    }
                }
            }

            // database_connection_pool_limit -> ultrallm_database.pool.max_connections
            if let Some(pool_limit) = general.database_connection_pool_limit {
                if let Some(ref mut db) = self.ultrallm_database {
                    if db.pool.is_none() {
                        db.pool = Some(PoolConfig::default());
                    }
                    if let Some(ref mut pool) = db.pool {
                        pool.max_connections = Some(pool_limit);
                    }
                }
            }

            // database_connection_timeout -> ultrallm_database.pool.connect_timeout
            if let Some(timeout) = general.database_connection_timeout {
                if let Some(ref mut db) = self.ultrallm_database {
                    if db.pool.is_none() {
                        db.pool = Some(PoolConfig::default());
                    }
                    if let Some(ref mut pool) = db.pool {
                        pool.connect_timeout = Some(timeout);
                    }
                }
            }

            // master_key -> ultrallm_auth.master_key (if not already set)
            if let Some(ref master_key) = general.master_key {
                if let Some(ref mut auth) = self.ultrallm_auth {
                    if auth.master_key.is_none() {
                        auth.master_key = Some(master_key.clone());
                    }
                }
            }
        }
        Ok(())
    }

    /// Ensure JWT secret is set, generating one if necessary
    fn ensure_jwt_secret(&mut self) -> Result<()> {
        if let Some(ref mut auth) = self.ultrallm_auth {
            if auth.jwt_secret.is_empty() {
                // Check environment first
                if let Ok(jwt_secret) = std::env::var("JWT_SECRET") {
                    auth.jwt_secret = jwt_secret;
                } else {
                    // Generate a secure random secret
                    use rand::Rng;
                    let secret: String = rand::thread_rng()
                        .sample_iter(&rand::distributions::Alphanumeric)
                        .take(48)
                        .map(char::from)
                        .collect();
                    auth.jwt_secret = secret;
                    tracing::info!(
                        "Generated random JWT secret. Set JWT_SECRET env var for persistence."
                    );
                }
            }
        }
        Ok(())
    }
}
