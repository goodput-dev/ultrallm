// Secret Routing Plugin
// Demonstrates the Secrets API for secure credential management
//
// Hooks: on_request
// Priority: 95 (runs early, after basic validation)
//
// This plugin routes requests to different backends based on
// configuration stored in secure environment variables.

// Note: All secrets must be prefixed with PLUGIN_ for security
// Example secrets to configure:
//   PLUGIN_PREMIUM_ENDPOINT=https://premium-api.example.com
//   PLUGIN_PREMIUM_API_KEY=sk-premium-xxx
//   PLUGIN_FALLBACK_ENDPOINT=https://fallback-api.example.com
//   PLUGIN_FALLBACK_API_KEY=sk-fallback-xxx
//   PLUGIN_ROUTING_CONFIG={"premium_users": ["user-123", "user-456"]}

// Load routing configuration from secret
fn load_routing_config() {
    let config_json = get_secret("ROUTING_CONFIG");
    if config_json == () {
        return #{
            "premium_users": [],
            "premium_teams": [],
            "fallback_enabled": true
        };
    }
    json_decode(config_json)
}

// Check if user has premium access
fn is_premium_user(user_id, config) {
    if user_id == () {
        return false;
    }

    for premium_id in config["premium_users"] {
        if premium_id == user_id {
            return true;
        }
    }
    false
}

// Get endpoint configuration based on tier
fn get_endpoint_config(tier) {
    if tier == "premium" {
        let endpoint = get_secret("PREMIUM_ENDPOINT");
        let api_key = get_secret("PREMIUM_API_KEY");

        if endpoint != () && api_key != () {
            return #{
                "endpoint": endpoint,
                "api_key": api_key,
                "tier": "premium"
            };
        }
    }

    // Fallback to standard endpoint
    let fallback_endpoint = get_secret("FALLBACK_ENDPOINT");
    let fallback_key = get_secret("FALLBACK_API_KEY");

    if fallback_endpoint != () && fallback_key != () {
        return #{
            "endpoint": fallback_endpoint,
            "api_key": fallback_key,
            "tier": "standard"
        };
    }

    // No custom routing, use default
    ()
}

// on_request hook - route based on user tier
fn on_request(ctx) {
    let config = load_routing_config();
    let user_id = ctx.request.user_id;

    // Determine user tier
    let tier = "standard";
    if is_premium_user(user_id, config) {
        tier = "premium";
    }

    // Get endpoint configuration
    let endpoint_config = get_endpoint_config(tier);

    if endpoint_config != () {
        // Override the target endpoint
        ctx.metadata["original_endpoint"] = ctx.request.endpoint;
        ctx.metadata["routed_tier"] = endpoint_config["tier"];

        // The proxy would use these to route the request
        ctx.routing = #{
            "endpoint": endpoint_config["endpoint"],
            "headers": #{
                "Authorization": `Bearer ${endpoint_config["api_key"]}`
            }
        };

        log_info(`Routed user ${user_id} to ${endpoint_config["tier"]} tier`);
    }

    ctx
}

// Example: Load model-specific API keys
fn get_model_api_key(model) {
    // Model-specific keys for different providers
    // PLUGIN_OPENAI_API_KEY, PLUGIN_ANTHROPIC_API_KEY, etc.

    if model.contains("gpt") || model.contains("o1") {
        return get_secret("OPENAI_API_KEY");
    }

    if model.contains("claude") {
        return get_secret("ANTHROPIC_API_KEY");
    }

    if model.contains("gemini") {
        return get_secret("GOOGLE_API_KEY");
    }

    // Default key
    get_secret("DEFAULT_API_KEY")
}

// Example: Validate webhook signature using secret
fn validate_webhook_signature(payload, signature) {
    let webhook_secret = get_secret("WEBHOOK_SECRET");

    if webhook_secret == () {
        log_warn("Webhook secret not configured");
        return false;
    }

    // In practice, you would compute HMAC-SHA256 of payload
    // with webhook_secret and compare to signature
    // This is a simplified example
    signature.starts_with("sha256=")
}

// Example: Get database connection string
fn get_database_url() {
    let db_url = get_secret("DATABASE_URL");

    if db_url == () {
        log_error("Database URL not configured");
        return ();
    }

    // Mask sensitive parts for logging
    let masked = db_url.replace(/:[^:@]+@/, ":***@");
    log_debug(`Using database: ${masked}`);

    db_url
}

// Example: Multi-region routing based on secret configuration
fn get_region_endpoint(user_region) {
    // PLUGIN_REGION_US_ENDPOINT, PLUGIN_REGION_EU_ENDPOINT, etc.
    let region_key = `REGION_${user_region.to_upper()}_ENDPOINT`;
    let endpoint = get_secret(region_key);

    if endpoint == () {
        // Fall back to default region
        endpoint = get_secret("REGION_DEFAULT_ENDPOINT");
    }

    endpoint
}
