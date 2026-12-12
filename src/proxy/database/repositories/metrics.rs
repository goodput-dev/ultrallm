//! Metrics repository implementations

use anyhow::{Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Pool, Postgres, Row, Sqlite};
use std::collections::HashMap;
use uuid::Uuid;

use super::MetricsRepository;
use crate::proxy::database::models::MetricsAggregate;
use crate::proxy::metrics::{ModelMetrics, ProviderMetrics, RequestMetrics};

/// SQLite metrics repository
pub struct SqliteMetricsRepository {
    pool: Pool<Sqlite>,
}

impl SqliteMetricsRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MetricsRepository for SqliteMetricsRepository {
    async fn upsert_aggregate(&self, metrics: MetricsAggregate) -> Result<MetricsAggregate> {
        // Try to insert, on conflict update
        sqlx::query(
            "INSERT INTO metrics_aggregates (id, metric_type, aggregation_period, time_bucket, model, provider, user_id, value, count, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                value = excluded.value,
                count = excluded.count,
                created_at = excluded.created_at"
        )
        .bind(metrics.id.to_string())
        .bind(&metrics.metric_type)
        .bind(&metrics.aggregation_period)
        .bind(metrics.time_bucket)
        .bind(&metrics.model)
        .bind(&metrics.provider)
        .bind(metrics.user_id.map(|u| u.to_string()))
        .bind(metrics.value)
        .bind(metrics.count)
        .bind(metrics.created_at)
        .execute(&self.pool)
        .await
        .context("Failed to upsert metrics aggregate")?;

        Ok(metrics)
    }

    async fn find_by_type_and_range(
        &self,
        metric_type: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        model: Option<&str>,
        provider: Option<&str>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<MetricsAggregate>> {
        let mut query = String::from(
            "SELECT id, metric_type, aggregation_period, time_bucket, model, provider, user_id, value, count, created_at
             FROM metrics_aggregates
             WHERE metric_type = ? AND time_bucket >= ? AND time_bucket <= ?"
        );

        let mut conditions = vec![];

        if model.is_some() {
            conditions.push("model = ?");
        }
        if provider.is_some() {
            conditions.push("provider = ?");
        }
        if user_id.is_some() {
            conditions.push("user_id = ?");
        }

        if !conditions.is_empty() {
            query.push_str(" AND ");
            query.push_str(&conditions.join(" AND "));
        }

        query.push_str(" ORDER BY time_bucket ASC");

        // AssertSqlSafe: only fixed filter fragments/placeholders are appended; values are bound.
        let mut sql_query = sqlx::query(sqlx::AssertSqlSafe(query.as_str()))
            .bind(metric_type)
            .bind(start)
            .bind(end);

        if let Some(m) = model {
            sql_query = sql_query.bind(m);
        }
        if let Some(p) = provider {
            sql_query = sql_query.bind(p);
        }
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid.to_string());
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .context("Failed to find metrics by type and range")?;

        let mut results = Vec::new();
        for row in rows {
            results.push(MetricsAggregate {
                id: Uuid::parse_str(&row.try_get::<String, _>("id")?)?,
                metric_type: row.try_get("metric_type")?,
                aggregation_period: row.try_get("aggregation_period")?,
                time_bucket: row.try_get("time_bucket")?,
                model: row.try_get("model")?,
                provider: row.try_get("provider")?,
                user_id: row
                    .try_get::<Option<String>, _>("user_id")?
                    .map(|s| Uuid::parse_str(&s))
                    .transpose()?,
                value: row.try_get("value")?,
                count: row.try_get("count")?,
                created_at: row.try_get("created_at")?,
            });
        }

        Ok(results)
    }

