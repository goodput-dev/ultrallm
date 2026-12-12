//! Disk-based cache backend
//!
//! Provides file-system based caching for LLM responses with TTL support.
//! File layout: {base_dir}/{prefix}/{hash[0:2]}/{hash}.json
//! Metadata stored in separate .meta file for TTL tracking.

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{Cache, CacheStats, CachedResponse};

/// Disk cache metadata for TTL tracking
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheMetadata {
    /// When the entry was created
    created_at: i64,
    /// TTL in seconds
    ttl_seconds: u64,
    /// Size of the cached data in bytes
    size_bytes: u64,
}

impl CacheMetadata {
    fn is_expired(&self) -> bool {
        let now = chrono::Utc::now().timestamp();
        now > self.created_at + self.ttl_seconds as i64
    }
}

/// Atomic statistics counters
struct AtomicStats {
    hits: AtomicU64,
    misses: AtomicU64,
    size: AtomicU64,
}

impl AtomicStats {
    fn new() -> Self {
        Self {
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            size: AtomicU64::new(0),
        }
    }
}

/// Disk-based cache implementation
pub struct DiskCache {
    /// Base directory for cache files
    base_dir: PathBuf,
    /// Optional prefix for cache keys
    prefix: String,
    /// Statistics
    stats: Arc<AtomicStats>,
}

impl DiskCache {
    /// Create a new disk cache
    ///
    /// # Arguments
    /// * `base_dir` - Base directory for cache files
    /// * `prefix` - Optional prefix for organizing cache entries
    pub async fn new(base_dir: impl Into<PathBuf>, prefix: impl Into<String>) -> Result<Self> {
        let base_dir = base_dir.into();
        let prefix = prefix.into();

        // Create base directory if it doesn't exist
        fs::create_dir_all(&base_dir).await?;

        let cache = Self {
            base_dir,
            prefix,
            stats: Arc::new(AtomicStats::new()),
        };

        // Count existing entries on startup
        cache.count_entries().await?;

        Ok(cache)
    }

    /// Generate file path for a cache key
    fn get_file_path(&self, key: &str) -> PathBuf {
        // Use first 2 chars of hash for sharding
        let shard = if key.len() >= 2 { &key[0..2] } else { "00" };

        let mut path = self.base_dir.clone();
        if !self.prefix.is_empty() {
            path.push(&self.prefix);
        }
        path.push(shard);
        path.push(format!("{}.json", key));
        path
    }

    /// Generate metadata file path for a cache key
    fn get_meta_path(&self, key: &str) -> PathBuf {
        let shard = if key.len() >= 2 { &key[0..2] } else { "00" };

        let mut path = self.base_dir.clone();
        if !self.prefix.is_empty() {
            path.push(&self.prefix);
        }
        path.push(shard);
        path.push(format!("{}.meta", key));
        path
    }

