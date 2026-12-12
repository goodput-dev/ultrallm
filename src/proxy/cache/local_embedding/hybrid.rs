//! Hybrid embedding provider combining local and API providers

use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use super::provider::LocalEmbeddingProvider;
use crate::proxy::cache::semantic::{Embedding, EmbeddingProvider};

/// Strategy for hybrid embedding
#[derive(Debug, Clone, Default)]
pub enum HybridStrategy {
    /// Always prefer local, fall back to API on error
    #[default]
    LocalFirst,
    /// Always prefer API, fall back to local on error
    ApiFirst,
    /// Use local for speed, API for accuracy on important/long queries
    Adaptive {
        /// Queries longer than this (in chars) use API
        local_max_length: usize,
        /// Fallback timeout for local inference in ms
        local_timeout_ms: u64,
    },
    /// Load balance between local and API
    LoadBalance {
        /// Weight for local provider (0.0-1.0)
        local_weight: f32,
    },
}

/// Statistics for hybrid provider
#[derive(Debug, Clone, Default)]
pub struct HybridProviderStats {
    pub local_calls: u64,
    pub api_calls: u64,
    pub local_failures: u64,
    pub api_failures: u64,
    pub local_avg_ms: u64,
    pub api_avg_ms: u64,
}

/// Internal statistics tracking
#[derive(Default)]
struct InternalStats {
    local_calls: u64,
    api_calls: u64,
    local_failures: u64,
    api_failures: u64,
    local_total_ms: u64,
    api_total_ms: u64,
}

/// Hybrid embedding provider combining local and API
pub struct HybridEmbeddingProvider {
    local_provider: Option<Arc<LocalEmbeddingProvider>>,
    api_provider: Arc<dyn EmbeddingProvider>,
    strategy: HybridStrategy,
    stats: Arc<RwLock<InternalStats>>,
}

impl HybridEmbeddingProvider {
    /// Create a new hybrid embedding provider
    pub fn new(
        local_provider: Option<Arc<LocalEmbeddingProvider>>,
        api_provider: Arc<dyn EmbeddingProvider>,
        strategy: HybridStrategy,
    ) -> Self {
        Self {
            local_provider,
            api_provider,
            strategy,
            stats: Arc::new(RwLock::new(InternalStats::default())),
        }
    }

    /// Create with local-first strategy
    pub fn local_first(
        local_provider: LocalEmbeddingProvider,
        api_provider: Arc<dyn EmbeddingProvider>,
    ) -> Self {
        Self::new(
            Some(Arc::new(local_provider)),
            api_provider,
            HybridStrategy::LocalFirst,
        )
    }

    /// Create with API-first strategy
    pub fn api_first(
        local_provider: LocalEmbeddingProvider,
        api_provider: Arc<dyn EmbeddingProvider>,
    ) -> Self {
        Self::new(
            Some(Arc::new(local_provider)),
            api_provider,
            HybridStrategy::ApiFirst,
        )
    }

    /// Create with adaptive strategy
    pub fn adaptive(
        local_provider: LocalEmbeddingProvider,
        api_provider: Arc<dyn EmbeddingProvider>,
        local_max_length: usize,
        local_timeout_ms: u64,
    ) -> Self {
        Self::new(
            Some(Arc::new(local_provider)),
            api_provider,
            HybridStrategy::Adaptive {
                local_max_length,
                local_timeout_ms,
            },
        )
    }

    /// Create with API-only (no local provider)
    pub fn api_only(api_provider: Arc<dyn EmbeddingProvider>) -> Self {
        Self::new(None, api_provider, HybridStrategy::ApiFirst)
    }

    /// Embed using local provider
    async fn embed_with_local(&self, text: &str) -> Result<Embedding> {
        let local = self
            .local_provider
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Local provider not available"))?;

        let start = Instant::now();
        let result = local.embed(text).await;
        let elapsed = start.elapsed().as_millis() as u64;

        let mut stats = self.stats.write().await;
        stats.local_calls += 1;
        stats.local_total_ms += elapsed;

        if result.is_err() {
            stats.local_failures += 1;
        }

        result
    }

    /// Embed using API provider
    async fn embed_with_api(&self, text: &str) -> Result<Embedding> {
        let start = Instant::now();
        let result = self.api_provider.embed(text).await;
        let elapsed = start.elapsed().as_millis() as u64;

        let mut stats = self.stats.write().await;
        stats.api_calls += 1;
        stats.api_total_ms += elapsed;

        if result.is_err() {
            stats.api_failures += 1;
        }

        result
    }

    /// Batch embed using local provider
    async fn embed_batch_with_local(&self, texts: &[String]) -> Result<Vec<Embedding>> {
        let local = self
            .local_provider
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Local provider not available"))?;

        let start = Instant::now();
        let result = local.embed_batch(texts).await;
        let elapsed = start.elapsed().as_millis() as u64;

        let mut stats = self.stats.write().await;
        stats.local_calls += texts.len() as u64;
        stats.local_total_ms += elapsed;

        if result.is_err() {
            stats.local_failures += texts.len() as u64;
        }

        result
    }

