# Telemetry System

UltraLLM provides a flexible, pluggable telemetry system with support for multiple backends. The system allows you to collect metrics, traces, and logs using your preferred observability stack.

## Overview

The telemetry system is built around the `TelemetryBackend` trait, enabling:

- **Multiple Backends**: Prometheus, OpenTelemetry, or both simultaneously
- **Unified API**: Same interface regardless of backend
- **Easy Switching**: Change backends without code modifications
- **Zero-Cost Option**: Disable telemetry entirely for minimal overhead

## Supported Backends

### 1. Prometheus (Default)

Industry-standard metrics collection with pull-based scraping.

**Use Case**: Kubernetes deployments, Grafana dashboards

**Configuration**:
```yaml
metrics:
  backend: "prometheus"
  prometheus:
    enabled: true
    endpoint: "/metrics"
    namespace: "ultrallm"
```

**Scrape Configuration** (Prometheus):
```yaml
scrape_configs:
  - job_name: 'ultrallm'
    static_configs:
      - targets: ['ultrallm:4000']
    metrics_path: '/metrics'
```

### 2. OpenTelemetry

Vendor-neutral observability framework supporting metrics, traces, and logs.

**Use Case**: Cloud-native environments, distributed tracing

**Configuration**:
```yaml
metrics:
  backend: "opentelemetry"
  opentelemetry:
    endpoint: "http://otel-collector:4317"
    service_name: "ultrallm"
    export_interval: 10  # seconds
```

**Supported Exporters**:
- OTLP (gRPC and HTTP)
- Jaeger
- Zipkin
- Any OTEL-compatible backend

### 3. Multi-Backend

Run multiple backends simultaneously for migration or redundancy.

**Use Case**: Migration periods, multi-cloud deployments

**Configuration**:
```yaml
metrics:
  backend: "multi"
  backends:
    - type: "prometheus"
      prometheus:
        enabled: true
        endpoint: "/metrics"
    - type: "opentelemetry"
      opentelemetry:
        endpoint: "http://otel-collector:4317"
```

### 4. No-Op (Disabled)

Completely disable metrics collection for minimal overhead.

**Use Case**: Development, testing, resource-constrained environments

**Configuration**:
```yaml
metrics:
  backend: "none"
```

## Available Metrics

### Request Metrics

| Metric | Type | Labels | Description |
|--------|------|--------|-------------|
| `llm_requests_total` | Counter | model, provider, status | Total LLM requests |
| `llm_request_duration_seconds` | Histogram | model, provider | Request latency |
| `llm_tokens_total` | Counter | model, provider, type | Token usage (input/output) |
| `llm_cost_total` | Counter | model, provider, user | Cost in USD |

### Cache Metrics

| Metric | Type | Labels | Description |
|--------|------|--------|-------------|
| `cache_hits_total` | Counter | cache_type | Cache hit count |
| `cache_misses_total` | Counter | cache_type | Cache miss count |
| `cache_size` | Gauge | cache_type | Current cache entries |

### Rate Limiting Metrics

| Metric | Type | Labels | Description |
|--------|------|--------|-------------|
| `rate_limit_hits_total` | Counter | limit_type, user | Rate limit triggers |
| `rate_limit_remaining` | Gauge | limit_type, user | Remaining quota |

### Budget Metrics

| Metric | Type | Labels | Description |
|--------|------|--------|-------------|
| `budget_usage` | Gauge | entity_type, entity_id | Current budget usage |
| `budget_exceeded_total` | Counter | entity_type | Budget exceeded events |

### Provider Health Metrics

| Metric | Type | Labels | Description |
|--------|------|--------|-------------|
| `provider_health` | Gauge | provider, deployment | Health status (0/1) |
| `provider_success_rate` | Gauge | provider, deployment | Success rate (0-1) |
| `circuit_breaker_state` | Gauge | deployment | Circuit state (0=closed, 1=open) |

## Usage Examples

### Basic Metrics Recording

