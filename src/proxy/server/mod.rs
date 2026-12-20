//! Proxy server implementation

use anyhow::Result;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing::{info, warn};

use super::auth::AuthService;
use super::batch::BatchProcessor;
use super::cache::CacheManager;
use super::callbacks::{CallbackManager, DatadogCallback, LangfuseCallback, SentryCallback};
use super::config::{ProxyConfig, RouterSettings};
use super::cost::CostService;
use super::database::{DatabaseAdapter, DatabaseAdapterFactory};
use super::feedback::FeedbackService;
use super::guardrails::GuardrailManager;
use super::metrics::MetricsService;
use super::middleware::RateLimiter;
use super::router::ModelRouter;
use crate::plugins;
use crate::webhooks::WebhookManager;

/// Main proxy server
#[derive(Clone)]
pub struct ProxyServer {
    config: Arc<ProxyConfig>,
    database: Arc<dyn DatabaseAdapter>,
    auth_service: Arc<AuthService>,
    metrics_service: Arc<MetricsService>,
    cost_service: Arc<CostService>,
    rate_limiter: RateLimiter,
    webhook_manager: Arc<WebhookManager>,
    router: Arc<ModelRouter>,
    plugin_manager: Arc<plugins::PluginManager>,
    feedback_service: Arc<FeedbackService>,
    guardrail_manager: Arc<GuardrailManager>,
    callback_manager: Option<Arc<CallbackManager>>,
    cache_manager: Option<Arc<CacheManager>>,
    observability: Arc<super::observability::ObservabilityHub>,
}

/// Core services required by every request (auth, database, metrics)
#[derive(Clone)]
pub struct CoreServices {
    pub database: Arc<dyn DatabaseAdapter>,
    pub auth_service: Arc<AuthService>,
    pub metrics_service: Arc<MetricsService>,
    pub cost_service: Arc<CostService>,
}

/// Services for request routing and rate limiting
#[derive(Clone)]
pub struct RoutingServices {
    pub router: Arc<ModelRouter>,
    pub rate_limiter: RateLimiter,
}

/// Optional/extensibility services (plugins, guardrails, caching, callbacks, webhooks)
#[derive(Clone)]
pub struct ExtensionServices {
    #[cfg(feature = "plugins")]
    pub plugin_manager: Arc<crate::plugins::PluginManager>,
    pub feedback_service: Arc<FeedbackService>,
    pub guardrail_manager: Arc<GuardrailManager>,
    pub webhook_manager: Arc<WebhookManager>,
    pub callback_manager: Option<Arc<CallbackManager>>,
    pub cache_manager: Option<Arc<CacheManager>>,
}

/// Shared application state passed to all request handlers.
///
/// Organized into sub-groups for clarity:
/// - `core`: Database, auth, metrics, cost — used by every request
/// - `routing`: Model router and rate limiter
/// - `extensions`: Plugins, guardrails, caching, callbacks, webhooks
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ProxyConfig>,
    pub core: CoreServices,
    pub routing: RoutingServices,
    pub extensions: ExtensionServices,

    // Direct accessors for backward compatibility (delegate to sub-structs)
    pub database: Arc<dyn DatabaseAdapter>,
    pub auth_service: Arc<AuthService>,
    pub metrics_service: Arc<MetricsService>,
    pub cost_service: Arc<CostService>,
    pub rate_limiter: RateLimiter,
    pub webhook_manager: Arc<WebhookManager>,
    pub router: Arc<ModelRouter>,
    #[cfg(feature = "plugins")]
    pub plugin_manager: Arc<crate::plugins::PluginManager>,
    pub feedback_service: Arc<FeedbackService>,
    pub guardrail_manager: Arc<GuardrailManager>,
    pub callback_manager: Option<Arc<CallbackManager>>,
    pub cache_manager: Option<Arc<CacheManager>>,
    /// Tamper-evident audit-lineage sink (enterprise; `None` in the community build
    /// or without a valid license). Wired in `create_router`.
    pub audit_sink: Option<Arc<dyn crate::proxy::audit::AuditSink>>,
    /// Request-completed events: LLM Prometheus metrics and the
    /// `litellm_settings` success/failure callbacks.
    pub observability: Arc<crate::proxy::observability::ObservabilityHub>,
    /// Budgets and rate limits of keys, teams, organisations and users.
    pub governance: Arc<crate::proxy::governance::GovernanceService>,
}

pub mod init;
pub mod router;

impl AppState {
    /// Whether `litellm_settings.turn_off_message_logging` is set.
    pub fn message_logging_disabled(&self) -> bool {
        self.config
            .litellm_settings
            .as_ref()
            .and_then(|s| s.turn_off_message_logging)
            .unwrap_or(false)
    }

    /// Store a request log row without blocking the caller. Every handler
    /// writes request logs through here, so `turn_off_message_logging` is
    /// applied in one place: with it set, the prompt and response bodies are
    /// replaced by placeholders before anything reaches the database.
    pub fn record_request_log(&self, log: super::database::RequestLog) {
        let log = if self.message_logging_disabled() {
            log.without_message_content()
        } else {
            log
        };
        let db = self.database.clone();
        tokio::spawn(async move {
            if let Err(err) = db.request_logs().create(log).await {
                warn!("Failed to log request: {}", err);
            }
        });
    }
}

