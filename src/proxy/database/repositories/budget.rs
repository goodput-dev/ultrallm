//! Budget and spend record repository implementations

use anyhow::{Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{Pool, Postgres, Row, Sqlite};
use uuid::Uuid;

use super::{BudgetRepository, SpendRecordRepository};
use crate::proxy::cost::{BudgetEntityType, BudgetLimit, BudgetLimitType, SpendRecord};

// ===== SQLite Implementations =====

pub struct SqliteBudgetRepository {
    pool: Pool<Sqlite>,
}

impl SqliteBudgetRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BudgetRepository for SqliteBudgetRepository {
    async fn create(&self, budget: BudgetLimit) -> Result<BudgetLimit> {
        let entity_type_str = format!("{:?}", budget.entity_type);
        let limit_type_str = format!("{:?}", budget.limit_type);

        sqlx::query(
            "INSERT INTO budget_limits (id, entity_type, entity_id, limit_type, limit_value, current_usage, reset_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(budget.id.to_string())
        .bind(&entity_type_str)
        .bind(&budget.entity_id)
        .bind(&limit_type_str)
        .bind(budget.limit_value)
        .bind(budget.current_usage)
        .bind(budget.reset_at)
        .bind(budget.created_at)
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .context("Failed to create budget limit")?;

        Ok(budget)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<BudgetLimit>> {
        let row = sqlx::query(
            "SELECT id, entity_type, entity_id, limit_type, limit_value, current_usage, reset_at, created_at
             FROM budget_limits WHERE id = ?"
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await
        .context("Failed to find budget by ID")?;

        if let Some(row) = row {
            let entity_type_str: String = row.try_get("entity_type")?;
            let limit_type_str: String = row.try_get("limit_type")?;

            Ok(Some(BudgetLimit {
                id: Uuid::parse_str(&row.try_get::<String, _>("id")?)?,
                entity_type: parse_entity_type(&entity_type_str)?,
                entity_id: row.try_get("entity_id")?,
                limit_type: parse_limit_type(&limit_type_str)?,
                limit_value: row.try_get("limit_value")?,
                current_usage: row.try_get("current_usage")?,
                reset_at: row.try_get("reset_at")?,
                created_at: row.try_get("created_at")?,
            }))
        } else {
            Ok(None)
        }
    }

    async fn find_by_entity(&self, entity_type: &str, entity_id: &str) -> Result<Vec<BudgetLimit>> {
        let rows = sqlx::query(
            "SELECT id, entity_type, entity_id, limit_type, limit_value, current_usage, reset_at, created_at
             FROM budget_limits WHERE entity_type = ? AND entity_id = ?"
        )
        .bind(entity_type)
        .bind(entity_id)
        .fetch_all(&self.pool)
        .await
        .context("Failed to find budgets by entity")?;

        let mut budgets = Vec::new();
        for row in rows {
            let entity_type_str: String = row.try_get("entity_type")?;
            let limit_type_str: String = row.try_get("limit_type")?;

            budgets.push(BudgetLimit {
                id: Uuid::parse_str(&row.try_get::<String, _>("id")?)?,
                entity_type: parse_entity_type(&entity_type_str)?,
                entity_id: row.try_get("entity_id")?,
                limit_type: parse_limit_type(&limit_type_str)?,
                limit_value: row.try_get("limit_value")?,
                current_usage: row.try_get("current_usage")?,
                reset_at: row.try_get("reset_at")?,
                created_at: row.try_get("created_at")?,
            });
        }

        Ok(budgets)
    }

    async fn update_usage(
        &self,
        id: Uuid,
        current_usage: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query("UPDATE budget_limits SET current_usage = ?, updated_at = ? WHERE id = ?")
            .bind(current_usage)
            .bind(updated_at)
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .context("Failed to update budget usage")?;

        Ok(())
    }

    async fn reset_usage(&self, id: Uuid, reset_at: DateTime<Utc>) -> Result<()> {
        sqlx::query("UPDATE budget_limits SET current_usage = 0.0, reset_at = ?, updated_at = ? WHERE id = ?")
            .bind(reset_at)
            .bind(Utc::now())
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .context("Failed to reset budget usage")?;

        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM budget_limits WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .context("Failed to delete budget")?;

        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<BudgetLimit>> {
        let rows = sqlx::query(
            "SELECT id, entity_type, entity_id, limit_type, limit_value, current_usage, reset_at, created_at
             FROM budget_limits ORDER BY created_at DESC LIMIT ? OFFSET ?"
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .context("Failed to list budgets")?;

        let mut budgets = Vec::new();
        for row in rows {
            let entity_type_str: String = row.try_get("entity_type")?;
            let limit_type_str: String = row.try_get("limit_type")?;

            budgets.push(BudgetLimit {
                id: Uuid::parse_str(&row.try_get::<String, _>("id")?)?,
                entity_type: parse_entity_type(&entity_type_str)?,
                entity_id: row.try_get("entity_id")?,
                limit_type: parse_limit_type(&limit_type_str)?,
                limit_value: row.try_get("limit_value")?,
                current_usage: row.try_get("current_usage")?,
                reset_at: row.try_get("reset_at")?,
                created_at: row.try_get("created_at")?,
            });
        }

        Ok(budgets)
    }
}

pub struct SqliteSpendRecordRepository {
    pool: Pool<Sqlite>,
}

impl SqliteSpendRecordRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SpendRecordRepository for SqliteSpendRecordRepository {
    async fn create(&self, record: SpendRecord) -> Result<SpendRecord> {
        let metadata_json = serde_json::to_string(&record.metadata)?;

        sqlx::query(
            "INSERT INTO spend_records (id, user_id, api_key_id, model, provider, cost, input_tokens, output_tokens, request_id, start_time, end_time, metadata, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(record.id.to_string())
        .bind(record.user_id.map(|u| u.to_string()))
        .bind(record.api_key_id.map(|k| k.to_string()))
        .bind(&record.model)
        .bind(&record.provider)
        .bind(record.cost)
        .bind(record.input_tokens as i64)
        .bind(record.output_tokens as i64)
        .bind(&record.request_id)
        .bind(record.start_time)
        .bind(record.end_time)
        .bind(metadata_json)
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .context("Failed to create spend record")?;

        Ok(record)
    }

    async fn find_by_user_id(
        &self,
        user_id: Uuid,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<SpendRecord>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, cost, input_tokens, output_tokens, request_id, start_time, end_time, metadata
             FROM spend_records WHERE user_id = ? ORDER BY start_time DESC LIMIT ? OFFSET ?"
        )
        .bind(user_id.to_string())
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .context("Failed to find spend records by user ID")?;

        parse_spend_records(rows)
    }

    async fn find_by_date_range(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<SpendRecord>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, cost, input_tokens, output_tokens, request_id, start_time, end_time, metadata
             FROM spend_records WHERE start_time >= ? AND end_time <= ? ORDER BY start_time DESC LIMIT ? OFFSET ?"
        )
        .bind(start)
        .bind(end)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .context("Failed to find spend records by date range")?;

        parse_spend_records(rows)
    }

    async fn get_user_spend_total(
        &self,
        user_id: Uuid,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<f64> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(cost), 0.0) as total FROM spend_records
             WHERE user_id = ? AND start_time >= ? AND end_time <= ?",
        )
        .bind(user_id.to_string())
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get user spend total")?;

        Ok(row.try_get("total")?)
    }

    async fn get_model_spend_total(
        &self,
        model: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<f64> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(cost), 0.0) as total FROM spend_records
             WHERE model = ? AND start_time >= ? AND end_time <= ?",
        )
        .bind(model)
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get model spend total")?;

        Ok(row.try_get("total")?)
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM spend_records WHERE created_at < ?")
            .bind(date)
            .execute(&self.pool)
            .await
            .context("Failed to delete old spend records")?;

        Ok(result.rows_affected())
    }
}

// ===== PostgreSQL Implementations =====

pub struct PostgresBudgetRepository {
    pool: Pool<Postgres>,
}

impl PostgresBudgetRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BudgetRepository for PostgresBudgetRepository {
    async fn create(&self, budget: BudgetLimit) -> Result<BudgetLimit> {
        let entity_type_str = format!("{:?}", budget.entity_type);
        let limit_type_str = format!("{:?}", budget.limit_type);

        sqlx::query(
            "INSERT INTO budget_limits (id, entity_type, entity_id, limit_type, limit_value, current_usage, reset_at, created_at, updated_at)
             VALUES ($1, $2::budget_entity_type, $3, $4::budget_limit_type, $5, $6, $7, $8, $9)"
        )
        .bind(budget.id)
        .bind(&entity_type_str)
        .bind(&budget.entity_id)
        .bind(&limit_type_str)
        .bind(budget.limit_value)
        .bind(budget.current_usage)
        .bind(budget.reset_at)
        .bind(budget.created_at)
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .context("Failed to create budget limit")?;

        Ok(budget)
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<BudgetLimit>> {
        let row = sqlx::query(
            "SELECT id, entity_type::text, entity_id, limit_type::text, limit_value, current_usage, reset_at, created_at
             FROM budget_limits WHERE id = $1"
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .context("Failed to find budget by ID")?;

        if let Some(row) = row {
            let entity_type_str: String = row.try_get("entity_type")?;
            let limit_type_str: String = row.try_get("limit_type")?;

            Ok(Some(BudgetLimit {
                id: row.try_get("id")?,
                entity_type: parse_entity_type(&entity_type_str)?,
                entity_id: row.try_get("entity_id")?,
                limit_type: parse_limit_type(&limit_type_str)?,
                limit_value: row.try_get("limit_value")?,
                current_usage: row.try_get("current_usage")?,
                reset_at: row.try_get("reset_at")?,
                created_at: row.try_get("created_at")?,
            }))
        } else {
            Ok(None)
        }
    }

    async fn find_by_entity(&self, entity_type: &str, entity_id: &str) -> Result<Vec<BudgetLimit>> {
        let rows = sqlx::query(
            "SELECT id, entity_type::text, entity_id, limit_type::text, limit_value, current_usage, reset_at, created_at
             FROM budget_limits WHERE entity_type::text = $1 AND entity_id = $2"
        )
        .bind(entity_type)
        .bind(entity_id)
        .fetch_all(&self.pool)
        .await
        .context("Failed to find budgets by entity")?;

        let mut budgets = Vec::new();
        for row in rows {
            let entity_type_str: String = row.try_get("entity_type")?;
            let limit_type_str: String = row.try_get("limit_type")?;

            budgets.push(BudgetLimit {
                id: row.try_get("id")?,
                entity_type: parse_entity_type(&entity_type_str)?,
                entity_id: row.try_get("entity_id")?,
                limit_type: parse_limit_type(&limit_type_str)?,
                limit_value: row.try_get("limit_value")?,
                current_usage: row.try_get("current_usage")?,
                reset_at: row.try_get("reset_at")?,
                created_at: row.try_get("created_at")?,
            });
        }

        Ok(budgets)
    }

    async fn update_usage(
        &self,
        id: Uuid,
        current_usage: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<()> {
        sqlx::query("UPDATE budget_limits SET current_usage = $1, updated_at = $2 WHERE id = $3")
            .bind(current_usage)
            .bind(updated_at)
            .bind(id)
            .execute(&self.pool)
            .await
            .context("Failed to update budget usage")?;

        Ok(())
    }

    async fn reset_usage(&self, id: Uuid, reset_at: DateTime<Utc>) -> Result<()> {
        sqlx::query("UPDATE budget_limits SET current_usage = 0.0, reset_at = $1, updated_at = $2 WHERE id = $3")
            .bind(reset_at)
            .bind(Utc::now())
            .bind(id)
            .execute(&self.pool)
            .await
            .context("Failed to reset budget usage")?;

        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM budget_limits WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .context("Failed to delete budget")?;

        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<BudgetLimit>> {
        let rows = sqlx::query(
            "SELECT id, entity_type::text, entity_id, limit_type::text, limit_value, current_usage, reset_at, created_at
             FROM budget_limits ORDER BY created_at DESC LIMIT $1 OFFSET $2"
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .context("Failed to list budgets")?;

        let mut budgets = Vec::new();
        for row in rows {
            let entity_type_str: String = row.try_get("entity_type")?;
            let limit_type_str: String = row.try_get("limit_type")?;

            budgets.push(BudgetLimit {
                id: row.try_get("id")?,
                entity_type: parse_entity_type(&entity_type_str)?,
                entity_id: row.try_get("entity_id")?,
                limit_type: parse_limit_type(&limit_type_str)?,
                limit_value: row.try_get("limit_value")?,
                current_usage: row.try_get("current_usage")?,
                reset_at: row.try_get("reset_at")?,
                created_at: row.try_get("created_at")?,
            });
        }

        Ok(budgets)
    }
}

pub struct PostgresSpendRecordRepository {
    pool: Pool<Postgres>,
}

impl PostgresSpendRecordRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SpendRecordRepository for PostgresSpendRecordRepository {
    async fn create(&self, record: SpendRecord) -> Result<SpendRecord> {
        let metadata_json = serde_json::to_value(&record.metadata)?;

        sqlx::query(
            "INSERT INTO spend_records (id, user_id, api_key_id, model, provider, cost, input_tokens, output_tokens, request_id, start_time, end_time, metadata, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)"
        )
        .bind(record.id)
        .bind(record.user_id)
        .bind(record.api_key_id)
        .bind(&record.model)
        .bind(&record.provider)
        .bind(record.cost)
        .bind(record.input_tokens as i32)
        .bind(record.output_tokens as i32)
        .bind(&record.request_id)
        .bind(record.start_time)
        .bind(record.end_time)
        .bind(metadata_json)
        .bind(Utc::now())
        .execute(&self.pool)
        .await
        .context("Failed to create spend record")?;

        Ok(record)
    }

    async fn find_by_user_id(
        &self,
        user_id: Uuid,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<SpendRecord>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, cost, input_tokens, output_tokens, request_id, start_time, end_time, metadata
             FROM spend_records WHERE user_id = $1 ORDER BY start_time DESC LIMIT $2 OFFSET $3"
        )
        .bind(user_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .context("Failed to find spend records by user ID")?;

        parse_spend_records_postgres(rows)
    }

    async fn find_by_date_range(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<SpendRecord>> {
        let rows = sqlx::query(
            "SELECT id, user_id, api_key_id, model, provider, cost, input_tokens, output_tokens, request_id, start_time, end_time, metadata
             FROM spend_records WHERE start_time >= $1 AND end_time <= $2 ORDER BY start_time DESC LIMIT $3 OFFSET $4"
        )
        .bind(start)
        .bind(end)
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await
        .context("Failed to find spend records by date range")?;

        parse_spend_records_postgres(rows)
    }

    async fn get_user_spend_total(
        &self,
        user_id: Uuid,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<f64> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(cost), 0.0) as total FROM spend_records
             WHERE user_id = $1 AND start_time >= $2 AND end_time <= $3",
        )
        .bind(user_id)
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get user spend total")?;

        Ok(row.try_get("total")?)
    }

    async fn get_model_spend_total(
        &self,
        model: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<f64> {
        let row = sqlx::query(
            "SELECT COALESCE(SUM(cost), 0.0) as total FROM spend_records
             WHERE model = $1 AND start_time >= $2 AND end_time <= $3",
        )
        .bind(model)
        .bind(start)
        .bind(end)
        .fetch_one(&self.pool)
        .await
        .context("Failed to get model spend total")?;

        Ok(row.try_get("total")?)
    }

    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64> {
        let result = sqlx::query("DELETE FROM spend_records WHERE created_at < $1")
            .bind(date)
            .execute(&self.pool)
            .await
            .context("Failed to delete old spend records")?;

        Ok(result.rows_affected())
    }
}

// ===== Helper Functions =====

fn parse_entity_type(s: &str) -> Result<BudgetEntityType> {
    match s {
        "User" => Ok(BudgetEntityType::User),
        "Team" => Ok(BudgetEntityType::Team),
        "Organization" => Ok(BudgetEntityType::Organization),
        "Model" => Ok(BudgetEntityType::Model),
        "Global" => Ok(BudgetEntityType::Global),
        _ => Err(anyhow::anyhow!("Invalid budget entity type: {}", s)),
    }
}

fn parse_limit_type(s: &str) -> Result<BudgetLimitType> {
    match s {
        "Daily" => Ok(BudgetLimitType::Daily),
        "Weekly" => Ok(BudgetLimitType::Weekly),
        "Monthly" => Ok(BudgetLimitType::Monthly),
        "Total" => Ok(BudgetLimitType::Total),
        _ => Err(anyhow::anyhow!("Invalid budget limit type: {}", s)),
    }
}

fn parse_spend_records(rows: Vec<sqlx::sqlite::SqliteRow>) -> Result<Vec<SpendRecord>> {
    use sqlx::Row;

    let mut records = Vec::new();
    for row in rows {
        let metadata_str: String = row.try_get("metadata")?;
        let metadata = serde_json::from_str(&metadata_str)?;

        records.push(SpendRecord {
            id: Uuid::parse_str(&row.try_get::<String, _>("id")?)?,
            user_id: row
                .try_get::<Option<String>, _>("user_id")?
                .map(|s| Uuid::parse_str(&s))
                .transpose()?,
            api_key_id: row
                .try_get::<Option<String>, _>("api_key_id")?
                .map(|s| Uuid::parse_str(&s))
                .transpose()?,
            model: row.try_get("model")?,
            provider: row.try_get("provider")?,
            cost: row.try_get("cost")?,
            input_tokens: row.try_get::<i64, _>("input_tokens")? as u32,
            output_tokens: row.try_get::<i64, _>("output_tokens")? as u32,
            request_id: row.try_get("request_id")?,
            start_time: row.try_get("start_time")?,
            end_time: row.try_get("end_time")?,
            metadata,
        });
    }
    Ok(records)
}

fn parse_spend_records_postgres(rows: Vec<sqlx::postgres::PgRow>) -> Result<Vec<SpendRecord>> {
    use sqlx::Row;

    let mut records = Vec::new();
    for row in rows {
        let metadata: serde_json::Value = row.try_get("metadata")?;
        let metadata_map = serde_json::from_value(metadata)?;

        records.push(SpendRecord {
            id: row.try_get("id")?,
            user_id: row.try_get("user_id")?,
            api_key_id: row.try_get("api_key_id")?,
            model: row.try_get("model")?,
            provider: row.try_get("provider")?,
            cost: row.try_get("cost")?,
            input_tokens: row.try_get::<i32, _>("input_tokens")? as u32,
            output_tokens: row.try_get::<i32, _>("output_tokens")? as u32,
            request_id: row.try_get("request_id")?,
            start_time: row.try_get("start_time")?,
            end_time: row.try_get("end_time")?,
            metadata: metadata_map,
        });
    }
    Ok(records)
}
