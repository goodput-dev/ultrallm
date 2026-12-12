//! Cache settings resolved from the proxy config.
//!
//! Two config shapes are accepted:
//!
//! - LiteLLM's `litellm_settings.cache: true` with `litellm_settings.cache_params`
//!   (<https://docs.litellm.ai/docs/proxy/caching>).
//! - ultrallm's own `caching:` section.
//!
//! When both are present, `litellm_settings` wins and a warning says so. Invalid settings
//! (an unknown cache type, a semantic cache without a usable embedding model, S3 without a
//! bucket or credentials, ...) are errors, so the server refuses to start instead of
//! running uncached.

use anyhow::{anyhow, bail, Result};
use std::collections::{BTreeSet, HashMap};

use super::s3::S3CacheConfig;
use crate::proxy::config::{CacheParams, CachingConfig, ProxyConfig};

/// TTL used when the config names none, in seconds.
pub const DEFAULT_TTL_SECS: u64 = 300;
/// Entry cap of the in-memory backends when the config names none.
pub const DEFAULT_MAX_ENTRIES: usize = 1000;
/// Similarity threshold for ultrallm's `caching.semantic_caching` when none is given.
pub const DEFAULT_SIMILARITY_THRESHOLD: f32 = 0.8;
/// Embedding model LiteLLM uses when `*_semantic_cache_embedding_model` is not set.
pub const LITELLM_DEFAULT_EMBEDDING_MODEL: &str = "text-embedding-ada-002";
/// Default RediSearch index for the Redis semantic cache.
pub const DEFAULT_REDIS_SEMANTIC_INDEX: &str = "ultrallm_semantic_cache";

/// LiteLLM call types that map to ultrallm's chat completions endpoint.
const CHAT_CALL_TYPES: &[&str] = &["completion", "acompletion"];

/// Caller identity that partitions the exact cache (LiteLLM's `exact_cache_scope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExactCacheScope {
    /// Per API key (and its user, team and organisation). LiteLLM's default.
    Key,
    /// Per team when the caller belongs to one, otherwise per key.
    Team,
}

/// Storage for exact-match caching.
#[derive(Debug, Clone)]
pub enum ExactBackend {
    Local { max_entries: usize },
    Redis { url: String },
    Disk { dir: Option<String> },
    S3(S3CacheConfig),
}

/// Storage for semantic (similarity) caching.
#[derive(Debug, Clone)]
pub enum SemanticBackend {
    /// In-process vectors (ultrallm `caching: {cache_type: memory, semantic_caching: true}`).
    Local { max_entries: usize },
    /// Redis Stack (RediSearch vector index).
    Redis { url: String, index_name: String },
    /// Qdrant over its REST API.
    Qdrant {
        api_base: String,
        api_key: Option<String>,
        collection: String,
        vector_size: Option<usize>,
    },
}

/// Exact or semantic caching.
#[derive(Debug, Clone)]
pub enum CacheKind {
    Exact(ExactBackend),
    Semantic {
        backend: SemanticBackend,
        /// Model group (a `model_name` in `model_list`) used to embed prompts.
        embedding_model: String,
        similarity_threshold: f32,
    },
}

/// Where the settings came from (for logs and `/cache/ping`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheConfigSource {
    LiteLLMSettings,
    Caching,
}

/// Fully resolved cache settings.
#[derive(Debug, Clone)]
pub struct CacheSettings {
    pub kind: CacheKind,
    /// The configured type name, e.g. `redis-semantic` or `memory`.
    pub type_name: String,
    pub source: CacheConfigSource,
    pub ttl: u64,
    pub namespace: Option<String>,
    /// `mode: default_on` (true) or `default_off` (false).
    pub default_on: bool,
    pub exact_cache_scope: ExactCacheScope,
    pub max_messages: Option<usize>,
    /// `router_settings.caching_groups`: model name -> shared group name.
    pub caching_groups: HashMap<String, String>,
}

impl CacheSettings {
    pub fn is_semantic(&self) -> bool {
        matches!(self.kind, CacheKind::Semantic { .. })
    }
}