impl ProxyServer {
    pub async fn start(&self) -> Result<()> {
        let app = self.create_router();

        // Get resolved configs
        let server_config = self.config.server();
        let db_config = self.config.database();

        let addr = SocketAddr::new(server_config.host.parse()?, server_config.port);

        info!("Starting UltraLLM proxy server on {}", addr);

        // Log configuration summary (sanitize database URL)
        info!("Configuration summary:");
        info!(
            "  Database: {} ({})",
            db_config.db_type,
            sanitize_database_url(&db_config.url)
        );
        info!("  Models configured: {}", self.config.model_list.len());
        info!("  Authentication: JWT enabled");
        if let Some(metrics) = &self.config.metrics {
            if let Some(prometheus) = &metrics.prometheus {
                if prometheus.enabled {
                    info!("  Metrics: Prometheus enabled at /metrics");
                }
            }
        }
        if server_config.enable_swagger.unwrap_or(false) {
            info!("  Documentation: Swagger UI available at /swagger-ui");
        }
        if server_config.enable_redoc.unwrap_or(false) {
            info!("  Documentation: Redoc available at /redoc");
        }

        // Spawn the batch processor in the background
        let batch_processor = BatchProcessor::new(self.database.clone(), self.config.clone());
        tokio::spawn(async move {
            batch_processor.run().await;
        });
        info!("  Batch processor: Started");

        // Start background health checks if enabled
        if self
            .config
            .general_settings
            .as_ref()
            .and_then(|s| s.background_health_checks)
            .unwrap_or(false)
        {
            let interval = self
                .config
                .general_settings
                .as_ref()
                .and_then(|s| s.health_check_interval)
                .unwrap_or(60);

            let health_checker = self.router.health_checker();
            let models = self.router.models().to_vec();
            health_checker.start_background_checks(models, interval);
            info!(
                "  Background health checks: Started (interval: {}s)",
                interval
            );
        }

        if let Some(ssl) = &server_config.ssl {
            let tls_config =
                axum_server::tls_rustls::RustlsConfig::from_pem_file(&ssl.cert_file, &ssl.key_file)
                    .await?;

            info!("  TLS: Enabled");
            axum_server::bind_rustls(addr, tls_config)
                .serve(app.into_make_service())
                .await?;
        } else {
            let listener = TcpListener::bind(addr).await?;
            axum::serve(listener, app).await?;
        }

        Ok(())
    }

    /// Stop the proxy server gracefully
    pub async fn stop(&self) -> Result<()> {
        info!("Shutting down UltraLLM proxy server...");

        // 1. Flush metrics before shutdown
        info!("Flushing metrics...");
        if let Err(e) = self.metrics_service.flush().await {
            warn!("Error flushing metrics: {}", e);
        }

        // 2. Close cache connections
        if let Some(ref cache_manager) = self.cache_manager {
            info!("Closing cache connections...");
            if let Err(e) = cache_manager.close().await {
                warn!("Error closing cache: {}", e);
            }
        }

        // 3. Close database connections
        info!("Closing database connections...");
        self.database.close().await?;

        info!("Proxy server stopped successfully");
        Ok(())
    }

    /// Get server configuration
    pub fn config(&self) -> &ProxyConfig {
        &self.config
    }

    /// Get database adapter
    pub fn database(&self) -> &Arc<dyn DatabaseAdapter> {
        &self.database
    }

    /// Get authentication service
    pub fn auth_service(&self) -> &Arc<AuthService> {
        &self.auth_service
    }

    /// Get metrics service
    pub fn metrics_service(&self) -> &Arc<MetricsService> {
        &self.metrics_service
    }

    /// Get the request-completed observability hub (LLM metrics and callbacks)
    pub fn observability(&self) -> &Arc<crate::proxy::observability::ObservabilityHub> {
        &self.observability
    }
}

/// Sanitize database URL for logging (removes credentials)
///
/// Converts "postgresql://user:password@host:5432/db" to "postgresql://***:***@host:5432/db"
fn sanitize_database_url(url: &str) -> String {
    // Parse as URL and redact credentials
    if let Ok(mut parsed) = url::Url::parse(url) {
        if !parsed.username().is_empty() {
            let _ = parsed.set_username("***");
        }
        if parsed.password().is_some() {
            let _ = parsed.set_password(Some("***"));
        }
        parsed.to_string()
    } else {
        // If parsing fails, do simple regex replacement
        let re = regex::Regex::new(r"://([^:]+):([^@]+)@").unwrap();
        re.replace(url, "://***:***@").to_string()
    }
}

/// Health check response
#[derive(serde::Serialize)]
pub struct HealthResponse {
    pub status: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub version: String,
}

/// Readiness check response
#[derive(serde::Serialize)]
pub struct ReadinessResponse {
    pub ready: bool,
    pub checks: std::collections::HashMap<String, bool>,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}
