//! Tamper-evident audit-lineage repository implementations.
//!
//! Append-only: there is intentionally no update/delete. Reads return the stored
//! canonical `event_json` parsed back into an [`AuditEvent`], so chain verification
//! hashes exactly what was signed.

use anyhow::Result;
use async_trait::async_trait;
use sqlx::{Pool, Postgres, Row, Sqlite};

use super::AuditLineageRepository;
use crate::proxy::audit::{AuditChainTip, AuditEvent, AuditRecord};

const INSERT_COLS: &str = "seq, request_id, prev_hash, payload_hash, signature, signing_key_id, \
     event_json, user_id, api_key_id, organization_id, team_id, model, provider, endpoint, \
     status_code, input_tokens, output_tokens, cost, created_at";

const SELECT_COLS: &str = "seq, prev_hash, payload_hash, signature, signing_key_id, event_json";

/// Build an [`AuditRecord`] from the common selected columns. Generic over the value
/// getters so both the SQLite and Postgres row types can reuse it.
fn build_record(
    seq: i64,
    prev_hash: String,
    payload_hash: String,
    signature: String,
    signing_key_id: String,
    event_json: &str,
) -> Result<AuditRecord> {
    let event: AuditEvent = serde_json::from_str(event_json)?;
    Ok(AuditRecord {
        seq,
        prev_hash,
        payload_hash,
        signature,
        signing_key_id,
        event,
    })
}

/// SQLite audit-lineage repository.
pub struct SqliteAuditLineageRepository {
    pool: Pool<Sqlite>,
}

impl SqliteAuditLineageRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AuditLineageRepository for SqliteAuditLineageRepository {
    async fn append(&self, record: &AuditRecord, event_json: &str) -> Result<()> {
        let e = &record.event;
        // AssertSqlSafe: only the compile-time column-list consts are interpolated; all values are bound.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO audit_lineage ({INSERT_COLS}) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )))
        .bind(record.seq)
        .bind(&e.request_id)
        .bind(&record.prev_hash)
        .bind(&record.payload_hash)
        .bind(&record.signature)
        .bind(&record.signing_key_id)
        .bind(event_json)
        .bind(&e.user_id)
        .bind(&e.api_key_id)
        .bind(&e.organization_id)
        .bind(&e.team_id)
        .bind(&e.model)
        .bind(&e.provider)
        .bind(&e.endpoint)
        .bind(e.status_code as i64)
        .bind(e.input_tokens)
        .bind(e.output_tokens)
        .bind(e.cost)
        .bind(e.occurred_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn tip(&self) -> Result<Option<AuditChainTip>> {
        let row =
            sqlx::query("SELECT seq, payload_hash FROM audit_lineage ORDER BY seq DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|r| AuditChainTip {
            seq: r.get("seq"),
            payload_hash: r.get("payload_hash"),
        }))
    }

    async fn list_ordered(&self, offset: i64, limit: i64) -> Result<Vec<AuditRecord>> {
        // AssertSqlSafe: only the compile-time column-list consts are interpolated; all values are bound.
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {SELECT_COLS} FROM audit_lineage ORDER BY seq ASC LIMIT ? OFFSET ?"
        )))
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                let json: String = r.get("event_json");
                build_record(
                    r.get("seq"),
                    r.get("prev_hash"),
                    r.get("payload_hash"),
                    r.get("signature"),
                    r.get("signing_key_id"),
                    &json,
                )
            })
            .collect()
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM audit_lineage")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }
}

/// PostgreSQL audit-lineage repository.
pub struct PostgresAuditLineageRepository {
    pool: Pool<Postgres>,
}

impl PostgresAuditLineageRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AuditLineageRepository for PostgresAuditLineageRepository {
    async fn append(&self, record: &AuditRecord, event_json: &str) -> Result<()> {
        let e = &record.event;
        // AssertSqlSafe: only the compile-time column-list consts are interpolated; all values are bound.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO audit_lineage ({INSERT_COLS}) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)"
        )))
        .bind(record.seq)
        .bind(&e.request_id)
        .bind(&record.prev_hash)
        .bind(&record.payload_hash)
        .bind(&record.signature)
        .bind(&record.signing_key_id)
        .bind(event_json)
        .bind(&e.user_id)
        .bind(&e.api_key_id)
        .bind(&e.organization_id)
        .bind(&e.team_id)
        .bind(&e.model)
        .bind(&e.provider)
        .bind(&e.endpoint)
        .bind(e.status_code as i32)
        .bind(e.input_tokens.map(|v| v as i32))
        .bind(e.output_tokens.map(|v| v as i32))
        .bind(e.cost)
        .bind(e.occurred_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn tip(&self) -> Result<Option<AuditChainTip>> {
        let row =
            sqlx::query("SELECT seq, payload_hash FROM audit_lineage ORDER BY seq DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|r| AuditChainTip {
            seq: r.get("seq"),
            payload_hash: r.get("payload_hash"),
        }))
    }

    async fn list_ordered(&self, offset: i64, limit: i64) -> Result<Vec<AuditRecord>> {
        // AssertSqlSafe: only the compile-time column-list consts are interpolated; all values are bound.
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {SELECT_COLS} FROM audit_lineage ORDER BY seq ASC LIMIT $1 OFFSET $2"
        )))
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|r| {
                let json: String = r.get("event_json");
                build_record(
                    r.get("seq"),
                    r.get("prev_hash"),
                    r.get("payload_hash"),
                    r.get("signature"),
                    r.get("signing_key_id"),
                    &json,
                )
            })
            .collect()
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM audit_lineage")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }
}
