//! Qdrant semantic cache store, over Qdrant's REST API (the `qdrant_api_base` LiteLLM
//! users configure, e.g. `http://localhost:6333`).
//!
//! Points carry the payload fields `scope` (keyword, filtered on), `cache_key`,
//! `response` (JSON string), `prompt` and `expires_at` (unix seconds; expired points are
//! filtered out on search and overwritten on re-store). The collection is created on
//! first use (cosine distance), with the configured vector size or the size of the first
//! embedding.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Method, RequestBuilder, StatusCode};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use uuid::Uuid;

use super::semantic_store::{SemanticHit, SemanticStore};
use super::CachedResponse;

/// Qdrant semantic cache store.
pub struct QdrantSemanticStore {
    client: reqwest::Client,
    api_base: String,
    api_key: Option<String>,
    collection: String,
    vector_size: Option<usize>,
    /// Vector size of the collection once it is known to exist.
    ready: Mutex<Option<usize>>,
}

impl QdrantSemanticStore {
    pub fn new(
        api_base: &str,
        api_key: Option<String>,
        collection: &str,
        vector_size: Option<usize>,
    ) -> Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .context("building HTTP client")?;
        Ok(Self {
            client,
            api_base: api_base.trim_end_matches('/').to_string(),
            api_key,
            collection: collection.to_string(),
            vector_size,
            ready: Mutex::new(None),
        })
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let mut req = self
            .client
            .request(method, format!("{}{}", self.api_base, path));
        if let Some(key) = &self.api_key {
            req = req.header("api-key", key);
        }
        req
    }

    fn collection_path(&self) -> String {
        format!(
            "/collections/{}",
            url::form_urlencoded::byte_serialize(self.collection.as_bytes()).collect::<String>()
        )
    }

    /// Deterministic point id for a cache key.
    pub fn point_id(key: &str) -> String {
        Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes()).to_string()
    }

    async fn check(resp: reqwest::Response, what: &str) -> Result<Value> {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!("Qdrant {what} failed: {status} {body}"));
        }
        Ok(serde_json::from_str(&body).unwrap_or(Value::Null))
    }

    /// Make sure the collection exists, creating it for `dim`-sized vectors if not.
    async fn ensure_collection(&self, dim: usize) -> Result<()> {
        let mut ready = self.ready.lock().await;
        if let Some(size) = *ready {
            if size != dim {
                return Err(anyhow!(
                    "embedding has {dim} dimensions but collection {} holds {size}",
                    self.collection
                ));
            }
            return Ok(());
        }
        let path = self.collection_path();
        let resp = self
            .request(Method::GET, &path)
            .send()
            .await
            .context("Qdrant unreachable")?;
        let size = if resp.status() == StatusCode::NOT_FOUND {
            let size = self.vector_size.unwrap_or(dim);
            let resp = self
                .request(Method::PUT, &path)
                .json(&json!({"vectors": {"size": size, "distance": "Cosine"}}))
                .send()
                .await?;
            Self::check(resp, "create collection").await?;
            let resp = self
                .request(Method::PUT, &format!("{path}/index?wait=true"))
                .json(&json!({"field_name": "scope", "field_schema": "keyword"}))
                .send()
                .await?;
            if let Err(e) = Self::check(resp, "create payload index").await {
                tracing::warn!("semantic cache: {e}");
            }
            tracing::info!(
                "semantic cache: created Qdrant collection {} (size {size})",
                self.collection
            );
            size
        } else {
            let info = Self::check(resp, "get collection").await?;
            info.pointer("/result/config/params/vectors/size")
                .and_then(Value::as_u64)
                .map(|s| s as usize)
                .unwrap_or(dim)
        };
        if size != dim {
            return Err(anyhow!(
                "embedding has {dim} dimensions but collection {} holds {size}",
                self.collection
            ));
        }
        *ready = Some(size);
        Ok(())
    }
}

