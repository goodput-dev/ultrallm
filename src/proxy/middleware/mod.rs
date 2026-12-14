//! Middleware implementations

pub mod rate_limiter;

use axum::{
    extract::{Request, State},
    http::{HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use std::time::Instant;
use uuid::Uuid;

use super::routes::ErrorResponse;
use super::server::AppState;
use crate::proxy::auth::Permission;
use crate::proxy::routes;

/// Correlation ID for request tracing
#[derive(Clone, Debug)]
pub struct CorrelationId(pub String);

impl CorrelationId {
    /// Generate a new correlation ID
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    /// Get the correlation ID string
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for CorrelationId {
    fn default() -> Self {
        Self::new()
    }
}

/// Header name for correlation ID
pub const CORRELATION_ID_HEADER: &str = "x-correlation-id";

/// Correlation ID middleware
///
/// Extracts or generates a correlation ID for each request.
/// The correlation ID is:
/// 1. Extracted from the `x-correlation-id` header if present
/// 2. Generated as a new UUID if not present
/// 3. Added to request extensions for use in handlers
/// 4. Added to response headers for client visibility
pub async fn correlation_id_middleware(mut request: Request, next: Next) -> Response {
    // Extract existing correlation ID or generate new one
    let correlation_id = request
        .headers()
        .get(CORRELATION_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(|s| CorrelationId(s.to_string()))
        .unwrap_or_else(CorrelationId::new);

    // Store in request extensions for use in handlers and logging
    request.extensions_mut().insert(correlation_id.clone());

    // Add correlation ID to tracing span
    let correlation_id_str = correlation_id.0.clone();
    tracing::Span::current().record("correlation_id", &correlation_id_str);

    // Run the next handler
    let mut response = next.run(request).await;

    // Add correlation ID to response headers
    if let Ok(value) = HeaderValue::from_str(&correlation_id_str) {
        response.headers_mut().insert(CORRELATION_ID_HEADER, value);
    }

    response
}

pub use rate_limiter::RateLimiter;

fn error_response(status: StatusCode, error_code: &str, message: impl Into<String>) -> Response {
    let error = ErrorResponse::new(error_code, status.as_str(), message.into());
    (status, Json(error)).into_response()
}

/// Headers other API clients put the proxy key in: Anthropic SDKs send `x-api-key`,
/// Azure-style clients `api-key`, Google GenAI SDKs `x-goog-api-key`.
pub const ALTERNATE_KEY_HEADERS: [&str; 3] = ["x-api-key", "api-key", "x-goog-api-key"];

/// Marker in the request extensions: the `Authorization` header was not sent by the
/// client but built by [`auth_middleware`] from one of [`ALTERNATE_KEY_HEADERS`].
#[derive(Clone, Debug)]
pub struct SynthesizedAuthorization {
    /// The header the key came from.
    pub source: &'static str,
}

/// When a request has no `Authorization` header but carries its key in one of
/// [`ALTERNATE_KEY_HEADERS`], add `Authorization: Bearer <key>` so authentication, rate
/// limiting and the handlers all see the same credential (LiteLLM accepts these headers too).
fn normalize_credentials(request: &mut Request) {
    if request.headers().contains_key("authorization") {
        return;
    }
    for name in ALTERNATE_KEY_HEADERS {
        let Some(key) = request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|k| !k.is_empty())
        else {
            continue;
        };
        let key = key.strip_prefix("Bearer ").unwrap_or(key);
        if let Ok(value) = HeaderValue::from_str(&format!("Bearer {key}")) {
            request.headers_mut().insert("authorization", value);
            request
                .extensions_mut()
                .insert(SynthesizedAuthorization { source: name });
        }
        return;
    }
}

/// Set by the batch processor, together with the master key, to run a batch line as the
/// API key that submitted the batch. Honoured only alongside the master key and always
/// removed from the request before it reaches a handler.
pub const BATCH_API_KEY_ID_HEADER: &str = "x-ultrallm-batch-api-key-id";
/// As [`BATCH_API_KEY_ID_HEADER`], for a batch submitted with a user's JWT.
pub const BATCH_USER_ID_HEADER: &str = "x-ultrallm-batch-user-id";

/// Remove the batch identity headers; returns `Some((key_id, user_id))` if either was sent.
/// A present but unparsable value is `Err`, so it fails closed instead of running the
/// line as the master key.
#[allow(clippy::type_complexity)]
fn take_batch_identity(request: &mut Request) -> Result<Option<(Option<Uuid>, Option<Uuid>)>, ()> {
    let mut parse = |name: &str| -> Result<Option<Uuid>, ()> {
        match request.headers_mut().remove(name) {
            None => Ok(None),
            Some(v) => v
                .to_str()
                .ok()
                .and_then(|s| Uuid::parse_str(s.trim()).ok())
                .map(Some)
                .ok_or(()),
        }
    };
    let key = parse(BATCH_API_KEY_ID_HEADER)?;
    let user = parse(BATCH_USER_ID_HEADER)?;
    Ok(if key.is_none() && user.is_none() {
        None
    } else {
        Some((key, user))
    })
}

/// Authentication middleware
pub async fn auth_middleware(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    normalize_credentials(&mut request);
    let batch_identity = take_batch_identity(&mut request);

    // Extract authorization header
    let auth_header = request
        .headers()
        .get("authorization")
        .and_then(|h| h.to_str().ok());

    // Authenticate request
    match state.auth_service.authenticate_request(auth_header).await {
        Ok(auth_result) => {
            // A batch line: the processor holds the master key and names the batch's
            // owner, whose permissions, model allow-list, budgets and limits then apply.
            // From any other caller the headers were dropped above and mean nothing.
            let auth_result = match (&auth_result, batch_identity) {
                (super::auth::AuthResult::MasterKey, Err(())) => {
                    return error_response(
                        StatusCode::UNAUTHORIZED,
                        "authentication_failed",
                        "Invalid batch owner".to_string(),
                    );
                }
                (super::auth::AuthResult::MasterKey, Ok(Some((key_id, user_id)))) => {
                    match state.auth_service.authenticate_as(key_id, user_id).await {
                        Ok(owner) => owner,
                        Err(err) => {
                            return error_response(
                                StatusCode::UNAUTHORIZED,
                                "authentication_failed",
                                err.to_string(),
                            )
                        }
                    }
                }
                _ => auth_result,
            };
            // Store auth result in request extensions for use in handlers
            request.extensions_mut().insert(auth_result);
            next.run(request).await
        }
        Err(err) => error_response(
            StatusCode::UNAUTHORIZED,
            "authentication_failed",
            err.to_string(),
        ),
    }
}

/// Metrics middleware
pub async fn metrics_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let start = Instant::now();
    let method = request.method().clone();
    let uri = request.uri().clone();

    let response = next.run(request).await;

    let duration = start.elapsed();
    let status = response.status();

    // Record metrics
    if let Err(err) = state
        .metrics_service
        .record_request(
            method.as_str(),
            uri.path(),
            status.as_u16(),
            duration.as_millis() as u64,
        )
        .await
    {
        tracing::warn!("Failed to record metrics: {}", err);
    }

    response
}

/// Rate limiting middleware
pub async fn rate_limit_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    // Extract auth result from request extensions (set by auth_middleware)
    let auth_result = request.extensions().get::<super::auth::AuthResult>();

    // Keys, users and the master key are limited only by the limits set on them
    // (`governance_middleware`), as in LiteLLM; there is no default per-key limit.
    // Unauthenticated requests are limited per client IP.
    let (rate_limit_rpm, identifier) = match auth_result {
        Some(super::auth::AuthResult::ApiKey(..))
        | Some(super::auth::AuthResult::User(_))
        | Some(super::auth::AuthResult::MasterKey) => return next.run(request).await,
        _ => {
            let client_ip = extract_client_ip(&request);
            (10, format!("ip:{}", client_ip))
        }
    };

    // Check rate limit
    if !state
        .rate_limiter
        .is_allowed(&identifier, rate_limit_rpm)
        .await
    {
        return error_response(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limit_exceeded",
            format!(
                "Rate limit of {} requests per minute exceeded",
                rate_limit_rpm
            ),
        );
    }

    next.run(request).await
}

/// Ensure request has admin permissions
pub async fn admin_guard_middleware(request: Request, next: Next) -> Response {
    if let Err(response) = enforce_permissions(&request, &[Permission::Admin]) {
        return response;
    }
    next.run(request).await
}

/// Ensure request carries valid credentials (any user, API key or the master key)
pub async fn authenticated_guard_middleware(request: Request, next: Next) -> Response {
    if let Err(response) = enforce_permissions(&request, &[]) {
        return response;
    }
    next.run(request).await
}

/// Ensure request has metrics permissions
pub async fn metrics_guard_middleware(request: Request, next: Next) -> Response {
    if let Err(response) = enforce_permissions(&request, &[Permission::Metrics]) {
        return response;
    }
    next.run(request).await
}

fn enforce_permissions(request: &Request, permissions: &[Permission]) -> Result<(), Response> {
    if let Some(auth_result) = request.extensions().get::<super::auth::AuthResult>() {
        match routes::require_permissions(auth_result, permissions) {
            Ok(_) => Ok(()),
            Err((status, body)) => Err((status, body).into_response()),
        }
    } else {
        Err(error_response(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Authentication required",
        ))
    }
}

/// Route permission middleware
///
/// Checks `admin_only_routes` and `allowed_routes` configuration to enforce
/// route-level access control.
pub async fn route_permission_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();

    // Check if user is admin
    let is_admin = request
        .extensions()
        .get::<super::auth::AuthResult>()
        .map(|auth| match auth {
            super::auth::AuthResult::User(user) => user.is_admin,
            super::auth::AuthResult::ApiKey(_, user) => {
                user.as_ref().map(|u| u.is_admin).unwrap_or(false)
            }
            super::auth::AuthResult::MasterKey => true,
            super::auth::AuthResult::None | super::auth::AuthResult::Failed(_) => false,
        })
        .unwrap_or(false);

    // Skip checks for admin users - they have full access
    if is_admin {
        return next.run(request).await;
    }

    // Check admin_only_routes
    if let Some(ref admin_routes) = state
        .config
        .general_settings
        .as_ref()
        .and_then(|s| s.admin_only_routes.clone())
    {
        for route in admin_routes.iter() {
            if path.starts_with(route) {
                tracing::debug!(
                    path = %path,
                    "Route requires admin access"
                );
                return error_response(
                    StatusCode::FORBIDDEN,
                    "insufficient_permissions",
                    "Route requires admin access",
                );
            }
        }
    }

    // Check allowed_routes (whitelist mode)
    // If allowed_routes is set, only those routes are accessible to non-admin users
    if let Some(ref allowed_routes) = state
        .config
        .general_settings
        .as_ref()
        .and_then(|s| s.allowed_routes.clone())
    {
        // Always allow health check endpoints
        let always_allowed = ["/health", "/ready"];
        if always_allowed.iter().any(|r| path.starts_with(r)) {
            return next.run(request).await;
        }

        // Check if path is in allowed routes
        let is_allowed = allowed_routes.iter().any(|r| path.starts_with(r));
        if !is_allowed {
            tracing::debug!(
                path = %path,
                "Route not in allowed_routes whitelist"
            );
            return error_response(
                StatusCode::FORBIDDEN,
                "insufficient_permissions",
                "Route not in allowed_routes whitelist",
            );
        }
    }

    next.run(request).await
}

