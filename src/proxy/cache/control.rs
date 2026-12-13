//! Per-request cache controls.
//!
//! Headers (`Cache-Control: no-cache | no-store | max-age=N`, `x-cache-ttl`,
//! `x-litellm-cache-ttl`) and LiteLLM's request-body `cache` object
//! (<https://docs.litellm.ai/docs/proxy/caching>):
//!
//! ```json
//! {"cache": {"no-cache": true, "no-store": true, "ttl": 600, "s-maxage": 60,
//!            "namespace": "my-app", "use-cache": true}}
//! ```
//!
//! Body controls override header controls.

use serde_json::Value;

/// The cache controls of one request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CacheControl {
    /// Do not read from the cache (the response is still stored).
    pub no_cache: bool,
    /// Do not store the response.
    pub no_store: bool,
    /// TTL for the stored response, in seconds.
    pub ttl: Option<u64>,
    /// Only accept a cached response at most this many seconds old.
    pub s_maxage: Option<u64>,
    /// Namespace for this request's cache key (overrides the configured one).
    pub namespace: Option<String>,
    /// Opt in (`true`) or out (`false`) explicitly; needed with `mode: default_off`.
    pub use_cache: Option<bool>,
}

impl CacheControl {
    /// Controls from the parsed headers (see `parse_cache_control_headers` in the pipeline
    /// context).
    pub fn from_header_parts(no_cache: bool, no_store: bool, ttl: Option<u64>) -> Self {
        Self {
            no_cache,
            no_store,
            ttl,
            ..Default::default()
        }
    }

    /// Apply LiteLLM's request-body `cache` object on top of the header controls.
    /// Unknown keys and wrongly typed values are ignored with a debug log.
    pub fn apply_body(&mut self, cache: &Value) {
        let Some(obj) = cache.as_object() else {
            tracing::debug!("request `cache` is not an object; ignored");
            return;
        };
        for (key, value) in obj {
            match key.as_str() {
                "no-cache" => {
                    if let Some(b) = as_bool(value) {
                        self.no_cache = b;
                    }
                }
                "no-store" => {
                    if let Some(b) = as_bool(value) {
                        self.no_store = b;
                    }
                }
                "ttl" => {
                    if let Some(n) = as_secs(value) {
                        self.ttl = Some(n);
                    }
                }
                "s-maxage" | "s-max-age" => {
                    if let Some(n) = as_secs(value) {
                        self.s_maxage = Some(n);
                    }
                }
                "namespace" => {
                    if let Some(s) = value.as_str().filter(|s| !s.is_empty()) {
                        self.namespace = Some(s.to_string());
                    }
                }
                "use-cache" => {
                    if let Some(b) = as_bool(value) {
                        self.use_cache = Some(b);
                    }
                }
                other => tracing::debug!("unknown request cache control {other:?} ignored"),
            }
        }
    }

    /// Whether this request uses the cache at all, given the configured mode.
    pub fn enabled(&self, default_on: bool) -> bool {
        match self.use_cache {
            Some(explicit) => explicit,
            None => default_on,
        }
    }
}

fn as_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn as_secs(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn body_controls_override_headers() {
        let mut c = CacheControl::from_header_parts(false, true, Some(10));
        c.apply_body(&json!({
            "no-cache": true,
            "no-store": false,
            "ttl": 600,
            "s-maxage": "30",
            "namespace": "app-1",
            "use-cache": true,
            "unknown": 1
        }));
        assert_eq!(
            c,
            CacheControl {
                no_cache: true,
                no_store: false,
                ttl: Some(600),
                s_maxage: Some(30),
                namespace: Some("app-1".into()),
                use_cache: Some(true),
            }
        );
    }

    #[test]
    fn s_max_age_alias_and_mode() {
        let mut c = CacheControl::default();
        c.apply_body(&json!({"s-max-age": 5}));
        assert_eq!(c.s_maxage, Some(5));
        assert!(c.enabled(true));
        assert!(!c.enabled(false));
        c.apply_body(&json!({"use-cache": true}));
        assert!(c.enabled(false));
        c.apply_body(&json!({"use-cache": false}));
        assert!(!c.enabled(true));
    }
}
