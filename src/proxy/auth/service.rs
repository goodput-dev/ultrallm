//! Authentication service implementation

use anyhow::Result;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use bcrypt::{hash, verify, DEFAULT_COST};
use chrono::Utc;
use hmac::{Hmac, Mac};
use rand::Rng;
use sha2::Sha256;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

use super::{AuthError, AuthResult, JwtService, UserContext};
use crate::proxy::database::{ApiKey, CreateApiKey, CreateUser, DatabaseAdapter, User};

/// Constant-time string comparison to prevent timing attacks.
/// This is used for comparing secrets like master keys.
/// SECURITY: Uses the `subtle` crate for cryptographically secure constant-time comparison.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    // Use the subtle crate's ConstantTimeEq for guaranteed constant-time comparison
    // This prevents timing attacks that could leak secret information
    a.ct_eq(b).into()
}

/// Authentication service
pub struct AuthService {
    jwt_service: JwtService,
    database: Arc<dyn DatabaseAdapter>,
    master_key: Option<String>,
    /// Secret used for HMAC-based API key hashing (derived from JWT secret)
    api_key_secret: Vec<u8>,
}

impl AuthService {
    /// Create new authentication service
    ///
    /// # Arguments
    /// * `jwt_secret` - Secret for signing JWT tokens
    /// * `api_key_secret` - Optional separate secret for API key hashing.
    ///   If not provided, derives from JWT secret with a fixed salt.
    /// * `token_expiry` - JWT token expiry in seconds
    /// * `master_key` - Optional master key for admin access (should be from env var)
    /// * `database` - Database adapter
    pub fn new(
        jwt_secret: String,
        api_key_secret: Option<String>,
        token_expiry: u64,
        master_key: Option<String>,
        database: Arc<dyn DatabaseAdapter>,
    ) -> Result<Self, AuthError> {
        let jwt_service = JwtService::new(jwt_secret.clone(), token_expiry)?;

        // SECURITY: Use a separate secret for API key hashing if provided,
        // otherwise derive from JWT secret with a fixed salt to ensure they're
        // cryptographically separate. This prevents compromise of one secret
        // from directly compromising the other.
        let api_key_secret = api_key_secret.map(|s| s.into_bytes()).unwrap_or_else(|| {
            // Derive using a fixed salt to ensure separation
            let mut derived = jwt_secret.as_bytes().to_vec();
            derived.extend_from_slice(b"::ultrallm_api_key_secret_v1");
            derived
        });

        Ok(Self {
            jwt_service,
            database,
            master_key,
            api_key_secret,
        })
    }

    /// Authenticate user with email and password
    pub async fn login(&self, email: &str, password: &str) -> Result<(String, User), AuthError> {
        let user = self
            .database
            .users()
            .find_by_email(email)
            .await?
            .ok_or(AuthError::InvalidCredentials)?;

        if !user.is_active {
            return Err(AuthError::UserInactive);
        }

        if !verify(password, &user.password_hash)? {
            return Err(AuthError::InvalidCredentials);
        }

        let token = self.jwt_service.create_token(user.id)?;

        Ok((token, user))
    }

    /// Register new user
    ///
    /// SECURITY: Password hashing is performed BEFORE checking if user exists
    /// to prevent timing attacks that could enumerate valid users.
    pub async fn register(
        &self,
        email: String,
        username: String,
        password: String,
        is_admin: bool,
    ) -> Result<User, AuthError> {
        // SECURITY: Always hash password first to prevent timing attacks.
        // This ensures registration takes the same time whether user exists or not,
        // preventing attackers from enumerating valid email/username combinations
        // by measuring response times.
        let password_hash = hash(&password, DEFAULT_COST)?;

        // Now check if user already exists (after constant-time bcrypt operation)
        if self.database.users().find_by_email(&email).await?.is_some() {
            return Err(AuthError::InvalidCredentials);
        }

        if self
            .database
            .users()
            .find_by_username(&username)
            .await?
            .is_some()
        {
            return Err(AuthError::InvalidCredentials);
        }

        // Create user with pre-computed hash
        let create_user = CreateUser {
            email,
            username,
            password: password_hash,
            is_admin: Some(is_admin),
        };

        let user = self.database.users().create(create_user).await?;

        Ok(user)
    }

    /// Verify JWT token
    pub async fn verify_token(&self, token: &str) -> Result<UserContext, AuthError> {
        let claims = self.jwt_service.verify_token(token)?;

        let user = self
            .database
            .users()
            .find_by_id(claims.sub)
            .await?
            .ok_or(AuthError::UserNotFound)?;

        if !user.is_active {
            return Err(AuthError::UserInactive);
        }

        Ok(UserContext::from_user(&user))
    }