/// Resolve the cache settings. `Ok(None)` means caching is off.
pub fn resolve(config: &ProxyConfig) -> Result<Option<CacheSettings>> {
    let litellm = config.litellm_settings.as_ref();
    let enabled = litellm.and_then(|l| l.cache).unwrap_or(false);
    let params = litellm.and_then(|l| l.cache_params.clone());

    let settings = if enabled {
        if config.caching.is_some() {
            tracing::warn!(
                "cache: both litellm_settings.cache and the `caching:` section are set; \
                 using litellm_settings.cache_params and ignoring `caching:`"
            );
        }
        from_cache_params(params.unwrap_or_default(), config)?
    } else {
        if params.is_some() {
            tracing::warn!(
                "cache: litellm_settings.cache_params is set but litellm_settings.cache is not \
                 true, so cache_params is ignored"
            );
        }
        match &config.caching {
            Some(caching) => from_caching(caching, config)?,
            None => None,
        }
    };

    if let Some(s) = &settings {
        tracing::info!(
            "cache: {} ({}), ttl {}s{}",
            s.type_name,
            match s.source {
                CacheConfigSource::LiteLLMSettings => "litellm_settings.cache_params",
                CacheConfigSource::Caching => "caching",
            },
            s.ttl,
            s.namespace
                .as_deref()
                .map(|n| format!(", namespace {n}"))
                .unwrap_or_default()
        );
    }
    Ok(settings)
}

fn caching_groups(config: &ProxyConfig) -> HashMap<String, String> {
    config
        .router_settings
        .as_ref()
        .and_then(|r| r.caching_groups.clone())
        .unwrap_or_default()
}

/// Check that the embedding model is a model group the router can serve.
fn check_embedding_model(config: &ProxyConfig, model: &str, setting: &str) -> Result<()> {
    if config.model_list.iter().any(|m| m.model_name == model) {
        Ok(())
    } else {
        Err(anyhow!(
            "cache: {setting} is `{model}`, which is not a model_name in model_list. \
             Semantic caching embeds prompts through the gateway's own router, so add an \
             embedding deployment with that model_name (or set {setting} to one)"
        ))
    }
}

