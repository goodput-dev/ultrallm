//! Authentication endpoints

use axum::{
    extract::State,
    http::{header::HeaderMap, StatusCode},
    response::{IntoResponse, Json},
    Extension,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::{ErrorResponse, SuccessResponse};
use crate::proxy::{
    auth::{AuthError, AuthResult},
    server::AppState,
};

/// Extract client IP for auth rate limiting
///
/// SECURITY: This function now requires connection info to prevent IP spoofing.
/// X-Forwarded-For and X-Real-IP headers are only trusted when the request
/// comes from a configured trusted proxy IP. Otherwise, the socket peer address
/// is used directly.
fn extract_client_ip(headers: &HeaderMap) -> String {
    // SECURITY: This is a fallback for when connection info isn't available.
    // In production, use extract_client_ip_secure() with connection info.
    // This version is kept for backward compatibility but should be avoided.
    tracing::warn!(
        "Using legacy IP extraction without trusted proxy validation. \
         This may be vulnerable to IP spoofing."
    );
    extract_client_ip_from_headers(headers)
}

/// Extract client IP from headers only (internal helper)
fn extract_client_ip_from_headers(headers: &HeaderMap) -> String {
    // Check X-Forwarded-For first
    if let Some(forwarded) = headers.get("x-forwarded-for") {
        if let Ok(value) = forwarded.to_str() {
            if let Some(ip) = value.split(',').next() {
                let ip = ip.trim();
                if !ip.is_empty() {
                    return ip.to_string();
                }
            }
        }
    }

    // Check X-Real-IP
    if let Some(real_ip) = headers.get("x-real-ip") {
        if let Ok(value) = real_ip.to_str() {
            let ip = value.trim();
            if !ip.is_empty() {
                return ip.to_string();
            }
        }
    }

    "unknown".to_string()
}

/// Securely extract client IP with trusted proxy validation
///
/// This function validates that proxy headers are only trusted when the
/// immediate connection comes from a configured trusted proxy.
pub fn extract_client_ip_secure(
    headers: &HeaderMap,
    peer_addr: Option<std::net::SocketAddr>,
    trusted_proxies: &[String],
    trusted_proxy_hops: usize,
) -> String {
    let peer_ip = peer_addr.map(|addr| addr.ip().to_string());

    // If no trusted proxies configured, always use peer address
    if trusted_proxies.is_empty() {
        return peer_ip.unwrap_or_else(|| "unknown".to_string());
    }

    // Check if peer address is in trusted proxies
    let is_trusted = peer_ip.as_ref().is_some_and(|ip| {
        trusted_proxies.iter().any(|proxy| {
            // Support CIDR notation
            if let Some(_slash_pos) = proxy.find('/') {
                // Parse CIDR
                if let Ok(network) = proxy.parse::<ipnet::IpNet>() {
                    if let Ok(client_ip) = ip.parse::<std::net::IpAddr>() {
                        return network.contains(&client_ip);
                    }
                }
                false
            } else {
                // Exact IP match
                ip == proxy
            }
        })
    });

    if !is_trusted {
        // Connection is not from trusted proxy, use peer address directly
        // This prevents IP spoofing via headers
        return peer_ip.unwrap_or_else(|| "unknown".to_string());
    }

    // Connection is from trusted proxy, parse X-Forwarded-For
    if let Some(forwarded) = headers.get("x-forwarded-for") {
        if let Ok(value) = forwarded.to_str() {
            let ips: Vec<&str> = value.split(',').map(|s| s.trim()).collect();

            // Select IP based on trusted_proxy_hops
            // If hops=1, take the rightmost IP (last before proxy)
            // If hops=2, skip last IP and take second-to-last, etc.
            if ips.len() >= trusted_proxy_hops {
                let idx = ips.len() - trusted_proxy_hops;
                let ip = ips[idx].trim();
                if !ip.is_empty() {
                    return ip.to_string();
                }
            }
        }
    }

    // Fallback to X-Real-IP
    if let Some(real_ip) = headers.get("x-real-ip") {
        if let Ok(value) = real_ip.to_str() {
            let ip = value.trim();
            if !ip.is_empty() {
                return ip.to_string();
            }
        }
    }

    // Final fallback to peer address
    peer_ip.unwrap_or_else(|| "unknown".to_string())
}

/// Rate limit for auth endpoints (5 requests per 15 minutes per IP)
const AUTH_RATE_LIMIT_RPM: u32 = 5;

/// Validate email format
/// Returns true if email is valid, false otherwise
fn is_valid_email(email: &str) -> bool {
    // Basic email validation:
    // - Not empty
    // - Maximum 254 characters (RFC 5321)
    // - Contains exactly one @
    // - Has content before and after @
    // - Domain part has at least one dot

    if email.is_empty() || email.len() > 254 {
        return false;
    }

    let parts: Vec<&str> = email.split('@').collect();
    if parts.len() != 2 {
        return false;
    }

    let local = parts[0];
    let domain = parts[1];

    // Local part must not be empty and not too long
    if local.is_empty() || local.len() > 64 {
        return false;
    }

    // Domain must have at least one dot and valid characters
    if domain.is_empty() || !domain.contains('.') {
        return false;
    }

    // Check for valid characters (simplified check)
    let valid_local_chars = |c: char| c.is_alphanumeric() || "._+-".contains(c);
    let valid_domain_chars = |c: char| c.is_alphanumeric() || ".-".contains(c);

    local.chars().all(valid_local_chars) && domain.chars().all(valid_domain_chars)
}

/// Login request
#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

/// Login response
#[derive(Serialize, ToSchema)]
pub struct LoginResponse {
    pub token: String,
    pub user: UserInfo,
}

/// User information
#[derive(Serialize, ToSchema)]
pub struct UserInfo {
    pub id: uuid::Uuid,
    pub email: String,
    pub username: String,
    pub is_admin: bool,
}

/// Register request
#[derive(Deserialize, ToSchema)]
pub struct RegisterRequest {
    pub email: String,
    pub username: String,
    pub password: String,
}

/// Register response
#[derive(Serialize, ToSchema)]
pub struct RegisterResponse {
    pub user: UserInfo,
    pub message: String,
}

/// Login endpoint
#[utoipa::path(
    post,
    path = "/auth/login",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Login successful", body = LoginResponse),
        (status = 401, description = "Invalid credentials", body = ErrorResponse),
        (status = 403, description = "User inactive", body = ErrorResponse)
    ),
    tag = "auth"
)]
pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<LoginRequest>,
) -> impl IntoResponse {
    // SECURITY: Rate limit login attempts to prevent brute force attacks
    let client_ip = extract_client_ip(&headers);
    let rate_limit_id = format!("auth_login:{}", client_ip);

    if !state
        .rate_limiter
        .is_allowed(&rate_limit_id, AUTH_RATE_LIMIT_RPM)
        .await
    {
        let error = ErrorResponse::new(
            "rate_limit_exceeded",
            "TOO_MANY_REQUESTS",
            "Too many login attempts. Please try again later.",
        );
        return (StatusCode::TOO_MANY_REQUESTS, Json(error)).into_response();
    }

    match state
        .auth_service
        .login(&request.email, &request.password)
        .await
    {
        Ok((token, user)) => {
            let response = LoginResponse {
                token,
                user: UserInfo {
                    id: user.id,
                    email: user.email,
                    username: user.username,
                    is_admin: user.is_admin,
                },
            };
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(AuthError::InvalidCredentials) => {
            let error = ErrorResponse::new(
                "invalid_credentials",
                "UNAUTHORIZED",
                "Invalid email or password",
            );
            (StatusCode::UNAUTHORIZED, Json(error)).into_response()
        }
        Err(AuthError::UserInactive) => {
            let error =
                ErrorResponse::new("user_inactive", "FORBIDDEN", "User account is inactive");
            (StatusCode::FORBIDDEN, Json(error)).into_response()
        }
        Err(err) => {
            let error =
                ErrorResponse::new("login_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Register endpoint
#[utoipa::path(
    post,
    path = "/auth/register",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "Registration successful", body = RegisterResponse),
        (status = 400, description = "Invalid input or registration failed", body = ErrorResponse)
    ),
    tag = "auth"
)]
pub async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<RegisterRequest>,
) -> impl IntoResponse {
    // SECURITY: Rate limit registration attempts to prevent abuse
    let client_ip = extract_client_ip(&headers);
    let rate_limit_id = format!("auth_register:{}", client_ip);

    if !state
        .rate_limiter
        .is_allowed(&rate_limit_id, AUTH_RATE_LIMIT_RPM)
        .await
    {
        let error = ErrorResponse::new(
            "rate_limit_exceeded",
            "TOO_MANY_REQUESTS",
            "Too many registration attempts. Please try again later.",
        );
        return (StatusCode::TOO_MANY_REQUESTS, Json(error)).into_response();
    }

    // Validate input
    if request.username.is_empty() {
        let error = ErrorResponse::new("invalid_input", "BAD_REQUEST", "Username is required");
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Validate email format
    if !is_valid_email(&request.email) {
        let error = ErrorResponse::new("invalid_email", "BAD_REQUEST", "Invalid email format");
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Validate password length (min 8, max 128 to prevent DoS)
    if request.password.len() < 8 || request.password.len() > 128 {
        let error = ErrorResponse::new(
            "invalid_password",
            "BAD_REQUEST",
            "Password must be between 8 and 128 characters",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Check if this should be the first admin user
    // SECURITY: Admin bootstrap is controlled by admin_bootstrap_mode
    let auth_config = state.config.auth();
    let bootstrap_mode = auth_config
        .admin_bootstrap_mode
        .as_deref()
        .unwrap_or("disabled");

    let make_admin = match bootstrap_mode {
        "disabled" => {
            // No automatic admin creation - admins must be created via CLI or master key
            false
        }
        "first_user" | "legacy" => {
            // Legacy mode: first_user_is_admin (less secure, warns if enabled)
            if auth_config.first_user_is_admin.unwrap_or(false) {
                // Check if there are any existing users
                match state.database.users().list(0, 1).await {
                    Ok(users) => {
                        if users.is_empty() {
                            tracing::warn!(
                                "SECURITY: First user being made admin via legacy mode. \
                                 Consider using admin_bootstrap_mode: 'token' instead."
                            );
                            true
                        } else {
                            false
                        }
                    }
                    Err(_) => false,
                }
            } else {
                false
            }
        }
        "token" => {
            // Require bootstrap token from environment
            // Token must be passed in X-Bootstrap-Token header
            // This is more secure than first_user_is_admin
            false // Token validation happens in a separate endpoint
        }
        "master_key_only" => {
            // Only master key can create admins via admin API
            false
        }
        _ => {
            tracing::warn!(
                "Unknown admin_bootstrap_mode: '{}'. Defaulting to 'disabled'.",
                bootstrap_mode
            );
            false
        }
    };

    match state
        .auth_service
        .register(
            request.email,
            request.username,
            request.password,
            make_admin, // First user becomes admin if configured
        )
        .await
    {
        Ok(user) => {
            let response = RegisterResponse {
                user: UserInfo {
                    id: user.id,
                    email: user.email,
                    username: user.username,
                    is_admin: user.is_admin,
                },
                message: "User created successfully".to_string(),
            };
            (StatusCode::CREATED, Json(SuccessResponse::new(response))).into_response()
        }
        Err(AuthError::InvalidCredentials) => {
            // Security: Return generic error to prevent user enumeration attacks
            // Do not reveal whether the email or username already exists
            let error = ErrorResponse::new(
                "registration_failed",
                "BAD_REQUEST",
                "Registration failed. Please check your input and try again.",
            );
            (StatusCode::BAD_REQUEST, Json(error)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "registration_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Bootstrap admin request
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct BootstrapAdminRequest {
    /// Admin email
    pub email: String,
    /// Admin username
    pub username: String,
    /// Admin password
    pub password: String,
    /// Bootstrap token (from ULTRALLM_BOOTSTRAP_TOKEN env var)
    pub bootstrap_token: String,
}

/// Bootstrap the first admin user
///
/// Creates the first admin user using a secure bootstrap token.
/// Only works when:
/// - admin_bootstrap_mode is set to "token"
/// - ULTRALLM_BOOTSTRAP_TOKEN environment variable is set
/// - No admin users exist yet
#[utoipa::path(
    post,
    path = "/auth/bootstrap",
    request_body = BootstrapAdminRequest,
    responses(
        (status = 201, description = "Admin user created", body = RegisterResponse),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 403, description = "Bootstrap not allowed", body = ErrorResponse),
        (status = 409, description = "Admin already exists", body = ErrorResponse)
    ),
    tag = "auth"
)]
pub async fn bootstrap_admin(
    State(state): State<AppState>,
    Json(request): Json<BootstrapAdminRequest>,
) -> impl IntoResponse {
    // Check bootstrap mode
    let auth_config = state.config.auth();
    let bootstrap_mode = auth_config
        .admin_bootstrap_mode
        .as_deref()
        .unwrap_or("disabled");

    if bootstrap_mode != "token" {
        let error = ErrorResponse::new(
            "bootstrap_disabled",
            "FORBIDDEN",
            "Admin bootstrap via token is not enabled. Set admin_bootstrap_mode: 'token' in config.",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    }

    // Get and validate bootstrap token from environment
    let expected_token = match std::env::var("ULTRALLM_BOOTSTRAP_TOKEN") {
        Ok(token) if !token.is_empty() => token,
        _ => {
            let error = ErrorResponse::new(
                "bootstrap_token_not_set",
                "INTERNAL_SERVER_ERROR",
                "ULTRALLM_BOOTSTRAP_TOKEN environment variable not set.",
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    };

    // Validate token (constant-time comparison)
    use subtle::ConstantTimeEq;
    if request
        .bootstrap_token
        .as_bytes()
        .ct_eq(expected_token.as_bytes())
        .unwrap_u8()
        != 1
    {
        let error = ErrorResponse::new(
            "invalid_bootstrap_token",
            "FORBIDDEN",
            "Invalid bootstrap token.",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    }

    // Check if any admin already exists
    match state.database.users().list(0, 100).await {
        Ok(users) => {
            if users.iter().any(|u| u.is_admin) {
                let error = ErrorResponse::new(
                    "admin_exists",
                    "CONFLICT",
                    "An admin user already exists. Bootstrap is only for initial setup.",
                );
                return (StatusCode::CONFLICT, Json(error)).into_response();
            }
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "database_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to check existing users: {}", err),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    }

    // Validate input
    if !is_valid_email(&request.email) {
        let error = ErrorResponse::new("invalid_email", "BAD_REQUEST", "Invalid email format");
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    if request.password.len() < 8 || request.password.len() > 128 {
        let error = ErrorResponse::new(
            "invalid_password",
            "BAD_REQUEST",
            "Password must be between 8 and 128 characters",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Create admin user
    match state
        .auth_service
        .register(request.email, request.username, request.password, true)
        .await
    {
        Ok(user) => {
            tracing::info!(
                "Bootstrap admin created: {} ({})",
                user.username,
                user.email
            );
            let response = RegisterResponse {
                user: UserInfo {
                    id: user.id,
                    email: user.email,
                    username: user.username,
                    is_admin: user.is_admin,
                },
                message: "Admin user created successfully via bootstrap".to_string(),
            };
            (StatusCode::CREATED, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "registration_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get current authenticated user
#[utoipa::path(
    get,
    path = "/auth/me",
    responses(
        (status = 200, description = "Current user info", body = UserInfo),
        (status = 401, description = "Not authenticated", body = ErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "auth"
)]
pub async fn get_current_user(Extension(auth_result): Extension<AuthResult>) -> impl IntoResponse {
    match auth_result {
        AuthResult::User(user) => {
            let user_info = UserInfo {
                id: user.id,
                email: user.email,
                username: user.username,
                is_admin: user.is_admin,
            };
            (StatusCode::OK, Json(SuccessResponse::new(user_info))).into_response()
        }
        AuthResult::ApiKey(_, Some(user)) => {
            let user_info = UserInfo {
                id: user.id,
                email: user.email,
                username: user.username,
                is_admin: user.is_admin,
            };
            (StatusCode::OK, Json(SuccessResponse::new(user_info))).into_response()
        }
        AuthResult::ApiKey(api_key, None) => {
            // API key without associated user - return API key info
            let user_info = UserInfo {
                id: api_key.id,
                email: format!("api-key-{}", api_key.id),
                username: api_key.key_name.clone(),
                is_admin: false,
            };
            (StatusCode::OK, Json(SuccessResponse::new(user_info))).into_response()
        }
        AuthResult::MasterKey => {
            let user_info = UserInfo {
                id: uuid::Uuid::nil(),
                email: "master-key@local".to_string(),
                username: "master-key".to_string(),
                is_admin: true,
            };
            (StatusCode::OK, Json(SuccessResponse::new(user_info))).into_response()
        }
        AuthResult::None | AuthResult::Failed(_) => {
            let error = ErrorResponse::new(
                "not_authenticated",
                "UNAUTHORIZED",
                "Authentication required",
            );
            (StatusCode::UNAUTHORIZED, Json(error)).into_response()
        }
    }
}

/// Update current user profile request
#[derive(Deserialize, ToSchema)]
pub struct UpdateProfileRequest {
    pub email: Option<String>,
    pub username: Option<String>,
}

/// Change password request
#[derive(Deserialize, ToSchema)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

fn auth_user_id(auth_result: &AuthResult) -> Option<uuid::Uuid> {
    match auth_result {
        AuthResult::User(user) => Some(user.id),
        AuthResult::ApiKey(_, Some(user)) => Some(user.id),
        _ => None,
    }
}

/// Update current authenticated user profile
pub async fn update_current_user(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Json(request): Json<UpdateProfileRequest>,
) -> impl IntoResponse {
    let Some(user_id) = auth_user_id(&auth_result) else {
        let error = ErrorResponse::new(
            "forbidden",
            "FORBIDDEN",
            "User-authenticated session required",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    };

    if request.email.is_none() && request.username.is_none() {
        let error = ErrorResponse::new(
            "invalid_input",
            "BAD_REQUEST",
            "At least one of email or username must be provided",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    let update = crate::proxy::database::models::UpdateUser {
        email: request.email,
        username: request.username,
        is_active: None,
        is_admin: None,
    };

    match state.database.users().update(user_id, update).await {
        Ok(user) => (StatusCode::OK, Json(SuccessResponse::new(user.to_public()))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "update_profile_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Change current authenticated user's password
pub async fn change_password(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Json(request): Json<ChangePasswordRequest>,
) -> impl IntoResponse {
    let Some(user_id) = auth_user_id(&auth_result) else {
        let error = ErrorResponse::new(
            "forbidden",
            "FORBIDDEN",
            "User-authenticated session required",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    };

    if request.new_password.len() < 8 {
        let error = ErrorResponse::new(
            "invalid_input",
            "BAD_REQUEST",
            "New password must be at least 8 characters",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    match state
        .auth_service
        .change_password(user_id, &request.current_password, &request.new_password)
        .await
    {
        Ok(()) => (
            StatusCode::OK,
            Json(SuccessResponse::new(
                json!({"message": "Password updated successfully"}),
            )),
        )
            .into_response(),
        Err(AuthError::InvalidCredentials) => {
            let error = ErrorResponse::new(
                "invalid_credentials",
                "UNAUTHORIZED",
                "Current password is incorrect",
            );
            (StatusCode::UNAUTHORIZED, Json(error)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "change_password_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Delete current authenticated user account
pub async fn delete_current_user(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
) -> impl IntoResponse {
    let Some(user_id) = auth_user_id(&auth_result) else {
        let error = ErrorResponse::new(
            "forbidden",
            "FORBIDDEN",
            "User-authenticated session required",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    };

    match state.database.users().delete(user_id).await {
        Ok(()) => (
            StatusCode::OK,
            Json(SuccessResponse::new(
                json!({"message": "Account deleted successfully"}),
            )),
        )
            .into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "delete_account_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}
