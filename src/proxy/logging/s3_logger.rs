//! S3 Bucket Logger
//!
//! Provides audit logging to S3 or S3-compatible storage (MinIO, LocalStack).

use super::{
    generate_log_key, serialize_logs, BucketLogEntry, BucketLogger, CompressionType, LogBuffer,
    S3LoggingConfig,
};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// S3 bucket logger for audit logs
pub struct S3BucketLogger {
    client: Client,
    bucket: String,
    region: String,
    prefix: String,
    endpoint: String,
    access_key_id: String,
    secret_access_key: String,
    compression: CompressionType,
    buffer: Arc<Mutex<LogBuffer>>,
    batch_size: usize,
}

impl S3BucketLogger {
    /// Create a new S3 bucket logger
    pub fn new(
        config: S3LoggingConfig,
        compression: CompressionType,
        batch_size: usize,
        flush_interval_ms: u64,
    ) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .context("Failed to create HTTP client for S3 logger")?;

        let endpoint = config
            .endpoint_url
            .unwrap_or_else(|| format!("https://s3.{}.amazonaws.com", config.region));

        let access_key_id = config
            .access_key_id
            .or_else(|| std::env::var("AWS_ACCESS_KEY_ID").ok())
            .ok_or_else(|| anyhow!("S3 access key ID not configured"))?;

        let secret_access_key = config
            .secret_access_key
            .or_else(|| std::env::var("AWS_SECRET_ACCESS_KEY").ok())
            .ok_or_else(|| anyhow!("S3 secret access key not configured"))?;

        let logger = Self {
            client,
            bucket: config.bucket,
            region: config.region,
            prefix: config.prefix,
            endpoint,
            access_key_id,
            secret_access_key,
            compression,
            buffer: Arc::new(Mutex::new(LogBuffer::new(batch_size))),
            batch_size,
        };

