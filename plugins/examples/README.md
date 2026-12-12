# UltraLLM Plugin Examples

This directory contains example plugins demonstrating the plugin system capabilities.

## Available Plugins

### 1. Request Logger (`request_logger.rhai`)
Logs detailed information about each request for debugging and analytics.

**Hooks Used:**
- `on_request` - Log incoming request details
- `on_response` - Log successful response metrics
- `on_error` - Log error information
- `on_complete` - Log final status

**Features:**
- Configurable logging (headers, body, tokens, cost, latency)
- User and API key tracking
- Request timing

### 2. A/B Tester (`ab_tester.rhai`)
Routes requests to different deployments for A/B testing experiments.

**Hooks Used:**
- `on_route` - Modify routing decision based on experiment
- `on_complete` - Log experiment results

**Features:**
- Multiple concurrent experiments
- Consistent user assignment (hash-based)
- Configurable control/treatment percentages
- User targeting
- Results logging for analytics

### 3. Custom Rate Limiter (`custom_rate_limiter.rhai`)
Implements flexible rate limiting with custom rules.

**Hooks Used:**
- `on_request` - Check and enforce rate limits
- `on_response` - Update token-based limits, add headers

**Features:**
- Multiple limit types (global, per-user, per-model, per-API-key)
- Request and token-based limits
- Configurable windows
- Rate limit headers in response
- Warning logs for high usage

### 4. Content Filter (`content_filter.rhai`)
Filters and moderates request content for safety.

**Hooks Used:**
- `on_request` - Filter input content
- `on_response` - Optionally filter response

**Features:**
- PII detection (SSN, credit cards, emails)
- Profanity filtering
- Prompt injection detection
- Maximum content length enforcement
- Blocked request logging

### 5. Cost Alerter (`cost_alerter.rhai`)
Monitors spend and sends alerts when thresholds are exceeded.

**Hooks Used:**
- `on_cost_calculate` - Check for expensive requests
- `on_budget_update` - Check budget thresholds
- `on_complete` - Track daily costs

**Features:**
- Multiple budget threshold alerts (50%, 75%, 90%, 100%)
- Expensive request detection
- Daily cost warnings
- Webhook integration for alerts
- Deduplication of alerts

## Using Plugins

### Installation

1. Copy the desired plugin file to your plugins directory:
   ```bash
   cp plugins/examples/request_logger.rhai /etc/ultrallm/plugins/
   ```

2. Enable plugins in your configuration:
   ```yaml
   plugins:
     enabled: true
     directory: /etc/ultrallm/plugins
   ```

3. Restart UltraLLM

### Plugin Structure

Each plugin is a Rhai script that implements one or more hook functions:

```rhai
// on_request hook - called when request is received
fn on_request(ctx) {
    // Access request data
    let model = ctx.request.model;
    let user_id = ctx.request.user_id;
    
    // Modify context or abort
    if should_block {
        ctx.abort = true;
        ctx.abort_reason = "Blocked by plugin";
        ctx.abort_code = 403;
    }
    
    // Return modified context
    ctx
}
```

### Available Hooks

| Hook | Description | Can Modify | Can Abort |
|------|-------------|------------|-----------|
| `on_request` | Request received | Request | Yes |
| `on_auth` | Before authentication | Auth data | Yes |
| `on_route` | Before routing | Routing | Yes |
| `on_cache_check` | Before cache lookup | Cache key | No |
| `on_cache_hit` | Cache hit | Response | No |
| `on_budget_check` | Before budget check | Budget | Yes |
| `on_provider_request` | Before provider call | Request | Yes |
| `on_provider_response` | After provider response | Response | No |
| `on_cost_calculate` | Before cost calculation | Cost | No |
| `on_cache_store` | Before caching | Cache entry | No |
| `on_budget_update` | Before budget update | Cost | No |
| `on_log` | Before logging | Log data | No |
| `on_webhook` | Before webhook | Webhook data | No |
| `on_response` | Before response sent | Response | No |
| `on_error` | On error | Error | No |
| `on_complete` | Request complete | N/A | No |

### Context Object

The `ctx` object contains:

```rhai
ctx = #{
    request: #{
        id: "uuid",
        model: "gpt-4",
        user_id: "user-123",
        api_key_id: "key-456",
        content: "message content",
        timestamp: 1234567890,
        headers: #{}
    },
    response: #{
        body: "...",
        tokens: #{ input: 100, output: 50 },
        latency_ms: 1234
    },
    routing: #{
        deployment: "deployment-id",
        provider: "openai",
        reason: "round_robin"
    },
    cost: #{
        total: 0.05,
        input: 0.03,
        output: 0.02
    },
    budget: #{
        used: 10.00,
        limit: 100.00
    },
    cache: #{
        hit: false,
        key: "cache-key"
    },
    error: #{
        code: "rate_limit",
        message: "Rate limit exceeded"
    },
    metadata: #{}  // For plugin-to-plugin communication
}
```

### Best Practices

1. **Keep plugins focused** - Each plugin should do one thing well
2. **Handle missing data** - Always check for `()` (null) values
3. **Use metadata** - Share data between hooks via `ctx.metadata`
4. **Log appropriately** - Use `print()` for debugging, but not excessively
5. **Test thoroughly** - Plugins can block requests if they error

## Creating Custom Plugins

1. Start with a template:
   ```rhai
   // My Custom Plugin
   // Description: What this plugin does
   //
   // Hooks: list hooks used
   // Priority: 50
   
   fn on_request(ctx) {
       // Your logic here
       ctx
   }
   ```

2. Test with a non-production deployment first
3. Monitor logs for errors after deployment
