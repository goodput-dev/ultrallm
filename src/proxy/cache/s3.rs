//! S3-based cache backend
//!
//! Provides S3 object storage based caching for LLM responses.
//! Compatible with AWS S3, MinIO, and other S3-compatible storage.
//! TTL is managed via object metadata and lifecycle rules.

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use super::{Cache, CacheStats, CachedResponse};

/// S3 cache wrapper containing both response and metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
struct S3CacheEntry {
    /// The cached response
    response: CachedResponse,
    /// When the entry was created (Unix timestamp)
    created_at: i64,
    /// TTL in seconds
    ttl_seconds: u64,
}

impl S3CacheEntry {
    fn is_expired(&self) -> bool {
        let now = chrono::Utc::now().timestamp();
        now > self.created_at + self.ttl_seconds as i64
    }
}

/// Atomic statistics counters
struct AtomicStats {
    hits: AtomicU64,
    misses: AtomicU64,
}

impl AtomicStats {
    fn new() -> Self {
        Self {
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }
}

/// S3-based cache implementation
pub struct S3Cache {
    /// HTTP client for S3 operations
    client: reqwest::Client,
    /// S3 bucket name
    bucket: String,
    /// Key prefix for cache entries
    prefix: String,
    /// S3 endpoint URL (for custom S3-compatible storage)
    endpoint: String,
    /// AWS region
    region: String,
    /// Access key ID
    access_key_id: String,
    /// Secret access key
    secret_access_key: String,
    /// Statistics
    stats: Arc<AtomicStats>,
}

/// S3 cache configuration
#[derive(Debug, Clone)]
pub struct S3CacheConfig {
    /// S3 bucket name
    pub bucket: String,
    /// Key prefix for cache entries
    pub prefix: String,
    /// AWS region
    pub region: String,
    /// S3 endpoint URL (for MinIO or custom S3-compatible storage)
    /// If None, uses default AWS S3 endpoint
    pub endpoint_url: Option<String>,
    /// AWS access key ID
    pub access_key_id: String,
    /// AWS secret access key
    pub secret_access_key: String,
}

impl S3Cache {
    /// Create a new S3 cache
    pub fn new(config: S3CacheConfig) -> Self {
        let endpoint = config
            .endpoint_url
            .unwrap_or_else(|| format!("https://s3.{}.amazonaws.com", config.region));

        Self {
            client: reqwest::Client::new(),
            bucket: config.bucket,
            prefix: config.prefix,
            endpoint,
            region: config.region,
            access_key_id: config.access_key_id,
            secret_access_key: config.secret_access_key,
            stats: Arc::new(AtomicStats::new()),
        }
    }

    /// Get the full S3 key for a cache key
    fn get_s3_key(&self, key: &str) -> String {
        if self.prefix.is_empty() {
            format!("{}.json", key)
        } else {
            format!("{}/{}.json", self.prefix, key)
        }
    }

    /// Get the full S3 URL for a key
    fn get_url(&self, key: &str) -> String {
        let s3_key = self.get_s3_key(key);
        format!("{}/{}/{}", self.endpoint, self.bucket, s3_key)
    }

    /// Generate AWS Signature Version 4 authorization header
    /// This is a simplified implementation - in production, use aws-sdk-s3
    fn sign_request(
        &self,
        method: &str,
        url: &str,
        content_hash: &str,
        _date: &str,
    ) -> Result<String> {
        use hmac::{Hmac, Mac};
        use sha2::Sha256;

        type HmacSha256 = Hmac<Sha256>;

        let datetime = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = &datetime[0..8];

        // Parse URL to get host and path
        let parsed_url = url::Url::parse(url)?;
        let host = parsed_url
            .host_str()
            .ok_or_else(|| anyhow!("No host in URL"))?;
        let path = parsed_url.path();

        // Create canonical request
        let canonical_request = format!(
            "{}\n{}\n\nhost:{}\nx-amz-content-sha256:{}\nx-amz-date:{}\n\nhost;x-amz-content-sha256;x-amz-date\n{}",
            method, path, host, content_hash, datetime, content_hash
        );

        // Create string to sign
        let credential_scope = format!("{}/{}/s3/aws4_request", date_stamp, self.region);
        let canonical_request_hash = {
            use sha2::Digest;
            let mut hasher = Sha256::new();
            hasher.update(canonical_request.as_bytes());
            hex::encode(hasher.finalize())
        };

        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            datetime, credential_scope, canonical_request_hash
        );

