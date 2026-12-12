//! Callback System for Observability
//!
//! Provides integrations with observability platforms including:
//! - Langfuse for LLM tracing
//! - Datadog for APM and tracing
//! - Sentry for error tracking
//! - OpenTelemetry for distributed tracing
//! - Custom webhooks

mod datadog;
mod langfuse;
mod langsmith;
mod sentry;

pub use datadog::DatadogCallback;
pub use langfuse::LangfuseCallback;
pub use langsmith::LangSmithCallback;
pub use sentry::SentryCallback;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

use crate::proxy::config::ProxyConfig;

/// Context for callback events
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallbackContext {
    /// Unique trace ID for the request
    pub trace_id: String,
    /// Span ID for this specific operation
    pub span_id: String,
    /// Parent span ID if nested
    pub parent_span_id: Option<String>,
    /// User ID if authenticated
    pub user_id: Option<String>,
    /// API key ID (may be None if redacted)
    pub api_key_id: Option<String>,
    /// Model being used
    pub model: String,
    /// Provider name
    pub provider: String,
    /// Request start time (Unix timestamp)
    pub start_time: i64,
    /// Additional metadata
    pub metadata: HashMap<String, Value>,
    /// Tags for categorization
    pub tags: Vec<String>,
}

impl CallbackContext {
    /// Create a new callback context with potential API key redaction
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        trace_id: String,
        span_id: String,
        parent_span_id: Option<String>,
        user_id: Option<String>,
        api_key_id: Option<String>,
        model: String,
        provider: String,
        start_time: i64,
        metadata: HashMap<String, Value>,
        tags: Vec<String>,
        config: Option<&ProxyConfig>,
    ) -> Self {
        // Check if API key info should be redacted
        let redact_api_key_info = config
            .and_then(|c| c.litellm_settings.as_ref())
            .and_then(|s| s.redact_user_api_key_info)
            .unwrap_or(false);

        // Also check if user_id should be redacted (same setting applies)
        let effective_user_id = if redact_api_key_info { None } else { user_id };
        let effective_api_key_id = if redact_api_key_info {
            None
        } else {
            api_key_id
        };

        Self {
            trace_id,
            span_id,
            parent_span_id,
            user_id: effective_user_id,
            api_key_id: effective_api_key_id,
            model,
            provider,
            start_time,
            metadata,
            tags,
        }
    }

    /// Redact sensitive fields in an existing context based on config
    pub fn with_redaction(mut self, config: &ProxyConfig) -> Self {
        let redact = config
            .litellm_settings
            .as_ref()
            .and_then(|s| s.redact_user_api_key_info)
            .unwrap_or(false);

        if redact {
            self.api_key_id = None;
            self.user_id = None;
        }

        self
    }
}

/// Request data for callbacks
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallbackRequestData {
    /// Input messages
    pub messages: Value,
    /// Request parameters
    pub params: HashMap<String, Value>,
    /// Estimated prompt tokens
    pub estimated_prompt_tokens: Option<u64>,
}

/// Response data for callbacks
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallbackResponseData {
    /// Response content
    pub content: String,
    /// Function/tool calls
    pub tool_calls: Option<Value>,
    /// Token usage
    pub usage: Option<TokenUsage>,
    /// Response latency in milliseconds
    pub latency_ms: u64,
    /// Status (success, error, etc.)
    pub status: CallbackStatus,
    /// Error message if failed
    pub error: Option<String>,
}

/// Token usage information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

/// Callback status
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CallbackStatus {
    Success,
    Error,
    Timeout,
    RateLimited,
    ContentFiltered,
}

/// Trait for callback providers
#[async_trait]
pub trait CallbackProvider: Send + Sync {
    /// Get the provider name
    fn name(&self) -> &str;

    /// Called when a request starts
    async fn on_request_start(
        &self,
        ctx: &CallbackContext,
        request: &CallbackRequestData,
    ) -> Result<()>;

    /// Called when a request completes
    async fn on_request_end(
        &self,
        ctx: &CallbackContext,
        request: &CallbackRequestData,
        response: &CallbackResponseData,
    ) -> Result<()>;

    /// Called when an error occurs
    async fn on_error(&self, ctx: &CallbackContext, error: &str) -> Result<()>;

    /// Whether this callback runs asynchronously (fire-and-forget)
    fn is_async(&self) -> bool {
        true
    }

    /// Flush any buffered events
    async fn flush(&self) -> Result<()> {
        Ok(())
    }
}

/// Callback manager for dispatching events to multiple providers
pub struct CallbackManager {
    providers: Vec<Arc<dyn CallbackProvider>>,
}

impl CallbackManager {
    /// Create a new callback manager
    pub fn new() -> Self {
        Self {
            providers: Vec::new(),
        }
    }

    /// Add a callback provider
    pub fn add_provider(&mut self, provider: Arc<dyn CallbackProvider>) {
        self.providers.push(provider);
    }

    /// Check if any providers are registered
    pub fn has_providers(&self) -> bool {
        !self.providers.is_empty()
    }

    /// Get the number of registered providers
    pub fn provider_count(&self) -> usize {
        self.providers.len()
    }

