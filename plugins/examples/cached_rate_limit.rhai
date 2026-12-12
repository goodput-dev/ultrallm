// Cached Rate Limiter Plugin
// Demonstrates the Cache API for distributed rate limiting
//
// Hooks: on_request, on_response
// Priority: 90 (runs early to block requests quickly)
//
// This plugin uses the cache API for distributed rate limiting
// that works across multiple proxy instances.

// Configuration
let RATE_LIMITS = #{
    "global": #{
        "limit": 10000,
        "window_seconds": 60
    },
    "per_user": #{
        "limit": 100,
        "window_seconds": 60
    },
    "per_model": #{
        "gpt-4": #{ "limit": 20, "window_seconds": 60 },
        "gpt-4-turbo": #{ "limit": 30, "window_seconds": 60 },
        "claude-3-opus": #{ "limit": 15, "window_seconds": 60 },
        "default": #{ "limit": 200, "window_seconds": 60 }
    }
};

// Helper: Get current time window
fn get_window_key(prefix, window_seconds) {
    // Window changes every window_seconds
    // This creates rolling windows
    let window_id = timestamp() / window_seconds;
    `${prefix}:${window_id}`
}

// Helper: Increment and get counter from cache
fn increment_counter(key, window_seconds) {
    // Try to get existing counter
    let current = cache_get(key);

    if current == () {
        // First request in this window
        cache_set(key, 1, window_seconds);
        return 1;
    }

    // Increment
    let new_count = current + 1;
    cache_set(key, new_count, window_seconds);
    new_count
}

// Helper: Get remaining limit
fn get_remaining(key, limit) {
    let current = cache_get(key);
    if current == () {
        return limit;
    }
    let remaining = limit - current;
    if remaining < 0 {
        return 0;
    }
    remaining
}

// on_request hook - check rate limits using cache
fn on_request(ctx) {
    let model = ctx.request.model;
    let user_id = ctx.request.user_id;

    // Check global rate limit
    let global_config = RATE_LIMITS["global"];
    let global_key = get_window_key("ratelimit:global", global_config.window_seconds);
    let global_count = increment_counter(global_key, global_config.window_seconds);

    if global_count > global_config.limit {
        log_warn(`Global rate limit exceeded: ${global_count}/${global_config.limit}`);
        ctx.abort = true;
        ctx.abort_reason = "Global rate limit exceeded";
        ctx.abort_code = 429;
        ctx.abort_headers = #{
            "X-RateLimit-Limit": `${global_config.limit}`,
            "X-RateLimit-Remaining": "0",
            "X-RateLimit-Reset": `${global_config.window_seconds}`,
            "Retry-After": `${global_config.window_seconds}`
        };
        return ctx;
    }

    // Check per-user rate limit
    if user_id != () {
        let user_config = RATE_LIMITS["per_user"];
        let user_key = get_window_key(`ratelimit:user:${user_id}`, user_config.window_seconds);
        let user_count = increment_counter(user_key, user_config.window_seconds);

        if user_count > user_config.limit {
            log_warn(`User rate limit exceeded for ${user_id}: ${user_count}/${user_config.limit}`);
            ctx.abort = true;
            ctx.abort_reason = "User rate limit exceeded";
            ctx.abort_code = 429;
            ctx.abort_headers = #{
                "X-RateLimit-Limit": `${user_config.limit}`,
                "X-RateLimit-Remaining": "0",
                "X-RateLimit-Reset": `${user_config.window_seconds}`,
                "Retry-After": `${user_config.window_seconds}`
            };
            return ctx;
        }

        // Store for response headers
        ctx.metadata["user_rate_remaining"] = user_config.limit - user_count;
        ctx.metadata["user_rate_limit"] = user_config.limit;
    }

    // Check per-model rate limit
    let model_limits = RATE_LIMITS["per_model"];
    let model_config = model_limits[model];
    if model_config == () {
        model_config = model_limits["default"];
    }

    let model_key = get_window_key(`ratelimit:model:${model}`, model_config.window_seconds);
    let model_count = increment_counter(model_key, model_config.window_seconds);

    if model_count > model_config.limit {
        log_warn(`Model rate limit exceeded for ${model}: ${model_count}/${model_config.limit}`);
        ctx.abort = true;
        ctx.abort_reason = `Rate limit exceeded for model ${model}`;
        ctx.abort_code = 429;
        ctx.abort_headers = #{
            "X-RateLimit-Limit": `${model_config.limit}`,
            "X-RateLimit-Remaining": "0",
            "X-RateLimit-Reset": `${model_config.window_seconds}`,
            "Retry-After": `${model_config.window_seconds}`
        };
        return ctx;
    }

    ctx.metadata["model_rate_remaining"] = model_config.limit - model_count;
    ctx.metadata["model_rate_limit"] = model_config.limit;

    ctx
}

// on_response hook - add rate limit headers
fn on_response(ctx) {
    // Add rate limit headers to response
    if ctx.metadata["user_rate_remaining"] != () {
        ctx.response.headers["X-RateLimit-Remaining-User"] =
            `${ctx.metadata["user_rate_remaining"]}`;
        ctx.response.headers["X-RateLimit-Limit-User"] =
            `${ctx.metadata["user_rate_limit"]}`;
    }

    if ctx.metadata["model_rate_remaining"] != () {
        ctx.response.headers["X-RateLimit-Remaining-Model"] =
            `${ctx.metadata["model_rate_remaining"]}`;
        ctx.response.headers["X-RateLimit-Limit-Model"] =
            `${ctx.metadata["model_rate_limit"]}`;
    }

    ctx
}

// Example: Check if user is rate limited without incrementing
fn is_rate_limited(user_id) {
    let config = RATE_LIMITS["per_user"];
    let key = get_window_key(`ratelimit:user:${user_id}`, config.window_seconds);

    if !cache_exists(key) {
        return false;
    }

    let current = cache_get(key);
    current >= config.limit
}

// Example: Clear rate limit for a user (admin action)
fn clear_user_rate_limit(user_id) {
    let config = RATE_LIMITS["per_user"];
    let key = get_window_key(`ratelimit:user:${user_id}`, config.window_seconds);
    cache_delete(key);
    log_info(`Cleared rate limit for user ${user_id}`);
}