    /// Batch embed using API provider
    async fn embed_batch_with_api(&self, texts: &[String]) -> Result<Vec<Embedding>> {
        let start = Instant::now();
        let result = self.api_provider.embed_batch(texts).await;
        let elapsed = start.elapsed().as_millis() as u64;

        let mut stats = self.stats.write().await;
        stats.api_calls += texts.len() as u64;
        stats.api_total_ms += elapsed;

        if result.is_err() {
            stats.api_failures += texts.len() as u64;
        }

        result
    }

    /// Get provider statistics
    pub async fn stats(&self) -> HybridProviderStats {
        let stats = self.stats.read().await;
        HybridProviderStats {
            local_calls: stats.local_calls,
            api_calls: stats.api_calls,
            local_failures: stats.local_failures,
            api_failures: stats.api_failures,
            local_avg_ms: stats
                .local_total_ms
                .checked_div(stats.local_calls)
                .unwrap_or(0),
            api_avg_ms: stats.api_total_ms.checked_div(stats.api_calls).unwrap_or(0),
        }
    }

    /// Check if local provider is available
    pub fn has_local(&self) -> bool {
        self.local_provider.is_some()
    }
}

#[async_trait]
impl EmbeddingProvider for HybridEmbeddingProvider {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        match &self.strategy {
            HybridStrategy::LocalFirst => {
                // Try local first
                if self.local_provider.is_some() {
                    match self.embed_with_local(text).await {
                        Ok(embedding) => return Ok(embedding),
                        Err(e) => {
                            tracing::warn!("Local embedding failed, falling back to API: {}", e);
                        }
                    }
                }
                // Fallback to API
                self.embed_with_api(text).await
            }

            HybridStrategy::ApiFirst => {
                // Try API first
                match self.embed_with_api(text).await {
                    Ok(embedding) => return Ok(embedding),
                    Err(e) => {
                        tracing::warn!("API embedding failed, falling back to local: {}", e);
                    }
                }
                // Fallback to local
                self.embed_with_local(text).await
            }

            HybridStrategy::Adaptive {
                local_max_length,
                local_timeout_ms,
            } => {
                // Use local for short queries, API for long/complex ones
                if text.len() <= *local_max_length && self.local_provider.is_some() {
                    let timeout = Duration::from_millis(*local_timeout_ms);
                    match tokio::time::timeout(timeout, self.embed_with_local(text)).await {
                        Ok(Ok(embedding)) => return Ok(embedding),
                        Ok(Err(e)) => {
                            tracing::debug!("Local embedding failed: {}", e);
                        }
                        Err(_) => {
                            tracing::debug!("Local embedding timed out");
                        }
                    }
                }
                self.embed_with_api(text).await
            }

            HybridStrategy::LoadBalance { local_weight } => {
                // Simple probabilistic load balancing
                let use_local =
                    rand::random::<f32>() < *local_weight && self.local_provider.is_some();

                if use_local {
                    match self.embed_with_local(text).await {
                        Ok(embedding) => return Ok(embedding),
                        Err(e) => {
                            tracing::debug!("Local embedding failed: {}", e);
                        }
                    }
                }
                self.embed_with_api(text).await
            }
        }
    }

    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Embedding>> {
        // For batches, prefer local provider for efficiency
        match &self.strategy {
            HybridStrategy::LocalFirst | HybridStrategy::Adaptive { .. } => {
                if self.local_provider.is_some() {
                    match self.embed_batch_with_local(texts).await {
                        Ok(embeddings) => return Ok(embeddings),
                        Err(e) => {
                            tracing::warn!("Local batch embedding failed: {}", e);
                        }
                    }
                }
                self.embed_batch_with_api(texts).await
            }
            HybridStrategy::ApiFirst => {
                match self.embed_batch_with_api(texts).await {
                    Ok(embeddings) => return Ok(embeddings),
                    Err(e) => {
                        tracing::warn!("API batch embedding failed: {}", e);
                    }
                }
                self.embed_batch_with_local(texts).await
            }
            HybridStrategy::LoadBalance { local_weight } => {
                let use_local =
                    rand::random::<f32>() < *local_weight && self.local_provider.is_some();
                if use_local {
                    match self.embed_batch_with_local(texts).await {
                        Ok(embeddings) => return Ok(embeddings),
                        Err(e) => {
                            tracing::debug!("Local batch embedding failed: {}", e);
                        }
                    }
                }
                self.embed_batch_with_api(texts).await
            }
        }
    }

    fn dimension(&self) -> usize {
        // Prefer local dimension if available
        if let Some(local) = &self.local_provider {
            local.dimension()
        } else {
            self.api_provider.dimension()
        }
    }

    fn name(&self) -> &str {
        "hybrid"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::cache::semantic::SimpleEmbeddingProvider;

    #[tokio::test]
    async fn test_api_only() {
        let api_provider = Arc::new(SimpleEmbeddingProvider::default());
        let hybrid = HybridEmbeddingProvider::api_only(api_provider);
        assert!(!hybrid.has_local());

        let embedding = hybrid.embed("test").await.unwrap();
        assert_eq!(embedding.len(), 384);
    }

    #[tokio::test]
    async fn test_stats() {
        let api_provider = Arc::new(SimpleEmbeddingProvider::default());
        let hybrid = HybridEmbeddingProvider::api_only(api_provider);

        let _ = hybrid.embed("test").await;
        let stats = hybrid.stats().await;
        assert_eq!(stats.api_calls, 1);
        assert_eq!(stats.local_calls, 0);
    }
}