        // Start background flush task
        let buffer = logger.buffer.clone();
        let client = logger.client.clone();
        let bucket = logger.bucket.clone();
        let region = logger.region.clone();
        let prefix = logger.prefix.clone();
        let endpoint = logger.endpoint.clone();
        let access_key_id = logger.access_key_id.clone();
        let secret_access_key = logger.secret_access_key.clone();
        let flush_interval = Duration::from_millis(flush_interval_ms);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(flush_interval).await;
                if let Err(e) = Self::flush_buffer(
                    &buffer,
                    &client,
                    &bucket,
                    &region,
                    &prefix,
                    &endpoint,
                    &access_key_id,
                    &secret_access_key,
                    compression,
                )
                .await
                {
                    tracing::warn!(error = %e, "Failed to flush S3 bucket logs");
                }
            }
        });

        Ok(logger)
    }

    /// Get the full S3 URL for a key
    fn get_url(&self, key: &str) -> String {
        format!("{}/{}/{}", self.endpoint, self.bucket, key)
    }

    /// Generate AWS Signature Version 4 authorization header
    fn sign_request(
        &self,
        method: &str,
        url: &str,
        content_hash: &str,
        content_type: Option<&str>,
    ) -> Result<(String, String)> {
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

        // Build signed headers
        let mut signed_headers = "host;x-amz-content-sha256;x-amz-date".to_string();
        let mut header_lines = format!(
            "host:{}\nx-amz-content-sha256:{}\nx-amz-date:{}",
            host, content_hash, datetime
        );

        if let Some(ct) = content_type {
            signed_headers = "content-type;host;x-amz-content-sha256;x-amz-date".to_string();
            header_lines = format!(
                "content-type:{}\nhost:{}\nx-amz-content-sha256:{}\nx-amz-date:{}",
                ct, host, content_hash, datetime
            );
        }

        // Create canonical request
        let canonical_request = format!(
            "{}\n{}\n\n{}\n\n{}\n{}",
            method, path, header_lines, signed_headers, content_hash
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
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            self.access_key_id, credential_scope, signed_headers, signature
        );

        Ok((auth_header, datetime))
    }

    /// Upload data to S3
    async fn s3_put(&self, key: &str, data: &[u8], content_type: &str) -> Result<()> {
        let url = self.get_url(key);

        // Calculate content hash
        let content_hash = {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            hasher.update(data);
            hex::encode(hasher.finalize())
        };

        let (auth_header, datetime) =
            self.sign_request("PUT", &url, &content_hash, Some(content_type))?;

        let response = self
            .client
            .put(&url)
            .header("Authorization", auth_header)
            .header("x-amz-content-sha256", &content_hash)
            .header("x-amz-date", datetime)
            .header("Content-Type", content_type)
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

    /// Flush the buffer to S3
    #[allow(clippy::too_many_arguments)]
    async fn flush_buffer(
        buffer: &Arc<Mutex<LogBuffer>>,
        client: &Client,
        bucket: &str,
        region: &str,
        prefix: &str,
        endpoint: &str,
        access_key_id: &str,
        secret_access_key: &str,
        compression: CompressionType,
    ) -> Result<()> {
        let entries = {
            let mut guard = buffer.lock().await;
            if guard.is_empty() {
                return Ok(());
            }
            guard.take()
        };

        // Generate object key with partitioning
        let key = generate_log_key(prefix, compression);

        // Serialize and optionally compress
        let data = serialize_logs(&entries, compression)?;

        // Determine content type
        let content_type = match compression {
            CompressionType::None => "application/x-ndjson",
            CompressionType::Gzip => "application/gzip",
        };

        // Calculate content hash
        let content_hash = {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            hasher.update(&data);
            hex::encode(hasher.finalize())
        };

        let datetime = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = &datetime[0..8];

        let url = format!("{}/{}/{}", endpoint, bucket, key);
        let parsed_url = url::Url::parse(&url)?;
        let host = parsed_url
            .host_str()
            .ok_or_else(|| anyhow!("No host in URL"))?;
        let path = parsed_url.path();

        // Sign request
        let signed_headers = "content-type;host;x-amz-content-sha256;x-amz-date";
        let header_lines = format!(
            "content-type:{}\nhost:{}\nx-amz-content-sha256:{}\nx-amz-date:{}",
            content_type, host, content_hash, datetime
        );

        let canonical_request = format!(
            "PUT\n{}\n\n{}\n\n{}\n{}",
            path, header_lines, signed_headers, content_hash
        );

        let credential_scope = format!("{}/{}/s3/aws4_request", date_stamp, region);
        let canonical_request_hash = {
            use sha2::Digest;
            let mut hasher = sha2::Sha256::new();
            hasher.update(canonical_request.as_bytes());
            hex::encode(hasher.finalize())
        };

        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            datetime, credential_scope, canonical_request_hash
        );

        // Calculate signing key
        use hmac::{Hmac, Mac};
        use sha2::Sha256;
        type HmacSha256 = Hmac<Sha256>;

        let k_date = {
            let mut mac =
                HmacSha256::new_from_slice(format!("AWS4{}", secret_access_key).as_bytes())?;
            mac.update(date_stamp.as_bytes());
            mac.finalize().into_bytes()
        };

        let k_region = {
            let mut mac = HmacSha256::new_from_slice(&k_date)?;
            mac.update(region.as_bytes());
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

        let signature = {
            let mut mac = HmacSha256::new_from_slice(&k_signing)?;
            mac.update(string_to_sign.as_bytes());
            hex::encode(mac.finalize().into_bytes())
        };

        let auth_header = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            access_key_id, credential_scope, signed_headers, signature
        );

        let response = client
            .put(&url)
            .header("Authorization", auth_header)
            .header("x-amz-content-sha256", &content_hash)
            .header("x-amz-date", datetime)
            .header("Content-Type", content_type)
            .body(data)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(anyhow!("S3 PUT failed: {} - {}", status, body));
        }

        tracing::debug!(
            bucket = bucket,
            key = key,
            entries = entries.len(),
            "Flushed logs to S3"
        );

        Ok(())
    }
}

#[async_trait]
impl BucketLogger for S3BucketLogger {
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
        Self::flush_buffer(
            &self.buffer,
            &self.client,
            &self.bucket,
            &self.region,
            &self.prefix,
            &self.endpoint,
            &self.access_key_id,
            &self.secret_access_key,
            self.compression,
        )
        .await
    }

    fn name(&self) -> &str {
        "s3"
    }

    async fn is_available(&self) -> bool {
        // Try a HEAD request to the bucket to check availability
        let url = format!("{}/{}", self.endpoint, self.bucket);

        let content_hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

        match self.sign_request("HEAD", &url, content_hash, None) {
            Ok((auth_header, datetime)) => {
                match self
                    .client
                    .head(&url)
                    .header("Authorization", auth_header)
                    .header("x-amz-content-sha256", content_hash)
                    .header("x-amz-date", datetime)
                    .send()
                    .await
                {
                    Ok(response) => response.status().is_success(),
                    Err(_) => false,
                }
            }
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn test_s3_url_generation() {
        // Test would require a mock S3 client
        // For now, just test the URL format
        let endpoint = "https://s3.us-east-1.amazonaws.com";
        let bucket = "test-bucket";
        let key = "logs/test.jsonl";
        let url = format!("{}/{}/{}", endpoint, bucket, key);
        assert_eq!(
            url,
            "https://s3.us-east-1.amazonaws.com/test-bucket/logs/test.jsonl"
        );
    }
}
