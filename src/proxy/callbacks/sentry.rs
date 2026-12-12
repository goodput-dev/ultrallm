//! Sentry error tracking integration
//!
//! Captures errors and performance data for LLM requests.

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde::Serialize;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use super::{
    CallbackContext, CallbackProvider, CallbackRequestData, CallbackResponseData, CallbackStatus,
};

/// Sentry event
#[derive(Debug, Clone, Serialize)]
struct SentryEvent {
    /// Event ID
    event_id: String,
    /// Timestamp in ISO format
    timestamp: String,
    /// Platform
    platform: String,
    /// SDK info
    sdk: SentrySdk,
    /// Exception data (for errors)
    #[serde(skip_serializing_if = "Option::is_none")]
    exception: Option<SentryException>,
    /// Transaction data (for performance)
    #[serde(skip_serializing_if = "Option::is_none")]
    transaction: Option<String>,
    /// Event level
    level: String,
    /// Tags
    tags: HashMap<String, String>,
    /// Extra context
    extra: HashMap<String, serde_json::Value>,
    /// User context
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<SentryUser>,
    /// Environment
    environment: String,
    /// Release version
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<String>,
    /// Transaction type
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    event_type: Option<String>,
    /// Contexts
    contexts: HashMap<String, serde_json::Value>,
}

/// Sentry SDK info
#[derive(Debug, Clone, Serialize)]
struct SentrySdk {
    name: String,
    version: String,
}

/// Sentry exception
#[derive(Debug, Clone, Serialize)]
struct SentryException {
    values: Vec<SentryExceptionValue>,
}

/// Sentry exception value
#[derive(Debug, Clone, Serialize)]
struct SentryExceptionValue {
    #[serde(rename = "type")]
    exception_type: String,
    value: String,
    mechanism: Option<SentryMechanism>,
}

/// Sentry mechanism
#[derive(Debug, Clone, Serialize)]
struct SentryMechanism {
    #[serde(rename = "type")]
    mechanism_type: String,
    handled: bool,
}

/// Sentry user context
#[derive(Debug, Clone, Serialize)]
struct SentryUser {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<String>,
}

/// Sentry callback provider
pub struct SentryCallback {
    /// HTTP client
    client: Client,
    /// Sentry DSN
    dsn: SentryDsn,
    /// Environment
    environment: String,
    /// Release version
    release: Option<String>,
    /// Sample rate (0.0 to 1.0)
    sample_rate: f64,
}

/// Parsed Sentry DSN
struct SentryDsn {
    /// Public key
    public_key: String,
    /// Host
    host: String,
    /// Project ID
    project_id: String,
}

impl SentryDsn {
    /// Parse a Sentry DSN string
    fn parse(dsn: &str) -> Result<Self> {
        // DSN format: https://<public_key>@<host>/<project_id>
        let url = url::Url::parse(dsn)?;

        let public_key = url.username().to_string();
        if public_key.is_empty() {
            return Err(anyhow::anyhow!("Invalid Sentry DSN: missing public key"));
        }

        let host = url
            .host_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid Sentry DSN: missing host"))?
            .to_string();

        let project_id = url.path().trim_start_matches('/').to_string();
        if project_id.is_empty() {
            return Err(anyhow::anyhow!("Invalid Sentry DSN: missing project ID"));
        }

        Ok(Self {
            public_key,
            host,
            project_id,
        })
    }

    /// Get the store endpoint URL
    fn store_url(&self) -> String {
        format!("https://{}/api/{}/store/", self.host, self.project_id)
    }
}

impl SentryCallback {
    /// Create a new Sentry callback
    pub fn new(
        dsn: String,
        environment: Option<String>,
        release: Option<String>,
        sample_rate: Option<f64>,
    ) -> Result<Self> {
        let parsed_dsn = SentryDsn::parse(&dsn)?;

        Ok(Self {
            client: Client::new(),
            dsn: parsed_dsn,
            environment: environment.unwrap_or_else(|| "production".to_string()),
            release,
            sample_rate: sample_rate.unwrap_or(1.0).clamp(0.0, 1.0),
        })
    }

    /// Check if we should sample this event
    fn should_sample(&self) -> bool {
        if self.sample_rate >= 1.0 {
            return true;
        }
        if self.sample_rate <= 0.0 {
            return false;
        }
        rand::random::<f64>() < self.sample_rate
    }

    /// Get current timestamp in ISO format
    fn timestamp() -> String {
        chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.6fZ")
            .to_string()
    }

