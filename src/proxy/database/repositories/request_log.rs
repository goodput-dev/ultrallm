//! Request log repository implementations

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Pool, Postgres, Row, Sqlite};
use uuid::Uuid;

use super::RequestLogRepository;
use crate::proxy::database::models::{RequestLog, RequestMetrics};
use crate::proxy::utils::redact_sensitive_fields;
use std::collections::HashMap;

/// Marker recorded in `_migrations` once stored message content has been cleared.
pub const PURGE_MESSAGE_CONTENT_MARKER: &str = "purge_message_content_v1";

/// Clears stored request and response content; rows without content are not touched.
const CLEAR_MESSAGE_CONTENT_SQL: &str =
    "UPDATE request_logs SET request_body = NULL, response_body = NULL
     WHERE request_body IS NOT NULL OR response_body IS NOT NULL";

/// SQLite request log repository
pub struct SqliteRequestLogRepository {
    pool: Pool<Sqlite>,
}

impl SqliteRequestLogRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RequestLogRepository for SqliteRequestLogRepository {
    async fn create(&self, log: RequestLog) -> Result<RequestLog> {
        // SECURITY: Redact sensitive fields from request/response bodies before storing
        let redacted_request = log
            .request_body
            .as_ref()
            .map(|b| redact_sensitive_fields(b));
        let redacted_response = log
            .response_body
            .as_ref()
            .map(|b| redact_sensitive_fields(b));

        sqlx::query(
            "INSERT INTO request_logs (id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(log.id.to_string())
        .bind(log.user_id.map(|u| u.to_string()))
        .bind(log.api_key_id.map(|k| k.to_string()))
        .bind(&log.model)
        .bind(&log.provider)
        .bind(&log.endpoint)
        .bind(&log.method)
        .bind(log.status_code)
        .bind(&redacted_request)
        .bind(&redacted_response)
        .bind(&log.error_message)
        .bind(log.latency_ms)
        .bind(log.input_tokens)
        .bind(log.output_tokens)
        .bind(log.cost)
        .bind(log.created_at)
        .execute(&self.pool)
        .await?;

        add_spend(
            super::governance::SqlGovernanceRepository::sqlite(self.pool.clone()),
            &log,
        )
        .await;

        Ok(log)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<RequestLog>> {
        let row = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at
             FROM request_logs WHERE id = ?"
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(RequestLog {
                id: Uuid::parse_str(r.get("id"))?,
                user_id: r
                    .get::<Option<String>, _>("user_id")
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                api_key_id: r
                    .get::<Option<String>, _>("api_key_id")
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                model: r.get("model"),
                provider: r.get("provider"),
                endpoint: r.get("endpoint"),
                method: r.get("method"),
                status_code: r.get("status_code"),
                request_body: r.get("request_body"),
                response_body: r.get("response_body"),
                error_message: r.get("error_message"),
                latency_ms: r.get("latency_ms"),
                input_tokens: r.get("input_tokens"),
                output_tokens: r.get("output_tokens"),
                cost: r.get("cost"),
                created_at: r.get("created_at"),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_user_id(
        &self,
        user_id: Uuid,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<RequestLog>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at
             FROM request_logs WHERE user_id = ? ORDER BY created_at DESC LIMIT ? OFFSET ?"
        )
        .bind(user_id.to_string())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(RequestLog {
                    id: Uuid::parse_str(r.get("id"))?,
                    user_id: r
                        .get::<Option<String>, _>("user_id")
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    api_key_id: r
                        .get::<Option<String>, _>("api_key_id")
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    model: r.get("model"),
                    provider: r.get("provider"),
                    endpoint: r.get("endpoint"),
                    method: r.get("method"),
                    status_code: r.get("status_code"),
                    request_body: r.get("request_body"),
                    response_body: r.get("response_body"),
                    error_message: r.get("error_message"),
                    latency_ms: r.get("latency_ms"),
                    input_tokens: r.get("input_tokens"),
                    output_tokens: r.get("output_tokens"),
                    cost: r.get("cost"),
                    created_at: r.get("created_at"),
                })
            })
            .collect()
    }

    async fn find_by_date_range(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<RequestLog>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at
             FROM request_logs WHERE created_at >= ? AND created_at <= ? ORDER BY created_at DESC LIMIT ? OFFSET ?"
        )
        .bind(start)
        .bind(end)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(RequestLog {
                    id: Uuid::parse_str(r.get("id"))?,
                    user_id: r
                        .get::<Option<String>, _>("user_id")
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    api_key_id: r
                        .get::<Option<String>, _>("api_key_id")
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    model: r.get("model"),
                    provider: r.get("provider"),
                    endpoint: r.get("endpoint"),
                    method: r.get("method"),
                    status_code: r.get("status_code"),
                    request_body: r.get("request_body"),
                    response_body: r.get("response_body"),
                    error_message: r.get("error_message"),
                    latency_ms: r.get("latency_ms"),
                    input_tokens: r.get("input_tokens"),
                    output_tokens: r.get("output_tokens"),
                    cost: r.get("cost"),
                    created_at: r.get("created_at"),
                })
            })
            .collect()
    }

    async fn get_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<RequestMetrics> {
        let user_filter = if user_id.is_some() {
            "AND user_id = ?"
        } else {
            ""
        };
        let query_str = format!(
            "SELECT COUNT(*) as total, SUM(CASE WHEN status_code < 400 THEN 1 ELSE 0 END) as successful,
             SUM(CASE WHEN input_tokens IS NOT NULL THEN input_tokens ELSE 0 END +
                 CASE WHEN output_tokens IS NOT NULL THEN output_tokens ELSE 0 END) as total_tokens,
             SUM(CASE WHEN cost IS NOT NULL THEN cost ELSE 0 END) as total_cost,
             AVG(latency_ms) as avg_latency
             FROM request_logs WHERE created_at >= ? AND created_at <= ? {}",
            user_filter
        );

        let row = if let Some(uid) = user_id {
            // AssertSqlSafe: only a fixed placeholder fragment is interpolated; values are bound.
            sqlx::query(sqlx::AssertSqlSafe(query_str.as_str()))
                .bind(start)
                .bind(end)
                .bind(uid.to_string())
                .fetch_one(&self.pool)
                .await?
        } else {
            // AssertSqlSafe: only a fixed placeholder fragment is interpolated; values are bound.
            sqlx::query(sqlx::AssertSqlSafe(query_str.as_str()))
                .bind(start)
                .bind(end)
                .fetch_one(&self.pool)
                .await?
        };

        let total: i64 = row.get("total");
        let successful: i64 = row.get("successful");

        Ok(RequestMetrics {
            total_requests: total,
            successful_requests: successful,
            failed_requests: total - successful,
            total_tokens: row.get::<i64, _>("total_tokens"),
            total_cost: row.get("total_cost"),
            average_latency: row.get::<Option<f64>, _>("avg_latency").unwrap_or(0.0),
            requests_by_model: HashMap::new(), // Would require additional query
            requests_by_provider: HashMap::new(), // Would require additional query
        })
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM request_logs")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM request_logs WHERE created_at < ?")
            .bind(date)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }

    async fn count_with_message_content(&self) -> Result<i64> {
        let row = sqlx::query(
            "SELECT COUNT(*) as count FROM request_logs
             WHERE request_body IS NOT NULL OR response_body IS NOT NULL",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(row.get("count"))
    }

    async fn purge_message_content(&self) -> Result<u64> {
        let mut tx = self.pool.begin().await?;
        let cleared = sqlx::query(CLEAR_MESSAGE_CONTENT_SQL)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        sqlx::query("INSERT OR IGNORE INTO _migrations (name) VALUES (?)")
            .bind(PURGE_MESSAGE_CONTENT_MARKER)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(cleared)
    }

    async fn purge_message_content_once(&self) -> Result<Option<u64>> {
        let mut tx = self.pool.begin().await?;
        // The marker insert is the lock: a second instance starting at the same time sees
        // the row and does nothing.
        let claimed = sqlx::query("INSERT OR IGNORE INTO _migrations (name) VALUES (?)")
            .bind(PURGE_MESSAGE_CONTENT_MARKER)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if claimed == 0 {
            tx.rollback().await?;
            return Ok(None);
        }
        let cleared = sqlx::query(CLEAR_MESSAGE_CONTENT_SQL)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(Some(cleared))
    }
}

