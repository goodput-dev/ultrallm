//! AWS Secrets Manager provider
//!
//! Retrieves secrets from AWS Secrets Manager service.

use anyhow::Result;
use async_trait::async_trait;
use serde::Deserialize;
use std::collections::HashMap;

use super::{Secret, SecretProvider};

/// AWS Secrets Manager configuration
#[derive(Debug, Clone)]
pub struct AwsSecretsConfig {
    /// AWS region
    pub region: String,
    /// Optional AWS access key ID (uses default credentials if not provided)
    pub access_key_id: Option<String>,
    /// Optional AWS secret access key
    pub secret_access_key: Option<String>,
    /// Optional endpoint URL (for LocalStack or custom endpoints)
    pub endpoint_url: Option<String>,
    /// Prefix for secret names
    pub prefix: Option<String>,
}

impl Default for AwsSecretsConfig {
    fn default() -> Self {
        Self {
            region: "us-east-1".to_string(),
            access_key_id: None,
            secret_access_key: None,
            endpoint_url: None,
            prefix: None,
        }
    }
}

/// AWS Secrets Manager provider
pub struct AwsSecretsProvider {
    config: AwsSecretsConfig,
    client: reqwest::Client,
    available: bool,
}

impl AwsSecretsProvider {
    /// Create a new AWS Secrets Manager provider
    pub async fn new(config: AwsSecretsConfig) -> Result<Self> {
        let client = reqwest::Client::new();

        // Check if we have valid credentials
        let has_credentials = config.access_key_id.is_some()
            || std::env::var("AWS_ACCESS_KEY_ID").is_ok()
            || std::env::var("AWS_PROFILE").is_ok()
            || std::env::var("AWS_ROLE_ARN").is_ok();

        if !has_credentials {
            tracing::warn!(
                "AWS Secrets Manager: No credentials found, provider will be unavailable"
            );
        }

        Ok(Self {
            config,
            client,
            available: has_credentials,
        })
    }

    /// Create from environment variables
    pub async fn from_env() -> Result<Self> {
        let config = AwsSecretsConfig {
            region: std::env::var("AWS_REGION")
                .or_else(|_| std::env::var("AWS_DEFAULT_REGION"))
                .unwrap_or_else(|_| "us-east-1".to_string()),
            access_key_id: std::env::var("AWS_ACCESS_KEY_ID").ok(),
            secret_access_key: std::env::var("AWS_SECRET_ACCESS_KEY").ok(),
            endpoint_url: std::env::var("AWS_ENDPOINT_URL").ok(),
            prefix: std::env::var("AWS_SECRETS_PREFIX").ok(),
        };

        Self::new(config).await
    }

    /// Get the endpoint URL
    fn endpoint(&self) -> String {
        self.config.endpoint_url.clone().unwrap_or_else(|| {
            format!(
                "https://secretsmanager.{}.amazonaws.com",
                self.config.region
            )
        })
    }

    /// Sign a request using AWS Signature Version 4
    /// This is a simplified implementation - in production, use aws-sdk-rust
    async fn sign_request(
        &self,
        method: &str,
        service: &str,
        payload: &str,
    ) -> Result<HashMap<String, String>> {
        use chrono::Utc;
        use hmac::{Hmac, Mac};
        use sha2::{Digest, Sha256};

        let now = Utc::now();
        let date_stamp = now.format("%Y%m%d").to_string();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();

        let access_key = self
            .config
            .access_key_id
            .clone()
            .or_else(|| std::env::var("AWS_ACCESS_KEY_ID").ok())
            .ok_or_else(|| anyhow::anyhow!("AWS_ACCESS_KEY_ID not found"))?;

        let secret_key = self
            .config
            .secret_access_key
            .clone()
            .or_else(|| std::env::var("AWS_SECRET_ACCESS_KEY").ok())
            .ok_or_else(|| anyhow::anyhow!("AWS_SECRET_ACCESS_KEY not found"))?;

        let region = &self.config.region;
        let host = format!("secretsmanager.{}.amazonaws.com", region);

        // Create canonical request
        let payload_hash = hex::encode(Sha256::digest(payload.as_bytes()));

        let canonical_headers = format!(
            "content-type:application/x-amz-json-1.1\nhost:{}\nx-amz-date:{}\nx-amz-target:secretsmanager.GetSecretValue\n",
            host, amz_date
        );
        let signed_headers = "content-type;host;x-amz-date;x-amz-target";

        let canonical_request = format!(
            "{}\n/\n\n{}\n{}\n{}",
            method, canonical_headers, signed_headers, payload_hash
        );

        // Create string to sign
        let credential_scope = format!("{}/{}/{}/aws4_request", date_stamp, region, service);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{}\n{}\n{}",
            amz_date,
            credential_scope,
            hex::encode(Sha256::digest(canonical_request.as_bytes()))
        );

