# Telemetry

UltraLLM provides pluggable telemetry backends for monitoring and observability. Telemetry is **opt-in and points only at infrastructure you configure** — UltraLLM never phones home, which is what makes it safe to run fully [air-gapped](../security/index.md).

## Backends

| Backend | Use Case |
|---------|----------|
| `prometheus` | Metrics scraping, Grafana dashboards |
| `opentelemetry` | Distributed tracing, vendor-agnostic |
| `both` (alias `multi`) | Prometheus + OpenTelemetry simultaneously |
| `none` | Disable telemetry |

## Configuration

### Prometheus

```yaml
metrics:
  backend: "prometheus"
  prometheus:
    enabled: true
    endpoint: "/metrics"
    port: 9090           # Optional separate port
```

### OpenTelemetry

```yaml
metrics:
  backend: "opentelemetry"
  opentelemetry:
    endpoint: "http://localhost:4317"
    service_name: "ultrallm"
    headers:
      Authorization: "Bearer ${OTEL_TOKEN}"
```

### Both (Prometheus + OpenTelemetry)

Set `backend: "both"` (alias: `"multi"`) to enable Prometheus scraping and OpenTelemetry export at the same time, each configured by its own section:

```yaml
metrics:
  backend: "both"   # or "multi"
  prometheus:
    enabled: true
    endpoint: "/metrics"
  opentelemetry:
    enabled: true
    endpoint: "http://localhost:4317"
    service_name: "ultrallm"
```

## Available Metrics

### Request Metrics

| Metric | Type | Description |
|--------|------|-------------|
| `ultrallm_requests_total` | Counter | Total requests |
| `ultrallm_request_duration_seconds` | Histogram | Request latency |
| `ultrallm_request_errors_total` | Counter | Failed requests |
| `ultrallm_tokens_total` | Counter | Total tokens |

### Labels

All metrics include labels:

- `model` - Model name
- `provider` - Provider name (openai, anthropic, etc.)
- `status` - Response status (success, error)
- `user_id` - User identifier (optional)

### Cost Metrics

| Metric | Type | Description |
|--------|------|-------------|
| `ultrallm_cost_total` | Counter | Total spend (USD) |
| `ultrallm_cost_per_request` | Histogram | Cost per request |

### Cache Metrics

| Metric | Type | Description |
|--------|------|-------------|
| `ultrallm_cache_hits_total` | Counter | Cache hits |
| `ultrallm_cache_misses_total` | Counter | Cache misses |
| `ultrallm_cache_size` | Gauge | Current cache size |

### Rate Limit Metrics

| Metric | Type | Description |
|--------|------|-------------|
| `ultrallm_rate_limit_hits_total` | Counter | Rate limits hit |
| `ultrallm_rate_limit_remaining` | Gauge | Remaining quota |

## Prometheus Setup

### Scrape Configuration

```yaml
# prometheus.yml
scrape_configs:
  - job_name: 'ultrallm'
    static_configs:
      - targets: ['ultrallm:4000']
    metrics_path: '/metrics'
```

### Example Queries

Total requests per model:
```promql
sum by (model) (ultrallm_requests_total)
```

Average latency:
```promql
histogram_quantile(0.95, sum(rate(ultrallm_request_duration_seconds_bucket[5m])) by (le))
```

Error rate:
```promql
sum(rate(ultrallm_request_errors_total[5m])) / sum(rate(ultrallm_requests_total[5m]))
```

Cost per hour:
```promql
sum(increase(ultrallm_cost_total[1h]))
```

### Grafana Dashboard

Import the included dashboard:

```bash
# Dashboard JSON at deployment/grafana/ultrallm-dashboard.json
```

## OpenTelemetry Setup

### Collector Configuration

```yaml
# otel-collector.yaml
receivers:
  otlp:
    protocols:
      grpc:
        endpoint: 0.0.0.0:4317

exporters:
  prometheus:
    endpoint: "0.0.0.0:8889"
  jaeger:
    endpoint: jaeger:14250

service:
  pipelines:
    metrics:
      receivers: [otlp]
      exporters: [prometheus]
    traces:
      receivers: [otlp]
      exporters: [jaeger]
```

### Distributed Tracing

UltraLLM automatically creates spans for:

- Request handling
- Provider API calls
- Cache operations
- Database queries
- Plugin execution

### Trace Context

Forward trace context to LLM providers:

```yaml
metrics:
  opentelemetry:
    propagate_context: true
```

## Request Logging

### Configuration

```yaml
logging:
  level: "info"
  format: "json"   # json or text

  request_logging:
    enabled: true
    log_body: false        # Don't log request/response bodies
    log_headers: false     # Don't log headers
    exclude_paths:
      - "/health"
      - "/metrics"
```

### Log Format

```json
{
  "timestamp": "2024-01-15T12:00:00Z",
  "level": "info",
  "request_id": "req_abc123",
  "method": "POST",
  "path": "/v1/chat/completions",
  "model": "gpt-4",
  "provider": "openai",
  "user_id": "user_123",
  "duration_ms": 1234,
  "tokens": {
    "input": 100,
    "output": 500
  },
  "cost_usd": 0.045,
  "status": 200,
  "cache": "miss"
}
```

## Alerts

### Prometheus Alerting Rules

```yaml
# alerts.yaml
groups:
  - name: ultrallm
    rules:
      - alert: HighErrorRate
        expr: sum(rate(ultrallm_request_errors_total[5m])) / sum(rate(ultrallm_requests_total[5m])) > 0.05
        for: 5m
        labels:
          severity: warning
        annotations:
          summary: "High error rate detected"

      - alert: HighLatency
        expr: histogram_quantile(0.95, sum(rate(ultrallm_request_duration_seconds_bucket[5m])) by (le)) > 30
        for: 5m
        labels:
          severity: warning
        annotations:
          summary: "High latency detected (p95 > 30s)"

      - alert: BudgetNearLimit
        expr: ultrallm_cost_total / ultrallm_budget_limit > 0.9
        for: 1m
        labels:
          severity: critical
        annotations:
          summary: "Budget near limit (>90%)"
```

## Webhooks

Send telemetry events via webhooks:

```yaml
webhooks:
  - url: "https://hooks.example.com/telemetry"
    events:
      - "request.completed"
      - "request.error"
      - "rate_limit.exceeded"
      - "budget.warning"
```

## Health Endpoints

| Endpoint | Description |
|----------|-------------|
| `/health` | Basic health check |
| `/ready` | Readiness probe (database, cache connected) |
| `/metrics` | Prometheus metrics |

### Health Response

```json
{
  "status": "healthy",
  "version": "0.1.0",
  "uptime_seconds": 86400,
  "checks": {
    "database": "ok",
    "cache": "ok",
    "providers": {
      "openai": "ok",
      "anthropic": "degraded"
    }
  }
}
```

## See Also

- [Telemetry reference](../../../docs/TELEMETRY.md) — backend internals and span details
- [Callbacks](callbacks.md) — push traces to Langfuse, LangSmith, Datadog, Sentry
- [Cost Tracking](cost-tracking.md) — cost metrics exported alongside request metrics