        // Calculate signing key
        let k_date = {
            let mut mac =
                HmacSha256::new_from_slice(format!("AWS4{}", self.secret_access_key).as_bytes())?;
            mac.update(date_stamp.as_bytes());
            mac.finalize().into_bytes()
        };

        let k_region = {
            let mut mac = HmacSha256::new_from_slice(&k_date)?;
            mac.update(self.region.as_bytes());
            mac.finalize().into_bytes()
        };

        let k_service = {
            let mut mac = HmacSha256::new_from_slice(&k_region)?;
            mac.update(b"s3");
            mac.finalize().into_bytes()
        };

        let k_signing = {
            let mut mac = HmacSha256::new_from_slice(&k_service)?;
            mac.update(b"aws4_request");
            mac.finalize().into_bytes()
        };

        // Calculate signature
        let signature = {
            let mut mac = HmacSha256::new_from_slice(&k_signing)?;
            mac.update(string_to_sign.as_bytes());
            hex::encode(mac.finalize().into_bytes())
        };

        // Create authorization header
        let auth_header = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature={}",
            self.access_key_id, credential_scope, signature
        );

        Ok(auth_header)
    }

    /// Make a GET request to S3
    async fn s3_get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let url = self.get_url(key);
        let datetime = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let content_hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"; // Empty body hash

        let auth_header = self.sign_request("GET", &url, content_hash, &datetime)?;

        let response = self
            .client
            .get(&url)
            .header("Authorization", auth_header)
            .header("x-amz-content-sha256", content_hash)
            .header("x-amz-date", datetime)
            .send()
            .await?;

        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow!("S3 GET failed: {} - {}", status, body));
        }

        Ok(Some(response.bytes().await?.to_vec()))
    }

    /// Make a PUT request to S3
    async fn s3_put(&self, key: &str, data: &[u8]) -> Result<()> {
        let url = self.get_url(key);
        let datetime = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();

        // Calculate content hash
        let content_hash = {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            hasher.update(data);
            hex::encode(hasher.finalize())
        };

        let auth_header = self.sign_request("PUT", &url, &content_hash, &datetime)?;

        let response = self
            .client
            .put(&url)
            .header("Authorization", auth_header)
            .header("x-amz-content-sha256", &content_hash)
            .header("x-amz-date", datetime)
            .header("Content-Type", "application/json")
            .body(data.to_vec())
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow!("S3 PUT failed: {} - {}", status, body));
        }

        Ok(())
    }

    /// Make a DELETE request to S3
    async fn s3_delete(&self, key: &str) -> Result<()> {
        let url = self.get_url(key);
        let datetime = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let content_hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

        let auth_header = self.sign_request("DELETE", &url, content_hash, &datetime)?;

        let response = self
            .client
            .delete(&url)
            .header("Authorization", auth_header)
            .header("x-amz-content-sha256", content_hash)
            .header("x-amz-date", datetime)
            .send()
            .await?;

        if !response.status().is_success() && response.status() != reqwest::StatusCode::NOT_FOUND {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow!("S3 DELETE failed: {} - {}", status, body));
        }

        Ok(())
    }

    /// Make a HEAD request to S3 to check existence
    async fn s3_exists(&self, key: &str) -> Result<bool> {
        let url = self.get_url(key);
        let datetime = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let content_hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

        let auth_header = self.sign_request("HEAD", &url, content_hash, &datetime)?;

        let response = self
            .client
            .head(&url)
            .header("Authorization", auth_header)
            .header("x-amz-content-sha256", content_hash)
            .header("x-amz-date", datetime)
            .send()
            .await?;

        Ok(response.status().is_success())
    }
}

