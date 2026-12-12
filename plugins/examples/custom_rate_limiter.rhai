// Custom Rate Limiter Plugin
// Implements flexible rate limiting with custom rules
//
// Hooks: on_request, on_response
// Priority: 90 (runs early to block requests quickly)

// Configuration
let RULES = [
    #{
        "name": "global_rpm",
        "type": "global",
        "limit": 1000,
        "window_seconds": 60,
        "action": "reject"  // "reject" or "queue"
    },
    #{
        "name": "user_rpm",
        "type": "per_user",
        "limit": 60,
        "window_seconds": 60,
        "action": "reject"
    },
    #{
        "name": "model_tpm",
        "type": "per_model",
        "limit": 100000,  // tokens per minute
        "window_seconds": 60,
        "action": "reject",
        "metric": "tokens"  // "requests" or "tokens"
    },
    #{
        "name": "expensive_models",
        "type": "per_model",
        "models": ["gpt-4", "gpt-4-turbo", "claude-3-opus"],
        "limit": 10,
        "window_seconds": 60,
        "action": "reject"
    }
];

// In-memory counters (in production, use Redis)
let COUNTERS = #{};

// Helper: Get current window
fn current_window(window_seconds) {
    // Simplified - returns window ID
    let now = timestamp();  // Assume this returns unix timestamp
    now / window_seconds
}

// Helper: Get counter key
fn counter_key(rule, ctx) {
    let key = rule.name;
    
    if rule.type == "per_user" && ctx.request.user_id != () {
        key = `${key}:${ctx.request.user_id}`;
    } else if rule.type == "per_model" {
        key = `${key}:${ctx.request.model}`;
    } else if rule.type == "per_api_key" && ctx.request.api_key_id != () {
        key = `${key}:${ctx.request.api_key_id}`;
    }
    
    // Add window
    let window = current_window(rule.window_seconds);
    `${key}:${window}`
}

// Helper: Check if model matches rule
fn model_matches(rule, model) {
    if rule.models == () {
        return true;
    }
    for m in rule.models {
        if m == model {
            return true;
        }
    }
    false
}

// on_request hook - check rate limits
fn on_request(ctx) {
    let model = ctx.request.model;
    
    for rule in RULES {
        // Skip if rule has specific models and doesn't match
        if rule.models != () && !model_matches(rule, model) {
            continue;
        }
        
        let key = counter_key(rule, ctx);
        let current = COUNTERS[key];
        if current == () {
            current = 0;
        }
        
        // Check limit
        if current >= rule.limit {
            print(`[RATE LIMIT] Rule '${rule.name}' exceeded: ${current}/${rule.limit}`);
            
            if rule.action == "reject" {
                // Abort the request
                ctx.abort = true;
                ctx.abort_reason = `Rate limit exceeded: ${rule.name}`;
                ctx.abort_code = 429;
                ctx.abort_headers = #{
                    "X-RateLimit-Limit": `${rule.limit}`,
                    "X-RateLimit-Remaining": "0",
                    "X-RateLimit-Reset": `${rule.window_seconds}`,
                    "Retry-After": `${rule.window_seconds}`
                };
                return ctx;
            }
        }
        
        // Increment counter
        COUNTERS[key] = current + 1;
        
        // Store for headers
        ctx.metadata[`ratelimit_${rule.name}_remaining`] = rule.limit - current - 1;
        ctx.metadata[`ratelimit_${rule.name}_limit`] = rule.limit;
    }
    
    ctx
}

// on_response hook - add rate limit headers and update token counts
fn on_response(ctx) {
    // Update token-based limits
    if ctx.response.tokens != () {
        for rule in RULES {
            if rule.metric == "tokens" {
                let key = counter_key(rule, ctx);
                let current = COUNTERS[key];
                if current == () {
                    current = 0;
                }
                // Add tokens used
                let tokens = ctx.response.tokens.total;
                COUNTERS[key] = current + tokens;
            }
        }
    }
    
    // Add rate limit headers to response
    for key in ctx.metadata.keys() {
        if key.starts_with("ratelimit_") && key.ends_with("_remaining") {
            let rule_name = key.sub_string(10, key.len() - 10);
            ctx.response.headers["X-RateLimit-Remaining-" + rule_name] = 
                `${ctx.metadata[key]}`;
        }
    }
    
    ctx
}

// on_complete hook - log rate limit usage
fn on_complete(ctx) {
    // Log current usage for monitoring
    for rule in RULES {
        let key = counter_key(rule, ctx);
        let current = COUNTERS[key];
        if current != () && current > 0 {
            let pct = (current * 100) / rule.limit;
            if pct > 80 {
                print(`[RATE LIMIT WARNING] ${rule.name}: ${pct}% used (${current}/${rule.limit})`);
            }
        }
    }
    
    ctx
}
