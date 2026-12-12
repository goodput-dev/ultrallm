# Plugin System

UltraLLM provides a Rhai scripting engine for custom request/response processing — extend the gateway without forking it or pulling in a dependency tree. Plugins are sandboxed: outbound HTTP is SSRF-protected, secrets are reachable only through an explicit `PLUGIN_`-prefixed allowlist, and cache/metric namespaces are isolated per plugin.

## Overview

Plugins enable:

- **Request modification** - Transform requests before sending to LLM
- **Response processing** - Filter or modify LLM responses
- **Custom routing** - Dynamic routing logic
- **Logging and metrics** - Custom telemetry
- **Rate limiting** - Custom rate limit logic

## Configuration

```yaml
plugins:
  enabled: true
  directory: "./plugins"

  # Plugins to load (in order)
  load:
    - "request_logger"
    - "cost_optimizer"
    - "content_filter"
```

## Plugin Structure

Plugins are Rhai scripts (`.rhai` files):

```
plugins/
├── request_logger.rhai
├── request_logger.toml    # Optional config
├── cost_optimizer.rhai
├── cost_optimizer.toml
└── content_filter.rhai
```

## Hooks

Plugins can implement any of these 16 lifecycle hooks. A plugin only needs to define the hooks it cares about. Each hook can modify its subject, add metadata, or abort the request (`ctx.abort = true`).

| Hook | When | Use Case |
|------|------|----------|
| `on_request` | Request received, before processing | Modify request, add headers, abort early |
| `on_auth` | Before authentication | Custom auth logic |
| `on_route` | Before routing decision | Influence deployment selection |
| `on_cache_check` | Before cache lookup | Modify cache key, bypass cache |
| `on_cache_hit` | On cache hit, before returning | Modify or invalidate cached response |
| `on_budget_check` | Before budget check | Adjust limits or bypass |
| `on_provider_request` | Before calling the provider | Last chance to modify the request |
| `on_provider_response` | After provider response | Modify response before caching |
| `on_cost_calculate` | Before cost calculation | Adjust token counts or pricing |
| `on_cache_store` | Before storing in cache | Change what gets cached, or skip |
| `on_budget_update` | Before recording spend | Modify the cost that gets recorded |
| `on_log` | Before logging the request | Add metadata or suppress logging |
| `on_webhook` | Before firing webhooks | Modify webhook data or skip |
| `on_response` | Before returning to client | Final response modification |
| `on_error` | On error | Handle, retry, or fall back |
| `on_complete` | After completion (success or error) | Cleanup, analytics |

## Writing Plugins

### Basic Plugin

```rhai
// request_logger.rhai

fn on_request(ctx) {
    let request = ctx.request;
    let user = ctx.user;

    log_info(`Request from ${user.email}: ${request.model}`);

    // Return modified request (or original)
    request
}

fn on_response(ctx) {
    let response = ctx.response;
    let duration = ctx.duration_ms;

    log_info(`Response in ${duration}ms, tokens: ${response.usage.total_tokens}`);

    response
}
```

### Request Modification

```rhai
// cost_optimizer.rhai

fn on_request(ctx) {
    let request = ctx.request;

    // Downgrade to cheaper model for simple requests
    if request.messages.len() == 1 {
        let content = request.messages[0].content;
        if content.len() < 100 {
            request.model = "gpt-3.5-turbo";
            log_info("Downgraded to gpt-3.5-turbo for simple request");
        }
    }

    request
}
```

### Content Filtering

```rhai
// content_filter.rhai

fn on_response(ctx) {
    let response = ctx.response;

    // Filter content
    for choice in response.choices {
        let content = choice.message.content;

        // Remove competitor mentions
        content = content.replace("CompetitorName", "[REDACTED]");

        choice.message.content = content;
    }

    response
}
```

### Custom Routing

```rhai
// ab_tester.rhai

fn on_route(ctx) {
    let request = ctx.request;
    let user = ctx.user;

    // A/B test: 10% get new model
    let hash = user.id.hash() % 100;

    if hash < 10 {
        request.model = "gpt-4-turbo-preview";
        ctx.metadata.experiment = "new_model_v2";
    }

    request
}
```

### Custom Rate Limiting

