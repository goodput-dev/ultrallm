// Request Logger Plugin
// Logs detailed information about each request for debugging and analytics
//
// Hooks: on_request, on_response, on_error, on_complete
// Priority: 100 (runs early to capture all data)

// Configuration
let LOG_HEADERS = true;       // Log request headers
let LOG_BODY = false;         // Log request/response bodies (can be large!)
let LOG_TOKENS = true;        // Log token counts
let LOG_COST = true;          // Log cost information
let LOG_LATENCY = true;       // Log latency metrics
let LOG_USER_INFO = true;     // Log user/api_key info

// on_request hook - called when request is received
fn on_request(ctx) {
    let request_id = ctx.request.id;
    let model = ctx.request.model;
    let timestamp = ctx.request.timestamp;

    print(`[REQUEST] ${request_id}`);
    print(`  Model: ${model}`);
    print(`  Timestamp: ${timestamp}`);

    if LOG_USER_INFO {
        if ctx.request.user_id != () {
            print(`  User ID: ${ctx.request.user_id}`);
        }
        if ctx.request.api_key_id != () {
            print(`  API Key: ${ctx.request.api_key_id}`);
        }
    }

    // Store start time in metadata for latency calculation
    ctx.metadata["request_start"] = timestamp;

    // Continue processing (don't modify anything)
    ctx
}

// on_response hook - called after successful response
fn on_response(ctx) {
    let request_id = ctx.request.id;

    print(`[RESPONSE] ${request_id}`);
    print(`  Status: SUCCESS`);

    if LOG_TOKENS && ctx.response.tokens != () {
        print(`  Tokens:`);
        print(`    Input: ${ctx.response.tokens.input}`);
        print(`    Output: ${ctx.response.tokens.output}`);
    }

    if LOG_COST && ctx.cost.total != () {
        print(`  Cost: $${ctx.cost.total}`);
    }

    if LOG_LATENCY && ctx.response.latency_ms != () {
        print(`  Latency: ${ctx.response.latency_ms}ms`);
    }

    ctx
}

// on_error hook - called when an error occurs
fn on_error(ctx) {
    let request_id = ctx.request.id;

    print(`[ERROR] ${request_id}`);
    print(`  Error Code: ${ctx.error.code}`);
    print(`  Error Message: ${ctx.error.message}`);

    ctx
}

// on_complete hook - called after request completes (success or error)
fn on_complete(ctx) {
    let request_id = ctx.request.id;
    let status = if ctx.error.code == () { "SUCCESS" } else { "FAILED" };

    print(`[COMPLETE] ${request_id} - ${status}`);
    print(`----------------------------------------`);

    ctx
}
