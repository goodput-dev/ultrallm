//! Azure Key Vault secret provider
//!
//! Retrieves secrets from Azure Key Vault using managed identity or client credentials.

use super::{Secret, SecretProvider};
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

/// Azure Key Vault response structure
#[derive(Debug, Deserialize)]
struct KeyVaultSecretResponse {
    value: String,
    id: String,
    #[serde(default)]
    attributes: KeyVaultAttributes,
    #[serde(default)]
    tags: HashMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
struct KeyVaultAttributes {
    enabled: Option<bool>,
    created: Option<u64>,
    updated: Option<u64>,
    exp: Option<u64>,
    nbf: Option<u64>,
}

/// Azure AD token response
#[derive(Debug, Deserialize)]
struct AzureTokenResponse {
    access_token: String,
    token_type: String,
    expires_in: u64,
}

/// Cached token with expiration
struct CachedToken {
    access_token: String,
    expires_at: chrono::DateTime<chrono::Utc>,
}

/// Authentication method for Azure Key Vault
#[derive(Debug, Clone)]
pub enum AzureAuthMethod {
    /// Client credentials (service principal)
    ClientCredentials {
        tenant_id: String,
        client_id: String,
        client_secret: String,
    },
    /// Managed Identity (for Azure VMs, App Service, etc.)
    ManagedIdentity {
        client_id: Option<String>, // Optional for user-assigned identity
    },
}

/// Configuration for Azure Key Vault provider
#[derive(Debug, Clone)]
pub struct AzureKeyVaultConfig {
    /// Key Vault URL (e.g., https://myvault.vault.azure.net)
    pub vault_url: String,
    /// Authentication method
    pub auth_method: AzureAuthMethod,
    /// Request timeout
    pub timeout_seconds: u64,
}

impl Default for AzureKeyVaultConfig {
    fn default() -> Self {
        Self {
            vault_url: String::new(),
            auth_method: AzureAuthMethod::ManagedIdentity { client_id: None },
            timeout_seconds: 30,
        }
    }
}

/// Azure Key Vault secret provider
pub struct AzureKeyVaultProvider {
    client: Client,
    vault_url: String,
    auth_method: AzureAuthMethod,
    token_cache: Arc<RwLock<Option<CachedToken>>>,
}

impl AzureKeyVaultProvider {
    /// Create a new Azure Key Vault provider
    pub async fn new(config: AzureKeyVaultConfig) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .build()
            .context("Failed to create HTTP client for Azure Key Vault")?;

        Ok(Self {
            client,
            vault_url: config.vault_url.trim_end_matches('/').to_string(),
            auth_method: config.auth_method,
            token_cache: Arc::new(RwLock::new(None)),
        })
    }

    /// Create from environment variables
    pub async fn from_env() -> Result<Self> {
        let vault_url = std::env::var("AZURE_KEY_VAULT_URL")
            .or_else(|_| std::env::var("AZURE_KEYVAULT_URL"))
            .context("AZURE_KEY_VAULT_URL environment variable not set")?;

        // Check for client credentials first
        let auth_method = if let (Ok(tenant_id), Ok(client_id), Ok(client_secret)) = (
            std::env::var("AZURE_TENANT_ID"),
            std::env::var("AZURE_CLIENT_ID"),
            std::env::var("AZURE_CLIENT_SECRET"),
        ) {
            AzureAuthMethod::ClientCredentials {
                tenant_id,
                client_id,
                client_secret,
            }
        } else {
            // Fall back to managed identity
            let client_id = std::env::var("AZURE_CLIENT_ID").ok();
            AzureAuthMethod::ManagedIdentity { client_id }
        };

        let config = AzureKeyVaultConfig {
            vault_url,
            auth_method,
            timeout_seconds: 30,
        };

        Self::new(config).await
    }

    /// Get an access token for Key Vault
    async fn get_access_token(&self) -> Result<String> {
        // Check cache first
        {
            let cache = self.token_cache.read().await;
            if let Some(cached) = &*cache {
                if cached.expires_at > chrono::Utc::now() + chrono::Duration::minutes(5) {
                    return Ok(cached.access_token.clone());
                }
            }
        }

        // Get a new token
        let token = match &self.auth_method {
            AzureAuthMethod::ClientCredentials {
                tenant_id,
                client_id,
                client_secret,
            } => {
                self.get_client_credentials_token(tenant_id, client_id, client_secret)
                    .await?
            }
            AzureAuthMethod::ManagedIdentity { client_id } => {
                self.get_managed_identity_token(client_id.as_deref())
                    .await?
            }
        };

        // Cache the token
        {
            let mut cache = self.token_cache.write().await;
            *cache = Some(CachedToken {
                access_token: token.access_token.clone(),
                expires_at: chrono::Utc::now() + chrono::Duration::seconds(token.expires_in as i64),
            });
        }

        Ok(token.access_token)
    }

