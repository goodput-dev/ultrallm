//! Database migrations runner
//!
//! Simple migration system that reads and executes SQL files without
//! requiring compile-time DATABASE_URL verification.

use anyhow::{Context, Result};
use sqlx::{Pool, Postgres, Sqlite};

/// SQLite migration files embedded at compile time.
///
/// New deployments initialize from a single baseline migration.
const SQLITE_MIGRATIONS: &[(&str, &str)] = &[
    (
        "001_baseline",
        include_str!("../../../migrations/sqlite/001_baseline.sql"),
    ),
    (
        "002_audit_lineage",
        include_str!("../../../migrations/sqlite/002_audit_lineage.sql"),
    ),
    (
        "003_governance",
        include_str!("../../../migrations/sqlite/003_governance.sql"),
    ),
];

/// PostgreSQL migration files embedded at compile time.
///
/// New deployments initialize from a single baseline migration.
const POSTGRES_MIGRATIONS: &[(&str, &str)] = &[
    (
        "001_baseline",
        include_str!("../../../migrations/postgres/001_baseline.sql"),
    ),
    (
        "002_audit_lineage",
        include_str!("../../../migrations/postgres/002_audit_lineage.sql"),
    ),
    (
        "003_governance",
        include_str!("../../../migrations/postgres/003_governance.sql"),
    ),
];

/// Run SQLite migrations
pub async fn run_sqlite_migrations(pool: &Pool<Sqlite>) -> Result<()> {
    tracing::info!("Running SQLite migrations...");

    // Create migrations tracking table if it doesn't exist
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _migrations (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT UNIQUE NOT NULL,
            applied_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP
        )",
    )
    .execute(pool)
    .await
    .context("Failed to create migrations table")?;

    // Run each migration
    for (name, sql) in SQLITE_MIGRATIONS {
        // Check if migration already applied
        let result: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM _migrations WHERE name = ?")
            .bind(name)
            .fetch_optional(pool)
            .await?;

        if result.is_some() {
            tracing::debug!("Migration {} already applied, skipping", name);
            continue;
        }

        tracing::info!("Applying migration: {}", name);

        // Execute migration SQL
        sqlx::query(*sql)
            .execute(pool)
            .await
            .with_context(|| format!("Failed to execute migration {}", name))?;

        // Record migration
        sqlx::query("INSERT INTO _migrations (name) VALUES (?)")
            .bind(name)
            .execute(pool)
            .await
            .with_context(|| format!("Failed to record migration {}", name))?;

        tracing::info!("Migration {} applied successfully", name);
    }

    tracing::info!("All SQLite migrations completed");
    Ok(())
}

/// Run PostgreSQL migrations
pub async fn run_postgres_migrations(pool: &Pool<Postgres>) -> Result<()> {
    tracing::info!("Running PostgreSQL migrations...");

    // Create migrations tracking table if it doesn't exist
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _migrations (
            id SERIAL PRIMARY KEY,
            name VARCHAR(255) UNIQUE NOT NULL,
            applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )",
    )
    .execute(pool)
    .await
    .context("Failed to create migrations table")?;

    // Run each migration
    for (name, sql) in POSTGRES_MIGRATIONS {
        // Check if migration already applied
        let result: Option<(i32,)> = sqlx::query_as("SELECT 1 FROM _migrations WHERE name = $1")
            .bind(name)
            .fetch_optional(pool)
            .await?;

        if result.is_some() {
            tracing::debug!("Migration {} already applied, skipping", name);
            continue;
        }

        tracing::info!("Applying migration: {}", name);

        // Execute migration SQL. A migration file holds many statements, which PostgreSQL
        // refuses in a prepared statement, so it is sent as a simple query.
        sqlx::raw_sql(*sql)
            .execute(pool)
            .await
            .with_context(|| format!("Failed to execute migration {}", name))?;

        // Record migration
        sqlx::query("INSERT INTO _migrations (name) VALUES ($1)")
            .bind(name)
            .execute(pool)
            .await
            .with_context(|| format!("Failed to record migration {}", name))?;

        tracing::info!("Migration {} applied successfully", name);
    }

    tracing::info!("All PostgreSQL migrations completed");
    Ok(())
}
