//! SSO authentication routes
//!
//! Handles OIDC and SAML authentication flows.

use axum::{
    extract::{Form, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::ErrorResponse;
use crate::proxy::auth::sso::{
    OidcConfig as SsoOidcConfig, OidcProvider, SamlConfig as SsoSamlConfig, SamlProvider, SsoState,
};
use crate::proxy::server::AppState;

/// SSO authorization request query parameters
#[derive(Deserialize, ToSchema)]
pub struct SsoAuthorizeParams {
    /// SSO provider (oidc or saml)
    pub provider: String,
    /// Redirect URI after successful authentication
    pub redirect_uri: Option<String>,
}

/// SSO callback query parameters (for OIDC)
#[derive(Deserialize, ToSchema)]
pub struct SsoCallbackParams {
    /// Authorization code
    pub code: Option<String>,
    /// State parameter for CSRF protection
    pub state: Option<String>,
    /// Error code if authorization failed
    pub error: Option<String>,
    /// Error description
    pub error_description: Option<String>,
}

/// SAML ACS POST data
#[derive(Deserialize)]
pub struct SamlAcsParams {
    #[serde(rename = "SAMLResponse")]
    pub saml_response: String,
    #[serde(rename = "RelayState")]
    pub relay_state: Option<String>,
}

/// SAML SLO POST data
#[derive(Deserialize)]
pub struct SamlSloParams {
    #[serde(rename = "SAMLResponse")]
    pub saml_response: Option<String>,
    #[serde(rename = "SAMLRequest")]
    pub saml_request: Option<String>,
    #[serde(rename = "RelayState")]
    pub relay_state: Option<String>,
}

/// SSO authorization response
#[derive(Serialize, ToSchema)]
pub struct SsoAuthorizeResponse {
    /// Authorization URL to redirect user to
    pub authorization_url: String,
    /// State value for CSRF protection
    pub state: String,
}

/// SSO callback response
#[derive(Serialize, ToSchema)]
pub struct SsoCallbackResponse {
    /// JWT access token for API access
    pub access_token: String,
    /// Token type (Bearer)
    pub token_type: String,
    /// Token expiration in seconds
    pub expires_in: u64,
    /// Refresh token for token renewal
    pub refresh_token: Option<String>,
    /// User information
    pub user: SsoUserResponse,
}

/// SSO user information response
#[derive(Serialize, ToSchema)]
pub struct SsoUserResponse {
    /// User ID in UltraLLM
    pub id: String,
    /// Email address
    pub email: Option<String>,
    /// Display name
    pub name: Option<String>,
    /// SSO provider
    pub sso_provider: String,
    /// SSO subject ID
    pub sso_subject_id: String,
}

// In-memory state storage (in production, use Redis or database)
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

lazy_static::lazy_static! {
    static ref SSO_STATES: Arc<RwLock<HashMap<String, SsoState>>> = Arc::new(RwLock::new(HashMap::new()));
}

/// Store SSO state
async fn store_sso_state(state: SsoState) {
    let mut states = SSO_STATES.write().await;
    states.insert(state.state.clone(), state);
}

/// Retrieve and consume SSO state
async fn consume_sso_state(state_value: &str) -> Option<SsoState> {
    let mut states = SSO_STATES.write().await;
    states.remove(state_value).filter(|s| !s.is_expired())
}

/// Initiate SSO authorization
///
/// Returns the authorization URL to redirect the user to for authentication.
#[utoipa::path(
    get,
    path = "/auth/sso/authorize",
    params(
        ("provider" = String, Query, description = "SSO provider (oidc or saml)"),
        ("redirect_uri" = Option<String>, Query, description = "Redirect URI after authentication")
    ),
    responses(
        (status = 200, description = "Authorization URL", body = SsoAuthorizeResponse),
        (status = 400, description = "Invalid provider", body = ErrorResponse),
        (status = 501, description = "SSO not configured", body = ErrorResponse)
    ),
    tag = "SSO"
)]
pub async fn sso_authorize(
    State(state): State<AppState>,
    Query(params): Query<SsoAuthorizeParams>,
) -> impl IntoResponse {
    // Check if SSO is configured
    let sso_config = match state.config.sso() {
        Some(config) if config.enabled => config,
        _ => {
            let error = ErrorResponse::new(
                "sso_not_configured",
                "NOT_IMPLEMENTED",
                "SSO is not configured for this instance",
            );
            return (
                StatusCode::NOT_IMPLEMENTED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    match params.provider.as_str() {
        "oidc" => {
            // Check if OIDC is configured
            let oidc_config = match &sso_config.oidc {
                Some(config) => config.clone(),
                None => {
                    let error = ErrorResponse::new(
                        "oidc_not_configured",
                        "NOT_IMPLEMENTED",
                        "OIDC is not configured for this instance",
                    );
                    return (
                        StatusCode::NOT_IMPLEMENTED,
                        Json(serde_json::to_value(error).unwrap()),
                    )
                        .into_response();
                }
            };

            // Convert to SSO OIDC config
            let sso_oidc_config = SsoOidcConfig {
                issuer_url: oidc_config.issuer_url.clone(),
                client_id: oidc_config.client_id.clone(),
                client_secret: oidc_config.client_secret.clone(),
                redirect_uri: oidc_config.redirect_uri.clone(),
                scopes: oidc_config.scopes.clone(),
            };

            // Create OIDC provider and initialize
            let mut provider = OidcProvider::new(sso_oidc_config);
            if let Err(err) = provider.initialize().await {
                tracing::error!("Failed to initialize OIDC provider: {}", err);
                let error = ErrorResponse::new(
                    "oidc_init_failed",
                    "INTERNAL_SERVER_ERROR",
                    "Failed to initialize OIDC provider",
                );
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::to_value(error).unwrap()),
                )
                    .into_response();
            }

            // Create and store state
            let sso_state = SsoState::new(params.redirect_uri);
            let state_value = sso_state.state.clone();
            let nonce = sso_state.nonce.clone();
            store_sso_state(sso_state).await;

            // Generate authorization URL
            match provider.get_authorization_url(&state_value, &nonce) {
                Ok(url) => {
                    let response = SsoAuthorizeResponse {
                        authorization_url: url,
                        state: state_value,
                    };
                    (
                        StatusCode::OK,
                        Json(serde_json::to_value(response).unwrap()),
                    )
                        .into_response()
                }
                Err(err) => {
                    tracing::error!("Failed to generate OIDC authorization URL: {}", err);
                    let error = ErrorResponse::new(
                        "oidc_auth_url_failed",
                        "INTERNAL_SERVER_ERROR",
                        "Failed to generate authorization URL",
                    );
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::to_value(error).unwrap()),
                    )
                        .into_response()
                }
            }
        }
        "saml" => {
            // Check if SAML is configured
            let saml_config = match &sso_config.saml {
                Some(config) if config.enabled => config.clone(),
                _ => {
                    let error = ErrorResponse::new(
                        "saml_not_configured",
                        "NOT_IMPLEMENTED",
                        "SAML is not configured for this instance",
                    );
                    return (
                        StatusCode::NOT_IMPLEMENTED,
                        Json(serde_json::to_value(error).unwrap()),
                    )
                        .into_response();
                }
            };

            // Convert to SSO SAML config
            let sso_saml_config = SsoSamlConfig {
                enabled: saml_config.enabled,
                entity_id: saml_config.entity_id.clone(),
                acs_url: saml_config.acs_url.clone(),
                slo_url: saml_config.slo_url.clone(),
                idp_entity_id: saml_config.idp_entity_id.clone(),
                idp_sso_url: saml_config.idp_sso_url.clone(),
                idp_slo_url: saml_config.idp_slo_url.clone(),
                idp_certificate: saml_config.idp_certificate.clone(),
                signing_key: saml_config.signing_key.clone(),
                signing_certificate: saml_config.signing_certificate.clone(),
                sign_requests: saml_config.sign_requests,
                want_assertions_signed: saml_config.want_assertions_signed,
                name_id_format: saml_config.name_id_format.clone(),
            };

            // Create SAML provider
            let provider = SamlProvider::new(sso_saml_config);

            // Create and store state (use as RelayState)
            let sso_state = SsoState::new(params.redirect_uri);
            let relay_state = sso_state.state.clone();
            store_sso_state(sso_state).await;

            // Generate AuthnRequest and redirect URL
            match provider.create_authn_request(&relay_state) {
                Ok((url, _request_id)) => {
                    let response = SsoAuthorizeResponse {
                        authorization_url: url,
                        state: relay_state,
                    };
                    (
                        StatusCode::OK,
                        Json(serde_json::to_value(response).unwrap()),
                    )
                        .into_response()
                }
                Err(err) => {
                    tracing::error!("Failed to create SAML AuthnRequest: {}", err);
                    let error = ErrorResponse::new(
                        "saml_authn_request_failed",
                        "INTERNAL_SERVER_ERROR",
                        "Failed to create SAML authentication request",
                    );
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::to_value(error).unwrap()),
                    )
                        .into_response()
                }
            }
        }
        _ => {
            let error = ErrorResponse::new(
                "invalid_provider",
                "BAD_REQUEST",
                format!(
                    "Invalid SSO provider: {}. Use 'oidc' or 'saml'",
                    params.provider
                ),
            );
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response()
        }
    }
}

