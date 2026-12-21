//! Database abstraction layer
//!
//! Provides a unified interface for SQLite and PostgreSQL databases
//! with support for migrations, connection pooling, and repository patterns.

pub mod connection;
pub mod migrations;
pub mod models;
pub mod repositories;

use anyhow::Result;
use async_trait::async_trait;
use std::fmt::Debug;
use std::sync::Arc;

use crate::proxy::config::PoolConfig;
use crate::proxy::feedback::FeedbackRepository;
pub use connection::{PostgresConnection, SqliteConnection};
pub use models::*;
pub use repositories::*;

/// Database adapter trait for supporting multiple database backends
#[async_trait]
pub trait DatabaseAdapter: Send + Sync + Debug {
    /// Initialize database and run migrations
    async fn initialize(&self) -> Result<()>;

    /// Get user repository
    fn users(&self) -> Box<dyn UserRepository>;

    /// Get API key repository
    fn api_keys(&self) -> Box<dyn ApiKeyRepository>;

    /// Get request log repository
    fn request_logs(&self) -> Box<dyn RequestLogRepository>;

    /// Get tamper-evident audit-lineage repository
    fn audit_lineage(&self) -> Box<dyn AuditLineageRepository>;

    /// Get metrics repository
    fn metrics(&self) -> Box<dyn MetricsRepository>;

    /// Get budget repository
    fn budgets(&self) -> Box<dyn BudgetRepository>;

    /// Get spend record repository
    fn spend_records(&self) -> Box<dyn SpendRecordRepository>;

    /// Get organization repository
    fn organizations(&self) -> Box<dyn OrganizationRepository>;

    /// Get team repository
    fn teams(&self) -> Box<dyn TeamRepository>;

    /// Budgets, spend and rate limits of keys, teams, organisations and users
    fn governance(&self) -> Box<dyn GovernanceRepository>;

    /// Get batch file repository
    fn batch_files(&self) -> Box<dyn BatchFileRepository>;

    /// Get batch job repository
    fn batch_jobs(&self) -> Box<dyn BatchJobRepository>;

    /// Get batch request item repository
    fn batch_request_items(&self) -> Box<dyn BatchRequestItemRepository>;

    /// Get feedback repository
    fn feedback_repository(&self) -> Arc<dyn FeedbackRepository>;

    /// Close database connection
    async fn close(&self) -> Result<()>;
}

/// One-time startup cleanup for `turn_off_message_logging`.
///
/// When the setting is on, clears `request_body` and `response_body` on request logs
/// written before every endpoint honoured it, then records a marker so later starts skip
/// the step. When the setting is off nothing is changed and no marker is recorded.
/// Returns the number of rows cleared, or `None` when the step did not run.
pub async fn purge_message_content_on_startup(
    database: &dyn DatabaseAdapter,
    turn_off_message_logging: bool,
) -> Result<Option<u64>> {
    if !turn_off_message_logging {
        return Ok(None);
    }
    database.request_logs().purge_message_content_once().await
}

/// Database adapter factory
pub struct DatabaseAdapterFactory;

impl DatabaseAdapterFactory {
    /// Create database adapter from configuration with optional pool settings
    pub async fn create(
        database_url: &str,
        pool_config: Option<&PoolConfig>,
    ) -> Result<Box<dyn DatabaseAdapter>> {
        if database_url.starts_with("sqlite:") {
            let connection = SqliteConnection::new(database_url, pool_config).await?;
            Ok(Box::new(connection))
        } else if database_url.starts_with("postgres:") || database_url.starts_with("postgresql:") {
            let connection = PostgresConnection::new(database_url, pool_config).await?;
            Ok(Box::new(connection))
        } else {
            Err(anyhow::anyhow!(
                "Unsupported database URL: {}",
                database_url
            ))
        }
    }
}
