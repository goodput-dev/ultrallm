# Telemetry

UltraLLM has two kinds of observability output:

- **Metrics**: a Prometheus endpoint (`GET /metrics`) with HTTP metrics and LiteLLM-named
  LLM metrics (requests, tokens, spend, latency, deployment calls).
- **Callbacks**: one event per finished LLM request, sent to OpenTelemetry (OTLP/HTTP),
  LMStore, Langfuse, Datadog or Sentry.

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

An OTLP metrics exporter is on the roadmap (OTLP *traces* are supported; see "Callbacks"
below) ([ROADMAP.md](../ROADMAP.md)). The
`metrics.opentelemetry` and `metrics.backends` keys, and the `prometheus.enabled`,
`prometheus.endpoint` and `prometheus.namespace` keys, are parsed but have no effect. The
endpoint is always `/metrics`, and metric names carry no prefix.

## Exported metrics

### HTTP metrics

Recorded by middleware for every request:

| Metric | Type | Labels |
|--------|------|--------|
| `http_requests_total` | counter | `method`, `path`, `status` |
| `http_request_duration_ms` | histogram (ms buckets 1 to 10000) | `method`, `path`, `status` |
| `http_errors_total` | counter (status >= 400) | `method`, `path`, `status` |

`path` is the raw request path, so routes that contain IDs (such as `/v1/files/{id}`)
produce one series per ID.

### LLM metrics (LiteLLM names)

Recorded for every finished request on `/v1/chat/completions` (streaming and
non-streaming), `/v1/completions`, `/v1/embeddings` and `/v1/rerank`, whenever the
Prometheus backend is active (the default). They need no callback entry; listing
`prometheus` in `litellm_settings` is accepted for LiteLLM configs and changes nothing.
Names match LiteLLM's, so LiteLLM dashboards and alerts can be reused, but the label sets
are smaller (see below).

| Metric | Type | Labels |
|--------|------|--------|
| `litellm_proxy_total_requests_metric` | counter | `requested_model`, `team`, `api_key_alias`, `status_code` |
| `litellm_proxy_failed_requests_metric` | counter | `requested_model`, `team`, `api_key_alias`, `exception_status`, `exception_class` |
| `litellm_input_tokens_metric` | counter | `model`, `requested_model`, `team`, `api_key_alias` |
| `litellm_output_tokens_metric` | counter | same |
| `litellm_total_tokens_metric` | counter | same |
| `litellm_spend_metric` | counter (USD) | same |
| `litellm_request_total_latency_metric` | histogram (seconds) | same |
| `litellm_llm_api_time_to_first_token_metric` | histogram (seconds), streaming only | `model`, `requested_model` |
| `litellm_deployment_total_requests` | counter | `requested_model`, `api_provider` |
| `litellm_deployment_success_responses` | counter | `requested_model`, `api_provider` |
| `litellm_deployment_failure_responses` | counter | `requested_model`, `api_provider` |

Labels:

- `requested_model` is the `model_name` the client asked for; `model` is the model the
  provider reported in its response (falls back to `requested_model`).
- `team` is the team id of the API key (empty for the master key and user tokens).
- `api_key_alias` is the API key's name (empty for the master key). Keys are looked up
  once and cached until restart, so a renamed key keeps its old alias until then.
- `status_code` / `exception_status` is the status returned to the client;
  `exception_class` is derived from it (`RateLimitError`, `InternalServerError`, ...).
- No per-request or per-user labels are used, so cardinality is bounded by models x
  teams x keys.

Differences from LiteLLM:

- The deployment metrics count every call, including retries and fallbacks, but identify
  a deployment only by `api_provider` (the router does not expose which deployment a
  failed attempt used). LiteLLM's `litellm_model_name`, `model_id` and `api_base` labels
  are not present. Streaming calls are not counted in the deployment metrics.
- `litellm_spend_metric` uses ultrallm's cost calculation (list prices from the pricing
  table); requests without token usage add no spend.
