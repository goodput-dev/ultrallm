//! Semantic caching for LLM responses
//!
//! Uses embedding-based similarity to find cached responses for semantically
//! similar requests, even if the exact text differs.

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::CachedResponse;

pub mod cache;
pub mod providers;

// Re-export everything for backward compatibility
pub use cache::{SemanticCache, SemanticCacheStatsReport};
pub use providers::{
    CohereEmbeddingProvider, EmbeddingProviderFactory, OllamaEmbeddingProvider,
    OpenAIEmbeddingProvider, SimpleEmbeddingProvider, VoyageEmbeddingProvider,
};

/// Embedding vector type
pub type Embedding = Vec<f32>;

/// Semantic cache entry with embedding
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticCacheEntry {
    /// The cached response
    pub response: CachedResponse,
    /// Embedding of the request
    pub embedding: Embedding,
    /// Original request text (for debugging)
    pub request_text: String,
    /// Cache key
    pub key: String,
    /// Similarity score when matched (for analytics)
    pub last_similarity: Option<f32>,
}

/// Trait for embedding providers
#[async_trait]
pub trait EmbeddingProvider: Send + Sync {
    /// Generate embedding for text
    async fn embed(&self, text: &str) -> Result<Embedding>;

    /// Generate embeddings for multiple texts (batch)
    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Embedding>> {
        let mut embeddings = Vec::new();
        for text in texts {
            embeddings.push(self.embed(text).await?);
        }
        Ok(embeddings)
    }

    /// Get embedding dimension
    fn dimension(&self) -> usize;

    /// Get provider name
    fn name(&self) -> &str;
}

/// Calculate cosine similarity between two embeddings
pub fn cosine_similarity(a: &Embedding, b: &Embedding) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }

    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let mag_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mag_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();

    if mag_a == 0.0 || mag_b == 0.0 {
        return 0.0;
    }

    dot / (mag_a * mag_b)
}

/// Semantic cache configuration
#[derive(Debug, Clone)]
pub struct SemanticCacheConfig {
    /// Similarity threshold for cache hits (0.0 to 1.0)
    pub similarity_threshold: f32,
    /// Maximum number of entries to store
    pub max_entries: usize,
    /// Default TTL in seconds
    pub default_ttl: u64,
    /// Embedding provider type
    pub embedding_provider: String,
    /// OpenAI API key (if using OpenAI embeddings)
    pub openai_api_key: Option<String>,
}

impl Default for SemanticCacheConfig {
    fn default() -> Self {
        Self {
            similarity_threshold: 0.95,
            max_entries: 10000,
            default_ttl: 3600,
            embedding_provider: "simple".to_string(),
            openai_api_key: None,
        }
    }
}
