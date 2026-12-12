//! Bucket Logging Module
//!
//! Provides enterprise audit logging to cloud storage (S3/GCS).
//! Supports JSONL format with gzip compression for efficient storage.

mod gcs_logger;
mod s3_logger;

pub use gcs_logger::GcsBucketLogger;
pub use s3_logger::S3BucketLogger;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Bucket logger trait for cloud storage logging
#[async_trait]
pub trait BucketLogger: Send + Sync {
    /// Write a single log entry (will be buffered)
    async fn write_log(&self, log: &BucketLogEntry) -> Result<()>;

    /// Flush buffered logs to storage
    async fn flush(&self) -> Result<()>;

    /// Get the logger name
    fn name(&self) -> &str;

    /// Check if the logger is available
    async fn is_available(&self) -> bool;
}

/// Log entry for bucket storage
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BucketLogEntry {
    /// Unique request ID
    pub id: Uuid,
    /// Timestamp of the request
    pub timestamp: DateTime<Utc>,
    /// User ID if authenticated
    pub user_id: Option<Uuid>,
    /// API key ID used
    pub api_key_id: Option<Uuid>,
    /// Model used
    pub model: String,
    /// Provider name
    pub provider: String,
    /// Request endpoint
    pub endpoint: String,
    /// HTTP method
    pub method: String,
    /// Response status code
    pub status_code: i32,
    /// Request body (may be truncated for large payloads)
    pub request_body: Option<serde_json::Value>,
    /// Response body (may be truncated for large payloads)
    pub response_body: Option<serde_json::Value>,
    /// Error message if any
    pub error_message: Option<String>,
    /// Request latency in milliseconds
    pub latency_ms: i32,
    /// Input token count
    pub input_tokens: Option<i32>,
    /// Output token count
    pub output_tokens: Option<i32>,
    /// Estimated cost
    pub cost: Option<f64>,
    /// Client IP address
    pub client_ip: Option<String>,
    /// User agent
    pub user_agent: Option<String>,
    /// Request headers (sensitive headers filtered)
    pub headers: Option<serde_json::Value>,
    /// Additional metadata
    pub metadata: Option<serde_json::Value>,
}

impl BucketLogEntry {
    /// Convert to JSONL format (single line JSON)
    pub fn to_jsonl(&self) -> Result<String> {
        let json = serde_json::to_string(self)?;
        Ok(format!("{}\n", json))
    }
}

/// Compression type for bucket logs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CompressionType {
    /// No compression
    None,
    /// Gzip compression (default)
    #[default]
    Gzip,
}

/// Configuration for bucket logging
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BucketLoggingConfig {
    /// Enable bucket logging
    #[serde(default)]
    pub enabled: bool,

    /// Provider type: "s3" or "gcs"
    pub provider: String,

    /// S3-specific configuration
    pub s3: Option<S3LoggingConfig>,

    /// GCS-specific configuration
    pub gcs: Option<GcsLoggingConfig>,

    /// Batch size before flushing
    #[serde(default = "default_batch_size")]
    pub batch_size: usize,

    /// Flush interval in milliseconds
    #[serde(default = "default_flush_interval")]
    pub flush_interval_ms: u64,

    /// Compression type
    #[serde(default)]
    pub compression: CompressionType,
}

fn default_batch_size() -> usize {
    1000
}

fn default_flush_interval() -> u64 {
    30000
}

/// S3-specific logging configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3LoggingConfig {
    /// S3 bucket name
    pub bucket: String,
    /// AWS region
    pub region: String,
    /// Key prefix for logs
    #[serde(default = "default_prefix")]
    pub prefix: String,
    /// AWS access key ID
    pub access_key_id: Option<String>,
    /// AWS secret access key
    pub secret_access_key: Option<String>,
    /// Custom endpoint URL (for MinIO, LocalStack, etc.)
    pub endpoint_url: Option<String>,
}

fn default_prefix() -> String {
    "request-logs".to_string()
}

/// GCS-specific logging configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GcsLoggingConfig {
    /// GCS bucket name
    pub bucket: String,
    /// GCP project ID
    pub project_id: String,
    /// Key prefix for logs
    #[serde(default = "default_prefix")]
    pub prefix: String,
    /// Service account credentials file path
    pub credentials_file: Option<String>,
}

/// Log buffer for batching
pub struct LogBuffer {
    entries: Vec<BucketLogEntry>,
    batch_size: usize,
}

impl LogBuffer {
    pub fn new(batch_size: usize) -> Self {
        Self {
            entries: Vec::with_capacity(batch_size),
            batch_size,
        }
    }

    pub fn push(&mut self, entry: BucketLogEntry) -> bool {
        self.entries.push(entry);
        self.entries.len() >= self.batch_size
    }

