//! Qdrant Semantic Cache
//!
//! Uses Qdrant vector database for semantic similarity caching.
//! Provides efficient semantic caching with configurable similarity thresholds.

use anyhow::{Context, Result};
use async_trait::async_trait;
use qdrant_client::qdrant::{
    value::Kind, vectors_config::Config as VectorConfig, CreateCollectionBuilder,
    DeletePointsBuilder, Distance, PointId, PointStruct, SearchPointsBuilder, UpsertPointsBuilder,
    VectorParamsBuilder, VectorsConfig,
};
use qdrant_client::Qdrant;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;

use super::semantic::EmbeddingProvider;
use super::{Cache, CacheStats, CachedResponse};

/// Qdrant Semantic Cache configuration
#[derive(Debug, Clone)]
pub struct QdrantCacheConfig {
    /// Qdrant URL (gRPC endpoint)
    pub url: String,
    /// API key for Qdrant (optional for local instances)
    pub api_key: Option<String>,
    /// Collection name for cache entries
    pub collection_name: String,
    /// Similarity threshold (0.0 - 1.0)
    pub similarity_threshold: f32,
    /// Default TTL in seconds
    pub default_ttl: u64,
    /// Embedding dimension (must match embedding provider)
    pub embedding_dimension: u64,
    /// Distance metric
    pub distance_metric: QdrantDistanceMetric,
}

impl Default for QdrantCacheConfig {
    fn default() -> Self {
        Self {
            url: "http://localhost:6334".to_string(),
            api_key: None,
            collection_name: "ultrallm_semantic_cache".to_string(),
            similarity_threshold: 0.95,
            default_ttl: 3600,
            embedding_dimension: 1536,
            distance_metric: QdrantDistanceMetric::Cosine,
        }
    }
}

/// Distance metric for Qdrant vector search
#[derive(Debug, Clone, Copy)]
pub enum QdrantDistanceMetric {
    /// Cosine similarity
    Cosine,
    /// Euclidean distance
    Euclid,
    /// Dot product
    Dot,
}

impl From<QdrantDistanceMetric> for Distance {
    fn from(metric: QdrantDistanceMetric) -> Self {
        match metric {
            QdrantDistanceMetric::Cosine => Distance::Cosine,
            QdrantDistanceMetric::Euclid => Distance::Euclid,
            QdrantDistanceMetric::Dot => Distance::Dot,
        }
    }
}

/// Qdrant Semantic Cache with vector search
pub struct QdrantCache {
    client: Arc<Qdrant>,
    embedding_provider: Arc<dyn EmbeddingProvider>,
    config: QdrantCacheConfig,
    stats: Arc<RwLock<QdrantCacheStatsInternal>>,
}

#[derive(Default)]
struct QdrantCacheStatsInternal {
    hits: u64,
    misses: u64,
    semantic_hits: u64,
    inserts: u64,
}

impl QdrantCache {
    /// Create a new Qdrant semantic cache
    pub async fn new(
        config: QdrantCacheConfig,
        embedding_provider: Arc<dyn EmbeddingProvider>,
    ) -> Result<Self> {
        let mut client_builder = Qdrant::from_url(&config.url);

        if let Some(api_key) = &config.api_key {
            client_builder = client_builder.api_key(api_key.clone());
        }

        let client = client_builder
            .build()
            .context("Failed to create Qdrant client")?;

        let cache = Self {
            client: Arc::new(client),
            embedding_provider,
            config,
            stats: Arc::new(RwLock::new(QdrantCacheStatsInternal::default())),
        };

        // Try to create the collection (will skip if already exists)
        if let Err(e) = cache.ensure_collection().await {
            tracing::warn!("Failed to ensure Qdrant collection: {}", e);
        }

        Ok(cache)
    }

