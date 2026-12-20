//! Database models and entities

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// User entity
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub username: String,
    pub password_hash: String,
    pub is_active: bool,
    pub is_admin: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// API key entity (enhanced virtual key)
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct ApiKey {
    pub id: Uuid,
    pub user_id: Uuid,
    pub key_hash: String,
    pub key_name: String,
    pub permissions: String, // JSON string
    pub rate_limit_rpm: Option<i32>,
    pub rate_limit_tpm: Option<i32>,
    pub is_active: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    /// Allowed models (JSON array, null = all models allowed)
    #[sqlx(default)]
    pub allowed_models: Option<String>,
    /// Budget limit in USD (null = unlimited)
    #[sqlx(default)]
    pub budget_limit: Option<f64>,
    /// Current spend in USD
    #[sqlx(default)]
    pub current_spend: Option<f64>,
    /// Budget period for reset (daily, weekly, monthly, total)
    #[sqlx(default)]
    pub budget_period: Option<String>,
    /// Last budget reset timestamp
    #[sqlx(default)]
    pub budget_reset_at: Option<DateTime<Utc>>,
    /// Organization ID (for organization-scoped keys)
    #[sqlx(default)]
    pub organization_id: Option<Uuid>,
    /// Team ID (for team-scoped keys)
    #[sqlx(default)]
    pub team_id: Option<Uuid>,
    /// Key scope: 'organization', 'team', or 'user'
    #[sqlx(default)]
    pub scope: Option<String>,
}

/// Request log entity
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct RequestLog {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub api_key_id: Option<Uuid>,
    pub model: String,
    pub provider: String,
    pub endpoint: String,
    pub method: String,
    pub status_code: i32,
    pub request_body: Option<String>,
    pub response_body: Option<String>,
    pub error_message: Option<String>,
    pub latency_ms: i32,
    pub input_tokens: Option<i32>,
    pub output_tokens: Option<i32>,
    pub cost: Option<f64>,
    pub created_at: DateTime<Utc>,
}

impl RequestLog {
    /// Replace the stored request and response bodies with placeholders that
    /// keep only their shape (item counts), for `turn_off_message_logging`.
    /// Model, provider, status, tokens, cost and latency are left as they are.
    pub fn without_message_content(mut self) -> Self {
        fn parse(body: &str) -> serde_json::Value {
            serde_json::from_str(body).unwrap_or(serde_json::Value::Null)
        }
        self.request_body = self.request_body.as_deref().map(|body| {
            let value = parse(body);
            let count = match &value {
                serde_json::Value::Array(items) => items.len(),
                serde_json::Value::Null => 0,
                _ => 1,
            };
            serde_json::json!({"redacted": true, "message_count": count}).to_string()
        });
        self.response_body = self.response_body.as_deref().map(|body| {
            let value = parse(body);
            let count = value
                .get("choices")
                .or_else(|| value.get("data"))
                .or_else(|| value.get("results"))
                .and_then(|items| items.as_array())
                .map(|items| items.len())
                .unwrap_or(0);
            serde_json::json!({"redacted": true, "choices_count": count}).to_string()
        });
        self
    }
}

/// Metrics aggregate entity
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct MetricsAggregate {
    pub id: Uuid,
    pub metric_type: String,        // requests, tokens, cost, latency
    pub aggregation_period: String, // minute, hour, day
    pub time_bucket: DateTime<Utc>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub user_id: Option<Uuid>,
    pub value: f64,
    pub count: i32,
    pub created_at: DateTime<Utc>,
}

/// User creation request
#[derive(Debug, Serialize, Deserialize)]
pub struct CreateUser {
    pub email: String,
    pub username: String,
    pub password: String,
    pub is_admin: Option<bool>,
}

/// User update request
#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateUser {
    pub email: Option<String>,
    pub username: Option<String>,
    pub is_active: Option<bool>,
    pub is_admin: Option<bool>,
}

/// API key creation request
#[derive(Debug, Serialize, Deserialize)]
pub struct CreateApiKey {
    pub user_id: Uuid,
    pub key_name: String,
    pub permissions: Vec<String>,
    pub rate_limit_rpm: Option<i32>,
    pub rate_limit_tpm: Option<i32>,
    pub expires_at: Option<DateTime<Utc>>,
    /// Restrict key to specific models (null = all models)
    pub allowed_models: Option<Vec<String>>,
    /// Budget limit in USD
    pub budget_limit: Option<f64>,
    /// Budget period (daily, weekly, monthly, total)
    pub budget_period: Option<String>,
}