    /// Dispatch request start event to all providers
    pub async fn on_request_start(&self, ctx: &CallbackContext, request: &CallbackRequestData) {
        for provider in &self.providers {
            if provider.is_async() {
                let provider = provider.clone();
                let ctx = ctx.clone();
                let request = request.clone();
                tokio::spawn(async move {
                    if let Err(e) = provider.on_request_start(&ctx, &request).await {
                        tracing::warn!(
                            provider = provider.name(),
                            error = %e,
                            "Callback on_request_start failed"
                        );
                    }
                });
            } else {
                if let Err(e) = provider.on_request_start(ctx, request).await {
                    tracing::warn!(
                        provider = provider.name(),
                        error = %e,
                        "Callback on_request_start failed"
                    );
                }
            }
        }
    }

    /// Dispatch request end event to all providers
    pub async fn on_request_end(
        &self,
        ctx: &CallbackContext,
        request: &CallbackRequestData,
        response: &CallbackResponseData,
    ) {
        for provider in &self.providers {
            if provider.is_async() {
                let provider = provider.clone();
                let ctx = ctx.clone();
                let request = request.clone();
                let response = response.clone();
                tokio::spawn(async move {
                    if let Err(e) = provider.on_request_end(&ctx, &request, &response).await {
                        tracing::warn!(
                            provider = provider.name(),
                            error = %e,
                            "Callback on_request_end failed"
                        );
                    }
                });
            } else {
                if let Err(e) = provider.on_request_end(ctx, request, response).await {
                    tracing::warn!(
                        provider = provider.name(),
                        error = %e,
                        "Callback on_request_end failed"
                    );
                }
            }
        }
    }

    /// Dispatch error event to all providers
    pub async fn on_error(&self, ctx: &CallbackContext, error: &str) {
        for provider in &self.providers {
            if provider.is_async() {
                let provider = provider.clone();
                let ctx = ctx.clone();
                let error = error.to_string();
                tokio::spawn(async move {
                    if let Err(e) = provider.on_error(&ctx, &error).await {
                        tracing::warn!(
                            provider = provider.name(),
                            error = %e,
                            "Callback on_error failed"
                        );
                    }
                });
            } else {
                if let Err(e) = provider.on_error(ctx, error).await {
                    tracing::warn!(
                        provider = provider.name(),
                        error = %e,
                        "Callback on_error failed"
                    );
                }
            }
        }
    }

    /// Flush all providers
    pub async fn flush(&self) {
        for provider in &self.providers {
            if let Err(e) = provider.flush().await {
                tracing::warn!(
                    provider = provider.name(),
                    error = %e,
                    "Callback flush failed"
                );
            }
        }
    }
}

impl Default for CallbackManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Configuration for callback providers
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallbackConfig {
    /// Provider type
    pub provider: CallbackProviderType,
    /// Whether enabled
    pub enabled: bool,
    /// Provider-specific configuration
    #[serde(flatten)]
    pub config: Value,
}

/// Types of callback providers
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CallbackProviderType {
    Langfuse,
    LangSmith,
    OpenTelemetry,
    Webhook,
    Prometheus,
}

/// Factory for creating callback providers
pub struct CallbackFactory;

impl CallbackFactory {
    /// Create a callback provider from configuration
    pub fn create(config: &CallbackConfig) -> Result<Arc<dyn CallbackProvider>> {
        if !config.enabled {
            return Err(anyhow::anyhow!("Callback provider is disabled"));
        }

        match config.provider {
            CallbackProviderType::Langfuse => {
                let public_key = config.config["public_key"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("public_key required for Langfuse"))?
                    .to_string();
                let secret_key = config.config["secret_key"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("secret_key required for Langfuse"))?
                    .to_string();
                let host = config.config["host"].as_str().map(|s| s.to_string());
                let batch_size = config.config["batch_size"].as_u64().unwrap_or(100) as usize;
                let flush_interval_ms = config.config["flush_interval_ms"].as_u64().unwrap_or(5000);

                Ok(Arc::new(LangfuseCallback::new(
                    public_key,
                    secret_key,
                    host,
                    batch_size,
                    flush_interval_ms,
                )))
            }
            CallbackProviderType::LangSmith => {
                let api_key = config.config["api_key"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("api_key required for LangSmith"))?
                    .to_string();
                let api_url = config.config["api_url"].as_str().map(|s| s.to_string());
                let project_name = config.config["project_name"]
                    .as_str()
                    .unwrap_or("default")
                    .to_string();
                let batch_size = config.config["batch_size"].as_u64().unwrap_or(100) as usize;
                let flush_interval_ms = config.config["flush_interval_ms"].as_u64().unwrap_or(5000);

                Ok(Arc::new(LangSmithCallback::new(
                    api_key,
                    api_url,
                    project_name,
                    batch_size,
                    flush_interval_ms,
                )))
            }
            CallbackProviderType::OpenTelemetry => {
                // OpenTelemetry would be implemented similarly
                Err(anyhow::anyhow!(
                    "OpenTelemetry callback not yet implemented"
                ))
            }
            CallbackProviderType::Webhook => {
                // Custom webhook callback
                Err(anyhow::anyhow!("Webhook callback not yet implemented"))
            }
            CallbackProviderType::Prometheus => {
                // Prometheus metrics callback
                Err(anyhow::anyhow!("Prometheus callback not yet implemented"))
            }
        }
    }
}
