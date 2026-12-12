//! Cache key generation
//!
//! Generates deterministic cache keys based on request parameters.
//! Uses direct value hashing to avoid expensive JSON serialization.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Cache key generator for creating deterministic cache keys
pub struct CacheKeyGenerator {
    prefix: String,
}

impl CacheKeyGenerator {
    /// Create a new cache key generator
    pub fn new() -> Self {
        Self {
            prefix: "ultrallm".to_string(),
        }
    }

    /// Create a new cache key generator with custom prefix
    pub fn with_prefix(prefix: String) -> Self {
        Self { prefix }
    }

    /// Generate a cache key for a chat completion request
    ///
    /// The key is based on:
    /// - Model name
    /// - Messages (conversation history)
    /// - Temperature
    /// - Max tokens
    /// - Top-p
    /// - Other relevant parameters
    pub fn generate_chat_key(
        &self,
        model: &str,
        messages: &Value,
        params: &HashMap<String, Value>,
    ) -> String {
        self.generate_chat_key_with_group(model, messages, params, None)
    }

    /// Generate a cache key for a chat completion request with optional caching group
    ///
    /// When a caching_groups map is provided and the model belongs to a group,
    /// the group name is used instead of the model name in the cache key.
    /// This allows multiple models to share the same cache entries.
    pub fn generate_chat_key_with_group(
        &self,
        model: &str,
        messages: &Value,
        params: &HashMap<String, Value>,
        caching_groups: Option<&HashMap<String, String>>,
    ) -> String {
        let mut hasher = Sha256::new();

        // Use caching group name if model belongs to a group, otherwise use model name
        let effective_model = caching_groups
            .and_then(|groups| groups.get(model))
            .map(String::as_str)
            .unwrap_or(model);

        // Hash model/group name
        hasher.update(b"model:");
        hasher.update(effective_model.as_bytes());
        hasher.update(b"|");

        // Hash messages directly without JSON serialization
        hasher.update(b"messages:");
        hash_json_value(messages, &mut hasher);
        hasher.update(b"|");

        // Add relevant parameters in sorted order for consistency
        let mut sorted_params: Vec<_> = params.iter().collect();
        sorted_params.sort_by_key(|(k, _)| *k);

        for (key, value) in sorted_params {
            // Only include parameters that affect the output
            match key.as_str() {
                "temperature" | "max_tokens" | "top_p" | "frequency_penalty"
                | "presence_penalty" | "stop" | "n" | "seed" => {
                    hasher.update(key.as_bytes());
                    hasher.update(b":");
                    hash_json_value(value, &mut hasher);
                    hasher.update(b"|");
                }
                _ => {}
            }
        }

        let result = hasher.finalize();
        let hash = hex::encode(result);

        format!("{}:chat:{}", self.prefix, hash)
    }

    /// Generate a cache key for embeddings
    pub fn generate_embedding_key(
        &self,
        model: &str,
        input: &Value,
        params: &HashMap<String, Value>,
    ) -> String {
        let mut hasher = Sha256::new();

        hasher.update(b"model:");
        hasher.update(model.as_bytes());
        hasher.update(b"|");

        hasher.update(b"input:");
        hash_json_value(input, &mut hasher);
        hasher.update(b"|");

        // Add relevant parameters
        if let Some(encoding_format) = params.get("encoding_format") {
            hasher.update(b"encoding_format:");
            hash_json_value(encoding_format, &mut hasher);
        }

        let result = hasher.finalize();
        let hash = hex::encode(result);

        format!("{}:embedding:{}", self.prefix, hash)
    }

