//! Redis semantic cache store (RediSearch vector index).
//!
//! Needs a Redis with the search module: Redis Stack, or Redis 8 (which bundles it).
//! Entries are hashes under `<prefix><key>` with the fields `embedding` (FLOAT32 bytes),
//! `scope` (TAG), `response` (JSON) and `prompt`; they expire with Redis TTLs. The index
//! is created on first use with the dimension of the first embedding.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use redis::aio::ConnectionManager;
use tokio::sync::Mutex;

use super::semantic_store::{SemanticHit, SemanticStore};
use super::CachedResponse;

/// Redis semantic cache store.
pub struct RedisSemanticStore {
    conn: ConnectionManager,
    index_name: String,
    key_prefix: String,
    /// Dimension the index was created (or found) with.
    index_dim: Mutex<Option<usize>>,
}

impl RedisSemanticStore {
    /// Connect and check that the server has the search module.
    pub async fn connect(url: &str, index_name: &str, key_prefix: &str) -> Result<Self> {
        let client = redis::Client::open(url).context("invalid Redis URL")?;
        let mut conn = ConnectionManager::new(client)
            .await
            .context("cannot connect to Redis")?;
        let modules: redis::RedisResult<redis::Value> =
            redis::cmd("FT._LIST").query_async(&mut conn).await;
        if let Err(e) = modules {
            return Err(anyhow!(
                "Redis has no search module (FT._LIST failed: {e}); type redis-semantic needs \
                 Redis Stack or Redis 8"
            ));
        }
        Ok(Self {
            conn,
            index_name: index_name.to_string(),
            key_prefix: key_prefix.to_string(),
            index_dim: Mutex::new(None),
        })
    }

