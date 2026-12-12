//! Metrics collection and reporting system
//!
//! Provides a flexible telemetry system with pluggable backends:
//! - Prometheus (default)
//! - OpenTelemetry
//! - Multi-backend (both)
//! - No-op (disabled)

use anyhow::Result;
use std::sync::Arc;

use super::config::MetricsConfig;
use super::database::DatabaseAdapter;

pub mod backend;
pub mod prometheus_metrics;

#[allow(unused_imports)]
pub use backend::{
    create_backend, Labels, MultiBackend, NoOpBackend, OpenTelemetryBackend, PrometheusBackend,
    TelemetryBackend,
};

/// Metrics service for collecting and reporting metrics
pub struct MetricsService {
    /// Telemetry backend for metrics collection
    backend: Arc<dyn TelemetryBackend>,
    /// Prometheus registry (for backwards compatibility with /metrics endpoint)
    prometheus_backend: Option<Arc<PrometheusBackend>>,
    /// Database for persistent metrics storage
    database: Arc<dyn DatabaseAdapter>,
    /// Service name for labeling
    service_name: String,
}

impl MetricsService {
    /// Create new metrics service
    pub async fn new(
        config: Option<MetricsConfig>,
        database: Arc<dyn DatabaseAdapter>,
    ) -> Result<Self> {
        let service_name = "ultrallm".to_string();

        // Determine backend type from config
        let backend_type = config
            .as_ref()
            .and_then(|c| c.backend.as_ref())
            .map(|s| s.as_str())
            .unwrap_or("prometheus");

        // Create appropriate backend
        let (backend, prometheus_backend): (
            Arc<dyn TelemetryBackend>,
            Option<Arc<PrometheusBackend>>,
        ) = match backend_type {
            "prometheus" => {
                let prom = Arc::new(PrometheusBackend::default());
                (prom.clone() as Arc<dyn TelemetryBackend>, Some(prom))
            }
            "opentelemetry" | "otel" => {
                let otel = Arc::new(OpenTelemetryBackend::new(&service_name));
                (otel as Arc<dyn TelemetryBackend>, None)
            }
            "both" | "multi" => {
                let prom = Arc::new(PrometheusBackend::default());
                let otel = Arc::new(OpenTelemetryBackend::new(&service_name));
                let multi = Arc::new(MultiBackend::new(vec![
                    prom.clone() as Arc<dyn TelemetryBackend>,
                    otel as Arc<dyn TelemetryBackend>,
                ]));
                (multi as Arc<dyn TelemetryBackend>, Some(prom))
            }
            "none" | "disabled" => (Arc::new(NoOpBackend) as Arc<dyn TelemetryBackend>, None),
            _ => {
                tracing::warn!(
                    "Unknown metrics backend '{}', using prometheus",
                    backend_type
                );
                let prom = Arc::new(PrometheusBackend::default());
                (prom.clone() as Arc<dyn TelemetryBackend>, Some(prom))
            }
        };

        tracing::info!(
            "Metrics service initialized with backend: {}",
            backend.name()
        );

        Ok(Self {
            backend,
            prometheus_backend,
            database,
            service_name,
        })
    }

    /// Record a generic HTTP request
    pub async fn record_request(
        &self,
        method: &str,
        path: &str,
        status_code: u16,
        duration_ms: u64,
    ) -> Result<()> {
        let labels = Labels::new();
        self.backend
            .record_request(method, path, status_code, duration_ms as f64, &labels)
            .await;
        Ok(())
    }

    /// Record a generic HTTP request with user context
    pub async fn record_request_with_user(
        &self,
        method: &str,
        path: &str,
        status_code: u16,
        duration_ms: u64,
        user_id: Option<uuid::Uuid>,
    ) -> Result<()> {
        let mut labels = Labels::new();
        if let Some(uid) = user_id {
            labels.insert("user_id".to_string(), uid.to_string());
        }
        self.backend
            .record_request(method, path, status_code, duration_ms as f64, &labels)
            .await;
        Ok(())
    }