    /// Generate a cache key for completion requests (non-chat)
    pub fn generate_completion_key(
        &self,
        model: &str,
        prompt: &str,
        params: &HashMap<String, Value>,
    ) -> String {
        let mut hasher = Sha256::new();

        hasher.update(b"model:");
        hasher.update(model.as_bytes());
        hasher.update(b"|");

        hasher.update(b"prompt:");
        hasher.update(prompt.as_bytes());
        hasher.update(b"|");

        // Add relevant parameters in sorted order
        let mut sorted_params: Vec<_> = params.iter().collect();
        sorted_params.sort_by_key(|(k, _)| *k);

        for (key, value) in sorted_params {
            match key.as_str() {
                "temperature" | "max_tokens" | "top_p" | "frequency_penalty"
                | "presence_penalty" | "stop" | "n" => {
                    hasher.update(key.as_bytes());
                    hasher.update(b":");
                    hash_json_value(value, &mut hasher);
                    hasher.update(b"|");
                }
                _ => {}
            }
        }

        let result = hasher.finalize();
        let hash = hex::encode(result);

        format!("{}:completion:{}", self.prefix, hash)
    }

    /// Generate a custom cache key with a specific suffix
    pub fn generate_custom_key(&self, key_type: &str, parts: Vec<String>) -> String {
        let mut hasher = Sha256::new();

        for part in &parts {
            hasher.update(part.as_bytes());
            hasher.update(b"|");
        }

        let result = hasher.finalize();
        let hash = hex::encode(result);

        format!("{}:{}:{}", self.prefix, key_type, hash)
    }
}

/// Hash a JSON value directly without serialization
///
/// This is much more efficient than serializing to JSON string and then hashing.
fn hash_json_value(value: &Value, hasher: &mut Sha256) {
    match value {
        Value::Null => {
            hasher.update(b"n");
        }
        Value::Bool(b) => {
            hasher.update(if *b { b"t" } else { b"f" });
        }
        Value::Number(n) => {
            hasher.update(b"#");
            // Use string representation for consistent hashing
            hasher.update(n.to_string().as_bytes());
        }
        Value::String(s) => {
            hasher.update(b"s");
            hasher.update(s.as_bytes());
        }
        Value::Array(arr) => {
            hasher.update(b"[");
            for item in arr {
                hash_json_value(item, hasher);
                hasher.update(b",");
            }
            hasher.update(b"]");
        }
        Value::Object(obj) => {
            hasher.update(b"{");
            // Sort keys for deterministic ordering
            let mut keys: Vec<_> = obj.keys().collect();
            keys.sort();
            for key in keys {
                hasher.update(key.as_bytes());
                hasher.update(b":");
                if let Some(v) = obj.get(key) {
                    hash_json_value(v, hasher);
                }
                hasher.update(b",");
            }
            hasher.update(b"}");
        }
    }
}

impl Default for CacheKeyGenerator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_generate_chat_key_consistency() {
        let generator = CacheKeyGenerator::new();

        let messages = json!([
            {"role": "user", "content": "Hello, world!"}
        ]);

        let params = HashMap::from([
            ("temperature".to_string(), json!(0.7)),
            ("max_tokens".to_string(), json!(100)),
        ]);

        let key1 = generator.generate_chat_key("gpt-4", &messages, &params);
        let key2 = generator.generate_chat_key("gpt-4", &messages, &params);

