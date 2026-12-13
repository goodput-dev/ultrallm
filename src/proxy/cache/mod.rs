//! Caching layer for LLM responses
//!
//! The server builds one [`CacheManager`] from the resolved [`settings::CacheSettings`]
//! (LiteLLM's `litellm_settings.cache` / `cache_params`, or ultrallm's `caching:`
//! section). It serves exact-match caches (in-memory, Redis, disk, S3) and semantic caches
//! (in-memory, Redis Stack, Qdrant) whose prompt embeddings are computed through the
//! gateway's own router.
#![allow(dead_code)]

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

pub mod control;
pub mod disk;
pub mod key;
pub mod memory;
pub mod s3;
pub mod semantic;
pub mod semantic_store;
pub mod settings;
pub mod stream;

#[cfg(feature = "local-embeddings")]
pub mod local_embedding;
#[cfg(feature = "cache-qdrant")]
pub mod qdrant;
#[cfg(feature = "cache-redis")]
pub mod redis;
#[cfg(feature = "cache-redis")]
pub mod redis_semantic;

pub use control::CacheControl;
pub use disk::{DiskCache, DiskCacheConfig};
pub use key::CacheKeyGenerator;
pub use memory::MemoryCache;
pub use s3::{S3Cache, S3CacheConfig};
pub use semantic_store::{InMemorySemanticStore, RouterEmbedder, SemanticHit, SemanticStore};
pub use settings::CacheSettings;

#[cfg(feature = "cache-qdrant")]
pub use qdrant::QdrantSemanticStore;
#[cfg(feature = "cache-redis")]
pub use redis::RedisCache;
#[cfg(feature = "cache-redis")]
pub use redis_semantic::RedisSemanticStore;

#[allow(unused_imports)]
pub use semantic::{
    cosine_similarity, CohereEmbeddingProvider, Embedding, EmbeddingProvider,
    EmbeddingProviderFactory, OllamaEmbeddingProvider, OpenAIEmbeddingProvider, SemanticCache,
    SemanticCacheConfig, SemanticCacheEntry, SemanticCacheStatsReport, SimpleEmbeddingProvider,
    VoyageEmbeddingProvider,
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

/// One chat request, as seen by the cache.
pub struct ChatCacheRequest<'a> {
    /// Requested model (model group).
    pub model: &'a str,
    pub messages: &'a Value,
    /// Every request parameter (see `key::NON_KEY_PARAMS` for the ones left out of keys).
    pub params: &'a HashMap<String, Value>,
    /// The authenticated caller, for the cache partition.
    pub user: Option<&'a crate::proxy::auth::UserContext>,
    pub control: &'a CacheControl,
}

/// A cache hit.
#[derive(Debug, Clone)]
pub struct CacheHit {
    pub response: Arc<CachedResponse>,
    /// Key of the entry that was served.
    pub key: String,
    /// Similarity, for semantic hits.
    pub similarity: Option<f32>,
}

/// The outcome of a lookup, kept until the response is ready to be stored.
#[derive(Debug, Clone)]
pub struct CacheLookup {
    /// Key under which this request's response is (or would be) stored.
    pub key: String,
    pub hit: Option<CacheHit>,
    /// TTL for storing, in seconds.
    pub ttl: u64,
    /// Whether the response may be stored (`no-store` not set, embedding available).
    pub store_allowed: bool,
    semantic: Option<SemanticProbe>,
}

#[derive(Debug, Clone)]
struct SemanticProbe {
    scope: String,
    prompt: String,
    embedding: Option<Embedding>,
}

enum Backend {
    Exact(Arc<dyn Cache>),
    Semantic {
        store: Arc<dyn SemanticStore>,
        embedder: Arc<dyn EmbeddingProvider>,
        threshold: f32,
    },
}

/// The server's response cache.
pub struct CacheManager {
    settings: CacheSettings,
    key_generator: CacheKeyGenerator,
    backend: Backend,
}