    /// Get Prometheus registry for /metrics endpoint
    pub fn registry(&self) -> Option<&prometheus::Registry> {
        self.prometheus_backend.as_ref().map(|p| p.registry())
    }

    /// Record LLM request metrics
    #[allow(clippy::too_many_arguments)]
    pub async fn record_llm_request(
        &self,
        user_id: Option<uuid::Uuid>,
        api_key_id: Option<uuid::Uuid>,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        cost: f64,
        duration_ms: u64,
        success: bool,
    ) -> Result<()> {
        // Build labels with context
        let mut labels = Labels::new();
        if let Some(uid) = user_id {
            labels.insert("user_id".to_string(), uid.to_string());
        }
        if let Some(kid) = api_key_id {
            labels.insert("api_key_id".to_string(), kid.to_string());
        }

        // Record to telemetry backend
        self.backend
            .record_llm_request(
                model,
                provider,
                input_tokens,
                output_tokens,
                cost,
                duration_ms as f64,
                success,
                &labels,
            )
            .await;

        // Store in database for historical analytics
        if let Some(uid) = user_id {
            if let Err(e) = self
                .database
                .metrics()
                .record_request(
                    uid,
                    model,
                    provider,
                    input_tokens,
                    output_tokens,
                    cost,
                    duration_ms,
                    success,
                )
                .await
            {
                tracing::warn!("Failed to store metrics in database: {}", e);
            }
        }

        Ok(())
    }

    /// Record cache hit/miss
    pub async fn record_cache_event(&self, hit: bool, model: &str) {
        let mut labels = Labels::new();
        labels.insert("model".to_string(), model.to_string());
        labels.insert(
            "result".to_string(),
            if hit { "hit" } else { "miss" }.to_string(),
        );

        self.backend
            .increment_counter("cache_requests_total", 1, &labels)
            .await;
    }

    /// Record rate limit event
    pub async fn record_rate_limit(&self, user_id: Option<uuid::Uuid>, model: &str) {
        let mut labels = Labels::new();
        labels.insert("model".to_string(), model.to_string());
        if let Some(uid) = user_id {
            labels.insert("user_id".to_string(), uid.to_string());
        }

        self.backend
            .increment_counter("rate_limit_exceeded_total", 1, &labels)
            .await;
    }

    /// Record budget warning/exceeded
    pub async fn record_budget_event(
        &self,
        user_id: uuid::Uuid,
        event_type: &str,
        budget_used: f64,
        budget_limit: f64,
    ) {
        let mut labels = Labels::new();
        labels.insert("user_id".to_string(), user_id.to_string());
        labels.insert("event".to_string(), event_type.to_string());

        self.backend
            .increment_counter("budget_events_total", 1, &labels)
            .await;

        // Also record budget utilization
        let utilization = if budget_limit > 0.0 {
            budget_used / budget_limit * 100.0
        } else {
            0.0
        };
        self.backend
            .set_gauge("budget_utilization_percent", utilization, &labels)
            .await;
    }

    /// Record provider health
    pub async fn record_provider_health(
        &self,
        provider: &str,
        deployment_id: &str,
        healthy: bool,
        latency_ms: f64,
    ) {
        let mut labels = Labels::new();
        labels.insert("provider".to_string(), provider.to_string());
        labels.insert("deployment_id".to_string(), deployment_id.to_string());

        self.backend
            .set_gauge("provider_healthy", if healthy { 1.0 } else { 0.0 }, &labels)
            .await;
        self.backend
            .observe_histogram("provider_latency_ms", latency_ms, &labels)
            .await;
    }

    /// Record active connections
    pub async fn record_active_connections(&self, count: u64) {
        let labels = Labels::new();
        self.backend
            .set_gauge("active_connections", count as f64, &labels)
            .await;
    }

