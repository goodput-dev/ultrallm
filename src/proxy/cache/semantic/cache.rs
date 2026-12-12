//! Semantic cache implementation
//!
//! Contains the SemanticCache struct and its implementation, including
//! the Cache trait implementation and semantic similarity search.

use anyhow::Result;
use async_trait::async_trait;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::providers::{OpenAIEmbeddingProvider, SimpleEmbeddingProvider};
use super::{cosine_similarity, EmbeddingProvider, SemanticCacheConfig, SemanticCacheEntry};
use crate::proxy::cache::{Cache, CacheStats, CachedResponse};

/// Semantic cache implementation
pub struct SemanticCache {
    /// Underlying exact-match cache for storage
    entries: Arc<RwLock<HashMap<String, SemanticCacheEntry>>>,
    /// Embedding provider
    embedding_provider: Arc<dyn EmbeddingProvider>,
    /// Similarity threshold
    similarity_threshold: f32,
    /// Maximum entries
    max_entries: usize,
    /// Cache statistics
    stats: Arc<RwLock<SemanticCacheStats>>,
}

#[derive(Debug, Default)]
struct SemanticCacheStats {
    hits: u64,
    misses: u64,
    semantic_hits: u64, // Hits via similarity (not exact match)
    exact_hits: u64,    // Hits via exact key match
    inserts: u64,
    evictions: u64,
}

impl SemanticCache {
    /// Create a new semantic cache
    pub fn new(config: SemanticCacheConfig) -> Self {
        let embedding_provider: Arc<dyn EmbeddingProvider> =
            match config.embedding_provider.as_str() {
                "openai" => {
                    if let Some(api_key) = config.openai_api_key {
                        Arc::new(OpenAIEmbeddingProvider::new(api_key, None))
                    } else {
                        tracing::warn!(
                            "OpenAI embedding requested but no API key provided, using simple"
                        );
                        Arc::new(SimpleEmbeddingProvider::default())
                    }
                }
                _ => Arc::new(SimpleEmbeddingProvider::default()),
            };

        Self {
            entries: Arc::new(RwLock::new(HashMap::new())),
            embedding_provider,
            similarity_threshold: config.similarity_threshold,
            max_entries: config.max_entries,
            stats: Arc::new(RwLock::new(SemanticCacheStats::default())),
        }
    }

    /// Create with custom embedding provider
    pub fn with_provider(
        provider: Arc<dyn EmbeddingProvider>,
        similarity_threshold: f32,
        max_entries: usize,
    ) -> Self {
        Self {
            entries: Arc::new(RwLock::new(HashMap::new())),
            embedding_provider: provider,
            similarity_threshold,
            max_entries,
            stats: Arc::new(RwLock::new(SemanticCacheStats::default())),
        }
    }

    /// Get a cached response by semantic similarity
    pub async fn get_semantic(&self, request_text: &str) -> Result<Option<(CachedResponse, f32)>> {
        let entries = self.entries.read().await;

        if entries.is_empty() {
            let mut stats = self.stats.write().await;
            stats.misses += 1;
            return Ok(None);
        }

        // Generate embedding for the request
        let query_embedding = self.embedding_provider.embed(request_text).await?;

        // Find best match
        let mut best_match: Option<(&SemanticCacheEntry, f32)> = None;

        for entry in entries.values() {
            let similarity = cosine_similarity(&query_embedding, &entry.embedding);

            if similarity >= self.similarity_threshold {
                match best_match {
                    None => best_match = Some((entry, similarity)),
                    Some((_, best_sim)) if similarity > best_sim => {
                        best_match = Some((entry, similarity))
                    }
                    _ => {}
                }
            }
        }

        let mut stats = self.stats.write().await;

        if let Some((entry, similarity)) = best_match {
            stats.hits += 1;
            stats.semantic_hits += 1;

            tracing::debug!(
                "Semantic cache hit with similarity {:.4} for key: {}",
                similarity,
                entry.key
            );

            Ok(Some((entry.response.clone(), similarity)))
        } else {
            stats.misses += 1;
            Ok(None)
        }
    }

    /// Store a response with its embedding
    pub async fn set_semantic(
        &self,
        key: &str,
        request_text: &str,
        response: CachedResponse,
    ) -> Result<()> {
        let embedding = self.embedding_provider.embed(request_text).await?;

        let entry = SemanticCacheEntry {
            response,
            embedding,
            request_text: request_text.to_string(),
            key: key.to_string(),
            last_similarity: None,
        };

        let mut entries = self.entries.write().await;

        // Evict if at capacity (simple LRU-ish - just remove oldest)
        if entries.len() >= self.max_entries {
            // Remove first entry (HashMap doesn't preserve order, so this is random)
            if let Some(key_to_remove) = entries.keys().next().cloned() {
                entries.remove(&key_to_remove);
                let mut stats = self.stats.write().await;
                stats.evictions += 1;
            }
        }

        entries.insert(key.to_string(), entry);

        let mut stats = self.stats.write().await;
        stats.inserts += 1;

        Ok(())
    }

