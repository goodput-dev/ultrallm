# Callbacks and Observability

UltraLLM provides a flexible callback system for integrating with observability platforms. Callbacks enable real-time tracing, error tracking, and analytics for all LLM requests flowing through the proxy.

## Overview

The callback system is built around the `CallbackProvider` trait, enabling:

- **Multiple Providers**: Run multiple observability platforms simultaneously
- **Async Execution**: Fire-and-forget callbacks that don't block request processing
- **Automatic Batching**: Efficient batching with configurable flush intervals
- **Privacy Controls**: Redact sensitive data before sending to external services

## Supported Providers

| Provider | Type | Best For |
|----------|------|----------|
| [Langfuse](#langfuse) | LLM Tracing | LLM-specific analytics, prompt engineering |
| [LangSmith](#langsmith) | Run Tracking | LangChain integration, debugging |
| [Datadog](#datadog-apm) | APM | Enterprise monitoring, distributed tracing |
| [Sentry](#sentry) | Error Tracking | Error monitoring, alerting |

## Langfuse

[Langfuse](https://langfuse.com) is an observability platform purpose-built for LLM applications. It provides detailed tracing, prompt management, and analytics.

### Configuration

```yaml
callbacks:
  langfuse:
    enabled: true
    public_key: "${LANGFUSE_PUBLIC_KEY}"
    secret_key: "${LANGFUSE_SECRET_KEY}"
    host: "https://cloud.langfuse.com"  # Optional: default is cloud.langfuse.com
    batch_size: 100                      # Events before flush
    flush_interval_ms: 5000              # Milliseconds between flushes
```

### Environment Variables

| Variable | Description | Required |
|----------|-------------|----------|
| `LANGFUSE_PUBLIC_KEY` | Langfuse public key (pk-...) | Yes |
| `LANGFUSE_SECRET_KEY` | Langfuse secret key (sk-...) | Yes |
| `LANGFUSE_HOST` | Self-hosted Langfuse URL | No |

### Features

- **Trace Creation**: Each request creates a trace with model, provider, and user info
- **Generation Spans**: Detailed spans for each LLM call with input/output
- **Token Tracking**: Prompt and completion token counts
- **Error Levels**: Automatic error/warning levels based on response status
- **Session Linking**: Group traces by API key or user session

### Data Sent to Langfuse

```json
{
  "trace": {
    "id": "trace-uuid",
    "name": "openai/gpt-4",
    "userId": "user-123",
    "sessionId": "api-key-id",
    "metadata": { "custom": "data" },
    "tags": ["production", "premium"]
  },
  "generation": {
    "id": "span-uuid",
    "traceId": "trace-uuid",
    "model": "gpt-4",
    "input": { "messages": [...] },
    "output": "Response content",
    "usage": {
      "promptTokens": 150,
      "completionTokens": 50,
      "totalTokens": 200
    }
  }
}
```

## LangSmith

[LangSmith](https://smith.langchain.com) is LangChain's observability platform, ideal for debugging and monitoring LLM applications built with or without LangChain.

### Configuration

```yaml
callbacks:
  langsmith:
    enabled: true
    api_key: "${LANGSMITH_API_KEY}"
    api_url: "https://api.smith.langchain.com"  # Optional: default
    project_name: "ultrallm-prod"               # Project for organizing runs
    batch_size: 100
    flush_interval_ms: 5000
```

### Environment Variables

| Variable | Description | Required |
|----------|-------------|----------|
| `LANGSMITH_API_KEY` | LangSmith API key (lsv2_...) | Yes |
| `LANGSMITH_API_URL` | Custom API endpoint | No |
| `LANGSMITH_PROJECT` | Default project name | No |

### Features

- **Run Tracking**: Each LLM call creates a run with full context
- **Batch API**: Efficient batched uploads via `/runs/batch`
- **Parent-Child**: Nested runs for chain/workflow tracking
- **Tagging**: Custom tags for filtering and organization
- **Runtime Info**: SDK version and invocation parameters

### Data Sent to LangSmith

```json
{
  "post": [{
    "id": "run-uuid",
    "name": "openai/gpt-4",
    "run_type": "llm",
    "start_time": "2024-01-15T10:30:00.000Z",
    "inputs": { "messages": [...] },
    "extra": {
      "model": "gpt-4",
      "provider": "openai",
      "runtime": {
        "sdk": "ultrallm",
        "sdk_version": "1.0.0"
      }
    },
    "session_name": "ultrallm-prod",
    "trace_id": "trace-uuid"
  }],
  "patch": [{
    "run_id": "run-uuid",
    "end_time": "2024-01-15T10:30:02.500Z",
    "outputs": { "content": "Response..." }
  }]
}
```

## Datadog APM

[Datadog](https://www.datadoghq.com) provides enterprise-grade APM with distributed tracing, metrics, and alerting.

### Configuration

```yaml
callbacks:
  datadog:
    enabled: true
    api_key: "${DD_API_KEY}"
    site: "datadoghq.com"        # datadoghq.com, datadoghq.eu, us3.datadoghq.com
    service_name: "ultrallm"
    env: "production"
    batch_size: 100
```

### Environment Variables

| Variable | Description | Required |
|----------|-------------|----------|
| `DD_API_KEY` | Datadog API key | Yes |
| `DD_SITE` | Datadog site | No |
| `DD_SERVICE` | Service name | No |
| `DD_ENV` | Environment tag | No |

### Features

- **Distributed Tracing**: Full trace/span hierarchy with trace IDs
- **LLM Metrics**: Token counts, latency, and cost as span metrics
- **Error Tracking**: Automatic error spans with stack traces
- **Service Map**: Visualize LLM provider dependencies
- **Custom Tags**: Model, provider, user, and custom metadata

### Span Format

```json
{
  "trace_id": 12345678901234567890,
  "span_id": 9876543210987654321,
  "parent_id": 0,
  "service": "ultrallm",
  "resource": "gpt-4",
  "name": "llm.request",
  "type": "llm",
  "start": 1705315800000000000,
  "duration": 2500000000,
  "error": 0,
  "meta": {
    "model": "gpt-4",
    "provider": "openai",
    "env": "production",
    "user_id": "user-123"
  },
  "metrics": {
    "llm.prompt_tokens": 150,
    "llm.completion_tokens": 50,
    "llm.total_tokens": 200,
    "llm.latency_ms": 2500
  }
}
```

### Datadog Dashboard Queries

```
# Average LLM latency by model
avg:llm.latency_ms{service:ultrallm} by {resource}

# Token usage over time
sum:llm.total_tokens{service:ultrallm}.as_count()

# Error rate by provider
sum:trace.llm.request.errors{service:ultrallm} by {meta.provider} /
sum:trace.llm.request.hits{service:ultrallm} by {meta.provider}
```

## Sentry

[Sentry](https://sentry.io) provides error tracking and performance monitoring with alerting and issue management.

### Configuration

```yaml
callbacks:
  sentry:
    enabled: true
    dsn: "${SENTRY_DSN}"
    environment: "production"
    release: "1.0.0"              # Optional: release version
    sample_rate: 1.0              # 0.0 to 1.0 for sampling
```

### Environment Variables

| Variable | Description | Required |
|----------|-------------|----------|
| `SENTRY_DSN` | Sentry DSN (https://key@host/project) | Yes |
| `SENTRY_ENVIRONMENT` | Environment name | No |
| `SENTRY_RELEASE` | Release version | No |

### Features

- **Error Capture**: Automatic capture of LLM errors with full context
- **Trace Context**: Trace/span IDs for distributed tracing
- **Sampling**: Configurable sample rate for high-volume deployments
- **User Context**: User ID tracking for issue assignment
- **Custom Tags**: Model, provider, and custom tags for filtering

### Event Format

```json
{
  "event_id": "abc123...",
  "timestamp": "2024-01-15T10:30:02.500000Z",
  "platform": "rust",
  "level": "error",
  "exception": {
    "values": [{
      "type": "LLMError",
      "value": "Rate limit exceeded",
      "mechanism": {
        "type": "generic",
        "handled": true
      }
    }]
  },
  "tags": {
    "model": "gpt-4",
    "provider": "openai"
  },
  "extra": {
    "prompt_tokens": 150,
    "latency_ms": 2500
  },
  "user": {
    "id": "user-123"
  },
  "contexts": {
    "trace": {
      "trace_id": "trace-uuid",
      "span_id": "span-uuid"
    }
  }
}
```

## Privacy Controls

Callbacks send request data to third-party services, so UltraLLM gives you controls to keep PII inside your boundary — useful for HIPAA/GDPR-style requirements. (For tamper-evident, *in-boundary* record-keeping rather than external tracing, see [Audit Lineage](../security/audit-lineage.md).)

Control what data is sent to callback providers:

```yaml
litellm_settings:
  # Redact message content from callbacks
  turn_off_message_logging: true

  # Redact user and API key identifiers
  redact_user_api_key_info: true
```

### Field Redaction

When `redact_user_api_key_info: true`:
- `user_id` is set to `null` in all callbacks
- `api_key_id` is set to `null` in all callbacks
- Session linking is disabled

When `turn_off_message_logging: true`:
- Input messages are not sent to callbacks
- Output content is not sent to callbacks
- Token counts and latency are still tracked

## Multiple Callbacks

Enable multiple callback providers simultaneously:

```yaml
callbacks:
  langfuse:
    enabled: true
    public_key: "${LANGFUSE_PUBLIC_KEY}"
    secret_key: "${LANGFUSE_SECRET_KEY}"

  datadog:
    enabled: true
    api_key: "${DD_API_KEY}"

  sentry:
    enabled: true
    dsn: "${SENTRY_DSN}"
```

All enabled callbacks receive the same events. Callbacks are executed asynchronously and don't block request processing.

## Callback Architecture

```
┌─────────────────┐
│  LLM Request    │
└────────┬────────┘
         │
         ▼
┌─────────────────┐
│ CallbackManager │
└────────┬────────┘
         │
    ┌────┴────┬────────┬─────────┐
    ▼         ▼        ▼         ▼
┌───────┐ ┌───────┐ ┌───────┐ ┌───────┐
│Langfuse│ │LangSmith│ │Datadog│ │Sentry │
└───┬───┘ └───┬───┘ └───┬───┘ └───┬───┘
    │         │        │         │
    ▼         ▼        ▼         ▼
  Buffer    Buffer   Buffer   Direct
    │         │        │         │
    ▼         ▼        ▼         ▼
  Flush     Flush    Flush    Send
  (5s)      (5s)     (5s)
```

### Lifecycle Events

1. **on_request_start**: Called when request processing begins
2. **on_request_end**: Called when response is received (success or error)
3. **on_error**: Called on unhandled errors
4. **flush**: Called periodically and on shutdown

## Best Practices

### 1. Use Batching

Configure appropriate batch sizes and flush intervals:

```yaml
callbacks:
  langfuse:
    batch_size: 100        # Batch up to 100 events
    flush_interval_ms: 5000  # Flush every 5 seconds
```

### 2. Sample High-Volume Deployments

For very high traffic, use sampling:

```yaml
callbacks:
  sentry:
    sample_rate: 0.1  # Sample 10% of events
```

### 3. Use Environment Tags

Differentiate environments:

```yaml
callbacks:
  datadog:
    env: "production"  # or staging, development
  sentry:
    environment: "production"
```

### 4. Enable Privacy Controls for PII

When handling sensitive data:

```yaml
litellm_settings:
  turn_off_message_logging: true
  redact_user_api_key_info: true
```

### 5. Monitor Callback Health

Check logs for callback failures:

```
WARN Callback on_request_end failed provider=langfuse error="Connection timeout"
```

## Troubleshooting

### Callbacks Not Appearing

1. **Check credentials**: Verify API keys and DSNs are correct
2. **Check network**: Ensure firewall allows outbound HTTPS
3. **Check logs**: Look for callback error messages

### High Latency

1. Callbacks run asynchronously by default
2. If latency increases, check batch sizes
3. Consider increasing flush intervals

### Missing Data

1. Verify `turn_off_message_logging` setting
2. Check `redact_user_api_key_info` setting
3. Ensure callback is enabled in config

### Rate Limiting

External APIs may rate limit:

1. Increase batch size to reduce API calls
2. Increase flush interval
3. Use sampling for high-volume deployments

## See Also

- [Telemetry](telemetry.md) — built-in Prometheus / OpenTelemetry metrics
- [Audit Lineage](../security/audit-lineage.md) — tamper-evident, in-boundary request records
- [Cost Tracking](cost-tracking.md) — spend data emitted alongside callbacks
