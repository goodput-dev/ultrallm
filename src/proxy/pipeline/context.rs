//! Request context for pipeline processing
//!
//! Contains all state that flows through the pipeline stages.

use axum::http::HeaderMap;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

#[cfg(feature = "plugins")]
use crate::plugins::PluginContext;
use crate::providers::ProviderTrait;
use crate::proxy::auth::UserContext;
use crate::proxy::callbacks::{CallbackContext, CallbackRequestData};

/// Request context that flows through the pipeline
pub struct RequestContext {
    // === Request Identification ===
    /// Unique request ID
    pub request_id: Uuid,
    /// Request start time for latency tracking
    pub start_time: Instant,

    // === Request Data ===
    /// Model name from request
    pub model_name: String,
    /// Messages from the chat request
    pub messages: Value,
    /// Request parameters (temperature, max_tokens, etc.)
    pub params: HashMap<String, Value>,
    /// Whether this is a streaming request
    pub is_streaming: bool,
    /// Original request headers
    pub headers: HeaderMap,

    // === Authentication ===
    /// Authenticated user context (set by AuthStage)
    pub user_context: Option<UserContext>,

    // === Token Estimation ===
    /// Estimated input tokens (for budget checks)
    pub estimated_input_tokens: u32,
    /// Estimated output tokens (from max_tokens or default)
    pub estimated_output_tokens: u32,
    /// Estimated cost (for budget checks)
    pub estimated_cost: f64,

    // === Execution Results ===
    /// Selected provider after routing
    pub provider: Option<Arc<dyn ProviderTrait>>,
    /// Provider name
    pub provider_name: Option<String>,
    /// Deployment ID for health tracking
    pub deployment_id: Option<String>,
    /// Response from provider
    pub response: Option<Value>,
    /// Actual input tokens from response
    pub actual_input_tokens: Option<i32>,
    /// Actual output tokens from response
    pub actual_output_tokens: Option<i32>,
    /// Calculated cost
    pub cost: Option<f64>,
    /// Error message if request failed
    pub error: Option<String>,
    /// HTTP status code for response
    pub status_code: u16,

    // === Caching ===
    /// Cache key for this request
    pub cache_key: Option<String>,
    /// Whether response came from cache
    pub cache_hit: bool,
    /// Per-request cache controls (headers, then the body's `cache` object)
    pub cache_control: crate::proxy::cache::CacheControl,
    /// Result of the cache lookup, used to store the response afterwards
    pub cache_lookup: Option<crate::proxy::cache::CacheLookup>,

    // === Callbacks ===
    /// Callback context for observability
    pub callback_context: Option<CallbackContext>,
    /// Callback request data
    pub callback_request_data: Option<CallbackRequestData>,

    // === Plugins ===
    /// Plugin context for hook execution
    #[cfg(feature = "plugins")]
    pub plugin_context: Option<PluginContext>,

    // === Guardrails ===
    /// Guardrail names the request asked for (`guardrails` / `metadata.guardrails`).
    pub requested_guardrails: Vec<String>,
    /// `during_call` guardrails running alongside the provider call.
    pub during_call_guardrails:
        Option<tokio::task::JoinHandle<Result<(), crate::proxy::guardrails::GuardrailBlocked>>>,

    // === Metadata ===
    /// Timestamp when request was received
    pub created_at: DateTime<Utc>,

    /// The public endpoint the client called, recorded in the request log
    /// (`/v1/chat/completions`, `/v1/responses`, `/v1/messages`).
    pub endpoint: &'static str,

    // === Routing ===
    /// Per-request routing inputs (request tags, ...), passed to the router.
    pub route_options: crate::proxy::router::RouteOptions,
    /// Request `metadata` (for auto-router conditions).
    pub metadata: HashMap<String, Value>,
    /// The auto-router's decision, when the request named a router alias.
    pub route_match: Option<crate::proxy::router::RouteMatch>,
}

