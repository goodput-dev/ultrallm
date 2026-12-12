//! Error handling for UltraLLM

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use thiserror::Error;

/// Custom error type for UltraLLM
#[derive(Error, Debug)]
pub enum AppError {
    /// Configuration error
    #[error("Configuration error: {0}")]
    ConfigError(String),

    /// Model not found error
    #[error("Model not found: {0}")]
    ModelNotFound(String),

    /// Rate limit exceeded error
    #[error("Rate limit exceeded for model: {0}")]
    RateLimitExceeded(String),

    /// Authentication error
    #[error("Authentication failed")]
    AuthenticationFailed,

    /// Provider error
    #[error("Provider error: {0}")]
    ProviderError(String),

    /// Database error
    #[error("Database error: {0}")]
    DatabaseError(String),

    /// Not found error
    #[error("Not found: {0}")]
    NotFound(String),
}

/// Error response format
#[derive(Serialize)]
pub struct ErrorResponse {
    /// Error message
    pub message: String,
    /// Error type
    #[serde(rename = "type")]
    pub error_type: String,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, error_message) = match self {
            AppError::ConfigError(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
            AppError::ModelNotFound(msg) => (StatusCode::NOT_FOUND, msg),
            AppError::RateLimitExceeded(msg) => (StatusCode::TOO_MANY_REQUESTS, msg),
            AppError::AuthenticationFailed => (
                StatusCode::UNAUTHORIZED,
                "Authentication failed".to_string(),
            ),
            AppError::ProviderError(msg) => (StatusCode::BAD_GATEWAY, msg),
            AppError::DatabaseError(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg),
            AppError::NotFound(msg) => (StatusCode::NOT_FOUND, msg),
        };

        let error_response = ErrorResponse {
            message: error_message,
            error_type: "error".to_string(),
        };

        (status, Json(error_response)).into_response()
    }
}

impl From<anyhow::Error> for AppError {
    fn from(error: anyhow::Error) -> Self {
        // Check if the underlying error is a ProviderError for proper status mapping
        if let Some(provider_err) = error.downcast_ref::<crate::providers::error::ProviderError>() {
            return AppError::from(provider_err);
        }
        AppError::ProviderError(error.to_string())
    }
}

impl From<&crate::providers::error::ProviderError> for AppError {
    fn from(err: &crate::providers::error::ProviderError) -> Self {
        use crate::providers::error::ProviderError;
        match err {
            ProviderError::AuthFailed(msg) => AppError::ProviderError(msg.clone()),
            ProviderError::RateLimited { provider, .. } => {
                AppError::RateLimitExceeded(format!("Rate limited by provider: {}", provider))
            }
            ProviderError::ModelNotFound(msg) => AppError::ModelNotFound(msg.clone()),
            ProviderError::Unavailable(msg) => AppError::ProviderError(msg.clone()),
            ProviderError::Unsupported(msg) => AppError::ProviderError(msg.clone()),
            _ => AppError::ProviderError(err.to_string()),
        }
    }
}

impl From<crate::providers::error::ProviderError> for AppError {
    fn from(err: crate::providers::error::ProviderError) -> Self {
        AppError::from(&err)
    }
}
