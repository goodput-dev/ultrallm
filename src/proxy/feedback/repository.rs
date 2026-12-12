//! Feedback Repository
//!
//! Database operations for feedback storage and retrieval.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Pool, Postgres, Sqlite};
use std::collections::HashMap;
use tokio::sync::RwLock;
use uuid::Uuid;

use super::{Episode, Feedback, FeedbackFilter, FeedbackStats, Inference};

/// Feedback repository trait
#[async_trait]
pub trait FeedbackRepository: Send + Sync {
    /// Store feedback
    async fn create_feedback(&self, feedback: Feedback) -> Result<Feedback>;

    /// Get feedback by ID
    async fn get_feedback(&self, id: Uuid) -> Result<Option<Feedback>>;

    /// List feedback with filters
    async fn list_feedback(
        &self,
        filter: FeedbackFilter,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<Feedback>>;

    /// Get feedback statistics for a metric
    async fn get_feedback_stats(
        &self,
        metric_name: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<FeedbackStats>;

    /// Create episode
    async fn create_episode(&self, episode: Episode) -> Result<Episode>;

    /// Get episode by ID
    async fn get_episode(&self, id: Uuid) -> Result<Option<Episode>>;

    /// Update episode (add inference, end)
    async fn update_episode(&self, episode: Episode) -> Result<Episode>;

    /// Create inference record
    async fn create_inference(&self, inference: Inference) -> Result<Inference>;

    /// Get inference by ID
    async fn get_inference(&self, id: Uuid) -> Result<Option<Inference>>;

    /// Get inferences with positive feedback for DICL
    async fn get_positive_examples(
        &self,
        function_name: &str,
        metric_name: &str,
        limit: i64,
    ) -> Result<Vec<(Inference, Feedback)>>;

    /// Delete old feedback
    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64>;
}

/// SQLite implementation
pub struct SqliteFeedbackRepository {
    pool: Pool<Sqlite>,
}

impl SqliteFeedbackRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FeedbackRepository for SqliteFeedbackRepository {
    async fn create_feedback(&self, feedback: Feedback) -> Result<Feedback> {
        let feedback_type = serde_json::to_string(&feedback.feedback_type)?;
        let value = serde_json::to_string(&feedback.value)?;
        let metadata = serde_json::to_string(&feedback.metadata)?;

        sqlx::query(
            r#"
            INSERT INTO feedback (id, inference_id, episode_id, metric_name, feedback_type, value, user_id, metadata, created_at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(feedback.id.to_string())
        .bind(feedback.inference_id.map(|id| id.to_string()))
        .bind(feedback.episode_id.map(|id| id.to_string()))
        .bind(&feedback.metric_name)
        .bind(&feedback_type)
        .bind(&value)
        .bind(feedback.user_id.map(|id| id.to_string()))
        .bind(&metadata)
        .bind(feedback.created_at)
        .execute(&self.pool)
        .await?;

        Ok(feedback)
    }

    async fn get_feedback(&self, id: Uuid) -> Result<Option<Feedback>> {
        let row: Option<FeedbackRow> = sqlx::query_as("SELECT * FROM feedback WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| r.try_into()).transpose()
    }

    async fn list_feedback(
        &self,
        filter: FeedbackFilter,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<Feedback>> {
        let mut query = String::from("SELECT * FROM feedback WHERE 1=1");

        if filter.inference_id.is_some() {
            query.push_str(" AND inference_id = ?");
        }
        if filter.episode_id.is_some() {
            query.push_str(" AND episode_id = ?");
        }
        if filter.metric_name.is_some() {
            query.push_str(" AND metric_name = ?");
        }

        query.push_str(" ORDER BY created_at DESC LIMIT ? OFFSET ?");

        // Build query dynamically based on filters
        // AssertSqlSafe: only fixed filter fragments/placeholders are appended; values are bound.
        let rows: Vec<FeedbackRow> = sqlx::query_as(sqlx::AssertSqlSafe(query.as_str()))
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.pool)
            .await?;

        rows.into_iter().map(|r| r.try_into()).collect()
    }

    async fn get_feedback_stats(
        &self,
        metric_name: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<FeedbackStats> {
        let row: (i64, i64, i64, Option<f64>, Option<f64>, Option<f64>) = sqlx::query_as(
            r#"
            SELECT
                COUNT(*) as total_count,
                SUM(CASE WHEN value = 'true' OR value = '1' THEN 1 ELSE 0 END) as positive_count,
                SUM(CASE WHEN value = 'false' OR value = '0' THEN 1 ELSE 0 END) as negative_count,
                AVG(CAST(value AS REAL)) as avg_value,
                MIN(CAST(value AS REAL)) as min_value,
                MAX(CAST(value AS REAL)) as max_value
            FROM feedback
            WHERE metric_name = ? AND created_at BETWEEN ? AND ?
            "#,
        )
        .bind(metric_name)
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await?;

        Ok(FeedbackStats {
            total_count: row.0,
            positive_count: row.1,
            negative_count: row.2,
            average_value: row.3,
            min_value: row.4,
            max_value: row.5,
            std_dev: None, // SQLite doesn't have built-in stddev
        })
    }

    async fn create_episode(&self, episode: Episode) -> Result<Episode> {
        let metadata = serde_json::to_string(&episode.metadata)?;
        let inference_ids = serde_json::to_string(&episode.inference_ids)?;

        sqlx::query(
            r#"
            INSERT INTO episodes (id, user_id, metadata, inference_ids, started_at, ended_at)
            VALUES (?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(episode.id.to_string())
        .bind(episode.user_id.map(|id| id.to_string()))
        .bind(&metadata)
        .bind(&inference_ids)
        .bind(episode.started_at)
        .bind(episode.ended_at)
        .execute(&self.pool)
        .await?;

        Ok(episode)
    }

    async fn get_episode(&self, id: Uuid) -> Result<Option<Episode>> {
        let row: Option<EpisodeRow> = sqlx::query_as("SELECT * FROM episodes WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| r.try_into()).transpose()
    }

    async fn update_episode(&self, episode: Episode) -> Result<Episode> {
        let metadata = serde_json::to_string(&episode.metadata)?;
        let inference_ids = serde_json::to_string(&episode.inference_ids)?;

        sqlx::query(
            r#"
            UPDATE episodes SET metadata = ?, inference_ids = ?, ended_at = ?
            WHERE id = ?
            "#,
        )
        .bind(&metadata)
        .bind(&inference_ids)
        .bind(episode.ended_at)
        .bind(episode.id.to_string())
        .execute(&self.pool)
        .await?;

        Ok(episode)
    }

    async fn create_inference(&self, inference: Inference) -> Result<Inference> {
        sqlx::query(
            r#"
            INSERT INTO inferences (id, request_log_id, episode_id, function_name, variant_name, input_hash, created_at)
            VALUES (?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(inference.id.to_string())
        .bind(inference.request_log_id.to_string())
        .bind(inference.episode_id.map(|id| id.to_string()))
        .bind(&inference.function_name)
        .bind(&inference.variant_name)
        .bind(&inference.input_hash)
        .bind(inference.created_at)
        .execute(&self.pool)
        .await?;

        Ok(inference)
    }

    async fn get_inference(&self, id: Uuid) -> Result<Option<Inference>> {
        let row: Option<InferenceRow> = sqlx::query_as("SELECT * FROM inferences WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| r.try_into()).transpose()
    }

    async fn get_positive_examples(
        &self,
        _function_name: &str,
        _metric_name: &str,
        _limit: i64,
    ) -> Result<Vec<(Inference, Feedback)>> {
        // Simplified implementation - would need proper join handling
        // For production, implement proper join query and row mapping
        Ok(vec![])
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM feedback WHERE created_at < ?")
            .bind(date)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }
}

/// PostgreSQL implementation
pub struct PostgresFeedbackRepository {
    pool: Pool<Postgres>,
}

impl PostgresFeedbackRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FeedbackRepository for PostgresFeedbackRepository {
    async fn create_feedback(&self, feedback: Feedback) -> Result<Feedback> {
        let feedback_type = serde_json::to_string(&feedback.feedback_type)?;
        let value = serde_json::to_string(&feedback.value)?;
        let metadata = serde_json::to_value(&feedback.metadata)?;

        sqlx::query(
            r#"
            INSERT INTO feedback (id, inference_id, episode_id, metric_name, feedback_type, value, user_id, metadata, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
        )
        .bind(feedback.id)
        .bind(feedback.inference_id)
        .bind(feedback.episode_id)
        .bind(&feedback.metric_name)
        .bind(&feedback_type)
        .bind(&value)
        .bind(feedback.user_id)
        .bind(&metadata)
        .bind(feedback.created_at)
        .execute(&self.pool)
        .await?;

        Ok(feedback)
    }

    async fn get_feedback(&self, id: Uuid) -> Result<Option<Feedback>> {
        // Similar implementation to SQLite but with $1 syntax
        let row: Option<FeedbackRowPg> = sqlx::query_as("SELECT * FROM feedback WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| r.try_into()).transpose()
    }

    async fn list_feedback(
        &self,
        filter: FeedbackFilter,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<Feedback>> {
        let rows: Vec<FeedbackRowPg> = sqlx::query_as(
            r#"
            SELECT * FROM feedback
            WHERE ($1::uuid IS NULL OR inference_id = $1)
              AND ($2::uuid IS NULL OR episode_id = $2)
              AND ($3::text IS NULL OR metric_name = $3)
            ORDER BY created_at DESC
            LIMIT $4 OFFSET $5
            "#,
        )
        .bind(filter.inference_id)
        .bind(filter.episode_id)
        .bind(filter.metric_name)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(|r| r.try_into()).collect()
    }

    async fn get_feedback_stats(
        &self,
        metric_name: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<FeedbackStats> {
        let row: (i64, i64, i64, Option<f64>, Option<f64>, Option<f64>, Option<f64>) = sqlx::query_as(
            r#"
            SELECT
                COUNT(*)::bigint as total_count,
                SUM(CASE WHEN value::text IN ('true', '1') THEN 1 ELSE 0 END)::bigint as positive_count,
                SUM(CASE WHEN value::text IN ('false', '0') THEN 1 ELSE 0 END)::bigint as negative_count,
                AVG((value::text)::float) as avg_value,
                MIN((value::text)::float) as min_value,
                MAX((value::text)::float) as max_value,
                STDDEV((value::text)::float) as std_dev
            FROM feedback
            WHERE metric_name = $1 AND created_at BETWEEN $2 AND $3
            "#,
        )
        .bind(metric_name)
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await?;

        Ok(FeedbackStats {
            total_count: row.0,
            positive_count: row.1,
            negative_count: row.2,
            average_value: row.3,
            min_value: row.4,
            max_value: row.5,
            std_dev: row.6,
        })
    }

    async fn create_episode(&self, episode: Episode) -> Result<Episode> {
        let metadata = serde_json::to_value(&episode.metadata)?;

        sqlx::query(
            r#"
            INSERT INTO episodes (id, user_id, metadata, inference_ids, started_at, ended_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            "#,
        )
        .bind(episode.id)
        .bind(episode.user_id)
        .bind(&metadata)
        .bind(
            episode
                .inference_ids
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>(),
        )
        .bind(episode.started_at)
        .bind(episode.ended_at)
        .execute(&self.pool)
        .await?;

        Ok(episode)
    }

    async fn get_episode(&self, id: Uuid) -> Result<Option<Episode>> {
        let row: Option<EpisodeRowPg> = sqlx::query_as("SELECT * FROM episodes WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| r.try_into()).transpose()
    }

    async fn update_episode(&self, episode: Episode) -> Result<Episode> {
        let metadata = serde_json::to_value(&episode.metadata)?;

        sqlx::query(
            r#"
            UPDATE episodes SET metadata = $1, inference_ids = $2, ended_at = $3
            WHERE id = $4
            "#,
        )
        .bind(&metadata)
        .bind(
            episode
                .inference_ids
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>(),
        )
        .bind(episode.ended_at)
        .bind(episode.id)
        .execute(&self.pool)
        .await?;

        Ok(episode)
    }

    async fn create_inference(&self, inference: Inference) -> Result<Inference> {
        sqlx::query(
            r#"
            INSERT INTO inferences (id, request_log_id, episode_id, function_name, variant_name, input_hash, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
        )
        .bind(inference.id)
        .bind(inference.request_log_id)
        .bind(inference.episode_id)
        .bind(&inference.function_name)
        .bind(&inference.variant_name)
        .bind(&inference.input_hash)
        .bind(inference.created_at)
        .execute(&self.pool)
        .await?;

        Ok(inference)
    }

    async fn get_inference(&self, id: Uuid) -> Result<Option<Inference>> {
        let row: Option<InferenceRowPg> = sqlx::query_as("SELECT * FROM inferences WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;

        row.map(|r| r.try_into()).transpose()
    }

    async fn get_positive_examples(
        &self,
        _function_name: &str,
        _metric_name: &str,
        _limit: i64,
    ) -> Result<Vec<(Inference, Feedback)>> {
        // Simplified - would need proper join handling
        Ok(vec![])
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM feedback WHERE created_at < $1")
            .bind(date)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }
}

// Row types for SQLite
#[derive(sqlx::FromRow)]
struct FeedbackRow {
    id: String,
    inference_id: Option<String>,
    episode_id: Option<String>,
    metric_name: Option<String>,
    feedback_type: String,
    value: String,
    user_id: Option<String>,
    metadata: String,
    created_at: DateTime<Utc>,
}

impl TryFrom<FeedbackRow> for Feedback {
    type Error = anyhow::Error;

    fn try_from(row: FeedbackRow) -> Result<Self> {
        Ok(Feedback {
            id: Uuid::parse_str(&row.id)?,
            inference_id: row.inference_id.map(|s| Uuid::parse_str(&s)).transpose()?,
            episode_id: row.episode_id.map(|s| Uuid::parse_str(&s)).transpose()?,
            metric_name: row.metric_name,
            feedback_type: serde_json::from_str(&row.feedback_type)?,
            value: serde_json::from_str(&row.value)?,
            user_id: row.user_id.map(|s| Uuid::parse_str(&s)).transpose()?,
            metadata: serde_json::from_str(&row.metadata)?,
            created_at: row.created_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct EpisodeRow {
    id: String,
    user_id: Option<String>,
    metadata: String,
    inference_ids: String,
    started_at: DateTime<Utc>,
    ended_at: Option<DateTime<Utc>>,
}

impl TryFrom<EpisodeRow> for Episode {
    type Error = anyhow::Error;

    fn try_from(row: EpisodeRow) -> Result<Self> {
        Ok(Episode {
            id: Uuid::parse_str(&row.id)?,
            user_id: row.user_id.map(|s| Uuid::parse_str(&s)).transpose()?,
            metadata: serde_json::from_str(&row.metadata)?,
            inference_ids: serde_json::from_str(&row.inference_ids)?,
            started_at: row.started_at,
            ended_at: row.ended_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct InferenceRow {
    id: String,
    request_log_id: String,
    episode_id: Option<String>,
    function_name: String,
    variant_name: Option<String>,
    input_hash: String,
    created_at: DateTime<Utc>,
}

impl TryFrom<InferenceRow> for Inference {
    type Error = anyhow::Error;

    fn try_from(row: InferenceRow) -> Result<Self> {
        Ok(Inference {
            id: Uuid::parse_str(&row.id)?,
            request_log_id: Uuid::parse_str(&row.request_log_id)?,
            episode_id: row.episode_id.map(|s| Uuid::parse_str(&s)).transpose()?,
            function_name: row.function_name,
            variant_name: row.variant_name,
            input_hash: row.input_hash,
            created_at: row.created_at,
        })
    }
}

// PostgreSQL row types
#[derive(sqlx::FromRow)]
struct FeedbackRowPg {
    id: Uuid,
    inference_id: Option<Uuid>,
    episode_id: Option<Uuid>,
    metric_name: Option<String>,
    feedback_type: String,
    value: String,
    user_id: Option<Uuid>,
    metadata: serde_json::Value,
    created_at: DateTime<Utc>,
}

impl TryFrom<FeedbackRowPg> for Feedback {
    type Error = anyhow::Error;

    fn try_from(row: FeedbackRowPg) -> Result<Self> {
        Ok(Feedback {
            id: row.id,
            inference_id: row.inference_id,
            episode_id: row.episode_id,
            metric_name: row.metric_name,
            feedback_type: serde_json::from_str(&row.feedback_type)?,
            value: serde_json::from_str(&row.value)?,
            user_id: row.user_id,
            metadata: serde_json::from_value(row.metadata)?,
            created_at: row.created_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct EpisodeRowPg {
    id: Uuid,
    user_id: Option<Uuid>,
    metadata: serde_json::Value,
    inference_ids: Vec<String>,
    started_at: DateTime<Utc>,
    ended_at: Option<DateTime<Utc>>,
}

impl TryFrom<EpisodeRowPg> for Episode {
    type Error = anyhow::Error;

    fn try_from(row: EpisodeRowPg) -> Result<Self> {
        Ok(Episode {
            id: row.id,
            user_id: row.user_id,
            metadata: serde_json::from_value(row.metadata)?,
            inference_ids: row
                .inference_ids
                .iter()
                .map(|s| Uuid::parse_str(s))
                .collect::<Result<_, _>>()?,
            started_at: row.started_at,
            ended_at: row.ended_at,
        })
    }
}

#[derive(sqlx::FromRow)]
struct InferenceRowPg {
    id: Uuid,
    request_log_id: Uuid,
    episode_id: Option<Uuid>,
    function_name: String,
    variant_name: Option<String>,
    input_hash: String,
    created_at: DateTime<Utc>,
}

impl TryFrom<InferenceRowPg> for Inference {
    type Error = anyhow::Error;

    fn try_from(row: InferenceRowPg) -> Result<Self> {
        Ok(Inference {
            id: row.id,
            request_log_id: row.request_log_id,
            episode_id: row.episode_id,
            function_name: row.function_name,
            variant_name: row.variant_name,
            input_hash: row.input_hash,
            created_at: row.created_at,
        })
    }
}

/// In-memory feedback repository (for development/testing)
pub struct InMemoryFeedbackRepository {
    feedback: RwLock<HashMap<Uuid, Feedback>>,
    episodes: RwLock<HashMap<Uuid, Episode>>,
    inferences: RwLock<HashMap<Uuid, Inference>>,
}

impl InMemoryFeedbackRepository {
    pub fn new() -> Self {
        Self {
            feedback: RwLock::new(HashMap::new()),
            episodes: RwLock::new(HashMap::new()),
            inferences: RwLock::new(HashMap::new()),
        }
    }
}

impl Default for InMemoryFeedbackRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl FeedbackRepository for InMemoryFeedbackRepository {
    async fn create_feedback(&self, feedback: Feedback) -> Result<Feedback> {
        let mut store = self.feedback.write().await;
        store.insert(feedback.id, feedback.clone());
        Ok(feedback)
    }

    async fn get_feedback(&self, id: Uuid) -> Result<Option<Feedback>> {
        let store = self.feedback.read().await;
        Ok(store.get(&id).cloned())
    }

    async fn list_feedback(
        &self,
        filter: FeedbackFilter,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<Feedback>> {
        let store = self.feedback.read().await;
        let mut results: Vec<Feedback> = store
            .values()
            .filter(|f| {
                if let Some(inference_id) = filter.inference_id {
                    if f.inference_id != Some(inference_id) {
                        return false;
                    }
                }
                if let Some(episode_id) = filter.episode_id {
                    if f.episode_id != Some(episode_id) {
                        return false;
                    }
                }
                if let Some(ref metric_name) = filter.metric_name {
                    if f.metric_name.as_ref() != Some(metric_name) {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();

        results.sort_by_key(|f| std::cmp::Reverse(f.created_at));
        Ok(results
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect())
    }

    async fn get_feedback_stats(
        &self,
        metric_name: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<FeedbackStats> {
        let store = self.feedback.read().await;
        let relevant: Vec<&Feedback> = store
            .values()
            .filter(|f| {
                f.metric_name.as_deref() == Some(metric_name)
                    && f.created_at >= start
                    && f.created_at <= end
            })
            .collect();

        let total_count = relevant.len() as i64;
        let positive_count = relevant
            .iter()
            .filter(|f| matches!(f.value, super::FeedbackValue::Boolean(true)))
            .count() as i64;
        let negative_count = relevant
            .iter()
            .filter(|f| matches!(f.value, super::FeedbackValue::Boolean(false)))
            .count() as i64;

        let float_values: Vec<f64> = relevant.iter().filter_map(|f| f.value.as_float()).collect();

        let average_value = if float_values.is_empty() {
            None
        } else {
            Some(float_values.iter().sum::<f64>() / float_values.len() as f64)
        };

        let min_value = float_values.iter().copied().reduce(f64::min);
        let max_value = float_values.iter().copied().reduce(f64::max);

        Ok(FeedbackStats {
            total_count,
            positive_count,
            negative_count,
            average_value,
            min_value,
            max_value,
            std_dev: None,
        })
    }

    async fn create_episode(&self, episode: Episode) -> Result<Episode> {
        let mut store = self.episodes.write().await;
        store.insert(episode.id, episode.clone());
        Ok(episode)
    }

    async fn get_episode(&self, id: Uuid) -> Result<Option<Episode>> {
        let store = self.episodes.read().await;
        Ok(store.get(&id).cloned())
    }

    async fn update_episode(&self, episode: Episode) -> Result<Episode> {
        let mut store = self.episodes.write().await;
        store.insert(episode.id, episode.clone());
        Ok(episode)
    }

    async fn create_inference(&self, inference: Inference) -> Result<Inference> {
        let mut store = self.inferences.write().await;
        store.insert(inference.id, inference.clone());
        Ok(inference)
    }

    async fn get_inference(&self, id: Uuid) -> Result<Option<Inference>> {
        let store = self.inferences.read().await;
        Ok(store.get(&id).cloned())
    }

    async fn get_positive_examples(
        &self,
        function_name: &str,
        metric_name: &str,
        limit: i64,
    ) -> Result<Vec<(Inference, Feedback)>> {
        let feedback_store = self.feedback.read().await;
        let inference_store = self.inferences.read().await;

        let positive_feedback: Vec<&Feedback> = feedback_store
            .values()
            .filter(|f| {
                f.metric_name.as_deref() == Some(metric_name)
                    && matches!(f.value, super::FeedbackValue::Boolean(true))
            })
            .collect();

        let mut results = Vec::new();
        for fb in positive_feedback {
            if let Some(inference_id) = fb.inference_id {
                if let Some(inference) = inference_store.get(&inference_id) {
                    if inference.function_name == function_name {
                        results.push((inference.clone(), fb.clone()));
                        if results.len() >= limit as usize {
                            break;
                        }
                    }
                }
            }
        }

        Ok(results)
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let mut store = self.feedback.write().await;
        let before_count = store.len();
        store.retain(|_, f| f.created_at >= date);
        Ok((before_count - store.len()) as u64)
    }
}
