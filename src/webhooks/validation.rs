//! Webhook signature validation and security
#![allow(dead_code)]

use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Generate HMAC SHA-256 signature for webhook payload
pub fn generate_signature(payload: &str, secret: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC can take key of any size");

    mac.update(payload.as_bytes());
    let result = mac.finalize();

    format!("sha256={}", hex::encode(result.into_bytes()))
}

/// Verify webhook signature
pub fn verify_signature(payload: &str, secret: &str, signature: &str) -> bool {
    let expected = generate_signature(payload, secret);

    // Use constant-time comparison to prevent timing attacks
    constant_time_eq(expected.as_bytes(), signature.as_bytes())
}

/// Constant-time string comparison to prevent timing attacks
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }

    let mut result = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        result |= x ^ y;
    }

    result == 0
}

/// Validate webhook URL format
pub fn validate_webhook_url(url: &str) -> Result<(), String> {
    // Must be HTTP or HTTPS
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("URL must use HTTP or HTTPS protocol".to_string());
    }

    // Should prefer HTTPS for security
    if url.starts_with("http://")
        && !url.starts_with("http://localhost")
        && !url.starts_with("http://127.0.0.1")
    {
        return Err(
            "HTTP URLs are only allowed for localhost/127.0.0.1 in development".to_string(),
        );
    }

    // Basic URL validation
    match reqwest::Url::parse(url) {
        Ok(parsed_url) => {
            // Check for valid host
            if parsed_url.host().is_none() {
                return Err("URL must have a valid host".to_string());
            }

            // Prevent SSRF to local addresses (except localhost for development)
            if let Some(host) = parsed_url.host_str() {
                if is_private_ip(host) && !is_localhost(host) {
                    return Err("Webhooks to private IP addresses are not allowed".to_string());
                }
            }

            Ok(())
        }
        Err(e) => Err(format!("Invalid URL format: {}", e)),
    }
}

/// Check if host is a private IP address
fn is_private_ip(host: &str) -> bool {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(ipv4) => {
                // Private IPv4 ranges
                ipv4.is_private() ||
                ipv4.is_loopback() ||
                ipv4.is_link_local() ||
                // Additional ranges to block
                ipv4.octets()[0] == 169 && ipv4.octets()[1] == 254 || // Link-local
                ipv4.octets()[0] == 127 // Loopback
            }
            std::net::IpAddr::V6(ipv6) => {
                // Private IPv6 ranges
                ipv6.is_loopback() ||
                ipv6.is_unspecified() ||
                (ipv6.segments()[0] & 0xfe00) == 0xfc00 || // Unique local
                (ipv6.segments()[0] & 0xffc0) == 0xfe80 // Link-local
            }
        }
    } else {
        false
    }
}

/// Check if host is localhost
fn is_localhost(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Rate limiting for webhook deliveries per endpoint
pub struct WebhookRateLimiter {
    // In a production implementation, this would use Redis or similar
    // For now, using in-memory tracking
    attempts: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, (u32, u64)>>>,
    max_attempts: u32,
    window_seconds: u64,
}

impl WebhookRateLimiter {
    pub fn new(max_attempts: u32, window_seconds: u64) -> Self {
        Self {
            attempts: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            max_attempts,
            window_seconds,
        }
    }

    /// Check if webhook delivery is allowed for the given URL
    pub fn is_allowed(&self, url: &str) -> bool {
        let mut attempts = self.attempts.lock().unwrap();
        let now = chrono::Utc::now().timestamp() as u64;

        match attempts.get(url).copied() {
            Some((count, timestamp)) => {
                if now - timestamp > self.window_seconds {
                    // Window expired, reset counter
                    attempts.insert(url.to_string(), (1, now));
                    true
                } else if count >= self.max_attempts {
                    // Rate limit exceeded
                    false
                } else {
                    // Increment counter
                    attempts.insert(url.to_string(), (count + 1, timestamp));
                    true
                }
            }
            None => {
                // First attempt
                attempts.insert(url.to_string(), (1, now));
                true
            }
        }
    }

    /// Clean up expired entries
    pub fn cleanup(&self) {
        let mut attempts = self.attempts.lock().unwrap();
        let now = chrono::Utc::now().timestamp() as u64;

        attempts.retain(|_, (_, timestamp)| now - *timestamp <= self.window_seconds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_signature_generation() {
        let payload = r#"{"test": "data"}"#;
        let secret = "my-secret";

        let signature = generate_signature(payload, secret);
        assert!(signature.starts_with("sha256="));
        assert_eq!(signature.len(), 71); // "sha256=" + 64 hex chars
    }

    #[test]
    fn test_signature_verification() {
        let payload = r#"{"test": "data"}"#;
        let secret = "my-secret";

        let signature = generate_signature(payload, secret);
        assert!(verify_signature(payload, secret, &signature));

        // Wrong secret should fail
        assert!(!verify_signature(payload, "wrong-secret", &signature));

        // Modified payload should fail
        assert!(!verify_signature(
            r#"{"test": "modified"}"#,
            secret,
            &signature
        ));
    }

    #[test]
    fn test_url_validation() {
        // Valid URLs
        assert!(validate_webhook_url("https://example.com/webhook").is_ok());
        assert!(validate_webhook_url("http://localhost:3000/webhook").is_ok());
        assert!(validate_webhook_url("http://127.0.0.1:8080/webhook").is_ok());

        // Invalid URLs
        assert!(validate_webhook_url("ftp://example.com").is_err());
        assert!(validate_webhook_url("not-a-url").is_err());
        assert!(validate_webhook_url("http://192.168.1.1/webhook").is_err()); // Private IP
        assert!(validate_webhook_url("http://10.0.0.1/webhook").is_err()); // Private IP
    }

    #[test]
    fn test_private_ip_detection() {
        // Private IPs
        assert!(is_private_ip("192.168.1.1"));
        assert!(is_private_ip("10.0.0.1"));
        assert!(is_private_ip("172.16.0.1"));
        assert!(is_private_ip("127.0.0.1"));

        // Public IPs
        assert!(!is_private_ip("8.8.8.8"));
        assert!(!is_private_ip("1.1.1.1"));
        assert!(!is_private_ip("example.com"));
    }

    #[test]
    fn test_localhost_detection() {
        assert!(is_localhost("localhost"));
        assert!(is_localhost("127.0.0.1"));
        assert!(is_localhost("::1"));
        assert!(!is_localhost("example.com"));
        assert!(!is_localhost("192.168.1.1"));
    }

    #[test]
    fn test_constant_time_eq() {
        assert!(constant_time_eq(b"hello", b"hello"));
        assert!(!constant_time_eq(b"hello", b"world"));
        assert!(!constant_time_eq(b"hello", b"hello!")); // Different lengths
    }

    #[test]
    fn test_rate_limiter() {
        let limiter = WebhookRateLimiter::new(3, 60); // 3 attempts per 60 seconds
        let url = "https://example.com/webhook";

        // First 3 attempts should be allowed
        assert!(limiter.is_allowed(url));
        assert!(limiter.is_allowed(url));
        assert!(limiter.is_allowed(url));

        // 4th attempt should be blocked
        assert!(!limiter.is_allowed(url));

        // Different URL should be allowed
        assert!(limiter.is_allowed("https://other.com/webhook"));
    }
}
