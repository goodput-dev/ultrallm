//! Redis Semantic Cache with Vector Search
//!
//! Uses Redis Stack with RediSearch module for vector similarity search.
//! Provides efficient semantic caching with configurable similarity thresholds.

use anyhow::{Context, Result};
use async_trait::async_trait;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::semantic::{Embedding, EmbeddingProvider};
use super::{Cache, CacheStats, CachedResponse, TokenUsage};

/// Redis Semantic Cache configuration
#[derive(Debug, Clone)]
pub struct RedisSemanticCacheConfig {
    /// Redis URL (should point to Redis Stack with RediSearch)
    pub redis_url: String,
    /// Index name for vector search
    pub index_name: String,
    /// Key prefix for cache entries
    pub key_prefix: String,
    /// Similarity threshold (0.0 - 1.0)
    pub similarity_threshold: f32,
    /// Default TTL in seconds
    pub default_ttl: u64,
    /// Embedding dimension (must match embedding provider)
    pub embedding_dimension: usize,
    /// Vector index algorithm (FLAT or HNSW)
    pub index_algorithm: VectorIndexAlgorithm,
    /// Distance metric
    pub distance_metric: DistanceMetric,
}

impl Default for RedisSemanticCacheConfig {
    fn default() -> Self {
        Self {
            redis_url: "redis://localhost:6379".to_string(),
            index_name: "ultrallm_semantic_idx".to_string(),
            key_prefix: "ultrallm:semantic:".to_string(),
            similarity_threshold: 0.95,
            default_ttl: 3600,
            embedding_dimension: 1536,
            index_algorithm: VectorIndexAlgorithm::Hnsw,
            distance_metric: DistanceMetric::Cosine,
        }
    }
}

/// Vector index algorithm
#[derive(Debug, Clone, Copy)]
pub enum VectorIndexAlgorithm {
    /// Flat index (brute force, exact)
    Flat,
    /// HNSW index (approximate, faster for large datasets)
    Hnsw,
}

/// Distance metric for vector search
#[derive(Debug, Clone, Copy)]
pub enum DistanceMetric {
    /// Cosine similarity
    Cosine,
    /// L2 (Euclidean) distance
    L2,
    /// Inner product
    Ip,
}

impl DistanceMetric {
    fn as_redis_str(&self) -> &'static str {
        match self {
            DistanceMetric::Cosine => "COSINE",
            DistanceMetric::L2 => "L2",
            DistanceMetric::Ip => "IP",
        }
    }
}

/// Redis Semantic Cache with vector search
pub struct RedisSemanticCache {
    conn_manager: Arc<RwLock<ConnectionManager>>,
    embedding_provider: Arc<dyn EmbeddingProvider>,
    config: RedisSemanticCacheConfig,
    stats: Arc<RwLock<SemanticCacheStatsInternal>>,
}

#[derive(Default)]
struct SemanticCacheStatsInternal {
    hits: u64,
    misses: u64,
    semantic_hits: u64,
    exact_hits: u64,
    inserts: u64,
}

/// Serialized cache entry stored in Redis
#[derive(Debug, Serialize, Deserialize)]
struct RedisSemanticEntry {
    response: Value,
    cached_at: String,
    model: String,
    provider: String,
    cost: Option<f64>,
    tokens: Option<TokenUsage>,
    request_text: String,
}

impl RedisSemanticCache {
    /// Create a new Redis semantic cache
    pub async fn new(
        config: RedisSemanticCacheConfig,
        embedding_provider: Arc<dyn EmbeddingProvider>,
    ) -> Result<Self> {
        let client = redis::Client::open(config.redis_url.as_str())
            .context("Failed to create Redis client")?;

        let conn_manager = ConnectionManager::new(client)
            .await
            .context("Failed to create Redis connection manager")?;

        let cache = Self {
            conn_manager: Arc::new(RwLock::new(conn_manager)),
            embedding_provider,
            config,
            stats: Arc::new(RwLock::new(SemanticCacheStatsInternal::default())),
        };

        // Try to create the vector index (will fail silently if already exists)
        if let Err(e) = cache.create_index().await {
            tracing::warn!(
                "Failed to create Redis vector index (may already exist): {}",
                e
            );
        }

        Ok(cache)
    }