    async fn get_dashboard_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<HashMap<String, f64>> {
        let mut metrics = HashMap::new();

        // Total requests
        let total_requests: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM request_logs WHERE created_at >= ? AND created_at <= ?",
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get total requests")?;

        metrics.insert("total_requests".to_string(), total_requests as f64);

        // Total cost
        let total_cost: f64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(cost), 0.0) FROM request_logs WHERE created_at >= ? AND created_at <= ?"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get total cost")?;

        metrics.insert("total_cost".to_string(), total_cost);

        // Total input tokens
        let total_input_tokens: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(input_tokens), 0) FROM request_logs WHERE created_at >= ? AND created_at <= ?"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0);

        metrics.insert("total_input_tokens".to_string(), total_input_tokens as f64);

        // Total output tokens
        let total_output_tokens: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(output_tokens), 0) FROM request_logs WHERE created_at >= ? AND created_at <= ?"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0);

        metrics.insert(
            "total_output_tokens".to_string(),
            total_output_tokens as f64,
        );
        metrics.insert(
            "total_tokens".to_string(),
            (total_input_tokens + total_output_tokens) as f64,
        );

        // Average latency
        let avg_latency: f64 = sqlx::query_scalar(
            "SELECT COALESCE(AVG(latency_ms), 0.0) FROM request_logs WHERE created_at >= ? AND created_at <= ?"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0.0);

        metrics.insert("avg_latency_ms".to_string(), avg_latency);

        // Error count and rate
        let error_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM request_logs WHERE created_at >= ? AND created_at <= ? AND status_code >= 400"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0);

        metrics.insert("error_count".to_string(), error_count as f64);

        let error_rate = if total_requests > 0 {
            (error_count as f64 / total_requests as f64) * 100.0
        } else {
            0.0
        };
        metrics.insert("error_rate_percent".to_string(), error_rate);

        // Success count
        metrics.insert(
            "success_count".to_string(),
            (total_requests - error_count) as f64,
        );

        Ok(metrics)
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM metrics_aggregates WHERE created_at < ?")
            .bind(date)
            .execute(&self.pool)
            .await
            .context("Failed to delete old metrics")?;

        Ok(result.rows_affected())
    }

    async fn record_request(
        &self,
        user_id: Uuid,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        cost: f64,
        duration_ms: u64,
        success: bool,
    ) -> Result<()> {
        // Insert into request_logs table for historical tracking
        let id = Uuid::new_v4();
        let status_code = if success { 200 } else { 500 };

        sqlx::query(
            "INSERT INTO request_logs (id, user_id, model, provider, input_tokens, output_tokens, cost, latency_ms, status_code, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(id.to_string())
        .bind(user_id.to_string())
        .bind(model)
        .bind(provider)
        .bind(input_tokens as i64)
        .bind(output_tokens as i64)
        .bind(cost)
        .bind(duration_ms as i64)
        .bind(status_code)
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .context("Failed to record request")?;

        Ok(())
    }

    async fn get_aggregated_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<RequestMetrics> {
        let (query, _has_user) = if user_id.is_some() {
            (
                "SELECT
                    COUNT(*) as total_requests,
                    SUM(CASE WHEN status_code < 400 THEN 1 ELSE 0 END) as successful_requests,
                    SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) as failed_requests,
                    COALESCE(SUM(input_tokens + output_tokens), 0) as total_tokens,
                    COALESCE(SUM(input_tokens), 0) as input_tokens,
                    COALESCE(SUM(output_tokens), 0) as output_tokens,
                    COALESCE(SUM(cost), 0.0) as total_cost,
                    COALESCE(AVG(latency_ms), 0.0) as average_latency
                 FROM request_logs
                 WHERE created_at >= ? AND created_at <= ? AND user_id = ?",
                true,
            )
        } else {
            (
                "SELECT
                    COUNT(*) as total_requests,
                    SUM(CASE WHEN status_code < 400 THEN 1 ELSE 0 END) as successful_requests,
                    SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) as failed_requests,
                    COALESCE(SUM(input_tokens + output_tokens), 0) as total_tokens,
                    COALESCE(SUM(input_tokens), 0) as input_tokens,
                    COALESCE(SUM(output_tokens), 0) as output_tokens,
                    COALESCE(SUM(cost), 0.0) as total_cost,
                    COALESCE(AVG(latency_ms), 0.0) as average_latency
                 FROM request_logs
                 WHERE created_at >= ? AND created_at <= ?",
                false,
            )
        };

        let mut sql_query = sqlx::query(query).bind(start).bind(end);
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid.to_string());
        }

        let row = sql_query
            .fetch_one(&self.pool)
            .await
            .context("Failed to get aggregated metrics")?;

        Ok(RequestMetrics {
            total_requests: row.try_get::<i64, _>("total_requests").unwrap_or(0) as u64,
            successful_requests: row.try_get::<i64, _>("successful_requests").unwrap_or(0) as u64,
            failed_requests: row.try_get::<i64, _>("failed_requests").unwrap_or(0) as u64,
            total_tokens: row.try_get::<i64, _>("total_tokens").unwrap_or(0) as u64,
            input_tokens: row.try_get::<i64, _>("input_tokens").unwrap_or(0) as u64,
            output_tokens: row.try_get::<i64, _>("output_tokens").unwrap_or(0) as u64,
            total_cost: row.try_get::<f64, _>("total_cost").unwrap_or(0.0),
            average_latency: row.try_get::<f64, _>("average_latency").unwrap_or(0.0),
            p50_latency: 0.0, // Would need percentile calculation
            p95_latency: 0.0,
            p99_latency: 0.0,
        })
    }

    async fn get_metrics_by_model(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<ModelMetrics>> {
        let query = if user_id.is_some() {
            "SELECT
                model,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (CAST(SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) AS REAL) / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= ? AND created_at <= ? AND user_id = ?
             GROUP BY model
             ORDER BY requests DESC"
        } else {
            "SELECT
                model,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (CAST(SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) AS REAL) / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= ? AND created_at <= ?
             GROUP BY model
             ORDER BY requests DESC"
        };

        let mut sql_query = sqlx::query(query).bind(start).bind(end);
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid.to_string());
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .context("Failed to get metrics by model")?;

        let mut results = Vec::new();
        for row in rows {
            results.push(ModelMetrics {
                model: row.try_get("model")?,
                requests: row.try_get::<i64, _>("requests")? as u64,
                tokens: row.try_get::<i64, _>("tokens")? as u64,
                cost: row.try_get("cost")?,
                avg_latency: row.try_get("avg_latency")?,
                error_rate: row.try_get("error_rate")?,
            });
        }

        Ok(results)
    }

    async fn get_metrics_by_provider(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<ProviderMetrics>> {
        let query = if user_id.is_some() {
            "SELECT
                provider,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (CAST(SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) AS REAL) / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= ? AND created_at <= ? AND user_id = ?
             GROUP BY provider
             ORDER BY requests DESC"
        } else {
            "SELECT
                provider,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (CAST(SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) AS REAL) / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= ? AND created_at <= ?
             GROUP BY provider
             ORDER BY requests DESC"
        };

        let mut sql_query = sqlx::query(query).bind(start).bind(end);
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid.to_string());
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .context("Failed to get metrics by provider")?;

        let mut results = Vec::new();
        for row in rows {
            results.push(ProviderMetrics {
                provider: row.try_get("provider")?,
                requests: row.try_get::<i64, _>("requests")? as u64,
                tokens: row.try_get::<i64, _>("tokens")? as u64,
                cost: row.try_get("cost")?,
                avg_latency: row.try_get("avg_latency")?,
                error_rate: row.try_get("error_rate")?,
            });
        }

        Ok(results)
    }
}