    /// Verify API key
    pub async fn verify_api_key(&self, api_key: &str) -> Result<UserContext, AuthError> {
        let key_hash = self.hash_api_key(api_key);

        let api_key_record = self
            .database
            .api_keys()
            .find_by_hash(&key_hash)
            .await?
            .ok_or(AuthError::ApiKeyNotFound)?;

        if !api_key_record.is_valid() {
            if api_key_record.expires_at.is_some()
                && api_key_record.expires_at.unwrap() <= Utc::now()
            {
                return Err(AuthError::ApiKeyExpired);
            } else {
                return Err(AuthError::ApiKeyInactive);
            }
        }

        // Update last used timestamp
        self.database
            .api_keys()
            .update_last_used(api_key_record.id)
            .await?;

        // Get associated user if exists
        let user = self
            .database
            .users()
            .find_by_id(api_key_record.user_id)
            .await?;

        let context = UserContext::from_api_key(&api_key_record, user.as_ref())?;

        Ok(context)
    }

    /// Create new API key for user
    #[allow(clippy::too_many_arguments)]
    pub async fn create_api_key(
        &self,
        user_id: Uuid,
        key_name: String,
        permissions: Vec<String>,
        max_budget: Option<f64>,
        rate_limit_rpm: Option<i32>,
        rate_limit_tpm: Option<i32>,
        expires_at: Option<chrono::DateTime<Utc>>,
    ) -> Result<(String, ApiKey), AuthError> {
        // Generate API key
        let api_key = self.generate_api_key();
        let key_hash = self.hash_api_key(&api_key);

        // Create API key record
        let create_api_key = CreateApiKey {
            user_id,
            key_name,
            permissions,
            rate_limit_rpm,
            rate_limit_tpm,
            expires_at,
            allowed_models: None,
            budget_limit: max_budget,
            budget_period: max_budget.map(|_| "total".to_string()),
        };

        let api_key_record = self
            .database
            .api_keys()
            .create(create_api_key, key_hash)
            .await?;

        Ok((api_key, api_key_record))
    }

    /// Create JWT token for SSO user
    ///
    /// This is used when a user authenticates via OIDC or SAML.
    /// If the user doesn't exist in the database, it creates a new user.
    pub async fn create_token_for_sso_user(
        &self,
        subject_id: &str,
        email: Option<String>,
        _name: Option<String>,
        provider: &str,
    ) -> Result<(String, Uuid), AuthError> {
        // Try to find existing user by email if provided
        let user_id = if let Some(ref email_addr) = email {
            if let Some(user) = self.database.users().find_by_email(email_addr).await? {
                user.id
            } else {
                // Create new user for SSO
                let username = email_addr
                    .split('@')
                    .next()
                    .unwrap_or(subject_id)
                    .to_string();
                let password_hash =
                    bcrypt::hash(format!("{}_{}", provider, subject_id), bcrypt::DEFAULT_COST)?;

                let create_user = CreateUser {
                    email: email_addr.clone(),
                    username,
                    password: password_hash,
                    is_admin: Some(false),
                };

                let user = self.database.users().create(create_user).await?;
                user.id
            }
        } else {
            // Generate a UUID from the subject_id for users without email
            Uuid::new_v5(
                &Uuid::NAMESPACE_URL,
                format!("{}:{}", provider, subject_id).as_bytes(),
            )
        };

        let token = self.jwt_service.create_token(user_id)?;

        Ok((token, user_id))
    }

    /// Authenticate request using either JWT token or API key
    pub async fn authenticate_request(
        &self,
        authorization_header: Option<&str>,
    ) -> Result<AuthResult, AuthError> {
        let Some(auth_header) = authorization_header else {
            return Ok(AuthResult::None);
        };

        if let Some(token) = auth_header.strip_prefix("Bearer ") {
            // Try master key first for deterministic admin access.
            // Use constant-time comparison to prevent timing attacks.
            if let Some(ref master_key) = self.master_key {
                if constant_time_eq(master_key.as_bytes(), token.as_bytes()) {
                    return Ok(AuthResult::MasterKey);
                }
            }

            // Try JWT token first
            if let Ok(context) = self.verify_token(token).await {
                // Get user from context
                if let Some(user_id) = context.user_id {
                    let user = self
                        .database
                        .users()
                        .find_by_id(user_id)
                        .await?
                        .ok_or(AuthError::UserNotFound)?;
                    return Ok(AuthResult::User(user));
                }
            }

            // Try API key
            if let Ok(context) = self.verify_api_key(token).await {
                let api_key = self
                    .database
                    .api_keys()
                    .find_by_id(context.api_key_id.unwrap())
                    .await?
                    .ok_or(AuthError::ApiKeyNotFound)?;

                let user = if let Some(user_id) = context.user_id {
                    self.database.users().find_by_id(user_id).await?
                } else {
                    None
                };

                return Ok(AuthResult::ApiKey(api_key, user));
            }

            Ok(AuthResult::Failed("Invalid token or API key".to_string()))
        } else {
            Ok(AuthResult::Failed(
                "Invalid authorization header format".to_string(),
            ))
        }
    }

