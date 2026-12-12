//! GCS Bucket Logger
//!
//! Provides audit logging to Google Cloud Storage.

use super::{
    generate_log_key, serialize_logs, BucketLogEntry, BucketLogger, CompressionType,
    GcsLoggingConfig, LogBuffer,
};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, RwLock};

/// Google OAuth token response
#[derive(Debug, Deserialize)]
struct GoogleTokenResponse {
    access_token: String,
    expires_in: u64,
}

/// Cached token with expiration
struct CachedToken {
    access_token: String,
    expires_at: chrono::DateTime<chrono::Utc>,
}

/// GCS bucket logger for audit logs
pub struct GcsBucketLogger {
    client: Client,
    bucket: String,
    project_id: String,
    prefix: String,
    compression: CompressionType,
    buffer: Arc<Mutex<LogBuffer>>,
    token_cache: Arc<RwLock<Option<CachedToken>>>,
    credentials_file: Option<String>,
    batch_size: usize,
}

impl GcsBucketLogger {
    /// Create a new GCS bucket logger
    pub fn new(
        config: GcsLoggingConfig,
        compression: CompressionType,
        batch_size: usize,
        flush_interval_ms: u64,
    ) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .context("Failed to create HTTP client for GCS logger")?;

        let credentials_file = config
            .credentials_file
            .or_else(|| std::env::var("GOOGLE_APPLICATION_CREDENTIALS").ok());

        let logger = Self {
            client,
            bucket: config.bucket,
            project_id: config.project_id,
            prefix: config.prefix,
            compression,
            buffer: Arc::new(Mutex::new(LogBuffer::new(batch_size))),
            token_cache: Arc::new(RwLock::new(None)),
            credentials_file,
            batch_size,
        };

        // Start background flush task
        let buffer = logger.buffer.clone();
        let client = logger.client.clone();
        let bucket = logger.bucket.clone();
        let prefix = logger.prefix.clone();
        let token_cache = logger.token_cache.clone();
        let flush_interval = Duration::from_millis(flush_interval_ms);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(flush_interval).await;
                if let Err(e) = Self::flush_buffer_static(
                    &buffer,
                    &client,
                    &bucket,
                    &prefix,
                    &token_cache,
                    compression,
                )
                .await
                {
                    tracing::warn!(error = %e, "Failed to flush GCS bucket logs");
                }
            }
        });

        Ok(logger)
    }

    /// Get an access token (from cache or refresh)
    async fn get_access_token(&self) -> Result<String> {
        // Check cache first
        {
            let cache = self.token_cache.read().await;
            if let Some(cached) = &*cache {
                // Return cached token if it has at least 5 minutes validity
                if cached.expires_at > chrono::Utc::now() + chrono::Duration::minutes(5) {
                    return Ok(cached.access_token.clone());
                }
            }
        }

        // Get a new token
        let token = self.fetch_access_token().await?;

        // Cache the token
        {
            let mut cache = self.token_cache.write().await;
            *cache = Some(CachedToken {
                access_token: token.access_token.clone(),
                expires_at: chrono::Utc::now() + chrono::Duration::seconds(token.expires_in as i64),
            });
        }

        Ok(token.access_token)
    }

    /// Get access token from cache
    async fn get_cached_token(token_cache: &Arc<RwLock<Option<CachedToken>>>) -> Result<String> {
        let cache = token_cache.read().await;
        if let Some(cached) = &*cache {
            if cached.expires_at > chrono::Utc::now() + chrono::Duration::minutes(5) {
                return Ok(cached.access_token.clone());
            }
        }
        Err(anyhow!("No valid cached token"))
    }

    /// Fetch a new access token from metadata service or credentials
    async fn fetch_access_token(&self) -> Result<GoogleTokenResponse> {
        // Try metadata service first (for GCE, Cloud Run, etc.)
        if let Ok(token) = self.get_metadata_token().await {
            return Ok(token);
        }

        // Fallback to credentials file
        if let Some(cred_file) = &self.credentials_file {
            return self.get_service_account_token(cred_file).await;
        }

        Err(anyhow!(
            "No GCP credentials available. Set GOOGLE_APPLICATION_CREDENTIALS \
             or run on GCE/Cloud Run with attached service account."
        ))
    }

    /// Get token from GCE metadata service
    async fn get_metadata_token(&self) -> Result<GoogleTokenResponse> {
        let url = "http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/token";

        let response = self
            .client
            .get(url)
            .header("Metadata-Flavor", "Google")
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .context("Failed to request metadata token")?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("Metadata token request failed: {}", error_text));
        }

        response
            .json()
            .await
            .context("Failed to parse metadata token response")
    }

    /// Get token using service account key file
    /// Note: This is a simplified implementation. For production, use the google-cloud-auth crate.
    async fn get_service_account_token(
        &self,
        credentials_file: &str,
    ) -> Result<GoogleTokenResponse> {
        // For now, just try the metadata service approach
        // In production, implement proper service account JWT signing
        Err(anyhow!(
            "Service account key authentication not yet implemented. \
             Use Application Default Credentials or run on GCE/Cloud Run. \
             Credentials file: {}",
            credentials_file
        ))
    }

    /// Upload data to GCS
    async fn gcs_put(&self, key: &str, data: &[u8], content_type: &str) -> Result<()> {
        let access_token = self.get_access_token().await?;

        let url = format!(
            "https://storage.googleapis.com/upload/storage/v1/b/{}/o?uploadType=media&name={}",
            self.bucket,
            urlencoding::encode(key)
        );

        let response = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", content_type)
            .body(data.to_vec())
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow!("GCS PUT failed: {} - {}", status, body));
        }

        Ok(())
    }

    /// Flush the buffer to GCS (static version for background task)
    async fn flush_buffer_static(
        buffer: &Arc<Mutex<LogBuffer>>,
        client: &Client,
        bucket: &str,
        prefix: &str,
        token_cache: &Arc<RwLock<Option<CachedToken>>>,
        compression: CompressionType,
    ) -> Result<()> {
        let entries = {
            let mut guard = buffer.lock().await;
            if guard.is_empty() {
                return Ok(());
            }
            guard.take()
        };

        // Get access token from cache
        let access_token = Self::get_cached_token(token_cache).await?;

        // Generate object key with partitioning
        let key = generate_log_key(prefix, compression);

        // Serialize and optionally compress
        let data = serialize_logs(&entries, compression)?;

        // Determine content type
        let content_type = match compression {
            CompressionType::None => "application/x-ndjson",
            CompressionType::Gzip => "application/gzip",
        };

        let url = format!(
            "https://storage.googleapis.com/upload/storage/v1/b/{}/o?uploadType=media&name={}",
            bucket,
            urlencoding::encode(&key)
        );

        let response = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", content_type)
            .body(data)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow!("GCS PUT failed: {} - {}", status, body));
        }

        tracing::debug!(
            bucket = bucket,
            key = key,
            entries = entries.len(),
            "Flushed logs to GCS"
        );

        Ok(())
    }
}