    /// Create the vector search index
    async fn create_index(&self) -> Result<()> {
        let mut conn = self.conn_manager.write().await;

        let algorithm = match self.config.index_algorithm {
            VectorIndexAlgorithm::Flat => "FLAT",
            VectorIndexAlgorithm::Hnsw => "HNSW",
        };

        let distance_metric = self.config.distance_metric.as_redis_str();
        let dim = self.config.embedding_dimension;

        // FT.CREATE index ON HASH PREFIX 1 prefix SCHEMA
        //   embedding VECTOR HNSW 6 TYPE FLOAT32 DIM 1536 DISTANCE_METRIC COSINE
        //   request_text TEXT
        //   model TAG
        //   provider TAG
        let result: Result<(), redis::RedisError> = redis::cmd("FT.CREATE")
            .arg(&self.config.index_name)
            .arg("ON")
            .arg("HASH")
            .arg("PREFIX")
            .arg(1)
            .arg(&self.config.key_prefix)
            .arg("SCHEMA")
            .arg("embedding")
            .arg("VECTOR")
            .arg(algorithm)
            .arg(6) // HNSW parameters: TYPE, DIM, DISTANCE_METRIC
            .arg("TYPE")
            .arg("FLOAT32")
            .arg("DIM")
            .arg(dim)
            .arg("DISTANCE_METRIC")
            .arg(distance_metric)
            .arg("request_text")
            .arg("TEXT")
            .arg("model")
            .arg("TAG")
            .arg("provider")
            .arg("TAG")
            .query_async(&mut *conn)
            .await;

        match result {
            Ok(()) => {
                tracing::info!("Created Redis vector index: {}", self.config.index_name);
                Ok(())
            }
            Err(e) => {
                // Index might already exist
                if e.to_string().contains("Index already exists") {
                    Ok(())
                } else {
                    Err(e.into())
                }
            }
        }
    }

