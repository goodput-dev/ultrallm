//! Pass-through endpoint handlers
//!
//! Allows forwarding requests to external services without modification.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::IntoResponse,
};
use bytes::Bytes;
use std::net::IpAddr;

use crate::proxy::server::AppState;

/// Check if a host is a private/internal IP address (SSRF protection)
fn is_private_or_internal_host(host: &str) -> bool {
    // Check for localhost variants
    if host == "localhost" || host == "127.0.0.1" || host == "::1" {
        return true;
    }

    // Check for metadata service endpoints (cloud providers)
    if host == "169.254.169.254" || host == "metadata.google.internal" {
        return true;
    }

    // Try to parse as IP address
    if let Ok(ip) = host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(ipv4) => {
                // Private IPv4 ranges
                ipv4.is_private() ||
                ipv4.is_loopback() ||
                ipv4.is_link_local() ||
                // 169.254.0.0/16 (link-local / metadata)
                (ipv4.octets()[0] == 169 && ipv4.octets()[1] == 254) ||
                // 127.0.0.0/8 (loopback)
                ipv4.octets()[0] == 127 ||
                // 0.0.0.0
                ipv4.is_unspecified()
            }
            IpAddr::V6(ipv6) => {
                ipv6.is_loopback() ||
                ipv6.is_unspecified() ||
                // Unique local (fc00::/7)
                (ipv6.segments()[0] & 0xfe00) == 0xfc00 ||
                // Link-local (fe80::/10)
                (ipv6.segments()[0] & 0xffc0) == 0xfe80
            }
        }
    } else {
        // Not an IP, check for internal-looking hostnames
        host.ends_with(".internal")
            || host.ends_with(".local")
            || host.ends_with(".localhost")
            || host.contains(".svc.cluster") // Kubernetes service
    }
}

/// Validate target URL for SSRF protection
fn validate_target_url(url: &str) -> Result<(), &'static str> {
    let parsed = match reqwest::Url::parse(url) {
        Ok(u) => u,
        Err(_) => return Err("Invalid target URL format"),
    };

    // Must be HTTP or HTTPS
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Target URL must use HTTP or HTTPS");
    }

    // Check for private/internal hosts
    if let Some(host) = parsed.host_str() {
        if is_private_or_internal_host(host) {
            return Err("Target URL points to private/internal address (SSRF blocked)");
        }
    } else {
        return Err("Target URL must have a valid host");
    }

    Ok(())
}

