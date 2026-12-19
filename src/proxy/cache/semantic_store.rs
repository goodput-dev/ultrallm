//! Vector stores for the server's semantic cache, and the embedder that computes
//! prompt embeddings through the gateway's own router.
//!
//! Every entry carries a *scope* (see `CacheKeyGenerator::generate_semantic_scope`):
//! a digest of everything that must match exactly (model, parameters, message structure,
//! namespace, caller). A lookup only compares prompts within its own scope.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use super::semantic::{cosine_similarity, Embedding, EmbeddingProvider};
use super::CachedResponse;
use crate::proxy::router::ModelRouter;

/// A semantic cache hit.
#[derive(Debug, Clone)]
pub struct SemanticHit {
    /// Key of the stored entry.
    pub key: String,
    /// Cosine similarity between the stored and the requested prompt.
    pub similarity: f32,
    pub response: CachedResponse,
}

/// A vector store usable by the semantic cache.
#[async_trait]
pub trait SemanticStore: Send + Sync {
    /// Best entry in `scope` whose similarity to `embedding` is at least `threshold`.
    async fn lookup(
        &self,
        scope: &str,
        embedding: &[f32],
        threshold: f32,
    ) -> Result<Option<SemanticHit>>;

    /// Store an entry (replacing one with the same key).
    #[allow(clippy::too_many_arguments)]
    async fn store(
        &self,
        scope: &str,
        key: &str,
        prompt: &str,
        embedding: &[f32],
        response: &CachedResponse,
        ttl: u64,
    ) -> Result<()>;

    /// Delete an entry by key. Returns whether it existed (when the store can tell).
    async fn delete(&self, key: &str) -> Result<bool>;

    /// Check that the store is reachable.
    async fn ping(&self) -> Result<()>;
}

// ---------------------------------------------------------------------------------------
// In-memory store
// ---------------------------------------------------------------------------------------

struct MemoryEntry {
    scope: String,
    key: String,
    embedding: Embedding,
    response: CachedResponse,
    expires_at: Instant,
}

/// In-process semantic store: a bounded list scanned linearly within a scope. Meant for
/// single-instance deployments and tests.
pub struct InMemorySemanticStore {
    entries: Mutex<VecDeque<MemoryEntry>>,
    max_entries: usize,
}

impl InMemorySemanticStore {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Mutex::new(VecDeque::new()),
            max_entries: max_entries.max(1),
        }
    }
}

#[async_trait]
impl SemanticStore for InMemorySemanticStore {
    async fn lookup(
        &self,
        scope: &str,
        embedding: &[f32],
        threshold: f32,
    ) -> Result<Option<SemanticHit>> {
        let now = Instant::now();
        let mut entries = self.entries.lock().await;
        entries.retain(|e| e.expires_at > now);
        let query: Embedding = embedding.to_vec();
        let best = entries
            .iter()
            .filter(|e| e.scope == scope)
            .map(|e| (e, cosine_similarity(&query, &e.embedding)))
            .filter(|(_, sim)| *sim >= threshold)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        Ok(best.map(|(e, similarity)| SemanticHit {
            key: e.key.clone(),
            similarity,
            response: e.response.clone(),
        }))
    }

    async fn store(
        &self,
        scope: &str,
        key: &str,
        _prompt: &str,
        embedding: &[f32],
        response: &CachedResponse,
        ttl: u64,
    ) -> Result<()> {
        let mut entries = self.entries.lock().await;
        entries.retain(|e| e.key != key);
        while entries.len() >= self.max_entries {
            entries.pop_front();
        }
        entries.push_back(MemoryEntry {
            scope: scope.to_string(),
            key: key.to_string(),
            embedding: embedding.to_vec(),
            response: response.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl),
        });
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<bool> {
        let mut entries = self.entries.lock().await;
        let before = entries.len();
        entries.retain(|e| e.key != key);
        Ok(entries.len() != before)
    }

    async fn ping(&self) -> Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------
// Embeddings through the router
// ---------------------------------------------------------------------------------------

/// Embeds prompts by sending an embeddings request for `model` (a model group in
/// `model_list`) through the gateway's router, with its retries and fallbacks.
pub struct RouterEmbedder {
    router: Arc<ModelRouter>,
    model: String,
    timeout: Duration,
}

impl RouterEmbedder {
    pub fn new(router: Arc<ModelRouter>, model: String) -> Self {
        Self {
            router,
            model,
            timeout: Duration::from_secs(30),
        }
    }
}

/// Pull the first vector out of an OpenAI-shaped embeddings response.
pub fn first_embedding(response: &Value) -> Result<Embedding> {
    let vector = response
        .get("data")
        .and_then(|d| d.get(0))
        .and_then(|d| d.get("embedding"))
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("embeddings response has no data[0].embedding array"))?;
    let embedding: Embedding = vector
        .iter()
        .map(|v| v.as_f64().map(|f| f as f32))
        .collect::<Option<_>>()
        .ok_or_else(|| anyhow!("embedding contains a non-number"))?;
    if embedding.is_empty() {
        return Err(anyhow!("embedding is empty"));
    }
    Ok(embedding)
}