- Not implemented: `litellm_llm_api_latency_metric`, `litellm_overhead_latency_metric`,
  budget, rate-limit and cache metrics, `litellm_deployment_state`, cooldown and
  fallback metrics, `litellm_remaining_*`, and LiteLLM's `end_user`, `user`,
  `hashed_api_key` and `team_alias` labels.
- Requests rejected before reaching a provider (authentication, budget, guardrails) are
  not counted in the LLM metrics; they still appear in the HTTP metrics.

`MetricsService` also has helpers for cache, rate-limit, budget and provider-health
metrics (`cache_requests_total`, `provider_healthy` and others), but the request path
doesn't call them, so those series never appear.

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

## Callbacks from `litellm_settings` (LiteLLM-compatible)

LiteLLM's callback lists are read and drive ultrallm's callbacks:

```yaml
litellm_settings:
  success_callback: ["otel", "langfuse"]   # successful requests only
  failure_callback: ["lmstore"]            # failed requests only
  callbacks: ["prometheus"]                # both
```

A request counts as failed when the client did not get a success response (an upstream
error after all retries and fallbacks, or an error chunk in a stream). Failure callbacks
never see successful requests, and success callbacks never see failures.

| Name | What it does | Configured by |
|------|--------------|---------------|
| `otel` | One OpenTelemetry span per request over OTLP/HTTP (see below) | `OTEL_EXPORTER_OTLP_*` env vars or the `callbacks.opentelemetry` section |
| `lmstore` | The same spans, sent to [LMStore](https://github.com/goodput-dev/lmstore) (the Goodput suite's LLM trace store) | `LMSTORE_ENDPOINT`, `LMSTORE_API_KEY` |
| `langfuse` | A Langfuse trace plus a generation per request, via the ingestion API | `LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY`, `LANGFUSE_HOST` |
| `prometheus` | Accepted; the LLM metrics above are always on with the Prometheus backend | `metrics.backend` |

Any other name (`datadog`, `sentry` and `langsmith` included) is not driven by these
lists. The server logs **one** startup warning naming every unsupported entry; Datadog
and Sentry are configured in ultrallm's own `callbacks:` section instead (below).
Callback names are case-insensitive.

Covered endpoints: `/v1/chat/completions` (streaming and non-streaming),
`/v1/completions`, `/v1/embeddings` and `/v1/rerank`. Images, audio, moderations, files,
batches and pass-through routes do not emit events yet. Requests rejected before reaching
a provider (authentication, budget, guardrails) are not sent to callbacks.

Exports are asynchronous and never delay or fail a request. If a destination is down,
the batch is dropped with a warning in the log (there is no retry or disk buffer).

### `otel`: OpenTelemetry traces

Each request becomes one span of kind `CLIENT`, named `{operation} {model}` (for example
`chat gpt-4o-mini`), following the
[OpenTelemetry GenAI semantic conventions](https://opentelemetry.io/docs/specs/semconv/gen-ai/gen-ai-spans/):

| Attribute | Value |
|-----------|-------|
| `gen_ai.operation.name` | `chat`, `text_completion`, `embeddings`, or `rerank` (no semconv value exists for rerank) |
| `gen_ai.request.model` | the requested `model_name` |
| `gen_ai.response.model`, `gen_ai.response.id`, `gen_ai.response.finish_reasons` | from the provider response |
| `gen_ai.provider.name` and `gen_ai.system` | the provider, mapped to the semconv value (`openai`, `anthropic`, `aws.bedrock`, `azure.ai.openai`, `gcp.vertex_ai`, `gcp.gemini`, ...); `gen_ai.system` is the deprecated name, sent for older backends |
| `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens` | token usage, when the provider reports it (streams: when the upstream sends a usage chunk) |
| `gen_ai.request.temperature`, `gen_ai.request.top_p`, `gen_ai.request.max_tokens` | when set on the request |
| `error.type` | on failures: `RateLimitError`, `InternalServerError`, ... (from the status code); the span status is `ERROR` |
| `agent.cost.usd`, `agent.cost.basis` | ultrallm's cost for the request and `estimate` (list price), per the Goodput suite's telemetry schema |
| `agent.latency.ms`, `agent.ttft.ms` | total latency; time to first chunk for streams |
| `http.response.status_code`, `user.id`, `ultrallm.request.id`, `ultrallm.deployment.id`, `ultrallm.team.id`, `ultrallm.api_key.alias`, `ultrallm.cache_hit`, `gen_ai.request.stream` | gateway context |

Spans carry no prompt or completion content. The trace id is the request-log id, so a
span can be joined with its `/admin/logs` row. Spans are not linked to an incoming
`traceparent` header (no context propagation yet).

Configuration, highest precedence first:

1. The `callbacks.opentelemetry` section (`endpoint`, `exporter`, `headers`,
   `service_name`). Setting `enabled: true` there also turns `otel` on for both success
   and failure, without any `litellm_settings` entry.
2. The standard variables: `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` (used as-is),
   `OTEL_EXPORTER_OTLP_ENDPOINT` (a base URL; `/v1/traces` is appended),
   `OTEL_EXPORTER_OTLP_PROTOCOL` / `OTEL_EXPORTER_OTLP_TRACES_PROTOCOL`,
   `OTEL_EXPORTER_OTLP_HEADERS` / `OTEL_EXPORTER_OTLP_TRACES_HEADERS` (`k1=v1,k2=v2`,
   percent-decoded), `OTEL_SERVICE_NAME`, `OTEL_RESOURCE_ATTRIBUTES`,
   `OTEL_EXPORTER_OTLP_TIMEOUT`, and the batch settings `OTEL_BSP_SCHEDULE_DELAY`
   (default 5000 ms), `OTEL_BSP_MAX_EXPORT_BATCH_SIZE` (512) and `OTEL_BSP_MAX_QUEUE_SIZE`
   (2048; spans beyond it are dropped).
3. LiteLLM's names: `OTEL_EXPORTER`, `OTEL_ENDPOINT`, `OTEL_HEADERS`.
4. Defaults: `http://localhost:4318/v1/traces`, `http/protobuf`, service name `ultrallm`.

Protocols: `http/protobuf` (default; also `otlp_http`), `http/json`, and `console`
(writes each batch to the log as OTLP JSON). **OTLP/gRPC (`grpc`, `otlp_grpc`) is not
supported**: the server warns and uses `http/protobuf`, so point the endpoint at the
collector's OTLP/HTTP port (4318).

```yaml
litellm_settings:
  success_callback: ["otel"]
  failure_callback: ["otel"]
```

```bash
export OTEL_EXPORTER_OTLP_ENDPOINT=http://otel-collector:4318
export OTEL_EXPORTER_OTLP_HEADERS="x-honeycomb-team=YOUR_KEY"
```

### `lmstore`: LMStore preset

`lmstore` is an OTLP/HTTP (protobuf) exporter preset with the same spans as `otel`:

- `LMSTORE_ENDPOINT`: LMStore's OTLP/HTTP base URL (default `http://localhost:4318`,
  with a startup warning); `/v1/traces` is appended.
- `LMSTORE_API_KEY`: sent as `Authorization: Bearer <key>` (an LMStore ingest key).

It uses only OTLP; there is no other LMStore API. `otel` and `lmstore` can run at the
same time with different endpoints.

LMStore's `gen-ai-semconv` profile maps these spans with no extra setup: each
successful model call is stored with `agent.event.kind = "llm_call"`, the model,
token counts and `agent.cost.usd`. Failed requests arrive as error spans. To try it
locally (LMStore 0.2.0 or later):

```bash
lmstore server --ingest-key default=lms_ingest_dev ...   # OTLP/HTTP on :4318
export LMSTORE_ENDPOINT=http://localhost:4318
export LMSTORE_API_KEY=lms_ingest_dev
export OTEL_SERVICE_NAME=ultrallm
ultrallm server --config config.yaml   # success_callback/failure_callback: ["lmstore"]
```

Then, in LMStore:

```lmql
from spans()
| where span.attributes.agent.event.kind = "llm_call"
| summarize calls = count(),
    input = sum(span.attributes.gen_ai.usage.input_tokens),
    output = sum(span.attributes.gen_ai.usage.output_tokens),
    cost = sum(span.attributes.agent.cost.usd)
  by span.resource.service_name, span.attributes.gen_ai.request.model
```

`gen_ai.request.model` is the `model_name` the client asked for; cost is computed for
the deployment that served the request (its `litellm_params.model` and cost overrides).

### `langfuse`

Reads LiteLLM's variables: `LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY`, `LANGFUSE_HOST`
(or `LANGFUSE_BASE_URL`; default `https://cloud.langfuse.com`) and
`LANGFUSE_FLUSH_INTERVAL` (seconds, default 5). Keys, host, batch size and flush
interval in a `callbacks.langfuse` section take precedence. Without both keys the
callback is not started and a warning is logged.

For each request it sends a `trace-create` and a `generation-create` event to
`POST {host}/api/public/ingestion` (HTTP basic auth with the key pair), with input and
output messages, model, model parameters, start, end and first-token times, token usage,
`costDetails.total`, `level` (`ERROR` on failure) and metadata (provider, deployment,
team, key alias).

If `callbacks.langfuse.enabled: true` is also set, that section's Langfuse integration
(below) already runs, and the `litellm_settings` entry adds nothing.

## Callback integrations (`callbacks:` section)

ultrallm's own section. Langfuse, Datadog and Sentry are wired into the server; the
`callbacks.opentelemetry` section configures the `otel` callback above. The
`callbacks.langsmith` and `callbacks.webhooks` keys are parsed but not started.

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

  opentelemetry:
    enabled: true                        # turns on the `otel` callback for all requests
    endpoint: "http://otel-collector:4318"
    exporter: "http/protobuf"            # http/protobuf | http/json | console
    service_name: "ultrallm"
    headers:
      x-api-key: "${OTEL_API_KEY}"
```

The Langfuse, Datadog and Sentry integrations in this section are an older code path:
they run on `/v1/chat/completions` only (for streaming requests only the start event is
sent), not on `/v1/completions`, `/v1/embeddings` or `/v1/rerank`, and a failed upstream
call does not reach them. Prefer the `litellm_settings` callbacks above for Langfuse. An integration that has
`enabled: true` but is missing its keys or DSN is skipped with a warning in the log.

`--offline` refuses to start if any `callbacks` section is present, or if a
`litellm_settings` callback list names anything other than `prometheus`.

For outbound HTTP notifications (budget exceeded, key created, and so on), use the admin
webhooks API (`/admin/webhooks`), not callbacks.

## Privacy settings

```yaml
litellm_settings:
  turn_off_message_logging: true   # replaces message/response content in DB request logs
  redact_user_api_key_info: true   # drops user_id / api_key_id from callback payloads
```

`turn_off_message_logging` covers database request logs on every LLM endpoint (chat,
streaming chat, completions, embeddings, rerank) and the `litellm_settings`
callbacks (`langfuse` receives no input or output; `otel` and `lmstore` spans never carry
content). The older `callbacks:` section integrations still include message content.
`redact_user_api_key_info` also drops the user id, team id and key alias from
`otel`, `lmstore` and `langfuse` events; Prometheus labels are not affected.

## Troubleshooting

- **`/metrics` returns 404.** `metrics.backend` is set to something other than
  `prometheus`, `both` or `multi`.
- **No `litellm_*` metrics.** They appear after the first LLM request on a covered
  endpoint; check that `metrics.backend` is `prometheus`, `both` or `multi`.
- **No spans arrive.** Check the startup log for "otel callback: exporting" (it shows the
  endpoint and protocol) and for warnings such as an unsupported gRPC protocol. Export
  failures are logged as "OTLP export failed" or "OTLP export rejected".
- **A callback never sends.** Check the startup log for the "litellm_settings callbacks
  not supported" warning, the missing-key warnings, or "Langfuse/Datadog/Sentry callback
  initialized" for the `callbacks:` section.

Known bugs in this area are tracked in [#17](https://github.com/goodput-dev/ultrallm/issues/17).