        assert_eq!(key1, key2, "Same inputs should generate same key");
    }

    #[test]
    fn test_generate_chat_key_different_models() {
        let generator = CacheKeyGenerator::new();

        let messages = json!([
            {"role": "user", "content": "Hello, world!"}
        ]);

        let params = HashMap::new();

        let key1 = generator.generate_chat_key("gpt-4", &messages, &params);
        let key2 = generator.generate_chat_key("gpt-3.5-turbo", &messages, &params);

        assert_ne!(
            key1, key2,
            "Different models should generate different keys"
        );
    }

    #[test]
    fn test_generate_chat_key_different_messages() {
        let generator = CacheKeyGenerator::new();

        let messages1 = json!([
            {"role": "user", "content": "Hello, world!"}
        ]);

        let messages2 = json!([
            {"role": "user", "content": "Goodbye, world!"}
        ]);

        let params = HashMap::new();

        let key1 = generator.generate_chat_key("gpt-4", &messages1, &params);
        let key2 = generator.generate_chat_key("gpt-4", &messages2, &params);

        assert_ne!(
            key1, key2,
            "Different messages should generate different keys"
        );
    }

    #[test]
    fn test_generate_chat_key_ignores_irrelevant_params() {
        let generator = CacheKeyGenerator::new();

        let messages = json!([
            {"role": "user", "content": "Hello, world!"}
        ]);

        let params1 = HashMap::from([
            ("temperature".to_string(), json!(0.7)),
            ("user".to_string(), json!("user123")), // Should be ignored
        ]);

        let params2 = HashMap::from([
            ("temperature".to_string(), json!(0.7)),
            ("user".to_string(), json!("user456")), // Different user, should be ignored
        ]);

        let key1 = generator.generate_chat_key("gpt-4", &messages, &params1);
        let key2 = generator.generate_chat_key("gpt-4", &messages, &params2);

        assert_eq!(
            key1, key2,
            "Non-output-affecting parameters should not change key"
        );
    }

    #[test]
    fn test_custom_prefix() {
        let generator = CacheKeyGenerator::with_prefix("custom".to_string());

        let messages = json!([
            {"role": "user", "content": "Hello!"}
        ]);

        let params = HashMap::new();

        let key = generator.generate_chat_key("gpt-4", &messages, &params);

        assert!(
            key.starts_with("custom:"),
            "Key should start with custom prefix"
        );
    }

    #[test]
    fn test_hash_json_value_deterministic() {
        // Test that hashing is deterministic for complex structures
        let generator = CacheKeyGenerator::new();

        let messages = json!([
            {"role": "system", "content": "You are a helpful assistant."},
            {"role": "user", "content": "Hello!"},
            {"role": "assistant", "content": "Hi there!"},
            {"role": "user", "content": "How are you?"}
        ]);

        let params = HashMap::from([
            ("temperature".to_string(), json!(0.7)),
            ("max_tokens".to_string(), json!(1000)),
            ("top_p".to_string(), json!(0.9)),
        ]);

        let key1 = generator.generate_chat_key("gpt-4", &messages, &params);
        let key2 = generator.generate_chat_key("gpt-4", &messages, &params);

        assert_eq!(key1, key2);
    }

    #[test]
    fn test_key_format() {
        let generator = CacheKeyGenerator::new();

        let messages = json!([{"role": "user", "content": "test"}]);
        let params = HashMap::new();

        let key = generator.generate_chat_key("gpt-4", &messages, &params);

        // Key should be in format: prefix:type:hash
        assert!(key.starts_with("ultrallm:chat:"));
        // Hash should be 64 characters (SHA-256 hex)
        let parts: Vec<&str> = key.split(':').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[2].len(), 64);
    }

    #[test]
    fn test_caching_groups() {
        let generator = CacheKeyGenerator::new();

        let messages = json!([{"role": "user", "content": "Hello!"}]);
        let params = HashMap::new();

        // Create caching groups: gpt-4 and gpt-4-turbo share the same cache
        let mut caching_groups = HashMap::new();
        caching_groups.insert("gpt-4".to_string(), "gpt4-family".to_string());
        caching_groups.insert("gpt-4-turbo".to_string(), "gpt4-family".to_string());

        // Keys for models in the same group should be identical
        let key1 = generator.generate_chat_key_with_group(
            "gpt-4",
            &messages,
            &params,
            Some(&caching_groups),
        );
        let key2 = generator.generate_chat_key_with_group(
            "gpt-4-turbo",
            &messages,
            &params,
            Some(&caching_groups),
        );

        assert_eq!(
            key1, key2,
            "Models in same caching group should have same key"
        );

        // Key for model not in any group should be different
        let key3 = generator.generate_chat_key_with_group(
            "gpt-3.5-turbo",
            &messages,
            &params,
            Some(&caching_groups),
        );

        assert_ne!(key1, key3, "Model not in group should have different key");

        // Without caching groups, models should have different keys
        let key4 = generator.generate_chat_key("gpt-4", &messages, &params);
        let key5 = generator.generate_chat_key("gpt-4-turbo", &messages, &params);

        assert_ne!(
            key4, key5,
            "Without caching groups, different models have different keys"
        );
    }
}
