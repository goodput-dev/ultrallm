//! Repository pattern implementations for database operations
#![allow(dead_code)]

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::models::*;

pub mod api_key;
pub mod audit_lineage;
pub mod batch;
pub mod budget;
pub mod governance;
pub mod metrics;
pub mod organization;
pub mod request_log;
pub mod team;
pub mod user;

pub use api_key::{PostgresApiKeyRepository, SqliteApiKeyRepository};
pub use audit_lineage::{PostgresAuditLineageRepository, SqliteAuditLineageRepository};
pub use batch::{
    BatchFile, BatchFileRepository, BatchJob, BatchJobRepository, BatchRequestItem,
    BatchRequestItemRepository, PostgresBatchFileRepository, PostgresBatchJobRepository,
    PostgresBatchRequestItemRepository, SqliteBatchFileRepository, SqliteBatchJobRepository,
    SqliteBatchRequestItemRepository,
};
pub use governance::{
    EntityKind, EntityLimits, GovernanceRepository, LimitsUpdate, SqlGovernanceRepository,
};
pub use metrics::{PostgresMetricsRepository, SqliteMetricsRepository};
pub use organization::{PostgresOrganizationRepository, SqliteOrganizationRepository};
pub use request_log::{
    PostgresRequestLogRepository, SqliteRequestLogRepository, PURGE_MESSAGE_CONTENT_MARKER,
};
pub use team::{PostgresTeamRepository, SqliteTeamRepository};
pub use user::{PostgresUserRepository, SqliteUserRepository};

/// User repository trait
#[async_trait]
pub trait UserRepository: Send + Sync {
    /// Create a new user
    async fn create(&self, user: CreateUser) -> Result<User>;

    /// Find user by ID
    async fn find_by_id(&self, id: Uuid) -> Result<Option<User>>;

    /// Find user by email
    async fn find_by_email(&self, email: &str) -> Result<Option<User>>;

    /// Find user by username
    async fn find_by_username(&self, username: &str) -> Result<Option<User>>;

    /// Update user
    async fn update(&self, id: Uuid, user: UpdateUser) -> Result<User>;

    /// Update user password hash
    async fn update_password(&self, id: Uuid, password_hash: String) -> Result<()>;

    /// Delete user
    async fn delete(&self, id: Uuid) -> Result<()>;

    /// List all users with pagination
    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<User>>;

    /// Count total users
    async fn count(&self) -> Result<i64>;
}

/// API key repository trait
#[async_trait]
pub trait ApiKeyRepository: Send + Sync {
    /// Create a new API key
    async fn create(&self, api_key: CreateApiKey, key_hash: String) -> Result<ApiKey>;

    /// Find API key by ID
    async fn find_by_id(&self, id: Uuid) -> Result<Option<ApiKey>>;

    /// Find API key by hash
    async fn find_by_hash(&self, key_hash: &str) -> Result<Option<ApiKey>>;

    /// Find API keys by user ID
    async fn find_by_user_id(&self, user_id: Uuid) -> Result<Vec<ApiKey>>;

    /// Update API key
    async fn update(&self, id: Uuid, is_active: bool) -> Result<ApiKey>;

    /// Update last used timestamp
    async fn update_last_used(&self, id: Uuid) -> Result<()>;

    /// Delete API key
    async fn delete(&self, id: Uuid) -> Result<()>;

    /// List all API keys with pagination
    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<ApiKey>>;

    /// Count total API keys
    async fn count(&self) -> Result<i64>;
}

/// Request log repository trait
#[async_trait]
pub trait RequestLogRepository: Send + Sync {
    /// Create a new request log
    async fn create(&self, log: RequestLog) -> Result<RequestLog>;

    /// Find request log by ID
    async fn find_by_id(&self, id: Uuid) -> Result<Option<RequestLog>>;

