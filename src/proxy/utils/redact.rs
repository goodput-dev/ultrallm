//! Sensitive data redaction utilities
//!
//! This module provides functions to redact sensitive fields from JSON data
//! before logging or storing in the database.
//!
//! SECURITY: This is critical for preventing PII, credentials, and other
//! sensitive data from being exposed in logs or request_logs tables.

use lazy_static::lazy_static;
use serde_json::Value;
use std::collections::HashSet;

lazy_static! {
    /// Set of sensitive field names that should be redacted
    /// All comparisons are case-insensitive
    static ref SENSITIVE_KEYS: HashSet<&'static str> = {
        let mut s = HashSet::new();
        // Authentication credentials
        s.insert("password");
        s.insert("passwd");
        s.insert("pwd");
        s.insert("secret");
        s.insert("credential");
        s.insert("credentials");

        // API keys and tokens
        s.insert("api_key");
        s.insert("apikey");
        s.insert("api-key");
        s.insert("token");
        s.insert("access_token");
        s.insert("accesstoken");
        s.insert("refresh_token");
        s.insert("refreshtoken");
        s.insert("bearer");
        s.insert("authorization");
        s.insert("auth");

        // Private keys and certificates
        s.insert("private_key");
        s.insert("privatekey");
        s.insert("private-key");
        s.insert("secret_key");
        s.insert("secretkey");
        s.insert("signing_key");
        s.insert("encryption_key");

        // OAuth/SSO fields
        s.insert("client_secret");
        s.insert("clientsecret");
        s.insert("client-secret");
        s.insert("id_token");
        s.insert("session_token");

        // Personal identifiable information (PII)
        s.insert("ssn");
        s.insert("social_security");
        s.insert("credit_card");
        s.insert("creditcard");
        s.insert("card_number");
        s.insert("cvv");
        s.insert("cvc");

        // Database credentials
        s.insert("database_password");
        s.insert("db_password");
        s.insert("connection_string");
        s
    };
}

/// Redact sensitive fields from a JSON string
///
/// Parses the JSON, recursively redacts sensitive fields, and returns
/// the redacted JSON as a string. If parsing fails, returns the original
/// string unchanged.
///
/// # Example
/// ```
/// use ultrallm::proxy::utils::redact::redact_sensitive_fields;
/// let input = r#"{"user": "test", "password": "secret123"}"#;
/// let output = redact_sensitive_fields(input);
/// assert!(output.contains("[REDACTED]"));
/// ```
pub fn redact_sensitive_fields(json_str: &str) -> String {
    // Handle empty or whitespace-only strings
    if json_str.trim().is_empty() {
        return json_str.to_string();
    }

    match serde_json::from_str::<Value>(json_str) {
        Ok(mut value) => {
            redact_value(&mut value);
            serde_json::to_string(&value).unwrap_or_else(|_| "[REDACTION_ERROR]".to_string())
        }
        Err(_) => {
            // Not valid JSON - return as-is but truncate if very long
            if json_str.len() > 10000 {
                format!("{}...[TRUNCATED]", &json_str[..10000])
            } else {
                json_str.to_string()
            }
        }
    }
}

/// Recursively redact sensitive fields in a JSON Value
fn redact_value(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, val) in map.iter_mut() {
                let key_lower = key.to_lowercase();
                if is_sensitive_key(&key_lower) {
                    *val = Value::String("[REDACTED]".to_string());
                } else {
                    redact_value(val);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                redact_value(item);
            }
        }
        _ => {}
    }
}

/// Check if a key (lowercase) is sensitive
fn is_sensitive_key(key: &str) -> bool {
    // Direct match
    if SENSITIVE_KEYS.contains(key) {
        return true;
    }

    // Check for common patterns
    if key.contains("password")
        || key.contains("secret")
        || key.contains("token")
        || key.contains("api_key")
        || key.contains("apikey")
        || key.contains("credential")
        || key.contains("private")
    {
        return true;
    }

    false
}

/// Redact sensitive fields and optionally truncate large request/response bodies
///
/// # Arguments
/// * `json_str` - The JSON string to redact
/// * `max_length` - Optional maximum length for the output (0 = no limit)
pub fn redact_and_truncate(json_str: &str, max_length: usize) -> String {
    let redacted = redact_sensitive_fields(json_str);

    if max_length > 0 && redacted.len() > max_length {
        format!("{}...[TRUNCATED]", &redacted[..max_length])
    } else {
        redacted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_password() {
        let input = r#"{"username": "test", "password": "secret123"}"#;
        let output = redact_sensitive_fields(input);
        assert!(output.contains("[REDACTED]"));
        assert!(!output.contains("secret123"));
        assert!(output.contains("test"));
    }

    #[test]
    fn test_redact_api_key() {
        let input = r#"{"model": "gpt-4", "api_key": "sk-abc123"}"#;
        let output = redact_sensitive_fields(input);
        assert!(output.contains("[REDACTED]"));
        assert!(!output.contains("sk-abc123"));
        assert!(output.contains("gpt-4"));
    }

    #[test]
    fn test_redact_nested() {
        let input = r#"{"user": {"name": "test", "credentials": {"password": "secret"}}}"#;
        let output = redact_sensitive_fields(input);
        assert!(output.contains("[REDACTED]"));
        assert!(!output.contains("secret"));
    }

    #[test]
    fn test_redact_array() {
        let input = r#"[{"token": "abc"}, {"token": "def"}]"#;
        let output = redact_sensitive_fields(input);
        assert!(output.contains("[REDACTED]"));
        assert!(!output.contains("abc"));
        assert!(!output.contains("def"));
    }

    #[test]
    fn test_non_json_passthrough() {
        let input = "This is not JSON";
        let output = redact_sensitive_fields(input);
        assert_eq!(output, input);
    }

    #[test]
    fn test_empty_string() {
        let input = "";
        let output = redact_sensitive_fields(input);
        assert_eq!(output, "");
    }

    #[test]
    fn test_truncate() {
        let input = r#"{"data": "a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]a]"}"#;
        let output = redact_and_truncate(input, 20);
        assert!(output.len() <= 35); // 20 + ...[TRUNCATED]
        assert!(output.contains("[TRUNCATED]"));
    }

    #[test]
    fn test_case_insensitive() {
        let input = r#"{"PASSWORD": "secret", "Api_Key": "key123"}"#;
        let output = redact_sensitive_fields(input);
        assert!(!output.contains("secret"));
        assert!(!output.contains("key123"));
    }
}
