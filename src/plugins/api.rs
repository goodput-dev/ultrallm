//! Plugin API - Functions available to Rhai scripts

use rhai::{Dynamic, Engine};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::runtime::Handle;

/// Register all API functions with the Rhai engine
pub fn register_api(engine: &mut Engine) {
    // Logging functions
    engine.register_fn("log_info", |msg: &str| {
        tracing::info!(target: "plugin", "{}", msg);
    });

    engine.register_fn("log_warn", |msg: &str| {
        tracing::warn!(target: "plugin", "{}", msg);
    });

    engine.register_fn("log_error", |msg: &str| {
        tracing::error!(target: "plugin", "{}", msg);
    });

    engine.register_fn("log_debug", |msg: &str| {
        tracing::debug!(target: "plugin", "{}", msg);
    });

    // Utility functions
    engine.register_fn("now", || chrono::Utc::now().timestamp_millis());

    engine.register_fn("uuid", || uuid::Uuid::new_v4().to_string());

    engine.register_fn("hash", |input: &str| {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(input.as_bytes());
        format!("{:x}", hasher.finalize())
    });

    // JSON operations
    engine.register_fn(
        "json_parse",
        |json_str: &str| -> Result<rhai::Dynamic, Box<rhai::EvalAltResult>> {
            let value: serde_json::Value =
                serde_json::from_str(json_str).map_err(|e| e.to_string())?;
            rhai::serde::to_dynamic(value).map_err(|e| e.to_string().into())
        },
    );

    engine.register_fn(
        "json_stringify",
        |value: rhai::Dynamic| -> Result<String, Box<rhai::EvalAltResult>> {
            let json_value = rhai::serde::from_dynamic::<serde_json::Value>(&value)
                .map_err(|e| e.to_string())?;
            serde_json::to_string(&json_value).map_err(|e| e.to_string().into())
        },
    );

    // String utilities
    engine.register_fn("starts_with", |s: &str, prefix: &str| s.starts_with(prefix));

    engine.register_fn("ends_with", |s: &str, suffix: &str| s.ends_with(suffix));

    engine.register_fn("to_lowercase", |s: &str| s.to_lowercase());

    engine.register_fn("to_uppercase", |s: &str| s.to_uppercase());

    engine.register_fn("trim", |s: &str| s.trim().to_string());

    engine.register_fn("split", |s: &str, sep: &str| -> Vec<String> {
        s.split(sep).map(|s| s.to_string()).collect()
    });

    engine.register_fn("join", |parts: Vec<String>, sep: &str| parts.join(sep));

    // Regex support
    engine.register_fn(
        "regex_match",
        |pattern: &str, text: &str| -> Result<bool, Box<rhai::EvalAltResult>> {
            let re = regex::Regex::new(pattern).map_err(|e| e.to_string())?;
            Ok(re.is_match(text))
        },
    );

    engine.register_fn(
        "regex_replace",
        |pattern: &str,
         text: &str,
         replacement: &str|
         -> Result<String, Box<rhai::EvalAltResult>> {
            let re = regex::Regex::new(pattern).map_err(|e| e.to_string())?;
            Ok(re.replace_all(text, replacement).to_string())
        },
    );

    // Math utilities
    engine.register_fn("min", |a: i64, b: i64| a.min(b));
    engine.register_fn("max", |a: i64, b: i64| a.max(b));
    engine.register_fn("abs", |n: i64| n.abs());
    engine.register_fn("clamp", |value: i64, min: i64, max: i64| {
        value.max(min).min(max)
    });

    // Array utilities
    engine.register_fn("array_unique", |arr: rhai::Array| -> rhai::Array {
        let mut unique = rhai::Array::new();
        let mut seen = std::collections::HashSet::new();
        for item in arr {
            let key = format!("{:?}", item);
            if seen.insert(key) {
                unique.push(item);
            }
        }
        unique
    });

    // Map utilities
    engine.register_fn(
        "map_get",
        |map: rhai::Map, key: &str, default: rhai::Dynamic| -> rhai::Dynamic {
            map.get(key).cloned().unwrap_or(default)
        },
    );

    engine.register_fn("map_has", |map: rhai::Map, key: &str| map.contains_key(key));

    engine.register_fn("map_keys", |map: rhai::Map| -> Vec<String> {
        map.keys().map(|k| k.to_string()).collect()
    });

    engine.register_fn("map_values", |map: rhai::Map| -> rhai::Array {
        map.values().cloned().collect()
    });
}

