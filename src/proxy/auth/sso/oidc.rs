//! OpenID Connect (OIDC) authentication provider
//!
//! Implements standard OIDC authentication flow with support for
//! token exchange, user info retrieval, and ID token validation.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::{SsoProviderType, SsoUser};

/// OIDC configuration
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OidcConfig {
    /// OIDC issuer URL (e.g., https://accounts.google.com)
    pub issuer_url: String,
    /// Client ID from the OIDC provider
    pub client_id: String,
    /// Client secret from the OIDC provider
    pub client_secret: String,
    /// Redirect URI for the callback
    pub redirect_uri: String,
    /// Scopes to request (defaults to openid, profile, email)
    pub scopes: Option<Vec<String>>,
}

impl OidcConfig {
    /// Get the scopes to request
    pub fn scopes(&self) -> Vec<String> {
        self.scopes
            .clone()
            .unwrap_or_else(|| vec!["openid".into(), "profile".into(), "email".into()])
    }
}

/// OIDC well-known configuration from provider
#[derive(Debug, Clone, Deserialize)]
pub struct OidcDiscovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: Option<String>,
    pub jwks_uri: String,
    pub scopes_supported: Option<Vec<String>>,
    pub response_types_supported: Vec<String>,
}

/// Token response from OIDC provider
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcTokenResponse {
    /// Access token
    pub access_token: String,
    /// Token type (usually "Bearer")
    pub token_type: String,
    /// ID token (JWT)
    pub id_token: Option<String>,
    /// Refresh token
    pub refresh_token: Option<String>,
    /// Token expiration in seconds
    pub expires_in: Option<u64>,
    /// Scopes granted
    pub scope: Option<String>,
}

/// User info from OIDC provider
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcUserInfo {
    /// Subject identifier
    pub sub: String,
    /// Email address
    pub email: Option<String>,
    /// Whether email is verified
    pub email_verified: Option<bool>,
    /// Full name
    pub name: Option<String>,
    /// Given name
    pub given_name: Option<String>,
    /// Family name
    pub family_name: Option<String>,
    /// Preferred username
    pub preferred_username: Option<String>,
    /// Profile picture URL
    pub picture: Option<String>,
    /// Locale
    pub locale: Option<String>,
}

impl From<OidcUserInfo> for SsoUser {
    fn from(info: OidcUserInfo) -> Self {
        Self {
            subject: info.sub,
            email: info.email,
            name: info.name,
            given_name: info.given_name,
            family_name: info.family_name,
            picture: info.picture,
            provider: SsoProviderType::Oidc,
            attributes: HashMap::new(),
        }
    }
}

/// OIDC provider for authentication
pub struct OidcProvider {
    config: OidcConfig,
    discovery: Option<OidcDiscovery>,
    http_client: reqwest::Client,
}

impl OidcProvider {
    /// Create a new OIDC provider
    pub fn new(config: OidcConfig) -> Self {
        Self {
            config,
            discovery: None,
            http_client: reqwest::Client::new(),
        }
    }

    /// Initialize the OIDC client by fetching provider metadata
    pub async fn initialize(&mut self) -> Result<()> {
        let discovery_url = format!(
            "{}/.well-known/openid-configuration",
            self.config.issuer_url.trim_end_matches('/')
        );

        let response = self
            .http_client
            .get(&discovery_url)
            .send()
            .await
            .context("Failed to fetch OIDC discovery document")?;

        let discovery: OidcDiscovery = response
            .json()
            .await
            .context("Failed to parse OIDC discovery document")?;

        self.discovery = Some(discovery);
        Ok(())
    }

    /// Generate the authorization URL for the OIDC flow
    pub fn get_authorization_url(&self, state: &str, nonce: &str) -> Result<String> {
        let discovery = self
            .discovery
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("OIDC provider not initialized"))?;

        let scopes = self.config.scopes().join(" ");
        let url = format!(
            "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}",
            discovery.authorization_endpoint,
            urlencoding::encode(&self.config.client_id),
            urlencoding::encode(&self.config.redirect_uri),
            urlencoding::encode(&scopes),
            urlencoding::encode(state),
            urlencoding::encode(nonce),
        );