    /// Ensure the collection exists with proper configuration
    async fn ensure_collection(&self) -> Result<()> {
        let collection_name = &self.config.collection_name;

        // Check if collection exists
        let collections = self.client.list_collections().await?;
        let exists = collections
            .collections
            .iter()
            .any(|c| c.name == *collection_name);

        if exists {
            tracing::debug!("Qdrant collection {} already exists", collection_name);
            return Ok(());
        }

        // Create collection with vector configuration
        let vectors_config = VectorsConfig {
            config: Some(VectorConfig::Params(
                VectorParamsBuilder::new(
                    self.config.embedding_dimension,
                    self.config.distance_metric.into(),
                )
                .build(),
            )),
        };

        self.client
            .create_collection(
                CreateCollectionBuilder::new(collection_name.clone())
                    .vectors_config(vectors_config),
            )
            .await
            .context("Failed to create Qdrant collection")?;

        tracing::info!("Created Qdrant collection: {}", collection_name);
        Ok(())
    }

    /// Generate embedding for request text
    async fn get_embedding(&self, text: &str) -> Result<Vec<f32>> {
        self.embedding_provider.embed(text).await
    }

    /// Generate a deterministic UUID from a cache key
    fn key_to_uuid(key: &str) -> String {
        Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes()).to_string()
    }

    /// Search for similar cached responses
    pub async fn search_similar(
        &self,
        request_text: &str,
        limit: u64,
    ) -> Result<Vec<(String, f32, CachedResponse)>> {
        let embedding = self.get_embedding(request_text).await?;
        let now = chrono::Utc::now().timestamp();

        // Search for similar vectors
        let search_result = self
            .client
            .search_points(
                SearchPointsBuilder::new(&self.config.collection_name, embedding, limit)
                    .with_payload(true),
            )
            .await
            .context("Failed to search Qdrant")?;

        let mut results = Vec::new();
        for point in search_result.result {
            let score = point.score;

            // Only include results above threshold
            if score < self.config.similarity_threshold {
                continue;
            }

            // Check TTL
            if let Some(expires_at) = point.payload.get("expires_at") {
                if let Some(Kind::IntegerValue(exp)) = &expires_at.kind {
                    if *exp < now {
                        continue; // Expired
                    }
                }
            }

            // Extract payload
            if let Some(response_value) = point.payload.get("response") {
                if let Some(Kind::StringValue(response_json)) = &response_value.kind {
                    if let Ok(cached_response) =
                        serde_json::from_str::<CachedResponse>(response_json)
                    {
                        let cache_key = point
                            .payload
                            .get("cache_key")
                            .and_then(|v| v.kind.as_ref())
                            .and_then(|k| match k {
                                Kind::StringValue(s) => Some(s.clone()),
                                _ => None,
                            })
                            .unwrap_or_default();

                        results.push((cache_key, score, cached_response));
                    }
                }
            }
        }

        Ok(results)
    }

    /// Store a response with its embedding
    pub async fn store(
        &self,
        key: &str,
        request_text: &str,
        response: &CachedResponse,
        ttl: u64,
    ) -> Result<()> {
        let embedding = self.get_embedding(request_text).await?;
        let now = chrono::Utc::now();
        let expires_at = now.timestamp() + ttl as i64;

        // Serialize response
        let response_json = serde_json::to_string(response)?;

        // Create payload
        let mut payload: HashMap<String, qdrant_client::qdrant::Value> = HashMap::new();
        payload.insert(
            "cache_key".to_string(),
            qdrant_client::qdrant::Value {
                kind: Some(Kind::StringValue(key.to_string())),
            },
        );
        payload.insert(
            "response".to_string(),
            qdrant_client::qdrant::Value {
                kind: Some(Kind::StringValue(response_json)),
            },
        );
        payload.insert(
            "request_text".to_string(),
            qdrant_client::qdrant::Value {
                kind: Some(Kind::StringValue(request_text.to_string())),
            },
        );
        payload.insert(
            "model".to_string(),
            qdrant_client::qdrant::Value {
                kind: Some(Kind::StringValue(response.model.clone())),
            },
        );
        payload.insert(
            "provider".to_string(),
            qdrant_client::qdrant::Value {
                kind: Some(Kind::StringValue(response.provider.clone())),
            },
        );
        payload.insert(
            "cached_at".to_string(),
            qdrant_client::qdrant::Value {
                kind: Some(Kind::StringValue(response.cached_at.to_rfc3339())),
            },
        );
        payload.insert(
            "expires_at".to_string(),
            qdrant_client::qdrant::Value {
                kind: Some(Kind::IntegerValue(expires_at)),
            },
        );

        if let Some(cost) = response.cost {
            payload.insert(
                "cost".to_string(),
                qdrant_client::qdrant::Value {
                    kind: Some(Kind::DoubleValue(cost)),
                },
            );
        }

        // Generate a unique point ID from the cache key
        let point_id = Self::key_to_uuid(key);

        let point = PointStruct::new(point_id, embedding, payload);

        self.client
            .upsert_points(UpsertPointsBuilder::new(
                &self.config.collection_name,
                vec![point],
            ))
            .await
            .context("Failed to upsert point in Qdrant")?;

        let mut stats = self.stats.write().await;
        stats.inserts += 1;

        Ok(())
    }
}

