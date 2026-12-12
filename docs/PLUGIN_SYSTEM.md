# Rhai Plugin System

UltraLLM includes a powerful plugin system based on [Rhai](https://rhai.rs/), a safe embedded scripting language for Rust. Plugins allow you to extend the proxy's functionality without recompilation.

## Table of Contents

- [Quick Start](#quick-start)
- [Plugin Hooks](#plugin-hooks)
- [Plugin API](#plugin-api)
- [Example Plugins](#example-plugins)
- [Configuration](#configuration)
- [Security](#security)
- [Best Practices](#best-practices)

## Quick Start

### 1. Create a Plugin

Create a file `plugins/my_plugin.rhai`:

```rhai
// Simple request logger
fn on_request(context) {
    let model = context.request.model;
    let user_id = context.user_id;

    log_info(`Request for model ${model} from user ${user_id}`);

    // Return context to continue processing
    context
}
```

### 2. Create Plugin Metadata

Create `plugins/my_plugin.toml`:

```toml
[metadata]
name = "my_plugin"
version = "1.0.0"
description = "Logs incoming requests"
author = "Your Name"
hooks = ["on_request"]
priority = 0
enabled = true
```

### 3. Enable Plugins

In your `config.yaml`:

```yaml
plugins:
  enabled: true
  directory: "./plugins"
```

### 4. Run the Server

```bash
./target/release/ultrallm server --config config.yaml
```

Plugins will be automatically loaded on startup!

## Plugin Hooks

Plugins can hook into 16 different points in the request lifecycle:

### Request Lifecycle Hooks

| Hook | When Called | Can Modify | Can Abort |
|------|-------------|------------|-----------|
| `on_request` | Request received | Request | ✅ |
| `on_auth` | Before authentication | Auth context | ✅ |
| `on_route` | Before routing | Model selection | ✅ |
| `on_cache_check` | Before cache lookup | Cache key | ❌ |
| `on_cache_hit` | Cache hit found | Cached response | ✅ |
| `on_budget_check` | Before budget check | Budget limits | ❌ |
| `on_provider_request` | Before provider call | Provider request | ✅ |
| `on_provider_response` | After provider response | Response data | ❌ |
| `on_cost_calculate` | Before cost calc | Cost amounts | ❌ |
| `on_cache_store` | Before caching | Cache data | ❌ |
| `on_budget_update` | Before budget update | Cost recorded | ❌ |
| `on_log` | Before logging | Log data | ❌ |
| `on_webhook` | Before webhook | Webhook data | ❌ |
| `on_response` | Before client response | Final response | ❌ |
| `on_error` | On error | Error handling | ❌ |
| `on_complete` | Request complete | N/A | ❌ |

### Hook Example

```rhai
fn on_request(context) {
    // Access request data
    let model = context.request.model;
    let messages = context.request.messages;
    let params = context.request.params;

    // Modify the request
    context.request.model = "gpt-4";

    // Add metadata for later hooks
    context.metadata.my_data = "value";

    // Return modified context
    context
}

fn on_response(context) {
    // Access response data
    if context.response != () {
        let status = context.response.status_code;
        let latency = context.response.latency_ms;
        log_info(`Response: status=${status}, latency=${latency}ms`);
    }

    // Access metadata from earlier hooks
    let my_data = context.metadata.my_data;

    context
}
```

### Aborting Requests

Plugins can abort requests by returning a string starting with "ABORT:":

```rhai
fn on_request(context) {
    let user_id = context.user_id;

    if user_id == () {
        return "ABORT:Authentication required";
    }

    if context.request.model == "forbidden-model" {
        return "ABORT:Model not allowed";
    }

    context
}
```

## Plugin API

Plugins have access to a rich API of built-in functions:

### Logging

```rhai
log_info("Info message");
log_warn("Warning message");
log_error("Error message");
log_debug("Debug message");
```

### Utilities

```rhai
// Generate UUID
let id = uuid();

// Get current timestamp (milliseconds)
let now_ms = now();

// Hash a string (SHA-256)
let hash = hash("my-string");
```

### JSON Operations

```rhai
// Parse JSON string
let obj = json_parse('{"key": "value"}');

// Convert to JSON string
let json_str = json_stringify(obj);
```

### String Operations

```rhai
// Check prefixes/suffixes
if starts_with(user_id, "vip-") {
    log_info("VIP user detected");
}

if ends_with(model, "-turbo") {
    log_info("Turbo model requested");
}

// Case conversion
let lower = to_lowercase("Hello");
let upper = to_uppercase("world");

// Trim whitespace
let clean = trim("  spaced  ");

// Split and join
let parts = split("a,b,c", ",");  // ["a", "b", "c"]
let joined = join(parts, "-");     // "a-b-c"
```

### Regular Expressions

```rhai
// Match pattern
if regex_match(r"\d{3}-\d{4}", phone_number) {
    log_info("Valid phone format");
}

// Replace with regex
let cleaned = regex_replace(r"[^a-zA-Z0-9]", text, "");
```

### Math Operations

```rhai
let smaller = min(5, 10);  // 5
let larger = max(5, 10);   // 10
let positive = abs(-5);     // 5
let clamped = clamp(value, 0, 100);  // Constrain to range
```

### Array Operations

```rhai
let arr = [1, 2, 3, 2, 1];

// Check if array contains item
if array_contains(arr, 2) {
    log_info("Found 2");
}

// Get unique elements
let unique = array_unique(arr);  // [1, 2, 3]
```

### Map Operations

```rhai
let map = #{ name: "John", age: 30 };

// Get with default
let name = map_get(map, "name", "Unknown");

// Check key existence
if map_has(map, "age") {
    log_info("Age is present");
}

// Get all keys/values
let keys = map_keys(map);      // ["name", "age"]
let values = map_values(map);  // ["John", 30]
```

## Example Plugins

### Request Logger

```rhai
fn on_request(context) {
    let model = context.request.model;
    let user_id = context.user_id;
    log_info(`Request: model=${model}, user=${user_id}`);
    context
}

fn on_response(context) {
    if context.cost != () {
        let cost = context.cost.total_cost;
        let tokens = context.cost.input_tokens + context.cost.output_tokens;
        log_info(`Response: cost=$${cost}, tokens=${tokens}`);
    }
    context
}
```

### Content Filter

```rhai
fn on_request(context) {
    let messages = json_stringify(context.request.messages);
    let prohibited = ["hack", "exploit", "malware"];

    for term in prohibited {
        if regex_match(term, to_lowercase(messages)) {
            return `ABORT:Prohibited content: ${term}`;
        }
    }

    context
}
```

### VIP User Upgrade

```rhai
fn on_route(context) {
    let user_id = context.user_id;

    // Upgrade VIP users to better models
    if user_id != () && starts_with(user_id, "vip-") {
        if context.request.model == "gpt-3.5-turbo" {
            log_info(`Upgrading VIP user to GPT-4`);
            context.request.model = "gpt-4";
        }
    }

    context
}
```

### Cost Optimizer

```rhai
fn on_cost_calculate(context) {
    if context.cost == () {
        return context;
    }

    let tokens = context.cost.input_tokens + context.cost.output_tokens;
    let original_cost = context.cost.total_cost;

    // Volume discount
    if tokens > 10000 {
        let discount = 0.1;  // 10% off
        context.cost.total_cost = original_cost * (1.0 - discount);
        log_info(`Applied volume discount: saved $${original_cost * discount}`);
    }

    context
}
```

### Custom Authentication

```rhai
fn on_auth(context) {
    let headers = context.request.headers;
    let custom_token = map_get(headers, "X-Custom-Token", "");

    if custom_token == "" {
        return "ABORT:Custom token required";
    }

    // Validate token (simplified example)
    if !starts_with(custom_token, "valid-") {
        return "ABORT:Invalid custom token";
    }

    // Store validated user ID in context
    context.user_id = hash(custom_token);

    context
}
```

## Configuration

### Global Plugin Configuration

In `config.yaml`:

```yaml
plugins:
  enabled: true
  directory: "./plugins"

  # Optional: Explicit plugin list (overrides auto-discovery)
  plugins:
    - path: "./plugins/request_logger.rhai"
      enabled: true
      priority: 0
      config:
        log_level: "info"

    - path: "./plugins/content_filter.rhai"
      enabled: true
      priority: 200  # Higher priority = runs first
      config:
        prohibited_terms:
          - "hack"
          - "exploit"
```

### Plugin Priority

Plugins execute in priority order (highest to lowest):

- **200+**: Security filters (run first)
- **100-199**: Routing and auth modifications
- **0-99**: Logging and analytics
- **Negative**: Cleanup and post-processing

### Plugin Metadata (`.toml` file)

```toml
[metadata]
name = "my_plugin"                    # Unique plugin identifier
version = "1.0.0"                     # Semantic version
description = "Plugin description"     # Human-readable description
author = "Author Name"                 # Plugin author
hooks = ["on_request", "on_response"] # Implemented hooks
priority = 100                         # Execution priority
enabled = true                         # Enable/disable

[config]
# Plugin-specific configuration
custom_setting = "value"
max_retries = 3
```

### Accessing Plugin Config in Rhai

```rhai
fn on_request(context) {
    // Access plugin config
    let max_retries = config.max_retries;
    let custom_setting = config.custom_setting;

    log_info(`Config: max_retries=${max_retries}`);

    context
}
```

## Security

### Sandboxing

Plugins run in a secure sandbox with:

- **No file system access** (except through approved APIs)
- **No network access** (except through proxy)
- **Limited memory** (configurable)
- **Limited operations** (prevents infinite loops)
- **No unsafe code execution**

### Resource Limits

Configured in the plugin manager:

```rust
engine.set_max_operations(100_000);    // Max operations per execution
engine.set_max_string_size(1_000_000); // Max string size (1MB)
engine.set_max_array_size(10_000);     // Max array elements
engine.set_max_map_size(10_000);       // Max map size
```

### Best Practices

1. **Validate Input**: Always check context data before using
2. **Handle Errors**: Use `if` checks instead of assuming data exists
3. **Limit Computation**: Avoid complex loops or recursion
4. **Log Carefully**: Don't log sensitive data
5. **Test Thoroughly**: Test plugins with various inputs
6. **Version Control**: Keep plugin code in version control

### Example: Safe Plugin

```rhai
fn on_request(context) {
    // ✅ Check before accessing
    if context.user_id != () {
        let user_id = context.user_id;
        log_info(`User: ${user_id}`);
    } else {
        log_warn("No user ID provided");
    }

    // ✅ Validate data
    let model = context.request.model;
    if model.len() > 100 {
        return "ABORT:Invalid model name";
    }

    // ✅ Safe operations only
    let hash_id = hash(model);

    context
}
```

## Advanced Topics

### Plugin-to-Plugin Communication

Use `context.metadata` to share data between plugins:

```rhai
// Plugin 1: Set metadata
fn on_request(context) {
    context.metadata.user_tier = "premium";
    context
}

// Plugin 2: Read metadata
fn on_cost_calculate(context) {
    let user_tier = context.metadata.user_tier;
    if user_tier == "premium" {
        context.cost.total_cost *= 0.9;  // 10% discount
    }
    context
}
```

### Dynamic Plugin Reloading

Reload plugins without restarting the server (API endpoint):

```bash
# Reload specific plugin
curl -X POST http://localhost:4000/admin/plugins/my_plugin/reload \
  -H "Authorization: Bearer $ADMIN_TOKEN"

# Enable/disable plugin
curl -X PATCH http://localhost:4000/admin/plugins/my_plugin \
  -H "Authorization: Bearer $ADMIN_TOKEN" \
  -d '{"enabled": false}'
```

### Plugin Development Workflow

1. **Write Plugin**: Create `.rhai` file with hooks
2. **Add Metadata**: Create `.toml` with plugin info
3. **Test Locally**: Use test scripts or manual requests
4. **Monitor Logs**: Check for plugin execution and errors
5. **Iterate**: Modify and reload without restarting

### Debugging Plugins

```rhai
fn on_request(context) {
    // Debug logging
    log_debug(`Context: ${json_stringify(context)}`);

    // Conditional breakpoints
    if context.request.model == "debug-model" {
        log_info("Debug breakpoint hit");
        // Inspect state here
    }

    context
}
```

## Performance Considerations

- **Compiled Once**: Plugins are compiled to AST on load
- **Cached Execution**: ASTs are reused across requests
- **Low Overhead**: Rhai is designed for performance
- **Parallel Safe**: Multiple plugins can execute concurrently

## Troubleshooting

### Plugin Not Loading

Check logs for compilation errors:
```
ERROR Failed to load plugin: my_plugin
ERROR Failed to compile plugin: Syntax error at line 10
```

### Plugin Not Executing

Verify:
1. Plugin is enabled in metadata
2. Hook name matches exactly (e.g., `on_request` not `onRequest`)
3. Plugin declares the hook in metadata `hooks` array

### Unexpected Behavior

Add debug logging:
```rhai
fn on_request(context) {
    log_debug(`Entering on_request`);
    log_debug(`Model: ${context.request.model}`);
    // ... rest of logic
}
```

## Complete Examples

See `plugins/examples/` for complete, working examples:

| Plugin | Description | Hooks Used |
|--------|-------------|------------|
| **request_logger.rhai** | Comprehensive request/response logging with cost tracking | `on_request`, `on_response`, `on_error`, `on_complete` |
| **ab_tester.rhai** | A/B testing with weighted variants and consistent user assignment | `on_route`, `on_complete` |
| **custom_rate_limiter.rhai** | Flexible rate limiting per user/model/endpoint | `on_request`, `on_response` |
| **content_filter.rhai** | PII detection, profanity filtering, prompt injection detection | `on_request`, `on_response` |
| **cost_alerter.rhai** | Budget monitoring with threshold alerts and webhooks | `on_cost_calculate`, `on_budget_update`, `on_complete` |

### Request Logger

Logs detailed request information including timing, tokens, and costs:

```rhai
fn on_request(ctx) {
    let request_id = ctx.request.id;
    let model = ctx.request.model;
    let user_id = ctx.request.user_id;

    // Store start time for latency calculation
    ctx.metadata.start_time = now();

    log_info(`[${request_id}] Request: model=${model}, user=${user_id}`);
    ctx
}

fn on_response(ctx) {
    let latency = now() - ctx.metadata.start_time;
    let cost = ctx.cost.total;
    let tokens = ctx.response.tokens.input + ctx.response.tokens.output;

    log_info(`[${ctx.request.id}] Response: ${latency}ms, ${tokens} tokens, $${cost}`);
    ctx
}
```

### A/B Tester

Routes requests to different model variants for testing:

```rhai
fn on_route(ctx) {
    let user_id = ctx.request.user_id;
    let experiment = "gpt4-vs-claude";

    // Consistent assignment based on user hash
    let hash = hash(user_id + experiment);
    let variant = if hash % 100 < 50 { "control" } else { "treatment" };

    if variant == "treatment" {
        ctx.request.model = "claude-3-5-sonnet";
    }

    ctx.metadata.experiment = experiment;
    ctx.metadata.variant = variant;
    ctx
}
```

### Content Filter

Detects and blocks sensitive content:

```rhai
fn on_request(ctx) {
    let content = json_stringify(ctx.request.messages);

    // Check for PII patterns
    if regex_match(r"\d{3}-\d{2}-\d{4}", content) {
        return "ABORT:PII detected (SSN pattern)";
    }

    if regex_match(r"\d{4}[- ]?\d{4}[- ]?\d{4}[- ]?\d{4}", content) {
        return "ABORT:PII detected (credit card pattern)";
    }

    ctx
}
```

### Cost Alerter

Monitors spending and triggers alerts:

```rhai
fn on_budget_update(ctx) {
    let usage_pct = (ctx.budget.used / ctx.budget.limit) * 100;

    if usage_pct >= 90 {
        log_warn(`CRITICAL: Budget at ${usage_pct}%!`);
        // Trigger webhook
        ctx.metadata.alert = "critical";
    } else if usage_pct >= 75 {
        log_warn(`WARNING: Budget at ${usage_pct}%`);
    }

    ctx
}
```

## Next Steps

- Explore the [API Reference](API_REFERENCE.md)
- Check out [Example Plugins](../plugins/examples/)
- Read the [Plugin Development Guide](PLUGIN_DEVELOPMENT.md)
- Join the community to share your plugins!