/// API key response (includes the actual key)
#[derive(Debug, Serialize, Deserialize)]
pub struct ApiKeyResponse {
    pub id: Uuid,
    pub key: String,
    pub key_name: String,
    pub permissions: Vec<String>,
    pub rate_limit_rpm: Option<i32>,
    pub rate_limit_tpm: Option<i32>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub allowed_models: Option<Vec<String>>,
    pub budget_limit: Option<f64>,
    pub budget_period: Option<String>,
}

/// Request metrics for response
#[derive(Debug, Serialize, Deserialize)]
pub struct RequestMetrics {
    pub total_requests: i64,
    pub successful_requests: i64,
    pub failed_requests: i64,
    pub total_tokens: i64,
    pub total_cost: f64,
    pub average_latency: f64,
    pub requests_by_model: std::collections::HashMap<String, i64>,
    pub requests_by_provider: std::collections::HashMap<String, i64>,
}

impl User {
    /// Check if user has admin privileges
    pub fn is_admin(&self) -> bool {
        self.is_admin && self.is_active
    }

    /// Mask sensitive information for API responses
    pub fn to_public(&self) -> PublicUser {
        PublicUser {
            id: self.id,
            email: self.email.clone(),
            username: self.username.clone(),
            is_active: self.is_active,
            is_admin: self.is_admin,
            created_at: self.created_at,
            updated_at: self.updated_at,
            last_login: None,  // Would be populated from auth logs if needed
            total_spend: None, // Would be populated from spend records if needed
        }
    }
}

/// Public user information (without password hash)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicUser {
    pub id: Uuid,
    pub email: String,
    pub username: String,
    pub is_active: bool,
    pub is_admin: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Last login timestamp (computed from auth logs)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_login: Option<DateTime<Utc>>,
    /// Total spend in USD (computed from spend records)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_spend: Option<f64>,
}

impl ApiKey {
    /// Check if API key is valid and active
    pub fn is_valid(&self) -> bool {
        self.is_active && (self.expires_at.is_none() || self.expires_at.unwrap() > Utc::now())
    }

    /// Get permissions as vector
    pub fn get_permissions(&self) -> Result<Vec<String>, serde_json::Error> {
        serde_json::from_str(&self.permissions)
    }

    /// Get allowed models as vector
    pub fn get_allowed_models(&self) -> Option<Vec<String>> {
        self.allowed_models
            .as_ref()
            .and_then(|s| serde_json::from_str(s).ok())
    }

    /// Check if model is allowed for this key
    pub fn is_model_allowed(&self, model: &str) -> bool {
        match self.get_allowed_models() {
            Some(models) if !models.is_empty() => {
                models.iter().any(|m| {
                    // Support wildcard matching (e.g., "gpt-4*" matches "gpt-4", "gpt-4-turbo")
                    if m.ends_with('*') {
                        model.starts_with(m.trim_end_matches('*'))
                    } else {
                        m == model
                    }
                })
            }
            _ => true, // No restrictions or empty list means all models allowed
        }
    }

    /// Check if budget allows the request
    pub fn check_budget(&self, estimated_cost: f64) -> BudgetCheckResult {
        match (self.budget_limit, self.current_spend) {
            (Some(limit), Some(current)) => {
                let remaining = limit - current;
                if remaining <= 0.0 {
                    BudgetCheckResult::Exceeded {
                        limit,
                        current,
                        remaining: 0.0,
                    }
                } else if estimated_cost > remaining {
                    BudgetCheckResult::WouldExceed {
                        limit,
                        current,
                        remaining,
                        estimated: estimated_cost,
                    }
                } else {
                    BudgetCheckResult::Ok {
                        limit,
                        current,
                        remaining,
                    }
                }
            }
            (Some(limit), None) => BudgetCheckResult::Ok {
                limit,
                current: 0.0,
                remaining: limit,
            },
            _ => BudgetCheckResult::Unlimited,
        }
    }

    /// Get remaining budget
    pub fn remaining_budget(&self) -> Option<f64> {
        match (self.budget_limit, self.current_spend) {
            (Some(limit), Some(current)) => Some((limit - current).max(0.0)),
            (Some(limit), None) => Some(limit),
            _ => None,
        }
    }

    /// Mask API key for response
    pub fn to_masked(&self) -> MaskedApiKey {
        MaskedApiKey {
            id: self.id,
            key_name: self.key_name.clone(),
            permissions: self.get_permissions().unwrap_or_default(),
            rate_limit_rpm: self.rate_limit_rpm,
            rate_limit_tpm: self.rate_limit_tpm,
            is_active: self.is_active,
            expires_at: self.expires_at,
            created_at: self.created_at,
            last_used_at: self.last_used_at,
            allowed_models: self.get_allowed_models(),
            budget_limit: self.budget_limit,
            current_spend: self.current_spend,
            budget_period: self.budget_period.clone(),
            remaining_budget: self.remaining_budget(),
        }
    }
}