        // Calculate signature
        type HmacSha256 = Hmac<Sha256>;

        let k_date = HmacSha256::new_from_slice(format!("AWS4{}", secret_key).as_bytes())
            .unwrap()
            .chain_update(date_stamp.as_bytes())
            .finalize()
            .into_bytes();

        let k_region = HmacSha256::new_from_slice(&k_date)
            .unwrap()
            .chain_update(region.as_bytes())
            .finalize()
            .into_bytes();

        let k_service = HmacSha256::new_from_slice(&k_region)
            .unwrap()
            .chain_update(service.as_bytes())
            .finalize()
            .into_bytes();

        let k_signing = HmacSha256::new_from_slice(&k_service)
            .unwrap()
            .chain_update(b"aws4_request")
            .finalize()
            .into_bytes();

        let signature = hex::encode(
            HmacSha256::new_from_slice(&k_signing)
                .unwrap()
                .chain_update(string_to_sign.as_bytes())
                .finalize()
                .into_bytes(),
        );

        // Create authorization header
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={}, Signature={}",
            access_key, credential_scope, signed_headers, signature
        );

        let mut headers = HashMap::new();
        headers.insert("Authorization".to_string(), authorization);
        headers.insert("X-Amz-Date".to_string(), amz_date);
        headers.insert(
            "X-Amz-Target".to_string(),
            "secretsmanager.GetSecretValue".to_string(),
        );
        headers.insert(
            "Content-Type".to_string(),
            "application/x-amz-json-1.1".to_string(),
        );

        Ok(headers)
    }

    /// Get a secret from AWS Secrets Manager
    async fn fetch_secret(&self, secret_name: &str) -> Result<Option<String>> {
        let full_name = if let Some(ref prefix) = self.config.prefix {
            format!("{}/{}", prefix, secret_name)
        } else {
            secret_name.to_string()
        };

        let payload = serde_json::json!({
            "SecretId": full_name
        })
        .to_string();

        let headers = self
            .sign_request("POST", "secretsmanager", &payload)
            .await?;

        let mut request = self.client.post(self.endpoint()).body(payload);

        for (key, value) in headers {
            request = request.header(&key, &value);
        }

        let response = request.send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();

            if status.as_u16() == 400 && body.contains("ResourceNotFoundException") {
                return Ok(None);
            }

            anyhow::bail!("AWS Secrets Manager error {}: {}", status, body);
        }

        #[derive(Deserialize)]
        struct SecretResponse {
            #[serde(rename = "SecretString")]
            secret_string: Option<String>,
            #[serde(rename = "SecretBinary")]
            secret_binary: Option<String>,
            #[serde(rename = "VersionId")]
            version_id: Option<String>,
        }

        let secret_response: SecretResponse = response.json().await?;

        // Prefer SecretString, fall back to SecretBinary
        let value = secret_response
            .secret_string
            .or(secret_response.secret_binary);

        Ok(value)
    }
}

#[async_trait]
impl SecretProvider for AwsSecretsProvider {
    async fn get_secret(&self, key: &str) -> Result<Option<Secret>> {
        if !self.available {
            return Ok(None);
        }

        match self.fetch_secret(key).await {
            Ok(Some(value)) => {
                // Try to parse as JSON (AWS SM often stores JSON)
                let parsed_value = if value.starts_with('{') {
                    // If it's JSON, try to extract specific key
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&value) {
                        // If the key exists in the JSON, use that value
                        if let Some(v) = json.get(key) {
                            v.as_str().map(|s| s.to_string()).unwrap_or(value.clone())
                        } else {
                            value
                        }
                    } else {
                        value
                    }
                } else {
                    value
                };

                Ok(Some(Secret::from_value(parsed_value)))
            }
            Ok(None) => Ok(None),
            Err(e) => {
                tracing::warn!("Failed to fetch secret '{}' from AWS: {}", key, e);
                Ok(None)
            }
        }
    }

    async fn is_available(&self) -> bool {
        self.available
    }

    fn name(&self) -> &str {
        "aws_secrets_manager"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_aws_secrets_config() {
        let config = AwsSecretsConfig::default();
        assert_eq!(config.region, "us-east-1");
        assert!(config.access_key_id.is_none());
    }

    #[tokio::test]
    async fn test_aws_secrets_provider_unavailable() {
        // Without credentials, provider should be unavailable
        std::env::remove_var("AWS_ACCESS_KEY_ID");
        std::env::remove_var("AWS_SECRET_ACCESS_KEY");
        std::env::remove_var("AWS_PROFILE");
        std::env::remove_var("AWS_ROLE_ARN");

        let provider = AwsSecretsProvider::new(AwsSecretsConfig::default())
            .await
            .unwrap();

        assert!(!provider.is_available().await);
    }
}