    /// Convert embedding to bytes for Redis storage
    fn embedding_to_bytes(embedding: &Embedding) -> Vec<u8> {
        embedding.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    /// Get cached response by semantic similarity
    pub async fn get_semantic(&self, request_text: &str) -> Result<Option<(CachedResponse, f32)>> {
        let mut conn = self.conn_manager.write().await;

        // Generate embedding for the query
        let query_embedding = self.embedding_provider.embed(request_text).await?;
        let query_bytes = Self::embedding_to_bytes(&query_embedding);

        // Use FT.SEARCH with KNN query
        // FT.SEARCH index "*=>[KNN 1 @embedding $vec AS score]" PARAMS 2 vec <blob> DIALECT 2
        let search_result: Result<redis::Value, redis::RedisError> = redis::cmd("FT.SEARCH")
            .arg(&self.config.index_name)
            .arg("*=>[KNN 1 @embedding $vec AS score]")
            .arg("PARAMS")
            .arg(2)
            .arg("vec")
            .arg(&query_bytes)
            .arg("RETURN")
            .arg(5)
            .arg("score")
            .arg("response")
            .arg("model")
            .arg("provider")
            .arg("request_text")
            .arg("DIALECT")
            .arg(2)
            .query_async(&mut *conn)
            .await;

        let mut stats = self.stats.write().await;

        match search_result {
            Ok(result) => {
                // Parse the search result
                if let Some(parsed) = self.parse_search_result(&result) {
                    let (response, similarity, _key) = parsed;

                    // Check if similarity meets threshold
                    // Note: For COSINE distance, Redis returns distance not similarity
                    // similarity = 1 - distance
                    let actual_similarity = 1.0 - similarity;

                    if actual_similarity >= self.config.similarity_threshold {
                        stats.hits += 1;
                        stats.semantic_hits += 1;

                        tracing::debug!(
                            "Redis semantic cache hit with similarity {:.4}",
                            actual_similarity
                        );

                        return Ok(Some((response, actual_similarity)));
                    }
                }

                stats.misses += 1;
                Ok(None)
            }
            Err(e) => {
                tracing::warn!("Redis semantic search error: {}", e);
                stats.misses += 1;
                Ok(None)
            }
        }
    }

    /// Parse FT.SEARCH result
    fn parse_search_result(&self, result: &redis::Value) -> Option<(CachedResponse, f32, String)> {
        // FT.SEARCH returns: [count, key1, [field1, value1, ...], key2, ...]
        let arr = match result {
            redis::Value::Array(a) => a,
            _ => return None,
        };

        // Check if we have results - first element is count
        let count = match arr.first()? {
            redis::Value::Int(n) => *n as u64,
            redis::Value::BulkString(s) => String::from_utf8_lossy(s).parse().ok()?,
            _ => return None,
        };

        if count == 0 {
            return None;
        }

        // Get first result key
        let key = match arr.get(1)? {
            redis::Value::BulkString(s) => String::from_utf8_lossy(s).to_string(),
            redis::Value::SimpleString(s) => s.clone(),
            _ => return None,
        };

        // Get fields array
        let fields = match arr.get(2)? {
            redis::Value::Array(a) => a,
            _ => return None,
        };

        // Parse fields into a map
        let mut field_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let mut iter = fields.iter();
        while let (Some(k), Some(v)) = (iter.next(), iter.next()) {
            let key_str = match k {
                redis::Value::BulkString(s) => String::from_utf8_lossy(s).to_string(),
                redis::Value::SimpleString(s) => s.clone(),
                _ => continue,
            };
            let val_str = match v {
                redis::Value::BulkString(s) => String::from_utf8_lossy(s).to_string(),
                redis::Value::SimpleString(s) => s.clone(),
                _ => continue,
            };
            field_map.insert(key_str, val_str);
        }

        // Extract score (distance)
        let score = field_map
            .get("score")
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(1.0);

        // Extract response
        let response_json = field_map.get("response")?;
        let entry: RedisSemanticEntry = serde_json::from_str(response_json).ok()?;

        let cached_response = CachedResponse {
            response: entry.response,
            cached_at: chrono::DateTime::parse_from_rfc3339(&entry.cached_at)
                .ok()?
                .with_timezone(&chrono::Utc),
            model: entry.model,
            provider: entry.provider,
            cost: entry.cost,
            tokens: entry.tokens,
        };

        Some((cached_response, score, key))
    }

    /// Store a response with semantic embedding
    pub async fn set_semantic(
        &self,
        key: &str,
        request_text: &str,
        response: CachedResponse,
        ttl: Option<u64>,
    ) -> Result<()> {
        let mut conn = self.conn_manager.write().await;

        // Generate embedding
        let embedding = self.embedding_provider.embed(request_text).await?;
        let embedding_bytes = Self::embedding_to_bytes(&embedding);

        // Create entry
        let entry = RedisSemanticEntry {
            response: response.response,
            cached_at: response.cached_at.to_rfc3339(),
            model: response.model.clone(),
            provider: response.provider.clone(),
            cost: response.cost,
            tokens: response.tokens,
            request_text: request_text.to_string(),
        };

        let entry_json = serde_json::to_string(&entry)?;

        // Store using HSET
        let full_key = format!("{}{}", self.config.key_prefix, key);

        redis::cmd("HSET")
            .arg(&full_key)
            .arg("embedding")
            .arg(&embedding_bytes)
            .arg("response")
            .arg(&entry_json)
            .arg("model")
            .arg(&response.model)
            .arg("provider")
            .arg(&response.provider)
            .arg("request_text")
            .arg(request_text)
            .query_async::<()>(&mut *conn)
            .await
            .context("Failed to store semantic cache entry")?;

        // Set TTL
        let ttl_seconds = ttl.unwrap_or(self.config.default_ttl);
        conn.expire::<_, ()>(&full_key, ttl_seconds as i64)
            .await
            .context("Failed to set TTL on semantic cache entry")?;

        let mut stats = self.stats.write().await;
        stats.inserts += 1;

        Ok(())
    }

    /// Get cache statistics
    pub async fn semantic_stats(&self) -> SemanticCacheStatsReport {
        let stats = self.stats.read().await;

        SemanticCacheStatsReport {
            hits: stats.hits,
            misses: stats.misses,
            semantic_hits: stats.semantic_hits,
            exact_hits: stats.exact_hits,
            inserts: stats.inserts,
            hit_rate: if stats.hits + stats.misses > 0 {
                stats.hits as f64 / (stats.hits + stats.misses) as f64
            } else {
                0.0
            },
            semantic_hit_rate: if stats.hits > 0 {
                stats.semantic_hits as f64 / stats.hits as f64
            } else {
                0.0
            },
        }
    }
}

/// Semantic cache statistics report
#[derive(Debug, Clone, Serialize)]
pub struct SemanticCacheStatsReport {
    pub hits: u64,
    pub misses: u64,
    pub semantic_hits: u64,
    pub exact_hits: u64,
    pub inserts: u64,
    pub hit_rate: f64,
    pub semantic_hit_rate: f64,
}

#[async_trait]
impl Cache for RedisSemanticCache {
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        let mut conn = self.conn_manager.write().await;
        let full_key = format!("{}{}", self.config.key_prefix, key);

