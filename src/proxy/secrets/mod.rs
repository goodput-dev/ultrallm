//! Secrets management module
//!
//! Provides a unified interface for retrieving secrets from multiple sources:
#![allow(dead_code)]
//! - Environment variables (default fallback)
//! - HashiCorp Vault
//! - Kubernetes Secrets
//! - AWS Secrets Manager
//!
//! Supports automatic fallback and secret caching with TTL.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

pub mod aws;
pub mod azure;
pub mod env;
pub mod gcp;
pub mod kubernetes;
pub mod vault;

pub use aws::{AwsSecretsConfig, AwsSecretsProvider};
pub use azure::{AzureAuthMethod, AzureKeyVaultConfig, AzureKeyVaultProvider};
pub use env::EnvSecretProvider;
pub use gcp::{GcpAuthMethod, GcpSecretManagerConfig, GcpSecretManagerProvider};
pub use kubernetes::K8sSecretProvider;
pub use vault::VaultSecretProvider;

/// Secret value with metadata
#[derive(Debug, Clone)]
pub struct Secret {
    /// The actual secret value
    pub value: String,

    /// When the secret was retrieved
    pub retrieved_at: DateTime<Utc>,

    /// When the secret expires (optional)
    pub expires_at: Option<DateTime<Utc>>,

    /// Secret version (if supported by provider)
    pub version: Option<String>,

    /// Additional metadata
    pub metadata: HashMap<String, String>,
}

impl Secret {
    /// Check if the secret has expired
    pub fn is_expired(&self) -> bool {
        if let Some(expires_at) = self.expires_at {
            Utc::now() > expires_at
        } else {
            false
        }
    }

    /// Create a simple secret from a string value
    pub fn from_value(value: String) -> Self {
        Self {
            value,
            retrieved_at: Utc::now(),
            expires_at: None,
            version: None,
            metadata: HashMap::new(),
        }
    }

    /// Create a secret with expiration
    pub fn with_ttl(value: String, ttl_seconds: i64) -> Self {
        Self {
            value,
            retrieved_at: Utc::now(),
            expires_at: Some(Utc::now() + Duration::seconds(ttl_seconds)),
            version: None,
            metadata: HashMap::new(),
        }
    }
}

/// Trait for secret providers
#[async_trait]
pub trait SecretProvider: Send + Sync {
    /// Get a secret by key
    async fn get_secret(&self, key: &str) -> Result<Option<Secret>>;

    /// Get multiple secrets at once (optional optimization)
    async fn get_secrets(&self, keys: &[String]) -> Result<HashMap<String, Secret>> {
        let mut secrets = HashMap::new();
        for key in keys {
            if let Some(secret) = self.get_secret(key).await? {
                secrets.insert(key.clone(), secret);
            }
        }
        Ok(secrets)
    }

    /// Check if the provider is available/configured
    async fn is_available(&self) -> bool;

    /// Get provider name for logging
    fn name(&self) -> &str;
}

/// Configuration for the secrets manager
#[derive(Debug, Clone)]
pub struct SecretsConfig {
    /// Enable HashiCorp Vault
    pub vault_enabled: bool,
    pub vault_addr: Option<String>,
    pub vault_token: Option<String>,
    pub vault_mount_path: Option<String>,

    /// Enable Kubernetes Secrets
    pub k8s_enabled: bool,
    pub k8s_namespace: Option<String>,

    /// Enable AWS Secrets Manager
    pub aws_enabled: bool,
    pub aws_region: Option<String>,

    /// Enable Azure Key Vault
    pub azure_enabled: bool,
    pub azure_vault_url: Option<String>,
    pub azure_tenant_id: Option<String>,
    pub azure_client_id: Option<String>,
    pub azure_client_secret: Option<String>,

    /// Enable GCP Secret Manager
    pub gcp_enabled: bool,
    pub gcp_project_id: Option<String>,
    pub gcp_credentials_path: Option<String>,

    /// Default cache TTL for secrets (in seconds)
    pub cache_ttl: i64,

    /// Whether to fall back to environment variables
    pub env_fallback: bool,
}

impl Default for SecretsConfig {
    fn default() -> Self {
        Self {
            vault_enabled: false,
            vault_addr: None,
            vault_token: None,
            vault_mount_path: Some("secret".to_string()),
            k8s_enabled: false,
            k8s_namespace: None,
            aws_enabled: false,
            aws_region: None,
            azure_enabled: false,
            azure_vault_url: None,
            azure_tenant_id: None,
            azure_client_id: None,
            azure_client_secret: None,
            gcp_enabled: false,
            gcp_project_id: None,
            gcp_credentials_path: None,
            cache_ttl: 300, // 5 minutes
            env_fallback: true,
        }
    }
}

/// Cached secret entry
struct CachedSecret {
    secret: Secret,
    cached_at: DateTime<Utc>,
}

/// Secrets manager with multiple providers and caching
pub struct SecretsManager {
    providers: Vec<Box<dyn SecretProvider>>,
    cache: Arc<RwLock<HashMap<String, CachedSecret>>>,
    cache_ttl: Duration,
    env_fallback: bool,
}