```rust
use ultrallm::proxy::metrics::MetricsService;

// Record an LLM request
metrics_service.record_request(
    "gpt-4",
    "openai",
    100,   // input tokens
    50,    // output tokens
    0.005, // cost
    1250,  // latency ms
    true,  // success
).await;

// Record cache event
metrics_service.record_cache_event("hit", "memory").await;

// Record rate limit
metrics_service.record_rate_limit("user", "user-123", false).await;
```

### Accessing Prometheus Metrics

```bash
# Scrape metrics endpoint
curl http://localhost:4000/metrics

# Example output:
# HELP llm_requests_total Total LLM requests
# TYPE llm_requests_total counter
llm_requests_total{model="gpt-4",provider="openai",status="success"} 1234
llm_requests_total{model="gpt-4",provider="openai",status="error"} 12

# HELP llm_request_duration_seconds Request latency
# TYPE llm_request_duration_seconds histogram
llm_request_duration_seconds_bucket{model="gpt-4",provider="openai",le="0.5"} 100
llm_request_duration_seconds_bucket{model="gpt-4",provider="openai",le="1.0"} 500
```

### Grafana Dashboard Queries

```promql
# Request rate by model
sum(rate(llm_requests_total[5m])) by (model)

# Average latency by provider
avg(rate(llm_request_duration_seconds_sum[5m]) / rate(llm_request_duration_seconds_count[5m])) by (provider)

# Cost per hour
sum(increase(llm_cost_total[1h])) by (model)

# Cache hit ratio
sum(rate(cache_hits_total[5m])) / (sum(rate(cache_hits_total[5m])) + sum(rate(cache_misses_total[5m])))

# Provider success rate
avg(provider_success_rate) by (provider)
```

## Implementing Custom Backends

You can implement custom telemetry backends by implementing the `TelemetryBackend` trait:

```rust
use ultrallm::proxy::metrics::backend::{TelemetryBackend, Labels};
use async_trait::async_trait;

pub struct CustomBackend {
    // Your backend state
}

#[async_trait]
impl TelemetryBackend for CustomBackend {
    async fn increment_counter(&self, name: &str, value: u64, labels: &Labels) {
        // Send to your metrics system
    }

    async fn set_gauge(&self, name: &str, value: f64, labels: &Labels) {
        // Update gauge value
    }

    async fn observe_histogram(&self, name: &str, value: f64, labels: &Labels) {
        // Record histogram observation
    }

    async fn record_request(
        &self,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        cost: f64,
        duration_ms: u64,
        success: bool,
    ) {
        // Record complete request metrics
    }

    async fn record_llm_request(
        &self,
        model: &str,
        provider: &str,
        tokens: u32,
        cost: f64,
        latency_ms: u64,
        success: bool,
    ) {
        // Simplified request recording
    }

    fn name(&self) -> &str {
        "custom"
    }

    async fn is_available(&self) -> bool {
        true
    }

    async fn flush(&self) -> anyhow::Result<()> {
        // Flush any buffered metrics
        Ok(())
    }
}
```

## Database-Backed Metrics

In addition to real-time telemetry, UltraLLM stores metrics in the database for historical analysis:

```rust
// Get aggregated metrics for time range
let metrics = metrics_service.get_aggregated_metrics(
    start_time,
    end_time,
    Some(user_id),
).await?;

println!("Total requests: {}", metrics.total_requests);
println!("Total cost: ${}", metrics.total_cost);
println!("Average latency: {}ms", metrics.average_latency);

// Get metrics by model
let model_metrics = metrics_service.get_model_metrics(
    start_time,
    end_time,
    None, // all users
).await?;

for m in model_metrics {
    println!("{}: {} requests, ${} cost", m.model, m.requests, m.cost);
}

// Get metrics by provider
let provider_metrics = metrics_service.get_provider_metrics(
    start_time,
    end_time,
    None,
).await?;
```

## Callback Integrations

In addition to metrics backends, UltraLLM supports callback integrations for observability platforms.

### Langfuse

LLM-specific tracing and analytics platform:

```yaml
callbacks:
  langfuse:
    enabled: true
    public_key: "${LANGFUSE_PUBLIC_KEY}"
    secret_key: "${LANGFUSE_SECRET_KEY}"
    host: "https://cloud.langfuse.com"  # or self-hosted
    batch_size: 100
    flush_interval_ms: 5000
```

