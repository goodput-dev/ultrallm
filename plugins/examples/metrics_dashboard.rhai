// Metrics Dashboard Plugin
// Demonstrates the Metrics API for custom monitoring
//
// Hooks: on_request, on_response, on_error, on_complete
// Priority: 50 (runs in the middle, after auth and rate limiting)
//
// This plugin collects custom metrics for detailed monitoring
// and business intelligence dashboards.

// Configuration
let TRACK_BY_USER = true;
let TRACK_BY_MODEL = true;
let TRACK_BY_PROVIDER = true;
let LATENCY_BUCKETS = [10, 25, 50, 100, 250, 500, 1000, 2500, 5000];

// on_request hook - track request metrics
fn on_request(ctx) {
    // Increment total requests counter
    metric_increment("requests_total");

    // Track by model
    if TRACK_BY_MODEL {
        let model = ctx.request.model;
        metric_increment_by("requests_by_model", 1, #{
            "model": model
        });
    }

    // Track by user
    if TRACK_BY_USER && ctx.request.user_id != () {
        let user_id = ctx.request.user_id;
        metric_increment_by("requests_by_user", 1, #{
            "user_id": user_id
        });
    }

    // Track by provider (extracted from model name)
    if TRACK_BY_PROVIDER {
        let provider = get_provider_from_model(ctx.request.model);
        metric_increment_by("requests_by_provider", 1, #{
            "provider": provider
        });
    }

    // Track request size (estimated from messages)
    let message_count = ctx.request.messages.len();
    metric_histogram("request_message_count", message_count);

    // Track estimated input tokens
    if ctx.request.estimated_tokens != () {
        metric_histogram("request_estimated_tokens", ctx.request.estimated_tokens);
    }

    // Store start time for latency calculation
    ctx.metadata["request_start_time"] = timestamp();

    ctx
}

// on_response hook - track response metrics
fn on_response(ctx) {
    // Track successful responses
    metric_increment("responses_success");

    // Track response tokens
    if ctx.response.tokens != () {
        let tokens = ctx.response.tokens;

        metric_histogram("response_input_tokens", tokens.prompt);
        metric_histogram("response_output_tokens", tokens.completion);
        metric_histogram("response_total_tokens", tokens.total);

        // Track tokens by model
        if TRACK_BY_MODEL {
            metric_increment_by("tokens_by_model", tokens.total, #{
                "model": ctx.request.model,
                "type": "total"
            });
        }
    }

    // Track response time
    if ctx.response.latency_ms != () {
        metric_histogram("response_latency_ms", ctx.response.latency_ms);

        // Track by model for comparison
        if TRACK_BY_MODEL {
            metric_increment_by("latency_by_model", ctx.response.latency_ms, #{
                "model": ctx.request.model
            });
        }
    }

    // Track cost
    if ctx.response.cost != () {
        metric_increment_by("cost_total", ctx.response.cost, #{});
        metric_histogram("cost_per_request", ctx.response.cost);

        // Track by model
        if TRACK_BY_MODEL {
            metric_increment_by("cost_by_model", ctx.response.cost, #{
                "model": ctx.request.model
            });
        }

        // Track by user
        if TRACK_BY_USER && ctx.request.user_id != () {
            metric_increment_by("cost_by_user", ctx.response.cost, #{
                "user_id": ctx.request.user_id
            });
        }
    }

    // Track streaming vs non-streaming
    if ctx.request.stream == true {
        metric_increment("requests_streaming");
    } else {
        metric_increment("requests_non_streaming");
    }

    ctx
}

// on_error hook - track error metrics
fn on_error(ctx) {
    metric_increment("responses_error");

    // Track by error type
    let error_type = ctx.error.type;
    if error_type == () {
        error_type = "unknown";
    }

    metric_increment_by("errors_by_type", 1, #{
        "type": error_type
    });

    // Track by model
    if TRACK_BY_MODEL {
        metric_increment_by("errors_by_model", 1, #{
            "model": ctx.request.model
        });
    }

    // Track by provider
    if TRACK_BY_PROVIDER {
        let provider = get_provider_from_model(ctx.request.model);
        metric_increment_by("errors_by_provider", 1, #{
            "provider": provider
        });
    }

    // Track error codes
    if ctx.error.status_code != () {
        metric_increment_by("errors_by_status", 1, #{
            "status_code": `${ctx.error.status_code}`
        });
    }

    ctx
}

// on_complete hook - final metrics
fn on_complete(ctx) {
    // Calculate total request duration
    if ctx.metadata["request_start_time"] != () {
        let duration = timestamp() - ctx.metadata["request_start_time"];
        metric_histogram("request_total_duration_ms", duration);
    }

    // Track completion status
    if ctx.response != () && ctx.response.status == "success" {
        metric_increment("requests_completed_success");
    } else {
        metric_increment("requests_completed_failure");
    }

    // Update active requests gauge (decrement)
    // Note: This would need to be incremented in on_request
    // metric_gauge("active_requests", get_active_request_count());

    ctx
}

// Helper: Extract provider from model name
fn get_provider_from_model(model) {
    // Model names often follow pattern: provider/model or have prefixes
    if model.contains("gpt") || model.contains("o1") || model.contains("dall-e") {
        return "openai";
    }
    if model.contains("claude") {
        return "anthropic";
    }
    if model.contains("gemini") || model.contains("palm") {
        return "google";
    }
    if model.contains("llama") || model.contains("mixtral") {
        return "meta";
    }
    if model.contains("mistral") {
        return "mistral";
    }
    if model.contains("cohere") || model.contains("command") {
        return "cohere";
    }
    "other"
}

// Example: Set a gauge for current system state
fn update_system_gauges() {
    // These would typically be called from a scheduled task
    // metric_gauge("active_connections", get_connection_count());
    // metric_gauge("queue_depth", get_queue_depth());
    // metric_gauge("cache_hit_ratio", get_cache_stats().hit_ratio);
}