/// Budget check result
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status")]
pub enum BudgetCheckResult {
    /// Unlimited budget
    Unlimited,
    /// Budget available
    Ok {
        limit: f64,
        current: f64,
        remaining: f64,
    },
    /// Budget exceeded
    Exceeded {
        limit: f64,
        current: f64,
        remaining: f64,
    },
    /// Request would exceed budget
    WouldExceed {
        limit: f64,
        current: f64,
        remaining: f64,
        estimated: f64,
    },
}

/// Masked API key (without the actual key value)
#[derive(Debug, Serialize, Deserialize)]
pub struct MaskedApiKey {
    pub id: Uuid,
    pub key_name: String,
    pub permissions: Vec<String>,
    pub rate_limit_rpm: Option<i32>,
    pub rate_limit_tpm: Option<i32>,
    pub is_active: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    /// Allowed models (None = all models)
    pub allowed_models: Option<Vec<String>>,
    /// Budget limit in USD
    pub budget_limit: Option<f64>,
    /// Current spend in USD
    pub current_spend: Option<f64>,
    /// Budget period
    pub budget_period: Option<String>,
    /// Remaining budget (calculated)
    pub remaining_budget: Option<f64>,
}

// ============================================================================
// Organization & Team Models (LiteLLM-style hierarchy)
// ============================================================================

/// Organization role enum
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizationRole {
    OrgAdmin,
    OrgMember,
    OrgBillingAdmin,
}

impl OrganizationRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            OrganizationRole::OrgAdmin => "org_admin",
            OrganizationRole::OrgMember => "org_member",
            OrganizationRole::OrgBillingAdmin => "org_billing_admin",
        }
    }

    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "org_admin" => Some(OrganizationRole::OrgAdmin),
            "org_member" => Some(OrganizationRole::OrgMember),
            "org_billing_admin" => Some(OrganizationRole::OrgBillingAdmin),
            _ => None,
        }
    }

    /// Check if role has admin privileges in the organization
    pub fn is_admin(&self) -> bool {
        matches!(self, OrganizationRole::OrgAdmin)
    }

    /// Check if role can manage billing
    pub fn can_manage_billing(&self) -> bool {
        matches!(
            self,
            OrganizationRole::OrgAdmin | OrganizationRole::OrgBillingAdmin
        )
    }
}

/// Team role enum
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    TeamAdmin,
    TeamUser,
}

impl TeamRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            TeamRole::TeamAdmin => "team_admin",
            TeamRole::TeamUser => "team_user",
        }
    }

    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "team_admin" => Some(TeamRole::TeamAdmin),
            "team_user" => Some(TeamRole::TeamUser),
            _ => None,
        }
    }

    /// Check if role has admin privileges in the team
    pub fn is_admin(&self) -> bool {
        matches!(self, TeamRole::TeamAdmin)
    }
}

/// API key scope enum
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ApiKeyScope {
    Organization,
    Team,
    #[default]
    User,
}

impl ApiKeyScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            ApiKeyScope::Organization => "organization",
            ApiKeyScope::Team => "team",
            ApiKeyScope::User => "user",
        }
    }

    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "organization" => Some(ApiKeyScope::Organization),
            "team" => Some(ApiKeyScope::Team),
            "user" => Some(ApiKeyScope::User),
            _ => None,
        }
    }
}