impl RequestContext {
    /// Create a new request context from a chat completion request
    pub fn new(
        model_name: String,
        messages: Value,
        params: HashMap<String, Value>,
        is_streaming: bool,
        headers: HeaderMap,
    ) -> Self {
        let request_id = Uuid::new_v4();
        let start_time = Instant::now();

        // Estimate tokens
        let estimated_input_tokens = estimate_tokens(&messages);
        let requested_max = crate::proxy::cost::model_map::requested_max_output_tokens(&params);
        let max_tokens = requested_max
            .unwrap_or(crate::proxy::cost::model_map::DEFAULT_ESTIMATED_OUTPUT_TOKENS as u64)
            .min(u32::MAX as u64) as u32;

        // Cost estimate from the model cost map, treating `model_name` as the model.
        // Route handlers replace it with the estimate for the model group's deployments
        // (`CostService::estimate_request_cost`) once the config is at hand.
        let estimated_cost = crate::proxy::cost::model_map::estimate_request_cost(
            &model_name,
            estimated_input_tokens as u64,
            requested_max,
            &Default::default(),
        );

        // Parse cache control directives from headers
        let (no_cache, no_store, custom_ttl) = parse_cache_control_headers(&headers);

        Self {
            request_id,
            start_time,
            model_name,
            messages,
            params,
            is_streaming,
            headers,
            user_context: None,
            estimated_input_tokens,
            estimated_output_tokens: max_tokens,
            estimated_cost,
            provider: None,
            provider_name: None,
            deployment_id: None,
            response: None,
            actual_input_tokens: None,
            actual_output_tokens: None,
            cost: None,
            error: None,
            status_code: 200,
            cache_key: None,
            cache_hit: false,
            cache_control: crate::proxy::cache::CacheControl::from_header_parts(
                no_cache, no_store, custom_ttl,
            ),
            cache_lookup: None,
            callback_context: None,
            callback_request_data: None,
            #[cfg(feature = "plugins")]
            plugin_context: None,
            requested_guardrails: Vec::new(),
            during_call_guardrails: None,
            created_at: Utc::now(),
            endpoint: "/v1/chat/completions",
            route_options: Default::default(),
            metadata: HashMap::new(),
            route_match: None,
        }
    }

    /// Get latency in milliseconds
    pub fn latency_ms(&self) -> i32 {
        self.start_time.elapsed().as_millis() as i32
    }

    /// Check if the request succeeded
    pub fn is_success(&self) -> bool {
        self.error.is_none() && self.response.is_some()
    }

    /// Get total tokens used
    pub fn total_tokens(&self) -> Option<i32> {
        match (self.actual_input_tokens, self.actual_output_tokens) {
            (Some(input), Some(output)) => Some(input + output),
            _ => None,
        }
    }

    /// Extract input text from messages for guardrail checking
    pub fn input_text(&self) -> String {
        extract_text_from_messages(&self.messages)
    }

    /// Extract output text from response for guardrail checking
    pub fn output_text(&self) -> String {
        self.response
            .as_ref()
            .map(extract_text_from_response)
            .unwrap_or_default()
    }
}

/// Parse cache control directives from request headers
///
/// Supports:
/// - `Cache-Control: no-cache` - Skip cache read (force fresh response)
/// - `Cache-Control: no-store` - Skip cache write (don't cache response)
/// - `x-cache-ttl` or `x-litellm-cache-ttl` - Custom TTL in seconds
///
/// Returns (no_cache, no_store, custom_ttl)
pub(crate) fn parse_cache_control_headers(headers: &HeaderMap) -> (bool, bool, Option<u64>) {
    let mut no_cache = false;
    let mut no_store = false;
    let mut custom_ttl: Option<u64> = None;

    // Parse Cache-Control header
    if let Some(cache_control) = headers.get("cache-control") {
        if let Ok(value) = cache_control.to_str() {
            let value_lower = value.to_lowercase();
            no_cache = value_lower.contains("no-cache");
            no_store = value_lower.contains("no-store");

            // Parse max-age directive as TTL
            for directive in value_lower.split(',') {
                let directive = directive.trim();
                if let Some(max_age) = directive.strip_prefix("max-age=") {
                    if let Ok(ttl) = max_age.parse::<u64>() {
                        custom_ttl = Some(ttl);
                    }
                }
            }
        }
    }

    // Check for custom TTL headers (LiteLLM compatible)
    // Priority: x-cache-ttl > x-litellm-cache-ttl
    if custom_ttl.is_none() {
        custom_ttl = headers
            .get("x-cache-ttl")
            .or_else(|| headers.get("x-litellm-cache-ttl"))
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
    }

    (no_cache, no_store, custom_ttl)
}

/// Estimate tokens from messages (rough estimate: 1 token ≈ 4 characters)
///
/// Uses direct JSON value traversal instead of serialization for efficiency.
fn estimate_tokens(messages: &Value) -> u32 {
    count_value_chars(messages) / 4
}

/// Count approximate character length of a JSON value without serialization
fn count_value_chars(value: &Value) -> u32 {
    match value {
        Value::Null => 4,
        Value::Bool(b) => {
            if *b {
                4
            } else {
                5
            }
        }
        Value::Number(n) => n.to_string().len() as u32,
        Value::String(s) => s.len() as u32,
        Value::Array(arr) => arr.iter().map(count_value_chars).sum::<u32>() + arr.len() as u32 * 2, // Account for [] and ,
        Value::Object(obj) => {
            obj.iter()
                .map(|(k, v)| k.len() as u32 + count_value_chars(v) + 4) // key + value + "": + comma
                .sum::<u32>()
                + 2 // {}
        }
    }
}