/// PostgreSQL request log repository
pub struct PostgresRequestLogRepository {
    pool: Pool<Postgres>,
}

impl PostgresRequestLogRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl RequestLogRepository for PostgresRequestLogRepository {
    async fn create(&self, log: RequestLog) -> Result<RequestLog> {
        // SECURITY: Redact sensitive fields from request/response bodies before storing
        let redacted_request = log
            .request_body
            .as_ref()
            .map(|b| redact_sensitive_fields(b));
        let redacted_response = log
            .response_body
            .as_ref()
            .map(|b| redact_sensitive_fields(b));

        sqlx::query(
            "INSERT INTO request_logs (id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)"
        )
        .bind(log.id)
        .bind(log.user_id)
        .bind(log.api_key_id)
        .bind(&log.model)
        .bind(&log.provider)
        .bind(&log.endpoint)
        .bind(&log.method)
        .bind(log.status_code)
        .bind(&redacted_request)
        .bind(&redacted_response)
        .bind(&log.error_message)
        .bind(log.latency_ms)
        .bind(log.input_tokens)
        .bind(log.output_tokens)
        .bind(log.cost)
        .bind(log.created_at)
        .execute(&self.pool)
        .await?;

        add_spend(
            super::governance::SqlGovernanceRepository::postgres(self.pool.clone()),
            &log,
        )
        .await;

        Ok(log)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<RequestLog>> {
        let row = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at
             FROM request_logs WHERE id = $1"
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(RequestLog {
                id: r.get("id"),
                user_id: r.get("user_id"),
                api_key_id: r.get("api_key_id"),
                model: r.get("model"),
                provider: r.get("provider"),
                endpoint: r.get("endpoint"),
                method: r.get("method"),
                status_code: r.get("status_code"),
                request_body: r.get("request_body"),
                response_body: r.get("response_body"),
                error_message: r.get("error_message"),
                latency_ms: r.get("latency_ms"),
                input_tokens: r.get("input_tokens"),
                output_tokens: r.get("output_tokens"),
                cost: r.get("cost"),
                created_at: r.get("created_at"),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_user_id(
        &self,
        user_id: Uuid,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<RequestLog>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at
             FROM request_logs WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3"
        )
        .bind(user_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(RequestLog {
                    id: r.get("id"),
                    user_id: r.get("user_id"),
                    api_key_id: r.get("api_key_id"),
                    model: r.get("model"),
                    provider: r.get("provider"),
                    endpoint: r.get("endpoint"),
                    method: r.get("method"),
                    status_code: r.get("status_code"),
                    request_body: r.get("request_body"),
                    response_body: r.get("response_body"),
                    error_message: r.get("error_message"),
                    latency_ms: r.get("latency_ms"),
                    input_tokens: r.get("input_tokens"),
                    output_tokens: r.get("output_tokens"),
                    cost: r.get("cost"),
                    created_at: r.get("created_at"),
                })
            })
            .collect()
    }

    async fn find_by_date_range(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<RequestLog>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, endpoint, method, status_code,
             request_body, response_body, error_message, latency_ms, input_tokens, output_tokens, cost, created_at
             FROM request_logs WHERE created_at >= $1 AND created_at <= $2 ORDER BY created_at DESC LIMIT $3 OFFSET $4"
        )
        .bind(start)
        .bind(end)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(RequestLog {
                    id: r.get("id"),
                    user_id: r.get("user_id"),
                    api_key_id: r.get("api_key_id"),
                    model: r.get("model"),
                    provider: r.get("provider"),
                    endpoint: r.get("endpoint"),
                    method: r.get("method"),
                    status_code: r.get("status_code"),
                    request_body: r.get("request_body"),
                    response_body: r.get("response_body"),
                    error_message: r.get("error_message"),
                    latency_ms: r.get("latency_ms"),
                    input_tokens: r.get("input_tokens"),
                    output_tokens: r.get("output_tokens"),
                    cost: r.get("cost"),
                    created_at: r.get("created_at"),
                })
            })
            .collect()
    }

    async fn get_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<RequestMetrics> {
        let user_filter = if user_id.is_some() {
            "AND user_id = $3"
        } else {
            ""
        };
        let query_str = format!(
            "SELECT COUNT(*) as total, SUM(CASE WHEN status_code < 400 THEN 1 ELSE 0 END) as successful,
             SUM(COALESCE(input_tokens, 0) + COALESCE(output_tokens, 0)) as total_tokens,
             SUM(COALESCE(cost, 0)) as total_cost,
             AVG(latency_ms) as avg_latency
             FROM request_logs WHERE created_at >= $1 AND created_at <= $2 {}",
            user_filter
        );

        let row = if let Some(uid) = user_id {
            // AssertSqlSafe: only a fixed placeholder fragment is interpolated; values are bound.
            sqlx::query(sqlx::AssertSqlSafe(query_str.as_str()))
                .bind(start)
                .bind(end)
                .bind(uid)
                .fetch_one(&self.pool)
                .await?
        } else {
            // AssertSqlSafe: only a fixed placeholder fragment is interpolated; values are bound.
            sqlx::query(sqlx::AssertSqlSafe(query_str.as_str()))
                .bind(start)
                .bind(end)
                .fetch_one(&self.pool)
                .await?
        };

        let total: i64 = row.get("total");
        let successful: i64 = row.get("successful");

        Ok(RequestMetrics {
            total_requests: total,
            successful_requests: successful,
            failed_requests: total - successful,
            total_tokens: row.get::<Option<i64>, _>("total_tokens").unwrap_or(0),
            total_cost: row.get("total_cost"),
            average_latency: row.get::<Option<f64>, _>("avg_latency").unwrap_or(0.0),
            requests_by_model: HashMap::new(),
            requests_by_provider: HashMap::new(),
        })
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM request_logs")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM request_logs WHERE created_at < $1")
            .bind(date)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }

    async fn count_with_message_content(&self) -> Result<i64> {
        let row = sqlx::query(
            "SELECT COUNT(*) as count FROM request_logs
             WHERE request_body IS NOT NULL OR response_body IS NOT NULL",
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(row.get("count"))
    }

    async fn purge_message_content(&self) -> Result<u64> {
        let mut tx = self.pool.begin().await?;
        let cleared = sqlx::query(CLEAR_MESSAGE_CONTENT_SQL)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        sqlx::query("INSERT INTO _migrations (name) VALUES ($1) ON CONFLICT (name) DO NOTHING")
            .bind(PURGE_MESSAGE_CONTENT_MARKER)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(cleared)
    }

    async fn purge_message_content_once(&self) -> Result<Option<u64>> {
        let mut tx = self.pool.begin().await?;
        // The marker insert is the lock: a second instance starting at the same time sees
        // the row and does nothing.
        let claimed =
            sqlx::query("INSERT INTO _migrations (name) VALUES ($1) ON CONFLICT (name) DO NOTHING")
                .bind(PURGE_MESSAGE_CONTENT_MARKER)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        if claimed == 0 {
            tx.rollback().await?;
            return Ok(None);
        }
        let cleared = sqlx::query(CLEAR_MESSAGE_CONTENT_SQL)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(Some(cleared))
    }
}

/// Add a logged request's cost to its key, team, organisation and user.
async fn add_spend(repo: super::governance::SqlGovernanceRepository, log: &RequestLog) {
    use super::governance::GovernanceRepository;
    let Some(cost) = log.cost.filter(|c| *c > 0.0) else {
        return;
    };
    if let Err(e) = repo.add_spend(log.api_key_id, log.user_id, cost).await {
        tracing::warn!("Failed to record spend for request {}: {e}", log.id);
    }
}
