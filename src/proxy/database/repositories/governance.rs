//! Budgets, spend and rate limits for keys, teams, organisations and users
//! (LiteLLM's `max_budget`, `budget_duration`, `tpm_limit`, `rpm_limit`,
//! `max_parallel_requests`, `models`, `model_rpm_limit`, `model_tpm_limit`).
//!
//! SQL is built only from fixed fragments (table and column names chosen by `EntityKind`);
//! every value is bound, hence the `AssertSqlSafe` wrappers.
//!
//! One implementation serves both backends: queries are written with `?` placeholders
//! and `?id` for UUID columns, and rewritten to `$n` / `$n::uuid` for PostgreSQL.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Pool, Postgres, Row, Sqlite};
use std::collections::HashMap;
use uuid::Uuid;

/// Which table a set of limits belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Key,
    Team,
    Organization,
    User,
}

impl EntityKind {
    fn table(self) -> &'static str {
        match self {
            Self::Key => "api_keys",
            Self::Team => "teams",
            Self::Organization => "organizations",
            Self::User => "users",
        }
    }

    fn budget_column(self) -> &'static str {
        match self {
            Self::Key => "budget_limit",
            _ => "max_budget",
        }
    }

    fn spend_column(self) -> &'static str {
        match self {
            Self::Key => "current_spend",
            _ => "spend",
        }
    }

    fn tpm_column(self) -> &'static str {
        match self {
            Self::Key => "rate_limit_tpm",
            _ => "tpm_limit",
        }
    }

    fn rpm_column(self) -> &'static str {
        match self {
            Self::Key => "rate_limit_rpm",
            _ => "rpm_limit",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Key => "key",
            Self::Team => "team",
            Self::Organization => "organization",
            Self::User => "user",
        }
    }
}

/// Budget, spend and limits of one entity.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityLimits {
    pub max_budget: Option<f64>,
    pub spend: f64,
    pub budget_duration: Option<String>,
    pub budget_reset_at: Option<DateTime<Utc>>,
    pub tpm_limit: Option<i64>,
    pub rpm_limit: Option<i64>,
    pub max_parallel_requests: Option<i64>,
    /// Allowed model groups (empty = all).
    pub models: Vec<String>,
    pub model_rpm_limit: HashMap<String, i64>,
    pub model_tpm_limit: HashMap<String, i64>,
    pub blocked: bool,
    /// For keys: the key's team, organisation and user.
    pub team_id: Option<Uuid>,
    pub organization_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
}

/// Fields to change; `None` leaves a field as it is, `Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub struct LimitsUpdate {
    pub max_budget: Option<Option<f64>>,
    pub budget_duration: Option<Option<String>>,
    pub budget_reset_at: Option<Option<DateTime<Utc>>>,
    pub tpm_limit: Option<Option<i64>>,
    pub rpm_limit: Option<Option<i64>>,
    pub max_parallel_requests: Option<Option<i64>>,
    pub models: Option<Vec<String>>,
    pub model_rpm_limit: Option<HashMap<String, i64>>,
    pub model_tpm_limit: Option<HashMap<String, i64>>,
    pub blocked: Option<bool>,
    pub spend: Option<f64>,
    /// Display name: `key_alias` for keys, `name` for teams and organisations.
    pub alias: Option<String>,
    /// JSON metadata.
    pub metadata: Option<serde_json::Value>,
    /// LiteLLM `user_role` (users only).
    pub user_role: Option<String>,
}