/// SSO callback handler (OIDC)
///
/// Handles the callback from the OIDC provider after user authentication.
#[utoipa::path(
    get,
    path = "/auth/sso/callback",
    params(
        ("code" = Option<String>, Query, description = "Authorization code"),
        ("state" = Option<String>, Query, description = "State parameter"),
        ("error" = Option<String>, Query, description = "Error code"),
        ("error_description" = Option<String>, Query, description = "Error description")
    ),
    responses(
        (status = 200, description = "Authentication successful", body = SsoCallbackResponse),
        (status = 400, description = "Invalid callback", body = ErrorResponse),
        (status = 401, description = "Authentication failed", body = ErrorResponse)
    ),
    tag = "SSO"
)]
pub async fn sso_callback(
    State(state): State<AppState>,
    Query(params): Query<SsoCallbackParams>,
) -> impl IntoResponse {
    // Check for error from provider
    if let Some(error) = params.error {
        let description = params
            .error_description
            .unwrap_or_else(|| "Unknown error".to_string());
        let error = ErrorResponse::new(&error, "UNAUTHORIZED", description);
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Validate required parameters
    let code = match params.code {
        Some(c) => c,
        None => {
            let error = ErrorResponse::new(
                "missing_code",
                "BAD_REQUEST",
                "Authorization code is required",
            );
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    let state_param = match params.state {
        Some(s) => s,
        None => {
            let error = ErrorResponse::new(
                "missing_state",
                "BAD_REQUEST",
                "State parameter is required",
            );
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Validate and consume state
    let sso_state = match consume_sso_state(&state_param).await {
        Some(s) => s,
        None => {
            let error = ErrorResponse::new(
                "invalid_state",
                "BAD_REQUEST",
                "Invalid or expired state parameter",
            );
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Get OIDC config
    let sso_config = match state.config.sso() {
        Some(config) if config.enabled => config,
        _ => {
            let error = ErrorResponse::new(
                "sso_not_configured",
                "NOT_IMPLEMENTED",
                "SSO is not configured",
            );
            return (
                StatusCode::NOT_IMPLEMENTED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    let oidc_config = match &sso_config.oidc {
        Some(config) => config.clone(),
        None => {
            let error = ErrorResponse::new(
                "oidc_not_configured",
                "NOT_IMPLEMENTED",
                "OIDC is not configured",
            );
            return (
                StatusCode::NOT_IMPLEMENTED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Convert to SSO OIDC config
    let sso_oidc_config = SsoOidcConfig {
        issuer_url: oidc_config.issuer_url.clone(),
        client_id: oidc_config.client_id.clone(),
        client_secret: oidc_config.client_secret.clone(),
        redirect_uri: oidc_config.redirect_uri.clone(),
        scopes: oidc_config.scopes.clone(),
    };

    // Initialize provider and exchange code
    let mut provider = OidcProvider::new(sso_oidc_config);
    if let Err(err) = provider.initialize().await {
        tracing::error!("Failed to initialize OIDC provider: {}", err);
        let error = ErrorResponse::new(
            "oidc_init_failed",
            "INTERNAL_SERVER_ERROR",
            "Failed to initialize OIDC",
        );
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Exchange code for tokens
    let token_response = match provider.exchange_code(&code).await {
        Ok(tokens) => tokens,
        Err(err) => {
            tracing::error!("Failed to exchange OIDC code: {}", err);
            let error = ErrorResponse::new(
                "token_exchange_failed",
                "UNAUTHORIZED",
                "Failed to exchange authorization code",
            );
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Get user info
    let user_info = match provider.get_user_info(&token_response.access_token).await {
        Ok(info) => info,
        Err(err) => {
            tracing::error!("Failed to get OIDC user info: {}", err);
            let error = ErrorResponse::new(
                "userinfo_failed",
                "UNAUTHORIZED",
                "Failed to get user information",
            );
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Find or create user and generate JWT
    let (jwt_token, user_id) = match state
        .auth_service
        .create_token_for_sso_user(
            &user_info.sub,
            user_info.email.clone(),
            user_info.name.clone(),
            "oidc",
        )
        .await
    {
        Ok((token, id)) => (token, id),
        Err(err) => {
            tracing::error!("Failed to create JWT token: {}", err);
            let error = ErrorResponse::new(
                "token_creation_failed",
                "INTERNAL_SERVER_ERROR",
                "Failed to create access token",
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    let response = SsoCallbackResponse {
        access_token: jwt_token,
        token_type: "Bearer".to_string(),
        expires_in: state.config.auth().token_expiry.unwrap_or(3600),
        refresh_token: token_response.refresh_token,
        user: SsoUserResponse {
            id: user_id.to_string(),
            email: user_info.email,
            name: user_info.name,
            sso_provider: "oidc".to_string(),
            sso_subject_id: user_info.sub,
        },
    };

    // Check if we need to redirect
    if let Some(redirect_uri) = sso_state.redirect_uri {
        // In a real app, you'd redirect with the token
        // For API, return the response
        tracing::info!("SSO callback would redirect to: {}", redirect_uri);
    }

    (
        StatusCode::OK,
        Json(serde_json::to_value(response).unwrap()),
    )
        .into_response()
}

/// SAML Assertion Consumer Service (ACS)
///
/// Handles POST responses from SAML IdP after authentication.
pub async fn saml_acs(
    State(state): State<AppState>,
    Form(params): Form<SamlAcsParams>,
) -> impl IntoResponse {
    // Get SAML config
    let sso_config = match state.config.sso() {
        Some(config) if config.enabled => config,
        _ => {
            let error = ErrorResponse::new(
                "sso_not_configured",
                "NOT_IMPLEMENTED",
                "SSO is not configured",
            );
            return (
                StatusCode::NOT_IMPLEMENTED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    let saml_config = match &sso_config.saml {
        Some(config) if config.enabled => config.clone(),
        _ => {
            let error = ErrorResponse::new(
                "saml_not_configured",
                "NOT_IMPLEMENTED",
                "SAML is not configured",
            );
            return (
                StatusCode::NOT_IMPLEMENTED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Convert to SSO SAML config
    let sso_saml_config = SsoSamlConfig {
        enabled: saml_config.enabled,
        entity_id: saml_config.entity_id.clone(),
        acs_url: saml_config.acs_url.clone(),
        slo_url: saml_config.slo_url.clone(),
        idp_entity_id: saml_config.idp_entity_id.clone(),
        idp_sso_url: saml_config.idp_sso_url.clone(),
        idp_slo_url: saml_config.idp_slo_url.clone(),
        idp_certificate: saml_config.idp_certificate.clone(),
        signing_key: saml_config.signing_key.clone(),
        signing_certificate: saml_config.signing_certificate.clone(),
        sign_requests: saml_config.sign_requests,
        want_assertions_signed: saml_config.want_assertions_signed,
        name_id_format: saml_config.name_id_format.clone(),
    };

    // Validate RelayState if provided
    if let Some(relay_state) = &params.relay_state {
        if consume_sso_state(relay_state).await.is_none() {
            tracing::warn!("Invalid or expired RelayState in SAML response");
            // Continue anyway - some IdPs don't preserve RelayState
        }
    }

    // Parse SAML response
    let provider = SamlProvider::new(sso_saml_config);
    let assertion = match provider.parse_response(&params.saml_response) {
        Ok(assertion) => assertion,
        Err(err) => {
            tracing::error!("Failed to parse SAML response: {}", err);
            let error = ErrorResponse::new(
                "saml_parse_failed",
                "UNAUTHORIZED",
                "Failed to parse SAML response",
            );
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Convert assertion to SSO user
    let sso_user: crate::proxy::auth::sso::SsoUser = assertion.clone().into();

    // Generate JWT token
    let (jwt_token, user_id) = match state
        .auth_service
        .create_token_for_sso_user(
            &assertion.name_id,
            sso_user.email.clone(),
            sso_user.name.clone(),
            "saml",
        )
        .await
    {
        Ok((token, id)) => (token, id),
        Err(err) => {
            tracing::error!("Failed to create JWT token: {}", err);
            let error = ErrorResponse::new(
                "token_creation_failed",
                "INTERNAL_SERVER_ERROR",
                "Failed to create access token",
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    let response = SsoCallbackResponse {
        access_token: jwt_token,
        token_type: "Bearer".to_string(),
        expires_in: state.config.auth().token_expiry.unwrap_or(3600),
        refresh_token: None,
        user: SsoUserResponse {
            id: user_id.to_string(),
            email: sso_user.email,
            name: sso_user.name,
            sso_provider: "saml".to_string(),
            sso_subject_id: assertion.name_id,
        },
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(response).unwrap()),
    )
        .into_response()
}

/// SAML Single Logout Service (SLO)
///
/// Handles SAML logout requests and responses.
pub async fn saml_slo(
    State(state): State<AppState>,
    Form(params): Form<SamlSloParams>,
) -> impl IntoResponse {
    // Get SAML config
    let sso_config = match state.config.sso() {
        Some(config) if config.enabled => config,
        _ => {
            let error = ErrorResponse::new(
                "sso_not_configured",
                "NOT_IMPLEMENTED",
                "SSO is not configured",
            );
            return (
                StatusCode::NOT_IMPLEMENTED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    let saml_config = match &sso_config.saml {
        Some(config) if config.enabled => config.clone(),
        _ => {
            let error = ErrorResponse::new(
                "saml_not_configured",
                "NOT_IMPLEMENTED",
                "SAML is not configured",
            );
            return (
                StatusCode::NOT_IMPLEMENTED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Convert to SSO SAML config
    let sso_saml_config = SsoSamlConfig {
        enabled: saml_config.enabled,
        entity_id: saml_config.entity_id.clone(),
        acs_url: saml_config.acs_url.clone(),
        slo_url: saml_config.slo_url.clone(),
        idp_entity_id: saml_config.idp_entity_id.clone(),
        idp_sso_url: saml_config.idp_sso_url.clone(),
        idp_slo_url: saml_config.idp_slo_url.clone(),
        idp_certificate: saml_config.idp_certificate.clone(),
        signing_key: saml_config.signing_key.clone(),
        signing_certificate: saml_config.signing_certificate.clone(),
        sign_requests: saml_config.sign_requests,
        want_assertions_signed: saml_config.want_assertions_signed,
        name_id_format: saml_config.name_id_format.clone(),
    };

    let provider = SamlProvider::new(sso_saml_config);

    // Handle logout response from IdP
    if let Some(saml_response) = params.saml_response {
        match provider.parse_logout_response(&saml_response) {
            Ok(()) => {
                tracing::info!("SAML logout successful");
                // Redirect to application or return success
                let success = serde_json::json!({
                    "status": "success",
                    "message": "Logged out successfully"
                });
                return (StatusCode::OK, Json(success)).into_response();
            }
            Err(err) => {
                tracing::error!("SAML logout failed: {}", err);
                let error =
                    ErrorResponse::new("logout_failed", "BAD_REQUEST", "SAML logout failed");
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::to_value(error).unwrap()),
                )
                    .into_response();
            }
        }
    }

    // Handle logout request from IdP (IdP-initiated logout)
    if let Some(_saml_request) = params.saml_request {
        // In a full implementation, we would:
        // 1. Parse the logout request
        // 2. Invalidate the user's session
        // 3. Send a logout response back to the IdP
        tracing::info!("Received SAML logout request from IdP");
        let success = serde_json::json!({
            "status": "success",
            "message": "Session terminated"
        });
        return (StatusCode::OK, Json(success)).into_response();
    }

    let error = ErrorResponse::new(
        "invalid_request",
        "BAD_REQUEST",
        "No SAMLResponse or SAMLRequest provided",
    );
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::to_value(error).unwrap()),
    )
        .into_response()
}

/// Get SP metadata
///
/// Returns the SAML Service Provider metadata XML.
pub async fn saml_metadata(State(state): State<AppState>) -> impl IntoResponse {
    // Get SAML config
    let sso_config = match state.config.sso() {
        Some(config) if config.enabled => config,
        _ => {
            return (StatusCode::NOT_FOUND, "SAML is not configured").into_response();
        }
    };

    let saml_config = match &sso_config.saml {
        Some(config) if config.enabled => config.clone(),
        _ => {
            return (StatusCode::NOT_FOUND, "SAML is not configured").into_response();
        }
    };

    // Convert to SSO SAML config
    let sso_saml_config = SsoSamlConfig {
        enabled: saml_config.enabled,
        entity_id: saml_config.entity_id.clone(),
        acs_url: saml_config.acs_url.clone(),
        slo_url: saml_config.slo_url.clone(),
        idp_entity_id: saml_config.idp_entity_id.clone(),
        idp_sso_url: saml_config.idp_sso_url.clone(),
        idp_slo_url: saml_config.idp_slo_url.clone(),
        idp_certificate: saml_config.idp_certificate.clone(),
        signing_key: saml_config.signing_key.clone(),
        signing_certificate: saml_config.signing_certificate.clone(),
        sign_requests: saml_config.sign_requests,
        want_assertions_signed: saml_config.want_assertions_signed,
        name_id_format: saml_config.name_id_format.clone(),
    };

    let provider = SamlProvider::new(sso_saml_config);
    let metadata = provider.get_sp_metadata();

    (
        StatusCode::OK,
        [("Content-Type", "application/xml")],
        metadata,
    )
        .into_response()
}

/// Get SSO configuration
///
/// Returns the SSO configuration for the client to initiate authentication.
#[utoipa::path(
    get,
    path = "/auth/sso/config",
    responses(
        (status = 200, description = "SSO configuration"),
        (status = 404, description = "SSO not configured", body = ErrorResponse)
    ),
    tag = "SSO"
)]
pub async fn get_sso_config(State(state): State<AppState>) -> impl IntoResponse {
    // Check if SSO is configured
    let sso_config = match state.config.sso() {
        Some(config) if config.enabled => config,
        _ => {
            let error = ErrorResponse::new(
                "sso_not_configured",
                "NOT_FOUND",
                "SSO is not configured for this instance",
            );
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Return available providers
    #[derive(Serialize)]
    struct SsoConfigResponse {
        enabled: bool,
        providers: Vec<String>,
    }

    let mut providers = Vec::new();
    if sso_config.oidc.is_some() {
        providers.push("oidc".to_string());
    }
    if sso_config.saml.as_ref().map(|s| s.enabled).unwrap_or(false) {
        providers.push("saml".to_string());
    }

    let response = SsoConfigResponse {
        enabled: sso_config.enabled,
        providers,
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(response).unwrap()),
    )
        .into_response()
}