/// PostgreSQL metrics repository
pub struct PostgresMetricsRepository {
    pool: Pool<Postgres>,
}

impl PostgresMetricsRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MetricsRepository for PostgresMetricsRepository {
    async fn upsert_aggregate(&self, metrics: MetricsAggregate) -> Result<MetricsAggregate> {
        // PostgreSQL upsert using ON CONFLICT
        sqlx::query(
            "INSERT INTO metrics_aggregates (id, metric_type, aggregation_period, time_bucket, model, provider, user_id, value, count, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT(id) DO UPDATE SET
                value = EXCLUDED.value,
                count = EXCLUDED.count,
                created_at = EXCLUDED.created_at"
        )
        .bind(metrics.id)
        .bind(&metrics.metric_type)
        .bind(&metrics.aggregation_period)
        .bind(metrics.time_bucket)
        .bind(&metrics.model)
        .bind(&metrics.provider)
        .bind(metrics.user_id)
        .bind(metrics.value)
        .bind(metrics.count)
        .bind(metrics.created_at)
        .execute(&self.pool)
        .await
        .context("Failed to upsert metrics aggregate")?;

        Ok(metrics)
    }

    async fn find_by_type_and_range(
        &self,
        metric_type: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        model: Option<&str>,
        provider: Option<&str>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<MetricsAggregate>> {
        let mut query = String::from(
            "SELECT id, metric_type, aggregation_period, time_bucket, model, provider, user_id, value, count, created_at
             FROM metrics_aggregates
             WHERE metric_type = $1 AND time_bucket >= $2 AND time_bucket <= $3"
        );

        let mut param_count = 3;
        let mut conditions = vec![];

        if model.is_some() {
            param_count += 1;
            conditions.push(format!("model = ${}", param_count));
        }
        if provider.is_some() {
            param_count += 1;
            conditions.push(format!("provider = ${}", param_count));
        }
        if user_id.is_some() {
            param_count += 1;
            conditions.push(format!("user_id = ${}", param_count));
        }

        if !conditions.is_empty() {
            query.push_str(" AND ");
            query.push_str(&conditions.join(" AND "));
        }

        query.push_str(" ORDER BY time_bucket ASC");

        // AssertSqlSafe: only fixed filter fragments/placeholders are appended; values are bound.
        let mut sql_query = sqlx::query(sqlx::AssertSqlSafe(query.as_str()))
            .bind(metric_type)
            .bind(start)
            .bind(end);

        if let Some(m) = model {
            sql_query = sql_query.bind(m);
        }
        if let Some(p) = provider {
            sql_query = sql_query.bind(p);
        }
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid);
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .context("Failed to find metrics by type and range")?;

        let mut results = Vec::new();
        for row in rows {
            results.push(MetricsAggregate {
                id: row.try_get("id")?,
                metric_type: row.try_get("metric_type")?,
                aggregation_period: row.try_get("aggregation_period")?,
                time_bucket: row.try_get("time_bucket")?,
                model: row.try_get("model")?,
                provider: row.try_get("provider")?,
                user_id: row.try_get("user_id")?,
                value: row.try_get("value")?,
                count: row.try_get("count")?,
                created_at: row.try_get("created_at")?,
            });
        }

        Ok(results)
    }