        let response_json: Option<String> = conn
            .hget(&full_key, "response")
            .await
            .context("Failed to get from Redis")?;

        let mut stats = self.stats.write().await;

        if let Some(json) = response_json {
            if let Ok(entry) = serde_json::from_str::<RedisSemanticEntry>(&json) {
                stats.hits += 1;
                stats.exact_hits += 1;

                return Ok(Some(Arc::new(CachedResponse {
                    response: entry.response,
                    cached_at: chrono::DateTime::parse_from_rfc3339(&entry.cached_at)
                        .map(|dt| dt.with_timezone(&chrono::Utc))
                        .unwrap_or_else(|_| chrono::Utc::now()),
                    model: entry.model,
                    provider: entry.provider,
                    cost: entry.cost,
                    tokens: entry.tokens,
                })));
            }
        }

        stats.misses += 1;
        Ok(None)
    }

    async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        // For standard Cache trait without request text, store without embedding
        let mut conn = self.conn_manager.write().await;
        let full_key = format!("{}{}", self.config.key_prefix, key);

        let entry = RedisSemanticEntry {
            response: value.response,
            cached_at: value.cached_at.to_rfc3339(),
            model: value.model.clone(),
            provider: value.provider.clone(),
            cost: value.cost,
            tokens: value.tokens,
            request_text: String::new(),
        };

        let entry_json = serde_json::to_string(&entry)?;

        redis::cmd("HSET")
            .arg(&full_key)
            .arg("response")
            .arg(&entry_json)
            .arg("model")
            .arg(&value.model)
            .arg("provider")
            .arg(&value.provider)
            .query_async::<()>(&mut *conn)
            .await
            .context("Failed to store cache entry")?;

        conn.expire::<_, ()>(&full_key, ttl as i64)
            .await
            .context("Failed to set TTL")?;

        let mut stats = self.stats.write().await;
        stats.inserts += 1;

        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let mut conn = self.conn_manager.write().await;
        let full_key = format!("{}{}", self.config.key_prefix, key);

        conn.del::<_, ()>(&full_key)
            .await
            .context("Failed to delete from Redis")?;

        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        let mut conn = self.conn_manager.write().await;
        let full_key = format!("{}{}", self.config.key_prefix, key);

        let exists: bool = conn
            .exists(&full_key)
            .await
            .context("Failed to check existence")?;

        Ok(exists)
    }

    async fn clear(&self) -> Result<()> {
        let mut conn = self.conn_manager.write().await;

        // Scan and delete all keys with our prefix
        let pattern = format!("{}*", self.config.key_prefix);
        let mut cursor = 0u64;

        loop {
            let (new_cursor, keys): (u64, Vec<String>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(&pattern)
                .arg("COUNT")
                .arg(100)
                .query_async(&mut *conn)
                .await
                .context("Failed to scan Redis")?;

            if !keys.is_empty() {
                conn.del::<_, ()>(&keys)
                    .await
                    .context("Failed to delete keys")?;
            }

            cursor = new_cursor;
            if cursor == 0 {
                break;
            }
        }

        let mut stats = self.stats.write().await;
        *stats = SemanticCacheStatsInternal::default();

        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        let stats = self.stats.read().await;

        Ok(CacheStats {
            hits: stats.hits,
            misses: stats.misses,
            size: 0, // Would need to scan to get actual size
            hit_rate: if stats.hits + stats.misses > 0 {
                stats.hits as f64 / (stats.hits + stats.misses) as f64
            } else {
                0.0
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_embedding_to_bytes() {
        let embedding = vec![1.0f32, 2.0, 3.0];
        let bytes = RedisSemanticCache::embedding_to_bytes(&embedding);

        // 3 floats * 4 bytes = 12 bytes
        assert_eq!(bytes.len(), 12);

        // Verify first float
        let first_bytes: [u8; 4] = bytes[0..4].try_into().unwrap();
        let first_value = f32::from_le_bytes(first_bytes);
        assert!((first_value - 1.0).abs() < 0.0001);
    }

    #[test]
    fn test_config_defaults() {
        let config = RedisSemanticCacheConfig::default();
        assert_eq!(config.similarity_threshold, 0.95);
        assert_eq!(config.default_ttl, 3600);
        assert_eq!(config.embedding_dimension, 1536);
    }
}
