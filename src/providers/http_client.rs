//! Shared HTTP client for all LLM providers
//!
//! Provides a single, optimized HTTP client that all providers can share,
//! reducing connection pool overhead and memory usage.
//!
//! With 25+ providers, each creating its own client would result in:
//! - 25+ separate connection pools
//! - Hundreds of idle connections
//! - Increased memory usage and connection churn
//!
//! By sharing a single client, we get:
//! - One connection pool with optimal settings
//! - Connection reuse across providers
//! - Centralized timeout and retry configuration

use reqwest::Client;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::OnceLock;
use std::time::Duration;

/// Default connection pool size per host
const POOL_MAX_IDLE_PER_HOST: usize = 20;

/// Idle connection timeout
const POOL_IDLE_TIMEOUT_SECS: u64 = 90;

/// Connection timeout
const CONNECT_TIMEOUT_SECS: u64 = 10;

/// Default request timeout
const REQUEST_TIMEOUT_SECS: u64 = 120;

/// Static holder for the shared client (default, no IPv4 forcing)
static SHARED_CLIENT: OnceLock<Client> = OnceLock::new();

/// Static holder for the shared IPv4-only client
static SHARED_CLIENT_IPV4: OnceLock<Client> = OnceLock::new();

/// Initialize the shared client
fn create_shared_client() -> Client {
    Client::builder()
        // Connection pool settings
        .pool_max_idle_per_host(POOL_MAX_IDLE_PER_HOST)
        .pool_idle_timeout(Duration::from_secs(POOL_IDLE_TIMEOUT_SECS))
        // Timeout settings
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        // User agent for API identification
        .user_agent("UltraLLM/0.1")
        .build()
        .expect("Failed to create shared HTTP client")
}

/// Initialize the shared IPv4-only client
fn create_shared_client_ipv4() -> Client {
    Client::builder()
        // Connection pool settings
        .pool_max_idle_per_host(POOL_MAX_IDLE_PER_HOST)
        .pool_idle_timeout(Duration::from_secs(POOL_IDLE_TIMEOUT_SECS))
        // Timeout settings
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        // User agent for API identification
        .user_agent("UltraLLM/0.1")
        // Force IPv4 by binding to 0.0.0.0
        .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        .build()
        .expect("Failed to create shared IPv4 HTTP client")
}

/// Get the shared HTTP client
///
/// Returns a reference to the shared client. The client is lazily
/// initialized on first call and reused for all subsequent calls.
#[inline]
pub fn get_client() -> &'static Client {
    SHARED_CLIENT.get_or_init(create_shared_client)
}

/// Get the shared IPv4-only HTTP client
///
/// Returns a reference to the shared IPv4-only client. Use this when
/// the `force_ipv4` configuration option is enabled.
#[inline]
pub fn get_client_ipv4() -> &'static Client {
    SHARED_CLIENT_IPV4.get_or_init(create_shared_client_ipv4)
}

/// Get the appropriate client based on force_ipv4 setting
///
/// If force_ipv4 is true, returns the IPv4-only client.
/// Otherwise returns the default client.
#[inline]
pub fn get_client_with_config(force_ipv4: bool) -> &'static Client {
    if force_ipv4 {
        get_client_ipv4()
    } else {
        get_client()
    }
}

/// Create a client with custom settings for specific use cases
///
/// Use this when you need different timeout settings for specific
/// operations (e.g., very long completions, health checks).
pub fn create_client_with_timeout(timeout_secs: u64) -> Client {
    Client::builder()
        .pool_max_idle_per_host(POOL_MAX_IDLE_PER_HOST)
        .pool_idle_timeout(Duration::from_secs(POOL_IDLE_TIMEOUT_SECS))
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("UltraLLM/0.1")
        .build()
        .expect("Failed to create HTTP client")
}

/// Create a client with custom timeout and optional IPv4 forcing
pub fn create_client_with_options(
    timeout_secs: u64,
    force_ipv4: bool,
    client_ttl: Option<u64>,
) -> Client {
    let pool_idle_timeout = client_ttl.unwrap_or(POOL_IDLE_TIMEOUT_SECS);

    let mut builder = Client::builder()
        .pool_max_idle_per_host(POOL_MAX_IDLE_PER_HOST)
        .pool_idle_timeout(Duration::from_secs(pool_idle_timeout))
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("UltraLLM/0.1");

    if force_ipv4 {
        builder = builder.local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    }

    builder.build().expect("Failed to create HTTP client")
}

/// Create a client optimized for health checks
///
/// Short timeouts since health checks should be fast.
pub fn create_health_check_client() -> Client {
    Client::builder()
        .pool_max_idle_per_host(5)
        .pool_idle_timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .user_agent("UltraLLM/0.1")
        .build()
        .expect("Failed to create health check client")
}

/// Create a health check client with optional IPv4 forcing
pub fn create_health_check_client_with_options(force_ipv4: bool) -> Client {
    let mut builder = Client::builder()
        .pool_max_idle_per_host(5)
        .pool_idle_timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .user_agent("UltraLLM/0.1");

    if force_ipv4 {
        builder = builder.local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    }

    builder
        .build()
        .expect("Failed to create health check client")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_client_returns_same_instance() {
        let client1 = get_client();
        let client2 = get_client();
        // Both should point to the same client
        assert!(std::ptr::eq(client1, client2));
    }

    #[test]
    fn test_get_client_ipv4_returns_same_instance() {
        let client1 = get_client_ipv4();
        let client2 = get_client_ipv4();
        // Both should point to the same client
        assert!(std::ptr::eq(client1, client2));
    }

    #[test]
    fn test_get_client_with_config() {
        // With force_ipv4 = false, should return default client
        let client_default = get_client_with_config(false);
        assert!(std::ptr::eq(client_default, get_client()));

        // With force_ipv4 = true, should return IPv4 client
        let client_ipv4 = get_client_with_config(true);
        assert!(std::ptr::eq(client_ipv4, get_client_ipv4()));
    }

    #[test]
    fn test_create_client_with_timeout() {
        let client = create_client_with_timeout(60);
        // Just verify it creates without panicking
        assert!(client.get("https://example.com").build().is_ok());
    }

    #[test]
    fn test_create_client_with_options() {
        // Test without IPv4 forcing
        let client = create_client_with_options(60, false, None);
        assert!(client.get("https://example.com").build().is_ok());

        // Test with IPv4 forcing
        let client_ipv4 = create_client_with_options(60, true, None);
        assert!(client_ipv4.get("https://example.com").build().is_ok());

        // Test with custom TTL
        let client_ttl = create_client_with_options(60, false, Some(300));
        assert!(client_ttl.get("https://example.com").build().is_ok());
    }

    #[test]
    fn test_create_health_check_client() {
        let client = create_health_check_client();
        assert!(client.get("https://example.com").build().is_ok());
    }

    #[test]
    fn test_create_health_check_client_with_options() {
        // Without IPv4 forcing
        let client = create_health_check_client_with_options(false);
        assert!(client.get("https://example.com").build().is_ok());

        // With IPv4 forcing
        let client_ipv4 = create_health_check_client_with_options(true);
        assert!(client_ipv4.get("https://example.com").build().is_ok());
    }
}