#[async_trait]
pub trait GovernanceRepository: Send + Sync {
    async fn get_limits(&self, kind: EntityKind, id: Uuid) -> Result<Option<EntityLimits>>;
    async fn update_limits(&self, kind: EntityKind, id: Uuid, update: LimitsUpdate) -> Result<()>;
    /// Add a request's cost to the key, its team, its organisation and its user.
    async fn add_spend(
        &self,
        api_key_id: Option<Uuid>,
        user_id: Option<Uuid>,
        cost: f64,
    ) -> Result<()>;
    /// Spend per entity of a kind, highest first.
    async fn spend_by(&self, kind: EntityKind, limit: i64) -> Result<Vec<(Uuid, String, f64)>>;
    /// Total cost of all logged requests.
    async fn total_spend(&self) -> Result<f64>;
    /// Put a key under a team and/or organisation (`None` leaves that link unchanged).
    async fn assign_key(
        &self,
        key_id: Uuid,
        team_id: Option<Uuid>,
        organization_id: Option<Uuid>,
    ) -> Result<()>;
}

enum Backend {
    Sqlite(Pool<Sqlite>),
    Postgres(Pool<Postgres>),
}

pub struct SqlGovernanceRepository {
    backend: Backend,
}

impl SqlGovernanceRepository {
    pub fn sqlite(pool: Pool<Sqlite>) -> Self {
        Self {
            backend: Backend::Sqlite(pool),
        }
    }

    pub fn postgres(pool: Pool<Postgres>) -> Self {
        Self {
            backend: Backend::Postgres(pool),
        }
    }

    /// Rewrite `?` / `?id` placeholders for the backend.
    fn sql(&self, template: &str) -> String {
        match self.backend {
            Backend::Sqlite(_) => template.replace("?id", "?"),
            Backend::Postgres(_) => {
                let mut out = String::with_capacity(template.len() + 16);
                let mut n = 0;
                let mut rest = template;
                while let Some(pos) = rest.find('?') {
                    out.push_str(&rest[..pos]);
                    n += 1;
                    if rest[pos + 1..].starts_with("id") {
                        out.push_str(&format!("${n}::uuid"));
                        rest = &rest[pos + 3..];
                    } else {
                        out.push_str(&format!("${n}"));
                        rest = &rest[pos + 1..];
                    }
                }
                out.push_str(rest);
                out
            }
        }
    }

    async fn execute(&self, template: &str, args: Vec<Arg>) -> Result<u64> {
        let sql = self.sql(template);
        Ok(match &self.backend {
            Backend::Sqlite(pool) => {
                let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
                for a in args {
                    q = match a {
                        Arg::Text(v) => q.bind(v),
                        Arg::Float(v) => q.bind(v),
                        Arg::Int(v) => q.bind(v),
                        Arg::Bool(v) => q.bind(v),
                        Arg::Time(v) => q.bind(v),
                    };
                }
                q.execute(pool).await?.rows_affected()
            }
            Backend::Postgres(pool) => {
                let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
                for a in args {
                    q = match a {
                        Arg::Text(v) => q.bind(v),
                        Arg::Float(v) => q.bind(v),
                        Arg::Int(v) => q.bind(v),
                        Arg::Bool(v) => q.bind(v),
                        Arg::Time(v) => q.bind(v),
                    };
                }
                q.execute(pool).await?.rows_affected()
            }
        })
    }
}

enum Arg {
    Text(Option<String>),
    Float(Option<f64>),
    Int(Option<i64>),
    Bool(Option<bool>),
    Time(Option<DateTime<Utc>>),
}

