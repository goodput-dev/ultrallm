# Plugin Development Quick Start

Get your first plugin running in 3 minutes.

## Your First Plugin

### 1. Create the plugin file

```bash
mkdir -p plugins
```

Create `plugins/hello.rhai`:

```rhai
// plugins/hello.rhai - Your first plugin
fn on_request(ctx) {
    log_info(`Hello! Request for model: ${ctx.request.model}`);
    ctx
}
```

### 2. Create metadata file

Create `plugins/hello.toml`:

```toml
[metadata]
name = "hello"
version = "1.0.0"
description = "My first UltraLLM plugin"
hooks = ["on_request"]
enabled = true
```

### 3. Enable plugins in config

Add to your `config.yaml`:

```yaml
plugins:
  enabled: true
  directory: "./plugins"
```

### 4. Run and test

```bash
./ultrallm server --config config.yaml

# In another terminal:
curl http://localhost:4000/v1/chat/completions \
  -H "Authorization: Bearer YOUR-KEY" \
  -H "Content-Type: application/json" \
  -d '{"model": "gpt-4", "messages": [{"role": "user", "content": "Hi"}]}'

# Check logs for "Hello! Request for model: gpt-4"
```

## Available Hooks

| Hook | When It Runs | Use Case |
|------|--------------|----------|
| `on_request` | Before processing | Validation, modification, abort |
| `on_auth` | During authentication | Custom auth logic |
| `on_route` | Before routing | Model selection |
| `on_cache_check` | Before cache lookup | Custom cache keys |
| `on_cache_hit` | On cache hit | Cache analytics |
| `on_provider_request` | Before provider call | Request transformation |
| `on_provider_response` | After provider response | Response transformation |
| `on_response` | Before sending response | Final modifications |
| `on_error` | On any error | Error handling, alerts |
| `on_complete` | After response sent | Async logging, analytics |
| `on_budget_check` | Before budget check | Custom budget logic |
| `on_budget_update` | After spend recorded | Budget alerts |
| `on_rate_limit_check` | Before rate limit | Custom rate limiting |
| `on_stream_chunk` | Each SSE chunk | Stream processing |
| `on_startup` | Server start | Initialization |
| `on_shutdown` | Server stop | Cleanup |

## Plugin APIs

### Logging

```rhai
log_debug("Debug message");
log_info("Info message");
log_warn("Warning message");
log_error("Error message");
```

### HTTP Requests

```rhai
// GET request
let response = http_get("https://api.example.com/data");
if response.status == 200 {
    let data = json_parse(response.body);
}

// POST request
let payload = json_stringify(#{
    key: "value",
    count: 42
});
let response = http_post("https://api.example.com/webhook", payload);
```

### Distributed Cache

```rhai
// Set with TTL (seconds)
cache_set("my_key", "my_value", 300);

// Get value
let value = cache_get("my_key");
if value != () {
    log_info(`Cached value: ${value}`);
}

// Delete
cache_delete("my_key");
```

### Custom Metrics

```rhai
// Counters
metric_increment("my_requests_total");
metric_increment_by("tokens_processed", 150);

// Gauges
metric_gauge("active_connections", 42);

// Histograms
metric_histogram("request_latency_ms", 23.5);
```

### Secrets

Access secrets via environment variables prefixed with `PLUGIN_`:

```bash
export PLUGIN_WEBHOOK_URL="https://hooks.example.com/abc"
export PLUGIN_API_KEY="secret123"
```

```rhai
let webhook_url = get_secret("WEBHOOK_URL");
let api_key = get_secret("API_KEY");
```

### JSON Utilities

```rhai
// Parse JSON string
let data = json_parse('{"name": "test", "count": 5}');
log_info(`Name: ${data.name}`);

// Stringify object
let obj = #{
    model: "gpt-4",
    tokens: 100
};
let json_str = json_stringify(obj);
```

## Practical Examples

### VIP User Routing

Route VIP users to better models:

```rhai
// plugins/vip_router.rhai
fn on_route(ctx) {
    if ctx.user_id.starts_with("vip-") {
        ctx.request.model = "gpt-4";
        log_info(`VIP user ${ctx.user_id} upgraded to gpt-4`);
    }
    ctx
}
```

### Rate Limiter

Custom rate limiting with distributed cache:

