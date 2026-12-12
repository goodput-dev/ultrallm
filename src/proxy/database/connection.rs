//! Database connection implementations

use anyhow::Result;
use async_trait::async_trait;
use sqlx::postgres::PgPoolOptions;
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{migrate::MigrateDatabase, Pool, Postgres, Sqlite};
use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;

use super::repositories::batch::{
    PostgresBatchFileRepository, PostgresBatchJobRepository, PostgresBatchRequestItemRepository,
    SqliteBatchFileRepository, SqliteBatchJobRepository, SqliteBatchRequestItemRepository,
};
use super::repositories::budget::{
    PostgresBudgetRepository, PostgresSpendRecordRepository, SqliteBudgetRepository,
    SqliteSpendRecordRepository,
};
use super::repositories::governance::{GovernanceRepository, SqlGovernanceRepository};
use super::repositories::organization::{
    PostgresOrganizationRepository, SqliteOrganizationRepository,
};
use super::repositories::team::{PostgresTeamRepository, SqliteTeamRepository};
use super::repositories::{
    PostgresApiKeyRepository, PostgresAuditLineageRepository, PostgresMetricsRepository,
    PostgresRequestLogRepository, PostgresUserRepository,
};
use super::repositories::{
    SqliteApiKeyRepository, SqliteAuditLineageRepository, SqliteMetricsRepository,
    SqliteRequestLogRepository, SqliteUserRepository,
};
use super::{
    ApiKeyRepository, AuditLineageRepository, BatchFileRepository, BatchJobRepository,
    BatchRequestItemRepository, BudgetRepository, DatabaseAdapter, MetricsRepository,
    OrganizationRepository, RequestLogRepository, SpendRecordRepository, TeamRepository,
    UserRepository,
};
use crate::proxy::config::PoolConfig;
use crate::proxy::feedback::{
    FeedbackRepository, PostgresFeedbackRepository, SqliteFeedbackRepository,
};

/// SQLite database connection
#[derive(Debug)]
pub struct SqliteConnection {
    pool: Pool<Sqlite>,
}

impl SqliteConnection {
    /// Create new SQLite connection with optional pool configuration
    pub async fn new(database_url: &str, pool_config: Option<&PoolConfig>) -> Result<Self> {
        // Create database if it doesn't exist
        if !Sqlite::database_exists(database_url).await.unwrap_or(false) {
            Sqlite::create_database(database_url).await?;
        }

        let mut pool_options = SqlitePoolOptions::new();

        // Apply pool configuration if provided
        if let Some(config) = pool_config {
            if let Some(max) = config.max_connections {
                pool_options = pool_options.max_connections(max);
            }
            if let Some(min) = config.min_connections {
                pool_options = pool_options.min_connections(min);
            }
            if let Some(timeout) = config.connect_timeout {
                pool_options = pool_options.acquire_timeout(Duration::from_secs(timeout));
            }
            if let Some(idle) = config.idle_timeout {
                pool_options = pool_options.idle_timeout(Duration::from_secs(idle));
            }
        }

        let pool = pool_options.connect(database_url).await?;

        Ok(Self { pool })
    }
}

#[async_trait]
impl DatabaseAdapter for SqliteConnection {
    async fn initialize(&self) -> Result<()> {
        // Run SQLite migrations
        super::migrations::run_sqlite_migrations(&self.pool).await?;
        Ok(())
    }

    fn users(&self) -> Box<dyn UserRepository> {
        Box::new(SqliteUserRepository::new(self.pool.clone()))
    }

    fn api_keys(&self) -> Box<dyn ApiKeyRepository> {
        Box::new(SqliteApiKeyRepository::new(self.pool.clone()))
    }

    fn request_logs(&self) -> Box<dyn RequestLogRepository> {
        Box::new(SqliteRequestLogRepository::new(self.pool.clone()))
    }

    fn audit_lineage(&self) -> Box<dyn AuditLineageRepository> {
        Box::new(SqliteAuditLineageRepository::new(self.pool.clone()))
    }

    fn metrics(&self) -> Box<dyn MetricsRepository> {
        Box::new(SqliteMetricsRepository::new(self.pool.clone()))
    }

    fn budgets(&self) -> Box<dyn BudgetRepository> {
        Box::new(SqliteBudgetRepository::new(self.pool.clone()))
    }

    fn spend_records(&self) -> Box<dyn SpendRecordRepository> {
        Box::new(SqliteSpendRecordRepository::new(self.pool.clone()))
    }

    fn organizations(&self) -> Box<dyn OrganizationRepository> {
        Box::new(SqliteOrganizationRepository::new(self.pool.clone()))
    }

    fn teams(&self) -> Box<dyn TeamRepository> {
        Box::new(SqliteTeamRepository::new(self.pool.clone()))
    }