### Datadog APM

Send traces and metrics to Datadog:

```yaml
callbacks:
  datadog:
    enabled: true
    api_key: "${DD_API_KEY}"
    site: "datadoghq.com"       # datadoghq.com, datadoghq.eu, etc.
    service_name: "ultrallm"
    env: "production"
    batch_size: 100
```

**Features**:
- Distributed tracing with trace/span IDs
- LLM-specific metrics (tokens, latency, cost)
- Error tracking with full context
- Automatic batching for performance

### Sentry

Error tracking and performance monitoring:

```yaml
callbacks:
  sentry:
    enabled: true
    dsn: "${SENTRY_DSN}"
    environment: "production"
    release: "1.0.0"
    sample_rate: 1.0            # 0.0 to 1.0
```

**Features**:
- Automatic error capture for LLM failures
- Transaction tracing with trace context
- Configurable sampling rate
- Environment and release tracking

### Privacy Settings

Control what data is sent to callbacks:

```yaml
litellm_settings:
  turn_off_message_logging: true      # Redact message content
  redact_user_api_key_info: true      # Redact user/API key info
```

## Configuration Reference

### Full Configuration Example

```yaml
metrics:
  # Backend selection: prometheus, opentelemetry, multi, none
  backend: "prometheus"

  # Prometheus configuration
  prometheus:
    enabled: true
    endpoint: "/metrics"
    namespace: "ultrallm"

  # OpenTelemetry configuration
  opentelemetry:
    endpoint: "http://otel-collector:4317"
    service_name: "ultrallm"
    export_interval: 10
    headers:
      Authorization: "Bearer ${OTEL_TOKEN}"

  # Multi-backend configuration
  backends:
    - type: "prometheus"
      prometheus:
        enabled: true
    - type: "opentelemetry"
      opentelemetry:
        endpoint: "http://otel-collector:4317"

# Callback integrations
callbacks:
  langfuse:
    enabled: true
    public_key: "${LANGFUSE_PUBLIC_KEY}"
    secret_key: "${LANGFUSE_SECRET_KEY}"

  datadog:
    enabled: true
    api_key: "${DD_API_KEY}"
    service_name: "ultrallm"

  sentry:
    enabled: true
    dsn: "${SENTRY_DSN}"
```

### Environment Variables

| Variable | Description | Default |
|----------|-------------|---------|
| `METRICS_BACKEND` | Backend type | `prometheus` |
| `PROMETHEUS_ENDPOINT` | Metrics endpoint path | `/metrics` |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | OTLP endpoint | - |
| `OTEL_SERVICE_NAME` | Service name for traces | `ultrallm` |

## Best Practices

1. **Choose the Right Backend**:
   - Use Prometheus for Kubernetes/Grafana stacks
   - Use OpenTelemetry for cloud-native/distributed tracing
   - Use multi-backend during migrations

2. **Label Cardinality**:
   - Avoid high-cardinality labels (e.g., request IDs)
   - Use bounded labels (model names, provider names)

3. **Retention**:
   - Configure appropriate retention in your metrics backend
   - Use database metrics for long-term historical data

4. **Alerting**:
   - Set up alerts on error rates and latency percentiles
   - Monitor budget thresholds and rate limits

5. **Performance**:
   - Use async metrics recording
   - Batch writes when possible
   - Consider sampling for high-volume deployments

## Troubleshooting

### Metrics Not Appearing

1. Check if metrics endpoint is accessible:
   ```bash
   curl http://localhost:4000/metrics
   ```

2. Verify backend configuration in logs:
   ```
   INFO Telemetry backend initialized: prometheus
   ```

3. For OpenTelemetry, check collector connectivity:
   ```bash
   curl http://otel-collector:4317/health
   ```

### High Memory Usage

- Reduce histogram bucket count
- Lower metric cardinality
- Enable metric aggregation

### Missing Labels

- Verify labels are set before recording
- Check for empty string labels (filtered out)
