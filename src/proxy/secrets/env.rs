//! Environment variable secret provider
//!
//! Retrieves secrets from environment variables.
//! This is the simplest provider and serves as a fallback.

use super::{Secret, SecretProvider};
use anyhow::Result;
use async_trait::async_trait;

/// Environment variable secret provider
pub struct EnvSecretProvider;

impl EnvSecretProvider {
    /// Create a new environment variable provider
    pub fn new() -> Self {
        Self
    }
}

impl Default for EnvSecretProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SecretProvider for EnvSecretProvider {
    async fn get_secret(&self, key: &str) -> Result<Option<Secret>> {
        match std::env::var(key) {
            Ok(value) => {
                tracing::debug!("Retrieved secret '{}' from environment", key);
                Ok(Some(Secret::from_value(value)))
            }
            Err(std::env::VarError::NotPresent) => {
                tracing::debug!("Secret '{}' not found in environment", key);
                Ok(None)
            }
            Err(std::env::VarError::NotUnicode(_)) => {
                tracing::warn!("Secret '{}' contains invalid Unicode", key);
                Ok(None)
            }
        }
    }

    async fn is_available(&self) -> bool {
        // Environment variables are always available
        true
    }

    fn name(&self) -> &str {
        "Environment Variables"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_get_existing_env_var() {
        std::env::set_var("TEST_ENV_SECRET", "secret-value");

        let provider = EnvSecretProvider::new();
        let secret = provider.get_secret("TEST_ENV_SECRET").await.unwrap();

        assert!(secret.is_some());
        assert_eq!(secret.unwrap().value, "secret-value");

        std::env::remove_var("TEST_ENV_SECRET");
    }

    #[tokio::test]
    async fn test_get_nonexistent_env_var() {
        let provider = EnvSecretProvider::new();
        let secret = provider.get_secret("NONEXISTENT_VAR_12345").await.unwrap();

        assert!(secret.is_none());
    }

    #[tokio::test]
    async fn test_is_available() {
        let provider = EnvSecretProvider::new();
        assert!(provider.is_available().await);
    }

    #[tokio::test]
    async fn test_provider_name() {
        let provider = EnvSecretProvider::new();
        assert_eq!(provider.name(), "Environment Variables");
    }
}
