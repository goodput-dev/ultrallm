//! Batch processor for background job processing
//!
//! Processes batch jobs by reading JSONL input files, executing requests,
//! and generating output files.

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::proxy::config::ProxyConfig;
use crate::proxy::database::{BatchJob, BatchRequestItem, DatabaseAdapter};

/// Batch processor for asynchronous job execution
pub struct BatchProcessor {
    database: Arc<dyn DatabaseAdapter>,
    config: Arc<ProxyConfig>,
}

/// JSONL request format
#[derive(Debug, Deserialize)]
struct BatchRequestLine {
    custom_id: String,
    method: String,
    url: String,
    body: serde_json::Value,
}

/// JSONL response format
#[derive(Debug, Serialize)]
struct BatchResponseLine {
    id: String,
    custom_id: String,
    response: Option<BatchResponse>,
    error: Option<BatchError>,
}

#[derive(Debug, Serialize)]
struct BatchResponse {
    status_code: i32,
    body: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct BatchError {
    code: String,
    message: String,
}

impl BatchProcessor {
    /// Create a new batch processor
    pub fn new(database: Arc<dyn DatabaseAdapter>, config: Arc<ProxyConfig>) -> Self {
        Self { database, config }
    }

    /// Start the background batch processor
    pub async fn run(&self) {
        tracing::info!("Starting batch processor");

        loop {
            // Query pending batches
            let batch_job_repo = self.database.batch_jobs();
            match batch_job_repo.get_pending().await {
                Ok(batches) => {
                    for batch in batches {
                        let db = Arc::clone(&self.database);
                        let config = Arc::clone(&self.config);

                        // Process each batch in a separate task
                        tokio::spawn(async move {
                            if let Err(err) = process_batch(db, config, batch.id.clone()).await {
                                tracing::error!("Failed to process batch {}: {}", batch.id, err);
                            }
                        });
                    }
                }
                Err(err) => {
                    tracing::error!("Failed to query pending batches: {}", err);
                }
            }

            // Wait before checking for new batches
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    }
}

/// Why a batch line can't run, or `None` if it targets the batch endpoint with POST.
/// The URL may carry a query string, which is ignored for the comparison.
fn line_target_error(item: &BatchRequestItem, endpoint: &str) -> Option<String> {
    if !item.method.eq_ignore_ascii_case("POST") {
        return Some(format!(
            "method must be POST, got {}",
            item.method.chars().take(16).collect::<String>()
        ));
    }
    let path = item.url.split('?').next().unwrap_or_default();
    if path != endpoint {
        return Some(format!(
            "url must be the batch endpoint {endpoint}, got {}",
            item.url.chars().take(128).collect::<String>()
        ));
    }
    None
}

/// Process a single batch job
async fn process_batch(
    database: Arc<dyn DatabaseAdapter>,
    config: Arc<ProxyConfig>,
    batch_id: String,
) -> anyhow::Result<()> {
    let batch_job_repo = database.batch_jobs();
    let batch_file_repo = database.batch_files();
    let batch_item_repo = database.batch_request_items();

    // Get the batch job
    let batch = match batch_job_repo.get(&batch_id).await? {
        Some(b) => b,
        None => {
            tracing::warn!("Batch {} not found", batch_id);
            return Ok(());
        }
    };

    // Only process batches in validating or in_progress state
    if batch.status != "validating" && batch.status != "in_progress" {
        return Ok(());
    }

    // Set status to in_progress if still validating
    if batch.status == "validating" {
        batch_job_repo.set_in_progress(&batch_id).await?;
    }

    // Get the input file
    let input_file_id = match &batch.input_file_id {
        Some(id) => id,
        None => {
            batch_job_repo
                .set_failed(&batch_id, "No input file specified")
                .await?;
            return Ok(());
        }
    };

    let input_file = match batch_file_repo.get(input_file_id).await? {
        Some(f) => f,
        None => {
            batch_job_repo
                .set_failed(&batch_id, "Input file not found")
                .await?;
            return Ok(());
        }
    };

    // Get storage path
    let storage_path = match &input_file.storage_path {
        Some(p) => p,
        None => {
            batch_job_repo
                .set_failed(&batch_id, "Input file has no storage path")
                .await?;
            return Ok(());
        }
    };

    // Read and parse the JSONL file
    let file = match tokio::fs::File::open(storage_path).await {
        Ok(f) => f,
        Err(err) => {
            batch_job_repo
                .set_failed(&batch_id, &format!("Failed to open input file: {}", err))
                .await?;
            return Ok(());
        }
    };

    let reader = BufReader::new(file);
    let mut lines = reader.lines();
    let mut request_items = Vec::new();
    let mut line_num = 0;

    while let Some(line) = lines.next_line().await? {
        line_num += 1;
        if line.trim().is_empty() {
            continue;
        }

        match serde_json::from_str::<BatchRequestLine>(&line) {
            Ok(req) => {
                request_items.push(BatchRequestItem {
                    id: format!("req_{}", uuid::Uuid::new_v4().to_string().replace("-", "")),
                    batch_id: batch_id.clone(),
                    custom_id: req.custom_id,
                    method: req.method,
                    url: req.url,
                    body: serde_json::to_string(&req.body).unwrap_or_default(),
                    status: "pending".to_string(),
                    response_status_code: None,
                    response_body: None,
                    error_message: None,
                    created_at: Utc::now(),
                    completed_at: None,
                });
            }
            Err(err) => {
                tracing::warn!(
                    "Failed to parse line {} in batch {}: {}",
                    line_num,
                    batch_id,
                    err
                );
            }
        }
    }

    if request_items.is_empty() {
        batch_job_repo
            .set_failed(&batch_id, "No valid requests in input file")
            .await?;
        return Ok(());
    }

    // Store request items and update count
    let request_count = request_items.len() as i32;
    batch_item_repo.create_bulk(&request_items).await?;
    batch_job_repo
        .set_request_count(&batch_id, request_count)
        .await?;

    // Process each request
    let http_client = reqwest::Client::new();
    let mut completed_count = 0;
    let mut failed_count = 0;

    // Get base URL from config (using accessor methods)
    let server_config = config.server();
    let auth_config = config.auth();
    let base_url = format!("http://{}:{}", server_config.host, server_config.port);

    // Run each line as the batch's owner, so its permissions, model allow-list,
    // budgets and rate limits apply and spend is attributed to it. The master key only
    // authenticates the processor; the owner headers say whom the line runs as.
    let owner_key_id = batch.api_key_id.clone();
    let owner_user_id = if owner_key_id.is_none() {
        batch.user_id.clone()
    } else {
        None
    };

    for item in &request_items {
        // Every line must target the batch's own endpoint (as in OpenAI's Batch API);
        // anything else, an admin route for instance, is refused.
        if let Some(reason) = line_target_error(item, &batch.endpoint) {
            batch_item_repo.update_failed(&item.id, &reason).await?;
            failed_count += 1;
            batch_job_repo
                .update_progress(&batch_id, completed_count, failed_count)
                .await?;
            continue;
        }

        // Build the request URL
        let url = format!("{}{}", base_url, batch.endpoint);

        // Execute the request
        let mut request_builder = http_client
            .request(
                reqwest::Method::from_bytes(item.method.as_bytes())
                    .unwrap_or(reqwest::Method::POST),
                &url,
            )
            .header("Content-Type", "application/json")
            .body(item.body.clone());

        if let Some(ref master_key) = auth_config.master_key {
            request_builder =
                request_builder.header("Authorization", format!("Bearer {}", master_key));
        }
        if let Some(ref key_id) = owner_key_id {
            request_builder =
                request_builder.header(crate::proxy::middleware::BATCH_API_KEY_ID_HEADER, key_id);
        } else if let Some(ref user_id) = owner_user_id {
            request_builder =
                request_builder.header(crate::proxy::middleware::BATCH_USER_ID_HEADER, user_id);
        }

        let result = request_builder.send().await;

        match result {
            Ok(response) => {
                let status_code = response.status().as_u16() as i32;
                let body = response.text().await.unwrap_or_default();

                if (200..300).contains(&status_code) {
                    batch_item_repo
                        .update_completed(&item.id, status_code, &body)
                        .await?;
                    completed_count += 1;
                } else {
                    batch_item_repo
                        .update_failed(&item.id, &format!("HTTP {}: {}", status_code, body))
                        .await?;
                    failed_count += 1;
                }
            }
            Err(err) => {
                batch_item_repo
                    .update_failed(&item.id, &err.to_string())
                    .await?;
                failed_count += 1;
            }
        }

        // Update progress
        batch_job_repo
            .update_progress(&batch_id, completed_count, failed_count)
            .await?;
    }

    // Set to finalizing
    batch_job_repo.set_finalizing(&batch_id).await?;

    // Generate output file
    let output_file_id = generate_output_file(&database, &batch_id, &batch, false).await?;
    let error_file_id = if failed_count > 0 {
        Some(generate_output_file(&database, &batch_id, &batch, true).await?)
    } else {
        None
    };

    // Mark as completed
    batch_job_repo
        .set_completed(&batch_id, Some(&output_file_id), error_file_id.as_deref())
        .await?;

    tracing::info!(
        "Batch {} completed: {} succeeded, {} failed",
        batch_id,
        completed_count,
        failed_count
    );

    Ok(())
}

/// Generate output JSONL file
async fn generate_output_file(
    database: &Arc<dyn DatabaseAdapter>,
    batch_id: &str,
    batch: &BatchJob,
    errors_only: bool,
) -> anyhow::Result<String> {
    let batch_file_repo = database.batch_files();
    let batch_item_repo = database.batch_request_items();

    // Get all items for this batch
    let items = batch_item_repo.get_all_for_batch(batch_id).await?;

    // Create output file
    let file_id = format!("file-{}", uuid::Uuid::new_v4().to_string().replace("-", ""));
    let filename = if errors_only {
        format!("{}_errors.jsonl", batch_id)
    } else {
        format!("{}_output.jsonl", batch_id)
    };
    let storage_dir = std::env::var("ULTRALLM_FILE_STORAGE")
        .unwrap_or_else(|_| "/tmp/ultrallm_files".to_string());
    let storage_path = format!("{}/{}", storage_dir, file_id);

    // Ensure directory exists
    tokio::fs::create_dir_all(&storage_dir).await?;

    // Write JSONL output
    let mut file = tokio::fs::File::create(&storage_path).await?;
    let mut bytes_written = 0i64;

    for item in items {
        // Filter based on errors_only flag
        if errors_only && item.status != "failed" {
            continue;
        }
        if !errors_only && item.status == "failed" {
            continue;
        }

        let response_line = BatchResponseLine {
            id: item.id.clone(),
            custom_id: item.custom_id.clone(),
            response: if item.status == "completed" {
                Some(BatchResponse {
                    status_code: item.response_status_code.unwrap_or(200),
                    body: serde_json::from_str(&item.response_body.unwrap_or_default())
                        .unwrap_or(serde_json::Value::Null),
                })
            } else {
                None
            },
            error: if item.status == "failed" {
                Some(BatchError {
                    code: "request_failed".to_string(),
                    message: item.error_message.unwrap_or_default(),
                })
            } else {
                None
            },
        };

        let line = serde_json::to_string(&response_line)? + "\n";
        file.write_all(line.as_bytes()).await?;
        bytes_written += line.len() as i64;
    }

    file.flush().await?;

    // Create file record
    let batch_file = crate::proxy::database::BatchFile {
        id: file_id.clone(),
        user_id: batch.user_id.clone(),
        purpose: "batch_output".to_string(),
        filename,
        bytes: bytes_written,
        status: "processed".to_string(),
        storage_path: Some(storage_path),
        created_at: Utc::now(),
    };

    batch_file_repo.create(&batch_file).await?;

    Ok(file_id)
}

#[cfg(test)]
mod line_target_tests {
    use super::*;

    fn item(method: &str, url: &str) -> BatchRequestItem {
        BatchRequestItem {
            id: "req_1".into(),
            batch_id: "batch_1".into(),
            custom_id: "line-1".into(),
            method: method.into(),
            url: url.into(),
            body: "{}".into(),
            status: "pending".into(),
            response_status_code: None,
            response_body: None,
            error_message: None,
            created_at: Utc::now(),
            completed_at: None,
        }
    }

    #[test]
    fn only_the_batch_endpoint_is_allowed() {
        let ep = "/v1/chat/completions";
        assert_eq!(line_target_error(&item("POST", ep), ep), None);
        assert_eq!(line_target_error(&item("post", ep), ep), None);
        assert!(line_target_error(&item("POST", "/admin/users"), ep).is_some());
        assert!(line_target_error(&item("POST", "/key/generate"), ep).is_some());
        assert!(line_target_error(&item("POST", "/v1/embeddings"), ep).is_some());
        assert!(
            line_target_error(&item("POST", "/v1/chat/completions/../../admin/users"), ep)
                .is_some()
        );
        assert!(line_target_error(&item("DELETE", ep), ep).is_some());
    }
}
