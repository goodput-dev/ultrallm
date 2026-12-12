# Plugin Quick Start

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
let response = http_get("https://api.example.com/data");
let response = http_post("https://api.example.com/webhook", payload);
```

### Distributed Cache

```rhai
cache_set("my_key", "my_value", 300);  // TTL in seconds
let value = cache_get("my_key");
cache_delete("my_key");
```

### Custom Metrics

```rhai
metric_increment("my_counter");
metric_gauge("active_connections", 42);
metric_histogram("latency_ms", 23.5);
```

### Secrets

Access secrets from environment variables prefixed with `PLUGIN_`:

```bash
export PLUGIN_WEBHOOK_URL="https://hooks.example.com/abc"
```

```rhai
let webhook_url = get_secret("WEBHOOK_URL");  // reads PLUGIN_WEBHOOK_URL
```

## Practical Examples

### VIP User Routing

```rhai
fn on_route(ctx) {
    if ctx.user_id.starts_with("vip-") {
        ctx.request.model = "gpt-4";
    }
    ctx
}
```

### Rate Limiter

```rhai
fn on_request(ctx) {
    let key = `ratelimit:${ctx.user_id}`;
    let count = cache_get(key);

    if count >= 100 {
        return "ABORT:Rate limit exceeded";
    }

    cache_set(key, count + 1, 60);
    ctx
}
```

### External Moderation

```rhai
fn on_request(ctx) {
    let response = http_post(
        "https://api.moderator.com/check",
        json_stringify(#{ text: ctx.request.messages.last().content })
    );

    if json_parse(response.body).flagged {
        return "ABORT:Content flagged";
    }
    ctx
}
```

## Aborting Requests

Return a string starting with "ABORT:" to reject requests:

```rhai
fn on_request(ctx) {
    if ctx.request.messages.len() > 100 {
        return "ABORT:Too many messages";
    }
    ctx
}
```

## Full Documentation

See the [Plugin System Overview](../features/plugins.md) for complete API reference.
