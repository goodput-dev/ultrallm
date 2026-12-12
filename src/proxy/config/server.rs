//! Server configuration types.

use serde::{Deserialize, Serialize};

/// Server configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    /// Server host address
    #[serde(default = "default_host")]
    pub host: String,

    /// Server port
    #[serde(default = "default_port")]
    pub port: u16,

    /// Enable CORS
    pub enable_cors: Option<bool>,

    /// CORS allowed origins (if empty and CORS enabled, allows any origin - NOT RECOMMENDED for production)
    /// Example: ["https://example.com", "https://app.example.com"]
    #[serde(default)]
    pub cors_allowed_origins: Vec<String>,

    /// SSL/TLS configuration
    pub ssl: Option<SslConfig>,

    /// Request timeout in seconds
    pub timeout: Option<u64>,

    /// Enable Swagger UI
    pub enable_swagger: Option<bool>,

    /// Enable Redoc
    pub enable_redoc: Option<bool>,

    /// Trusted reverse proxy IP ranges (CIDR notation)
    /// Only trust X-Forwarded-For and X-Real-IP headers from these IPs.
    /// Example: ["127.0.0.1/32", "10.0.0.0/8", "172.16.0.0/12"]
    #[serde(default)]
    pub trusted_proxies: Vec<String>,

    /// Number of trusted proxy hops to account for in X-Forwarded-For
    /// If set to 1, takes the rightmost client IP (behind 1 proxy).
    /// If set to 2, skips last IP and takes second-to-last, etc.
    pub trusted_proxy_hops: Option<usize>,
}

fn default_host() -> String {
    "0.0.0.0".to_string()
}

fn default_port() -> u16 {
    4000
}

/// SSL/TLS configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SslConfig {
    pub cert_file: String,
    pub key_file: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "0.0.0.0".to_string(),
            port: 4000,
            enable_cors: Some(true),
            cors_allowed_origins: vec![],
            ssl: None,
            timeout: Some(300),
            enable_swagger: Some(false),
            enable_redoc: Some(false),
            trusted_proxies: vec![],
            trusted_proxy_hops: Some(1),
        }
    }
}
