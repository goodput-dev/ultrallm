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
    /// Custom endpoint (path-style addressing); `None` means AWS virtual-hosted style
    endpoint: Option<String>,
    /// AWS region
    region: String,
    /// Access key ID
    access_key_id: String,
    /// Secret access key
    secret_access_key: String,
    /// Session token for temporary credentials
    session_token: Option<String>,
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
    /// AWS session token (temporary credentials)
    pub session_token: Option<String>,
}

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(data))
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    use hmac::{Hmac, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key)?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

/// AWS Signature Version 4 for one request (header-based auth, no query string).
/// `headers` are the lower-cased headers to sign (must include `host`); returns the
/// `Authorization` header value.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sigv4_authorization(
    method: &str,
    canonical_uri: &str,
    headers: &[(String, String)],
    payload_hash: &str,
    amz_date: &str,
    region: &str,
    service: &str,
    access_key_id: &str,
    secret_access_key: &str,
) -> Result<String> {
    let mut headers: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    headers.sort();
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_headers = headers
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let canonical_request = format!(
        "{method}\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let date_stamp = amz_date
        .get(0..8)
        .ok_or_else(|| anyhow!("bad x-amz-date {amz_date:?}"))?;
    let scope = format!("{date_stamp}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );
    let k_date = hmac_sha256(
        format!("AWS4{secret_access_key}").as_bytes(),
        date_stamp.as_bytes(),
    )?;
    let k_region = hmac_sha256(&k_date, region.as_bytes())?;
    let k_service = hmac_sha256(&k_region, service.as_bytes())?;
    let k_signing = hmac_sha256(&k_service, b"aws4_request")?;
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes())?);
    Ok(format!(
        "AWS4-HMAC-SHA256 Credential={access_key_id}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    ))
}

impl S3Cache {
    /// Create a new S3 cache
    pub fn new(config: S3CacheConfig) -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            bucket: config.bucket,
            prefix: config.prefix,
            endpoint: config.endpoint_url,
            region: config.region,
            access_key_id: config.access_key_id,
            secret_access_key: config.secret_access_key,
            session_token: config.session_token,
            stats: Arc::new(AtomicStats::new()),
        }
    }

    /// Get the object key for a cache key. Cache keys can hold characters that need
    /// escaping in URLs (`:` and any namespace), so the object name is their SHA-256.
    fn get_s3_key(&self, key: &str) -> String {
        let name = sha256_hex(key.as_bytes());
        if self.prefix.is_empty() {
            format!("{}.json", name)
        } else {
            format!("{}/{}.json", self.prefix, name)
        }
    }

    /// Get the full URL for a cache key: path-style on a custom endpoint, virtual-hosted
    /// style on AWS.
    fn get_url(&self, key: &str) -> String {
        let s3_key = self.get_s3_key(key);
        self.object_url(&s3_key)
    }

    fn object_url(&self, object: &str) -> String {
        match &self.endpoint {
            Some(endpoint) => format!("{}/{}/{}", endpoint, self.bucket, object),
            None => format!(
                "https://{}.s3.{}.amazonaws.com/{}",
                self.bucket, self.region, object
            ),
        }
    }

    /// Send a signed request.
    async fn send(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<Vec<u8>>,
    ) -> Result<reqwest::Response> {
        let parsed = url::Url::parse(url)?;
        let host = match (parsed.host_str(), parsed.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_string(),
            _ => return Err(anyhow!("no host in S3 URL {url}")),
        };
        let payload_hash = match &body {
            Some(b) => sha256_hex(b),
            None => EMPTY_SHA256.to_string(),
        };
        let amz_date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let mut headers = vec![
            ("host".to_string(), host),
            ("x-amz-content-sha256".to_string(), payload_hash.clone()),
            ("x-amz-date".to_string(), amz_date.clone()),
        ];
        if let Some(token) = &self.session_token {
            headers.push(("x-amz-security-token".to_string(), token.clone()));
        }
        let authorization = sigv4_authorization(
            method.as_str(),
            parsed.path(),
            &headers,
            &payload_hash,
            &amz_date,
            &self.region,
            "s3",
            &self.access_key_id,
            &self.secret_access_key,
        )?;
        let mut req = self
            .client
            .request(method, url)
            .header("Authorization", authorization);
        for (k, v) in headers.iter().filter(|(k, _)| k != "host") {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(b) = body {
            req = req.header("Content-Type", "application/json").body(b);
        }
        Ok(req.send().await?)
    }

    /// Check at startup that the bucket answers and accepts the credentials: a GET of an
    /// object that does not exist must give 404 (403 means bad credentials or no access).
    pub async fn check(&self) -> Result<()> {
        let url = self.object_url(&if self.prefix.is_empty() {
            "ultrallm-cache-probe.json".to_string()
        } else {
            format!("{}/ultrallm-cache-probe.json", self.prefix)
        });
        let resp = self
            .send(reqwest::Method::GET, &url, None)
            .await
            .map_err(|e| anyhow!("S3 cache: cannot reach {url}: {e}"))?;
        let status = resp.status();
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            let body = resp.text().await.unwrap_or_default();
            Err(anyhow!(
                "S3 cache: bucket {} rejected the probe request: {status} {body}",
                self.bucket
            ))
        }
    }

    /// Make a GET request to S3
    async fn s3_get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let url = self.get_url(key);
        let response = self.send(reqwest::Method::GET, &url, None).await?;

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
        let response = self
            .send(reqwest::Method::PUT, &url, Some(data.to_vec()))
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
        let response = self.send(reqwest::Method::DELETE, &url, None).await?;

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
        let response = self.send(reqwest::Method::HEAD, &url, None).await?;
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
            session_token: None,
        };

        let cache = S3Cache::new(config);
        assert_eq!(
            cache.get_s3_key("test-key"),
            format!("cache/{}.json", sha256_hex(b"test-key"))
        );
        assert_eq!(
            cache.get_url("test-key"),
            format!(
                "https://test-bucket.s3.us-east-1.amazonaws.com/cache/{}.json",
                sha256_hex(b"test-key")
            )
        );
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
            session_token: None,
        };

        let cache = S3Cache::new(config);
        assert_eq!(
            cache.get_s3_key("ns:ultrallm:chat:abc"),
            format!("{}.json", sha256_hex(b"ns:ultrallm:chat:abc"))
        );
    }

    /// The "GET Object" example from the AWS SigV4 documentation
    /// (<https://docs.aws.amazon.com/AmazonS3/latest/API/sig-v4-header-based-auth.html>).
    #[test]
    fn test_sigv4_matches_aws_documented_example() {
        let headers = vec![
            (
                "host".to_string(),
                "examplebucket.s3.amazonaws.com".to_string(),
            ),
            ("range".to_string(), "bytes=0-9".to_string()),
            ("x-amz-content-sha256".to_string(), EMPTY_SHA256.to_string()),
            ("x-amz-date".to_string(), "20130524T000000Z".to_string()),
        ];
        let auth = sigv4_authorization(
            "GET",
            "/test.txt",
            &headers,
            EMPTY_SHA256,
            "20130524T000000Z",
            "us-east-1",
            "s3",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        )
        .unwrap();
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, \
             SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, \
             Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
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
