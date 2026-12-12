//! In-memory cache implementation
//!
//! Provides a high-performance in-memory cache with LRU eviction policy.
//! Uses DashMap for lock-free concurrent access.

use super::{Cache, CacheStats, CachedResponse};
use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use dashmap::DashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// In-memory cache entry
struct CacheEntry {
    value: Arc<CachedResponse>,
    expires_at: chrono::DateTime<chrono::Utc>,
    access_count: AtomicU64,
    last_accessed: std::sync::atomic::AtomicI64,
}

impl CacheEntry {
    fn new(value: CachedResponse, expires_at: chrono::DateTime<chrono::Utc>) -> Self {
        Self {
            value: Arc::new(value),
            expires_at,
            access_count: AtomicU64::new(0),
            last_accessed: std::sync::atomic::AtomicI64::new(Utc::now().timestamp_millis()),
        }
    }

    fn update_access(&self) {
        self.access_count.fetch_add(1, Ordering::Relaxed);
        self.last_accessed
            .store(Utc::now().timestamp_millis(), Ordering::Relaxed);
    }

    fn last_accessed_millis(&self) -> i64 {
        self.last_accessed.load(Ordering::Relaxed)
    }
}

/// High-performance in-memory cache with LRU eviction
///
/// Uses DashMap for lock-free concurrent access, providing
/// significantly better throughput under high load compared
/// to RwLock<HashMap>.
pub struct MemoryCache {
    entries: DashMap<String, CacheEntry>,
    max_size: usize,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl MemoryCache {
    /// Create a new in-memory cache with specified max size
    pub fn new(max_size: usize) -> Self {
        Self {
            entries: DashMap::with_capacity(max_size),
            max_size,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    /// Evict expired entries
    fn evict_expired(&self) {
        let now = Utc::now();
        self.entries.retain(|_, entry| entry.expires_at > now);
    }

    /// Evict least recently used entries if cache is full
    fn evict_lru(&self) {
        if self.entries.len() >= self.max_size {
            // Find the least recently used entry
            let mut lru_key: Option<String> = None;
            let mut lru_time = i64::MAX;

            for entry in self.entries.iter() {
                let last_accessed = entry.value().last_accessed_millis();
                if last_accessed < lru_time {
                    lru_time = last_accessed;
                    lru_key = Some(entry.key().clone());
                }
            }

            if let Some(key) = lru_key {
                self.entries.remove(&key);
            }
        }
    }
}

#[async_trait]
impl Cache for MemoryCache {
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        // Periodically evict expired entries (not on every call for performance)
        // Check roughly 1% of calls
        if rand::random::<u8>() < 3 {
            self.evict_expired();
        }

        let now = Utc::now();

        if let Some(entry) = self.entries.get(key) {
            // Check if expired
            if entry.expires_at <= now {
                drop(entry); // Release the reference before removing
                self.entries.remove(key);
                self.misses.fetch_add(1, Ordering::Relaxed);
                return Ok(None);
            }

            // Update access tracking
            entry.update_access();
            self.hits.fetch_add(1, Ordering::Relaxed);

            // Return Arc clone (cheap, no data copy)
            Ok(Some(entry.value.clone()))
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            Ok(None)
        }
    }

    async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        // Evict LRU if necessary
        self.evict_lru();

        let now = Utc::now();
        let expires_at = now + chrono::Duration::seconds(ttl as i64);

        let entry = CacheEntry::new(value, expires_at);
        self.entries.insert(key.to_string(), entry);

        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<()> {
        self.entries.remove(key);
        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        let now = Utc::now();

        if let Some(entry) = self.entries.get(key) {
            if entry.expires_at > now {
                return Ok(true);
            }
            // Entry is expired, remove it
            drop(entry);
            self.entries.remove(key);
        }

        Ok(false)
    }

    async fn clear(&self) -> Result<()> {
        self.entries.clear();
        self.hits.store(0, Ordering::Relaxed);
        self.misses.store(0, Ordering::Relaxed);
        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        // Evict expired entries first for accurate size
        self.evict_expired();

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
            size: self.entries.len() as u64,
            hit_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[tokio::test]
    async fn test_set_and_get() {
        let cache = MemoryCache::new(100);
        let response = create_test_response();

        cache.set("test-key", response.clone(), 60).await.unwrap();

        let cached = cache.get("test-key").await.unwrap();
        assert!(cached.is_some());
        assert_eq!(cached.unwrap().model, "gpt-4");
    }

    #[tokio::test]
    async fn test_get_nonexistent() {
        let cache = MemoryCache::new(100);

        let cached = cache.get("nonexistent").await.unwrap();
        assert!(cached.is_none());
    }

    #[tokio::test]
    async fn test_delete() {
        let cache = MemoryCache::new(100);
        let response = create_test_response();

        cache.set("test-key", response, 60).await.unwrap();
        assert!(cache.exists("test-key").await.unwrap());

        cache.delete("test-key").await.unwrap();
        assert!(!cache.exists("test-key").await.unwrap());
    }

    #[tokio::test]
    async fn test_expiration() {
        let cache = MemoryCache::new(100);
        let response = create_test_response();

        // Set with 1 second TTL
        cache.set("test-key", response, 1).await.unwrap();
        assert!(cache.exists("test-key").await.unwrap());

        // Wait for expiration
        tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;

        let cached = cache.get("test-key").await.unwrap();
        assert!(cached.is_none());
    }

    #[tokio::test]
    async fn test_lru_eviction() {
        let cache = MemoryCache::new(2);
        let response1 = create_test_response();
        let response2 = create_test_response();
        let response3 = create_test_response();

        // Set key1 first
        cache.set("key1", response1, 60).await.unwrap();
        // Longer delay to ensure clearly different timestamps
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        // Set key2 second (key2 has later timestamp than key1's initial)
        cache.set("key2", response2, 60).await.unwrap();
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        // Access key1 to update its last_accessed to now (making it most recently used)
        let _ = cache.get("key1").await.unwrap();
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        // Now: key1 has most recent timestamp, key2 has older timestamp
        // Adding key3 should evict key2 (the least recently used)
        cache.set("key3", response3, 60).await.unwrap();

        // Verify key1 still exists (it was accessed more recently)
        assert!(
            cache.exists("key1").await.unwrap(),
            "key1 should still exist (most recently accessed)"
        );
        // Verify key2 was evicted (least recently used)
        assert!(
            !cache.exists("key2").await.unwrap(),
            "key2 should be evicted (least recently used)"
        );
        // Verify key3 exists (just added)
        assert!(
            cache.exists("key3").await.unwrap(),
            "key3 should exist (just added)"
        );
    }

    #[tokio::test]
    async fn test_clear() {
        let cache = MemoryCache::new(100);
        let response = create_test_response();

        cache.set("key1", response.clone(), 60).await.unwrap();
        cache.set("key2", response, 60).await.unwrap();

        cache.clear().await.unwrap();

        assert!(!cache.exists("key1").await.unwrap());
        assert!(!cache.exists("key2").await.unwrap());
    }

    #[tokio::test]
    async fn test_stats() {
        let cache = MemoryCache::new(100);
        let response = create_test_response();

        cache.set("key1", response, 60).await.unwrap();

        // One hit
        cache.get("key1").await.unwrap();

        // One miss
        cache.get("key2").await.unwrap();

        let stats = cache.stats().await.unwrap();
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.size, 1);
        assert_eq!(stats.hit_rate, 0.5);
    }

    #[tokio::test]
    async fn test_concurrent_access() {
        use std::sync::Arc;

        let cache = Arc::new(MemoryCache::new(1000));
        let mut handles = vec![];

        // Spawn 10 concurrent tasks
        for i in 0..10 {
            let cache = cache.clone();
            handles.push(tokio::spawn(async move {
                for j in 0..100 {
                    let key = format!("key-{}-{}", i, j);
                    let response = CachedResponse {
                        response: json!({"id": format!("{}-{}", i, j)}),
                        cached_at: Utc::now(),
                        model: "gpt-4".to_string(),
                        provider: "openai".to_string(),
                        cost: Some(0.01),
                        tokens: None,
                    };
                    cache.set(&key, response, 60).await.unwrap();
                    let _ = cache.get(&key).await.unwrap();
                }
            }));
        }

        // Wait for all tasks to complete
        for handle in handles {
            handle.await.unwrap();
        }

        let stats = cache.stats().await.unwrap();
        assert!(stats.size > 0);
        assert!(stats.hits > 0);
    }
}
