//! Typed error types for LLM provider operations
//!
//! Provides structured error types that map to appropriate HTTP status codes,
//! replacing the blanket `anyhow::Result` that collapsed all provider errors
//! into generic 500 responses.

use std::fmt;

/// Errors returned by LLM provider operations.
///
/// Each variant maps to a specific HTTP status code when bridged to `AppError`,
/// enabling accurate error responses to API clients.
#[derive(Debug)]
pub enum ProviderError {
    /// Provider rejected the API key or auth token (HTTP 401)
    AuthFailed(String),

    /// Provider rate-limited the request (HTTP 429)
    RateLimited {
        provider: String,
        retry_after: Option<u64>,
    },

    /// Requested model does not exist at the provider (HTTP 404)
    ModelNotFound(String),

    /// Request payload exceeds provider limits (HTTP 413)
    RequestTooLarge(String),

    /// Provider returned an API error (HTTP 502)
    ApiError {
        provider: String,
        status: u16,
        message: String,
    },

    /// Network-level failure communicating with provider (HTTP 502)
    NetworkError(String),

    /// Failed to parse provider response (HTTP 502)
    ParseError(String),

    /// Provider is temporarily unavailable (HTTP 503)
    Unavailable(String),

    /// Requested capability is not supported by this provider (HTTP 501)
    Unsupported(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AuthFailed(msg) => write!(f, "Authentication failed: {}", msg),
            Self::RateLimited {
                provider,
                retry_after,
            } => {
                write!(f, "Rate limited by {}", provider)?;
                if let Some(secs) = retry_after {
                    write!(f, " (retry after {}s)", secs)?;
                }
                Ok(())
            }
            Self::ModelNotFound(msg) => write!(f, "Model not found: {}", msg),
            Self::RequestTooLarge(msg) => write!(f, "Request too large: {}", msg),
            Self::ApiError {
                provider,
                status,
                message,
            } => {
                write!(f, "{} API error {}: {}", provider, status, message)
            }
            Self::NetworkError(msg) => write!(f, "Network error: {}", msg),
            Self::ParseError(msg) => write!(f, "Response parse error: {}", msg),
            Self::Unavailable(msg) => write!(f, "Provider unavailable: {}", msg),
            Self::Unsupported(msg) => write!(f, "Not supported: {}", msg),
        }
    }
}

impl std::error::Error for ProviderError {}

impl ProviderError {
    /// Create a ProviderError from an HTTP status code and error body.
    ///
    /// Maps common HTTP status codes to the appropriate error variant.
    pub fn from_status(provider: &str, status: u16, message: String) -> Self {
        match status {
            401 => Self::AuthFailed(format!("{}: {}", provider, message)),
            403 => Self::AuthFailed(format!("{} forbidden: {}", provider, message)),
            404 => Self::ModelNotFound(format!("{}: {}", provider, message)),
            413 => Self::RequestTooLarge(format!("{}: {}", provider, message)),
            429 => Self::RateLimited {
                provider: provider.to_string(),
                retry_after: None,
            },
            503 => Self::Unavailable(format!("{}: {}", provider, message)),
            _ => Self::ApiError {
                provider: provider.to_string(),
                status,
                message,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_status_401() {
        let err = ProviderError::from_status("openai", 401, "Invalid API key".into());
        assert!(matches!(err, ProviderError::AuthFailed(_)));
        assert!(err.to_string().contains("openai"));
    }

    #[test]
    fn test_from_status_429() {
        let err = ProviderError::from_status("groq", 429, "Too many requests".into());
        assert!(matches!(err, ProviderError::RateLimited { .. }));
    }

    #[test]
    fn test_from_status_404() {
        let err = ProviderError::from_status("anthropic", 404, "Model not found".into());
        assert!(matches!(err, ProviderError::ModelNotFound(_)));
    }

    #[test]
    fn test_from_status_generic() {
        let err = ProviderError::from_status("openai", 500, "Internal error".into());
        assert!(matches!(err, ProviderError::ApiError { status: 500, .. }));
    }

    #[test]
    fn test_display() {
        let err = ProviderError::RateLimited {
            provider: "groq".into(),
            retry_after: Some(30),
        };
        assert_eq!(err.to_string(), "Rate limited by groq (retry after 30s)");
    }

    #[test]
    fn test_into_anyhow() {
        let err = ProviderError::Unsupported("embeddings".into());
        let anyhow_err = anyhow::Error::new(err);
        assert!(anyhow_err.to_string().contains("Not supported"));
    }
}