    /// Record streaming tokens
    pub async fn record_streaming_tokens(&self, model: &str, provider: &str, tokens: u32) {
        let mut labels = Labels::new();
        labels.insert("model".to_string(), model.to_string());
        labels.insert("provider".to_string(), provider.to_string());

        self.backend
            .increment_counter("streaming_tokens_total", tokens as u64, &labels)
            .await;
    }

    /// Get request metrics for a time period
    pub async fn get_request_metrics(
        &self,
        start: chrono::DateTime<chrono::Utc>,
        end: chrono::DateTime<chrono::Utc>,
        user_id: Option<uuid::Uuid>,
    ) -> Result<RequestMetrics> {
        // Query database for aggregated metrics
        let metrics = self
            .database
            .metrics()
            .get_aggregated_metrics(start, end, user_id)
            .await?;

        Ok(metrics)
    }

    /// Get metrics by model
    pub async fn get_metrics_by_model(
        &self,
        start: chrono::DateTime<chrono::Utc>,
        end: chrono::DateTime<chrono::Utc>,
        user_id: Option<uuid::Uuid>,
    ) -> Result<Vec<ModelMetrics>> {
        self.database
            .metrics()
            .get_metrics_by_model(start, end, user_id)
            .await
    }

    /// Get metrics by provider
    pub async fn get_metrics_by_provider(
        &self,
        start: chrono::DateTime<chrono::Utc>,
        end: chrono::DateTime<chrono::Utc>,
        user_id: Option<uuid::Uuid>,
    ) -> Result<Vec<ProviderMetrics>> {
        self.database
            .metrics()
            .get_metrics_by_provider(start, end, user_id)
            .await
    }

    /// Get real-time metrics snapshot
    pub async fn get_realtime_metrics(&self) -> Result<RealtimeMetrics> {
        // Get current metrics from backend
        let _labels = Labels::new();

        // These would typically come from the backend's internal state
        // For now, return a snapshot based on recent database queries
        let now = chrono::Utc::now();
        let one_minute_ago = now - chrono::Duration::minutes(1);

        let recent = self
            .database
            .metrics()
            .get_aggregated_metrics(one_minute_ago, now, None)
            .await
            .unwrap_or_default();

        Ok(RealtimeMetrics {
            requests_per_minute: recent.total_requests as f64,
            tokens_per_minute: recent.total_tokens as f64,
            cost_per_minute: recent.total_cost,
            error_rate: if recent.total_requests > 0 {
                recent.failed_requests as f64 / recent.total_requests as f64
            } else {
                0.0
            },
            avg_latency_ms: recent.average_latency,
            active_models: Vec::new(), // Would need to track this
        })
    }

    /// Get telemetry backend name
    pub fn backend_name(&self) -> &str {
        self.backend.name()
    }

    /// Flush metrics to backends
    pub async fn flush(&self) -> Result<()> {
        self.backend.flush().await
    }
}

/// Aggregated request metrics
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RequestMetrics {
    pub total_requests: u64,
    pub successful_requests: u64,
    pub failed_requests: u64,
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_cost: f64,
    pub average_latency: f64,
    pub p50_latency: f64,
    pub p95_latency: f64,
    pub p99_latency: f64,
}

/// Metrics by model
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelMetrics {
    pub model: String,
    pub requests: u64,
    pub tokens: u64,
    pub cost: f64,
    pub avg_latency: f64,
    pub error_rate: f64,
}

/// Metrics by provider
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProviderMetrics {
    pub provider: String,
    pub requests: u64,
    pub tokens: u64,
    pub cost: f64,
    pub avg_latency: f64,
    pub error_rate: f64,
}

/// Real-time metrics snapshot
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RealtimeMetrics {
    pub requests_per_minute: f64,
    pub tokens_per_minute: f64,
    pub cost_per_minute: f64,
    pub error_rate: f64,
    pub avg_latency_ms: f64,
    pub active_models: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_metrics_service_creation() {
        // This would need a mock database adapter
        // For now, just test that the types compile
        let _labels = Labels::new();
    }
}