#[async_trait]
impl EmbeddingProvider for RouterEmbedder {
    async fn embed(&self, text: &str) -> Result<Embedding> {
        let input = json!([text]);
        let call = self
            .router
            .execute_with_retries(&self.model, None, |provider| {
                let input = input.clone();
                async move { provider.embedding(input, HashMap::new()).await }
            });
        let (response, _route) = tokio::time::timeout(self.timeout, call)
            .await
            .map_err(|_| anyhow!("embedding request to {} timed out", self.model))?
            .with_context(|| format!("embedding request to {} failed", self.model))?;
        first_embedding(&response)
    }

    /// One embeddings request for all `texts`.
    async fn embed_batch(&self, texts: &[String]) -> Result<Vec<Embedding>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let input = json!(texts);
        let call = self
            .router
            .execute_with_retries(&self.model, None, |provider| {
                let input = input.clone();
                async move { provider.embedding(input, HashMap::new()).await }
            });
        let (response, _route) = tokio::time::timeout(self.timeout, call)
            .await
            .map_err(|_| anyhow!("embedding request to {} timed out", self.model))?
            .with_context(|| format!("embedding request to {} failed", self.model))?;
        let mut rows: Vec<(usize, Embedding)> = Vec::with_capacity(texts.len());
        for (pos, item) in response
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("embeddings response has no data array"))?
            .iter()
            .enumerate()
        {
            let index = item
                .get("index")
                .and_then(Value::as_u64)
                .map(|i| i as usize)
                .unwrap_or(pos);
            rows.push((index, first_embedding(&json!({"data": [item]}))?));
        }
        rows.sort_by_key(|(i, _)| *i);
        if rows.len() != texts.len() {
            return Err(anyhow!(
                "embeddings response has {} vectors for {} inputs",
                rows.len(),
                texts.len()
            ));
        }
        Ok(rows.into_iter().map(|(_, e)| e).collect())
    }

    fn dimension(&self) -> usize {
        0
    }

    fn name(&self) -> &str {
        &self.model
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(text: &str) -> CachedResponse {
        CachedResponse {
            response: json!({"choices": [{"message": {"content": text}}]}),
            cached_at: chrono::Utc::now(),
            model: "m".into(),
            provider: "p".into(),
            cost: None,
            tokens: None,
        }
    }

    #[tokio::test]
    async fn memory_store_respects_scope_threshold_and_delete() {
        let store = InMemorySemanticStore::new(10);
        store
            .store("s1", "k1", "p", &[1.0, 0.0], &response("a"), 60)
            .await
            .unwrap();
        store
            .store("s2", "k2", "p", &[1.0, 0.0], &response("b"), 60)
            .await
            .unwrap();

        let hit = store.lookup("s1", &[0.9, 0.1], 0.9).await.unwrap().unwrap();
        assert_eq!(hit.key, "k1");
        assert!(hit.similarity > 0.9);
        assert!(store
            .lookup("s1", &[0.0, 1.0], 0.9)
            .await
            .unwrap()
            .is_none());
        assert!(store
            .lookup("s3", &[1.0, 0.0], 0.5)
            .await
            .unwrap()
            .is_none());

        assert!(store.delete("k1").await.unwrap());
        assert!(store
            .lookup("s1", &[1.0, 0.0], 0.5)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn memory_store_evicts_oldest_and_expires() {
        let store = InMemorySemanticStore::new(1);
        store
            .store("s", "k1", "p", &[1.0], &response("a"), 60)
            .await
            .unwrap();
        store
            .store("s", "k2", "p", &[1.0], &response("b"), 0)
            .await
            .unwrap();
        // k1 was evicted for k2, and k2 expired immediately.
        assert!(store.lookup("s", &[1.0], 0.5).await.unwrap().is_none());
    }

    #[test]
    fn first_embedding_parses_openai_shape() {
        let v = json!({"data": [{"embedding": [0.5, -1, 2.25]}]});
        assert_eq!(first_embedding(&v).unwrap(), vec![0.5, -1.0, 2.25]);
        assert!(first_embedding(&json!({"data": []})).is_err());
    }
}
