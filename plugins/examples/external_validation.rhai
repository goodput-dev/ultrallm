// External Validation Plugin
// Demonstrates the HTTP API for external service calls
//
// Hooks: on_request
// Priority: 100 (runs early to validate before processing)
//
// This plugin validates requests against an external content moderation
// service before allowing them to proceed.

// Configuration - in production, use secrets API for the API key
let VALIDATION_URL = "https://api.contentmod.example.com/v1/validate";
let VALIDATION_ENABLED = true;
let TIMEOUT_MS = 5000;

// Categories to block
let BLOCKED_CATEGORIES = [
    "harmful",
    "illegal",
    "pii_exposed"
];

// on_request hook - validate content with external service
fn on_request(ctx) {
    if !VALIDATION_ENABLED {
        return ctx;
    }

    // Extract user content from messages
    let content_to_check = "";
    for msg in ctx.request.messages {
        if msg.role == "user" {
            content_to_check = content_to_check + " " + msg.content;
        }
    }

    if content_to_check.trim().len() == 0 {
        return ctx;
    }

    // Build request body
    let payload = #{
        "text": content_to_check,
        "check_categories": BLOCKED_CATEGORIES,
        "user_id": ctx.request.user_id
    };

    // Call external validation service using HTTP API
    let response = http_post(
        VALIDATION_URL,
        json_encode(payload),
        #{
            "Content-Type": "application/json",
            "X-Request-ID": ctx.request.request_id
        }
    );

    // Handle HTTP errors
    if response.error != () {
        log_error(`Validation service error: ${response.error}`);
        // Fail open or closed based on policy
        // Uncomment to fail closed (block on error):
        // ctx.abort = true;
        // ctx.abort_reason = "Content validation unavailable";
        // ctx.abort_code = 503;
        return ctx;
    }

    if response.status != 200 {
        log_warn(`Validation service returned status ${response.status}`);
        return ctx;
    }

    // Parse response
    let result = json_decode(response.body);

    if result.flagged == true {
        log_info(`Request flagged by validation: ${result.categories}`);

        // Block the request
        ctx.abort = true;
        ctx.abort_reason = `Content policy violation: ${result.reason}`;
        ctx.abort_code = 400;
        ctx.abort_headers = #{
            "X-Content-Policy": "blocked",
            "X-Violation-Category": result.categories[0]
        };

        return ctx;
    }

    // Store validation result in metadata for logging
    ctx.metadata["validation_passed"] = true;
    ctx.metadata["validation_score"] = result.safety_score;

    ctx
}

// on_complete hook - log validation results
fn on_complete(ctx) {
    if ctx.metadata["validation_passed"] == true {
        log_debug(`Request passed validation with score: ${ctx.metadata["validation_score"]}`);
    }
    ctx
}

// Example: Lookup user info from external service
fn lookup_user_permissions(user_id) {
    let url = `https://api.users.example.com/v1/users/${user_id}/permissions`;

    let response = http_get(url, #{
        "Accept": "application/json"
    });

    if response.status == 200 {
        return json_decode(response.body);
    }

    #{
        "tier": "free",
        "rate_limit": 100,
        "models_allowed": ["gpt-3.5-turbo"]
    }
}