    /// Count existing cache entries
    async fn count_entries(&self) -> Result<u64> {
        let mut count = 0u64;

        if let Ok(mut entries) = fs::read_dir(&self.base_dir).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                let path = entry.path();
                if path.is_dir() {
                    if let Ok(mut sub_entries) = fs::read_dir(&path).await {
                        while let Ok(Some(sub_entry)) = sub_entries.next_entry().await {
                            let sub_path = sub_entry.path();
                            if sub_path.extension().is_some_and(|e| e == "json") {
                                count += 1;
                            }
                        }
                    }
                }
            }
        }

        self.stats.size.store(count, Ordering::SeqCst);
        Ok(count)
    }

    /// Read and validate a cache entry
    async fn read_entry(&self, key: &str) -> Result<Option<CachedResponse>> {
        let file_path = self.get_file_path(key);
        let meta_path = self.get_meta_path(key);

        // Check if files exist
        if !file_path.exists() {
            return Ok(None);
        }

        // Read and check metadata
        if meta_path.exists() {
            let meta_content = fs::read_to_string(&meta_path).await?;
            let metadata: CacheMetadata = serde_json::from_str(&meta_content)?;

            if metadata.is_expired() {
                // Clean up expired entry
                let _ = fs::remove_file(&file_path).await;
                let _ = fs::remove_file(&meta_path).await;
                self.stats.size.fetch_sub(1, Ordering::SeqCst);
                return Ok(None);
            }
        }

        // Read cache data
        let mut file = fs::File::open(&file_path).await?;
        let mut content = String::new();
        file.read_to_string(&mut content).await?;

        let cached: CachedResponse = serde_json::from_str(&content)?;
        Ok(Some(cached))
    }

    /// Write a cache entry
    async fn write_entry(&self, key: &str, value: &CachedResponse, ttl: u64) -> Result<()> {
        let file_path = self.get_file_path(key);
        let meta_path = self.get_meta_path(key);

        // Ensure directory exists
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent).await?;
        }

        // Serialize the data
        let content = serde_json::to_string(value)?;
        let size_bytes = content.len() as u64;

        // Write cache data
        let mut file = fs::File::create(&file_path).await?;
        file.write_all(content.as_bytes()).await?;
        file.sync_all().await?;

        // Write metadata
        let metadata = CacheMetadata {
            created_at: chrono::Utc::now().timestamp(),
            ttl_seconds: ttl,
            size_bytes,
        };
        let meta_content = serde_json::to_string(&metadata)?;

        let mut meta_file = fs::File::create(&meta_path).await?;
        meta_file.write_all(meta_content.as_bytes()).await?;
        meta_file.sync_all().await?;

        Ok(())
    }

    /// Start a background cleanup task
    pub fn start_cleanup_task(self: Arc<Self>, interval_secs: u64) {
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(interval_secs));
            loop {
                interval.tick().await;
                if let Err(e) = self.cleanup_expired().await {
                    tracing::warn!("Disk cache cleanup failed: {}", e);
                }
            }
        });
    }

    /// Clean up expired entries
    pub async fn cleanup_expired(&self) -> Result<u64> {
        let mut cleaned = 0u64;

        async fn cleanup_dir(dir: PathBuf, cleaned: &mut u64, stats: &AtomicStats) -> Result<()> {
            if !dir.exists() {
                return Ok(());
            }

            let mut entries = fs::read_dir(&dir).await?;
            while let Ok(Some(entry)) = entries.next_entry().await {
                let path = entry.path();

                if path.is_dir() {
                    Box::pin(cleanup_dir(path, cleaned, stats)).await?;
                } else if path.extension().is_some_and(|e| e == "meta") {
                    // Check if expired
                    if let Ok(content) = fs::read_to_string(&path).await {
                        if let Ok(metadata) = serde_json::from_str::<CacheMetadata>(&content) {
                            if metadata.is_expired() {
                                // Remove both data and meta files
                                let data_path = path.with_extension("json");
                                let _ = fs::remove_file(&data_path).await;
                                let _ = fs::remove_file(&path).await;
                                *cleaned += 1;
                                stats.size.fetch_sub(1, Ordering::SeqCst);
                            }
                        }
                    }
                }
            }
            Ok(())
        }

        cleanup_dir(self.base_dir.clone(), &mut cleaned, &self.stats).await?;

        if cleaned > 0 {
            tracing::info!("Disk cache cleanup: removed {} expired entries", cleaned);
        }

        Ok(cleaned)
    }
}