fn json_list(s: Option<String>) -> Vec<String> {
    s.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn json_map(s: Option<String>) -> HashMap<String, i64> {
    s.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn parse_uuid(s: Option<String>) -> Option<Uuid> {
    s.and_then(|s| Uuid::parse_str(&s).ok())
}

/// The columns read for each kind, as text-compatible expressions.
fn select_sql(kind: EntityKind) -> String {
    let (parallel, models, model_rpm, model_tpm, blocked, team, org, user, duration) = match kind {
        EntityKind::Key => (
            "max_parallel_requests",
            "allowed_models",
            "model_rpm_limit",
            "model_tpm_limit",
            "blocked",
            "CAST(team_id AS TEXT)",
            "CAST(organization_id AS TEXT)",
            "CAST(user_id AS TEXT)",
            "budget_duration",
        ),
        EntityKind::Team => (
            "max_parallel_requests",
            "models",
            "model_rpm_limit",
            "model_tpm_limit",
            "blocked",
            "NULL",
            "CAST(organization_id AS TEXT)",
            "NULL",
            "budget_duration",
        ),
        EntityKind::Organization => (
            "NULL",
            "models",
            "NULL",
            "NULL",
            "CAST(NULL AS BOOLEAN)",
            "NULL",
            "NULL",
            "NULL",
            "budget_duration",
        ),
        EntityKind::User => (
            "NULL",
            "NULL",
            "NULL",
            "NULL",
            "CAST(NULL AS BOOLEAN)",
            "NULL",
            "NULL",
            "NULL",
            "budget_duration",
        ),
    };
    format!(
        "SELECT {budget} AS max_budget, COALESCE({spend}, 0.0) AS spend, {duration} AS budget_duration, \
         budget_reset_at, CAST({tpm} AS BIGINT) AS tpm_limit, CAST({rpm} AS BIGINT) AS rpm_limit, \
         CAST({parallel} AS BIGINT) AS max_parallel_requests, CAST({models} AS TEXT) AS models, \
         CAST({model_rpm} AS TEXT) AS model_rpm_limit, CAST({model_tpm} AS TEXT) AS model_tpm_limit, \
         {blocked} AS blocked, {team} AS team_id, {org} AS organization_id, {user} AS user_id \
         FROM {table} WHERE id = ?id",
        budget = kind.budget_column(),
        spend = kind.spend_column(),
        tpm = kind.tpm_column(),
        rpm = kind.rpm_column(),
        table = kind.table(),
    )
}

macro_rules! read_limits {
    ($row:expr) => {{
        let row = $row;
        EntityLimits {
            max_budget: row.try_get::<Option<f64>, _>("max_budget")?,
            spend: row.try_get::<Option<f64>, _>("spend")?.unwrap_or(0.0),
            budget_duration: row.try_get::<Option<String>, _>("budget_duration")?,
            budget_reset_at: row.try_get::<Option<DateTime<Utc>>, _>("budget_reset_at")?,
            tpm_limit: row.try_get::<Option<i64>, _>("tpm_limit")?,
            rpm_limit: row.try_get::<Option<i64>, _>("rpm_limit")?,
            max_parallel_requests: row.try_get::<Option<i64>, _>("max_parallel_requests")?,
            models: json_list(row.try_get::<Option<String>, _>("models")?),
            model_rpm_limit: json_map(row.try_get::<Option<String>, _>("model_rpm_limit")?),
            model_tpm_limit: json_map(row.try_get::<Option<String>, _>("model_tpm_limit")?),
            blocked: row.try_get::<Option<bool>, _>("blocked")?.unwrap_or(false),
            team_id: parse_uuid(row.try_get::<Option<String>, _>("team_id")?),
            organization_id: parse_uuid(row.try_get::<Option<String>, _>("organization_id")?),
            user_id: parse_uuid(row.try_get::<Option<String>, _>("user_id")?),
        }
    }};
}

#[async_trait]
impl GovernanceRepository for SqlGovernanceRepository {
    async fn get_limits(&self, kind: EntityKind, id: Uuid) -> Result<Option<EntityLimits>> {
        let sql = self.sql(&select_sql(kind));
        Ok(match &self.backend {
            Backend::Sqlite(pool) => {
                match sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                    .bind(id.to_string())
                    .fetch_optional(pool)
                    .await?
                {
                    Some(row) => Some(read_limits!(row)),
                    None => None,
                }
            }
            Backend::Postgres(pool) => {
                match sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                    .bind(id.to_string())
                    .fetch_optional(pool)
                    .await?
                {
                    Some(row) => Some(read_limits!(row)),
                    None => None,
                }
            }
        })
    }

    async fn update_limits(&self, kind: EntityKind, id: Uuid, u: LimitsUpdate) -> Result<()> {
        let mut sets: Vec<String> = Vec::new();
        let mut args: Vec<Arg> = Vec::new();
        let mut push = |col: &str, arg: Arg| {
            sets.push(format!("{col} = ?"));
            args.push(arg);
        };
        if let Some(v) = u.max_budget {
            push(kind.budget_column(), Arg::Float(v));
        }
        if let Some(v) = u.spend {
            push(kind.spend_column(), Arg::Float(Some(v)));
        }
        if let Some(v) = u.budget_duration {
            push("budget_duration", Arg::Text(v));
        }
        if let Some(v) = u.budget_reset_at {
            push("budget_reset_at", Arg::Time(v));
        }
        if let Some(v) = u.tpm_limit {
            push(kind.tpm_column(), Arg::Int(v));
        }
        if let Some(v) = u.rpm_limit {
            push(kind.rpm_column(), Arg::Int(v));
        }
        if matches!(kind, EntityKind::Key | EntityKind::Team) {
            if let Some(v) = u.max_parallel_requests {
                push("max_parallel_requests", Arg::Int(v));
            }
            if let Some(v) = u.model_rpm_limit {
                push(
                    "model_rpm_limit",
                    Arg::Text(
                        (!v.is_empty()).then(|| serde_json::to_string(&v).unwrap_or_default()),
                    ),
                );
            }
            if let Some(v) = u.model_tpm_limit {
                push(
                    "model_tpm_limit",
                    Arg::Text(
                        (!v.is_empty()).then(|| serde_json::to_string(&v).unwrap_or_default()),
                    ),
                );
            }
            if let Some(v) = u.blocked {
                push("blocked", Arg::Bool(Some(v)));
            }
        }
        if let Some(v) = u.models {
            let col = if kind == EntityKind::Key {
                "allowed_models"
            } else {
                "models"
            };
            if kind != EntityKind::User {
                push(
                    col,
                    Arg::Text(
                        (!v.is_empty()).then(|| serde_json::to_string(&v).unwrap_or_default()),
                    ),
                );
            }
        }
        if let Some(alias) = u.alias {
            match kind {
                EntityKind::Key => push("key_alias", Arg::Text(Some(alias))),
                EntityKind::Team | EntityKind::Organization => push("name", Arg::Text(Some(alias))),
                EntityKind::User => {}
            }
        }
        if let Some(metadata) = u.metadata {
            push("metadata", Arg::Text(Some(metadata.to_string())));
        }
        if let Some(role) = u.user_role {
            if kind == EntityKind::User {
                push("user_role", Arg::Text(Some(role)));
            }
        }
        if sets.is_empty() {
            return Ok(());
        }
        args.push(Arg::Text(Some(id.to_string())));
        let sql = format!(
            "UPDATE {} SET {} WHERE id = ?id",
            kind.table(),
            sets.join(", ")
        );
        self.execute(&sql, args).await?;
        Ok(())
    }

    async fn add_spend(
        &self,
        api_key_id: Option<Uuid>,
        user_id: Option<Uuid>,
        cost: f64,
    ) -> Result<()> {
        if cost.is_nan() || cost <= 0.0 {
            return Ok(());
        }
        let mut user = user_id;
        if let Some(key_id) = api_key_id {
            let key = Arg::Text(Some(key_id.to_string()));
            self.execute(
                "UPDATE api_keys SET current_spend = COALESCE(current_spend, 0.0) + ? WHERE id = ?id",
                vec![Arg::Float(Some(cost)), key],
            )
            .await?;
            if let Some(limits) = self.get_limits(EntityKind::Key, key_id).await? {
                user = user.or(limits.user_id);
                let mut org = limits.organization_id;
                if let Some(team) = limits.team_id {
                    self.execute(
                        "UPDATE teams SET spend = spend + ? WHERE id = ?id",
                        vec![Arg::Float(Some(cost)), Arg::Text(Some(team.to_string()))],
                    )
                    .await?;
                    if org.is_none() {
                        org = self
                            .get_limits(EntityKind::Team, team)
                            .await?
                            .and_then(|t| t.organization_id);
                    }
                }
                if let Some(org) = org {
                    self.execute(
                        "UPDATE organizations SET spend = spend + ? WHERE id = ?id",
                        vec![Arg::Float(Some(cost)), Arg::Text(Some(org.to_string()))],
                    )
                    .await?;
                }
            }
        }
        if let Some(user) = user {
            self.execute(
                "UPDATE users SET spend = spend + ? WHERE id = ?id",
                vec![Arg::Float(Some(cost)), Arg::Text(Some(user.to_string()))],
            )
            .await?;
        }
        Ok(())
    }

    async fn spend_by(&self, kind: EntityKind, limit: i64) -> Result<Vec<(Uuid, String, f64)>> {
        let name = match kind {
            EntityKind::Key => "COALESCE(key_alias, key_name)",
            EntityKind::Team | EntityKind::Organization => "name",
            EntityKind::User => "email",
        };
        let sql = self.sql(&format!(
            "SELECT CAST(id AS TEXT) AS id, {name} AS name, COALESCE({spend}, 0.0) AS spend \
             FROM {table} ORDER BY COALESCE({spend}, 0.0) DESC LIMIT ?",
            spend = kind.spend_column(),
            table = kind.table(),
        ));
        let rows: Vec<(String, Option<String>, f64)> = match &self.backend {
            Backend::Sqlite(pool) => {
                sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
                    .bind(limit)
                    .fetch_all(pool)
                    .await?
            }
            Backend::Postgres(pool) => {
                sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
                    .bind(limit)
                    .fetch_all(pool)
                    .await?
            }
        };
        Ok(rows
            .into_iter()
            .filter_map(|(id, name, spend)| {
                Some((Uuid::parse_str(&id).ok()?, name.unwrap_or_default(), spend))
            })
            .collect())
    }

    async fn total_spend(&self) -> Result<f64> {
        let sql = "SELECT CAST(COALESCE(SUM(cost), 0.0) AS DOUBLE PRECISION) FROM request_logs";
        let sql = match self.backend {
            Backend::Sqlite(_) => sql.replace("DOUBLE PRECISION", "REAL"),
            Backend::Postgres(_) => sql.to_string(),
        };
        let (total,): (f64,) = match &self.backend {
            Backend::Sqlite(pool) => {
                sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
                    .fetch_one(pool)
                    .await?
            }
            Backend::Postgres(pool) => {
                sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
                    .fetch_one(pool)
                    .await?
            }
        };
        Ok(total)
    }

    async fn assign_key(
        &self,
        key_id: Uuid,
        team_id: Option<Uuid>,
        organization_id: Option<Uuid>,
    ) -> Result<()> {
        if let Some(team) = team_id {
            self.execute(
                "UPDATE api_keys SET team_id = ?id WHERE id = ?id",
                vec![
                    Arg::Text(Some(team.to_string())),
                    Arg::Text(Some(key_id.to_string())),
                ],
            )
            .await?;
        }
        if let Some(org) = organization_id {
            self.execute(
                "UPDATE api_keys SET organization_id = ?id WHERE id = ?id",
                vec![
                    Arg::Text(Some(org.to_string())),
                    Arg::Text(Some(key_id.to_string())),
                ],
            )
            .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn postgres_placeholders() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/none")
            .unwrap();
        let repo = SqlGovernanceRepository::postgres(pool);
        assert_eq!(
            repo.sql("UPDATE t SET a = ?, b = ? WHERE id = ?id"),
            "UPDATE t SET a = $1, b = $2 WHERE id = $3::uuid"
        );
    }
}
