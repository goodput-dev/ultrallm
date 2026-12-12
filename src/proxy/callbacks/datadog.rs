//! Datadog APM integration callback
//!
//! Sends traces and metrics to Datadog APM for monitoring LLM requests.

use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde::Serialize;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

use super::{
    CallbackContext, CallbackProvider, CallbackRequestData, CallbackResponseData, CallbackStatus,
};

/// Datadog trace span
#[derive(Debug, Clone, Serialize)]
struct DatadogSpan {
    /// Trace ID
    trace_id: u64,
    /// Span ID
    span_id: u64,
    /// Parent span ID (0 if root)
    parent_id: u64,
    /// Service name
    service: String,
    /// Resource name (e.g., model name)
    resource: String,
    /// Operation name
    name: String,
    /// Span type
    #[serde(rename = "type")]
    span_type: String,
    /// Start time in nanoseconds
    start: i64,
    /// Duration in nanoseconds
    duration: i64,
    /// Error flag (1 if error, 0 otherwise)
    error: i32,
    /// Metadata tags
    meta: std::collections::HashMap<String, String>,
    /// Numeric metrics
    metrics: std::collections::HashMap<String, f64>,
}

/// Datadog callback provider
pub struct DatadogCallback {
    /// HTTP client
    client: Client,
    /// API key
    api_key: String,
    /// Datadog site (e.g., datadoghq.com)
    site: String,
    /// Service name
    service_name: String,
    /// Environment
    env: String,
    /// Buffer for batching spans
    buffer: Arc<Mutex<Vec<DatadogSpan>>>,
    /// Batch size before flushing
    batch_size: usize,
}

impl DatadogCallback {
    /// Create a new Datadog callback
    pub fn new(
        api_key: String,
        site: Option<String>,
        service_name: Option<String>,
        env: Option<String>,
        batch_size: Option<usize>,
    ) -> Self {
        Self {
            client: Client::new(),
            api_key,
            site: site.unwrap_or_else(|| "datadoghq.com".to_string()),
            service_name: service_name.unwrap_or_else(|| "ultrallm".to_string()),
            env: env.unwrap_or_else(|| "production".to_string()),
            buffer: Arc::new(Mutex::new(Vec::new())),
            batch_size: batch_size.unwrap_or(100),
        }
    }

    /// Convert trace ID string to u64 (hash if not numeric)
    fn parse_trace_id(trace_id: &str) -> u64 {
        trace_id.parse::<u64>().unwrap_or_else(|_| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            trace_id.hash(&mut hasher);
            hasher.finish()
        })
    }

    /// Send spans to Datadog
    async fn send_spans(&self, spans: Vec<DatadogSpan>) -> Result<()> {
        if spans.is_empty() {
            return Ok(());
        }

        let url = format!("https://trace.agent.{}/api/v0.2/traces", self.site);

        // Datadog expects traces as [[span1, span2, ...]]
        let traces = vec![spans];

        self.client
            .put(&url)
            .header("Content-Type", "application/json")
            .header("DD-API-KEY", &self.api_key)
            .json(&traces)
            .send()
            .await?;

        Ok(())
    }

    /// Flush buffered spans
    async fn flush_buffer(&self) -> Result<()> {
        let spans = {
            let mut buffer = self.buffer.lock().await;
            std::mem::take(&mut *buffer)
        };

        if !spans.is_empty() {
            self.send_spans(spans).await?;
        }

        Ok(())
    }
}

#[async_trait]
impl CallbackProvider for DatadogCallback {
    fn name(&self) -> &str {
        "datadog"
    }

    async fn on_request_start(
        &self,
        ctx: &CallbackContext,
        _request: &CallbackRequestData,
    ) -> Result<()> {
        // For Datadog, we typically create the span at the end with full timing info
        // Just log that we started tracking
        tracing::debug!(
            trace_id = %ctx.trace_id,
            model = %ctx.model,
            "Datadog: tracking request start"
        );
        Ok(())
    }

    async fn on_request_end(
        &self,
        ctx: &CallbackContext,
        _request: &CallbackRequestData,
        response: &CallbackResponseData,
    ) -> Result<()> {
        let trace_id = Self::parse_trace_id(&ctx.trace_id);
        let span_id = Self::parse_trace_id(&ctx.span_id);
        let parent_id = ctx
            .parent_span_id
            .as_ref()
            .map(|p| Self::parse_trace_id(p))
            .unwrap_or(0);

        // Duration in nanoseconds
        let duration_ns = (response.latency_ms as i64) * 1_000_000;

        // Start time in nanoseconds (current - duration)
        let now_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        let start_ns = now_ns - duration_ns;

        let mut meta = std::collections::HashMap::new();
        meta.insert("model".to_string(), ctx.model.clone());
        meta.insert("provider".to_string(), ctx.provider.clone());
        meta.insert("env".to_string(), self.env.clone());

        if let Some(user_id) = &ctx.user_id {
            meta.insert("user_id".to_string(), user_id.clone());
        }

        if response.status == CallbackStatus::Error {
            if let Some(error) = &response.error {
                meta.insert("error.message".to_string(), error.clone());
                meta.insert("error.type".to_string(), "LLMError".to_string());
            }
        }

        let mut metrics = std::collections::HashMap::new();
        if let Some(usage) = &response.usage {
            metrics.insert("llm.prompt_tokens".to_string(), usage.prompt_tokens as f64);
            metrics.insert(
                "llm.completion_tokens".to_string(),
                usage.completion_tokens as f64,
            );
            metrics.insert("llm.total_tokens".to_string(), usage.total_tokens as f64);
        }
        metrics.insert("llm.latency_ms".to_string(), response.latency_ms as f64);

        let span = DatadogSpan {
            trace_id,
            span_id,
            parent_id,
            service: self.service_name.clone(),
            resource: ctx.model.clone(),
            name: "llm.request".to_string(),
            span_type: "llm".to_string(),
            start: start_ns,
            duration: duration_ns,
            error: if response.status == CallbackStatus::Error {
                1
            } else {
                0
            },
            meta,
            metrics,
        };

        // Add to buffer
        let should_flush = {
            let mut buffer = self.buffer.lock().await;
            buffer.push(span);
            buffer.len() >= self.batch_size
        };

        if should_flush {
            self.flush_buffer().await?;
        }

        Ok(())
    }

    async fn on_error(&self, ctx: &CallbackContext, error: &str) -> Result<()> {
        tracing::warn!(
            trace_id = %ctx.trace_id,
            error = %error,
            "Datadog: tracking error"
        );

        // Create an error span
        let trace_id = Self::parse_trace_id(&ctx.trace_id);
        let span_id = Self::parse_trace_id(&ctx.span_id);

        let now_ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);

        let mut meta = std::collections::HashMap::new();
        meta.insert("error.message".to_string(), error.to_string());
        meta.insert("error.type".to_string(), "LLMError".to_string());
        meta.insert("model".to_string(), ctx.model.clone());
        meta.insert("provider".to_string(), ctx.provider.clone());

        let span = DatadogSpan {
            trace_id,
            span_id,
            parent_id: 0,
            service: self.service_name.clone(),
            resource: ctx.model.clone(),
            name: "llm.error".to_string(),
            span_type: "llm".to_string(),
            start: now_ns,
            duration: 0,
            error: 1,
            meta,
            metrics: std::collections::HashMap::new(),
        };

        let mut buffer = self.buffer.lock().await;
        buffer.push(span);

        Ok(())
    }

    fn is_async(&self) -> bool {
        true
    }

    async fn flush(&self) -> Result<()> {
        self.flush_buffer().await
    }
}
