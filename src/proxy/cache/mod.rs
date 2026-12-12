//! Caching layer for LLM responses
//!
//! Provides response caching to reduce costs and improve latency for repeated requests.
//! Supports multiple backends: Redis, in-memory, and database caching.
#![allow(dead_code)]

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub mod disk;
pub mod key;
pub mod memory;
pub mod s3;
pub mod semantic;

#[cfg(feature = "local-embeddings")]
pub mod local_embedding;
#[cfg(feature = "cache-qdrant")]
pub mod qdrant;
#[cfg(feature = "cache-redis")]
pub mod redis;
#[cfg(feature = "cache-redis")]
pub mod redis_semantic;

pub use disk::{DiskCache, DiskCacheConfig};
pub use key::CacheKeyGenerator;
pub use memory::MemoryCache;
pub use s3::{S3Cache, S3CacheConfig};

#[cfg(feature = "cache-qdrant")]
pub use qdrant::{
    QdrantCache, QdrantCacheConfig, QdrantDistanceMetric, QdrantSemanticCache,
    QdrantSemanticCacheStats,
};
#[cfg(feature = "cache-redis")]
pub use redis::RedisCache;

#[allow(unused_imports)]
pub use semantic::{
    cosine_similarity, CohereEmbeddingProvider, Embedding, EmbeddingProvider,
    EmbeddingProviderFactory, OllamaEmbeddingProvider, OpenAIEmbeddingProvider, SemanticCache,
    SemanticCacheConfig, SemanticCacheEntry, SemanticCacheStatsReport, SimpleEmbeddingProvider,
    VoyageEmbeddingProvider,
};

#[cfg(feature = "cache-redis")]
#[allow(unused_imports)]
pub use redis_semantic::{
    DistanceMetric, RedisSemanticCache, RedisSemanticCacheConfig, VectorIndexAlgorithm,
};

#[cfg(feature = "local-embeddings")]
#[allow(unused_imports)]
pub use local_embedding::{
    HybridEmbeddingProvider, HybridStrategy, LocalEmbeddingConfig, LocalEmbeddingProvider,
    LocalModelInfo, ModelCache, ModelRegistry, PoolingStrategy,
};

/// Cached response data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedResponse {
    /// The actual response JSON
    pub response: serde_json::Value,

    /// When the response was cached
    pub cached_at: chrono::DateTime<chrono::Utc>,

    /// Model used for the request
    pub model: String,

    /// Provider used
    pub provider: String,

    /// Cost of the original request
    pub cost: Option<f64>,

    /// Token usage
    pub tokens: Option<TokenUsage>,
}

/// Token usage information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub total_tokens: u32,
}

/// Cache trait for different backends
#[async_trait]
pub trait Cache: Send + Sync {
    /// Get a cached response by key
    /// Returns Arc<CachedResponse> to avoid cloning large response data
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>>;

    /// Set a cached response with TTL in seconds
    async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()>;

    /// Delete a cached response
    async fn delete(&self, key: &str) -> Result<()>;

    /// Check if a key exists in cache
    async fn exists(&self, key: &str) -> Result<bool>;

    /// Clear all cached responses (use with caution)
    async fn clear(&self) -> Result<()>;

    /// Get cache statistics
    async fn stats(&self) -> Result<CacheStats>;
}

/// Cache statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub size: u64,
    pub hit_rate: f64,
}

/// Cache configuration
#[derive(Debug, Clone)]
pub struct CacheConfig {
    pub backend: CacheBackend,
    pub default_ttl: u64,
    pub max_size: Option<usize>,
    pub redis_url: Option<String>,
    pub disk_config: Option<DiskCacheConfig>,
    pub s3_config: Option<S3CacheConfig>,
    pub qdrant_config: Option<QdrantCacheConfig>,
}

/// Cache backend type
#[derive(Debug, Clone)]
pub enum CacheBackend {
    Redis,
    Memory,
    Disk,
    S3,
    Qdrant,
    Disabled,
}

/// Cache manager for handling different backends
pub struct CacheManager {
    cache: Arc<dyn Cache>,
    key_generator: CacheKeyGenerator,
}

impl CacheManager {
    /// Create a new cache manager
    pub async fn new(config: CacheConfig) -> Result<Self> {
        let cache: Arc<dyn Cache> = match config.backend {
            CacheBackend::Redis => {
                let redis_url = config
                    .redis_url
                    .ok_or_else(|| anyhow::anyhow!("Redis URL required for Redis backend"))?;
                Arc::new(RedisCache::new(&redis_url).await?)
            }
            CacheBackend::Memory => Arc::new(MemoryCache::new(config.max_size.unwrap_or(1000))),
            CacheBackend::Disk => {
                let disk_config = config.disk_config.unwrap_or_default();
                let disk_cache = DiskCache::new(&disk_config.base_dir, &disk_config.prefix).await?;
                if disk_config.cleanup_interval_secs > 0 {
                    let cache = Arc::new(disk_cache);
                    cache
                        .clone()
                        .start_cleanup_task(disk_config.cleanup_interval_secs);
                    cache
                } else {
                    Arc::new(disk_cache)
                }
            }
            CacheBackend::S3 => {
                let s3_config = config
                    .s3_config
                    .ok_or_else(|| anyhow::anyhow!("S3 config required for S3 backend"))?;
                Arc::new(S3Cache::new(s3_config))
            }
            CacheBackend::Qdrant => {
                // Qdrant requires an embedding provider for semantic search
                // Use QdrantSemanticCache directly for full semantic caching support
                return Err(anyhow::anyhow!(
                    "Qdrant semantic cache requires an embedding provider. \
                     Use QdrantSemanticCache::new() directly with an embedding provider."
                ));
            }
            CacheBackend::Disabled => Arc::new(NoOpCache),
        };

        Ok(Self {
            cache,
            key_generator: CacheKeyGenerator::new(),
        })
    }

    /// Get the cache key generator
    pub fn key_generator(&self) -> &CacheKeyGenerator {
        &self.key_generator
    }

    /// Get a cached response
    pub async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        self.cache.get(key).await
    }

    /// Set a cached response
    pub async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        self.cache.set(key, value, ttl).await
    }

    /// Delete a cached response
    pub async fn delete(&self, key: &str) -> Result<()> {
        self.cache.delete(key).await
    }

    /// Check if a key exists
    pub async fn exists(&self, key: &str) -> Result<bool> {
        self.cache.exists(key).await
    }

    /// Get cache statistics
    pub async fn stats(&self) -> Result<CacheStats> {
        self.cache.stats().await
    }

    /// Close the cache (cleanup resources)
    pub async fn close(&self) -> Result<()> {
        // Currently a no-op for most cache backends
        // Redis connections are handled by the pool
        // Memory cache will be dropped automatically
        Ok(())
    }
}

/// No-op cache implementation for disabled caching
struct NoOpCache;

#[async_trait]
impl Cache for NoOpCache {
    async fn get(&self, _key: &str) -> Result<Option<Arc<CachedResponse>>> {
        Ok(None)
    }

    async fn set(&self, _key: &str, _value: CachedResponse, _ttl: u64) -> Result<()> {
        Ok(())
    }

    async fn delete(&self, _key: &str) -> Result<()> {
        Ok(())
    }

    async fn exists(&self, _key: &str) -> Result<bool> {
        Ok(false)
    }

    async fn clear(&self) -> Result<()> {
        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        Ok(CacheStats {
            hits: 0,
            misses: 0,
            size: 0,
            hit_rate: 0.0,
        })
    }
}
