//! Authentication and authorization system
#![allow(dead_code)]

pub mod jwt;
pub mod middleware;
pub mod service;
pub mod sso;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use jwt::JwtService;
pub use service::AuthService;

use super::database::models::{ApiKeyScope, OrganizationRole, TeamRole};
use super::database::{ApiKey, User};

/// Authentication result
// The ApiKey variant is large, but AuthResult is short-lived per request and matched
// by value across the codebase; boxing would add churn without a measurable win.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum AuthResult {
    /// User authenticated via JWT token
    User(User),
    /// API key authenticated
    ApiKey(ApiKey, Option<User>),
    /// Master key authenticated (global admin context)
    MasterKey,
    /// No authentication provided
    None,
    /// Authentication failed
    Failed(String),
}

/// Permission types
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Permission {
    /// Read access to models
    ReadModels,
    /// Chat completions access
    ChatCompletions,
    /// Embeddings access
    Embeddings,
    /// Admin access
    Admin,
    /// Metrics access
    Metrics,
    /// User management
    UserManagement,
    /// API key management
    ApiKeyManagement,
}

impl Permission {
    /// Convert permission to string
    pub fn as_str(&self) -> &'static str {
        match self {
            Permission::ReadModels => "read_models",
            Permission::ChatCompletions => "chat_completions",
            Permission::Embeddings => "embeddings",
            Permission::Admin => "admin",
            Permission::Metrics => "metrics",
            Permission::UserManagement => "user_management",
            Permission::ApiKeyManagement => "api_key_management",
        }
    }

    /// Parse permission from string
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read_models" => Some(Permission::ReadModels),
            "chat_completions" => Some(Permission::ChatCompletions),
            "embeddings" => Some(Permission::Embeddings),
            "admin" => Some(Permission::Admin),
            "metrics" => Some(Permission::Metrics),
            "user_management" => Some(Permission::UserManagement),
            "api_key_management" => Some(Permission::ApiKeyManagement),
            _ => None,
        }
    }

    /// Get all available permissions
    pub fn all() -> Vec<Self> {
        vec![
            Permission::ReadModels,
            Permission::ChatCompletions,
            Permission::Embeddings,
            Permission::Admin,
            Permission::Metrics,
            Permission::UserManagement,
            Permission::ApiKeyManagement,
        ]
    }
}

/// User context extracted from authentication
#[derive(Debug, Clone)]
pub struct UserContext {
    pub user_id: Option<Uuid>,
    pub api_key_id: Option<Uuid>,
    /// Organization the request is scoped to (from API key or user context)
    pub organization_id: Option<Uuid>,
    /// Team the request is scoped to (from API key or user context)
    pub team_id: Option<Uuid>,
    /// User's role in the organization (if applicable)
    pub organization_role: Option<OrganizationRole>,
    /// User's role in the team (if applicable)
    pub team_role: Option<TeamRole>,
    /// API key scope (organization, team, or user level)
    pub api_key_scope: Option<ApiKeyScope>,
    pub permissions: Vec<Permission>,
    pub rate_limit_rpm: Option<i32>,
    pub rate_limit_tpm: Option<i32>,
    pub is_admin: bool,
}

impl UserContext {
    /// Create from user
    pub fn from_user(user: &User) -> Self {
        let permissions = if user.is_admin {
            Permission::all()
        } else {
            vec![
                Permission::ReadModels,
                Permission::ChatCompletions,
                Permission::Embeddings,
            ]
        };

        Self {
            user_id: Some(user.id),
            api_key_id: None,
            organization_id: None,
            team_id: None,
            organization_role: None,
            team_role: None,
            api_key_scope: None,
            permissions,
            rate_limit_rpm: None,
            rate_limit_tpm: None,
            is_admin: user.is_admin,
        }
    }

    /// Create from API key
    pub fn from_api_key(api_key: &ApiKey, user: Option<&User>) -> Result<Self> {
        let permissions: Vec<Permission> = api_key
            .get_permissions()?
            .iter()
            .filter_map(|p| Permission::parse(p))
            .collect();

        // Parse API key scope
        let api_key_scope = api_key
            .scope
            .as_ref()
            .and_then(|s| ApiKeyScope::from_str(s));

        Ok(Self {
            user_id: user.map(|u| u.id),
            api_key_id: Some(api_key.id),
            organization_id: api_key.organization_id,
            team_id: api_key.team_id,
            organization_role: None, // Set by auth service after querying membership
            team_role: None,         // Set by auth service after querying membership
            api_key_scope,
            permissions,
            rate_limit_rpm: api_key.rate_limit_rpm,
            rate_limit_tpm: api_key.rate_limit_tpm,
            is_admin: user.map(|u| u.is_admin).unwrap_or(false),
        })
    }

    /// Create from master key (global admin context without user binding)
    pub fn from_master_key() -> Self {
        Self {
            user_id: None,
            api_key_id: None,
            organization_id: None,
            team_id: None,
            organization_role: None,
            team_role: None,
            api_key_scope: None,
            permissions: Permission::all(),
            rate_limit_rpm: None,
            rate_limit_tpm: None,
            is_admin: true,
        }
    }

    /// Set organization context
    pub fn with_organization(mut self, org_id: Uuid, role: OrganizationRole) -> Self {
        self.organization_id = Some(org_id);
        self.organization_role = Some(role);
        self
    }

    /// Set team context
    pub fn with_team(mut self, team_id: Uuid, role: TeamRole) -> Self {
        self.team_id = Some(team_id);
        self.team_role = Some(role);
        self
    }

    /// Check if user is org admin
    pub fn is_org_admin(&self) -> bool {
        self.organization_role
            .as_ref()
            .map(|r| r.is_admin())
            .unwrap_or(false)
    }

    /// Check if user is team admin
    pub fn is_team_admin(&self) -> bool {
        self.team_role
            .as_ref()
            .map(|r| r.is_admin())
            .unwrap_or(false)
    }

    /// Check if the context has organization scope
    pub fn has_org_scope(&self) -> bool {
        self.organization_id.is_some()
    }

    /// Check if the context has team scope
    pub fn has_team_scope(&self) -> bool {
        self.team_id.is_some()
    }

    /// Check if user has permission
    pub fn has_permission(&self, permission: &Permission) -> bool {
        self.permissions.contains(permission) || self.is_admin
    }

    /// Check if user has any of the permissions
    pub fn has_any_permission(&self, permissions: &[Permission]) -> bool {
        if self.is_admin {
            return true;
        }
        permissions.iter().any(|p| self.permissions.contains(p))
    }

    /// Check if user has all permissions
    pub fn has_all_permissions(&self, permissions: &[Permission]) -> bool {
        if self.is_admin {
            return true;
        }
        permissions.iter().all(|p| self.permissions.contains(p))
    }
}

/// Authentication error types
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("Invalid credentials")]
    InvalidCredentials,

    #[error("Token expired")]
    TokenExpired,

    #[error("Invalid token")]
    InvalidToken,

    #[error("API key not found")]
    ApiKeyNotFound,

    #[error("API key expired")]
    ApiKeyExpired,

    #[error("API key inactive")]
    ApiKeyInactive,

    #[error("Insufficient permissions")]
    InsufficientPermissions,

    #[error("User not found")]
    UserNotFound,

    #[error("User inactive")]
    UserInactive,

    #[error("Database error: {0}")]
    DatabaseError(#[from] anyhow::Error),

    #[error("JWT error: {0}")]
    JwtError(#[from] jsonwebtoken::errors::Error),

    #[error("Password hashing error: {0}")]
    PasswordHashError(#[from] bcrypt::BcryptError),
}