    /// Find request logs by user ID
    async fn find_by_user_id(
        &self,
        user_id: Uuid,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<RequestLog>>;

    /// Find request logs by date range
    async fn find_by_date_range(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<RequestLog>>;

    /// Get request metrics for date range
    async fn get_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<RequestMetrics>;

    /// Count total request logs
    async fn count(&self) -> Result<i64>;

    /// Delete old logs (cleanup)
    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64>;

    /// Count logs that still hold request or response content.
    async fn count_with_message_content(&self) -> Result<i64>;

    /// Clear `request_body` and `response_body` on every log and record the
    /// one-time cleanup marker. Returns the number of rows changed.
    async fn purge_message_content(&self) -> Result<u64>;

    /// Clear stored message content once per database. Returns `None` when the
    /// cleanup marker is already recorded, so later calls change nothing.
    async fn purge_message_content_once(&self) -> Result<Option<u64>>;
}

/// Tamper-evident audit lineage repository trait.
///
/// `append` must be called from a single serialized writer (see
/// `crate::enterprise::audit`): the hash chain requires each row's `prev_hash` to equal
/// the previous row's `payload_hash`, so concurrent appends would corrupt the chain.
#[async_trait]
pub trait AuditLineageRepository: Send + Sync {
    /// Append a fully-formed, signed chain row. `event_json` is the exact canonical
    /// JSON that was hashed/signed and is stored verbatim for verification.
    async fn append(
        &self,
        record: &crate::proxy::audit::AuditRecord,
        event_json: &str,
    ) -> Result<()>;

    /// Current tip of the chain (highest seq + its payload_hash), or None if empty.
    async fn tip(&self) -> Result<Option<crate::proxy::audit::AuditChainTip>>;

    /// Return chain rows ordered by seq ascending (for verification / export).
    async fn list_ordered(
        &self,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<crate::proxy::audit::AuditRecord>>;

    /// Total number of chain rows.
    async fn count(&self) -> Result<i64>;
}

/// Metrics repository trait
// async_trait rewrites method spans, so the lint must be allowed at trait level.
#[allow(clippy::too_many_arguments)]
#[async_trait]
pub trait MetricsRepository: Send + Sync {
    /// Create or update metrics aggregate
    async fn upsert_aggregate(&self, metrics: MetricsAggregate) -> Result<MetricsAggregate>;

    /// Find metrics by type and time range
    async fn find_by_type_and_range(
        &self,
        metric_type: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        model: Option<&str>,
        provider: Option<&str>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<MetricsAggregate>>;

    /// Get aggregated metrics for dashboard
    async fn get_dashboard_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<std::collections::HashMap<String, f64>>;

    /// Delete old metrics (cleanup)
    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64>;

    /// Record a new LLM request for metrics tracking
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
    ) -> Result<()>;

    /// Get aggregated metrics for a time period
    async fn get_aggregated_metrics(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<crate::proxy::metrics::RequestMetrics>;

    /// Get metrics grouped by model
    async fn get_metrics_by_model(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<crate::proxy::metrics::ModelMetrics>>;

    /// Get metrics grouped by provider
    async fn get_metrics_by_provider(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        user_id: Option<Uuid>,
    ) -> Result<Vec<crate::proxy::metrics::ProviderMetrics>>;
}

/// Budget repository trait
#[async_trait]
pub trait BudgetRepository: Send + Sync {
    /// Create a new budget limit
    async fn create(
        &self,
        budget: crate::proxy::cost::BudgetLimit,
    ) -> Result<crate::proxy::cost::BudgetLimit>;

    /// Find budget by ID
    async fn find_by_id(&self, id: Uuid) -> Result<Option<crate::proxy::cost::BudgetLimit>>;

    /// Find budgets by entity
    async fn find_by_entity(
        &self,
        entity_type: &str,
        entity_id: &str,
    ) -> Result<Vec<crate::proxy::cost::BudgetLimit>>;

    /// Update budget usage
    async fn update_usage(
        &self,
        id: Uuid,
        current_usage: f64,
        updated_at: DateTime<Utc>,
    ) -> Result<()>;

    /// Reset budget usage and set new reset time
    async fn reset_usage(&self, id: Uuid, reset_at: DateTime<Utc>) -> Result<()>;

    /// Delete budget
    async fn delete(&self, id: Uuid) -> Result<()>;

    /// List all budgets with pagination
    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<crate::proxy::cost::BudgetLimit>>;
}

/// Spend record repository trait
#[async_trait]
pub trait SpendRecordRepository: Send + Sync {
    /// Create a new spend record
    async fn create(
        &self,
        record: crate::proxy::cost::SpendRecord,
    ) -> Result<crate::proxy::cost::SpendRecord>;

    /// Find spend records by user ID
    async fn find_by_user_id(
        &self,
        user_id: Uuid,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<crate::proxy::cost::SpendRecord>>;

    /// Find spend records by date range
    async fn find_by_date_range(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<crate::proxy::cost::SpendRecord>>;

    /// Get aggregated spend by user
    async fn get_user_spend_total(
        &self,
        user_id: Uuid,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<f64>;

    /// Get aggregated spend by model
    async fn get_model_spend_total(
        &self,
        model: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<f64>;

    /// Delete old spend records (cleanup)
    async fn delete_older_than(&self, date: DateTime<Utc>) -> Result<u64>;
}

/// Organization repository trait
#[async_trait]
pub trait OrganizationRepository: Send + Sync {
    /// Create a new organization
    async fn create(&self, org: CreateOrganization, created_by: Uuid) -> Result<Organization>;

    /// Find organization by ID
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Organization>>;

    /// Find organization by slug
    async fn find_by_slug(&self, slug: &str) -> Result<Option<Organization>>;

    /// Update organization
    async fn update(&self, id: Uuid, org: UpdateOrganization) -> Result<Organization>;

    /// Delete organization
    async fn delete(&self, id: Uuid) -> Result<()>;

    /// List organizations with pagination
    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<Organization>>;

    /// List organizations for a user
    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<Organization>>;

    /// Count total organizations
    async fn count(&self) -> Result<i64>;

    /// Add member to organization
    async fn add_member(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
        role: OrganizationRole,
    ) -> Result<OrganizationMember>;

    /// Remove member from organization
    async fn remove_member(&self, organization_id: Uuid, user_id: Uuid) -> Result<()>;

    /// Update member role
    async fn update_member_role(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
        role: OrganizationRole,
    ) -> Result<OrganizationMember>;

    /// List organization members
    async fn list_members(&self, organization_id: Uuid) -> Result<Vec<OrganizationMemberWithUser>>;

    /// Get user's role in organization
    async fn get_user_role(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
    ) -> Result<Option<OrganizationRole>>;

    /// Check if user is member of organization
    async fn is_member(&self, organization_id: Uuid, user_id: Uuid) -> Result<bool>;
}

/// Team repository trait
#[async_trait]
pub trait TeamRepository: Send + Sync {
    /// Create a new team
    async fn create(
        &self,
        team: CreateTeam,
        organization_id: Uuid,
        created_by: Uuid,
    ) -> Result<Team>;

    /// Find team by ID
    async fn find_by_id(&self, id: Uuid) -> Result<Option<Team>>;

    /// Update team
    async fn update(&self, id: Uuid, team: UpdateTeam) -> Result<Team>;

    /// Delete team
    async fn delete(&self, id: Uuid) -> Result<()>;

    /// List teams in organization
    async fn list_by_organization(&self, organization_id: Uuid) -> Result<Vec<Team>>;

    /// List teams for a user
    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<Team>>;

    /// Count teams in organization
    async fn count_by_organization(&self, organization_id: Uuid) -> Result<i64>;

    /// Add member to team
    async fn add_member(&self, team_id: Uuid, user_id: Uuid, role: TeamRole) -> Result<TeamMember>;

    /// Remove member from team
    async fn remove_member(&self, team_id: Uuid, user_id: Uuid) -> Result<()>;

    /// Update member role
    async fn update_member_role(
        &self,
        team_id: Uuid,
        user_id: Uuid,
        role: TeamRole,
    ) -> Result<TeamMember>;

    /// List team members
    async fn list_members(&self, team_id: Uuid) -> Result<Vec<TeamMemberWithUser>>;

    /// Get user's role in team
    async fn get_user_role(&self, team_id: Uuid, user_id: Uuid) -> Result<Option<TeamRole>>;

    /// Check if user is member of team
    async fn is_member(&self, team_id: Uuid, user_id: Uuid) -> Result<bool>;
}