impl CacheManager {
    /// Build the cache from resolved settings. Fails when the backend cannot be set up
    /// (unreachable Redis/Qdrant/S3, Redis without the search module, ...), so a
    /// misconfigured cache stops the server instead of leaving it silently uncached.
    pub async fn from_settings(
        settings: CacheSettings,
        router: Arc<crate::proxy::router::ModelRouter>,
    ) -> Result<Self> {
        use crate::proxy::cache::settings::{CacheKind, ExactBackend, SemanticBackend};

        let backend = match &settings.kind {
            CacheKind::Exact(ExactBackend::Local { max_entries }) => {
                Backend::Exact(Arc::new(MemoryCache::new(*max_entries)))
            }
            CacheKind::Exact(ExactBackend::Redis { url }) => {
                Backend::Exact(redis_cache(url).await?)
            }
            CacheKind::Exact(ExactBackend::Disk { dir }) => {
                let mut disk_config = DiskCacheConfig::default();
                if let Some(dir) = dir {
                    disk_config.base_dir = dir.into();
                }
                let disk = Arc::new(
                    DiskCache::new(&disk_config.base_dir, &disk_config.prefix)
                        .await
                        .map_err(|e| {
                            anyhow!("disk cache at {}: {e}", disk_config.base_dir.display())
                        })?,
                );
                if disk_config.cleanup_interval_secs > 0 {
                    disk.clone()
                        .start_cleanup_task(disk_config.cleanup_interval_secs);
                }
                Backend::Exact(disk)
            }
            CacheKind::Exact(ExactBackend::S3(config)) => {
                let s3 = S3Cache::new(config.clone());
                s3.check().await?;
                Backend::Exact(Arc::new(s3))
            }
            CacheKind::Semantic {
                backend,
                embedding_model,
                similarity_threshold,
            } => {
                let store: Arc<dyn SemanticStore> = match backend {
                    SemanticBackend::Local { max_entries } => {
                        Arc::new(InMemorySemanticStore::new(*max_entries))
                    }
                    SemanticBackend::Redis { url, index_name } => {
                        redis_semantic_store(url, index_name, settings.namespace.as_deref()).await?
                    }
                    SemanticBackend::Qdrant {
                        api_base,
                        api_key,
                        collection,
                        vector_size,
                    } => qdrant_store(api_base, api_key.clone(), collection, *vector_size).await?,
                };
                Backend::Semantic {
                    store,
                    embedder: Arc::new(RouterEmbedder::new(router, embedding_model.clone())),
                    threshold: *similarity_threshold,
                }
            }
        };

        Ok(Self {
            settings,
            key_generator: CacheKeyGenerator::new(),
            backend,
        })
    }

    /// A manager over any exact-match backend (tests and embedding).
    pub fn with_exact_backend(settings: CacheSettings, cache: Arc<dyn Cache>) -> Self {
        Self {
            settings,
            key_generator: CacheKeyGenerator::new(),
            backend: Backend::Exact(cache),
        }
    }

    /// A manager over any semantic store and embedder (tests and embedding).
    pub fn with_semantic_backend(
        settings: CacheSettings,
        store: Arc<dyn SemanticStore>,
        embedder: Arc<dyn EmbeddingProvider>,
        threshold: f32,
    ) -> Self {
        Self {
            settings,
            key_generator: CacheKeyGenerator::new(),
            backend: Backend::Semantic {
                store,
                embedder,
                threshold,
            },
        }
    }

    pub fn settings(&self) -> &CacheSettings {
        &self.settings
    }

    /// The configured cache type, e.g. `redis-semantic`.
    pub fn type_name(&self) -> &str {
        &self.settings.type_name
    }

    /// Get the cache key generator
    pub fn key_generator(&self) -> &CacheKeyGenerator {
        &self.key_generator
    }