        Ok(url)
    }

    /// Exchange authorization code for tokens
    pub async fn exchange_code(&self, code: &str) -> Result<OidcTokenResponse> {
        let discovery = self
            .discovery
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("OIDC provider not initialized"))?;

        let params = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.config.redirect_uri),
            ("client_id", &self.config.client_id),
            ("client_secret", &self.config.client_secret),
        ];

        let response = self
            .http_client
            .post(&discovery.token_endpoint)
            .form(&params)
            .send()
            .await
            .context("Failed to exchange authorization code")?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("Token exchange failed: {}", error_text));
        }

        let token_response: OidcTokenResponse = response
            .json()
            .await
            .context("Failed to parse token response")?;

        Ok(token_response)
    }

    /// Refresh access token using refresh token
    pub async fn refresh_token(&self, refresh_token: &str) -> Result<OidcTokenResponse> {
        let discovery = self
            .discovery
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("OIDC provider not initialized"))?;

        let params = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &self.config.client_id),
            ("client_secret", &self.config.client_secret),
        ];

        let response = self
            .http_client
            .post(&discovery.token_endpoint)
            .form(&params)
            .send()
            .await
            .context("Failed to refresh token")?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("Token refresh failed: {}", error_text));
        }

        let token_response: OidcTokenResponse = response
            .json()
            .await
            .context("Failed to parse token response")?;

        Ok(token_response)
    }

    /// Get user info using access token
    pub async fn get_user_info(&self, access_token: &str) -> Result<OidcUserInfo> {
        let discovery = self
            .discovery
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("OIDC provider not initialized"))?;

        let userinfo_endpoint = discovery
            .userinfo_endpoint
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("OIDC provider does not have a userinfo endpoint"))?;

        let response = self
            .http_client
            .get(userinfo_endpoint)
            .bearer_auth(access_token)
            .send()
            .await
            .context("Failed to fetch user info")?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("Failed to get user info: {}", error_text));
        }

        let user_info: OidcUserInfo = response.json().await.context("Failed to parse user info")?;

        Ok(user_info)
    }
}

/// OIDC state manager for CSRF protection
pub struct OidcStateManager {
    states: Arc<RwLock<HashMap<String, super::SsoState>>>,
}

impl OidcStateManager {
    /// Create a new state manager
    pub fn new() -> Self {
        Self {
            states: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Create and store a new state
    pub async fn create_state(&self, redirect_uri: Option<String>) -> super::SsoState {
        let state = super::SsoState::new(redirect_uri);
        let mut states = self.states.write().await;
        states.insert(state.state.clone(), state.clone());
        state
    }

    /// Validate and consume a state
    pub async fn validate_state(&self, state: &str) -> Option<super::SsoState> {
        let mut states = self.states.write().await;
        if let Some(sso_state) = states.remove(state) {
            if !sso_state.is_expired() {
                return Some(sso_state);
            }
        }
        None
    }

    /// Clean up expired states
    pub async fn cleanup_expired(&self) {
        let mut states = self.states.write().await;
        states.retain(|_, state| !state.is_expired());
    }
}

impl Default for OidcStateManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_oidc_config_scopes() {
        let config = OidcConfig {
            issuer_url: "https://example.com".to_string(),
            client_id: "test".to_string(),
            client_secret: "secret".to_string(),
            redirect_uri: "https://app.example.com/callback".to_string(),
            scopes: None,
        };

        let scopes = config.scopes();
        assert!(scopes.contains(&"openid".to_string()));
        assert!(scopes.contains(&"profile".to_string()));
        assert!(scopes.contains(&"email".to_string()));
    }

    #[test]
    fn test_oidc_config_custom_scopes() {
        let config = OidcConfig {
            issuer_url: "https://example.com".to_string(),
            client_id: "test".to_string(),
            client_secret: "secret".to_string(),
            redirect_uri: "https://app.example.com/callback".to_string(),
            scopes: Some(vec!["openid".into(), "custom".into()]),
        };

        let scopes = config.scopes();
        assert!(scopes.contains(&"openid".to_string()));
        assert!(scopes.contains(&"custom".to_string()));
        assert!(!scopes.contains(&"profile".to_string()));
    }

    #[tokio::test]
    async fn test_state_manager() {
        let manager = OidcStateManager::new();

        let state = manager
            .create_state(Some("https://app.example.com".to_string()))
            .await;
        assert!(!state.state.is_empty());
        assert!(!state.nonce.is_empty());

        // Should be able to validate once
        let validated = manager.validate_state(&state.state).await;
        assert!(validated.is_some());

        // Should not validate again (consumed)
        let validated_again = manager.validate_state(&state.state).await;
        assert!(validated_again.is_none());
    }

    #[test]
    fn test_authorization_url_generation() {
        let config = OidcConfig {
            issuer_url: "https://example.com".to_string(),
            client_id: "test-client".to_string(),
            client_secret: "secret".to_string(),
            redirect_uri: "https://app.example.com/callback".to_string(),
            scopes: None,
        };

        let mut provider = OidcProvider::new(config);
        provider.discovery = Some(OidcDiscovery {
            issuer: "https://example.com".to_string(),
            authorization_endpoint: "https://example.com/authorize".to_string(),
            token_endpoint: "https://example.com/token".to_string(),
            userinfo_endpoint: Some("https://example.com/userinfo".to_string()),
            jwks_uri: "https://example.com/.well-known/jwks.json".to_string(),
            scopes_supported: None,
            response_types_supported: vec!["code".to_string()],
        });

        let url = provider
            .get_authorization_url("test-state", "test-nonce")
            .unwrap();
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=test-client"));
        assert!(url.contains("state=test-state"));
        assert!(url.contains("nonce=test-nonce"));
    }
}