```rhai
// plugins/rate_limiter.rhai
fn on_request(ctx) {
    let key = `ratelimit:${ctx.user_id}`;
    let count = cache_get(key);

    if count == () {
        count = 0;
    }

    if count >= 100 {
        return "ABORT:Rate limit exceeded (100 requests/minute)";
    }

    cache_set(key, count + 1, 60);  // 60 second window
    ctx
}
```

### Content Moderation

Call external moderation service:

```rhai
// plugins/moderator.rhai
fn on_request(ctx) {
    let last_msg = ctx.request.messages.last();
    let content = last_msg.content;

    let response = http_post(
        "https://api.moderator.com/v1/check",
        json_stringify(#{ text: content })
    );

    if response.status == 200 {
        let result = json_parse(response.body);
        if result.flagged {
            return "ABORT:Content flagged by moderation";
        }
    }

    ctx
}
```

### Request Analytics

Log all requests to analytics service:

```rhai
// plugins/analytics.rhai
fn on_request(ctx) {
    ctx.metadata.start_time = now();
    ctx
}

fn on_complete(ctx) {
    let latency = now() - ctx.metadata.start_time;

    let event = #{
        timestamp: now(),
        user_id: ctx.user_id,
        model: ctx.request.model,
        latency_ms: latency,
        tokens: ctx.response.usage.total_tokens,
        cost: ctx.cost.total_cost
    };

    http_post(
        get_secret("ANALYTICS_ENDPOINT"),
        json_stringify(event)
    );

    ctx
}
```

### Custom Metrics Dashboard

Track custom metrics for Prometheus/Grafana:

```rhai
// plugins/metrics.rhai
fn on_response(ctx) {
    // Request counter by model
    metric_increment(`requests_by_model{model="${ctx.request.model}"}`);

    // Latency histogram
    metric_histogram("ultrallm_request_latency_ms", ctx.response.latency_ms);

    // Token usage
    metric_increment_by("tokens_total", ctx.response.usage.total_tokens);

    // Cost tracking
    if ctx.cost.total_cost > 0.10 {
        metric_increment("expensive_requests_total");
    }

    ctx
}
```

### PII Redaction

Redact sensitive data before logging:

```rhai
// plugins/pii_redactor.rhai
fn on_complete(ctx) {
    // Clone response for logging
    let log_data = ctx.response;

    // Redact SSN pattern
    let content = log_data.choices[0].message.content;
    content = content.replace(/\d{3}-\d{2}-\d{4}/, "[SSN REDACTED]");

    // Redact email
    content = content.replace(/[\w.-]+@[\w.-]+/, "[EMAIL REDACTED]");

    log_info(`Response: ${content}`);
    ctx
}
```

## Aborting Requests

Return a string starting with "ABORT:" to reject requests:

```rhai
fn on_request(ctx) {
    if ctx.request.messages.len() > 100 {
        return "ABORT:Too many messages (max 100)";
    }

    if ctx.request.model.contains("deprecated") {
        return "ABORT:This model is deprecated";
    }

    ctx
}
```

The client receives a 400 error with your message.

## Context Object Reference

The `ctx` object contains:

```rhai
ctx.request        // Request data
  .model           // Model name
  .messages        // Array of messages
  .temperature     // Temperature setting
  .max_tokens      // Max tokens
  .stream          // Streaming flag

ctx.user_id        // User identifier
ctx.api_key_id     // API key ID
ctx.request_id     // Unique request ID
ctx.metadata       // Custom metadata (read/write)

ctx.response       // Response data (on_response, on_complete)
  .choices         // Response choices
  .usage           // Token usage
  .latency_ms      // Request latency

ctx.cost           // Cost data (on_response, on_complete)
  .input_cost      // Input token cost
  .output_cost     // Output token cost
  .total_cost      // Total cost

ctx.error          // Error info (on_error only)
  .message         // Error message
  .code            // Error code
```

## Debugging

Enable debug logging:

```bash
RUST_LOG=debug ./ultrallm server --config config.yaml
```

Add debug output in your plugin:

```rhai
fn on_request(ctx) {
    log_debug(`Request: ${json_stringify(ctx.request)}`);
    log_debug(`User: ${ctx.user_id}`);
    ctx
}
```

## Next Steps

- [Full Plugin System Reference](PLUGIN_SYSTEM.md) - Complete API documentation
- [Example Plugins](../plugins/) - 11 production-ready examples
- [Migration Guide](../documentation/docs/guides/migration.md) - Converting LiteLLM callbacks