    /// Get token using client credentials
    async fn get_client_credentials_token(
        &self,
        tenant_id: &str,
        client_id: &str,
        client_secret: &str,
    ) -> Result<AzureTokenResponse> {
        let token_url = format!(
            "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
            tenant_id
        );

        let params = [
            ("grant_type", "client_credentials"),
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("scope", "https://vault.azure.net/.default"),
        ];

        let response = self
            .client
            .post(&token_url)
            .form(&params)
            .send()
            .await
            .context("Failed to request Azure AD token")?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!(
                "Azure AD token request failed: {}",
                error_text
            ));
        }

        response
            .json()
            .await
            .context("Failed to parse Azure AD token response")
    }

    /// Get token using managed identity
    async fn get_managed_identity_token(
        &self,
        client_id: Option<&str>,
    ) -> Result<AzureTokenResponse> {
        // IMDS endpoint for managed identity
        let mut url = String::from(
            "http://169.254.169.254/metadata/identity/oauth2/token?api-version=2018-02-01&resource=https://vault.azure.net",
        );

        if let Some(id) = client_id {
            url.push_str(&format!("&client_id={}", id));
        }

        let response = self
            .client
            .get(&url)
            .header("Metadata", "true")
            .send()
            .await
            .context("Failed to request managed identity token")?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!(
                "Managed identity token request failed: {}",
                error_text
            ));
        }

        response
            .json()
            .await
            .context("Failed to parse managed identity token response")
    }

    /// Get the secret URL
    fn secret_url(&self, name: &str, version: Option<&str>) -> String {
        match version {
            Some(v) => format!("{}/secrets/{}/{}?api-version=7.4", self.vault_url, name, v),
            None => format!("{}/secrets/{}?api-version=7.4", self.vault_url, name),
        }
    }
}

#[async_trait]
impl SecretProvider for AzureKeyVaultProvider {
    async fn get_secret(&self, key: &str) -> Result<Option<Secret>> {
        let access_token = self.get_access_token().await?;

        // Key might be in format "secret-name" or "secret-name/version"
        let (name, version) = if let Some(pos) = key.rfind('/') {
            let (n, v) = key.split_at(pos);
            (n, Some(&v[1..]))
        } else {
            (key, None)
        };

        let url = self.secret_url(name, version);

        let response = self
            .client
            .get(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .send()
            .await
            .context("Failed to send request to Key Vault")?;

        match response.status() {
            reqwest::StatusCode::OK => {
                let kv_response: KeyVaultSecretResponse = response
                    .json()
                    .await
                    .context("Failed to parse Key Vault response")?;

                // Check if secret is enabled
                if kv_response.attributes.enabled == Some(false) {
                    tracing::warn!("Secret '{}' is disabled in Key Vault", key);
                    return Ok(None);
                }

                // Calculate expiration
                let expires_at = kv_response
                    .attributes
                    .exp
                    .and_then(|exp| chrono::DateTime::from_timestamp(exp as i64, 0))
                    .map(|dt| dt.with_timezone(&chrono::Utc));

                // Build metadata
                let mut metadata = kv_response.tags;
                if let Some(created) = kv_response.attributes.created {
                    metadata.insert("created".to_string(), created.to_string());
                }
                if let Some(updated) = kv_response.attributes.updated {
                    metadata.insert("updated".to_string(), updated.to_string());
                }

                // Extract version from ID
                let version = kv_response.id.rsplit('/').next().map(String::from);

                let secret = Secret {
                    value: kv_response.value,
                    retrieved_at: chrono::Utc::now(),
                    expires_at,
                    version,
                    metadata,
                };

                tracing::debug!("Retrieved secret '{}' from Azure Key Vault", key);
                Ok(Some(secret))
            }
            reqwest::StatusCode::NOT_FOUND => {
                tracing::debug!("Secret '{}' not found in Key Vault", key);
                Ok(None)
            }
            reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::UNAUTHORIZED => {
                tracing::warn!("Access denied to secret '{}' in Key Vault", key);
                Err(anyhow::anyhow!(
                    "Key Vault access denied for secret '{}'",
                    key
                ))
            }
            status => {
                let error_text = response.text().await.unwrap_or_default();
                tracing::error!("Key Vault API error {}: {}", status, error_text);
                Err(anyhow::anyhow!(
                    "Key Vault API error: {} - {}",
                    status,
                    error_text
                ))
            }
        }
    }

    async fn is_available(&self) -> bool {
        // Try to get an access token as availability check
        match self.get_access_token().await {
            Ok(_) => {
                tracing::debug!("Azure Key Vault authentication successful");
                true
            }
            Err(e) => {
                tracing::warn!("Azure Key Vault not available: {}", e);
                false
            }
        }
    }

    fn name(&self) -> &str {
        "Azure Key Vault"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_secret_url_generation() {
        let provider = AzureKeyVaultProvider {
            client: Client::new(),
            vault_url: "https://myvault.vault.azure.net".to_string(),
            auth_method: AzureAuthMethod::ManagedIdentity { client_id: None },
            token_cache: Arc::new(RwLock::new(None)),
        };

        assert_eq!(
            provider.secret_url("my-secret", None),
            "https://myvault.vault.azure.net/secrets/my-secret?api-version=7.4"
        );

        assert_eq!(
            provider.secret_url("my-secret", Some("abc123")),
            "https://myvault.vault.azure.net/secrets/my-secret/abc123?api-version=7.4"
        );
    }

    #[test]
    fn test_config_default() {
        let config = AzureKeyVaultConfig::default();
        assert_eq!(config.timeout_seconds, 30);
        assert!(config.vault_url.is_empty());
    }
}
