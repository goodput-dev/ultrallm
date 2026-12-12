//! Single Sign-On (SSO) authentication providers
//!
//! Supports OIDC (OpenID Connect) and SAML 2.0 for enterprise authentication.

pub mod oidc;
pub mod saml;

pub use oidc::{OidcConfig, OidcProvider, OidcTokenResponse, OidcUserInfo};
pub use saml::{SamlAssertion, SamlConfig, SamlProvider, SamlStateManager};

use serde::{Deserialize, Serialize};

/// SSO configuration
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct SsoConfig {
    /// Whether SSO is enabled
    pub enabled: bool,
    /// OIDC configuration
    pub oidc: Option<OidcConfig>,
    /// SAML 2.0 configuration
    pub saml: Option<SamlConfig>,
}

/// SSO user information returned after authentication
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SsoUser {
    /// Subject identifier (unique user ID from IdP)
    pub subject: String,
    /// Email address
    pub email: Option<String>,
    /// Display name
    pub name: Option<String>,
    /// Given name
    pub given_name: Option<String>,
    /// Family name
    pub family_name: Option<String>,
    /// Picture URL
    pub picture: Option<String>,
    /// SSO provider type
    pub provider: SsoProviderType,
    /// Provider-specific attributes
    pub attributes: std::collections::HashMap<String, String>,
}

/// SSO provider type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SsoProviderType {
    /// OpenID Connect
    Oidc,
    /// SAML 2.0
    Saml,
}

impl std::fmt::Display for SsoProviderType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SsoProviderType::Oidc => write!(f, "oidc"),
            SsoProviderType::Saml => write!(f, "saml"),
        }
    }
}

/// SSO authentication state for CSRF protection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SsoState {
    /// Random state value
    pub state: String,
    /// Nonce for token validation
    pub nonce: String,
    /// Original redirect URI after authentication
    pub redirect_uri: Option<String>,
    /// Timestamp when state was created
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl SsoState {
    /// Create a new SSO state
    pub fn new(redirect_uri: Option<String>) -> Self {
        use rand::Rng;
        let mut rng = rand::thread_rng();

        let state: String = (0..32)
            .map(|_| rng.sample(rand::distributions::Alphanumeric) as char)
            .collect();

        let nonce: String = (0..32)
            .map(|_| rng.sample(rand::distributions::Alphanumeric) as char)
            .collect();

        Self {
            state,
            nonce,
            redirect_uri,
            created_at: chrono::Utc::now(),
        }
    }

    /// Check if state has expired (default 10 minutes)
    pub fn is_expired(&self) -> bool {
        let expiry = chrono::Duration::minutes(10);
        chrono::Utc::now() > self.created_at + expiry
    }
}
