//! Batch repository implementations
//!
//! Provides database operations for batch jobs, files, and request items.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Pool, Postgres, Row, Sqlite};

// ============================================================================
// Models
// ============================================================================

/// Batch file record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchFile {
    pub id: String,
    pub user_id: Option<String>,
    pub purpose: String,
    pub filename: String,
    pub bytes: i64,
    pub status: String,
    pub storage_path: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Batch job record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchJob {
    pub id: String,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub endpoint: String,
    pub status: String,
    pub input_file_id: Option<String>,
    pub output_file_id: Option<String>,
    pub error_file_id: Option<String>,
    pub request_count: i32,
    pub completed_count: i32,
    pub failed_count: i32,
    pub completion_window: String,
    pub metadata: Option<String>,
    pub errors: Option<String>,
    pub created_at: DateTime<Utc>,
    pub in_progress_at: Option<DateTime<Utc>>,
    pub finalizing_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
}

/// Batch request item record
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchRequestItem {
    pub id: String,
    pub batch_id: String,
    pub custom_id: String,
    pub method: String,
    pub url: String,
    pub body: String,
    pub status: String,
    pub response_status_code: Option<i32>,
    pub response_body: Option<String>,
    pub error_message: Option<String>,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

// ============================================================================
// Repository Traits
// ============================================================================

/// Batch file repository trait
#[async_trait]
pub trait BatchFileRepository: Send + Sync {
    async fn create(&self, file: &BatchFile) -> Result<BatchFile>;
    async fn get(&self, id: &str) -> Result<Option<BatchFile>>;
    async fn get_by_user(&self, user_id: &str, limit: i64) -> Result<Vec<BatchFile>>;
    async fn get_all(&self, limit: i64) -> Result<Vec<BatchFile>>;
    async fn update_status(&self, id: &str, status: &str) -> Result<()>;
    async fn delete(&self, id: &str) -> Result<()>;
}

/// Batch job repository trait
#[async_trait]
pub trait BatchJobRepository: Send + Sync {
    async fn create(&self, job: &BatchJob) -> Result<BatchJob>;
    async fn get(&self, id: &str) -> Result<Option<BatchJob>>;
    async fn get_by_user(
        &self,
        user_id: &str,
        limit: i64,
        after: Option<&str>,
    ) -> Result<Vec<BatchJob>>;
    async fn get_all(&self, limit: i64, after: Option<&str>) -> Result<Vec<BatchJob>>;
    async fn get_pending(&self) -> Result<Vec<BatchJob>>;
    async fn update_status(&self, id: &str, status: &str) -> Result<()>;
    async fn update_progress(&self, id: &str, completed: i32, failed: i32) -> Result<()>;
    async fn set_in_progress(&self, id: &str) -> Result<()>;
    async fn set_finalizing(&self, id: &str) -> Result<()>;
    async fn set_completed(
        &self,
        id: &str,
        output_file_id: Option<&str>,
        error_file_id: Option<&str>,
    ) -> Result<()>;
    async fn set_failed(&self, id: &str, error: &str) -> Result<()>;
    async fn set_cancelled(&self, id: &str) -> Result<()>;
    async fn set_request_count(&self, id: &str, count: i32) -> Result<()>;
}

/// Batch request item repository trait
#[async_trait]
pub trait BatchRequestItemRepository: Send + Sync {
    async fn create_bulk(&self, items: &[BatchRequestItem]) -> Result<()>;
    async fn get_pending(&self, batch_id: &str, limit: i64) -> Result<Vec<BatchRequestItem>>;
    async fn update_completed(&self, id: &str, status_code: i32, response_body: &str)
        -> Result<()>;
    async fn update_failed(&self, id: &str, error_message: &str) -> Result<()>;
    async fn get_all_for_batch(&self, batch_id: &str) -> Result<Vec<BatchRequestItem>>;
}

// ============================================================================
// SQLite Implementation
// ============================================================================

/// SQLite batch file repository
pub struct SqliteBatchFileRepository {
    pool: Pool<Sqlite>,
}

impl SqliteBatchFileRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BatchFileRepository for SqliteBatchFileRepository {
    async fn create(&self, file: &BatchFile) -> Result<BatchFile> {
        sqlx::query(
            "INSERT INTO batch_files (id, user_id, purpose, filename, bytes, status, storage_path, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(&file.id)
        .bind(&file.user_id)
        .bind(&file.purpose)
        .bind(&file.filename)
        .bind(file.bytes)
        .bind(&file.status)
        .bind(&file.storage_path)
        .bind(file.created_at)
        .execute(&self.pool)
        .await?;

        Ok(file.clone())
    }

    async fn get(&self, id: &str) -> Result<Option<BatchFile>> {
        let row = sqlx::query(
            "SELECT id, user_id, purpose, filename, bytes, status, storage_path, created_at
             FROM batch_files WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(BatchFile {
                id: r.get("id"),
                user_id: r.get("user_id"),
                purpose: r.get("purpose"),
                filename: r.get("filename"),
                bytes: r.get("bytes"),
                status: r.get("status"),
                storage_path: r.get("storage_path"),
                created_at: r.get("created_at"),
            })),
            None => Ok(None),
        }
    }

    async fn get_by_user(&self, user_id: &str, limit: i64) -> Result<Vec<BatchFile>> {
        let rows = sqlx::query(
            "SELECT id, user_id, purpose, filename, bytes, status, storage_path, created_at
             FROM batch_files WHERE user_id = ? ORDER BY created_at DESC LIMIT ?",
        )
        .bind(user_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let files = rows
            .into_iter()
            .map(|r| BatchFile {
                id: r.get("id"),
                user_id: r.get("user_id"),
                purpose: r.get("purpose"),
                filename: r.get("filename"),
                bytes: r.get("bytes"),
                status: r.get("status"),
                storage_path: r.get("storage_path"),
                created_at: r.get("created_at"),
            })
            .collect();

        Ok(files)
    }

    async fn get_all(&self, limit: i64) -> Result<Vec<BatchFile>> {
        let rows = sqlx::query(
            "SELECT id, user_id, purpose, filename, bytes, status, storage_path, created_at
             FROM batch_files ORDER BY created_at DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let files = rows
            .into_iter()
            .map(|r| BatchFile {
                id: r.get("id"),
                user_id: r.get("user_id"),
                purpose: r.get("purpose"),
                filename: r.get("filename"),
                bytes: r.get("bytes"),
                status: r.get("status"),
                storage_path: r.get("storage_path"),
                created_at: r.get("created_at"),
            })
            .collect();

        Ok(files)
    }

    async fn update_status(&self, id: &str, status: &str) -> Result<()> {
        sqlx::query("UPDATE batch_files SET status = ? WHERE id = ?")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete(&self, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM batch_files WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// SQLite batch job repository
pub struct SqliteBatchJobRepository {
    pool: Pool<Sqlite>,
}

impl SqliteBatchJobRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BatchJobRepository for SqliteBatchJobRepository {
    async fn create(&self, job: &BatchJob) -> Result<BatchJob> {
        sqlx::query(
            "INSERT INTO batch_jobs (id, user_id, api_key_id, endpoint, status, input_file_id,
             output_file_id, error_file_id, request_count, completed_count, failed_count,
             completion_window, metadata, errors, created_at, expires_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&job.id)
        .bind(&job.user_id)
        .bind(&job.api_key_id)
        .bind(&job.endpoint)
        .bind(&job.status)
        .bind(&job.input_file_id)
        .bind(&job.output_file_id)
        .bind(&job.error_file_id)
        .bind(job.request_count)
        .bind(job.completed_count)
        .bind(job.failed_count)
        .bind(&job.completion_window)
        .bind(&job.metadata)
        .bind(&job.errors)
        .bind(job.created_at)
        .bind(job.expires_at)
        .execute(&self.pool)
        .await?;

        Ok(job.clone())
    }

    async fn get(&self, id: &str) -> Result<Option<BatchJob>> {
        let row = sqlx::query(
            "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
             error_file_id, request_count, completed_count, failed_count, completion_window,
             metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
             expires_at, cancelled_at FROM batch_jobs WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })),
            None => Ok(None),
        }
    }

    async fn get_by_user(
        &self,
        user_id: &str,
        limit: i64,
        after: Option<&str>,
    ) -> Result<Vec<BatchJob>> {
        let query = if after.is_some() {
            "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
             error_file_id, request_count, completed_count, failed_count, completion_window,
             metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
             expires_at, cancelled_at FROM batch_jobs
             WHERE user_id = ? AND id < ? ORDER BY created_at DESC LIMIT ?"
        } else {
            "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
             error_file_id, request_count, completed_count, failed_count, completion_window,
             metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
             expires_at, cancelled_at FROM batch_jobs
             WHERE user_id = ? ORDER BY created_at DESC LIMIT ?"
        };

        let rows = if let Some(after_id) = after {
            sqlx::query(query)
                .bind(user_id)
                .bind(after_id)
                .bind(limit)
                .fetch_all(&self.pool)
                .await?
        } else {
            sqlx::query(
                "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
                 error_file_id, request_count, completed_count, failed_count, completion_window,
                 metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
                 expires_at, cancelled_at FROM batch_jobs
                 WHERE user_id = ? ORDER BY created_at DESC LIMIT ?",
            )
            .bind(user_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        };

        let jobs = rows
            .into_iter()
            .map(|r| BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })
            .collect();

        Ok(jobs)
    }

    async fn get_all(&self, limit: i64, after: Option<&str>) -> Result<Vec<BatchJob>> {
        let rows = if let Some(after_id) = after {
            sqlx::query(
                "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
                 error_file_id, request_count, completed_count, failed_count, completion_window,
                 metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
                 expires_at, cancelled_at FROM batch_jobs
                 WHERE id < ? ORDER BY created_at DESC LIMIT ?",
            )
            .bind(after_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query(
                "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
                 error_file_id, request_count, completed_count, failed_count, completion_window,
                 metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
                 expires_at, cancelled_at FROM batch_jobs
                 ORDER BY created_at DESC LIMIT ?",
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        };

        let jobs = rows
            .into_iter()
            .map(|r| BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })
            .collect();

        Ok(jobs)
    }

    async fn get_pending(&self) -> Result<Vec<BatchJob>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
             error_file_id, request_count, completed_count, failed_count, completion_window,
             metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
             expires_at, cancelled_at FROM batch_jobs
             WHERE status IN ('validating', 'in_progress') ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        let jobs = rows
            .into_iter()
            .map(|r| BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })
            .collect();

        Ok(jobs)
    }

    async fn update_status(&self, id: &str, status: &str) -> Result<()> {
        sqlx::query("UPDATE batch_jobs SET status = ? WHERE id = ?")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn update_progress(&self, id: &str, completed: i32, failed: i32) -> Result<()> {
        sqlx::query("UPDATE batch_jobs SET completed_count = ?, failed_count = ? WHERE id = ?")
            .bind(completed)
            .bind(failed)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn set_in_progress(&self, id: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_jobs SET status = 'in_progress', in_progress_at = ? WHERE id = ?",
        )
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn set_finalizing(&self, id: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query("UPDATE batch_jobs SET status = 'finalizing', finalizing_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn set_completed(
        &self,
        id: &str,
        output_file_id: Option<&str>,
        error_file_id: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_jobs SET status = 'completed', completed_at = ?,
             output_file_id = ?, error_file_id = ? WHERE id = ?",
        )
        .bind(now)
        .bind(output_file_id)
        .bind(error_file_id)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn set_failed(&self, id: &str, error: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_jobs SET status = 'failed', errors = ?, completed_at = ? WHERE id = ?",
        )
        .bind(error)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn set_cancelled(&self, id: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query("UPDATE batch_jobs SET status = 'cancelled', cancelled_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn set_request_count(&self, id: &str, count: i32) -> Result<()> {
        sqlx::query("UPDATE batch_jobs SET request_count = ? WHERE id = ?")
            .bind(count)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// SQLite batch request item repository
pub struct SqliteBatchRequestItemRepository {
    pool: Pool<Sqlite>,
}

impl SqliteBatchRequestItemRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BatchRequestItemRepository for SqliteBatchRequestItemRepository {
    async fn create_bulk(&self, items: &[BatchRequestItem]) -> Result<()> {
        for item in items {
            sqlx::query(
                "INSERT INTO batch_request_items (id, batch_id, custom_id, method, url, body, status, created_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
            )
            .bind(&item.id)
            .bind(&item.batch_id)
            .bind(&item.custom_id)
            .bind(&item.method)
            .bind(&item.url)
            .bind(&item.body)
            .bind(&item.status)
            .bind(item.created_at)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    async fn get_pending(&self, batch_id: &str, limit: i64) -> Result<Vec<BatchRequestItem>> {
        let rows = sqlx::query(
            "SELECT id, batch_id, custom_id, method, url, body, status, response_status_code,
             response_body, error_message, created_at, completed_at
             FROM batch_request_items WHERE batch_id = ? AND status = 'pending' LIMIT ?",
        )
        .bind(batch_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let items = rows
            .into_iter()
            .map(|r| BatchRequestItem {
                id: r.get("id"),
                batch_id: r.get("batch_id"),
                custom_id: r.get("custom_id"),
                method: r.get("method"),
                url: r.get("url"),
                body: r.get("body"),
                status: r.get("status"),
                response_status_code: r.get("response_status_code"),
                response_body: r.get("response_body"),
                error_message: r.get("error_message"),
                created_at: r.get("created_at"),
                completed_at: r.get("completed_at"),
            })
            .collect();

        Ok(items)
    }

    async fn update_completed(
        &self,
        id: &str,
        status_code: i32,
        response_body: &str,
    ) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_request_items SET status = 'completed', response_status_code = ?,
             response_body = ?, completed_at = ? WHERE id = ?",
        )
        .bind(status_code)
        .bind(response_body)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn update_failed(&self, id: &str, error_message: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_request_items SET status = 'failed', error_message = ?, completed_at = ? WHERE id = ?"
        )
            .bind(error_message)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn get_all_for_batch(&self, batch_id: &str) -> Result<Vec<BatchRequestItem>> {
        let rows = sqlx::query(
            "SELECT id, batch_id, custom_id, method, url, body, status, response_status_code,
             response_body, error_message, created_at, completed_at
             FROM batch_request_items WHERE batch_id = ? ORDER BY created_at ASC",
        )
        .bind(batch_id)
        .fetch_all(&self.pool)
        .await?;

        let items = rows
            .into_iter()
            .map(|r| BatchRequestItem {
                id: r.get("id"),
                batch_id: r.get("batch_id"),
                custom_id: r.get("custom_id"),
                method: r.get("method"),
                url: r.get("url"),
                body: r.get("body"),
                status: r.get("status"),
                response_status_code: r.get("response_status_code"),
                response_body: r.get("response_body"),
                error_message: r.get("error_message"),
                created_at: r.get("created_at"),
                completed_at: r.get("completed_at"),
            })
            .collect();

        Ok(items)
    }
}

// ============================================================================
// PostgreSQL Implementation
// ============================================================================

/// PostgreSQL batch file repository
pub struct PostgresBatchFileRepository {
    pool: Pool<Postgres>,
}

impl PostgresBatchFileRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BatchFileRepository for PostgresBatchFileRepository {
    async fn create(&self, file: &BatchFile) -> Result<BatchFile> {
        sqlx::query(
            "INSERT INTO batch_files (id, user_id, purpose, filename, bytes, status, storage_path, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"
        )
        .bind(&file.id)
        .bind(&file.user_id)
        .bind(&file.purpose)
        .bind(&file.filename)
        .bind(file.bytes)
        .bind(&file.status)
        .bind(&file.storage_path)
        .bind(file.created_at)
        .execute(&self.pool)
        .await?;

        Ok(file.clone())
    }

    async fn get(&self, id: &str) -> Result<Option<BatchFile>> {
        let row = sqlx::query(
            "SELECT id, user_id, purpose, filename, bytes, status, storage_path, created_at
             FROM batch_files WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(BatchFile {
                id: r.get("id"),
                user_id: r.get("user_id"),
                purpose: r.get("purpose"),
                filename: r.get("filename"),
                bytes: r.get("bytes"),
                status: r.get("status"),
                storage_path: r.get("storage_path"),
                created_at: r.get("created_at"),
            })),
            None => Ok(None),
        }
    }

    async fn get_by_user(&self, user_id: &str, limit: i64) -> Result<Vec<BatchFile>> {
        let rows = sqlx::query(
            "SELECT id, user_id, purpose, filename, bytes, status, storage_path, created_at
             FROM batch_files WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(user_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let files = rows
            .into_iter()
            .map(|r| BatchFile {
                id: r.get("id"),
                user_id: r.get("user_id"),
                purpose: r.get("purpose"),
                filename: r.get("filename"),
                bytes: r.get("bytes"),
                status: r.get("status"),
                storage_path: r.get("storage_path"),
                created_at: r.get("created_at"),
            })
            .collect();

        Ok(files)
    }

    async fn get_all(&self, limit: i64) -> Result<Vec<BatchFile>> {
        let rows = sqlx::query(
            "SELECT id, user_id, purpose, filename, bytes, status, storage_path, created_at
             FROM batch_files ORDER BY created_at DESC LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let files = rows
            .into_iter()
            .map(|r| BatchFile {
                id: r.get("id"),
                user_id: r.get("user_id"),
                purpose: r.get("purpose"),
                filename: r.get("filename"),
                bytes: r.get("bytes"),
                status: r.get("status"),
                storage_path: r.get("storage_path"),
                created_at: r.get("created_at"),
            })
            .collect();

        Ok(files)
    }

    async fn update_status(&self, id: &str, status: &str) -> Result<()> {
        sqlx::query("UPDATE batch_files SET status = $1 WHERE id = $2")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete(&self, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM batch_files WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// PostgreSQL batch job repository
pub struct PostgresBatchJobRepository {
    pool: Pool<Postgres>,
}

impl PostgresBatchJobRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BatchJobRepository for PostgresBatchJobRepository {
    async fn create(&self, job: &BatchJob) -> Result<BatchJob> {
        sqlx::query(
            "INSERT INTO batch_jobs (id, user_id, api_key_id, endpoint, status, input_file_id,
             output_file_id, error_file_id, request_count, completed_count, failed_count,
             completion_window, metadata, errors, created_at, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        )
        .bind(&job.id)
        .bind(&job.user_id)
        .bind(&job.api_key_id)
        .bind(&job.endpoint)
        .bind(&job.status)
        .bind(&job.input_file_id)
        .bind(&job.output_file_id)
        .bind(&job.error_file_id)
        .bind(job.request_count)
        .bind(job.completed_count)
        .bind(job.failed_count)
        .bind(&job.completion_window)
        .bind(&job.metadata)
        .bind(&job.errors)
        .bind(job.created_at)
        .bind(job.expires_at)
        .execute(&self.pool)
        .await?;

        Ok(job.clone())
    }

    async fn get(&self, id: &str) -> Result<Option<BatchJob>> {
        let row = sqlx::query(
            "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
             error_file_id, request_count, completed_count, failed_count, completion_window,
             metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
             expires_at, cancelled_at FROM batch_jobs WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })),
            None => Ok(None),
        }
    }

    async fn get_by_user(
        &self,
        user_id: &str,
        limit: i64,
        after: Option<&str>,
    ) -> Result<Vec<BatchJob>> {
        let rows = if let Some(after_id) = after {
            sqlx::query(
                "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
                 error_file_id, request_count, completed_count, failed_count, completion_window,
                 metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
                 expires_at, cancelled_at FROM batch_jobs
                 WHERE user_id = $1 AND id < $2 ORDER BY created_at DESC LIMIT $3",
            )
            .bind(user_id)
            .bind(after_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query(
                "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
                 error_file_id, request_count, completed_count, failed_count, completion_window,
                 metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
                 expires_at, cancelled_at FROM batch_jobs
                 WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2",
            )
            .bind(user_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        };

        let jobs = rows
            .into_iter()
            .map(|r| BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })
            .collect();

        Ok(jobs)
    }

    async fn get_all(&self, limit: i64, after: Option<&str>) -> Result<Vec<BatchJob>> {
        let rows = if let Some(after_id) = after {
            sqlx::query(
                "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
                 error_file_id, request_count, completed_count, failed_count, completion_window,
                 metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
                 expires_at, cancelled_at FROM batch_jobs
                 WHERE id < $1 ORDER BY created_at DESC LIMIT $2",
            )
            .bind(after_id)
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query(
                "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
                 error_file_id, request_count, completed_count, failed_count, completion_window,
                 metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
                 expires_at, cancelled_at FROM batch_jobs
                 ORDER BY created_at DESC LIMIT $1",
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await?
        };

        let jobs = rows
            .into_iter()
            .map(|r| BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })
            .collect();

        Ok(jobs)
    }

    async fn get_pending(&self) -> Result<Vec<BatchJob>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, endpoint, status, input_file_id, output_file_id,
             error_file_id, request_count, completed_count, failed_count, completion_window,
             metadata, errors, created_at, in_progress_at, finalizing_at, completed_at,
             expires_at, cancelled_at FROM batch_jobs
             WHERE status IN ('validating', 'in_progress') ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        let jobs = rows
            .into_iter()
            .map(|r| BatchJob {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                endpoint: r.get("endpoint"),
                status: r.get("status"),
                input_file_id: r.get("input_file_id"),
                output_file_id: r.get("output_file_id"),
                error_file_id: r.get("error_file_id"),
                request_count: r.get("request_count"),
                completed_count: r.get("completed_count"),
                failed_count: r.get("failed_count"),
                completion_window: r.get("completion_window"),
                metadata: r.get("metadata"),
                errors: r.get("errors"),
                created_at: r.get("created_at"),
                in_progress_at: r.get("in_progress_at"),
                finalizing_at: r.get("finalizing_at"),
                completed_at: r.get("completed_at"),
                expires_at: r.get("expires_at"),
                cancelled_at: r.get("cancelled_at"),
            })
            .collect();

        Ok(jobs)
    }

    async fn update_status(&self, id: &str, status: &str) -> Result<()> {
        sqlx::query("UPDATE batch_jobs SET status = $1 WHERE id = $2")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn update_progress(&self, id: &str, completed: i32, failed: i32) -> Result<()> {
        sqlx::query("UPDATE batch_jobs SET completed_count = $1, failed_count = $2 WHERE id = $3")
            .bind(completed)
            .bind(failed)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn set_in_progress(&self, id: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_jobs SET status = 'in_progress', in_progress_at = $1 WHERE id = $2",
        )
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn set_finalizing(&self, id: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_jobs SET status = 'finalizing', finalizing_at = $1 WHERE id = $2",
        )
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn set_completed(
        &self,
        id: &str,
        output_file_id: Option<&str>,
        error_file_id: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_jobs SET status = 'completed', completed_at = $1,
             output_file_id = $2, error_file_id = $3 WHERE id = $4",
        )
        .bind(now)
        .bind(output_file_id)
        .bind(error_file_id)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn set_failed(&self, id: &str, error: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_jobs SET status = 'failed', errors = $1, completed_at = $2 WHERE id = $3",
        )
        .bind(error)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn set_cancelled(&self, id: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query("UPDATE batch_jobs SET status = 'cancelled', cancelled_at = $1 WHERE id = $2")
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn set_request_count(&self, id: &str, count: i32) -> Result<()> {
        sqlx::query("UPDATE batch_jobs SET request_count = $1 WHERE id = $2")
            .bind(count)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// PostgreSQL batch request item repository
pub struct PostgresBatchRequestItemRepository {
    pool: Pool<Postgres>,
}

impl PostgresBatchRequestItemRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BatchRequestItemRepository for PostgresBatchRequestItemRepository {
    async fn create_bulk(&self, items: &[BatchRequestItem]) -> Result<()> {
        for item in items {
            sqlx::query(
                "INSERT INTO batch_request_items (id, batch_id, custom_id, method, url, body, status, created_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"
            )
            .bind(&item.id)
            .bind(&item.batch_id)
            .bind(&item.custom_id)
            .bind(&item.method)
            .bind(&item.url)
            .bind(&item.body)
            .bind(&item.status)
            .bind(item.created_at)
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    async fn get_pending(&self, batch_id: &str, limit: i64) -> Result<Vec<BatchRequestItem>> {
        let rows = sqlx::query(
            "SELECT id, batch_id, custom_id, method, url, body, status, response_status_code,
             response_body, error_message, created_at, completed_at
             FROM batch_request_items WHERE batch_id = $1 AND status = 'pending' LIMIT $2",
        )
        .bind(batch_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let items = rows
            .into_iter()
            .map(|r| BatchRequestItem {
                id: r.get("id"),
                batch_id: r.get("batch_id"),
                custom_id: r.get("custom_id"),
                method: r.get("method"),
                url: r.get("url"),
                body: r.get("body"),
                status: r.get("status"),
                response_status_code: r.get("response_status_code"),
                response_body: r.get("response_body"),
                error_message: r.get("error_message"),
                created_at: r.get("created_at"),
                completed_at: r.get("completed_at"),
            })
            .collect();

        Ok(items)
    }

    async fn update_completed(
        &self,
        id: &str,
        status_code: i32,
        response_body: &str,
    ) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_request_items SET status = 'completed', response_status_code = $1,
             response_body = $2, completed_at = $3 WHERE id = $4",
        )
        .bind(status_code)
        .bind(response_body)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn update_failed(&self, id: &str, error_message: &str) -> Result<()> {
        let now = Utc::now();
        sqlx::query(
            "UPDATE batch_request_items SET status = 'failed', error_message = $1, completed_at = $2 WHERE id = $3"
        )
            .bind(error_message)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn get_all_for_batch(&self, batch_id: &str) -> Result<Vec<BatchRequestItem>> {
        let rows = sqlx::query(
            "SELECT id, batch_id, custom_id, method, url, body, status, response_status_code,
             response_body, error_message, created_at, completed_at
             FROM batch_request_items WHERE batch_id = $1 ORDER BY created_at ASC",
        )
        .bind(batch_id)
        .fetch_all(&self.pool)
        .await?;

        let items = rows
            .into_iter()
            .map(|r| BatchRequestItem {
                id: r.get("id"),
                batch_id: r.get("batch_id"),
                custom_id: r.get("custom_id"),
                method: r.get("method"),
                url: r.get("url"),
                body: r.get("body"),
                status: r.get("status"),
                response_status_code: r.get("response_status_code"),
                response_body: r.get("response_body"),
                error_message: r.get("error_message"),
                created_at: r.get("created_at"),
                completed_at: r.get("completed_at"),
            })
            .collect();

        Ok(items)
    }
}