/// Handle a pass-through request
///
/// This handler matches incoming requests against configured pass-through endpoints
/// and forwards them to the target URL.
pub async fn passthrough_handler(
    State(state): State<AppState>,
    method: Method,
    headers: HeaderMap,
    Path(path): Path<String>,
    body: Bytes,
) -> impl IntoResponse {
    // Find matching pass-through endpoint
    let endpoints = match &state.config.general_settings {
        Some(settings) => settings.pass_through_endpoints.clone().unwrap_or_default(),
        None => return (StatusCode::NOT_FOUND, "Endpoint not found").into_response(),
    };

    // Find the endpoint that matches this path
    let endpoint = endpoints.iter().find(|ep| {
        // Check if path matches (with or without leading slash)
        let ep_path = ep.path.trim_start_matches('/');
        let req_path = path.trim_start_matches('/');
        req_path.starts_with(ep_path)
    });

    let endpoint = match endpoint {
        Some(ep) => ep,
        None => return (StatusCode::NOT_FOUND, "Pass-through endpoint not found").into_response(),
    };

    // Check if method is allowed
    if let Some(ref allowed_methods) = endpoint.methods {
        let method_str = method.as_str().to_uppercase();
        if !allowed_methods
            .iter()
            .any(|m| m.to_uppercase() == method_str)
        {
            return (StatusCode::METHOD_NOT_ALLOWED, "Method not allowed").into_response();
        }
    }

    // Build the target URL
    let target_base = endpoint.target.trim_end_matches('/');
    let remaining_path = path
        .trim_start_matches('/')
        .strip_prefix(endpoint.path.trim_start_matches('/'))
        .unwrap_or("")
        .trim_start_matches('/');

    let target_url = if remaining_path.is_empty() {
        target_base.to_string()
    } else {
        format!("{}/{}", target_base, remaining_path)
    };

    // Security: Validate target URL to prevent SSRF attacks
    if let Err(msg) = validate_target_url(&target_url) {
        tracing::warn!(
            "SSRF protection blocked pass-through request to {}: {}",
            target_url,
            msg
        );
        return (StatusCode::FORBIDDEN, msg).into_response();
    }

    // Build the forwarded request
    let client = reqwest::Client::new();
    let mut request_builder = match method {
        Method::GET => client.get(&target_url),
        Method::POST => client.post(&target_url),
        Method::PUT => client.put(&target_url),
        Method::DELETE => client.delete(&target_url),
        Method::PATCH => client.patch(&target_url),
        Method::HEAD => client.head(&target_url),
        _ => return (StatusCode::METHOD_NOT_ALLOWED, "Unsupported method").into_response(),
    };

    // Forward specified headers
    if let Some(ref forward_headers) = endpoint.forward_headers {
        for header_name in forward_headers {
            if let Some(header_value) = headers.get(header_name.as_str()) {
                if let Ok(name) = header_name.parse::<reqwest::header::HeaderName>() {
                    if let Ok(value) =
                        reqwest::header::HeaderValue::from_bytes(header_value.as_bytes())
                    {
                        request_builder = request_builder.header(name, value);
                    }
                }
            }
        }
    } else {
        // Forward common headers by default
        for (name, value) in headers.iter() {
            let name_str = name.as_str().to_lowercase();
            // Skip hop-by-hop headers
            if ![
                "host",
                "connection",
                "keep-alive",
                "transfer-encoding",
                "te",
                "trailer",
                "upgrade",
            ]
            .contains(&name_str.as_str())
            {
                if let Ok(reqwest_name) = name_str.parse::<reqwest::header::HeaderName>() {
                    if let Ok(reqwest_value) =
                        reqwest::header::HeaderValue::from_bytes(value.as_bytes())
                    {
                        request_builder = request_builder.header(reqwest_name, reqwest_value);
                    }
                }
            }
        }
    }

    // Add additional configured headers
    if let Some(ref extra_headers) = endpoint.headers {
        for (name, value) in extra_headers {
            if let Ok(header_name) = name.parse::<reqwest::header::HeaderName>() {
                if let Ok(header_value) = value.parse::<reqwest::header::HeaderValue>() {
                    request_builder = request_builder.header(header_name, header_value);
                }
            }
        }
    }

    // Add body for methods that support it
    if !body.is_empty() && !matches!(method, Method::GET | Method::HEAD) {
        request_builder = request_builder.body(body.to_vec());
    }

    // Send the request
    let response = match request_builder.send().await {
        Ok(resp) => resp,
        Err(err) => {
            tracing::error!("Pass-through request failed: {}", err);
            return (
                StatusCode::BAD_GATEWAY,
                format!("Failed to forward request: {}", err),
            )
                .into_response();
        }
    };

    // Build the response
    let status = StatusCode::from_u16(response.status().as_u16())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

    let mut response_headers = HeaderMap::new();
    for (name, value) in response.headers() {
        let name_str = name.as_str().to_lowercase();
        // Skip hop-by-hop headers in response too
        if ![
            "connection",
            "keep-alive",
            "transfer-encoding",
            "te",
            "trailer",
            "upgrade",
        ]
        .contains(&name_str.as_str())
        {
            if let Ok(header_name) = name_str.parse::<HeaderName>() {
                if let Ok(header_value) = HeaderValue::from_bytes(value.as_bytes()) {
                    response_headers.insert(header_name, header_value);
                }
            }
        }
    }

    // Get response body
    let body_bytes = match response.bytes().await {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::error!("Failed to read pass-through response body: {}", err);
            return (
                StatusCode::BAD_GATEWAY,
                "Failed to read response from target",
            )
                .into_response();
        }
    };

    (status, response_headers, body_bytes).into_response()
}

/// Create routes for configured pass-through endpoints
///
/// This function is called during server initialization to register
/// all configured pass-through routes.
pub fn create_passthrough_routes(state: &AppState) -> Option<axum::Router> {
    let endpoints = state
        .config
        .general_settings
        .as_ref()?
        .pass_through_endpoints
        .as_ref()?;

    if endpoints.is_empty() {
        return None;
    }

    use axum::routing::any;

    let mut router = axum::Router::new();

    for endpoint in endpoints {
        let path_pattern = format!("/passthrough/{}", endpoint.path.trim_start_matches('/'));
        let wildcard_pattern = format!("{}/*rest", path_pattern);

        tracing::info!(
            "Registering pass-through endpoint: {} -> {}",
            path_pattern,
            endpoint.target
        );

        // Register the exact path and wildcard for sub-paths
        router = router
            .route(&path_pattern, any(passthrough_handler))
            .route(&wildcard_pattern, any(passthrough_handler));
    }

    Some(router.with_state(state.clone()))
}