fn check_threshold(value: f64, setting: &str) -> Result<f32> {
    if (0.0..=1.0).contains(&value) {
        Ok(value as f32)
    } else {
        Err(anyhow!(
            "cache: {setting} must be between 0 and 1, got {value}"
        ))
    }
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Build a Redis URL from cache_params, then `REDIS_URL`, then `REDIS_HOST`/`REDIS_PORT`/
/// `REDIS_PASSWORD`/`REDIS_USERNAME`.
fn redis_url(params: &CacheParams) -> Result<String> {
    if let Some(url) = params.url.as_deref().filter(|u| !u.is_empty()) {
        return Ok(url.to_string());
    }
    let host = params.host.clone().or_else(|| env_nonempty("REDIS_HOST"));
    let Some(host) = host else {
        if let Some(url) = env_nonempty("REDIS_URL") {
            return Ok(url);
        }
        bail!(
            "cache: a Redis cache needs cache_params.host (or url), or the REDIS_URL / \
             REDIS_HOST environment variables"
        );
    };
    let port = match params.port {
        Some(p) => p,
        None => match env_nonempty("REDIS_PORT") {
            Some(p) => p
                .parse()
                .map_err(|_| anyhow!("cache: REDIS_PORT is not a number: {p:?}"))?,
            None => 6379,
        },
    };
    let password = params
        .password
        .clone()
        .or_else(|| env_nonempty("REDIS_PASSWORD"));
    let username = params
        .username
        .clone()
        .or_else(|| env_nonempty("REDIS_USERNAME"));
    let scheme = if params.ssl.unwrap_or(false) {
        "rediss"
    } else {
        "redis"
    };
    let auth = match (username, password) {
        (Some(u), Some(p)) => format!("{}:{}@", url_escape(&u), url_escape(&p)),
        (None, Some(p)) => format!(":{}@", url_escape(&p)),
        (Some(u), None) => format!("{}@", url_escape(&u)),
        (None, None) => String::new(),
    };
    Ok(format!("{scheme}://{auth}{host}:{port}"))
}

fn url_escape(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Keys of `cache_params` that are accepted but do nothing in ultrallm.
fn warn_ignored_params(params: &CacheParams) {
    if params.other.is_empty() {
        return;
    }
    let keys: BTreeSet<&str> = params
        .other
        .iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, _)| k.as_str())
        .collect();
    if !keys.is_empty() {
        tracing::warn!(
            "cache: cache_params keys not supported by ultrallm are ignored: {}",
            keys.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
}

fn from_cache_params(params: CacheParams, config: &ProxyConfig) -> Result<Option<CacheSettings>> {
    warn_ignored_params(&params);

    let type_name = params
        .cache_type
        .clone()
        .unwrap_or_else(|| "local".to_string())
        .trim()
        .to_ascii_lowercase()
        .replace('_', "-");

    match &params.supported_call_types {
        Some(types) => {
            if !types.iter().any(|t| CHAT_CALL_TYPES.contains(&t.as_str())) {
                tracing::warn!(
                    "cache: cache_params.supported_call_types ({}) does not include completion or \
                     acompletion. ultrallm caches chat completions only, so nothing will be cached",
                    types.join(", ")
                );
                return Ok(None);
            }
            let others: Vec<&str> = types
                .iter()
                .map(String::as_str)
                .filter(|t| !CHAT_CALL_TYPES.contains(t))
                .collect();
            if !others.is_empty() {
                tracing::warn!(
                    "cache: ultrallm caches chat completions only; these supported_call_types are \
                     not cached: {}",
                    others.join(", ")
                );
            }
        }
        None => tracing::warn!(
            "cache: ultrallm caches /v1/chat/completions only (LiteLLM also caches embeddings, \
             text completions and other call types)"
        ),
    }

    let default_on = match params.mode.as_deref() {
        None | Some("default_on") => true,
        Some("default_off") => false,
        Some(other) => {
            bail!("cache: cache_params.mode must be default_on or default_off, got {other:?}")
        }
    };
    let exact_cache_scope = match params.exact_cache_scope.as_deref() {
        None | Some("key") => ExactCacheScope::Key,
        Some("team") => ExactCacheScope::Team,
        Some(other) => {
            bail!("cache: cache_params.exact_cache_scope must be key or team, got {other:?}")
        }
    };

    let semantic_threshold = |setting: &str| -> Result<f32> {
        match params.similarity_threshold {
            Some(t) => check_threshold(t, "cache_params.similarity_threshold"),
            None => Err(anyhow!(
                "cache: cache_params.similarity_threshold is required for {setting}"
            )),
        }
    };

    let (kind, ttl) = match type_name.as_str() {
        "local" | "memory" | "in-memory" => (
            CacheKind::Exact(ExactBackend::Local {
                max_entries: DEFAULT_MAX_ENTRIES,
            }),
            params.default_in_memory_ttl.or(params.ttl),
        ),
        "redis" => (
            CacheKind::Exact(ExactBackend::Redis {
                url: redis_url(&params)?,
            }),
            params.default_in_redis_ttl.or(params.ttl),
        ),
        "disk" => (
            CacheKind::Exact(ExactBackend::Disk {
                dir: params.disk_cache_dir.clone(),
            }),
            params.ttl,
        ),
        "s3" => (
            CacheKind::Exact(ExactBackend::S3(s3_config(&params)?)),
            params.ttl,
        ),
        "redis-semantic" => {
            let model = params
                .redis_semantic_cache_embedding_model
                .clone()
                .unwrap_or_else(|| LITELLM_DEFAULT_EMBEDDING_MODEL.to_string());
            check_embedding_model(
                config,
                &model,
                "cache_params.redis_semantic_cache_embedding_model",
            )?;
            (
                CacheKind::Semantic {
                    backend: SemanticBackend::Redis {
                        url: redis_url(&params)?,
                        index_name: params
                            .redis_semantic_cache_index_name
                            .clone()
                            .unwrap_or_else(|| DEFAULT_REDIS_SEMANTIC_INDEX.to_string()),
                    },
                    embedding_model: model,
                    similarity_threshold: semantic_threshold("type redis-semantic")?,
                },
                params.default_in_redis_ttl.or(params.ttl),
            )
        }
        "qdrant-semantic" => {
            let model = params
                .qdrant_semantic_cache_embedding_model
                .clone()
                .unwrap_or_else(|| LITELLM_DEFAULT_EMBEDDING_MODEL.to_string());
            check_embedding_model(
                config,
                &model,
                "cache_params.qdrant_semantic_cache_embedding_model",
            )?;
            let api_base = params
                .qdrant_api_base
                .clone()
                .or_else(|| env_nonempty("QDRANT_API_BASE"))
                .or_else(|| env_nonempty("QDRANT_URL"))
                .ok_or_else(|| {
                    anyhow!(
                        "cache: type qdrant-semantic needs cache_params.qdrant_api_base \
                         (or the QDRANT_API_BASE environment variable)"
                    )
                })?;
            let collection = params.qdrant_collection_name.clone().ok_or_else(|| {
                anyhow!("cache: type qdrant-semantic needs cache_params.qdrant_collection_name")
            })?;
            (
                CacheKind::Semantic {
                    backend: SemanticBackend::Qdrant {
                        api_base: api_base.trim_end_matches('/').to_string(),
                        api_key: params
                            .qdrant_api_key
                            .clone()
                            .or_else(|| env_nonempty("QDRANT_API_KEY")),
                        collection,
                        vector_size: params.qdrant_semantic_cache_vector_size.map(|v| v as usize),
                    },
                    embedding_model: model,
                    similarity_threshold: semantic_threshold("type qdrant-semantic")?,
                },
                params.ttl,
            )
        }
        "valkey-semantic" | "gcs" | "azure-blob" => bail!(
            "cache: cache_params.type {type_name} is not supported by ultrallm (supported: local, \
             redis, redis-semantic, qdrant-semantic, s3, disk)"
        ),
        other => bail!(
            "cache: unknown cache_params.type {other:?} (supported: local, redis, redis-semantic, \
             qdrant-semantic, s3, disk)"
        ),
    };

    Ok(Some(CacheSettings {
        kind,
        type_name,
        source: CacheConfigSource::LiteLLMSettings,
        ttl: ttl.unwrap_or(DEFAULT_TTL_SECS),
        namespace: params.namespace.clone().filter(|n| !n.is_empty()),
        default_on,
        exact_cache_scope,
        max_messages: params.max_messages.map(|m| m as usize),
        caching_groups: caching_groups(config),
    }))
}

fn s3_config(params: &CacheParams) -> Result<S3CacheConfig> {
    let bucket = params
        .s3_bucket_name
        .clone()
        .filter(|b| !b.is_empty())
        .ok_or_else(|| anyhow!("cache: type s3 needs cache_params.s3_bucket_name"))?;
    let access_key_id = params
        .s3_aws_access_key_id
        .clone()
        .or_else(|| env_nonempty("AWS_ACCESS_KEY_ID"));
    let secret_access_key = params
        .s3_aws_secret_access_key
        .clone()
        .or_else(|| env_nonempty("AWS_SECRET_ACCESS_KEY"));
    let (Some(access_key_id), Some(secret_access_key)) = (access_key_id, secret_access_key) else {
        bail!(
            "cache: type s3 needs static credentials: cache_params.s3_aws_access_key_id and \
             s3_aws_secret_access_key, or AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY. ultrallm \
             does not read instance profiles, SSO or ~/.aws config for the S3 cache"
        );
    };
    let region = params
        .s3_region_name
        .clone()
        .or_else(|| env_nonempty("AWS_REGION"))
        .or_else(|| env_nonempty("AWS_DEFAULT_REGION"))
        .unwrap_or_else(|| "us-east-1".to_string());
    Ok(S3CacheConfig {
        bucket,
        prefix: params
            .s3_path
            .clone()
            .unwrap_or_default()
            .trim_matches('/')
            .to_string(),
        region,
        endpoint_url: params
            .s3_endpoint_url
            .clone()
            .map(|e| e.trim_end_matches('/').to_string()),
        access_key_id,
        secret_access_key,
        session_token: params
            .s3_aws_session_token
            .clone()
            .or_else(|| env_nonempty("AWS_SESSION_TOKEN")),
    })
}

fn from_caching(caching: &CachingConfig, config: &ProxyConfig) -> Result<Option<CacheSettings>> {
    let type_name = caching.cache_type.trim().to_ascii_lowercase();
    let max_entries = caching.max_entries.unwrap_or(DEFAULT_MAX_ENTRIES);
    let semantic = caching.semantic_caching.unwrap_or(false);

    let redis = || -> Result<String> {
        caching
            .redis
            .as_ref()
            .map(|r| r.url.clone())
            .or_else(|| env_nonempty("REDIS_URL"))
            .ok_or_else(|| {
                anyhow!("cache: caching.cache_type redis needs caching.redis.url (or REDIS_URL)")
            })
    };

    let kind = match (type_name.as_str(), semantic) {
        ("none" | "disabled" | "off" | "", _) => {
            tracing::info!("cache: caching.cache_type is {type_name:?}; caching is off");
            return Ok(None);
        }
        ("memory" | "local", false) => CacheKind::Exact(ExactBackend::Local { max_entries }),
        ("redis", false) => CacheKind::Exact(ExactBackend::Redis { url: redis()? }),
        ("disk", false) => CacheKind::Exact(ExactBackend::Disk {
            dir: caching.disk_cache_dir.clone(),
        }),
        ("memory" | "local" | "redis", true) => {
            let model = caching.embedding_model.clone().ok_or_else(|| {
                anyhow!("cache: caching.semantic_caching needs caching.embedding_model")
            })?;
            check_embedding_model(config, &model, "caching.embedding_model")?;
            let backend = if type_name == "redis" {
                SemanticBackend::Redis {
                    url: redis()?,
                    index_name: DEFAULT_REDIS_SEMANTIC_INDEX.to_string(),
                }
            } else {
                SemanticBackend::Local { max_entries }
            };
            CacheKind::Semantic {
                backend,
                embedding_model: model,
                similarity_threshold: match caching.similarity_threshold {
                    Some(t) => check_threshold(t, "caching.similarity_threshold")?,
                    None => DEFAULT_SIMILARITY_THRESHOLD,
                },
            }
        }
        ("disk", true) => {
            bail!("cache: caching.semantic_caching works with cache_type memory or redis, not disk")
        }
        ("s3", _) => bail!(
            "cache: configure the S3 cache with litellm_settings.cache: true and \
             cache_params: {{type: s3, s3_bucket_name: ...}}"
        ),
        ("qdrant", _) => bail!(
            "cache: configure the Qdrant cache with litellm_settings.cache: true and \
             cache_params: {{type: qdrant-semantic, qdrant_api_base: ..., ...}}"
        ),
        (other, _) => bail!(
            "cache: unknown caching.cache_type {other:?} (supported: memory, redis, disk, none)"
        ),
    };

    Ok(Some(CacheSettings {
        kind,
        type_name: if semantic {
            format!("{type_name}-semantic")
        } else {
            type_name
        },
        source: CacheConfigSource::Caching,
        ttl: caching.default_ttl.unwrap_or(DEFAULT_TTL_SECS),
        namespace: caching.namespace.clone().filter(|n| !n.is_empty()),
        default_on: true,
        exact_cache_scope: ExactCacheScope::Key,
        max_messages: None,
        caching_groups: caching_groups(config),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(yaml: &str) -> ProxyConfig {
        ProxyConfig::from_yaml(yaml).expect("config parses")
    }

    const EMBED_MODEL: &str = "model_list:\n  - model_name: chat\n    litellm_params:\n      model: openai/gpt-4o-mini\n  - model_name: embed\n    litellm_params:\n      model: openai/text-embedding-3-small\n";

    #[test]
    fn no_cache_sections_means_off() {
        assert!(resolve(&config(EMBED_MODEL)).unwrap().is_none());
    }

    #[test]
    fn litellm_local_defaults() {
        let s = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n"
        )))
        .unwrap()
        .unwrap();
        assert!(matches!(
            s.kind,
            CacheKind::Exact(ExactBackend::Local { .. })
        ));
        assert_eq!(s.ttl, DEFAULT_TTL_SECS);
        assert!(s.default_on);
        assert_eq!(s.exact_cache_scope, ExactCacheScope::Key);
    }

    #[test]
    fn litellm_redis_from_host_port_password() {
        let s = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: redis\n    host: cache.internal\n    port: \"6380\"\n    password: p@ss\n    namespace: team-a\n    ttl: 60\n    mode: default_off\n    exact_cache_scope: team\n"
        )))
        .unwrap()
        .unwrap();
        match &s.kind {
            CacheKind::Exact(ExactBackend::Redis { url }) => {
                assert_eq!(url, "redis://:p%40ss@cache.internal:6380")
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(s.ttl, 60);
        assert_eq!(s.namespace.as_deref(), Some("team-a"));
        assert!(!s.default_on);
        assert_eq!(s.exact_cache_scope, ExactCacheScope::Team);
    }

    #[test]
    fn cache_params_ignored_without_cache_true() {
        let s = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache_params:\n    type: redis\n"
        )))
        .unwrap();
        assert!(s.is_none());
    }

    #[test]
    fn redis_semantic_needs_threshold_and_known_embedding_model() {
        let missing_model = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: redis-semantic\n    host: localhost\n    similarity_threshold: 0.9\n    redis_semantic_cache_embedding_model: nope\n"
        )));
        assert!(missing_model
            .unwrap_err()
            .to_string()
            .contains("not a model_name in model_list"));

        let missing_threshold = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: redis-semantic\n    host: localhost\n    redis_semantic_cache_embedding_model: embed\n"
        )));
        assert!(missing_threshold
            .unwrap_err()
            .to_string()
            .contains("similarity_threshold"));

        let ok = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: redis-semantic\n    host: localhost\n    similarity_threshold: 0.9\n    redis_semantic_cache_embedding_model: embed\n"
        )))
        .unwrap()
        .unwrap();
        match ok.kind {
            CacheKind::Semantic {
                embedding_model,
                similarity_threshold,
                backend: SemanticBackend::Redis { index_name, .. },
            } => {
                assert_eq!(embedding_model, "embed");
                assert!((similarity_threshold - 0.9).abs() < 1e-6);
                assert_eq!(index_name, DEFAULT_REDIS_SEMANTIC_INDEX);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn qdrant_semantic_settings() {
        let s = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: qdrant-semantic\n    qdrant_api_base: http://qdrant:6333/\n    qdrant_collection_name: llm-cache\n    qdrant_semantic_cache_embedding_model: embed\n    similarity_threshold: 0.75\n"
        )))
        .unwrap()
        .unwrap();
        match s.kind {
            CacheKind::Semantic {
                backend:
                    SemanticBackend::Qdrant {
                        api_base,
                        collection,
                        ..
                    },
                ..
            } => {
                assert_eq!(api_base, "http://qdrant:6333");
                assert_eq!(collection, "llm-cache");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn s3_needs_bucket_and_credentials() {
        let no_bucket = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: s3\n"
        )));
        assert!(no_bucket
            .unwrap_err()
            .to_string()
            .contains("s3_bucket_name"));

        let s = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: s3\n    s3_bucket_name: b\n    s3_region_name: eu-west-1\n    s3_endpoint_url: http://minio:9000/\n    s3_aws_access_key_id: AKIDEXAMPLE\n    s3_aws_secret_access_key: notasecret\n    s3_path: /llm/cache/\n"
        )))
        .unwrap()
        .unwrap();
        match s.kind {
            CacheKind::Exact(ExactBackend::S3(c)) => {
                assert_eq!(c.bucket, "b");
                assert_eq!(c.region, "eu-west-1");
                assert_eq!(c.endpoint_url.as_deref(), Some("http://minio:9000"));
                assert_eq!(c.prefix, "llm/cache");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn unknown_and_unsupported_types_are_errors() {
        for t in ["gcs", "azure-blob", "valkey-semantic", "memcached"] {
            let r = resolve(&config(&format!(
                "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    type: {t}\n"
            )));
            assert!(r.is_err(), "{t} should be rejected");
        }
        let r = resolve(&config(&format!(
            "{EMBED_MODEL}caching:\n  cache_type: s3\n"
        )));
        assert!(r.is_err());
        let r = resolve(&config(&format!(
            "{EMBED_MODEL}caching:\n  cache_type: mongo\n"
        )));
        assert!(r.is_err());
    }

    #[test]
    fn call_types_without_chat_turn_caching_off() {
        let s = resolve(&config(&format!(
            "{EMBED_MODEL}litellm_settings:\n  cache: true\n  cache_params:\n    supported_call_types: [embedding, aembedding]\n"
        )))
        .unwrap();
        assert!(s.is_none());
    }

    #[test]
    fn ultrallm_caching_section_semantic_memory() {
        let s = resolve(&config(&format!(
            "{EMBED_MODEL}caching:\n  cache_type: memory\n  semantic_caching: true\n  embedding_model: embed\n  default_ttl: 30\n"
        )))
        .unwrap()
        .unwrap();
        assert!(s.is_semantic());
        assert_eq!(s.type_name, "memory-semantic");
        assert_eq!(s.ttl, 30);
    }

    #[test]
    fn caching_groups_in_litellm_list_form() {
        let c = config(&format!(
            "{EMBED_MODEL}router_settings:\n  caching_groups: [[\"chat\", \"chat-azure\"]]\nlitellm_settings:\n  cache: true\n"
        ));
        let s = resolve(&c).unwrap().unwrap();
        assert_eq!(s.caching_groups.get("chat").unwrap(), "chat,chat-azure");
        assert_eq!(
            s.caching_groups.get("chat-azure").unwrap(),
            "chat,chat-azure"
        );
    }

    #[test]
    fn litellm_settings_win_over_caching_section() {
        let s = resolve(&config(&format!(
            "{EMBED_MODEL}caching:\n  cache_type: disk\nlitellm_settings:\n  cache: true\n  cache_params:\n    type: local\n"
        )))
        .unwrap()
        .unwrap();
        assert_eq!(s.source, CacheConfigSource::LiteLLMSettings);
        assert!(matches!(
            s.kind,
            CacheKind::Exact(ExactBackend::Local { .. })
        ));
    }
}