/// Extract client IP address from request headers or connection info
///
/// Checks headers in order of preference:
/// 1. X-Forwarded-For (first IP in chain - original client)
/// 2. X-Real-IP (set by some reverse proxies)
/// 3. Falls back to "unknown" if no IP found
///
/// SECURITY: In production behind a reverse proxy, ensure the proxy
/// is configured to set these headers and strip any client-provided values.
fn extract_client_ip(request: &Request) -> String {
    // Check X-Forwarded-For first (for proxied requests)
    // Format: "client, proxy1, proxy2" - take the first one
    if let Some(forwarded) = request.headers().get("x-forwarded-for") {
        if let Ok(value) = forwarded.to_str() {
            if let Some(ip) = value.split(',').next() {
                let ip = ip.trim();
                if !ip.is_empty() {
                    return ip.to_string();
                }
            }
        }
    }

    // Check X-Real-IP header (set by nginx, etc.)
    if let Some(real_ip) = request.headers().get("x-real-ip") {
        if let Ok(value) = real_ip.to_str() {
            let ip = value.trim();
            if !ip.is_empty() {
                return ip.to_string();
            }
        }
    }

    // Check CF-Connecting-IP (Cloudflare)
    if let Some(cf_ip) = request.headers().get("cf-connecting-ip") {
        if let Ok(value) = cf_ip.to_str() {
            let ip = value.trim();
            if !ip.is_empty() {
                return ip.to_string();
            }
        }
    }

    // Fallback - could not determine IP
    "unknown".to_string()
}