    /// Send event to Sentry
    async fn send_event(&self, event: SentryEvent) -> Result<()> {
        let url = self.dsn.store_url();

        // Create Sentry auth header
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let auth_header = format!(
            "Sentry sentry_version=7,sentry_client=ultrallm/0.1.0,sentry_timestamp={},sentry_key={}",
            timestamp,
            self.dsn.public_key
        );

        self.client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("X-Sentry-Auth", auth_header)
            .json(&event)
            .send()
            .await?;

        Ok(())
    }

    /// Create base event
    fn create_base_event(&self, ctx: &CallbackContext) -> SentryEvent {
        let mut tags = HashMap::new();
        tags.insert("model".to_string(), ctx.model.clone());
        tags.insert("provider".to_string(), ctx.provider.clone());

        for tag in &ctx.tags {
            if let Some((key, value)) = tag.split_once(':') {
                tags.insert(key.to_string(), value.to_string());
            } else {
                tags.insert(tag.clone(), "true".to_string());
            }
        }

        let user = ctx.user_id.as_ref().map(|id| SentryUser {
            id: Some(id.clone()),
            username: None,
        });

        let mut contexts = HashMap::new();
        contexts.insert(
            "trace".to_string(),
            serde_json::json!({
                "trace_id": ctx.trace_id,
                "span_id": ctx.span_id,
                "parent_span_id": ctx.parent_span_id,
            }),
        );

        SentryEvent {
            event_id: Uuid::new_v4().to_string().replace("-", ""),
            timestamp: Self::timestamp(),
            platform: "rust".to_string(),
            sdk: SentrySdk {
                name: "ultrallm".to_string(),
                version: "0.1.0".to_string(),
            },
            exception: None,
            transaction: Some(format!("llm.request.{}", ctx.model)),
            level: "info".to_string(),
            tags,
            extra: HashMap::new(),
            user,
            environment: self.environment.clone(),
            release: self.release.clone(),
            event_type: None,
            contexts,
        }
    }
}

#[async_trait]
impl CallbackProvider for SentryCallback {
    fn name(&self) -> &str {
        "sentry"
    }

    async fn on_request_start(
        &self,
        ctx: &CallbackContext,
        _request: &CallbackRequestData,
    ) -> Result<()> {
        tracing::debug!(
            trace_id = %ctx.trace_id,
            model = %ctx.model,
            "Sentry: tracking request start"
        );
        Ok(())
    }

    async fn on_request_end(
        &self,
        ctx: &CallbackContext,
        _request: &CallbackRequestData,
        response: &CallbackResponseData,
    ) -> Result<()> {
        // Only send error events to Sentry (performance monitoring is a separate feature)
        if response.status != CallbackStatus::Error {
            return Ok(());
        }

        if !self.should_sample() {
            return Ok(());
        }

        let error_message = response
            .error
            .clone()
            .unwrap_or_else(|| "Unknown error".to_string());

        let mut event = self.create_base_event(ctx);
        event.level = "error".to_string();
        event.exception = Some(SentryException {
            values: vec![SentryExceptionValue {
                exception_type: "LLMError".to_string(),
                value: error_message,
                mechanism: Some(SentryMechanism {
                    mechanism_type: "generic".to_string(),
                    handled: true,
                }),
            }],
        });

        // Add token usage to extra
        if let Some(usage) = &response.usage {
            event.extra.insert(
                "prompt_tokens".to_string(),
                serde_json::json!(usage.prompt_tokens),
            );
            event.extra.insert(
                "completion_tokens".to_string(),
                serde_json::json!(usage.completion_tokens),
            );
            event.extra.insert(
                "total_tokens".to_string(),
                serde_json::json!(usage.total_tokens),
            );
        }
        event.extra.insert(
            "latency_ms".to_string(),
            serde_json::json!(response.latency_ms),
        );

        self.send_event(event).await?;

        Ok(())
    }

    async fn on_error(&self, ctx: &CallbackContext, error: &str) -> Result<()> {
        if !self.should_sample() {
            return Ok(());
        }

        let mut event = self.create_base_event(ctx);
        event.level = "error".to_string();
        event.exception = Some(SentryException {
            values: vec![SentryExceptionValue {
                exception_type: "LLMError".to_string(),
                value: error.to_string(),
                mechanism: Some(SentryMechanism {
                    mechanism_type: "generic".to_string(),
                    handled: false,
                }),
            }],
        });

        self.send_event(event).await?;

        Ok(())
    }

    fn is_async(&self) -> bool {
        true
    }

    async fn flush(&self) -> Result<()> {
        // Sentry events are sent immediately, no buffering
        Ok(())
    }
}