#[async_trait]
impl Cache for QdrantCache {
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        // For semantic cache, we search by exact key match
        let point_id = Self::key_to_uuid(key);

        // Use retrieve for exact match
        let retrieve_result = self
            .client
            .get_points(
                qdrant_client::qdrant::GetPointsBuilder::new(
                    &self.config.collection_name,
                    vec![PointId::from(point_id)],
                )
                .with_payload(true),
            )
            .await;

        if let Ok(result) = retrieve_result {
            if let Some(point) = result.result.first() {
                // Check TTL
                let now = chrono::Utc::now().timestamp();
                if let Some(expires_at) = point.payload.get("expires_at") {
                    if let Some(Kind::IntegerValue(exp)) = &expires_at.kind {
                        if *exp < now {
                            // Expired, count as miss
                            let mut stats = self.stats.write().await;
                            stats.misses += 1;
                            return Ok(None);
                        }
                    }
                }

                // Extract response
                if let Some(response_value) = point.payload.get("response") {
                    if let Some(Kind::StringValue(response_json)) = &response_value.kind {
                        if let Ok(cached_response) =
                            serde_json::from_str::<CachedResponse>(response_json)
                        {
                            let mut stats = self.stats.write().await;
                            stats.hits += 1;
                            return Ok(Some(Arc::new(cached_response)));
                        }
                    }
                }
            }
        }

        // Not found
        let mut stats = self.stats.write().await;
        stats.misses += 1;
        Ok(None)
    }

    async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        // For semantic cache, we store with the key as both cache key and request text
        self.store(key, key, &value, ttl).await
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let point_id = Self::key_to_uuid(key);

        self.client
            .delete_points(
                DeletePointsBuilder::new(&self.config.collection_name)
                    .points(vec![PointId::from(point_id)]),
            )
            .await
            .context("Failed to delete point from Qdrant")?;

        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        let point_id = Self::key_to_uuid(key);

        let result = self
            .client
            .get_points(
                qdrant_client::qdrant::GetPointsBuilder::new(
                    &self.config.collection_name,
                    vec![PointId::from(point_id)],
                )
                .with_payload(true),
            )
            .await?;

        if let Some(point) = result.result.first() {
            // Check TTL if available
            if let Some(expires_at) = point.payload.get("expires_at") {
                if let Some(Kind::IntegerValue(exp)) = &expires_at.kind {
                    let now = chrono::Utc::now().timestamp();
                    return Ok(*exp >= now);
                }
            }
            return Ok(true);
        }

        Ok(false)
    }

    async fn clear(&self) -> Result<()> {
        // Delete the entire collection and recreate it
        let _ = self
            .client
            .delete_collection(&self.config.collection_name)
            .await;
        self.ensure_collection().await?;

        let mut stats = self.stats.write().await;
        *stats = QdrantCacheStatsInternal::default();

        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        let stats = self.stats.read().await;
        let total = stats.hits + stats.misses;
        let hit_rate = if total > 0 {
            stats.hits as f64 / total as f64
        } else {
            0.0
        };

        // Get collection info for size estimate
        let collection_info = self
            .client
            .collection_info(&self.config.collection_name)
            .await
            .ok();

        let size = collection_info
            .and_then(|info| info.result)
            .map(|r| r.points_count.unwrap_or(0))
            .unwrap_or(0);

        Ok(CacheStats {
            hits: stats.hits,
            misses: stats.misses,
            size,
            hit_rate,
        })
    }
}

