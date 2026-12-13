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

    /// Generate a cache key for a chat completion request.
    ///
    /// The key covers the model, the full `messages` array and every request parameter
    /// except the few in [`NON_KEY_PARAMS`] that cannot change the answer, so `tools`,
    /// `tool_choice`, `response_format`, `seed`, `user`, provider-specific keys and so on
    /// all separate entries.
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

        hash_params(params, &mut hasher);

        let result = hasher.finalize();
        let hash = hex::encode(result);

        format!("{}:chat:{}", self.prefix, hash)
    }

    /// The bucket a semantic-cache entry lives in: everything that must match exactly
    /// for two chat requests to share an answer, i.e. the model (or caching group), every
    /// parameter, the message structure (roles, tool calls, images, names; message text
    /// blanked), the namespace and the caller partition. Only prompts in the same bucket
    /// are compared by similarity.
    pub fn generate_semantic_scope(
        &self,
        model: &str,
        messages: &Value,
        params: &HashMap<String, Value>,
        caching_groups: Option<&HashMap<String, String>>,
        namespace: Option<&str>,
        partition: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        let effective_model = caching_groups
            .and_then(|groups| groups.get(model))
            .map(String::as_str)
            .unwrap_or(model);
        hasher.update(b"model:");
        hasher.update(effective_model.as_bytes());
        hasher.update(b"|skeleton:");
        hash_json_value(&message_skeleton(messages), &mut hasher);
        hasher.update(b"|");
        hash_params(params, &mut hasher);
        hasher.update(b"ns:");
        hasher.update(namespace.unwrap_or("").as_bytes());
        hasher.update(b"|partition:");
        hasher.update(partition.as_bytes());
        // 32 hex chars: alphanumeric, so it can be used as a RediSearch TAG unescaped.
        hex::encode(&hasher.finalize()[..16])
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

/// Request parameters that cannot change the answer and are left out of cache keys.
/// `stream` / `stream_options` are excluded so streaming and non-streaming requests share
/// entries.
pub const NON_KEY_PARAMS: &[&str] = &[
    "stream",
    "stream_options",
    "metadata",
    "litellm_metadata",
    "cache",
    "tags",
    "episode_id",
    "timeout",
    "request_timeout",
    "stream_timeout",
    "num_retries",
    "max_retries",
    "extra_headers",
];

fn hash_params(params: &HashMap<String, Value>, hasher: &mut Sha256) {
    let mut sorted_params: Vec<_> = params
        .iter()
        .filter(|(k, v)| !NON_KEY_PARAMS.contains(&k.as_str()) && !v.is_null())
        .collect();
    sorted_params.sort_by_key(|(k, _)| *k);
    for (key, value) in sorted_params {
        hasher.update(b"param:");
        hasher.update(key.as_bytes());
        hasher.update(b":");
        hash_json_value(value, hasher);
        hasher.update(b"|");
    }
}

/// Put a key into a namespace and a caller partition: `[namespace:]key:partition`.
pub fn scope_key(key: &str, namespace: Option<&str>, partition: &str) -> String {
    match namespace {
        Some(ns) if !ns.is_empty() => format!("{ns}:{key}:{partition}"),
        _ => format!("{key}:{partition}"),
    }
}

/// The caller partition for exact-cache keys (LiteLLM's `exact_cache_scope`): a digest of
/// the API key with its user, team and organisation (`Key`), or of the team (`Team`, when
/// the caller has one). The master key has its own partition.
pub fn caller_partition(
    user: Option<&crate::proxy::auth::UserContext>,
    scope: super::settings::ExactCacheScope,
) -> String {
    let mut hasher = Sha256::new();
    match user {
        None => hasher.update(b"anonymous"),
        Some(u) => {
            let team = u.team_id.map(|t| t.to_string()).unwrap_or_default();
            if scope == super::settings::ExactCacheScope::Team && !team.is_empty() {
                hasher.update(b"team|");
                hasher.update(team.as_bytes());
            } else if u.api_key_id.is_none() && u.user_id.is_none() {
                // Master key (or another identity without a key or user record).
                hasher.update(if u.is_admin {
                    b"master" as &[u8]
                } else {
                    b"anonymous"
                });
            } else {
                hasher.update(b"key|");
                for part in [
                    u.organization_id.map(|v| v.to_string()),
                    u.team_id.map(|v| v.to_string()),
                    u.api_key_id.map(|v| v.to_string()),
                    u.user_id.map(|v| v.to_string()),
                ] {
                    hasher.update(part.unwrap_or_default().as_bytes());
                    hasher.update(b"|");
                }
            }
        }
    }
    hex::encode(&hasher.finalize()[..12])
}

/// The prompt text a semantic cache embeds: the text of every message, one per line,
/// prefixed with its role.
pub fn prompt_text(messages: &Value) -> String {
    let Some(arr) = messages.as_array() else {
        return messages.as_str().unwrap_or_default().to_string();
    };
    let mut out = String::new();
    for msg in arr {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        let text = match msg.get("content") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(role);
        out.push_str(": ");
        out.push_str(&text);
    }
    out
}

/// `messages` with every text blanked out: roles, names, tool calls, tool results'
/// ids, images and other non-text parts stay.
fn message_skeleton(messages: &Value) -> Value {
    let mut skeleton = messages.clone();
    if let Some(arr) = skeleton.as_array_mut() {
        for msg in arr {
            match msg.get_mut("content") {
                Some(Value::String(s)) => s.clear(),
                Some(Value::Array(parts)) => {
                    for part in parts {
                        if let Some(Value::String(t)) = part.get_mut("text") {
                            t.clear();
                        }
                    }
                }
                _ => {}
            }
        }
    }
    skeleton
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
    fn test_generate_chat_key_includes_tools_and_response_format() {
        let generator = CacheKeyGenerator::new();
        let messages = json!([{"role": "user", "content": "What is the weather?"}]);
        let base = HashMap::from([("temperature".to_string(), json!(0.0))]);
        let mut with_tools = base.clone();
        with_tools.insert(
            "tools".to_string(),
            json!([{"type": "function", "function": {"name": "get_weather"}}]),
        );
        let mut with_choice = with_tools.clone();
        with_choice.insert("tool_choice".to_string(), json!("required"));
        let mut with_format = base.clone();
        with_format.insert(
            "response_format".to_string(),
            json!({"type": "json_object"}),
        );
        let mut with_user = base.clone();
        with_user.insert("user".to_string(), json!("end-user-1"));

        let keys: Vec<String> = [&base, &with_tools, &with_choice, &with_format, &with_user]
            .iter()
            .map(|p| generator.generate_chat_key("gpt-4", &messages, p))
            .collect();
        for i in 0..keys.len() {
            for j in (i + 1)..keys.len() {
                assert_ne!(keys[i], keys[j], "params {i} and {j} must not share a key");
            }
        }
    }

    #[test]
    fn test_generate_chat_key_ignores_stream_and_metadata() {
        let generator = CacheKeyGenerator::new();
        let messages = json!([{"role": "user", "content": "Hello"}]);
        let plain = HashMap::from([("temperature".to_string(), json!(0.7))]);
        let mut streaming = plain.clone();
        streaming.insert("stream".to_string(), json!(true));
        streaming.insert("stream_options".to_string(), json!({"include_usage": true}));
        streaming.insert("metadata".to_string(), json!({"trace": "abc"}));
        assert_eq!(
            generator.generate_chat_key("gpt-4", &messages, &plain),
            generator.generate_chat_key("gpt-4", &messages, &streaming)
        );
    }

    #[test]
    fn test_scope_key_and_partitions() {
        use crate::proxy::auth::UserContext;
        use crate::proxy::cache::settings::ExactCacheScope;
        let key = "ultrallm:chat:abc";
        assert_eq!(scope_key(key, None, "p1"), "ultrallm:chat:abc:p1");
        assert_eq!(scope_key(key, Some("ns"), "p1"), "ns:ultrallm:chat:abc:p1");

        let mut a = UserContext::from_master_key();
        a.is_admin = false;
        a.api_key_id = Some(uuid::Uuid::new_v4());
        a.user_id = Some(uuid::Uuid::new_v4());
        let team = uuid::Uuid::new_v4();
        a.team_id = Some(team);
        let mut b = a.clone();
        b.api_key_id = Some(uuid::Uuid::new_v4());

        let pa = caller_partition(Some(&a), ExactCacheScope::Key);
        let pb = caller_partition(Some(&b), ExactCacheScope::Key);
        assert_ne!(pa, pb, "different keys get different partitions");
        assert_eq!(
            caller_partition(Some(&a), ExactCacheScope::Team),
            caller_partition(Some(&b), ExactCacheScope::Team),
            "team scope shares a partition across the team's keys"
        );
        assert_eq!(pa, caller_partition(Some(&a), ExactCacheScope::Key));
    }

    #[test]
    fn test_semantic_scope_ignores_text_but_not_structure() {
        let generator = CacheKeyGenerator::new();
        let params = HashMap::new();
        let m1 = json!([{"role": "user", "content": "What is the capital of France?"}]);
        let m2 = json!([{"role": "user", "content": "Tell me France's capital"}]);
        let m3 = json!([{"role": "system", "content": "What is the capital of France?"}]);
        let scope = |m: &Value, p: &HashMap<String, Value>, part: &str| {
            generator.generate_semantic_scope("gpt-4", m, p, None, None, part)
        };
        assert_eq!(scope(&m1, &params, "p"), scope(&m2, &params, "p"));
        assert_ne!(scope(&m1, &params, "p"), scope(&m3, &params, "p"));
        assert_ne!(scope(&m1, &params, "p"), scope(&m1, &params, "q"));
        let tools = HashMap::from([("tools".to_string(), json!([{"type": "function"}]))]);
        assert_ne!(scope(&m1, &params, "p"), scope(&m1, &tools, "p"));
        assert_eq!(
            prompt_text(&m1),
            "user: What is the capital of France?".to_string()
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