/// Organization entity
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Organization {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub is_active: bool,
    pub created_by: Uuid,
    pub metadata: Option<String>, // JSON
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Organization {
    /// Parse metadata JSON
    pub fn get_metadata(&self) -> Option<serde_json::Value> {
        self.metadata
            .as_ref()
            .and_then(|s| serde_json::from_str(s).ok())
    }

    /// Convert to public response
    pub fn to_public(&self) -> PublicOrganization {
        PublicOrganization {
            id: self.id,
            name: self.name.clone(),
            slug: self.slug.clone(),
            description: self.description.clone(),
            is_active: self.is_active,
            created_at: self.created_at,
            updated_at: self.updated_at,
            metadata: self.get_metadata(),
        }
    }
}

/// Public organization response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicOrganization {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// Team entity
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Team {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub is_active: bool,
    pub created_by: Uuid,
    pub metadata: Option<String>, // JSON
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Team {
    /// Parse metadata JSON
    pub fn get_metadata(&self) -> Option<serde_json::Value> {
        self.metadata
            .as_ref()
            .and_then(|s| serde_json::from_str(s).ok())
    }

    /// Convert to public response
    pub fn to_public(&self) -> PublicTeam {
        PublicTeam {
            id: self.id,
            organization_id: self.organization_id,
            name: self.name.clone(),
            description: self.description.clone(),
            is_active: self.is_active,
            created_at: self.created_at,
            updated_at: self.updated_at,
            metadata: self.get_metadata(),
        }
    }
}

/// Public team response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicTeam {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// Organization member entity
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct OrganizationMember {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub user_id: Uuid,
    pub role: String, // Stored as string, parse with OrganizationRole::from_str
    pub is_active: bool,
    pub joined_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl OrganizationMember {
    /// Get the role as enum
    pub fn get_role(&self) -> Option<OrganizationRole> {
        OrganizationRole::from_str(&self.role)
    }

    /// Check if member is an admin
    pub fn is_admin(&self) -> bool {
        self.get_role().map(|r| r.is_admin()).unwrap_or(false)
    }
}

/// Team member entity
#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct TeamMember {
    pub id: Uuid,
    pub team_id: Uuid,
    pub user_id: Uuid,
    pub role: String, // Stored as string, parse with TeamRole::from_str
    pub is_active: bool,
    pub joined_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl TeamMember {
    /// Get the role as enum
    pub fn get_role(&self) -> Option<TeamRole> {
        TeamRole::from_str(&self.role)
    }

    /// Check if member is an admin
    pub fn is_admin(&self) -> bool {
        self.get_role().map(|r| r.is_admin()).unwrap_or(false)
    }
}

/// Organization member with user details
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizationMemberWithUser {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub user_id: Uuid,
    pub role: String,
    pub is_active: bool,
    pub joined_at: DateTime<Utc>,
    pub user: PublicUser,
}

/// Team member with user details
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMemberWithUser {
    pub id: Uuid,
    pub team_id: Uuid,
    pub user_id: Uuid,
    pub role: String,
    pub is_active: bool,
    pub joined_at: DateTime<Utc>,
    pub user: PublicUser,
}

// ============================================================================
// Organization & Team DTOs
// ============================================================================

/// Create organization request
#[derive(Debug, Serialize, Deserialize)]
pub struct CreateOrganization {
    pub name: String,
    pub slug: Option<String>, // If not provided, derived from name
    pub description: Option<String>,
    pub metadata: Option<serde_json::Value>,
}

/// Update organization request
#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateOrganization {
    pub name: Option<String>,
    pub description: Option<String>,
    pub is_active: Option<bool>,
    pub metadata: Option<serde_json::Value>,
}

/// Create team request
#[derive(Debug, Serialize, Deserialize)]
pub struct CreateTeam {
    pub name: String,
    pub description: Option<String>,
    pub metadata: Option<serde_json::Value>,
}

/// Update team request
#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateTeam {
    pub name: Option<String>,
    pub description: Option<String>,
    pub is_active: Option<bool>,
    pub metadata: Option<serde_json::Value>,
}

/// Add member request
#[derive(Debug, Serialize, Deserialize)]
pub struct AddMember {
    pub user_id: Uuid,
    pub role: String,
}

/// Update member role request
#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateMemberRole {
    pub role: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(request: Option<&str>, response: Option<&str>) -> RequestLog {
        RequestLog {
            id: Uuid::new_v4(),
            user_id: None,
            api_key_id: None,
            model: "m".into(),
            provider: "p".into(),
            endpoint: "/v1/completions".into(),
            method: "POST".into(),
            status_code: 200,
            request_body: request.map(String::from),
            response_body: response.map(String::from),
            error_message: None,
            latency_ms: 12,
            input_tokens: Some(3),
            output_tokens: Some(4),
            cost: Some(0.5),
            created_at: Utc::now(),
        }
    }

    #[test]
    fn without_message_content_keeps_metadata_only() {
        let out = log(
            Some(r#"[{"role":"user","content":"secret prompt"}]"#),
            Some(r#"{"choices":[{"message":{"content":"secret answer"}}]}"#),
        )
        .without_message_content();
        let stored = format!("{:?} {:?}", out.request_body, out.response_body);
        assert!(!stored.contains("secret"), "{stored}");
        let parse = |b: Option<String>| -> serde_json::Value {
            serde_json::from_str(&b.expect("placeholder")).unwrap()
        };
        assert_eq!(
            parse(out.request_body.clone()),
            serde_json::json!({"redacted": true, "message_count": 1})
        );
        assert_eq!(
            parse(out.response_body.clone()),
            serde_json::json!({"redacted": true, "choices_count": 1})
        );
        assert_eq!(out.input_tokens, Some(3));
        assert_eq!(out.output_tokens, Some(4));
        assert_eq!(out.latency_ms, 12);
        assert_eq!(out.model, "m");
    }

    #[test]
    fn without_message_content_handles_plain_text_and_missing_bodies() {
        let out = log(Some(r#""secret prompt""#), None).without_message_content();
        assert!(!out.request_body.unwrap().contains("secret"));
        assert!(out.response_body.is_none());
    }
}