    /// Look a chat request up. `None` means the cache is not used for this request
    /// (`mode: default_off` without opt-in, `use-cache: false`, too many messages).
    pub async fn lookup_chat(&self, req: ChatCacheRequest<'_>) -> Option<CacheLookup> {
        let s = &self.settings;
        if !req.control.enabled(s.default_on) {
            return None;
        }
        if let (Some(max), Some(arr)) = (s.max_messages, req.messages.as_array()) {
            if arr.len() > max {
                return None;
            }
        }
        let partition = key::caller_partition(req.user, s.exact_cache_scope);
        let namespace = req.control.namespace.as_deref().or(s.namespace.as_deref());
        let groups = (!s.caching_groups.is_empty()).then_some(&s.caching_groups);
        let ttl = req.control.ttl.unwrap_or(s.ttl);
        let base = self.key_generator.generate_chat_key_with_group(
            req.model,
            req.messages,
            req.params,
            groups,
        );
        let key = key::scope_key(&base, namespace, &partition);
        let fresh = |r: &CachedResponse| match req.control.s_maxage {
            Some(max_age) => (chrono::Utc::now() - r.cached_at).num_seconds() <= max_age as i64,
            None => true,
        };

        match &self.backend {
            Backend::Exact(cache) => {
                let hit = if req.control.no_cache {
                    None
                } else {
                    match cache.get(&key).await {
                        Ok(Some(r)) if fresh(r.as_ref()) => Some(CacheHit {
                            response: r,
                            key: key.clone(),
                            similarity: None,
                        }),
                        Ok(_) => None,
                        Err(e) => {
                            tracing::warn!("cache: lookup failed: {e}");
                            None
                        }
                    }
                };
                Some(CacheLookup {
                    key,
                    hit,
                    ttl,
                    store_allowed: !req.control.no_store,
                    semantic: None,
                })
            }
            Backend::Semantic {
                store,
                embedder,
                threshold,
            } => {
                let scope = self.key_generator.generate_semantic_scope(
                    req.model,
                    req.messages,
                    req.params,
                    groups,
                    namespace,
                    &partition,
                );
                let prompt = key::prompt_text(req.messages);
                if req.control.no_cache && req.control.no_store {
                    return Some(CacheLookup {
                        key,
                        hit: None,
                        ttl,
                        store_allowed: false,
                        semantic: None,
                    });
                }
                let embedding = match embedder.embed(&prompt).await {
                    Ok(e) => Some(e),
                    Err(e) => {
                        tracing::warn!(
                            "semantic cache: cannot embed the prompt ({e:#}); request bypasses the cache"
                        );
                        None
                    }
                };
                let hit = match (&embedding, req.control.no_cache) {
                    (Some(e), false) => match store.lookup(&scope, e, *threshold).await {
                        Ok(Some(h)) if fresh(&h.response) => Some(CacheHit {
                            response: Arc::new(h.response),
                            key: h.key,
                            similarity: Some(h.similarity),
                        }),
                        Ok(_) => None,
                        Err(e) => {
                            tracing::warn!("semantic cache: lookup failed: {e:#}");
                            None
                        }
                    },
                    _ => None,
                };
                Some(CacheLookup {
                    key,
                    hit,
                    ttl,
                    store_allowed: !req.control.no_store && embedding.is_some(),
                    semantic: Some(SemanticProbe {
                        scope,
                        prompt,
                        embedding,
                    }),
                })
            }
        }
    }

    /// Store a response for a lookup that missed. Errors are logged, not returned.
    pub async fn store_chat(&self, lookup: &CacheLookup, response: CachedResponse) {
        if !lookup.store_allowed || lookup.hit.is_some() {
            return;
        }
        let result = match (&self.backend, &lookup.semantic) {
            (Backend::Exact(cache), _) => cache.set(&lookup.key, response, lookup.ttl).await,
            (
                Backend::Semantic { store, .. },
                Some(SemanticProbe {
                    scope,
                    prompt,
                    embedding: Some(embedding),
                }),
            ) => {
                store
                    .store(scope, &lookup.key, prompt, embedding, &response, lookup.ttl)
                    .await
            }
            _ => Ok(()),
        };
        match result {
            Ok(()) => tracing::debug!("cache: stored {} (ttl {}s)", lookup.key, lookup.ttl),
            Err(e) => tracing::warn!("cache: storing {} failed: {e:#}", lookup.key),
        }
    }

    /// Delete an entry by the key returned in `x-litellm-cache-key`.
    pub async fn delete(&self, key: &str) -> Result<bool> {
        match &self.backend {
            Backend::Exact(cache) => {
                let existed = cache.exists(key).await.unwrap_or(true);
                cache.delete(key).await?;
                Ok(existed)
            }
            Backend::Semantic { store, .. } => store.delete(key).await,
        }
    }