/// Security headers middleware
///
/// Adds essential security headers to all responses to protect against common web vulnerabilities.
pub async fn security_headers_middleware(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();

    // X-Content-Type-Options: Prevents MIME type sniffing
    headers.insert(
        axum::http::header::HeaderName::from_static("x-content-type-options"),
        axum::http::header::HeaderValue::from_static("nosniff"),
    );

    // X-Frame-Options: Prevents clickjacking
    headers.insert(
        axum::http::header::HeaderName::from_static("x-frame-options"),
        axum::http::header::HeaderValue::from_static("DENY"),
    );

    // X-XSS-Protection: XSS filter (legacy but still useful)
    headers.insert(
        axum::http::header::HeaderName::from_static("x-xss-protection"),
        axum::http::header::HeaderValue::from_static("1; mode=block"),
    );

    // Referrer-Policy: Controls referrer information
    headers.insert(
        axum::http::header::HeaderName::from_static("referrer-policy"),
        axum::http::header::HeaderValue::from_static("strict-origin-when-cross-origin"),
    );

    // Content-Security-Policy: Restricts resource loading (API-focused)
    headers.insert(
        axum::http::header::HeaderName::from_static("content-security-policy"),
        axum::http::header::HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );

    // Cache-Control: Prevent caching of sensitive API responses
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::header::HeaderValue::from_static(
            "no-store, no-cache, must-revalidate, private",
        ),
    );

    // Permissions-Policy: Disable unnecessary browser features
    headers.insert(
        axum::http::header::HeaderName::from_static("permissions-policy"),
        axum::http::header::HeaderValue::from_static("accelerometer=(), camera=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), payment=(), usb=()"),
    );

    // Strict-Transport-Security: Enforce HTTPS
    // SECURITY: Tells browsers to only access the site via HTTPS for 1 year
    headers.insert(
        axum::http::header::HeaderName::from_static("strict-transport-security"),
        axum::http::header::HeaderValue::from_static("max-age=31536000; includeSubDomains"),
    );

    response
}
