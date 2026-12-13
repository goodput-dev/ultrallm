//! Telemetry backend trait and implementations
//!
//! Provides an abstraction layer for different metrics/telemetry backends:
//! - Prometheus (default)
//! - OpenTelemetry
//! - Datadog (placeholder)
//! - Custom implementations

use anyhow::Result;
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

/// Labels for metrics (key-value pairs)
pub type Labels = HashMap<String, String>;

/// `labels` as the name-to-value map Prometheus vectors look series up by.
fn by_name(labels: &Labels) -> HashMap<&str, &str> {
    labels
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

/// Telemetry backend trait for pluggable metrics collection
// async_trait rewrites method spans, so the lint must be allowed at trait level.
#[allow(clippy::too_many_arguments)]
#[async_trait]
pub trait TelemetryBackend: Send + Sync {
    /// Record a counter increment
    async fn increment_counter(&self, name: &str, value: u64, labels: &Labels);

    /// Record a gauge value
    async fn set_gauge(&self, name: &str, value: f64, labels: &Labels);

    /// Record a histogram observation
    async fn observe_histogram(&self, name: &str, value: f64, labels: &Labels);

    /// Record request metrics (convenience method)
    async fn record_request(
        &self,
        method: &str,
        path: &str,
        status_code: u16,
        duration_ms: f64,
        labels: &Labels,
    ) {
        let mut req_labels = labels.clone();
        req_labels.insert("method".to_string(), method.to_string());
        req_labels.insert("path".to_string(), path.to_string());
        req_labels.insert("status".to_string(), status_code.to_string());

        self.increment_counter("http_requests_total", 1, &req_labels)
            .await;
        self.observe_histogram("http_request_duration_ms", duration_ms, &req_labels)
            .await;

        if status_code >= 400 {
            self.increment_counter("http_errors_total", 1, &req_labels)
                .await;
        }
    }

    /// Record LLM-specific metrics
    async fn record_llm_request(
        &self,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        cost: f64,
        duration_ms: f64,
        success: bool,
        labels: &Labels,
    ) {
        let mut llm_labels = labels.clone();
        llm_labels.insert("model".to_string(), model.to_string());
        llm_labels.insert("provider".to_string(), provider.to_string());
        llm_labels.insert("success".to_string(), success.to_string());

        self.increment_counter("llm_requests_total", 1, &llm_labels)
            .await;
        self.increment_counter("llm_input_tokens_total", input_tokens as u64, &llm_labels)
            .await;
        self.increment_counter("llm_output_tokens_total", output_tokens as u64, &llm_labels)
            .await;
        self.observe_histogram("llm_cost_usd", cost, &llm_labels)
            .await;
        self.observe_histogram("llm_request_duration_ms", duration_ms, &llm_labels)
            .await;
        self.observe_histogram(
            "llm_latency_per_token_ms",
            if output_tokens > 0 {
                duration_ms / output_tokens as f64
            } else {
                0.0
            },
            &llm_labels,
        )
        .await;

        if !success {
            self.increment_counter("llm_errors_total", 1, &llm_labels)
                .await;
        }
    }

    /// Get backend name
    fn name(&self) -> &str;

    /// Check if backend is available
    async fn is_available(&self) -> bool;

    /// Flush any buffered metrics
    async fn flush(&self) -> Result<()> {
        Ok(())
    }
}

/// Prometheus telemetry backend
pub struct PrometheusBackend {
    registry: prometheus::Registry,
    counters: Arc<tokio::sync::RwLock<HashMap<String, prometheus::IntCounterVec>>>,
    gauges: Arc<tokio::sync::RwLock<HashMap<String, prometheus::GaugeVec>>>,
    histograms: Arc<tokio::sync::RwLock<HashMap<String, prometheus::HistogramVec>>>,
}

impl PrometheusBackend {
    /// Create a new Prometheus backend
    pub fn new() -> Result<Self> {
        Ok(Self {
            registry: prometheus::Registry::new(),
            counters: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            gauges: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            histograms: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        })
    }

    /// Create with existing registry
    pub fn with_registry(registry: prometheus::Registry) -> Self {
        Self {
            registry,
            counters: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            gauges: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            histograms: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        }
    }

    /// Get the Prometheus registry
    pub fn registry(&self) -> &prometheus::Registry {
        &self.registry
    }

    /// Get or create a counter
    async fn get_or_create_counter(
        &self,
        name: &str,
        labels: &Labels,
    ) -> prometheus::IntCounterVec {
        let mut counters = self.counters.write().await;

        if let Some(counter) = counters.get(name) {
            return counter.clone();
        }

        let label_names: Vec<&str> = labels.keys().map(|s| s.as_str()).collect();
        let counter = prometheus::IntCounterVec::new(
            prometheus::Opts::new(name, format!("{} counter", name)),
            &label_names,
        )
        .expect("Failed to create counter");

        if self.registry.register(Box::new(counter.clone())).is_err() {
            // Counter might already be registered, try to get it
            tracing::debug!("Counter {} already registered", name);
        }

        counters.insert(name.to_string(), counter.clone());
        counter
    }

    /// Get or create a gauge
    async fn get_or_create_gauge(&self, name: &str, labels: &Labels) -> prometheus::GaugeVec {
        let mut gauges = self.gauges.write().await;

        if let Some(gauge) = gauges.get(name) {
            return gauge.clone();
        }

        let label_names: Vec<&str> = labels.keys().map(|s| s.as_str()).collect();
        let gauge = prometheus::GaugeVec::new(
            prometheus::Opts::new(name, format!("{} gauge", name)),
            &label_names,
        )
        .expect("Failed to create gauge");

        if self.registry.register(Box::new(gauge.clone())).is_err() {
            tracing::debug!("Gauge {} already registered", name);
        }

        gauges.insert(name.to_string(), gauge.clone());
        gauge
    }

    /// Get or create a histogram
    async fn get_or_create_histogram(
        &self,
        name: &str,
        labels: &Labels,
    ) -> prometheus::HistogramVec {
        let mut histograms = self.histograms.write().await;

        if let Some(histogram) = histograms.get(name) {
            return histogram.clone();
        }

        let label_names: Vec<&str> = labels.keys().map(|s| s.as_str()).collect();

        // Choose appropriate buckets based on metric name
        let buckets = if name.contains("duration") || name.contains("latency") {
            vec![
                1.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0, 10000.0,
            ]
        } else if name.contains("cost") {
            vec![0.0001, 0.001, 0.01, 0.1, 0.5, 1.0, 5.0, 10.0, 50.0, 100.0]
        } else if name.contains("tokens") {
            vec![
                10.0, 50.0, 100.0, 500.0, 1000.0, 5000.0, 10000.0, 50000.0, 100000.0,
            ]
        } else {
            prometheus::DEFAULT_BUCKETS.to_vec()
        };

        let histogram = prometheus::HistogramVec::new(
            prometheus::HistogramOpts::new(name, format!("{} histogram", name)).buckets(buckets),
            &label_names,
        )
        .expect("Failed to create histogram");

        if self.registry.register(Box::new(histogram.clone())).is_err() {
            tracing::debug!("Histogram {} already registered", name);
        }

        histograms.insert(name.to_string(), histogram.clone());
        histogram
    }
}

impl Default for PrometheusBackend {
    fn default() -> Self {
        Self::new().expect("Failed to create default Prometheus backend")
    }
}

#[async_trait]
impl TelemetryBackend for PrometheusBackend {
    async fn increment_counter(&self, name: &str, value: u64, labels: &Labels) {
        if labels.is_empty() {
            // Handle empty labels case
            let mut counters = self.counters.write().await;
            if !counters.contains_key(name) {
                let counter = prometheus::IntCounter::new(name, format!("{} counter", name))
                    .expect("Failed to create counter");
                let _ = self.registry.register(Box::new(counter.clone()));
                // Store as a vec with no labels
                let counter_vec = prometheus::IntCounterVec::new(
                    prometheus::Opts::new(name, format!("{} counter", name)),
                    &[],
                )
                .expect("Failed to create counter vec");
                let _ = self.registry.register(Box::new(counter_vec.clone()));
                counters.insert(name.to_string(), counter_vec);
            }
            if let Some(counter) = counters.get(name) {
                counter.with_label_values::<&str>(&[]).inc_by(value);
            }
            return;
        }

        let counter = self.get_or_create_counter(name, labels).await;
        // Look the series up by label NAME: `labels` is a HashMap, so the order of its
        // values() need not match the order of the names the metric was created with.
        match counter.get_metric_with(&by_name(labels)) {
            Ok(m) => m.inc_by(value),
            Err(e) => tracing::debug!("metric {}: label mismatch: {}", name, e),
        }
    }

    async fn set_gauge(&self, name: &str, value: f64, labels: &Labels) {
        if labels.is_empty() {
            let mut gauges = self.gauges.write().await;
            if !gauges.contains_key(name) {
                let gauge_vec = prometheus::GaugeVec::new(
                    prometheus::Opts::new(name, format!("{} gauge", name)),
                    &[],
                )
                .expect("Failed to create gauge vec");
                let _ = self.registry.register(Box::new(gauge_vec.clone()));
                gauges.insert(name.to_string(), gauge_vec);
            }
            if let Some(gauge) = gauges.get(name) {
                gauge.with_label_values::<&str>(&[]).set(value);
            }
            return;
        }

        let gauge = self.get_or_create_gauge(name, labels).await;
        // Look the series up by label NAME: `labels` is a HashMap, so the order of its
        // values() need not match the order of the names the metric was created with.
        match gauge.get_metric_with(&by_name(labels)) {
            Ok(m) => m.set(value),
            Err(e) => tracing::debug!("metric {}: label mismatch: {}", name, e),
        }
    }

    async fn observe_histogram(&self, name: &str, value: f64, labels: &Labels) {
        if labels.is_empty() {
            let mut histograms = self.histograms.write().await;
            if !histograms.contains_key(name) {
                let histogram_vec = prometheus::HistogramVec::new(
                    prometheus::HistogramOpts::new(name, format!("{} histogram", name)),
                    &[],
                )
                .expect("Failed to create histogram vec");
                let _ = self.registry.register(Box::new(histogram_vec.clone()));
                histograms.insert(name.to_string(), histogram_vec);
            }
            if let Some(histogram) = histograms.get(name) {
                histogram.with_label_values::<&str>(&[]).observe(value);
            }
            return;
        }

        let histogram = self.get_or_create_histogram(name, labels).await;
        // Look the series up by label NAME: `labels` is a HashMap, so the order of its
        // values() need not match the order of the names the metric was created with.
        match histogram.get_metric_with(&by_name(labels)) {
            Ok(m) => m.observe(value),
            Err(e) => tracing::debug!("metric {}: label mismatch: {}", name, e),
        }
    }

    fn name(&self) -> &str {
        "prometheus"
    }

    async fn is_available(&self) -> bool {
        true
    }
}

/// OpenTelemetry telemetry backend
/// Note: Using a simplified implementation compatible with opentelemetry 0.20
pub struct OpenTelemetryBackend {
    meter: opentelemetry::metrics::Meter,
    counters: Arc<tokio::sync::RwLock<HashMap<String, opentelemetry::metrics::Counter<u64>>>>,
    histograms: Arc<tokio::sync::RwLock<HashMap<String, opentelemetry::metrics::Histogram<f64>>>>,
    // Note: OpenTelemetry 0.20 doesn't have a direct Gauge type, use UpDownCounter for gauge-like behavior
    gauges: Arc<tokio::sync::RwLock<HashMap<String, opentelemetry::metrics::UpDownCounter<f64>>>>,
}

impl OpenTelemetryBackend {
    /// Create a new OpenTelemetry backend
    pub fn new(_service_name: &str) -> Self {
        let meter = opentelemetry::global::meter("ultrallm");
        Self {
            meter,
            counters: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            histograms: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            gauges: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        }
    }

    /// Get or create a counter
    async fn get_or_create_counter(&self, name: &str) -> opentelemetry::metrics::Counter<u64> {
        let mut counters = self.counters.write().await;

        if let Some(counter) = counters.get(name) {
            return counter.clone();
        }

        // Leak the string to get a 'static lifetime (metric names live forever)
        let static_name: &'static str = Box::leak(name.to_string().into_boxed_str());
        let counter = self
            .meter
            .u64_counter(static_name)
            .with_description(format!("{} counter", name))
            .build();

        counters.insert(name.to_string(), counter.clone());
        counter
    }

    /// Get or create a gauge (using UpDownCounter)
    async fn get_or_create_gauge(&self, name: &str) -> opentelemetry::metrics::UpDownCounter<f64> {
        let mut gauges = self.gauges.write().await;

        if let Some(gauge) = gauges.get(name) {
            return gauge.clone();
        }

        // Leak the string to get a 'static lifetime (metric names live forever)
        let static_name: &'static str = Box::leak(name.to_string().into_boxed_str());
        let gauge = self
            .meter
            .f64_up_down_counter(static_name)
            .with_description(format!("{} gauge", name))
            .build();

        gauges.insert(name.to_string(), gauge.clone());
        gauge
    }

    /// Get or create a histogram
    async fn get_or_create_histogram(&self, name: &str) -> opentelemetry::metrics::Histogram<f64> {
        let mut histograms = self.histograms.write().await;

        if let Some(histogram) = histograms.get(name) {
            return histogram.clone();
        }

        // Leak the string to get a 'static lifetime (metric names live forever)
        let static_name: &'static str = Box::leak(name.to_string().into_boxed_str());
        let histogram = self
            .meter
            .f64_histogram(static_name)
            .with_description(format!("{} histogram", name))
            .build();

        histograms.insert(name.to_string(), histogram.clone());
        histogram
    }

    /// Convert labels to OpenTelemetry attributes
    fn labels_to_attributes(labels: &Labels) -> Vec<opentelemetry::KeyValue> {
        labels
            .iter()
            .map(|(k, v)| opentelemetry::KeyValue::new(k.clone(), v.clone()))
            .collect()
    }
}

#[async_trait]
impl TelemetryBackend for OpenTelemetryBackend {
    async fn increment_counter(&self, name: &str, value: u64, labels: &Labels) {
        let counter = self.get_or_create_counter(name).await;
        let attributes = Self::labels_to_attributes(labels);
        counter.add(value, &attributes);
    }

    async fn set_gauge(&self, name: &str, value: f64, labels: &Labels) {
        // Note: UpDownCounter doesn't support set, only add
        // For true gauge behavior, would need ObservableGauge with callbacks
        let gauge = self.get_or_create_gauge(name).await;
        let attributes = Self::labels_to_attributes(labels);
        gauge.add(value, &attributes);
    }

    async fn observe_histogram(&self, name: &str, value: f64, labels: &Labels) {
        let histogram = self.get_or_create_histogram(name).await;
        let attributes = Self::labels_to_attributes(labels);
        histogram.record(value, &attributes);
    }

    fn name(&self) -> &str {
        "opentelemetry"
    }

    async fn is_available(&self) -> bool {
        true
    }
}

/// Multi-backend telemetry that sends to multiple backends
pub struct MultiBackend {
    backends: Vec<Arc<dyn TelemetryBackend>>,
}

impl MultiBackend {
    /// Create a new multi-backend
    pub fn new(backends: Vec<Arc<dyn TelemetryBackend>>) -> Self {
        Self { backends }
    }

    /// Add a backend
    pub fn add_backend(&mut self, backend: Arc<dyn TelemetryBackend>) {
        self.backends.push(backend);
    }
}

#[async_trait]
impl TelemetryBackend for MultiBackend {
    async fn increment_counter(&self, name: &str, value: u64, labels: &Labels) {
        for backend in &self.backends {
            backend.increment_counter(name, value, labels).await;
        }
    }

    async fn set_gauge(&self, name: &str, value: f64, labels: &Labels) {
        for backend in &self.backends {
            backend.set_gauge(name, value, labels).await;
        }
    }

    async fn observe_histogram(&self, name: &str, value: f64, labels: &Labels) {
        for backend in &self.backends {
            backend.observe_histogram(name, value, labels).await;
        }
    }

    fn name(&self) -> &str {
        "multi"
    }

    async fn is_available(&self) -> bool {
        self.backends.iter().any(|_b| {
            // Can't easily check async in sync context, assume true
            true
        })
    }

    async fn flush(&self) -> Result<()> {
        for backend in &self.backends {
            backend.flush().await?;
        }
        Ok(())
    }
}

/// No-op telemetry backend for disabled metrics
pub struct NoOpBackend;

#[async_trait]
impl TelemetryBackend for NoOpBackend {
    async fn increment_counter(&self, _name: &str, _value: u64, _labels: &Labels) {}
    async fn set_gauge(&self, _name: &str, _value: f64, _labels: &Labels) {}
    async fn observe_histogram(&self, _name: &str, _value: f64, _labels: &Labels) {}

    fn name(&self) -> &str {
        "noop"
    }

    async fn is_available(&self) -> bool {
        true
    }
}

/// Create a telemetry backend from configuration
pub fn create_backend(backend_type: &str, service_name: &str) -> Arc<dyn TelemetryBackend> {
    match backend_type.to_lowercase().as_str() {
        "prometheus" => Arc::new(PrometheusBackend::default()),
        "opentelemetry" | "otel" => Arc::new(OpenTelemetryBackend::new(service_name)),
        "none" | "disabled" => Arc::new(NoOpBackend),
        _ => {
            tracing::warn!(
                "Unknown telemetry backend '{}', using prometheus",
                backend_type
            );
            Arc::new(PrometheusBackend::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_prometheus_backend() {
        let backend = PrometheusBackend::default();

        let mut labels = Labels::new();
        labels.insert("method".to_string(), "GET".to_string());
        labels.insert("path".to_string(), "/api/test".to_string());

        backend.increment_counter("test_counter", 1, &labels).await;
        backend.set_gauge("test_gauge", 42.0, &labels).await;
        backend
            .observe_histogram("test_histogram", 100.0, &labels)
            .await;

        assert!(backend.is_available().await);
        assert_eq!(backend.name(), "prometheus");
    }

    /// Each value stays on its own label name, however the HashMap orders the labels.
    /// Before the fix, `http_requests_total` showed series such as
    /// `{method="200",path="/v1/chat/completions",status="POST"}`.
    #[tokio::test]
    async fn label_values_stay_on_their_names() {
        let backend = PrometheusBackend::default();
        for i in 0..50 {
            // Fresh maps with many entries make a different iteration order likely.
            let mut labels = Labels::new();
            labels.insert("method".to_string(), "POST".to_string());
            labels.insert("path".to_string(), "/v1/chat/completions".to_string());
            labels.insert("status".to_string(), "200".to_string());
            for j in 0..i % 5 {
                labels.insert(format!("pad_{j}"), "x".to_string());
                labels.remove(&format!("pad_{j}"));
            }
            backend
                .increment_counter("http_requests_total", 1, &labels)
                .await;
            backend
                .observe_histogram("http_request_duration_ms", 12.0, &labels)
                .await;
        }
        let text = prometheus::TextEncoder::new()
            .encode_to_string(&backend.registry().gather())
            .unwrap();
        for line in text
            .lines()
            .filter(|l| l.starts_with("http_requests_total{"))
        {
            assert!(line.contains(r#"method="POST""#), "{line}");
            assert!(line.contains(r#"path="/v1/chat/completions""#), "{line}");
            assert!(line.contains(r#"status="200""#), "{line}");
        }
        assert!(text.contains("http_requests_total{"), "{text}");
        assert!(
            text.contains(" 50"),
            "all 50 increments on one series: {text}"
        );
    }

    #[tokio::test]
    async fn test_opentelemetry_backend() {
        let backend = OpenTelemetryBackend::new("test-service");

        let mut labels = Labels::new();
        labels.insert("model".to_string(), "gpt-4".to_string());

        backend.increment_counter("otel_counter", 5, &labels).await;
        backend.set_gauge("otel_gauge", 2.5, &labels).await;
        backend
            .observe_histogram("otel_histogram", 50.0, &labels)
            .await;

        assert!(backend.is_available().await);
        assert_eq!(backend.name(), "opentelemetry");
    }

    #[tokio::test]
    async fn test_multi_backend() {
        let prometheus = Arc::new(PrometheusBackend::default()) as Arc<dyn TelemetryBackend>;
        let otel = Arc::new(OpenTelemetryBackend::new("test-service")) as Arc<dyn TelemetryBackend>;

        let multi = MultiBackend::new(vec![prometheus, otel]);

        let labels = Labels::new();
        multi.increment_counter("multi_counter", 1, &labels).await;

        assert_eq!(multi.name(), "multi");
    }

    #[tokio::test]
    async fn test_noop_backend() {
        let backend = NoOpBackend;

        let labels = Labels::new();
        backend.increment_counter("noop_counter", 1, &labels).await;
        backend.set_gauge("noop_gauge", 1.0, &labels).await;
        backend
            .observe_histogram("noop_histogram", 1.0, &labels)
            .await;

        assert!(backend.is_available().await);
        assert_eq!(backend.name(), "noop");
    }
}