    /// Get cache statistics
    pub async fn semantic_stats(&self) -> SemanticCacheStatsReport {
        let stats = self.stats.read().await;
        let entries = self.entries.read().await;

        SemanticCacheStatsReport {
            hits: stats.hits,
            misses: stats.misses,
            semantic_hits: stats.semantic_hits,
            exact_hits: stats.exact_hits,
            inserts: stats.inserts,
            evictions: stats.evictions,
            size: entries.len() as u64,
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
    pub evictions: u64,
    pub size: u64,
    pub hit_rate: f64,
    pub semantic_hit_rate: f64,
}

#[async_trait]
impl Cache for SemanticCache {
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        // First try exact match
        let entries = self.entries.read().await;

        if let Some(entry) = entries.get(key) {
            let mut stats = self.stats.write().await;
            stats.hits += 1;
            stats.exact_hits += 1;
            return Ok(Some(Arc::new(entry.response.clone())));
        }

        // No exact match, semantic search would need the request text
        // which we don't have here - return None
        let mut stats = self.stats.write().await;
        stats.misses += 1;
        Ok(None)
    }

    async fn set(&self, key: &str, value: CachedResponse, _ttl: u64) -> Result<()> {
        // For standard Cache trait, we don't have request text for embedding
        // Store with empty embedding
        let entry = SemanticCacheEntry {
            response: value,
            embedding: vec![],
            request_text: String::new(),
            key: key.to_string(),
            last_similarity: None,
        };

        let mut entries = self.entries.write().await;
        entries.insert(key.to_string(), entry);

        let mut stats = self.stats.write().await;
        stats.inserts += 1;

        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let mut entries = self.entries.write().await;
        entries.remove(key);
        Ok(())
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        let entries = self.entries.read().await;
        Ok(entries.contains_key(key))
    }

    async fn clear(&self) -> Result<()> {
        let mut entries = self.entries.write().await;
        entries.clear();
        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        let stats = self.stats.read().await;
        let entries = self.entries.read().await;

        Ok(CacheStats {
            hits: stats.hits,
            misses: stats.misses,
            size: entries.len() as u64,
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
    use super::super::cosine_similarity;
    use super::super::providers::SimpleEmbeddingProvider;
    use super::*;

    #[test]
    fn test_cosine_similarity() {
        let a = vec![1.0, 0.0, 0.0];
        let b = vec![1.0, 0.0, 0.0];
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 0.0001);

        let c = vec![0.0, 1.0, 0.0];
        assert!((cosine_similarity(&a, &c) - 0.0).abs() < 0.0001);

        let d = vec![-1.0, 0.0, 0.0];
        assert!((cosine_similarity(&a, &d) - (-1.0)).abs() < 0.0001);
    }

    #[tokio::test]
    async fn test_simple_embedding_provider() {
        let provider = SimpleEmbeddingProvider::default();

        let embedding1 = provider.embed("Hello, world!").await.unwrap();
        let embedding2 = provider.embed("Hello, world!").await.unwrap();
        let embedding3 = provider.embed("Goodbye, world!").await.unwrap();

        // Same text should produce same embedding
        assert_eq!(embedding1, embedding2);

        // Different text should produce different embedding
        assert_ne!(embedding1, embedding3);

        // Embeddings should be normalized
        let magnitude: f32 = embedding1.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((magnitude - 1.0).abs() < 0.01);
    }

    #[tokio::test]
    async fn test_semantic_cache() {
        let config = SemanticCacheConfig {
            similarity_threshold: 0.9,
            max_entries: 100,
            ..Default::default()
        };

        let cache = SemanticCache::new(config);

        // Store a response
        let response = CachedResponse {
            response: serde_json::json!({"test": "response"}),
            cached_at: chrono::Utc::now(),
            model: "gpt-4".to_string(),
            provider: "openai".to_string(),
            cost: Some(0.01),
            tokens: None,
        };

        cache
            .set_semantic("key1", "What is the capital of France?", response.clone())
            .await
            .unwrap();

        // Exact same query should match
        let result = cache
            .get_semantic("What is the capital of France?")
            .await
            .unwrap();
        assert!(result.is_some());

        let stats = cache.semantic_stats().await;
        assert_eq!(stats.hits, 1);
        assert_eq!(stats.inserts, 1);
    }
}