    /// Authenticate as a stored API key or user, by id, for work the gateway does on
    /// their behalf (batch lines). The caller must already hold the master key. The key
    /// must still be active and unexpired, and the user active, at the time of the call.
    pub async fn authenticate_as(
        &self,
        api_key_id: Option<Uuid>,
        user_id: Option<Uuid>,
    ) -> Result<AuthResult, AuthError> {
        if let Some(key_id) = api_key_id {
            let api_key = self
                .database
                .api_keys()
                .find_by_id(key_id)
                .await?
                .ok_or(AuthError::ApiKeyNotFound)?;
            if !api_key.is_valid() {
                if api_key.expires_at.is_some_and(|at| at <= Utc::now()) {
                    return Err(AuthError::ApiKeyExpired);
                }
                return Err(AuthError::ApiKeyInactive);
            }
            let user = self.database.users().find_by_id(api_key.user_id).await?;
            return Ok(AuthResult::ApiKey(api_key, user));
        }
        if let Some(user_id) = user_id {
            let user = self
                .database
                .users()
                .find_by_id(user_id)
                .await?
                .ok_or(AuthError::UserNotFound)?;
            if !user.is_active {
                return Err(AuthError::UserNotFound);
            }
            return Ok(AuthResult::User(user));
        }
        Ok(AuthResult::MasterKey)
    }

    /// Generate a new API key
    fn generate_api_key(&self) -> String {
        let mut rng = rand::thread_rng();
        let key_bytes: [u8; 32] = rng.gen();
        format!("sk-{}", BASE64.encode(key_bytes))
    }

    /// Hash API key for storage using HMAC-SHA256
    /// This is more secure than plain SHA256 as it binds the hash to the server's secret,
    /// preventing rainbow table attacks even if the database is compromised.
    fn hash_api_key(&self, api_key: &str) -> String {
        let mut mac =
            HmacSha256::new_from_slice(&self.api_key_secret).expect("HMAC accepts any key size");
        mac.update(api_key.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    /// Find a stored API key from its secret value (`sk-...`).
    pub async fn find_api_key_by_value(&self, api_key: &str) -> anyhow::Result<Option<ApiKey>> {
        let hash = self.hash_api_key(api_key);
        self.database.api_keys().find_by_hash(&hash).await
    }

    /// Get JWT service
    pub fn jwt_service(&self) -> &JwtService {
        &self.jwt_service
    }

    /// Validate permissions for endpoint
    pub fn validate_permissions(
        &self,
        context: &UserContext,
        required_permissions: &[super::Permission],
    ) -> Result<(), AuthError> {
        if !context.has_any_permission(required_permissions) {
            return Err(AuthError::InsufficientPermissions);
        }
        Ok(())
    }

    /// Change user password
    pub async fn change_password(
        &self,
        user_id: Uuid,
        old_password: &str,
        new_password: &str,
    ) -> Result<(), AuthError> {
        let user = self
            .database
            .users()
            .find_by_id(user_id)
            .await?
            .ok_or(AuthError::UserNotFound)?;

        if !verify(old_password, &user.password_hash)? {
            return Err(AuthError::InvalidCredentials);
        }

        let new_password_hash = hash(new_password, DEFAULT_COST)?;
        self.database
            .users()
            .update_password(user_id, new_password_hash)
            .await?;

        Ok(())
    }

    /// Revoke API key
    pub async fn revoke_api_key(&self, api_key_id: Uuid) -> Result<(), AuthError> {
        self.database.api_keys().update(api_key_id, false).await?;

        Ok(())
    }

    /// Get user API keys
    pub async fn get_user_api_keys(&self, user_id: Uuid) -> Result<Vec<ApiKey>, AuthError> {
        let api_keys = self.database.api_keys().find_by_user_id(user_id).await?;

        Ok(api_keys)
    }
}