#[async_trait]
impl BucketLogger for GcsBucketLogger {
    async fn write_log(&self, log: &BucketLogEntry) -> Result<()> {
        let should_flush = {
            let mut buffer = self.buffer.lock().await;
            buffer.push(log.clone())
        };

        if should_flush {
            self.flush().await?;
        }

        Ok(())
    }

    async fn flush(&self) -> Result<()> {
        let entries = {
            let mut guard = self.buffer.lock().await;
            if guard.is_empty() {
                return Ok(());
            }
            guard.take()
        };

        // Generate object key with partitioning
        let key = generate_log_key(&self.prefix, self.compression);

        // Serialize and optionally compress
        let data = serialize_logs(&entries, self.compression)?;

        // Determine content type
        let content_type = match self.compression {
            CompressionType::None => "application/x-ndjson",
            CompressionType::Gzip => "application/gzip",
        };

        self.gcs_put(&key, &data, content_type).await?;

        tracing::debug!(
            bucket = self.bucket,
            key = key,
            entries = entries.len(),
            "Flushed logs to GCS"
        );

        Ok(())
    }

    fn name(&self) -> &str {
        "gcs"
    }

    async fn is_available(&self) -> bool {
        // Try to get an access token as availability check
        match self.get_access_token().await {
            Ok(_) => {
                tracing::debug!("GCS bucket logger authentication successful");
                true
            }
            Err(e) => {
                tracing::warn!("GCS bucket logger not available: {}", e);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn test_gcs_url_encoding() {
        let bucket = "test-bucket";
        let key = "logs/2024/01/01/00/test.jsonl.gz";
        let encoded_key = urlencoding::encode(key);

        let url = format!(
            "https://storage.googleapis.com/upload/storage/v1/b/{}/o?uploadType=media&name={}",
            bucket, encoded_key
        );

        assert!(url.contains("test-bucket"));
        assert!(url.contains("logs%2F2024"));
    }
}