/// Extract text content from messages
fn extract_text_from_messages(messages: &Value) -> String {
    if let Some(arr) = messages.as_array() {
        arr.iter()
            .filter_map(|msg| msg.get("content").and_then(|c| c.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        serde_json::to_string(messages).unwrap_or_default()
    }
}

/// Extract text content from response
fn extract_text_from_response(response: &Value) -> String {
    response
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|msg| msg.get("content"))
        .and_then(|content| content.as_str())
        .unwrap_or("")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_estimate_tokens() {
        let messages = serde_json::json!([
            {"role": "user", "content": "Hello, how are you?"}
        ]);
        let tokens = estimate_tokens(&messages);
        assert!(tokens > 0);
    }

    #[test]
    fn test_extract_text_from_messages() {
        let messages = serde_json::json!([
            {"role": "system", "content": "You are helpful."},
            {"role": "user", "content": "Hello!"}
        ]);
        let text = extract_text_from_messages(&messages);
        assert!(text.contains("You are helpful."));
        assert!(text.contains("Hello!"));
    }

    #[test]
    fn test_extract_text_from_response() {
        let response = serde_json::json!({
            "choices": [{
                "message": {
                    "content": "Hello! How can I help you?"
                }
            }]
        });
        let text = extract_text_from_response(&response);
        assert_eq!(text, "Hello! How can I help you?");
    }

    #[test]
    fn test_parse_cache_control_no_cache() {
        let mut headers = HeaderMap::new();
        headers.insert("cache-control", "no-cache".parse().unwrap());
        let (no_cache, no_store, ttl) = parse_cache_control_headers(&headers);
        assert!(no_cache);
        assert!(!no_store);
        assert!(ttl.is_none());
    }

    #[test]
    fn test_parse_cache_control_no_store() {
        let mut headers = HeaderMap::new();
        headers.insert("cache-control", "no-store".parse().unwrap());
        let (no_cache, no_store, ttl) = parse_cache_control_headers(&headers);
        assert!(!no_cache);
        assert!(no_store);
        assert!(ttl.is_none());
    }

    #[test]
    fn test_parse_cache_control_both() {
        let mut headers = HeaderMap::new();
        headers.insert("cache-control", "no-cache, no-store".parse().unwrap());
        let (no_cache, no_store, ttl) = parse_cache_control_headers(&headers);
        assert!(no_cache);
        assert!(no_store);
        assert!(ttl.is_none());
    }

    #[test]
    fn test_parse_cache_control_max_age() {
        let mut headers = HeaderMap::new();
        headers.insert("cache-control", "max-age=600".parse().unwrap());
        let (no_cache, no_store, ttl) = parse_cache_control_headers(&headers);
        assert!(!no_cache);
        assert!(!no_store);
        assert_eq!(ttl, Some(600));
    }

    #[test]
    fn test_parse_x_cache_ttl_header() {
        let mut headers = HeaderMap::new();
        headers.insert("x-cache-ttl", "120".parse().unwrap());
        let (no_cache, no_store, ttl) = parse_cache_control_headers(&headers);
        assert!(!no_cache);
        assert!(!no_store);
        assert_eq!(ttl, Some(120));
    }

    #[test]
    fn test_parse_x_litellm_cache_ttl_header() {
        let mut headers = HeaderMap::new();
        headers.insert("x-litellm-cache-ttl", "180".parse().unwrap());
        let (no_cache, no_store, ttl) = parse_cache_control_headers(&headers);
        assert!(!no_cache);
        assert!(!no_store);
        assert_eq!(ttl, Some(180));
    }

    #[test]
    fn test_x_cache_ttl_takes_precedence() {
        let mut headers = HeaderMap::new();
        headers.insert("x-cache-ttl", "100".parse().unwrap());
        headers.insert("x-litellm-cache-ttl", "200".parse().unwrap());
        let (_, _, ttl) = parse_cache_control_headers(&headers);
        assert_eq!(ttl, Some(100));
    }

    #[test]
    fn test_max_age_takes_precedence_over_x_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("cache-control", "max-age=300".parse().unwrap());
        headers.insert("x-cache-ttl", "100".parse().unwrap());
        let (_, _, ttl) = parse_cache_control_headers(&headers);
        assert_eq!(ttl, Some(300));
    }
}
