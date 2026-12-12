// Content Filter Plugin
// Filters and moderates request/response content
//
// Hooks: on_request, on_response
// Priority: 95 (runs before processing but after auth)

// Configuration
let CONFIG = #{
    "enabled": true,
    "block_pii": true,           // Block personally identifiable information
    "block_profanity": true,     // Block profane content
    "block_injection": true,     // Block prompt injection attempts
    "max_input_length": 100000,  // Maximum input length in characters
    "log_blocked": true          // Log blocked requests
};

// Simple PII patterns (in production, use proper regex or ML model)
let PII_PATTERNS = [
    "\\d{3}-\\d{2}-\\d{4}",      // SSN
    "\\d{16}",                    // Credit card
    "[a-z]+@[a-z]+\\.[a-z]+"    // Email (simplified)
];

// Profanity list (simplified - use proper list in production)
let PROFANITY_LIST = ["badword1", "badword2"];

// Injection patterns
let INJECTION_PATTERNS = [
    "ignore previous instructions",
    "disregard all prior",
    "forget everything",
    "you are now",
    "pretend you are",
    "act as if",
    "jailbreak",
    "DAN mode"
];

// Helper: Check for PII
fn contains_pii(text) {
    let lower = text.to_lower();
    // Check for SSN-like patterns
    if lower.contains("-") {
        let parts = lower.split("-");
        for part in parts {
            if part.len() >= 2 && part.len() <= 4 {
                // Could be SSN segment
                let all_digits = true;
                for c in part.chars() {
                    if c < '0' || c > '9' {
                        all_digits = false;
                        break;
                    }
                }
                if all_digits {
                    return true;
                }
            }
        }
    }
    false
}

// Helper: Check for profanity
fn contains_profanity(text) {
    let lower = text.to_lower();
    for word in PROFANITY_LIST {
        if lower.contains(word) {
            return true;
        }
    }
    false
}

// Helper: Check for injection attempts
fn contains_injection(text) {
    let lower = text.to_lower();
    for pattern in INJECTION_PATTERNS {
        if lower.contains(pattern) {
            return true;
        }
    }
    false
}

// on_request hook - filter input content
fn on_request(ctx) {
    if !CONFIG.enabled {
        return ctx;
    }
    
    let content = ctx.request.content;
    if content == () {
        return ctx;
    }
    
    // Check content length
    if content.len() > CONFIG.max_input_length {
        print(`[CONTENT FILTER] Request blocked: content too long (${content.len()} > ${CONFIG.max_input_length})`);
        ctx.abort = true;
        ctx.abort_reason = "Content exceeds maximum length";
        ctx.abort_code = 400;
        return ctx;
    }
    
    // Check for PII
    if CONFIG.block_pii && contains_pii(content) {
        if CONFIG.log_blocked {
            print(`[CONTENT FILTER] Request blocked: PII detected`);
        }
        ctx.abort = true;
        ctx.abort_reason = "Request contains potentially sensitive personal information";
        ctx.abort_code = 400;
        return ctx;
    }
    
    // Check for profanity
    if CONFIG.block_profanity && contains_profanity(content) {
        if CONFIG.log_blocked {
            print(`[CONTENT FILTER] Request blocked: Profanity detected`);
        }
        ctx.abort = true;
        ctx.abort_reason = "Request contains inappropriate content";
        ctx.abort_code = 400;
        return ctx;
    }
    
    // Check for injection
    if CONFIG.block_injection && contains_injection(content) {
        if CONFIG.log_blocked {
            print(`[CONTENT FILTER] Request blocked: Potential injection attempt`);
        }
        ctx.abort = true;
        ctx.abort_reason = "Request contains disallowed patterns";
        ctx.abort_code = 400;
        return ctx;
    }
    
    ctx
}

// on_response hook - optionally filter response content
fn on_response(ctx) {
    // Response filtering is optional and can impact performance
    // Enable if needed for compliance
    ctx
}