#[async_trait]
impl Cache for DiskCache {
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        match self.read_entry(key).await {
            Ok(Some(cached)) => {
                self.stats.hits.fetch_add(1, Ordering::SeqCst);
                Ok(Some(Arc::new(cached)))
            }
            Ok(None) => {
                self.stats.misses.fetch_add(1, Ordering::SeqCst);
                Ok(None)
            }
            Err(e) => {
                self.stats.misses.fetch_add(1, Ordering::SeqCst);
                tracing::warn!("Disk cache read error for key {}: {}", key, e);
                Ok(None)
            }
        }
    }

    async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        // Check if this is a new entry
        let is_new = !self.get_file_path(key).exists();

        self.write_entry(key, &value, ttl).await?;

        if is_new {
            self.stats.size.fetch_add(1, Ordering::SeqCst);
        }

        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let file_path = self.get_file_path(key);
        let meta_path = self.get_meta_path(key);

        let existed = file_path.exists();

        let _ = fs::remove_file(&file_path).await;
        let _ = fs::remove_file(&meta_path).await;

        if existed {
            self.stats.size.fetch_sub(1, Ordering::SeqCst);
        }

        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        let file_path = self.get_file_path(key);
        let meta_path = self.get_meta_path(key);

        if !file_path.exists() {
            return Ok(false);
        }

        // Check if expired
        if meta_path.exists() {
            if let Ok(content) = fs::read_to_string(&meta_path).await {
                if let Ok(metadata) = serde_json::from_str::<CacheMetadata>(&content) {
                    if metadata.is_expired() {
                        // Clean up expired entry
                        let _ = fs::remove_file(&file_path).await;
                        let _ = fs::remove_file(&meta_path).await;
                        self.stats.size.fetch_sub(1, Ordering::SeqCst);
                        return Ok(false);
                    }
                }
            }
        }

        Ok(true)
    }

    async fn clear(&self) -> Result<()> {
        // Remove all files in the cache directory
        if self.base_dir.exists() {
            fs::remove_dir_all(&self.base_dir).await?;
            fs::create_dir_all(&self.base_dir).await?;
        }

        self.stats.size.store(0, Ordering::SeqCst);
        self.stats.hits.store(0, Ordering::SeqCst);
        self.stats.misses.store(0, Ordering::SeqCst);

        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        let hits = self.stats.hits.load(Ordering::SeqCst);
        let misses = self.stats.misses.load(Ordering::SeqCst);
        let size = self.stats.size.load(Ordering::SeqCst);

        let total = hits + misses;
        let hit_rate = if total > 0 {
            hits as f64 / total as f64
        } else {
            0.0
        };

        Ok(CacheStats {
            hits,
            misses,
            size,
            hit_rate,
        })
    }
}

/// Disk cache configuration
#[derive(Debug, Clone)]
pub struct DiskCacheConfig {
    /// Base directory for cache files
    pub base_dir: PathBuf,
    /// Optional prefix for organizing cache entries
    pub prefix: String,
    /// Cleanup interval in seconds (0 to disable)
    pub cleanup_interval_secs: u64,
}

impl Default for DiskCacheConfig {
    fn default() -> Self {
        Self {
            base_dir: PathBuf::from("/tmp/ultrallm_cache"),
            prefix: String::new(),
            cleanup_interval_secs: 3600, // 1 hour
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    async fn create_test_cache() -> (DiskCache, TempDir) {
        let temp_dir = TempDir::new().unwrap();
        let cache = DiskCache::new(temp_dir.path(), "test").await.unwrap();
        (cache, temp_dir)
    }

    fn create_test_response() -> CachedResponse {
        CachedResponse {
            response: serde_json::json!({"test": "data"}),
            cached_at: chrono::Utc::now(),
            model: "test-model".to_string(),
            provider: "test-provider".to_string(),
            cost: Some(0.001),
            tokens: None,
        }
    }

    #[tokio::test]
    async fn test_set_and_get() {
        let (cache, _temp_dir) = create_test_cache().await;
        let response = create_test_response();

        cache.set("key1", response.clone(), 3600).await.unwrap();

        let retrieved = cache.get("key1").await.unwrap();
        assert!(retrieved.is_some());
        assert_eq!(retrieved.unwrap().model, "test-model");
    }

    #[tokio::test]
    async fn test_get_nonexistent() {
        let (cache, _temp_dir) = create_test_cache().await;

        let retrieved = cache.get("nonexistent").await.unwrap();
        assert!(retrieved.is_none());
    }

    #[tokio::test]
    async fn test_delete() {
        let (cache, _temp_dir) = create_test_cache().await;
        let response = create_test_response();

        cache.set("key1", response, 3600).await.unwrap();
        assert!(cache.exists("key1").await.unwrap());

        cache.delete("key1").await.unwrap();
        assert!(!cache.exists("key1").await.unwrap());
    }

    #[tokio::test]
    async fn test_stats() {
        let (cache, _temp_dir) = create_test_cache().await;
        let response = create_test_response();

        cache.set("key1", response, 3600).await.unwrap();
        let _ = cache.get("key1").await; // hit
        let _ = cache.get("key2").await; // miss

        let stats = cache.stats().await.unwrap();
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.size, 1);
    }

    #[tokio::test]
    async fn test_clear() {
        let (cache, _temp_dir) = create_test_cache().await;
        let response = create_test_response();

        cache.set("key1", response.clone(), 3600).await.unwrap();
        cache.set("key2", response, 3600).await.unwrap();

        cache.clear().await.unwrap();

        assert!(!cache.exists("key1").await.unwrap());
        assert!(!cache.exists("key2").await.unwrap());
    }
}