    /// Check that the backend answers.
    pub async fn ping(&self) -> Result<()> {
        match &self.backend {
            Backend::Exact(cache) => cache.stats().await.map(|_| ()),
            Backend::Semantic { store, .. } => store.ping().await,
        }
    }

    /// Get a cached response (exact backends only).
    pub async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        match &self.backend {
            Backend::Exact(cache) => cache.get(key).await,
            Backend::Semantic { .. } => Ok(None),
        }
    }

    /// Set a cached response (exact backends only).
    pub async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        match &self.backend {
            Backend::Exact(cache) => cache.set(key, value, ttl).await,
            Backend::Semantic { .. } => Err(anyhow!("semantic caches store through store_chat")),
        }
    }

    /// Check if a key exists (exact backends only).
    pub async fn exists(&self, key: &str) -> Result<bool> {
        match &self.backend {
            Backend::Exact(cache) => cache.exists(key).await,
            Backend::Semantic { .. } => Ok(false),
        }
    }

    /// Get cache statistics (exact backends only).
    pub async fn stats(&self) -> Result<CacheStats> {
        match &self.backend {
            Backend::Exact(cache) => cache.stats().await,
            Backend::Semantic { .. } => Ok(CacheStats {
                hits: 0,
                misses: 0,
                size: 0,
                hit_rate: 0.0,
            }),
        }
    }

    /// Close the cache (cleanup resources)
    pub async fn close(&self) -> Result<()> {
        Ok(())
    }
}

#[cfg(feature = "cache-redis")]
async fn redis_cache(url: &str) -> Result<Arc<dyn Cache>> {
    let cache = RedisCache::new(url)
        .await
        .map_err(|e| anyhow!("Redis cache at {}: {e:#}", redact_url(url)))?;
    Ok(Arc::new(cache))
}

#[cfg(not(feature = "cache-redis"))]
async fn redis_cache(_url: &str) -> Result<Arc<dyn Cache>> {
    Err(anyhow!(
        "this build has no Redis support (Cargo feature cache-redis)"
    ))
}

#[cfg(feature = "cache-redis")]
async fn redis_semantic_store(
    url: &str,
    index_name: &str,
    namespace: Option<&str>,
) -> Result<Arc<dyn SemanticStore>> {
    let prefix = format!("{}:semantic:", namespace.unwrap_or("ultrallm"));
    let store = RedisSemanticStore::connect(url, index_name, &prefix)
        .await
        .map_err(|e| anyhow!("Redis semantic cache at {}: {e:#}", redact_url(url)))?;
    Ok(Arc::new(store))
}

#[cfg(not(feature = "cache-redis"))]
async fn redis_semantic_store(
    _url: &str,
    _index_name: &str,
    _namespace: Option<&str>,
) -> Result<Arc<dyn SemanticStore>> {
    Err(anyhow!(
        "this build has no Redis support (Cargo feature cache-redis)"
    ))
}

#[cfg(feature = "cache-qdrant")]
async fn qdrant_store(
    api_base: &str,
    api_key: Option<String>,
    collection: &str,
    vector_size: Option<usize>,
) -> Result<Arc<dyn SemanticStore>> {
    let store = QdrantSemanticStore::new(api_base, api_key, collection, vector_size)?;
    store
        .ping()
        .await
        .map_err(|e| anyhow!("Qdrant semantic cache at {api_base}: {e:#}"))?;
    Ok(Arc::new(store))
}

#[cfg(not(feature = "cache-qdrant"))]
async fn qdrant_store(
    _api_base: &str,
    _api_key: Option<String>,
    _collection: &str,
    _vector_size: Option<usize>,
) -> Result<Arc<dyn SemanticStore>> {
    Err(anyhow!(
        "this build has no Qdrant support (Cargo feature cache-qdrant)"
    ))
}

/// A URL with its password hidden, for logs and errors.
fn redact_url(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(mut u) if u.password().is_some() => {
            let _ = u.set_password(Some("***"));
            u.to_string()
        }
        _ => url.to_string(),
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