    fn embedding_to_bytes(embedding: &[f32]) -> Vec<u8> {
        embedding.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    /// Create the index for vectors of `dim` dimensions unless it exists.
    async fn ensure_index(&self, dim: usize) -> Result<()> {
        let mut known = self.index_dim.lock().await;
        if let Some(existing) = *known {
            if existing != dim {
                return Err(anyhow!(
                    "embedding has {dim} dimensions but index {} holds {existing}",
                    self.index_name
                ));
            }
            return Ok(());
        }
        let mut conn = self.conn.clone();
        let created: redis::RedisResult<()> = redis::cmd("FT.CREATE")
            .arg(&self.index_name)
            .arg("ON")
            .arg("HASH")
            .arg("PREFIX")
            .arg(1)
            .arg(&self.key_prefix)
            .arg("SCHEMA")
            .arg("scope")
            .arg("TAG")
            .arg("embedding")
            .arg("VECTOR")
            .arg("HNSW")
            .arg(6)
            .arg("TYPE")
            .arg("FLOAT32")
            .arg("DIM")
            .arg(dim)
            .arg("DISTANCE_METRIC")
            .arg("COSINE")
            .query_async(&mut conn)
            .await;
        match created {
            Ok(()) => tracing::info!(
                "semantic cache: created Redis index {} (dim {dim})",
                self.index_name
            ),
            Err(e)
                if e.to_string()
                    .to_lowercase()
                    .contains("index already exists") => {}
            Err(e) => return Err(e).context("FT.CREATE failed"),
        }
        *known = Some(dim);
        Ok(())
    }

    /// Parse an `FT.SEARCH ... RETURN 2 score response` reply (RESP2):
    /// `[count, key, [field, value, ...], ...]`.
    fn parse_search(reply: &redis::Value) -> Option<(String, f32, CachedResponse)> {
        let redis::Value::Array(items) = reply else {
            return None;
        };
        let count = match items.first()? {
            redis::Value::Int(n) => *n,
            _ => return None,
        };
        if count < 1 {
            return None;
        }
        let key = value_string(items.get(1)?)?;
        let redis::Value::Array(fields) = items.get(2)? else {
            return None;
        };
        let mut distance = None;
        let mut response = None;
        for pair in fields.chunks(2) {
            let (Some(name), Some(value)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            match value_string(name)?.as_str() {
                "score" => distance = value_string(value)?.parse::<f32>().ok(),
                "response" => response = serde_json::from_str(&value_string(value)?).ok(),
                _ => {}
            }
        }
        // COSINE distance in RediSearch is 1 - cosine similarity.
        Some((key, 1.0 - distance?, response?))
    }
}

fn value_string(v: &redis::Value) -> Option<String> {
    match v {
        redis::Value::BulkString(b) => Some(String::from_utf8_lossy(b).into_owned()),
        redis::Value::SimpleString(s) => Some(s.clone()),
        redis::Value::Int(i) => Some(i.to_string()),
        redis::Value::Double(d) => Some(d.to_string()),
        _ => None,
    }
}

#[async_trait]
impl SemanticStore for RedisSemanticStore {
    async fn lookup(
        &self,
        scope: &str,
        embedding: &[f32],
        threshold: f32,
    ) -> Result<Option<SemanticHit>> {
        self.ensure_index(embedding.len()).await?;
        let mut conn = self.conn.clone();
        // The scope is a hex digest, so it needs no TAG escaping.
        let query = format!("(@scope:{{{scope}}})=>[KNN 1 @embedding $vec AS score]");
        let reply: redis::Value = redis::cmd("FT.SEARCH")
            .arg(&self.index_name)
            .arg(query)
            .arg("PARAMS")
            .arg(2)
            .arg("vec")
            .arg(Self::embedding_to_bytes(embedding))
            .arg("SORTBY")
            .arg("score")
            .arg("RETURN")
            .arg(2)
            .arg("score")
            .arg("response")
            .arg("DIALECT")
            .arg(2)
            .query_async(&mut conn)
            .await
            .context("FT.SEARCH failed")?;
        let Some((full_key, similarity, response)) = Self::parse_search(&reply) else {
            return Ok(None);
        };
        if similarity < threshold {
            return Ok(None);
        }
        let key = full_key
            .strip_prefix(&self.key_prefix)
            .unwrap_or(&full_key)
            .to_string();
        Ok(Some(SemanticHit {
            key,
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
        self.ensure_index(embedding.len()).await?;
        let mut conn = self.conn.clone();
        let full_key = format!("{}{}", self.key_prefix, key);
        redis::pipe()
            .atomic()
            .cmd("HSET")
            .arg(&full_key)
            .arg("scope")
            .arg(scope)
            .arg("embedding")
            .arg(Self::embedding_to_bytes(embedding))
            .arg("response")
            .arg(serde_json::to_string(response)?)
            .arg("prompt")
            .arg(prompt)
            .ignore()
            .cmd("EXPIRE")
            .arg(&full_key)
            .arg(ttl.max(1))
            .ignore()
            .query_async::<()>(&mut conn)
            .await
            .context("storing semantic cache entry failed")?;
        Ok(())
    }

    async fn delete(&self, key: &str) -> Result<bool> {
        let mut conn = self.conn.clone();
        let n: i64 = redis::cmd("DEL")
            .arg(format!("{}{}", self.key_prefix, key))
            .query_async(&mut conn)
            .await?;
        Ok(n > 0)
    }

    async fn ping(&self) -> Result<()> {
        let mut conn = self.conn.clone();
        let _: String = redis::cmd("PING").query_async(&mut conn).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_reply() {
        let resp = serde_json::to_string(&CachedResponse {
            response: serde_json::json!({"id": "x"}),
            cached_at: chrono::Utc::now(),
            model: "m".into(),
            provider: "p".into(),
            cost: None,
            tokens: None,
        })
        .unwrap();
        let reply = redis::Value::Array(vec![
            redis::Value::Int(1),
            redis::Value::BulkString(b"pfx:k1".to_vec()),
            redis::Value::Array(vec![
                redis::Value::BulkString(b"score".to_vec()),
                redis::Value::BulkString(b"0.25".to_vec()),
                redis::Value::BulkString(b"response".to_vec()),
                redis::Value::BulkString(resp.into_bytes()),
            ]),
        ]);
        let (key, sim, r) = RedisSemanticStore::parse_search(&reply).unwrap();
        assert_eq!(key, "pfx:k1");
        assert!((sim - 0.75).abs() < 1e-6);
        assert_eq!(r.response["id"], "x");

        let empty = redis::Value::Array(vec![redis::Value::Int(0)]);
        assert!(RedisSemanticStore::parse_search(&empty).is_none());
    }

    /// Runs against a Redis with the search module when `ULTRALLM_TEST_REDIS_STACK_URL`
    /// is set (CI runs a redis-stack service).
    #[tokio::test]
    async fn redis_stack_round_trip() {
        let Ok(url) = std::env::var("ULTRALLM_TEST_REDIS_STACK_URL") else {
            eprintln!("ULTRALLM_TEST_REDIS_STACK_URL not set; skipping");
            return;
        };
        let suffix = uuid::Uuid::new_v4().simple().to_string();
        let store = RedisSemanticStore::connect(
            &url,
            &format!("ultrallm_test_idx_{suffix}"),
            &format!("ultrallm_test_{suffix}:"),
        )
        .await
        .expect("connect to redis stack");
        store.ping().await.unwrap();
        let response = CachedResponse {
            response: serde_json::json!({"answer": 42}),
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
            .lookup("scopea", &[0.0, 1.0, 0.0], 0.9)
            .await
            .unwrap()
            .is_none());
        assert!(store
            .lookup("scopeb", &[1.0, 0.0, 0.0], 0.9)
            .await
            .unwrap()
            .is_none());
        assert!(store.delete("k1").await.unwrap());
        assert!(store
            .lookup("scopea", &[1.0, 0.0, 0.0], 0.5)
            .await
            .unwrap()
            .is_none());
    }
}
