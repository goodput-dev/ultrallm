//! HashiCorp Vault secret provider
//!
//! Retrieves secrets from HashiCorp Vault using the KV v2 secrets engine.

use super::{Secret, SecretProvider};
use anyhow::{Context, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;
use std::collections::HashMap;

/// Vault KV v2 response structure
#[derive(Debug, Deserialize)]
struct VaultResponse {
    data: VaultData,
}

#[derive(Debug, Deserialize)]
struct VaultData {
    data: HashMap<String, serde_json::Value>,
    metadata: VaultMetadata,
}

#[derive(Debug, Deserialize)]
struct VaultMetadata {
    version: u64,
    created_time: String,
}

/// HashiCorp Vault secret provider
pub struct VaultSecretProvider {
    client: Client,
    vault_addr: String,
    vault_token: String,
    mount_path: String,
}

impl VaultSecretProvider {
    /// Create a new Vault provider
    ///
    /// # Arguments
    /// * `vault_addr` - Vault server address (e.g., "http://127.0.0.1:8200")
    /// * `vault_token` - Vault authentication token
    /// * `mount_path` - KV secrets engine mount path (default: "secret")
    pub async fn new(
        vault_addr: &str,
        vault_token: Option<&str>,
        mount_path: &str,
    ) -> Result<Self> {
        let vault_token = vault_token
            .map(String::from)
            .or_else(|| std::env::var("VAULT_TOKEN").ok())
            .ok_or_else(|| anyhow::anyhow!("Vault token not provided"))?;

        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .context("Failed to create HTTP client for Vault")?;

        Ok(Self {
            client,
            vault_addr: vault_addr.trim_end_matches('/').to_string(),
            vault_token,
            mount_path: mount_path.to_string(),
        })
    }

    /// Get the full URL for a secret
    fn secret_url(&self, key: &str) -> String {
        // Support both flat keys and path-based keys
        // e.g., "database_password" or "app/prod/database_password"
        format!("{}/v1/{}/data/{}", self.vault_addr, self.mount_path, key)
    }

    /// Parse the Vault response and extract the secret value
    fn parse_secret(&self, response: VaultResponse, key: &str) -> Result<Secret> {
        // Try to get the value field first (common convention)
        let value = response
            .data
            .data
            .get("value")
            .or_else(|| response.data.data.get(key))
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Secret '{}' not found in Vault response", key))?
            .to_string();

        let mut metadata = HashMap::new();
        metadata.insert(
            "version".to_string(),
            response.data.metadata.version.to_string(),
        );
        metadata.insert(
            "created_time".to_string(),
            response.data.metadata.created_time,
        );

        Ok(Secret {
            value,
            retrieved_at: chrono::Utc::now(),
            expires_at: None, // Vault secrets don't have built-in expiration
            version: Some(response.data.metadata.version.to_string()),
            metadata,
        })
    }
}

#[async_trait]
impl SecretProvider for VaultSecretProvider {
    async fn get_secret(&self, key: &str) -> Result<Option<Secret>> {
        let url = self.secret_url(key);

        let response = self
            .client
            .get(&url)
            .header("X-Vault-Token", &self.vault_token)
            .send()
            .await
            .context("Failed to send request to Vault")?;

        match response.status() {
            reqwest::StatusCode::OK => {
                let vault_response: VaultResponse = response
                    .json()
                    .await
                    .context("Failed to parse Vault response")?;

                let secret = self.parse_secret(vault_response, key)?;
                tracing::debug!("Retrieved secret '{}' from Vault", key);
                Ok(Some(secret))
            }
            reqwest::StatusCode::NOT_FOUND => {
                tracing::debug!("Secret '{}' not found in Vault", key);
                Ok(None)
            }
            reqwest::StatusCode::FORBIDDEN => {
                tracing::warn!("Access denied to secret '{}' in Vault", key);
                Err(anyhow::anyhow!("Vault access denied for secret '{}'", key))
            }
            status => {
                let error_text = response
                    .text()
                    .await
                    .unwrap_or_else(|_| "Unknown error".to_string());
                tracing::error!("Vault API error {}: {}", status, error_text);
                Err(anyhow::anyhow!(
                    "Vault API error: {} - {}",
                    status,
                    error_text
                ))
            }
        }
    }

    async fn is_available(&self) -> bool {
        // Check if Vault is reachable by trying to access the health endpoint
        let health_url = format!("{}/v1/sys/health", self.vault_addr);

        match self.client.get(&health_url).send().await {
            Ok(response) => {
                let is_healthy = response.status().is_success()
                    || response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS;
                if is_healthy {
                    tracing::debug!("Vault health check passed");
                } else {
                    tracing::warn!(
                        "Vault health check failed with status: {}",
                        response.status()
                    );
                }
                is_healthy
            }
            Err(e) => {
                tracing::warn!("Vault health check failed: {}", e);
                false
            }
        }
    }

    fn name(&self) -> &str {
        "HashiCorp Vault"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_secret_url_generation() {
        let provider = VaultSecretProvider {
            client: Client::new(),
            vault_addr: "http://127.0.0.1:8200".to_string(),
            vault_token: "test-token".to_string(),
            mount_path: "secret".to_string(),
        };

        assert_eq!(
            provider.secret_url("database_password"),
            "http://127.0.0.1:8200/v1/secret/data/database_password"
        );

        assert_eq!(
            provider.secret_url("app/prod/api_key"),
            "http://127.0.0.1:8200/v1/secret/data/app/prod/api_key"
        );
    }

    // Note: Integration tests require a running Vault instance
    // Run with: cargo test --test vault_integration -- --ignored

    #[tokio::test]
    #[ignore]
    async fn test_vault_integration() {
        // This test requires:
        // 1. Vault running at http://127.0.0.1:8200
        // 2. VAULT_TOKEN environment variable set
        // 3. A secret at secret/data/test with value field

        let provider = VaultSecretProvider::new("http://127.0.0.1:8200", None, "secret")
            .await
            .expect("Failed to create Vault provider");

        assert!(provider.is_available().await);
    }
}