There is no dedicated rate-limit hook — implement custom limits in `on_request` using the [cache API](#cache-api) for cross-instance counters, and abort over-limit requests with `ctx.abort`:

```rhai
// custom_rate_limiter.rhai

fn on_request(ctx) {
    let user = ctx.user;

    // Premium users get a higher limit
    let limit = if user.metadata.tier == "premium" { 1000 } else { 60 };

    let key = `ratelimit:${user.id}`;
    let count = cache_get(key);

    if count == () {
        cache_set(key, 1, 60);          // start a 60s window
    } else if count >= limit {
        ctx.abort = true;
        ctx.abort_reason = "Rate limit exceeded";
        ctx.abort_code = 429;
    } else {
        cache_set(key, count + 1, 60);
    }

    ctx.request
}
```

## Plugin Configuration

Use TOML files for plugin config:

```toml
# content_filter.toml

[settings]
enabled = true
log_level = "info"

[filters]
remove_competitors = true
competitor_names = ["CompanyA", "CompanyB"]

[thresholds]
max_response_length = 4000
```

Access config in any hook via `ctx.config`:

```rhai
fn on_request(ctx) {
    let competitors = ctx.config.filters.competitor_names;
    log_info(`Loaded ${competitors.len()} competitor names`);
    ctx.request
}
```

## Context Object

Plugins receive a context object with:

```rhai
ctx.request     // The request object
ctx.response    // The response (in post-hooks)
ctx.user        // Authenticated user
ctx.api_key     // API key used
ctx.metadata    // Mutable metadata bag
ctx.config      // Plugin configuration
ctx.duration_ms // Request duration (in post-hooks)
ctx.model       // Selected model
ctx.provider    // Selected provider
```

## Built-in Functions

### Logging Functions

```rhai
log_debug("Debug message");
log_info("Info message");
log_warn("Warning message");
log_error("Error message");
```

### HTTP API

Make HTTP requests to external services. Includes SSRF protection.

```rhai
// GET request
let response = http_get(url, headers);

// POST request
let response = http_post(url, body, headers);

// PUT request
let response = http_put(url, body, headers);

// DELETE request
let response = http_delete(url, headers);
```

**Response format:**
```rhai
#{
    "status": 200,           // HTTP status code
    "body": "...",           // Response body as string
    "error": ()              // Error message if failed, () if success
}
```

**Example:**
```rhai
let response = http_post(
    "https://api.example.com/validate",
    json_encode(#{ "text": content }),
    #{
        "Content-Type": "application/json",
        "Authorization": "Bearer token123"
    }
);

if response.error != () {
    log_error(`HTTP error: ${response.error}`);
} else if response.status == 200 {
    let result = json_decode(response.body);
    // Process result
}
```

**Security:**
- Requests to localhost, 127.0.0.1, and cloud metadata IPs are blocked
- Only http:// and https:// URLs are allowed
- Configurable timeout (default 5 seconds)

### Cache API

Distributed cache for storing data across proxy instances.

```rhai
// Store a value with TTL (seconds)
cache_set(key, value, ttl_seconds);

// Retrieve a value (returns () if not found)
let value = cache_get(key);

// Delete a key
cache_delete(key);

// Check if key exists
let exists = cache_exists(key);
```

**Example:**
```rhai
// Rate limiting with cache
let key = `ratelimit:user:${user_id}`;
let count = cache_get(key);

if count == () {
    cache_set(key, 1, 60);  // 60 second window
} else if count >= 100 {
    ctx.abort = true;
    ctx.abort_reason = "Rate limit exceeded";
    ctx.abort_code = 429;
} else {
    cache_set(key, count + 1, 60);
}
```

**Notes:**
- All plugin cache keys are prefixed with `plugin:` automatically
- TTL is in seconds
- Values can be numbers, strings, or JSON-serializable objects

### Metrics API

Emit custom metrics for monitoring dashboards.

```rhai
// Increment a counter by 1
metric_increment(name);

// Increment a counter by a specific value with labels
metric_increment_by(name, value, labels);

// Set a gauge value
metric_gauge(name, value);

// Record a histogram value
metric_histogram(name, value);
```

**Example:**
```rhai
// Count requests by model
metric_increment_by("requests_by_model", 1, #{
    "model": ctx.request.model,
    "provider": "openai"
});

// Track response latency
metric_histogram("response_latency_ms", ctx.response.latency_ms);

// Set current active connections
metric_gauge("active_connections", connection_count);
```

**Notes:**
- All plugin metric names are prefixed with `plugin_` automatically
- Labels must be a map of string keys to string values
- Use histograms for latency, duration, size measurements
- Use gauges for current values (queue depth, active connections)
- Use counters for cumulative values (total requests, total errors)

### Secrets API

Access secrets securely from environment variables.

```rhai
// Get a secret value (returns () if not found)
let value = get_secret(key);
```

**Example:**
```rhai
// Get API key for external service
let api_key = get_secret("EXTERNAL_API_KEY");

if api_key == () {
    log_error("External API key not configured");
    return ctx;
}

// Use the secret
let response = http_post(url, body, #{
    "Authorization": `Bearer ${api_key}`
});
```

**Security:**
- Only environment variables prefixed with `PLUGIN_` can be accessed
- The prefix is added automatically: `get_secret("MY_KEY")` reads `PLUGIN_MY_KEY`
- Secrets are never logged

### Utility Functions

```rhai
// Hash functions
let hash = sha256("text");

// Base64 encoding/decoding
let encoded = base64_encode("text");
let decoded = base64_decode(encoded);

// UUID generation
let uuid = generate_uuid();

// JSON encoding/decoding
let json_str = json_encode(#{ "key": "value" });
let obj = json_decode(json_str);

// Timestamps
let now = timestamp();  // Unix timestamp in seconds
```

## Error Handling

```rhai
fn on_request(ctx) {
    try {
        // Risky operation
        let result = external_call();
    } catch (err) {
        log_error(`Plugin error: ${err}`);
        // Return original request on error
        return ctx.request;
    }

    ctx.request
}
```

## Plugin Order

Plugins execute in configured order:

```yaml
plugins:
  load:
    - "auth_enhancer"     # First
    - "request_logger"    # Second
    - "cost_optimizer"    # Third
    - "content_filter"    # Last
```

Later plugins see modifications from earlier plugins.

## Example: A/B Testing

```rhai
// ab_tester.rhai

fn on_request(ctx) {
    let user = ctx.user;
    let request = ctx.request;

    // Consistent bucket assignment
    let bucket = user.id.hash() % 100;

    if bucket < 50 {
        ctx.metadata.variant = "control";
        request.model = "gpt-4";
    } else {
        ctx.metadata.variant = "treatment";
        request.model = "gpt-4-turbo";
    }

    request
}

fn on_complete(ctx) {
    let variant = ctx.metadata.variant;
    let duration = ctx.duration_ms;
    let tokens = ctx.response.usage.total_tokens;

    // Log for analysis
    metric_histogram(`ab_test.${variant}.latency`, duration);
    metric_histogram(`ab_test.${variant}.tokens`, tokens);
}
```

## Example Plugins

UltraLLM ships with example plugins in `plugins/examples/`:

| Plugin | API Demonstrated | Description |
|--------|------------------|-------------|
| `external_validation.rhai` | HTTP | Validate requests against external moderation service |
| `cached_rate_limit.rhai` | Cache | Distributed rate limiting across proxy instances |
| `metrics_dashboard.rhai` | Metrics | Custom metrics for monitoring dashboards |
| `secret_routing.rhai` | Secrets | Route requests based on secure configuration |
| `custom_rate_limiter.rhai` | Core | Flexible rate limiting with custom rules |
| `model_router.rhai` | Core | Dynamic model routing based on request content |
| `content_filter.rhai` | Core | Filter/modify response content |
| `ab_tester.rhai` | Core | A/B testing for model performance |
| `cost_alerter.rhai` | Core | Cost monitoring and alerts |
| `request_logger.rhai` | Core | Detailed request logging |
| `cost_optimizer.rhai` | Core | Automatic model downgrade for simple requests |

To use an example plugin:

```yaml
plugins:
  enabled: true
  directory: "./plugins/examples"
  load:
    - "cached_rate_limit"
    - "metrics_dashboard"
```

## Production Plugin Patterns

### Multi-Tenant Routing

Route requests to different models based on tenant tier:

```rhai
// multi_tenant_router.rhai

fn on_route(ctx) {
    let request = ctx.request;
    let user = ctx.user;

    // Get tenant tier from cache (populated by tenant service)
    let tenant_id = user.metadata.tenant_id;
    let tier = cache_get(`tenant:${tenant_id}:tier`);

    if tier == () {
        // Default tier if not found
        tier = "free";
    }

    // Route based on tier
    if tier == "enterprise" {
        // Enterprise gets latest models
        if request.model == "gpt-4" {
            request.model = "gpt-4-turbo";
        }
        ctx.metadata.tier = "enterprise";

    } else if tier == "pro" {
        // Pro gets standard models
        ctx.metadata.tier = "pro";

    } else {
        // Free tier gets cost-optimized routing
        if request.model == "gpt-4" {
            request.model = "gpt-3.5-turbo";
            log_info(`Downgraded free tier request from gpt-4`);
        }
        ctx.metadata.tier = "free";
    }

    // Track routing decisions
    metric_increment_by("tenant_requests", 1, #{
        "tier": ctx.metadata.tier,
        "model": request.model
    });

    request
}

fn on_complete(ctx) {
    // Track cost by tier
    let cost = ctx.response.cost;
    let tier = ctx.metadata.tier;

    metric_increment_by("tenant_cost", cost, #{
        "tier": tier
    });
}
```

### Cost Alerting with External Webhook

Send alerts when users exceed spend thresholds:

```rhai
// cost_alerter.rhai

fn on_complete(ctx) {
    let user_id = ctx.user.id;
    let cost = ctx.response.cost;

    // Get daily spend from cache
    let today = timestamp() / 86400;  // Day number
    let spend_key = `spend:${user_id}:${today}`;
    let daily_spend = cache_get(spend_key);

    if daily_spend == () {
        daily_spend = 0.0;
    }

    daily_spend = daily_spend + cost;
    cache_set(spend_key, daily_spend, 86400);  // Expire at midnight

    // Check thresholds
    let threshold_50 = 50.0;
    let threshold_100 = 100.0;

    // Alert at 50% threshold
    if daily_spend >= threshold_50 {
        let alerted_key = `alerted:50:${user_id}:${today}`;
        if cache_get(alerted_key) == () {
            send_slack_alert(user_id, daily_spend, 50);
            cache_set(alerted_key, true, 86400);
        }
    }

    // Alert at 100% threshold
    if daily_spend >= threshold_100 {
        let alerted_key = `alerted:100:${user_id}:${today}`;
        if cache_get(alerted_key) == () {
            send_slack_alert(user_id, daily_spend, 100);
            cache_set(alerted_key, true, 86400);
        }
    }
}

fn send_slack_alert(user_id, spend, threshold) {
    let webhook_url = get_secret("SLACK_WEBHOOK_URL");
    if webhook_url == () {
        log_warn("SLACK_WEBHOOK_URL not configured");
        return;
    }

    let message = #{
        "text": `Cost Alert: User ${user_id} has reached ${threshold}% of daily limit`,
        "attachments": [
            #{
                "color": if threshold >= 100 { "danger" } else { "warning" },
                "fields": [
                    #{ "title": "User ID", "value": user_id, "short": true },
                    #{ "title": "Daily Spend", "value": `$${spend}`, "short": true }
                ]
            }
        ]
    };

    let response = http_post(webhook_url, json_encode(message), #{
        "Content-Type": "application/json"
    });

    if response.error != () {
        log_error(`Failed to send Slack alert: ${response.error}`);
    }
}
```

### Request Validation with External API

Validate requests against an external moderation service:

```rhai
// external_validator.rhai

fn on_request(ctx) {
    let request = ctx.request;

    // Extract user content for validation
    let content = "";
    for msg in request.messages {
        if msg.role == "user" {
            content = content + " " + msg.content;
        }
    }

    if content.len() == 0 {
        return request;
    }

    // Call external moderation API
    let api_key = get_secret("MODERATION_API_KEY");
    let api_url = get_secret("MODERATION_API_URL");

    if api_key == () || api_url == () {
        log_warn("Moderation API not configured, skipping validation");
        return request;
    }

    let response = http_post(api_url, json_encode(#{
        "text": content,
        "categories": ["hate", "violence", "self-harm"]
    }), #{
        "Content-Type": "application/json",
        "Authorization": `Bearer ${api_key}`
    });

    if response.error != () {
        // Fail open - allow request if API fails
        log_error(`Moderation API error: ${response.error}`);
        metric_increment("moderation_api_errors");
        return request;
    }

    let result = json_decode(response.body);

    // Check if content was flagged
    if result.flagged == true {
        log_warn(`Content flagged for: ${result.categories}`);
        metric_increment_by("content_flagged", 1, #{
            "category": result.categories[0]
        });

        // Block the request
        ctx.abort = true;
        ctx.abort_reason = "Content policy violation";
        ctx.abort_code = 400;
    }

    request
}
```

### Error Handling and Retry Patterns

Implement custom fallback logic with retries:

```rhai
// fallback_handler.rhai

fn on_error(ctx) {
    let error = ctx.error;
    let request = ctx.request;

    // Track error by type
    let error_type = categorize_error(error);
    metric_increment_by("request_errors", 1, #{
        "type": error_type,
        "model": request.model
    });

    // Handle rate limit errors
    if error_type == "rate_limit" {
        // Try alternative model
        let fallback = get_fallback_model(request.model);
        if fallback != () {
            log_info(`Rate limited on ${request.model}, falling back to ${fallback}`);
            request.model = fallback;
            ctx.retry = true;
            ctx.retry_count = 1;
            return request;
        }
    }

    // Handle timeout errors
    if error_type == "timeout" {
        // Retry with smaller context
        if request.messages.len() > 5 {
            log_info("Timeout, retrying with truncated messages");
            request.messages = request.messages.slice(-3);  // Keep last 3
            ctx.retry = true;
            ctx.retry_count = 1;
            return request;
        }
    }

    // Handle provider errors
    if error_type == "provider_error" {
        // Try different provider
        if request.model.contains("openai") {
            request.model = "anthropic/claude-3-sonnet";
            log_info("Provider error, falling back to Anthropic");
            ctx.retry = true;
            return request;
        }
    }

    request
}

fn categorize_error(error) {
    if error.contains("rate limit") || error.contains("429") {
        return "rate_limit";
    }
    if error.contains("timeout") || error.contains("timed out") {
        return "timeout";
    }
    if error.contains("500") || error.contains("503") {
        return "provider_error";
    }
    return "unknown";
}

fn get_fallback_model(model) {
    if model == "gpt-4" {
        return "gpt-3.5-turbo";
    }
    if model == "gpt-4-turbo" {
        return "gpt-4";
    }
    if model == "claude-3-opus" {
        return "claude-3-sonnet";
    }
    return ();
}
```

### Plugin Testing Guide

#### Unit Testing with Mock Context

Create test fixtures for plugin development:

```rhai
// test_helpers.rhai (included in test runs)

fn create_mock_context() {
    #{
        "request": #{
            "model": "gpt-4",
            "messages": [
                #{ "role": "user", "content": "Hello" }
            ]
        },
        "user": #{
            "id": "user_123",
            "email": "test@example.com",
            "metadata": #{}
        },
        "metadata": #{},
        "duration_ms": 100
    }
}

fn create_mock_response() {
    #{
        "choices": [
            #{
                "message": #{
                    "role": "assistant",
                    "content": "Hello! How can I help?"
                }
            }
        ],
        "usage": #{
            "prompt_tokens": 10,
            "completion_tokens": 8,
            "total_tokens": 18
        },
        "cost": 0.0003
    }
}
```

#### Integration Testing

Test plugins with the UltraLLM test harness:

```bash
# Run plugin tests
cargo test --test plugin_tests

# Test specific plugin
cargo test --test plugin_tests -- cost_optimizer
```

#### Testing Best Practices

1. **Test all hooks** - Verify each hook your plugin implements
2. **Test error cases** - External API failures, cache misses
3. **Test edge cases** - Empty messages, missing metadata
4. **Use mock services** - Don't hit real external APIs in tests
5. **Verify metrics** - Check that metrics are emitted correctly

### Plugin Performance Guidelines

| Aspect | Guideline |
|--------|-----------|
| Hook execution | < 10ms for sync, < 100ms for async |
| External calls | Use timeouts, cache results |
| Cache usage | TTL 60s-3600s, avoid hot keys |
| Metrics | Limit label cardinality |
| Logging | Debug level for verbose, info for important |

### Security Checklist

- [ ] No hardcoded secrets (use `get_secret()`)
- [ ] Validate all external API responses
- [ ] Sanitize user input before logging
- [ ] Use HTTPS for external calls
- [ ] Implement rate limiting for external calls
- [ ] Log security-relevant events

## See Also

- [Plugin reference](../../../docs/PLUGIN_SYSTEM.md) and [Plugin quickstart](../../../docs/PLUGIN_QUICKSTART.md)
- [Guardrails](guardrails.md) — built-in safety checks
- [Telemetry](telemetry.md) — where plugin metrics surface
- [Trust & Security](../security/index.md) — SSRF protection and the secrets allowlist