    async fn get_dashboard_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<HashMap<String, f64>> {
        let mut metrics = HashMap::new();

        // Total requests
        let total_requests: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM request_logs WHERE created_at >= $1 AND created_at <= $2",
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get total requests")?;

        metrics.insert("total_requests".to_string(), total_requests as f64);

        // Total cost
        let total_cost: f64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(cost), 0.0) FROM request_logs WHERE created_at >= $1 AND created_at <= $2"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get total cost")?;

        metrics.insert("total_cost".to_string(), total_cost);

        // Total input tokens
        let total_input_tokens: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(input_tokens), 0) FROM request_logs WHERE created_at >= $1 AND created_at <= $2"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0);

        metrics.insert("total_input_tokens".to_string(), total_input_tokens as f64);

        // Total output tokens
        let total_output_tokens: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(output_tokens), 0) FROM request_logs WHERE created_at >= $1 AND created_at <= $2"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0);

        metrics.insert(
            "total_output_tokens".to_string(),
            total_output_tokens as f64,
        );
        metrics.insert(
            "total_tokens".to_string(),
            (total_input_tokens + total_output_tokens) as f64,
        );

        // Average latency
        let avg_latency: f64 = sqlx::query_scalar(
            "SELECT COALESCE(AVG(latency_ms), 0.0) FROM request_logs WHERE created_at >= $1 AND created_at <= $2"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0.0);

        metrics.insert("avg_latency_ms".to_string(), avg_latency);

        // Error count and rate
        let error_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM request_logs WHERE created_at >= $1 AND created_at <= $2 AND status_code >= 400"
        )
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .unwrap_or(0);

        metrics.insert("error_count".to_string(), error_count as f64);

        let error_rate = if total_requests > 0 {
            (error_count as f64 / total_requests as f64) * 100.0
        } else {
            0.0
        };
        metrics.insert("error_rate_percent".to_string(), error_rate);

        // Success count
        metrics.insert(
            "success_count".to_string(),
            (total_requests - error_count) as f64,
        );

        Ok(metrics)
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM metrics_aggregates WHERE created_at < $1")
            .bind(date)
            .execute(&self.pool)
            .await
            .context("Failed to delete old metrics")?;

        Ok(result.rows_affected())
    }

    async fn record_request(
        &self,
        user_id: Uuid,
        model: &str,
        provider: &str,
        input_tokens: u32,
        output_tokens: u32,
        cost: f64,
        duration_ms: u64,
        success: bool,
    ) -> Result<()> {
        let id = Uuid::new_v4();
        let status_code = if success { 200 } else { 500 };

        sqlx::query(
            "INSERT INTO request_logs (id, user_id, model, provider, input_tokens, output_tokens, cost, latency_ms, status_code, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"
        )
        .bind(id)
        .bind(user_id)
        .bind(model)
        .bind(provider)
        .bind(input_tokens as i64)
        .bind(output_tokens as i64)
        .bind(cost)
        .bind(duration_ms as i64)
        .bind(status_code)
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .context("Failed to record request")?;

        Ok(())
    }

    async fn get_aggregated_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<RequestMetrics> {
        let (query, _) = if user_id.is_some() {
            (
                "SELECT
                    COUNT(*) as total_requests,
                    SUM(CASE WHEN status_code < 400 THEN 1 ELSE 0 END) as successful_requests,
                    SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) as failed_requests,
                    COALESCE(SUM(input_tokens + output_tokens), 0) as total_tokens,
                    COALESCE(SUM(input_tokens), 0) as input_tokens,
                    COALESCE(SUM(output_tokens), 0) as output_tokens,
                    COALESCE(SUM(cost), 0.0) as total_cost,
                    COALESCE(AVG(latency_ms), 0.0) as average_latency
                 FROM request_logs
                 WHERE created_at >= $1 AND created_at <= $2 AND user_id = $3",
                true,
            )
        } else {
            (
                "SELECT
                    COUNT(*) as total_requests,
                    SUM(CASE WHEN status_code < 400 THEN 1 ELSE 0 END) as successful_requests,
                    SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END) as failed_requests,
                    COALESCE(SUM(input_tokens + output_tokens), 0) as total_tokens,
                    COALESCE(SUM(input_tokens), 0) as input_tokens,
                    COALESCE(SUM(output_tokens), 0) as output_tokens,
                    COALESCE(SUM(cost), 0.0) as total_cost,
                    COALESCE(AVG(latency_ms), 0.0) as average_latency
                 FROM request_logs
                 WHERE created_at >= $1 AND created_at <= $2",
                false,
            )
        };

        let mut sql_query = sqlx::query(query).bind(start).bind(end);
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid);
        }

        let row = sql_query
            .fetch_one(&self.pool)
            .await
            .context("Failed to get aggregated metrics")?;

        Ok(RequestMetrics {
            total_requests: row.try_get::<i64, _>("total_requests").unwrap_or(0) as u64,
            successful_requests: row.try_get::<i64, _>("successful_requests").unwrap_or(0) as u64,
            failed_requests: row.try_get::<i64, _>("failed_requests").unwrap_or(0) as u64,
            total_tokens: row.try_get::<i64, _>("total_tokens").unwrap_or(0) as u64,
            input_tokens: row.try_get::<i64, _>("input_tokens").unwrap_or(0) as u64,
            output_tokens: row.try_get::<i64, _>("output_tokens").unwrap_or(0) as u64,
            total_cost: row.try_get::<f64, _>("total_cost").unwrap_or(0.0),
            average_latency: row.try_get::<f64, _>("average_latency").unwrap_or(0.0),
            p50_latency: 0.0,
            p95_latency: 0.0,
            p99_latency: 0.0,
        })
    }

    async fn get_metrics_by_model(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<ModelMetrics>> {
        let query = if user_id.is_some() {
            "SELECT
                model,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END)::REAL / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= $1 AND created_at <= $2 AND user_id = $3
             GROUP BY model
             ORDER BY requests DESC"
        } else {
            "SELECT
                model,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END)::REAL / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= $1 AND created_at <= $2
             GROUP BY model
             ORDER BY requests DESC"
        };

        let mut sql_query = sqlx::query(query).bind(start).bind(end);
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid);
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .context("Failed to get metrics by model")?;

        let mut results = Vec::new();
        for row in rows {
            results.push(ModelMetrics {
                model: row.try_get("model")?,
                requests: row.try_get::<i64, _>("requests")? as u64,
                tokens: row.try_get::<i64, _>("tokens")? as u64,
                cost: row.try_get("cost")?,
                avg_latency: row.try_get("avg_latency")?,
                error_rate: row.try_get("error_rate")?,
            });
        }

        Ok(results)
    }

    async fn get_metrics_by_provider(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<ProviderMetrics>> {
        let query = if user_id.is_some() {
            "SELECT
                provider,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END)::REAL / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= $1 AND created_at <= $2 AND user_id = $3
             GROUP BY provider
             ORDER BY requests DESC"
        } else {
            "SELECT
                provider,
                COUNT(*) as requests,
                COALESCE(SUM(input_tokens + output_tokens), 0) as tokens,
                COALESCE(SUM(cost), 0.0) as cost,
                COALESCE(AVG(latency_ms), 0.0) as avg_latency,
                (SUM(CASE WHEN status_code >= 400 THEN 1 ELSE 0 END)::REAL / COUNT(*)) as error_rate
             FROM request_logs
             WHERE created_at >= $1 AND created_at <= $2
             GROUP BY provider
             ORDER BY requests DESC"
        };

        let mut sql_query = sqlx::query(query).bind(start).bind(end);
        if let Some(uid) = user_id {
            sql_query = sql_query.bind(uid);
        }

        let rows = sql_query
            .fetch_all(&self.pool)
            .await
            .context("Failed to get metrics by provider")?;

        let mut results = Vec::new();
        for row in rows {
            results.push(ProviderMetrics {
                provider: row.try_get("provider")?,
                requests: row.try_get::<i64, _>("requests")? as u64,
                tokens: row.try_get::<i64, _>("tokens")? as u64,
                cost: row.try_get("cost")?,
                avg_latency: row.try_get("avg_latency")?,
                error_rate: row.try_get("error_rate")?,
            });
        }

        Ok(results)
    }
}