/// HTTP API result
#[derive(Clone)]
pub struct HttpResult {
    pub status: i64,
    pub body: String,
    pub success: bool,
    pub error: Option<String>,
}

impl HttpResult {
    fn to_dynamic(&self) -> Dynamic {
        let mut map = rhai::Map::new();
        map.insert("status".into(), Dynamic::from(self.status));
        map.insert("body".into(), Dynamic::from(self.body.clone()));
        map.insert("success".into(), Dynamic::from(self.success));
        if let Some(err) = &self.error {
            map.insert("error".into(), Dynamic::from(err.clone()));
        }
        Dynamic::from(map)
    }
}

/// Register HTTP API functions
pub fn register_http_api(engine: &mut Engine, client: Arc<reqwest::Client>) {
    // HTTP GET
    let client_get = client.clone();
    engine.register_fn("http_get", move |url: &str| -> Dynamic {
        let url = url.to_string();
        let client = client_get.clone();

        // Validate URL for security
        if !is_safe_url(&url) {
            return HttpResult {
                status: 0,
                body: String::new(),
                success: false,
                error: Some("URL blocked for security reasons".to_string()),
            }
            .to_dynamic();
        }

        // Execute synchronously in async context
        let result = Handle::current().block_on(async {
            match client
                .get(&url)
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
            {
                Ok(response) => {
                    let status = response.status().as_u16() as i64;
                    let body = response.text().await.unwrap_or_default();
                    HttpResult {
                        status,
                        body,
                        success: (200..300).contains(&(status as u16)),
                        error: None,
                    }
                }
                Err(e) => HttpResult {
                    status: 0,
                    body: String::new(),
                    success: false,
                    error: Some(e.to_string()),
                },
            }
        });

        result.to_dynamic()
    });

    // HTTP POST
    let client_post = client.clone();
    engine.register_fn("http_post", move |url: &str, body: &str| -> Dynamic {
        let url = url.to_string();
        let body = body.to_string();
        let client = client_post.clone();

        if !is_safe_url(&url) {
            return HttpResult {
                status: 0,
                body: String::new(),
                success: false,
                error: Some("URL blocked for security reasons".to_string()),
            }
            .to_dynamic();
        }

        let result = Handle::current().block_on(async {
            match client
                .post(&url)
                .header("Content-Type", "application/json")
                .body(body)
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
            {
                Ok(response) => {
                    let status = response.status().as_u16() as i64;
                    let resp_body = response.text().await.unwrap_or_default();
                    HttpResult {
                        status,
                        body: resp_body,
                        success: (200..300).contains(&(status as u16)),
                        error: None,
                    }
                }
                Err(e) => HttpResult {
                    status: 0,
                    body: String::new(),
                    success: false,
                    error: Some(e.to_string()),
                },
            }
        });

        result.to_dynamic()
    });

    // HTTP PUT
    let client_put = client.clone();
    engine.register_fn("http_put", move |url: &str, body: &str| -> Dynamic {
        let url = url.to_string();
        let body = body.to_string();
        let client = client_put.clone();

        if !is_safe_url(&url) {
            return HttpResult {
                status: 0,
                body: String::new(),
                success: false,
                error: Some("URL blocked for security reasons".to_string()),
            }
            .to_dynamic();
        }

        let result = Handle::current().block_on(async {
            match client
                .put(&url)
                .header("Content-Type", "application/json")
                .body(body)
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
            {
                Ok(response) => {
                    let status = response.status().as_u16() as i64;
                    let resp_body = response.text().await.unwrap_or_default();
                    HttpResult {
                        status,
                        body: resp_body,
                        success: (200..300).contains(&(status as u16)),
                        error: None,
                    }
                }
                Err(e) => HttpResult {
                    status: 0,
                    body: String::new(),
                    success: false,
                    error: Some(e.to_string()),
                },
            }
        });

        result.to_dynamic()
    });

    // HTTP DELETE
    let client_delete = client;
    engine.register_fn("http_delete", move |url: &str| -> Dynamic {
        let url = url.to_string();
        let client = client_delete.clone();

        if !is_safe_url(&url) {
            return HttpResult {
                status: 0,
                body: String::new(),
                success: false,
                error: Some("URL blocked for security reasons".to_string()),
            }
            .to_dynamic();
        }

        let result = Handle::current().block_on(async {
            match client
                .delete(&url)
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
            {
                Ok(response) => {
                    let status = response.status().as_u16() as i64;
                    let body = response.text().await.unwrap_or_default();
                    HttpResult {
                        status,
                        body,
                        success: (200..300).contains(&(status as u16)),
                        error: None,
                    }
                }
                Err(e) => HttpResult {
                    status: 0,
                    body: String::new(),
                    success: false,
                    error: Some(e.to_string()),
                },
            }
        });

        result.to_dynamic()
    });
}