    pub fn take(&mut self) -> Vec<BucketLogEntry> {
        std::mem::take(&mut self.entries)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Generate a partitioned object key for logs
/// Format: {prefix}/YYYY/MM/DD/HH/logs-{timestamp}-{uuid}.jsonl.gz
pub fn generate_log_key(prefix: &str, compression: CompressionType) -> String {
    let now = Utc::now();
    let year = now.format("%Y");
    let month = now.format("%m");
    let day = now.format("%d");
    let hour = now.format("%H");
    let timestamp = now.format("%Y%m%d%H%M%S");
    let uuid = Uuid::new_v4();

    let extension = match compression {
        CompressionType::None => "jsonl",
        CompressionType::Gzip => "jsonl.gz",
    };

    if prefix.is_empty() {
        format!(
            "{}/{}/{}/{}/logs-{}-{}.{}",
            year, month, day, hour, timestamp, uuid, extension
        )
    } else {
        format!(
            "{}/{}/{}/{}/{}/logs-{}-{}.{}",
            prefix, year, month, day, hour, timestamp, uuid, extension
        )
    }
}

/// Serialize log entries to JSONL format with optional compression
pub fn serialize_logs(entries: &[BucketLogEntry], compression: CompressionType) -> Result<Vec<u8>> {
    // First, serialize to JSONL
    let mut jsonl = String::new();
    for entry in entries {
        jsonl.push_str(&entry.to_jsonl()?);
    }

    match compression {
        CompressionType::None => Ok(jsonl.into_bytes()),
        CompressionType::Gzip => {
            let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(jsonl.as_bytes())?;
            Ok(encoder.finish()?)
        }
    }
}

/// Bucket logger manager for handling multiple loggers
pub struct BucketLoggerManager {
    loggers: Vec<Arc<dyn BucketLogger>>,
    buffer: Arc<Mutex<LogBuffer>>,
    batch_size: usize,
}

impl BucketLoggerManager {
    /// Create a new bucket logger manager
    pub fn new(batch_size: usize) -> Self {
        Self {
            loggers: Vec::new(),
            buffer: Arc::new(Mutex::new(LogBuffer::new(batch_size))),
            batch_size,
        }
    }

    /// Add a logger
    pub fn add_logger(&mut self, logger: Arc<dyn BucketLogger>) {
        self.loggers.push(logger);
    }

    /// Check if any loggers are registered
    pub fn has_loggers(&self) -> bool {
        !self.loggers.is_empty()
    }

    /// Write a log entry (buffered)
    pub async fn write_log(&self, entry: BucketLogEntry) {
        let should_flush = {
            let mut buffer = self.buffer.lock().await;
            buffer.push(entry)
        };

        if should_flush {
            self.flush().await;
        }
    }

    /// Flush all buffered logs
    pub async fn flush(&self) {
        let entries = {
            let mut buffer = self.buffer.lock().await;
            buffer.take()
        };

        if entries.is_empty() {
            return;
        }

        for logger in &self.loggers {
            for entry in &entries {
                if let Err(e) = logger.write_log(entry).await {
                    tracing::warn!(
                        logger = logger.name(),
                        error = %e,
                        "Failed to write log entry"
                    );
                }
            }

            if let Err(e) = logger.flush().await {
                tracing::warn!(
                    logger = logger.name(),
                    error = %e,
                    "Failed to flush logs"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_log_key_with_prefix() {
        let key = generate_log_key("request-logs", CompressionType::Gzip);
        assert!(key.starts_with("request-logs/"));
        assert!(key.ends_with(".jsonl.gz"));
        assert!(key.contains("/logs-"));
    }

    #[test]
    fn test_generate_log_key_no_compression() {
        let key = generate_log_key("audit", CompressionType::None);
        assert!(key.starts_with("audit/"));
        assert!(key.ends_with(".jsonl"));
    }

    #[test]
    fn test_log_entry_to_jsonl() {
        let entry = BucketLogEntry {
            id: Uuid::new_v4(),
            timestamp: Utc::now(),
            user_id: None,
            api_key_id: None,
            model: "gpt-4".to_string(),
            provider: "openai".to_string(),
            endpoint: "/v1/chat/completions".to_string(),
            method: "POST".to_string(),
            status_code: 200,
            request_body: None,
            response_body: None,
            error_message: None,
            latency_ms: 150,
            input_tokens: Some(100),
            output_tokens: Some(50),
            cost: Some(0.01),
            client_ip: Some("127.0.0.1".to_string()),
            user_agent: Some("test-agent".to_string()),
            headers: None,
            metadata: None,
        };

        let jsonl = entry.to_jsonl().unwrap();
        assert!(jsonl.ends_with('\n'));
        assert!(jsonl.contains("gpt-4"));
        assert!(jsonl.contains("openai"));
    }

    #[test]
    fn test_serialize_logs_uncompressed() {
        let entries = vec![BucketLogEntry {
            id: Uuid::new_v4(),
            timestamp: Utc::now(),
            user_id: None,
            api_key_id: None,
            model: "test".to_string(),
            provider: "test".to_string(),
            endpoint: "/test".to_string(),
            method: "GET".to_string(),
            status_code: 200,
            request_body: None,
            response_body: None,
            error_message: None,
            latency_ms: 10,
            input_tokens: None,
            output_tokens: None,
            cost: None,
            client_ip: None,
            user_agent: None,
            headers: None,
            metadata: None,
        }];

        let data = serialize_logs(&entries, CompressionType::None).unwrap();
        let text = String::from_utf8(data).unwrap();
        assert!(text.contains("test"));
    }

    #[test]
    fn test_log_buffer() {
        let mut buffer = LogBuffer::new(3);

        let entry = BucketLogEntry {
            id: Uuid::new_v4(),
            timestamp: Utc::now(),
            user_id: None,
            api_key_id: None,
            model: "test".to_string(),
            provider: "test".to_string(),
            endpoint: "/test".to_string(),
            method: "GET".to_string(),
            status_code: 200,
            request_body: None,
            response_body: None,
            error_message: None,
            latency_ms: 10,
            input_tokens: None,
            output_tokens: None,
            cost: None,
            client_ip: None,
            user_agent: None,
            headers: None,
            metadata: None,
        };

        // First two entries shouldn't trigger flush
        assert!(!buffer.push(entry.clone()));
        assert!(!buffer.push(entry.clone()));
        // Third entry should trigger flush
        assert!(buffer.push(entry.clone()));

        assert_eq!(buffer.len(), 3);
        let taken = buffer.take();
        assert_eq!(taken.len(), 3);
        assert!(buffer.is_empty());
    }
}
