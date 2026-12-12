//! Authentication configuration types.

use serde::{Deserialize, Serialize};

/// Authentication configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    /// JWT secret key (auto-generated if not provided)
    #[serde(default)]
    pub jwt_secret: String,

    /// Token expiration time in seconds
    pub token_expiry: Option<u64>,

    /// Enable API key authentication
    pub enable_api_keys: Option<bool>,

    /// Master key for admin operations
    pub master_key: Option<String>,

    /// Make the first registered user an admin automatically
    /// SECURITY: Disabled by default. Use admin_bootstrap_mode instead.
    pub first_user_is_admin: Option<bool>,

    /// Admin bootstrap mode: "disabled", "token", "master_key_only"
    /// - "disabled": No automatic admin creation (safest)
    /// - "token": Require bootstrap token for first admin (recommended)
    /// - "master_key_only": Only master key can create admins
    pub admin_bootstrap_mode: Option<String>,

    /// SSO configuration
    pub sso: Option<SsoConfig>,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            jwt_secret: String::new(), // Will be auto-generated if empty
            token_expiry: Some(3600),
            enable_api_keys: Some(true),
            master_key: None,
            first_user_is_admin: Some(false), // SECURITY: Disabled by default
            admin_bootstrap_mode: Some("disabled".to_string()),
            sso: None,
        }
    }
}

/// SSO configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SsoConfig {
    /// Enable SSO authentication
    pub enabled: bool,

    /// OIDC configuration
    pub oidc: Option<OidcConfig>,

    /// SAML 2.0 configuration
    pub saml: Option<SamlConfig>,
}

/// OIDC configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcConfig {
    /// OIDC issuer URL
    pub issuer_url: String,

    /// Client ID
    pub client_id: String,

    /// Client secret
    pub client_secret: String,

    /// Redirect URI
    pub redirect_uri: String,

    /// Scopes to request
    pub scopes: Option<Vec<String>>,
}

/// SAML 2.0 configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SamlConfig {
    /// Whether SAML is enabled
    pub enabled: bool,

    /// Service Provider Entity ID
    pub entity_id: String,

    /// Assertion Consumer Service URL
    pub acs_url: String,

    /// Single Logout URL (optional)
    pub slo_url: Option<String>,

    /// IdP Entity ID
    pub idp_entity_id: String,

    /// IdP Single Sign-On URL
    pub idp_sso_url: String,

    /// IdP Single Logout URL (optional)
    pub idp_slo_url: Option<String>,

    /// IdP X.509 certificate (PEM format)
    pub idp_certificate: String,

    /// SP signing key (PEM format, optional)
    pub signing_key: Option<String>,

    /// SP signing certificate (PEM format, optional)
    pub signing_certificate: Option<String>,

    /// Whether to sign AuthnRequests
    pub sign_requests: Option<bool>,

    /// Whether assertions must be signed
    pub want_assertions_signed: Option<bool>,

    /// Name ID format
    pub name_id_format: Option<String>,
}
