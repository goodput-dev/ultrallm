//! Redis cache implementation
//!
//! Provides distributed caching using Redis with connection pooling.

use super::{Cache, CacheStats, CachedResponse};
use anyhow::{Context, Result};
use async_trait::async_trait;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Redis cache implementation with connection pooling
///
/// Note: ConnectionManager is internally thread-safe and handles
/// reconnection automatically. We use a Mutex only for mutable
/// operations on the connection, not for thread-safety of the
/// manager itself.
pub struct RedisCache {
    client: redis::Client,
    // ConnectionManager requires &mut self for operations, so we need Mutex
    // but this is much lighter than RwLock since operations are fast
    conn_manager: Mutex<ConnectionManager>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl RedisCache {
    /// Create a new Redis cache
    pub async fn new(redis_url: &str) -> Result<Self> {
        let client = redis::Client::open(redis_url).context("Failed to create Redis client")?;

        let conn_manager = ConnectionManager::new(client.clone())
            .await
            .context("Failed to create Redis connection manager")?;

        Ok(Self {
            client,
            conn_manager: Mutex::new(conn_manager),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        })
    }

    /// Serialize a cached response to JSON
    fn serialize(value: &CachedResponse) -> Result<String> {
        serde_json::to_string(value).context("Failed to serialize cached response")
    }

    /// Deserialize a cached response from JSON
    fn deserialize(json: &str) -> Result<CachedResponse> {
        serde_json::from_str(json).context("Failed to deserialize cached response")
    }
}

#[async_trait]
impl Cache for RedisCache {
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        let mut conn = self.conn_manager.lock().await;

