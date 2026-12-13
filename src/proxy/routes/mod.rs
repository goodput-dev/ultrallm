//! HTTP route handlers

pub mod admin;
pub mod audio;
pub mod audit;
pub mod auth;
pub mod batches;
pub mod budgets;
pub mod cache;
pub mod feedback;
pub mod files;
pub mod guardrails;
pub mod health;
pub mod images;
pub mod litellm_management;
pub mod llm;
pub mod llm_integrated;
pub mod llm_pipeline;
pub mod metrics;
pub mod model_info;
pub mod organizations;
pub mod passthrough;
pub mod spend;
pub mod sso;
pub mod teams;
pub mod webhooks;

use crate::proxy::auth::{AuthResult, Permission, UserContext};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Json},
};

#[allow(dead_code)]
fn _assert_auth_result_send_sync() {
    fn assert_traits<T: Send + Sync>() {}
    assert_traits::<AuthResult>();
}

// Re-export request/response types
pub use llm::ChatCompletionRequest;

/// Standard error response
#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct ErrorResponse {
    pub error: OpenAIError,
}

/// OpenAI-compatible error details
#[derive(serde::Serialize, utoipa::ToSchema)]
pub struct OpenAIError {
    pub message: String,
    #[serde(rename = "type")]
    pub error_type: String,
    pub param: Option<String>,
    pub code: Option<String>,
}

impl ErrorResponse {
    pub fn new(
        error: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let error = error.into();
        let code = code.into();
        Self {
            error: OpenAIError {
                message: message.into(),
                error_type: map_error_type(&error),
                param: None,
                code: if looks_like_http_status_code(&code) {
                    None
                } else {
                    Some(code)
                },
            },
        }
    }
}

fn looks_like_http_status_code(code: &str) -> bool {
    if code.parse::<u16>().is_ok() {
        return true;
    }

    matches!(
        code,
        "BAD_REQUEST"
            | "UNAUTHORIZED"
            | "FORBIDDEN"
            | "NOT_FOUND"
            | "PAYLOAD_TOO_LARGE"
            | "TOO_MANY_REQUESTS"
            | "INTERNAL_SERVER_ERROR"
            | "NOT_IMPLEMENTED"
            | "PAYMENT_REQUIRED"
            | "SERVICE_UNAVAILABLE"
            | "GATEWAY_TIMEOUT"
            | "CONFLICT"
    )
}

fn map_error_type(error: &str) -> String {
    let normalized = error.to_ascii_lowercase();
    if normalized.contains("auth") || normalized.contains("unauthorized") {
        return "authentication_error".to_string();
    }
    if normalized.contains("permission") || normalized.contains("forbidden") {
        return "permission_error".to_string();
    }
    if normalized.contains("rate_limit") || normalized.contains("too_many_requests") {
        return "rate_limit_error".to_string();
    }
    if normalized.contains("not_found") {
        return "not_found_error".to_string();
    }
    "invalid_request_error".to_string()
}

/// Standard success response
#[derive(serde::Serialize)]
pub struct SuccessResponse<T> {
    pub success: bool,
    pub data: T,
}

impl<T> SuccessResponse<T> {
    pub fn new(data: T) -> Self {
        Self {
            success: true,
            data,
        }
    }
}

/// Wrapper for anyhow::Error to implement IntoResponse
pub struct AppError(anyhow::Error);

impl From<anyhow::Error> for AppError {
    fn from(err: anyhow::Error) -> Self {
        AppError(err)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        let error_response = ErrorResponse::new(
            "internal_error",
            "INTERNAL_SERVER_ERROR",
            self.0.to_string(),
        );

        (StatusCode::INTERNAL_SERVER_ERROR, Json(error_response)).into_response()
    }
}

/// Ensure the authenticated context has the required permissions
pub fn require_permissions(
    auth_result: &AuthResult,
    permissions: &[Permission],
) -> Result<UserContext, (StatusCode, Json<ErrorResponse>)> {
    fn unauthorized(message: &str) -> (StatusCode, Json<ErrorResponse>) {
        let error = ErrorResponse::new("unauthorized", "UNAUTHORIZED", message.to_string());
        (StatusCode::UNAUTHORIZED, Json(error))
    }

    fn forbidden() -> (StatusCode, Json<ErrorResponse>) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Insufficient permissions for this operation",
        );
        (StatusCode::FORBIDDEN, Json(error))
    }

    let context = match auth_result {
        AuthResult::User(user) => UserContext::from_user(user),
        AuthResult::ApiKey(api_key, user) => UserContext::from_api_key(api_key, user.as_ref())
            .map_err(|_| unauthorized("Invalid API key"))?,
        AuthResult::MasterKey => UserContext::from_master_key(),
        AuthResult::None => return Err(unauthorized("Authentication required")),
        AuthResult::Failed(message) => return Err(unauthorized(message)),
    };

    if permissions.is_empty() || permissions.iter().all(|p| context.has_permission(p)) {
        Ok(context)
    } else {
        Err(forbidden())
    }
}