/// Check if URL is safe to access (prevent SSRF)
fn is_safe_url(url: &str) -> bool {
    // Block localhost and internal IPs
    let blocked_hosts = [
        "localhost",
        "127.0.0.1",
        "0.0.0.0",
        "::1",
        "169.254.169.254",          // AWS metadata
        "metadata.google.internal", // GCP metadata
    ];

    if let Ok(parsed) = url::Url::parse(url) {
        if let Some(host) = parsed.host_str() {
            // Check blocked hosts
            for blocked in &blocked_hosts {
                if host == *blocked
                    || host.starts_with("192.168.")
                    || host.starts_with("10.")
                    || host.starts_with("172.")
                {
                    return false;
                }
            }
            // Must be http or https
            return parsed.scheme() == "http" || parsed.scheme() == "https";
        }
    }
    false
}

/// In-memory cache for plugins (plugin-scoped)
pub struct PluginCache {
    data: tokio::sync::RwLock<HashMap<String, (String, std::time::Instant, u64)>>,
}

impl PluginCache {
    pub fn new() -> Self {
        Self {
            data: tokio::sync::RwLock::new(HashMap::new()),
        }
    }
}

impl Default for PluginCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Register Cache API functions
pub fn register_cache_api(engine: &mut Engine, cache: Arc<PluginCache>) {
    // Cache set with TTL
    let cache_set = cache.clone();
    engine.register_fn(
        "cache_set",
        move |key: &str, value: &str, ttl_seconds: i64| -> bool {
            let key = format!("plugin:{}", key); // Prefix for isolation
            let cache = cache_set.clone();

            Handle::current().block_on(async {
                let mut data = cache.data.write().await;
                data.insert(
                    key,
                    (
                        value.to_string(),
                        std::time::Instant::now(),
                        ttl_seconds as u64,
                    ),
                );
                true
            })
        },
    );

    // Cache get
    let cache_get = cache.clone();
    engine.register_fn("cache_get", move |key: &str| -> Dynamic {
        let key = format!("plugin:{}", key);
        let cache = cache_get.clone();

        Handle::current().block_on(async {
            let data = cache.data.read().await;
            if let Some((value, created, ttl)) = data.get(&key) {
                if created.elapsed().as_secs() < *ttl {
                    return Dynamic::from(value.clone());
                }
            }
            Dynamic::UNIT
        })
    });

    // Cache delete
    let cache_delete = cache.clone();
    engine.register_fn("cache_delete", move |key: &str| -> bool {
        let key = format!("plugin:{}", key);
        let cache = cache_delete.clone();

        Handle::current().block_on(async {
            let mut data = cache.data.write().await;
            data.remove(&key).is_some()
        })
    });

    // Cache exists
    let cache_exists = cache;
    engine.register_fn("cache_exists", move |key: &str| -> bool {
        let key = format!("plugin:{}", key);
        let cache = cache_exists.clone();

        Handle::current().block_on(async {
            let data = cache.data.read().await;
            if let Some((_, created, ttl)) = data.get(&key) {
                return created.elapsed().as_secs() < *ttl;
            }
            false
        })
    });
}