/// Semantic cache wrapper that provides a nicer API for semantic search
pub struct QdrantSemanticCache {
    inner: QdrantCache,
}

impl QdrantSemanticCache {
    /// Create a new semantic cache
    pub async fn new(
        config: QdrantCacheConfig,
        embedding_provider: Arc<dyn EmbeddingProvider>,
    ) -> Result<Self> {
        let inner = QdrantCache::new(config, embedding_provider).await?;
        Ok(Self { inner })
    }

    /// Get a cached response by semantic similarity
    pub async fn get_similar(
        &self,
        request_text: &str,
    ) -> Result<Option<(String, f32, CachedResponse)>> {
        let results = self.inner.search_similar(request_text, 1).await?;

        if let Some(result) = results.into_iter().next() {
            let mut stats = self.inner.stats.write().await;
            stats.hits += 1;
            stats.semantic_hits += 1;
            Ok(Some(result))
        } else {
            let mut stats = self.inner.stats.write().await;
            stats.misses += 1;
            Ok(None)
        }
    }

    /// Store a response with semantic indexing
    pub async fn store(
        &self,
        key: &str,
        request_text: &str,
        response: &CachedResponse,
        ttl: u64,
    ) -> Result<()> {
        self.inner.store(key, request_text, response, ttl).await
    }

    /// Get cache statistics
    pub async fn stats(&self) -> Result<QdrantSemanticCacheStats> {
        let stats = self.inner.stats.read().await;
        let total = stats.hits + stats.misses;
        let hit_rate = if total > 0 {
            stats.hits as f64 / total as f64
        } else {
            0.0
        };

        Ok(QdrantSemanticCacheStats {
            hits: stats.hits,
            misses: stats.misses,
            semantic_hits: stats.semantic_hits,
            inserts: stats.inserts,
            hit_rate,
        })
    }
}

/// Statistics for Qdrant semantic cache
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QdrantSemanticCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub semantic_hits: u64,
    pub inserts: u64,
    pub hit_rate: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_default() {
        let config = QdrantCacheConfig::default();
        assert_eq!(config.url, "http://localhost:6334");
        assert_eq!(config.collection_name, "ultrallm_semantic_cache");
        assert_eq!(config.similarity_threshold, 0.95);
        assert_eq!(config.embedding_dimension, 1536);
    }

    #[test]
    fn test_distance_metric_conversion() {
        assert!(matches!(
            Distance::from(QdrantDistanceMetric::Cosine),
            Distance::Cosine
        ));
        assert!(matches!(
            Distance::from(QdrantDistanceMetric::Euclid),
            Distance::Euclid
        ));
        assert!(matches!(
            Distance::from(QdrantDistanceMetric::Dot),
            Distance::Dot
        ));
    }

    #[test]
    fn test_key_to_uuid() {
        let key = "test-cache-key";
        let uuid1 = QdrantCache::key_to_uuid(key);
        let uuid2 = QdrantCache::key_to_uuid(key);

        // Same key should generate same UUID
        assert_eq!(uuid1, uuid2);

        // Different key should generate different UUID
        let uuid3 = QdrantCache::key_to_uuid("other-key");
        assert_ne!(uuid1, uuid3);
    }
}
