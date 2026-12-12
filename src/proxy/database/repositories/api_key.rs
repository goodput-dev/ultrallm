//! API key repository implementations

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use sqlx::{Pool, Postgres, Row, Sqlite};
use uuid::Uuid;

use super::ApiKeyRepository;
use crate::proxy::database::models::{ApiKey, CreateApiKey};

/// SQLite API key repository
pub struct SqliteApiKeyRepository {
    pool: Pool<Sqlite>,
}

impl SqliteApiKeyRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ApiKeyRepository for SqliteApiKeyRepository {
    async fn create(&self, api_key: CreateApiKey, key_hash: String) -> Result<ApiKey> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let permissions_json = serde_json::to_string(&api_key.permissions)?;
        let allowed_models_json = api_key
            .allowed_models
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;

        sqlx::query(
            "INSERT INTO api_keys (id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(id.to_string())
        .bind(api_key.user_id.to_string())
        .bind(&key_hash)
        .bind(&api_key.key_name)
        .bind(&permissions_json)
        .bind(api_key.rate_limit_rpm)
        .bind(api_key.rate_limit_tpm)
        .bind(true)
        .bind(api_key.expires_at)
        .bind(now)
        .bind(None::<chrono::DateTime<Utc>>)
        .bind(allowed_models_json)
        .bind(api_key.budget_limit)
        .bind(0.0_f64)
        .bind(api_key.budget_period.clone())
        .bind(None::<chrono::DateTime<Utc>>)
        .execute(&self.pool)
        .await?;

        Ok(ApiKey {
            id,
            user_id: api_key.user_id,
            key_hash,
            key_name: api_key.key_name,
            permissions: permissions_json,
            rate_limit_rpm: api_key.rate_limit_rpm,
            rate_limit_tpm: api_key.rate_limit_tpm,
            is_active: true,
            expires_at: api_key.expires_at,
            created_at: now,
            last_used_at: None,
            allowed_models: api_key
                .allowed_models
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
            budget_limit: api_key.budget_limit,
            current_spend: Some(0.0),
            budget_period: api_key.budget_period,
            budget_reset_at: None,
            organization_id: None,
            team_id: None,
            scope: None,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<ApiKey>> {
        let row = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(ApiKey {
                id: Uuid::parse_str(r.get("id"))?,
                user_id: Uuid::parse_str(r.get("user_id"))?,
                key_hash: r.get("key_hash"),
                key_name: r.get("key_name"),
                permissions: r.get("permissions"),
                rate_limit_rpm: r.get("rate_limit_rpm"),
                rate_limit_tpm: r.get("rate_limit_tpm"),
                is_active: r.get("is_active"),
                expires_at: r.get("expires_at"),
                created_at: r.get("created_at"),
                last_used_at: r.get("last_used_at"),
                allowed_models: r.try_get("allowed_models").ok(),
                budget_limit: r.try_get("budget_limit").ok(),
                current_spend: r.try_get("current_spend").ok(),
                budget_period: r.try_get("budget_period").ok(),
                budget_reset_at: r.try_get("budget_reset_at").ok(),
                organization_id: r
                    .try_get::<String, _>("organization_id")
                    .ok()
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                team_id: r
                    .try_get::<String, _>("team_id")
                    .ok()
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                scope: r.try_get("scope").ok(),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_hash(&self, key_hash: &str) -> Result<Option<ApiKey>> {
        let row = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys WHERE key_hash = ?",
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(ApiKey {
                id: Uuid::parse_str(r.get("id"))?,
                user_id: Uuid::parse_str(r.get("user_id"))?,
                key_hash: r.get("key_hash"),
                key_name: r.get("key_name"),
                permissions: r.get("permissions"),
                rate_limit_rpm: r.get("rate_limit_rpm"),
                rate_limit_tpm: r.get("rate_limit_tpm"),
                is_active: r.get("is_active"),
                expires_at: r.get("expires_at"),
                created_at: r.get("created_at"),
                last_used_at: r.get("last_used_at"),
                allowed_models: r.try_get("allowed_models").ok(),
                budget_limit: r.try_get("budget_limit").ok(),
                current_spend: r.try_get("current_spend").ok(),
                budget_period: r.try_get("budget_period").ok(),
                budget_reset_at: r.try_get("budget_reset_at").ok(),
                organization_id: r
                    .try_get::<String, _>("organization_id")
                    .ok()
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                team_id: r
                    .try_get::<String, _>("team_id")
                    .ok()
                    .and_then(|s| Uuid::parse_str(&s).ok()),
                scope: r.try_get("scope").ok(),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_user_id(&self, user_id: Uuid) -> Result<Vec<ApiKey>> {
        let rows = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys WHERE user_id = ? ORDER BY created_at DESC",
        )
        .bind(user_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(ApiKey {
                    id: Uuid::parse_str(r.get("id"))?,
                    user_id: Uuid::parse_str(r.get("user_id"))?,
                    key_hash: r.get("key_hash"),
                    key_name: r.get("key_name"),
                    permissions: r.get("permissions"),
                    rate_limit_rpm: r.get("rate_limit_rpm"),
                    rate_limit_tpm: r.get("rate_limit_tpm"),
                    is_active: r.get("is_active"),
                    expires_at: r.get("expires_at"),
                    created_at: r.get("created_at"),
                    last_used_at: r.get("last_used_at"),
                    allowed_models: r.try_get("allowed_models").ok(),
                    budget_limit: r.try_get("budget_limit").ok(),
                    current_spend: r.try_get("current_spend").ok(),
                    budget_period: r.try_get("budget_period").ok(),
                    budget_reset_at: r.try_get("budget_reset_at").ok(),
                    organization_id: r
                        .try_get::<String, _>("organization_id")
                        .ok()
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    team_id: r
                        .try_get::<String, _>("team_id")
                        .ok()
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    scope: r.try_get("scope").ok(),
                })
            })
            .collect()
    }

    async fn update(&self, id: Uuid, is_active: bool) -> Result<ApiKey> {
        sqlx::query("UPDATE api_keys SET is_active = ? WHERE id = ?")
            .bind(is_active)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("API key not found after update"))
    }

    async fn update_last_used(&self, id: Uuid) -> Result<()> {
        let now = Utc::now();
        sqlx::query("UPDATE api_keys SET last_used_at = ? WHERE id = ?")
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM api_keys WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<ApiKey>> {
        let rows = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys ORDER BY created_at DESC LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(ApiKey {
                    id: Uuid::parse_str(r.get("id"))?,
                    user_id: Uuid::parse_str(r.get("user_id"))?,
                    key_hash: r.get("key_hash"),
                    key_name: r.get("key_name"),
                    permissions: r.get("permissions"),
                    rate_limit_rpm: r.get("rate_limit_rpm"),
                    rate_limit_tpm: r.get("rate_limit_tpm"),
                    is_active: r.get("is_active"),
                    expires_at: r.get("expires_at"),
                    created_at: r.get("created_at"),
                    last_used_at: r.get("last_used_at"),
                    allowed_models: r.try_get("allowed_models").ok(),
                    budget_limit: r.try_get("budget_limit").ok(),
                    current_spend: r.try_get("current_spend").ok(),
                    budget_period: r.try_get("budget_period").ok(),
                    budget_reset_at: r.try_get("budget_reset_at").ok(),
                    organization_id: r
                        .try_get::<String, _>("organization_id")
                        .ok()
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    team_id: r
                        .try_get::<String, _>("team_id")
                        .ok()
                        .and_then(|s| Uuid::parse_str(&s).ok()),
                    scope: r.try_get("scope").ok(),
                })
            })
            .collect()
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM api_keys")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }
}

/// PostgreSQL API key repository
pub struct PostgresApiKeyRepository {
    pool: Pool<Postgres>,
}

impl PostgresApiKeyRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ApiKeyRepository for PostgresApiKeyRepository {
    async fn create(&self, api_key: CreateApiKey, key_hash: String) -> Result<ApiKey> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let permissions_json = serde_json::to_string(&api_key.permissions)?;
        let allowed_models_json = api_key
            .allowed_models
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;

        sqlx::query(
            "INSERT INTO api_keys (id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)"
        )
        .bind(id)
        .bind(api_key.user_id)
        .bind(&key_hash)
        .bind(&api_key.key_name)
        .bind(&permissions_json)
        .bind(api_key.rate_limit_rpm)
        .bind(api_key.rate_limit_tpm)
        .bind(true)
        .bind(api_key.expires_at)
        .bind(now)
        .bind(None::<chrono::DateTime<Utc>>)
        .bind(allowed_models_json)
        .bind(api_key.budget_limit)
        .bind(0.0_f64)
        .bind(api_key.budget_period.clone())
        .bind(None::<chrono::DateTime<Utc>>)
        .execute(&self.pool)
        .await?;

        Ok(ApiKey {
            id,
            user_id: api_key.user_id,
            key_hash,
            key_name: api_key.key_name,
            permissions: permissions_json,
            rate_limit_rpm: api_key.rate_limit_rpm,
            rate_limit_tpm: api_key.rate_limit_tpm,
            is_active: true,
            expires_at: api_key.expires_at,
            created_at: now,
            last_used_at: None,
            allowed_models: api_key
                .allowed_models
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
            budget_limit: api_key.budget_limit,
            current_spend: Some(0.0),
            budget_period: api_key.budget_period,
            budget_reset_at: None,
            organization_id: None,
            team_id: None,
            scope: None,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<ApiKey>> {
        let row = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(ApiKey {
                id: r.get("id"),
                user_id: r.get("user_id"),
                key_hash: r.get("key_hash"),
                key_name: r.get("key_name"),
                permissions: r.get("permissions"),
                rate_limit_rpm: r.get("rate_limit_rpm"),
                rate_limit_tpm: r.get("rate_limit_tpm"),
                is_active: r.get("is_active"),
                expires_at: r.get("expires_at"),
                created_at: r.get("created_at"),
                last_used_at: r.get("last_used_at"),
                allowed_models: r.try_get("allowed_models").ok(),
                budget_limit: r.try_get("budget_limit").ok(),
                current_spend: r.try_get("current_spend").ok(),
                budget_period: r.try_get("budget_period").ok(),
                budget_reset_at: r.try_get("budget_reset_at").ok(),
                organization_id: r.try_get("organization_id").ok(),
                team_id: r.try_get("team_id").ok(),
                scope: r.try_get("scope").ok(),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_hash(&self, key_hash: &str) -> Result<Option<ApiKey>> {
        let row = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys WHERE key_hash = $1",
        )
        .bind(key_hash)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(ApiKey {
                id: r.get("id"),
                user_id: r.get("user_id"),
                key_hash: r.get("key_hash"),
                key_name: r.get("key_name"),
                permissions: r.get("permissions"),
                rate_limit_rpm: r.get("rate_limit_rpm"),
                rate_limit_tpm: r.get("rate_limit_tpm"),
                is_active: r.get("is_active"),
                expires_at: r.get("expires_at"),
                created_at: r.get("created_at"),
                last_used_at: r.get("last_used_at"),
                allowed_models: r.try_get("allowed_models").ok(),
                budget_limit: r.try_get("budget_limit").ok(),
                current_spend: r.try_get("current_spend").ok(),
                budget_period: r.try_get("budget_period").ok(),
                budget_reset_at: r.try_get("budget_reset_at").ok(),
                organization_id: r.try_get("organization_id").ok(),
                team_id: r.try_get("team_id").ok(),
                scope: r.try_get("scope").ok(),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_user_id(&self, user_id: Uuid) -> Result<Vec<ApiKey>> {
        let rows = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys WHERE user_id = $1 ORDER BY created_at DESC",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(ApiKey {
                    id: r.get("id"),
                    user_id: r.get("user_id"),
                    key_hash: r.get("key_hash"),
                    key_name: r.get("key_name"),
                    permissions: r.get("permissions"),
                    rate_limit_rpm: r.get("rate_limit_rpm"),
                    rate_limit_tpm: r.get("rate_limit_tpm"),
                    is_active: r.get("is_active"),
                    expires_at: r.get("expires_at"),
                    created_at: r.get("created_at"),
                    last_used_at: r.get("last_used_at"),
                    allowed_models: r.try_get("allowed_models").ok(),
                    budget_limit: r.try_get("budget_limit").ok(),
                    current_spend: r.try_get("current_spend").ok(),
                    budget_period: r.try_get("budget_period").ok(),
                    budget_reset_at: r.try_get("budget_reset_at").ok(),
                    organization_id: r.try_get("organization_id").ok(),
                    team_id: r.try_get("team_id").ok(),
                    scope: r.try_get("scope").ok(),
                })
            })
            .collect()
    }

    async fn update(&self, id: Uuid, is_active: bool) -> Result<ApiKey> {
        sqlx::query("UPDATE api_keys SET is_active = $1 WHERE id = $2")
            .bind(is_active)
            .bind(id)
            .execute(&self.pool)
            .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("API key not found after update"))
    }

    async fn update_last_used(&self, id: Uuid) -> Result<()> {
        let now = Utc::now();
        sqlx::query("UPDATE api_keys SET last_used_at = $1 WHERE id = $2")
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM api_keys WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<ApiKey>> {
        let rows = sqlx::query(
            "SELECT id, user_id, key_hash, key_name, permissions, rate_limit_rpm, rate_limit_tpm, is_active, expires_at, created_at, last_used_at, allowed_models, budget_limit, current_spend, budget_period, budget_reset_at, organization_id, team_id, scope
             FROM api_keys ORDER BY created_at DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(ApiKey {
                    id: r.get("id"),
                    user_id: r.get("user_id"),
                    key_hash: r.get("key_hash"),
                    key_name: r.get("key_name"),
                    permissions: r.get("permissions"),
                    rate_limit_rpm: r.get("rate_limit_rpm"),
                    rate_limit_tpm: r.get("rate_limit_tpm"),
                    is_active: r.get("is_active"),
                    expires_at: r.get("expires_at"),
                    created_at: r.get("created_at"),
                    last_used_at: r.get("last_used_at"),
                    allowed_models: r.try_get("allowed_models").ok(),
                    budget_limit: r.try_get("budget_limit").ok(),
                    current_spend: r.try_get("current_spend").ok(),
                    budget_period: r.try_get("budget_period").ok(),
                    budget_reset_at: r.try_get("budget_reset_at").ok(),
                    organization_id: r.try_get("organization_id").ok(),
                    team_id: r.try_get("team_id").ok(),
                    scope: r.try_get("scope").ok(),
                })
            })
            .collect()
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM api_keys")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }
}
