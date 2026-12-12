//! Plugin execution context and data structures

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

/// Plugin execution context passed to all hooks
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginContext {
    /// Unique request ID
    pub request_id: String,

    /// User ID (if authenticated)
    pub user_id: Option<String>,

    /// API key ID (if using API key auth)
    pub api_key_id: Option<String>,

    /// Request details
    pub request: PluginRequest,

    /// Response details (populated after execution)
    pub response: Option<PluginResponse>,

    /// Routing information
    pub routing: Option<RoutingInfo>,

    /// Cost information
    pub cost: Option<CostInfo>,

    /// Cache information
    pub cache: Option<CacheInfo>,

    /// Budget information
    pub budget: Option<BudgetInfo>,

    /// Custom metadata (for plugin-to-plugin communication)
    #[serde(default)]
    pub metadata: HashMap<String, serde_json::Value>,

    /// Timestamp when request started
    pub started_at: i64,
}

/// Request information available to plugins
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginRequest {
    /// Requested model name
    pub model: String,

    /// Request messages/prompt
    pub messages: serde_json::Value,

    /// Request parameters
    #[serde(default)]
    pub params: HashMap<String, serde_json::Value>,

    /// Whether streaming is enabled
    #[serde(default)]
    pub stream: bool,

    /// HTTP headers
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

/// Response information available to plugins
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginResponse {
    /// Response data
    pub data: serde_json::Value,

    /// Response status code
    pub status_code: u16,

    /// Response headers
    #[serde(default)]
    pub headers: HashMap<String, String>,

    /// Latency in milliseconds
    pub latency_ms: i64,
}

/// Routing information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingInfo {
    /// Selected deployment
    pub deployment: String,

    /// Routing strategy used
    pub strategy: String,

    /// Deployment index
    pub index: usize,

    /// Estimated cost (if applicable)
    pub estimated_cost: Option<f64>,

    /// Reason for selection
    pub reason: String,
}

/// Cost information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostInfo {
    /// Input tokens
    pub input_tokens: u32,

    /// Output tokens
    pub output_tokens: u32,

    /// Total cost
    pub total_cost: f64,

    /// Input cost
    pub input_cost: f64,

    /// Output cost
    pub output_cost: f64,

    /// Provider name
    pub provider: String,
}

/// Cache information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheInfo {
    /// Cache key
    pub key: String,

    /// Whether this was a cache hit
    pub hit: bool,

    /// Cache backend used
    pub backend: String,

    /// TTL in seconds
    pub ttl: u64,
}

/// Budget information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetInfo {
    /// Budget limit
    pub limit: f64,

    /// Current usage
    pub usage: f64,

    /// Remaining budget
    pub remaining: f64,

    /// Budget type (user, team, global, etc.)
    pub budget_type: String,
}

impl PluginContext {
    /// Create a new plugin context for a request
    pub fn new(request: PluginRequest, user_id: Option<Uuid>, api_key_id: Option<Uuid>) -> Self {
        Self {
            request_id: Uuid::new_v4().to_string(),
            user_id: user_id.map(|id| id.to_string()),
            api_key_id: api_key_id.map(|id| id.to_string()),
            request,
            response: None,
            routing: None,
            cost: None,
            cache: None,
            budget: None,
            metadata: HashMap::new(),
            started_at: chrono::Utc::now().timestamp_millis(),
        }
    }

    /// Set metadata value
    pub fn set_metadata(&mut self, key: String, value: serde_json::Value) {
        self.metadata.insert(key, value);
    }

    /// Get metadata value
    pub fn get_metadata(&self, key: &str) -> Option<&serde_json::Value> {
        self.metadata.get(key)
    }

    /// Calculate elapsed time in milliseconds
    pub fn elapsed_ms(&self) -> i64 {
        chrono::Utc::now().timestamp_millis() - self.started_at
    }
}
