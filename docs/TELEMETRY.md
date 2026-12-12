# Telemetry

UltraLLM has two kinds of observability output:

- **Metrics**: a Prometheus endpoint (`GET /metrics`), behind a pluggable
  `TelemetryBackend` trait.
- **Callbacks**: request traces sent to Langfuse, Datadog or Sentry.

Request logs and spend data are also stored in the database, and admins can read them at
`GET /admin/logs` and `GET /admin/metrics`.

## Metrics backends

```yaml
metrics:
  backend: "prometheus"   # prometheus (default) | opentelemetry | otel | both | multi | none | disabled
```

| Backend | Behaviour |
|---------|-----------|
| `prometheus` | In-process registry, served at `GET /metrics` |
| `opentelemetry` / `otel` | Records through the global OpenTelemetry meter. **No exporter is configured**, so nothing leaves the process and `/metrics` returns 404 |
| `both` / `multi` | Prometheus plus the OpenTelemetry meter (which also isn't exported) |
| `none` / `disabled` | No-op; `/metrics` returns 404 |

An OTLP or other metrics exporter is on the roadmap ([ROADMAP.md](../ROADMAP.md)). The
`metrics.opentelemetry` and `metrics.backends` keys, and the `prometheus.enabled`,
`prometheus.endpoint` and `prometheus.namespace` keys, are parsed but have no effect. The
endpoint is always `/metrics`, and metric names carry no prefix.

## Exported metrics

The server currently records only HTTP-level metrics, from middleware that sees every
request:

| Metric | Type | Labels |
|--------|------|--------|
| `http_requests_total` | counter | `method`, `path`, `status` |
| `http_request_duration_ms` | histogram (ms buckets 1 to 10000) | `method`, `path`, `status` |
| `http_errors_total` | counter (status >= 400) | `method`, `path`, `status` |

`path` is the raw request path, so routes that contain IDs (such as `/v1/files/{id}`)
produce one series per ID.

`MetricsService` also has helpers for LLM, cache, rate-limit, budget and provider-health
metrics (`llm_requests_total`, `llm_input_tokens_total`, `cache_requests_total`,
`provider_healthy` and others), but the request path doesn't call them yet, so those series
never appear. For per-model tokens and cost, use the request logs (`/admin/logs`) or a
callback integration.

```yaml
# Prometheus scrape config
scrape_configs:
  - job_name: ultrallm
    metrics_path: /metrics
    static_configs:
      - targets: ["ultrallm:4000"]
```

`/metrics` does not require authentication. If it shouldn't be public, add it to
`general_settings.admin_only_routes` (scrapes then need the master key or an admin
credential), or restrict it at your reverse proxy. Unauthenticated requests share a limit
of 10 requests per minute per client IP.

## Custom backends

Implement `ultrallm::proxy::metrics::backend::TelemetryBackend`. The required methods are
`increment_counter`, `set_gauge`, `observe_histogram`, `name` and `is_available`;
`record_request`, `record_llm_request` and `flush` have default implementations. The
server picks its backend from `metrics.backend`, so a custom backend only applies when
you embed `MetricsService` yourself.

## Callback integrations

Configured under the top-level `callbacks:` key. Only the three integrations below are
wired into the server. The `callbacks.langsmith`, `callbacks.opentelemetry` and
`callbacks.webhooks` keys are parsed but not started.

```yaml
callbacks:
  langfuse:
    enabled: true
    public_key: "${LANGFUSE_PUBLIC_KEY}"
    secret_key: "${LANGFUSE_SECRET_KEY}"
    host: "https://cloud.langfuse.com"   # optional; also for self-hosted
    batch_size: 100                      # default 100
    flush_interval_ms: 5000              # default 5000

  datadog:
    enabled: true
    api_key: "${DD_API_KEY}"
    site: "datadoghq.com"                # optional
    service_name: "ultrallm"             # optional
    env: "production"                    # optional
    batch_size: 100                      # optional

  sentry:
    enabled: true
    dsn: "${SENTRY_DSN}"
    environment: "production"            # optional
    release: "1.0.0"                     # optional
    sample_rate: 1.0                     # optional
```

An integration that has `enabled: true` but is missing its keys or DSN is skipped with a
warning in the log. `--offline` refuses to start if any `callbacks` section is present.

For outbound HTTP notifications (budget exceeded, key created, and so on), use the admin
webhooks API (`/admin/webhooks`), not callbacks.

## Privacy settings

```yaml
litellm_settings:
  turn_off_message_logging: true   # replaces message/response content in DB request logs
  redact_user_api_key_info: true   # drops user_id / api_key_id from callback payloads
```

`turn_off_message_logging` covers database request logs only. Callback payloads still
include message content.

## Troubleshooting

- **`/metrics` returns 404.** `metrics.backend` is set to something other than
  `prometheus`, `both` or `multi`.
- **No LLM or token metrics.** This is expected; see "Exported metrics" above.
- **A callback never sends.** Check the startup log for "Langfuse/Datadog/Sentry callback
  initialized" or for the missing-key warning.

Known bugs in this area are tracked in [#17](https://github.com/goodput-dev/ultrallm/issues/17).