        match conn.get::<_, Option<String>>(key).await {
            Ok(Some(json)) => {
                self.hits.fetch_add(1, Ordering::Relaxed);
                match Self::deserialize(&json) {
                    Ok(response) => Ok(Some(Arc::new(response))),
                    Err(e) => {
                        tracing::warn!("Failed to deserialize cached response: {}", e);
                        // Delete corrupted cache entry
                        let _ = conn.del::<_, ()>(key).await;
                        self.misses.fetch_add(1, Ordering::Relaxed);
                        Ok(None)
                    }
                }
            }
            Ok(None) => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                Ok(None)
            }
            Err(e) => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                Err(e).context("Failed to get value from Redis")
            }
        }
    }

    async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        let mut conn = self.conn_manager.lock().await;

        let json = Self::serialize(&value)?;

        conn.set_ex::<_, _, ()>(key, json, ttl)
            .await
            .context("Failed to set value in Redis")?;

        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let mut conn = self.conn_manager.lock().await;

        conn.del::<_, ()>(key)
            .await
            .context("Failed to delete key from Redis")?;

        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        let mut conn = self.conn_manager.lock().await;

        let exists: bool = conn
            .exists(key)
            .await
            .context("Failed to check key existence in Redis")?;

        Ok(exists)
    }

    async fn clear(&self) -> Result<()> {
        let mut conn = self.conn_manager.lock().await;

        // Use SCAN to find all cache keys and delete them
        // This is safer than FLUSHDB which would clear the entire database
        let pattern = "ultrallm:*";

        let mut cursor = 0u64;
        loop {
            let (new_cursor, keys): (u64, Vec<String>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(pattern)
                .arg("COUNT")
                .arg(100)
                .query_async(&mut *conn)
                .await
                .context("Failed to scan Redis keys")?;

            if !keys.is_empty() {
                conn.del::<_, ()>(&keys)
                    .await
                    .context("Failed to delete keys from Redis")?;
            }

            cursor = new_cursor;
            if cursor == 0 {
                break;
            }
        }

        // Reset stats
        self.hits.store(0, Ordering::Relaxed);
        self.misses.store(0, Ordering::Relaxed);

        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        let mut conn = self.conn_manager.lock().await;

        // Get cache size by counting keys matching our pattern
        let pattern = "ultrallm:*";
        let mut total_keys = 0u64;
        let mut cursor = 0u64;

        loop {
            let (new_cursor, keys): (u64, Vec<String>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(pattern)
                .arg("COUNT")
                .arg(100)
                .query_async(&mut *conn)
                .await
                .context("Failed to scan Redis keys for stats")?;

            total_keys += keys.len() as u64;

            cursor = new_cursor;
            if cursor == 0 {
                break;
            }
        }

        let hits = self.hits.load(Ordering::Relaxed);
        let misses = self.misses.load(Ordering::Relaxed);
        let total = hits + misses;
        let hit_rate = if total > 0 {
            hits as f64 / total as f64
        } else {
            0.0
        };

        Ok(CacheStats {
            hits,
            misses,
            size: total_keys,
            hit_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use serde_json::json;

    fn create_test_response() -> CachedResponse {
        CachedResponse {
            response: json!({
                "id": "test-123",
                "choices": [{
                    "message": {
                        "content": "Hello, world!"
                    }
                }]
            }),
            cached_at: Utc::now(),
            model: "gpt-4".to_string(),
            provider: "openai".to_string(),
            cost: Some(0.03),
            tokens: None,
        }
    }

    // Note: These tests require a running Redis instance
    // They are disabled by default and should be run with:
    // cargo test --test redis_cache -- --ignored

    #[tokio::test]
    #[ignore]
    async fn test_set_and_get() {
        let cache = RedisCache::new("redis://localhost:6379/15")
            .await
            .expect("Failed to connect to Redis");

        let response = create_test_response();

        cache.set("test-key", response.clone(), 60).await.unwrap();

        let cached = cache.get("test-key").await.unwrap();
        assert!(cached.is_some());
        assert_eq!(cached.unwrap().model, "gpt-4");

        // Cleanup
        cache.delete("test-key").await.unwrap();
    }

    #[tokio::test]
    #[ignore]
    async fn test_get_nonexistent() {
        let cache = RedisCache::new("redis://localhost:6379/15")
            .await
            .expect("Failed to connect to Redis");

        let cached = cache.get("nonexistent-key").await.unwrap();
        assert!(cached.is_none());
    }

    #[tokio::test]
    #[ignore]
    async fn test_delete() {
        let cache = RedisCache::new("redis://localhost:6379/15")
            .await
            .expect("Failed to connect to Redis");

        let response = create_test_response();

        cache.set("test-key-delete", response, 60).await.unwrap();
        assert!(cache.exists("test-key-delete").await.unwrap());

        cache.delete("test-key-delete").await.unwrap();
        assert!(!cache.exists("test-key-delete").await.unwrap());
    }

    #[tokio::test]
    #[ignore]
    async fn test_expiration() {
        let cache = RedisCache::new("redis://localhost:6379/15")
            .await
            .expect("Failed to connect to Redis");

        let response = create_test_response();

        // Set with 1 second TTL
        cache.set("test-key-expire", response, 1).await.unwrap();
        assert!(cache.exists("test-key-expire").await.unwrap());

        // Wait for expiration
        tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;

        let cached = cache.get("test-key-expire").await.unwrap();
        assert!(cached.is_none());
    }

    #[tokio::test]
    #[ignore]
    async fn test_clear() {
        let cache = RedisCache::new("redis://localhost:6379/15")
            .await
            .expect("Failed to connect to Redis");

        let response = create_test_response();

        cache
            .set("ultrallm:test-1", response.clone(), 60)
            .await
            .unwrap();
        cache.set("ultrallm:test-2", response, 60).await.unwrap();

        cache.clear().await.unwrap();

        assert!(!cache.exists("ultrallm:test-1").await.unwrap());
        assert!(!cache.exists("ultrallm:test-2").await.unwrap());
    }

    #[tokio::test]
    #[ignore]
    async fn test_stats() {
        let cache = RedisCache::new("redis://localhost:6379/15")
            .await
            .expect("Failed to connect to Redis");

        let response = create_test_response();

        // Clear before testing
        cache.clear().await.unwrap();

        cache
            .set("ultrallm:stats-test", response, 60)
            .await
            .unwrap();

        // One hit
        cache.get("ultrallm:stats-test").await.unwrap();

        // One miss
        cache.get("ultrallm:nonexistent").await.unwrap();

        let stats = cache.stats().await.unwrap();
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 1);
        assert!(stats.size >= 1); // At least our test key
        assert_eq!(stats.hit_rate, 0.5);

        // Cleanup
        cache.delete("ultrallm:stats-test").await.unwrap();
    }
}