#[async_trait]
impl Cache for S3Cache {
    async fn get(&self, key: &str) -> Result<Option<Arc<CachedResponse>>> {
        match self.s3_get(key).await {
            Ok(Some(data)) => {
                let entry: S3CacheEntry = serde_json::from_slice(&data)?;

                // Check if expired
                if entry.is_expired() {
                    self.stats.misses.fetch_add(1, Ordering::SeqCst);
                    // Optionally delete expired entry
                    let _ = self.s3_delete(key).await;
                    return Ok(None);
                }

                self.stats.hits.fetch_add(1, Ordering::SeqCst);
                Ok(Some(Arc::new(entry.response)))
            }
            Ok(None) => {
                self.stats.misses.fetch_add(1, Ordering::SeqCst);
                Ok(None)
            }
            Err(e) => {
                self.stats.misses.fetch_add(1, Ordering::SeqCst);
                tracing::warn!("S3 cache read error for key {}: {}", key, e);
                Ok(None)
            }
        }
    }

    async fn set(&self, key: &str, value: CachedResponse, ttl: u64) -> Result<()> {
        let entry = S3CacheEntry {
            response: value,
            created_at: chrono::Utc::now().timestamp(),
            ttl_seconds: ttl,
        };

        let data = serde_json::to_vec(&entry)?;
        self.s3_put(key, &data).await
    }

    async fn delete(&self, key: &str) -> Result<()> {
        self.s3_delete(key).await
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        // First check if object exists
        if !self.s3_exists(key).await? {
            return Ok(false);
        }

        // Then check if it's expired by fetching it
        match self.s3_get(key).await {
            Ok(Some(data)) => {
                if let Ok(entry) = serde_json::from_slice::<S3CacheEntry>(&data) {
                    if entry.is_expired() {
                        let _ = self.s3_delete(key).await;
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn clear(&self) -> Result<()> {
        // S3 doesn't support clearing all objects easily
        // In production, use S3 lifecycle rules or iterate through objects
        tracing::warn!("S3Cache::clear() is not fully implemented - use S3 lifecycle rules");
        Ok(())
    }

    async fn stats(&self) -> Result<CacheStats> {
        let hits = self.stats.hits.load(Ordering::SeqCst);
        let misses = self.stats.misses.load(Ordering::SeqCst);

        let total = hits + misses;
        let hit_rate = if total > 0 {
            hits as f64 / total as f64
        } else {
            0.0
        };

        Ok(CacheStats {
            hits,
            misses,
            size: 0, // Would need to list objects to get size
            hit_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_s3_key_generation() {
        let config = S3CacheConfig {
            bucket: "test-bucket".to_string(),
            prefix: "cache".to_string(),
            region: "us-east-1".to_string(),
            endpoint_url: None,
            access_key_id: "test".to_string(),
            secret_access_key: "test".to_string(),
        };

        let cache = S3Cache::new(config);
        assert_eq!(cache.get_s3_key("test-key"), "cache/test-key.json");
    }

    #[test]
    fn test_s3_key_generation_no_prefix() {
        let config = S3CacheConfig {
            bucket: "test-bucket".to_string(),
            prefix: String::new(),
            region: "us-east-1".to_string(),
            endpoint_url: None,
            access_key_id: "test".to_string(),
            secret_access_key: "test".to_string(),
        };

        let cache = S3Cache::new(config);
        assert_eq!(cache.get_s3_key("test-key"), "test-key.json");
    }

    #[test]
    fn test_cache_entry_expiry() {
        let entry = S3CacheEntry {
            response: CachedResponse {
                response: serde_json::json!({}),
                cached_at: chrono::Utc::now(),
                model: "test".to_string(),
                provider: "test".to_string(),
                cost: None,
                tokens: None,
            },
            created_at: chrono::Utc::now().timestamp() - 3600,
            ttl_seconds: 1800, // 30 minutes - should be expired
        };

        assert!(entry.is_expired());
    }

    #[test]
    fn test_cache_entry_not_expired() {
        let entry = S3CacheEntry {
            response: CachedResponse {
                response: serde_json::json!({}),
                cached_at: chrono::Utc::now(),
                model: "test".to_string(),
                provider: "test".to_string(),
                cost: None,
                tokens: None,
            },
            created_at: chrono::Utc::now().timestamp(),
            ttl_seconds: 3600,
        };

        assert!(!entry.is_expired());
    }
}
