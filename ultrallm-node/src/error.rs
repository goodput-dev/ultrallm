//! Error types and conversion for Node.js
//!
//! Provides custom error classes that can be caught in JavaScript:
//! - ProviderError: Base error for provider-related issues
//! - AuthenticationError: Invalid API key or unauthorized (401)
//! - RateLimitError: Rate limit exceeded (429)
//! - ModelNotFoundError: Unknown model requested

use napi::bindgen_prelude::*;
use napi_derive::napi;

/// Error type enumeration for categorizing errors
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorType {
    Provider,
    Authentication,
    RateLimit,
    ModelNotFound,
}

impl ErrorType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorType::Provider => "ProviderError",
            ErrorType::Authentication => "AuthenticationError",
            ErrorType::RateLimit => "RateLimitError",
            ErrorType::ModelNotFound => "ModelNotFoundError",
        }
    }
}

/// Detect error type from error message
pub fn detect_error_type(msg: &str) -> ErrorType {
    let msg_lower = msg.to_lowercase();

    if msg_lower.contains("401")
        || msg_lower.contains("unauthorized")
        || msg_lower.contains("authentication")
        || msg_lower.contains("invalid api key")
        || msg_lower.contains("invalid_api_key")
    {
        ErrorType::Authentication
    } else if msg_lower.contains("429")
        || msg_lower.contains("rate limit")
        || msg_lower.contains("rate_limit")
        || msg_lower.contains("too many requests")
    {
        ErrorType::RateLimit
    } else if msg_lower.contains("model not found")
        || msg_lower.contains("unknown model")
        || msg_lower.contains("model_not_found")
        || msg_lower.contains("invalid model")
    {
        ErrorType::ModelNotFound
    } else {
        ErrorType::Provider
    }
}

/// Base provider error class
#[napi]
pub struct ProviderError {
    /// Error message
    pub message: String,
    /// Error code (e.g., "authentication_error", "rate_limit_error")
    pub code: String,
    /// HTTP status code if available
    pub status: Option<u32>,
    /// Provider name if known
    pub provider: Option<String>,
}

#[napi]
impl ProviderError {
    #[napi(constructor)]
    pub fn new(
        message: String,
        code: Option<String>,
        status: Option<u32>,
        provider: Option<String>,
    ) -> Self {
        Self {
            message,
            code: code.unwrap_or_else(|| "provider_error".to_string()),
            status,
            provider,
        }
    }

    #[napi(getter)]
    pub fn name(&self) -> String {
        "ProviderError".to_string()
    }

    #[napi(getter)]
    pub fn get_message(&self) -> String {
        self.message.clone()
    }

    #[napi(getter)]
    pub fn get_code(&self) -> String {
        self.code.clone()
    }

    #[napi(getter)]
    pub fn get_status(&self) -> Option<u32> {
        self.status
    }

    #[napi(getter)]
    pub fn get_provider(&self) -> Option<String> {
        self.provider.clone()
    }

    #[napi]
    pub fn to_string(&self) -> String {
        format!("ProviderError: {}", self.message)
    }
}

/// Authentication error - thrown when API key is invalid or missing
#[napi]
pub struct AuthenticationError {
    pub message: String,
    pub provider: Option<String>,
}

#[napi]
impl AuthenticationError {
    #[napi(constructor)]
    pub fn new(message: String, provider: Option<String>) -> Self {
        Self { message, provider }
    }

    #[napi(getter)]
    pub fn name(&self) -> String {
        "AuthenticationError".to_string()
    }

    #[napi(getter)]
    pub fn code(&self) -> String {
        "authentication_error".to_string()
    }

    #[napi(getter)]
    pub fn status(&self) -> u32 {
        401
    }

    #[napi(getter)]
    pub fn get_message(&self) -> String {
        self.message.clone()
    }

    #[napi(getter)]
    pub fn get_provider(&self) -> Option<String> {
        self.provider.clone()
    }

    #[napi]
    pub fn to_string(&self) -> String {
        format!("AuthenticationError: {}", self.message)
    }
}

/// Rate limit error - thrown when API rate limit is exceeded
#[napi]
pub struct RateLimitError {
    pub message: String,
    pub provider: Option<String>,
    /// Retry after seconds if provided by the API
    pub retry_after: Option<u32>,
}

#[napi]
impl RateLimitError {
    #[napi(constructor)]
    pub fn new(message: String, provider: Option<String>, retry_after: Option<u32>) -> Self {
        Self {
            message,
            provider,
            retry_after,
        }
    }

    #[napi(getter)]
    pub fn name(&self) -> String {
        "RateLimitError".to_string()
    }

    #[napi(getter)]
    pub fn code(&self) -> String {
        "rate_limit_error".to_string()
    }

    #[napi(getter)]
    pub fn status(&self) -> u32 {
        429
    }

    #[napi(getter)]
    pub fn get_message(&self) -> String {
        self.message.clone()
    }

    #[napi(getter)]
    pub fn get_provider(&self) -> Option<String> {
        self.provider.clone()
    }

    #[napi(getter)]
    pub fn get_retry_after(&self) -> Option<u32> {
        self.retry_after
    }

    #[napi]
    pub fn to_string(&self) -> String {
        format!("RateLimitError: {}", self.message)
    }
}

/// Model not found error - thrown when requested model doesn't exist
#[napi]
pub struct ModelNotFoundError {
    pub message: String,
    pub model: Option<String>,
    pub provider: Option<String>,
}

#[napi]
impl ModelNotFoundError {
    #[napi(constructor)]
    pub fn new(message: String, model: Option<String>, provider: Option<String>) -> Self {
        Self {
            message,
            model,
            provider,
        }
    }

    #[napi(getter)]
    pub fn name(&self) -> String {
        "ModelNotFoundError".to_string()
    }

    #[napi(getter)]
    pub fn code(&self) -> String {
        "model_not_found".to_string()
    }

    #[napi(getter)]
    pub fn status(&self) -> u32 {
        404
    }

    #[napi(getter)]
    pub fn get_message(&self) -> String {
        self.message.clone()
    }

    #[napi(getter)]
    pub fn get_model(&self) -> Option<String> {
        self.model.clone()
    }

    #[napi(getter)]
    pub fn get_provider(&self) -> Option<String> {
        self.provider.clone()
    }

    #[napi]
    pub fn to_string(&self) -> String {
        format!("ModelNotFoundError: {}", self.message)
    }
}

/// Convert anyhow::Error to napi::Error with appropriate error type prefix
pub fn anyhow_to_napi_err(err: anyhow::Error) -> napi::Error {
    let msg = err.to_string();
    let error_type = detect_error_type(&msg);
    napi::Error::new(
        Status::GenericFailure,
        format!("{}: {}", error_type.as_str(), msg),
    )
}

/// Convert a Result<T, anyhow::Error> to napi::Result<T>
pub fn into_napi_result<T>(result: anyhow::Result<T>) -> napi::Result<T> {
    result.map_err(anyhow_to_napi_err)
}

/// Check if an error is an authentication error
#[napi]
pub fn is_authentication_error(error_message: String) -> bool {
    detect_error_type(&error_message) == ErrorType::Authentication
}

/// Check if an error is a rate limit error
#[napi]
pub fn is_rate_limit_error(error_message: String) -> bool {
    detect_error_type(&error_message) == ErrorType::RateLimit
}

/// Check if an error is a model not found error
#[napi]
pub fn is_model_not_found_error(error_message: String) -> bool {
    detect_error_type(&error_message) == ErrorType::ModelNotFound
}