#[async_trait]
impl SemanticStore for QdrantSemanticStore {
    async fn lookup(
        &self,
        scope: &str,
        embedding: &[f32],
        threshold: f32,
    ) -> Result<Option<SemanticHit>> {
        self.ensure_collection(embedding.len()).await?;
        let now = chrono::Utc::now().timestamp();
        let resp = self
            .request(
                Method::POST,
                &format!("{}/points/search", self.collection_path()),
            )
            .json(&json!({
                "vector": embedding,
                "limit": 1,
                "with_payload": true,
                "score_threshold": threshold,
                "filter": {"must": [
                    {"key": "scope", "match": {"value": scope}},
                    {"key": "expires_at", "range": {"gt": now}}
                ]}
            }))
            .send()
            .await
            .context("Qdrant unreachable")?;
        let body = Self::check(resp, "search").await?;
        let Some(point) = body
            .get("result")
            .and_then(Value::as_array)
            .and_then(|r| r.first())
        else {
            return Ok(None);
        };
        let similarity = point.get("score").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        if similarity < threshold {
            return Ok(None);
        }
        let payload = point.get("payload").cloned().unwrap_or(Value::Null);
        let response: CachedResponse = payload
            .get("response")
            .and_then(Value::as_str)
            .and_then(|s| serde_json::from_str(s).ok())
            .ok_or_else(|| anyhow!("Qdrant point has no readable response payload"))?;
        Ok(Some(SemanticHit {
            key: payload
                .get("cache_key")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            similarity,
            response,
        }))
    }

    async fn store(
        &self,
        scope: &str,
        key: &str,
        prompt: &str,
        embedding: &[f32],
        response: &CachedResponse,
        ttl: u64,
    ) -> Result<()> {
        self.ensure_collection(embedding.len()).await?;
        let expires_at = chrono::Utc::now().timestamp() + ttl as i64;
        let resp = self
            .request(
                Method::PUT,
                &format!("{}/points?wait=true", self.collection_path()),
            )
            .json(&json!({"points": [{
                "id": Self::point_id(key),
                "vector": embedding,
                "payload": {
                    "scope": scope,
                    "cache_key": key,
                    "prompt": prompt,
                    "response": serde_json::to_string(response)?,
                    "expires_at": expires_at,
                }
            }]}))
            .send()
            .await
            .context("Qdrant unreachable")?;
        Self::check(resp, "upsert").await?;
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<bool> {
        let resp = self
            .request(
                Method::POST,
                &format!("{}/points/delete?wait=true", self.collection_path()),
            )
            .json(&json!({"points": [Self::point_id(key)]}))
            .send()
            .await
            .context("Qdrant unreachable")?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(false);
        }
        Self::check(resp, "delete").await?;
        // Qdrant does not say whether the point existed.
        Ok(true)
    }

    async fn ping(&self) -> Result<()> {
        let resp = self
            .request(Method::GET, "/collections")
            .send()
            .await
            .context("Qdrant unreachable")?;
        Self::check(resp, "list collections").await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_ids_are_stable_uuids() {
        let a = QdrantSemanticStore::point_id("ns:ultrallm:chat:abc:p");
        assert_eq!(a, QdrantSemanticStore::point_id("ns:ultrallm:chat:abc:p"));
        assert_ne!(a, QdrantSemanticStore::point_id("other"));
        assert!(Uuid::parse_str(&a).is_ok());
    }

    /// Runs against a real Qdrant when `ULTRALLM_TEST_QDRANT_URL` is set (CI runs a
    /// qdrant service).
    #[tokio::test]
    async fn qdrant_round_trip() {
        let Ok(url) = std::env::var("ULTRALLM_TEST_QDRANT_URL") else {
            eprintln!("ULTRALLM_TEST_QDRANT_URL not set; skipping");
            return;
        };
        let collection = format!("ultrallm_test_{}", Uuid::new_v4().simple());
        let store = QdrantSemanticStore::new(&url, None, &collection, None).unwrap();
        // Qdrant may still be starting in CI.
        let mut ok = false;
        for _ in 0..30 {
            if store.ping().await.is_ok() {
                ok = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        assert!(ok, "Qdrant at {url} did not answer");
        let response = CachedResponse {
            response: json!({"answer": 42}),
            cached_at: chrono::Utc::now(),
            model: "m".into(),
            provider: "p".into(),
            cost: None,
            tokens: None,
        };
        store
            .store("scopea", "k1", "prompt", &[1.0, 0.0, 0.0], &response, 60)
            .await
            .unwrap();
        let hit = store
            .lookup("scopea", &[0.95, 0.05, 0.0], 0.9)
            .await
            .unwrap()
            .expect("similar vector hits");
        assert_eq!(hit.key, "k1");
        assert_eq!(hit.response.response["answer"], 42);
        assert!(store
            .lookup("scopeb", &[1.0, 0.0, 0.0], 0.5)
            .await
            .unwrap()
            .is_none());
        assert!(store
            .lookup("scopea", &[0.0, 1.0, 0.0], 0.9)
            .await
            .unwrap()
            .is_none());
        store.delete("k1").await.unwrap();
        assert!(store
            .lookup("scopea", &[1.0, 0.0, 0.0], 0.5)
            .await
            .unwrap()
            .is_none());
        let _ = store
            .request(Method::DELETE, &store.collection_path())
            .send()
            .await;
    }
}