/// Metrics collector for plugins
pub struct PluginMetrics {
    counters: tokio::sync::RwLock<HashMap<String, i64>>,
    gauges: tokio::sync::RwLock<HashMap<String, f64>>,
    histograms: tokio::sync::RwLock<HashMap<String, Vec<f64>>>,
}

impl PluginMetrics {
    pub fn new() -> Self {
        Self {
            counters: tokio::sync::RwLock::new(HashMap::new()),
            gauges: tokio::sync::RwLock::new(HashMap::new()),
            histograms: tokio::sync::RwLock::new(HashMap::new()),
        }
    }

    pub async fn get_all(&self) -> serde_json::Value {
        let counters = self.counters.read().await;
        let gauges = self.gauges.read().await;
        let histograms = self.histograms.read().await;

        serde_json::json!({
            "counters": *counters,
            "gauges": *gauges,
            "histograms": *histograms,
        })
    }
}

impl Default for PluginMetrics {
    fn default() -> Self {
        Self::new()
    }
}

/// Register Metrics API functions
pub fn register_metrics_api(engine: &mut Engine, metrics: Arc<PluginMetrics>) {
    // Increment counter
    let metrics_inc = metrics.clone();
    engine.register_fn("metric_increment", move |name: &str| {
        let name = format!("plugin_{}", name); // Prefix for isolation
        let metrics = metrics_inc.clone();

        Handle::current().block_on(async {
            let mut counters = metrics.counters.write().await;
            *counters.entry(name).or_insert(0) += 1;
        });
    });

    // Increment counter with value
    let metrics_inc_val = metrics.clone();
    engine.register_fn("metric_increment_by", move |name: &str, value: i64| {
        let name = format!("plugin_{}", name);
        let metrics = metrics_inc_val.clone();

        Handle::current().block_on(async {
            let mut counters = metrics.counters.write().await;
            *counters.entry(name).or_insert(0) += value;
        });
    });

    // Set gauge
    let metrics_gauge = metrics.clone();
    engine.register_fn("metric_gauge", move |name: &str, value: f64| {
        let name = format!("plugin_{}", name);
        let metrics = metrics_gauge.clone();

        Handle::current().block_on(async {
            let mut gauges = metrics.gauges.write().await;
            gauges.insert(name, value);
        });
    });

    // Record histogram value
    let metrics_hist = metrics;
    engine.register_fn("metric_histogram", move |name: &str, value: f64| {
        let name = format!("plugin_{}", name);
        let metrics = metrics_hist.clone();

        Handle::current().block_on(async {
            let mut histograms = metrics.histograms.write().await;
            histograms.entry(name).or_default().push(value);
        });
    });
}

/// Register Secrets API functions
pub fn register_secrets_api(engine: &mut Engine) {
    // Get environment secret (only PLUGIN_ prefixed for security)
    engine.register_fn("get_secret", |key: &str| -> Dynamic {
        // Only allow access to secrets prefixed with PLUGIN_
        let safe_key = format!("PLUGIN_{}", key.to_uppercase());

        match std::env::var(&safe_key) {
            Ok(value) => Dynamic::from(value),
            Err(_) => Dynamic::UNIT,
        }
    });
}