impl SecretsManager {
    /// Create a new secrets manager
    pub async fn new(config: SecretsConfig) -> Result<Self> {
        let mut providers: Vec<Box<dyn SecretProvider>> = Vec::new();

        // Add Vault provider if enabled
        if config.vault_enabled {
            if let Some(vault_addr) = config.vault_addr.as_ref() {
                match VaultSecretProvider::new(
                    vault_addr,
                    config.vault_token.as_deref(),
                    config.vault_mount_path.as_deref().unwrap_or("secret"),
                )
                .await
                {
                    Ok(provider) => {
                        tracing::info!("HashiCorp Vault provider initialized");
                        providers.push(Box::new(provider));
                    }
                    Err(e) => {
                        tracing::warn!("Failed to initialize Vault provider: {}", e);
                    }
                }
            }
        }

        // Add Kubernetes provider if enabled
        if config.k8s_enabled {
            match K8sSecretProvider::new(config.k8s_namespace.as_deref()).await {
                Ok(provider) => {
                    tracing::info!("Kubernetes Secrets provider initialized");
                    providers.push(Box::new(provider));
                }
                Err(e) => {
                    tracing::warn!("Failed to initialize K8s provider: {}", e);
                }
            }
        }

        // Add AWS Secrets Manager if enabled
        if config.aws_enabled {
            let aws_config = AwsSecretsConfig {
                region: config
                    .aws_region
                    .clone()
                    .unwrap_or_else(|| "us-east-1".to_string()),
                ..Default::default()
            };
            match AwsSecretsProvider::new(aws_config).await {
                Ok(provider) => {
                    if provider.is_available().await {
                        tracing::info!("AWS Secrets Manager provider initialized");
                        providers.push(Box::new(provider));
                    } else {
                        tracing::warn!("AWS Secrets Manager credentials not available");
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to initialize AWS Secrets Manager provider: {}", e);
                }
            }
        }

        // Add Azure Key Vault if enabled
        if config.azure_enabled {
            if let Some(vault_url) = config.azure_vault_url.as_ref() {
                let auth_method = if let (Some(tenant_id), Some(client_id), Some(client_secret)) = (
                    config.azure_tenant_id.as_ref(),
                    config.azure_client_id.as_ref(),
                    config.azure_client_secret.as_ref(),
                ) {
                    AzureAuthMethod::ClientCredentials {
                        tenant_id: tenant_id.clone(),
                        client_id: client_id.clone(),
                        client_secret: client_secret.clone(),
                    }
                } else {
                    AzureAuthMethod::ManagedIdentity {
                        client_id: config.azure_client_id.clone(),
                    }
                };

                let azure_config = AzureKeyVaultConfig {
                    vault_url: vault_url.clone(),
                    auth_method,
                    timeout_seconds: 30,
                };

                match AzureKeyVaultProvider::new(azure_config).await {
                    Ok(provider) => {
                        tracing::info!("Azure Key Vault provider initialized");
                        providers.push(Box::new(provider));
                    }
                    Err(e) => {
                        tracing::warn!("Failed to initialize Azure Key Vault provider: {}", e);
                    }
                }
            }
        }

        // Add GCP Secret Manager if enabled
        if config.gcp_enabled {
            if let Some(project_id) = config.gcp_project_id.as_ref() {
                let auth_method = if let Some(creds_path) = config.gcp_credentials_path.as_ref() {
                    GcpAuthMethod::ServiceAccountKey {
                        key_path: creds_path.clone(),
                    }
                } else {
                    GcpAuthMethod::ApplicationDefaultCredentials
                };

                let gcp_config = GcpSecretManagerConfig {
                    project_id: project_id.clone(),
                    auth_method,
                    timeout_seconds: 30,
                };

                match GcpSecretManagerProvider::new(gcp_config).await {
                    Ok(provider) => {
                        tracing::info!("GCP Secret Manager provider initialized");
                        providers.push(Box::new(provider));
                    }
                    Err(e) => {
                        tracing::warn!("Failed to initialize GCP Secret Manager provider: {}", e);
                    }
                }
            }
        }

        // Always add environment variable provider as fallback
        if config.env_fallback {
            providers.push(Box::new(EnvSecretProvider::new()));
            tracing::info!("Environment variable provider initialized");
        }

        Ok(Self {
            providers,
            cache: Arc::new(RwLock::new(HashMap::new())),
            cache_ttl: Duration::seconds(config.cache_ttl),
            env_fallback: config.env_fallback,
        })
    }

    /// Get a secret, checking cache first, then trying each provider
    pub async fn get_secret(&self, key: &str) -> Result<Option<Secret>> {
        // Check cache first
        {
            let cache = self.cache.read().await;
            if let Some(cached) = cache.get(key) {
                let age = Utc::now() - cached.cached_at;
                if age < self.cache_ttl && !cached.secret.is_expired() {
                    tracing::debug!("Secret '{}' retrieved from cache", key);
                    return Ok(Some(cached.secret.clone()));
                }
            }
        }

        // Try each provider in order
        for provider in &self.providers {
            if !provider.is_available().await {
                continue;
            }

            match provider.get_secret(key).await {
                Ok(Some(secret)) => {
                    tracing::info!(
                        "Secret '{}' retrieved from provider: {}",
                        key,
                        provider.name()
                    );

                    // Cache the secret
                    let mut cache = self.cache.write().await;
                    cache.insert(
                        key.to_string(),
                        CachedSecret {
                            secret: secret.clone(),
                            cached_at: Utc::now(),
                        },
                    );

                    return Ok(Some(secret));
                }
                Ok(None) => {
                    tracing::debug!(
                        "Secret '{}' not found in provider: {}",
                        key,
                        provider.name()
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        "Error retrieving secret '{}' from {}: {}",
                        key,
                        provider.name(),
                        e
                    );
                }
            }
        }

        tracing::warn!("Secret '{}' not found in any provider", key);
        Ok(None)
    }

    /// Get a secret or return a default value
    pub async fn get_secret_or(&self, key: &str, default: String) -> String {
        match self.get_secret(key).await {
            Ok(Some(secret)) => secret.value,
            _ => default,
        }
    }

    /// Get a secret or return an error
    pub async fn require_secret(&self, key: &str) -> Result<Secret> {
        self.get_secret(key)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Required secret '{}' not found", key))
    }

    /// Get multiple secrets at once
    pub async fn get_secrets(&self, keys: &[String]) -> Result<HashMap<String, Secret>> {
        let mut secrets = HashMap::new();

        for key in keys {
            if let Some(secret) = self.get_secret(key).await? {
                secrets.insert(key.clone(), secret);
            }
        }

        Ok(secrets)
    }

    /// Clear the cache
    pub async fn clear_cache(&self) {
        let mut cache = self.cache.write().await;
        cache.clear();
        tracing::info!("Secrets cache cleared");
    }

    /// Clear a specific secret from cache (for rotation)
    pub async fn invalidate_secret(&self, key: &str) {
        let mut cache = self.cache.write().await;
        cache.remove(key);
        tracing::info!("Secret '{}' invalidated from cache", key);
    }

    /// Get cache statistics
    pub async fn cache_stats(&self) -> HashMap<String, usize> {
        let cache = self.cache.read().await;
        let now = Utc::now();

        let total = cache.len();
        let expired = cache
            .values()
            .filter(|c| {
                let age = now - c.cached_at;
                age >= self.cache_ttl || c.secret.is_expired()
            })
            .count();

        HashMap::from([
            ("total".to_string(), total),
            ("expired".to_string(), expired),
            ("valid".to_string(), total - expired),
        ])
    }

    /// List available providers
    pub async fn list_providers(&self) -> Vec<String> {
        let mut available = Vec::new();
        for provider in &self.providers {
            if provider.is_available().await {
                available.push(provider.name().to_string());
            }
        }
        available
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_secret_expiration() {
        let secret = Secret::with_ttl("test-value".to_string(), -10);
        assert!(secret.is_expired());

        let secret = Secret::with_ttl("test-value".to_string(), 3600);
        assert!(!secret.is_expired());
    }

    #[tokio::test]
    async fn test_secrets_manager_with_env_fallback() {
        std::env::set_var("TEST_SECRET_KEY", "test-secret-value");

        let config = SecretsConfig {
            env_fallback: true,
            ..Default::default()
        };

        let manager = SecretsManager::new(config).await.unwrap();

        let secret = manager.get_secret("TEST_SECRET_KEY").await.unwrap();
        assert!(secret.is_some());
        assert_eq!(secret.unwrap().value, "test-secret-value");

        std::env::remove_var("TEST_SECRET_KEY");
    }

    #[tokio::test]
    async fn test_secrets_manager_cache() {
        std::env::set_var("CACHED_SECRET", "cached-value");

        let config = SecretsConfig {
            cache_ttl: 60,
            env_fallback: true,
            ..Default::default()
        };

        let manager = SecretsManager::new(config).await.unwrap();

        // First retrieval - from provider
        let secret1 = manager.get_secret("CACHED_SECRET").await.unwrap();
        assert!(secret1.is_some());

        // Second retrieval - from cache
        let secret2 = manager.get_secret("CACHED_SECRET").await.unwrap();
        assert!(secret2.is_some());
        assert_eq!(secret1.unwrap().value, secret2.unwrap().value);

        // Check cache stats
        let stats = manager.cache_stats().await;
        assert_eq!(stats.get("total"), Some(&1));
        assert_eq!(stats.get("valid"), Some(&1));

        std::env::remove_var("CACHED_SECRET");
    }

    #[tokio::test]
    async fn test_cache_invalidation() {
        std::env::set_var("INVALIDATE_TEST", "value");

        let config = SecretsConfig::default();
        let manager = SecretsManager::new(config).await.unwrap();

        // Cache the secret
        manager.get_secret("INVALIDATE_TEST").await.unwrap();

        // Invalidate it
        manager.invalidate_secret("INVALIDATE_TEST").await;

        // Cache should be empty for this key
        let stats = manager.cache_stats().await;
        assert_eq!(stats.get("total"), Some(&0));

        std::env::remove_var("INVALIDATE_TEST");
    }
}