    fn governance(&self) -> Box<dyn GovernanceRepository> {
        Box::new(SqlGovernanceRepository::sqlite(self.pool.clone()))
    }

    fn batch_files(&self) -> Box<dyn BatchFileRepository> {
        Box::new(SqliteBatchFileRepository::new(self.pool.clone()))
    }

    fn batch_jobs(&self) -> Box<dyn BatchJobRepository> {
        Box::new(SqliteBatchJobRepository::new(self.pool.clone()))
    }

    fn batch_request_items(&self) -> Box<dyn BatchRequestItemRepository> {
        Box::new(SqliteBatchRequestItemRepository::new(self.pool.clone()))
    }

    fn feedback_repository(&self) -> Arc<dyn FeedbackRepository> {
        Arc::new(SqliteFeedbackRepository::new(self.pool.clone()))
    }

    async fn close(&self) -> Result<()> {
        self.pool.close().await;
        Ok(())
    }
}

/// PostgreSQL database connection
#[derive(Debug)]
pub struct PostgresConnection {
    pool: Pool<Postgres>,
}

impl PostgresConnection {
    /// Create new PostgreSQL connection with optional pool configuration
    pub async fn new(database_url: &str, pool_config: Option<&PoolConfig>) -> Result<Self> {
        let mut pool_options = PgPoolOptions::new();

        // Apply pool configuration if provided
        if let Some(config) = pool_config {
            if let Some(max) = config.max_connections {
                pool_options = pool_options.max_connections(max);
            }
            if let Some(min) = config.min_connections {
                pool_options = pool_options.min_connections(min);
            }
            if let Some(timeout) = config.connect_timeout {
                pool_options = pool_options.acquire_timeout(Duration::from_secs(timeout));
            }
            if let Some(idle) = config.idle_timeout {
                pool_options = pool_options.idle_timeout(Duration::from_secs(idle));
            }
        }

        let pool = pool_options.connect(database_url).await?;

        Ok(Self { pool })
    }
}

#[async_trait]
impl DatabaseAdapter for PostgresConnection {
    async fn initialize(&self) -> Result<()> {
        // Run PostgreSQL migrations
        super::migrations::run_postgres_migrations(&self.pool).await?;
        Ok(())
    }

    fn users(&self) -> Box<dyn UserRepository> {
        Box::new(PostgresUserRepository::new(self.pool.clone()))
    }

    fn api_keys(&self) -> Box<dyn ApiKeyRepository> {
        Box::new(PostgresApiKeyRepository::new(self.pool.clone()))
    }

    fn request_logs(&self) -> Box<dyn RequestLogRepository> {
        Box::new(PostgresRequestLogRepository::new(self.pool.clone()))
    }

    fn audit_lineage(&self) -> Box<dyn AuditLineageRepository> {
        Box::new(PostgresAuditLineageRepository::new(self.pool.clone()))
    }

    fn metrics(&self) -> Box<dyn MetricsRepository> {
        Box::new(PostgresMetricsRepository::new(self.pool.clone()))
    }

    fn budgets(&self) -> Box<dyn BudgetRepository> {
        Box::new(PostgresBudgetRepository::new(self.pool.clone()))
    }

    fn spend_records(&self) -> Box<dyn SpendRecordRepository> {
        Box::new(PostgresSpendRecordRepository::new(self.pool.clone()))
    }

    fn organizations(&self) -> Box<dyn OrganizationRepository> {
        Box::new(PostgresOrganizationRepository::new(self.pool.clone()))
    }

    fn teams(&self) -> Box<dyn TeamRepository> {
        Box::new(PostgresTeamRepository::new(self.pool.clone()))
    }

    fn governance(&self) -> Box<dyn GovernanceRepository> {
        Box::new(SqlGovernanceRepository::postgres(self.pool.clone()))
    }

    fn batch_files(&self) -> Box<dyn BatchFileRepository> {
        Box::new(PostgresBatchFileRepository::new(self.pool.clone()))
    }

    fn batch_jobs(&self) -> Box<dyn BatchJobRepository> {
        Box::new(PostgresBatchJobRepository::new(self.pool.clone()))
    }

    fn batch_request_items(&self) -> Box<dyn BatchRequestItemRepository> {
        Box::new(PostgresBatchRequestItemRepository::new(self.pool.clone()))
    }

    fn feedback_repository(&self) -> Arc<dyn FeedbackRepository> {
        Arc::new(PostgresFeedbackRepository::new(self.pool.clone()))
    }

    async fn close(&self) -> Result<()> {
        self.pool.close().await;
        Ok(())
    }
}

/// Database connection trait for shared functionality
#[allow(async_fn_in_trait)]
pub trait DatabaseConnection: Send + Sync + Debug {
    /// Test database connection
    async fn test_connection(&self) -> Result<()>;

    /// Get database type identifier
    fn db_type(&self) -> &str;
}
