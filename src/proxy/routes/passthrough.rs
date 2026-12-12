//! Pass-through endpoints (LiteLLM-compatible).
//!
//! Two kinds, both forwarding the request (method, sub-path, query, body) unchanged and
//! streaming the upstream answer back unchanged:
//!
//! - **Provider routes** (`/openai/*`, `/openai_passthrough/*`, `/anthropic/*`,
//!   `/gemini/*`, `/cohere/*`, `/mistral/*`): the sub-path goes to the provider's API with
//!   the provider credentials of the proxy (a `model_list` deployment of that provider with
//!   `use_in_pass_through: true`, else the provider's `<PROVIDER>_API_KEY` environment
//!   variable, as LiteLLM does). The caller needs a valid proxy key; its own credentials
//!   are never forwarded.
//! - **Custom endpoints** from `general_settings.pass_through_endpoints`, served at their
//!   configured `path` (and sub-paths with `include_subpath: true`). They are dispatched
//!   from the router's fallback, so a configured path can never collide with a built-in
//!   route at startup; built-in routes win.
//!
//! See docs/PASS_THROUGH.md.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
    Json, Router,
};
use chrono::Utc;
use uuid::Uuid;

use crate::proxy::auth::{AuthResult, UserContext};
use crate::proxy::config::{ForwardHeaders, PassThroughEndpoint, ProxyConfig};
use crate::proxy::database::RequestLog;
use crate::proxy::routes::{require_permissions, ErrorResponse};
use crate::proxy::server::AppState;

/// Default upstream timeout (LiteLLM's `pass_through_request_timeout` default).
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(600);

/// Never sent upstream: hop-by-hop headers and headers the HTTP client sets itself.
const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authorization",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
    "host",
    "content-length",
    "accept-encoding",
];

/// Headers that carry the caller's proxy credentials.
const CREDENTIAL_HEADERS: &[&str] = &[
    "authorization",
    "x-api-key",
    "api-key",
    "x-goog-api-key",
    "cookie",
];

/// `x-pass-<name>: value` is forwarded as `<name>: value` (LiteLLM).
const PASS_PREFIX: &str = "x-pass-";

fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(DEFAULT_TIMEOUT)
            .build()
            .unwrap_or_default()
    })
}

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    let body = ErrorResponse::new(code, status.as_str(), message.into());
    (status, Json(body)).into_response()
}

// ---------------------------------------------------------------------------
// Paths and URLs
// ---------------------------------------------------------------------------

/// `sub` with `.`, `..` and empty segments resolved, so it can never climb above the
/// configured target. A trailing slash is kept.
pub(crate) fn resolve_subpath(sub: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in sub.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    let mut out = segments.join("/");
    if !out.is_empty() && sub.ends_with('/') {
        out.push('/');
    }
    out
}

/// `base` with `sub` appended to its path. A `v1/` prefix already present at the end of
/// the base path is not repeated (`https://api.openai.com/v1` + `v1/models`).
fn join_url(base: &str, sub: &str) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(base).map_err(|e| format!("invalid target URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("target URL must be http(s) with a host".into());
    }
    let sub = resolve_subpath(sub);
    if !sub.is_empty() {
        let base_path = url.path().trim_end_matches('/').to_string();
        let sub = if base_path.ends_with("/v1") {
            sub.strip_prefix("v1/").unwrap_or(&sub).to_string()
        } else {
            sub
        };
        url.set_path(&format!("{base_path}/{sub}"));
    }
    Ok(url)
}

/// Copies the client's query string onto `url`, minus `drop`.
fn copy_query(url: &mut reqwest::Url, query: Option<&str>, drop: &[&str]) {
    let Some(query) = query else {
        return;
    };
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
        .filter(|(k, _)| !drop.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if !pairs.is_empty() {
        url.query_pairs_mut().extend_pairs(pairs);
    }
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

/// The caller's validated identity. Uses what `auth_middleware` established from
/// `Authorization`, else a key sent in `x-api-key` / `api-key` / `x-goog-api-key`
/// (or, on `/gemini`, the `key` query parameter as Google clients send it).
async fn authenticate(
    state: &AppState,
    request: &axum::http::request::Parts,
    query_key: bool,
) -> Result<UserContext, Response> {
    let established = request.extensions.get::<AuthResult>();
    if let Some(result) = established {
        if !matches!(result, AuthResult::None) {
            return require_permissions(result, &[]).map_err(|e| e.into_response());
        }
    }
    let header_key = ["x-api-key", "api-key", "x-goog-api-key"]
        .iter()
        .find_map(|name| request.headers.get(*name)?.to_str().ok())
        .map(str::to_string);
    let key = header_key.or_else(|| {
        if !query_key {
            return None;
        }
        url::form_urlencoded::parse(request.uri.query()?.as_bytes())
            .find(|(k, _)| k == "key")
            .map(|(_, v)| v.into_owned())
    });
    let Some(key) = key.filter(|k| !k.trim().is_empty()) else {
        return Err(error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Authentication required",
        ));
    };
    let bearer = format!("Bearer {}", key.trim());
    match state.auth_service.authenticate_request(Some(&bearer)).await {
        Ok(result) => require_permissions(&result, &[]).map_err(|e| e.into_response()),
        Err(err) => Err(error(
            StatusCode::UNAUTHORIZED,
            "authentication_failed",
            err.to_string(),
        )),
    }
}

// ---------------------------------------------------------------------------
// Forwarding
// ---------------------------------------------------------------------------

struct Forward {
    method: Method,
    url: reqwest::Url,
    headers: reqwest::header::HeaderMap,
    body: bytes::Bytes,
    timeout: Duration,
}

fn insert_header(headers: &mut reqwest::header::HeaderMap, name: &str, value: &[u8]) {
    if let (Ok(name), Ok(value)) = (
        reqwest::header::HeaderName::from_bytes(name.as_bytes()),
        reqwest::header::HeaderValue::from_bytes(value),
    ) {
        headers.insert(name, value);
    }
}

/// Client headers that may go upstream: everything except hop-by-hop headers and, when
/// `strip_credentials`, the caller's proxy credentials. `x-pass-*` headers are unwrapped.
fn client_headers(
    headers: &HeaderMap,
    keep: impl Fn(&str) -> bool,
    strip_credentials: bool,
) -> reqwest::header::HeaderMap {
    let mut out = reqwest::header::HeaderMap::new();
    for (name, value) in headers {
        let name = name.as_str();
        if let Some(inner) = name.strip_prefix(PASS_PREFIX) {
            if !HOP_BY_HOP.contains(&inner) && !CREDENTIAL_HEADERS.contains(&inner) {
                insert_header(&mut out, inner, value.as_bytes());
            }
            continue;
        }
        if HOP_BY_HOP.contains(&name) || (strip_credentials && CREDENTIAL_HEADERS.contains(&name)) {
            continue;
        }
        if keep(name) {
            out.append(
                reqwest::header::HeaderName::from_bytes(name.as_bytes()).expect("valid name"),
                reqwest::header::HeaderValue::from_bytes(value.as_bytes()).expect("valid value"),
            );
        }
    }
    out
}

async fn send(forward: Forward) -> Result<Response, Response> {
    let mut builder = http_client()
        .request(forward.method, forward.url.clone())
        .headers(forward.headers)
        .timeout(forward.timeout);
    if !forward.body.is_empty() {
        builder = builder.body(forward.body);
    }
    let upstream = builder.send().await.map_err(|err| {
        tracing::warn!(url = %forward.url, "pass-through request failed: {err}");
        let status = if err.is_timeout() {
            StatusCode::GATEWAY_TIMEOUT
        } else {
            StatusCode::BAD_GATEWAY
        };
        error(
            status,
            "upstream_error",
            format!("Pass-through request failed: {err}"),
        )
    })?;

    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut headers = HeaderMap::new();
    for (name, value) in upstream.headers() {
        let lower = name.as_str();
        if HOP_BY_HOP.contains(&lower) || lower == "content-encoding" {
            continue;
        }
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(lower.as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            headers.append(name, value);
        }
    }
    let mut response = Response::new(Body::from_stream(upstream.bytes_stream()));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    Ok(response)
}

/// Records a pass-through call in the request log (no tokens or cost: the body is opaque).
fn log_call(
    state: &AppState,
    caller: Option<&UserContext>,
    label: String,
    path: &str,
    method: &Method,
    status: StatusCode,
    started: Instant,
) {
    let log = RequestLog {
        id: Uuid::new_v4(),
        user_id: caller.and_then(|c| c.user_id),
        api_key_id: caller.and_then(|c| c.api_key_id),
        model: label.clone(),
        provider: label,
        endpoint: path.to_string(),
        method: method.as_str().to_string(),
        status_code: status.as_u16() as i32,
        request_body: None,
        response_body: None,
        error_message: None,
        latency_ms: started.elapsed().as_millis() as i32,
        input_tokens: None,
        output_tokens: None,
        cost: None,
        created_at: Utc::now(),
    };
    let db = state.database.clone();
    tokio::spawn(async move {
        if let Err(err) = db.request_logs().create(log).await {
            tracing::warn!("Failed to log pass-through request: {}", err);
        }
    });
}

async fn read_body(body: Body) -> Result<bytes::Bytes, Response> {
    // The request size is already capped by the router's DefaultBodyLimit.
    axum::body::to_bytes(body, usize::MAX).await.map_err(|err| {
        error(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            format!("Failed to read request body: {err}"),
        )
    })
}

// ---------------------------------------------------------------------------
// Provider routes
// ---------------------------------------------------------------------------

/// How the provider expects its API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyStyle {
    /// `Authorization: Bearer <key>`
    Bearer,
    /// `x-api-key: <key>` plus a default `anthropic-version`
    Anthropic,
    /// `?key=<key>` (Google AI Studio)
    GoogleQuery,
}

/// A built-in provider pass-through route.
#[derive(Debug)]
struct ProviderRoute {
    /// Route prefix, e.g. `openai` for `/openai/*`.
    prefix: &'static str,
    /// Provider name in `model_list` (`<provider>/<model>` or `custom_llm_provider`).
    provider: &'static str,
    key_env: &'static [&'static str],
    base_env: &'static str,
    default_base: &'static str,
    key_style: KeyStyle,
    /// Add `/v1` when neither the base nor the sub-path has it (OpenAI, as LiteLLM).
    default_v1: bool,
}

static PROVIDER_ROUTES: &[ProviderRoute] = &[
    ProviderRoute {
        prefix: "openai",
        provider: "openai",
        key_env: &["OPENAI_API_KEY"],
        base_env: "OPENAI_API_BASE",
        default_base: "https://api.openai.com",
        key_style: KeyStyle::Bearer,
        default_v1: true,
    },
    ProviderRoute {
        prefix: "openai_passthrough",
        provider: "openai",
        key_env: &["OPENAI_API_KEY"],
        base_env: "OPENAI_API_BASE",
        default_base: "https://api.openai.com",
        key_style: KeyStyle::Bearer,
        default_v1: true,
    },
    ProviderRoute {
        prefix: "anthropic",
        provider: "anthropic",
        key_env: &["ANTHROPIC_API_KEY"],
        base_env: "ANTHROPIC_API_BASE",
        default_base: "https://api.anthropic.com",
        key_style: KeyStyle::Anthropic,
        default_v1: false,
    },
    ProviderRoute {
        prefix: "gemini",
        provider: "gemini",
        key_env: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        base_env: "GEMINI_API_BASE",
        default_base: "https://generativelanguage.googleapis.com",
        key_style: KeyStyle::GoogleQuery,
        default_v1: false,
    },
    ProviderRoute {
        prefix: "cohere",
        provider: "cohere",
        key_env: &["COHERE_API_KEY", "CO_API_KEY"],
        base_env: "COHERE_API_BASE",
        default_base: "https://api.cohere.com",
        key_style: KeyStyle::Bearer,
        default_v1: false,
    },
    ProviderRoute {
        prefix: "mistral",
        provider: "mistral",
        key_env: &["MISTRAL_API_KEY"],
        base_env: "MISTRAL_API_BASE",
        default_base: "https://api.mistral.ai",
        key_style: KeyStyle::Bearer,
        default_v1: false,
    },
];

/// The provider of a `model_list` deployment: `custom_llm_provider`, else the model prefix.
fn deployment_provider(params: &crate::proxy::config::LiteLLMParams) -> Option<String> {
    if let Some(p) = params
        .additional_params
        .get("custom_llm_provider")
        .and_then(|v| v.as_str())
    {
        return Some(p.to_string());
    }
    params.model.split_once('/').map(|(p, _)| p.to_string())
}

/// `(api_key, api_base)` for a provider route: a deployment of that provider with
/// `use_in_pass_through: true`, else the environment.
fn provider_credentials(
    config: &ProxyConfig,
    route: &ProviderRoute,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<(String, String)> {
    let from_deployment = config.model_list.iter().find_map(|m| {
        let params = &m.litellm_params;
        let opted_in = params
            .additional_params
            .get("use_in_pass_through")
            .is_some_and(|v| v.as_bool() == Some(true) || v.as_str() == Some("true"));
        if !opted_in || deployment_provider(params).as_deref() != Some(route.provider) {
            return None;
        }
        let key = params.api_key.clone().filter(|k| !k.is_empty())?;
        Some((key, params.api_base.clone()))
    });
    let env_base = || env(route.base_env).filter(|b| !b.is_empty());
    match from_deployment {
        Some((key, base)) => {
            let base = base
                .or_else(env_base)
                .unwrap_or_else(|| route.default_base.to_string());
            Some((key, base))
        }
        None => {
            let key = route
                .key_env
                .iter()
                .find_map(|name| env(name).filter(|k| !k.is_empty()))?;
            let base = env_base().unwrap_or_else(|| route.default_base.to_string());
            Some((key, base))
        }
    }
}

fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

async fn provider_passthrough(
    state: AppState,
    route: &'static ProviderRoute,
    request: Request,
) -> Response {
    let started = Instant::now();
    let (parts, body) = request.into_parts();
    let caller = match authenticate(&state, &parts, route.key_style == KeyStyle::GoogleQuery).await
    {
        Ok(caller) => caller,
        Err(response) => return response,
    };
    let Some((key, base)) = provider_credentials(&state.config, route, &process_env) else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "passthrough_not_configured",
            format!(
                "No {} credentials for /{}: add `use_in_pass_through: true` to a {} \
                 deployment in model_list or set {}",
                route.provider,
                route.prefix,
                route.provider,
                route.key_env.join(" / ")
            ),
        );
    };

    let path = parts.uri.path().to_string();
    let prefix = format!("/{}/", route.prefix);
    let mut sub = path.strip_prefix(&prefix).unwrap_or("").to_string();
    let base_has_path = reqwest::Url::parse(&base)
        .map(|u| !u.path().trim_matches('/').is_empty())
        .unwrap_or(false);
    if route.default_v1 && !base_has_path && !sub.starts_with("v1/") && sub != "v1" {
        sub = format!("v1/{sub}");
    }
    let mut url = match join_url(&base, &sub) {
        Ok(url) => url,
        Err(message) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "passthrough_not_configured",
                message,
            )
        }
    };
    let drop_query: &[&str] = if route.key_style == KeyStyle::GoogleQuery {
        &["key"]
    } else {
        &[]
    };
    copy_query(&mut url, parts.uri.query(), drop_query);

    let mut headers = client_headers(&parts.headers, |_| true, true);
    match route.key_style {
        KeyStyle::Bearer => insert_header(
            &mut headers,
            "authorization",
            format!("Bearer {key}").as_bytes(),
        ),
        KeyStyle::Anthropic => {
            insert_header(&mut headers, "x-api-key", key.as_bytes());
            if !headers.contains_key("anthropic-version") {
                insert_header(&mut headers, "anthropic-version", b"2023-06-01");
            }
        }
        KeyStyle::GoogleQuery => {
            url.query_pairs_mut().append_pair("key", &key);
        }
    }

    let body = match read_body(body).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let result = send(Forward {
        method: parts.method.clone(),
        url,
        headers,
        body,
        timeout: DEFAULT_TIMEOUT,
    })
    .await;
    let response = result.unwrap_or_else(|response| response);
    log_call(
        &state,
        Some(&caller),
        format!("passthrough/{}", route.prefix),
        &path,
        &parts.method,
        response.status(),
        started,
    );
    response
}

/// `/<provider>/{*path}` routes for every built-in provider pass-through.
pub fn provider_passthrough_routes(state: &AppState) -> Router {
    let mut router = Router::new();
    for route in PROVIDER_ROUTES {
        let handler = move |State(state): State<AppState>, request: Request| {
            provider_passthrough(state, route, request)
        };
        router = router.route(&format!("/{}/{{*path}}", route.prefix), any(handler));
    }
    router.with_state(state.clone())
}

// ---------------------------------------------------------------------------
// Custom endpoints (general_settings.pass_through_endpoints)
// ---------------------------------------------------------------------------

fn normalized_path(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches('/');
    if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    }
}

/// The configured endpoint serving `path`, and the sub-path below it. The longest
/// matching configured path wins.
fn match_custom<'a>(
    endpoints: &'a [PassThroughEndpoint],
    path: &str,
) -> Option<(&'a PassThroughEndpoint, String)> {
    let path = path.trim_end_matches('/');
    endpoints
        .iter()
        .filter_map(|ep| {
            let ep_path = normalized_path(&ep.path);
            if path == ep_path || (ep_path == "/" && path.is_empty()) {
                return Some((ep, ep_path, String::new()));
            }
            if ep.include_subpath == Some(true) {
                let prefix = if ep_path == "/" {
                    "/".to_string()
                } else {
                    format!("{ep_path}/")
                };
                if let Some(sub) = path.strip_prefix(&prefix) {
                    return Some((ep, ep_path, sub.to_string()));
                }
            }
            None
        })
        .max_by_key(|(_, ep_path, _)| ep_path.len())
        .map(|(ep, _, sub)| (ep, sub))
}

/// Validates the configured endpoints at startup, logging (not panicking on) bad ones.
pub fn log_custom_endpoints(config: &ProxyConfig) {
    let Some(endpoints) = config
        .general_settings
        .as_ref()
        .and_then(|s| s.pass_through_endpoints.as_ref())
    else {
        return;
    };
    for ep in endpoints {
        match join_url(&ep.target, "") {
            Ok(_) => tracing::info!(
                path = %normalized_path(&ep.path),
                target = %ep.target,
                auth = ep.requires_auth(),
                include_subpath = ep.include_subpath.unwrap_or(false),
                "pass-through endpoint"
            ),
            Err(message) => tracing::error!(
                path = %ep.path,
                target = %ep.target,
                "pass-through endpoint disabled: {message}"
            ),
        }
    }
}

fn value_to_query(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

async fn custom_passthrough(
    state: &AppState,
    ep: &PassThroughEndpoint,
    sub: String,
    request: Request,
) -> Response {
    let started = Instant::now();
    if let Some(methods) = &ep.methods {
        let method = request.method().as_str();
        if !methods.iter().any(|m| m.eq_ignore_ascii_case(method)) {
            return error(
                StatusCode::METHOD_NOT_ALLOWED,
                "method_not_allowed",
                format!("{method} is not allowed on this pass-through endpoint"),
            );
        }
    }
    let (parts, body) = request.into_parts();
    let caller = if ep.requires_auth() {
        match authenticate(state, &parts, false).await {
            Ok(caller) => Some(caller),
            Err(response) => return response,
        }
    } else {
        None
    };

    let mut url = match join_url(&ep.target, &sub) {
        Ok(url) => url,
        Err(message) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "passthrough_not_configured",
                message,
            )
        }
    };
    copy_query(&mut url, parts.uri.query(), &[]);
    if let Some(defaults) = &ep.default_query_params {
        let present: Vec<String> = url.query_pairs().map(|(k, _)| k.into_owned()).collect();
        let mut pairs = url.query_pairs_mut();
        for (key, value) in defaults {
            if !present.iter().any(|k| k == key) {
                pairs.append_pair(key, &value_to_query(value));
            }
        }
    }

    // The caller's proxy key never goes upstream when the endpoint checks it.
    let strip_credentials = ep.requires_auth();
    let mut headers = match &ep.forward_headers {
        Some(ForwardHeaders::All(true)) => {
            client_headers(&parts.headers, |_| true, strip_credentials)
        }
        Some(ForwardHeaders::Only(names)) => client_headers(
            &parts.headers,
            |name| names.iter().any(|n| n.eq_ignore_ascii_case(name)),
            strip_credentials,
        ),
        _ => client_headers(
            &parts.headers,
            |name| name == "content-type",
            strip_credentials,
        ),
    };
    for (name, value) in ep.headers.iter().flatten() {
        insert_header(&mut headers, &name.to_ascii_lowercase(), value.as_bytes());
    }

    let body = match read_body(body).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let timeout = ep
        .timeout
        .filter(|t| *t > 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or(DEFAULT_TIMEOUT);
    let response = send(Forward {
        method: parts.method.clone(),
        url,
        headers,
        body,
        timeout,
    })
    .await
    .unwrap_or_else(|response| response);
    log_call(
        state,
        caller.as_ref(),
        "passthrough/custom".to_string(),
        parts.uri.path(),
        &parts.method,
        response.status(),
        started,
    );
    response
}

/// Router fallback: serves configured custom pass-through endpoints, else 404.
pub async fn fallback(State(state): State<AppState>, request: Request) -> Response {
    let endpoints = state
        .config
        .general_settings
        .as_ref()
        .and_then(|s| s.pass_through_endpoints.as_deref())
        .unwrap_or(&[]);
    match match_custom(endpoints, request.uri().path()) {
        Some((ep, sub)) => {
            let ep = ep.clone();
            custom_passthrough(&state, &ep, sub, request).await
        }
        None => error(StatusCode::NOT_FOUND, "not_found", "Not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(path: &str, include_subpath: bool) -> PassThroughEndpoint {
        serde_json::from_value(serde_json::json!({
            "path": path,
            "target": "https://example.com/api",
            "include_subpath": include_subpath,
        }))
        .unwrap()
    }

    #[test]
    fn subpaths_cannot_climb_above_the_target() {
        assert_eq!(resolve_subpath("a/b/../c"), "a/c");
        assert_eq!(resolve_subpath("../../etc/passwd"), "etc/passwd");
        assert_eq!(resolve_subpath("a//b/./c/"), "a/b/c/");
        assert_eq!(resolve_subpath(""), "");
        let url = join_url("https://example.com/api", "../../admin").unwrap();
        assert_eq!(url.as_str(), "https://example.com/api/admin");
        let url = join_url("https://example.com/api", "//evil.com/x").unwrap();
        assert_eq!(url.host_str(), Some("example.com"));
    }

    #[test]
    fn v1_is_not_repeated() {
        let url = join_url("https://api.openai.com/v1", "v1/models").unwrap();
        assert_eq!(url.as_str(), "https://api.openai.com/v1/models");
        let url = join_url("https://api.openai.com", "v1/models").unwrap();
        assert_eq!(url.as_str(), "https://api.openai.com/v1/models");
        assert!(join_url("ftp://example.com", "x").is_err());
    }

    #[test]
    fn custom_paths_match_exactly_or_by_subpath() {
        let eps = vec![endpoint("/svc", false), endpoint("/svc/deep", true)];
        assert_eq!(match_custom(&eps, "/svc").unwrap().0.path, "/svc");
        assert!(
            match_custom(&eps, "/svc/other").is_none(),
            "no include_subpath"
        );
        let (ep, sub) = match_custom(&eps, "/svc/deep/a/b").unwrap();
        assert_eq!((ep.path.as_str(), sub.as_str()), ("/svc/deep", "a/b"));
        assert!(match_custom(&eps, "/svcx").is_none());
    }

    #[test]
    fn forward_headers_accepts_bool_and_list() {
        let ep: PassThroughEndpoint = serde_json::from_value(serde_json::json!({
            "path": "/a", "target": "https://example.com", "forward_headers": true
        }))
        .unwrap();
        assert_eq!(ep.forward_headers, Some(ForwardHeaders::All(true)));
        assert!(ep.requires_auth());
        let ep: PassThroughEndpoint = serde_json::from_value(serde_json::json!({
            "path": "/a", "target": "https://example.com", "forward_headers": ["x-a"], "auth": false
        }))
        .unwrap();
        assert_eq!(
            ep.forward_headers,
            Some(ForwardHeaders::Only(vec!["x-a".into()]))
        );
        assert!(!ep.requires_auth());
    }

    #[test]
    fn provider_credentials_prefer_opted_in_deployments_then_env() {
        let mut config = ProxyConfig::default_dev();
        config.model_list = vec![
            serde_json::from_value(serde_json::json!({
                "model_name": "a",
                "litellm_params": {"model": "anthropic/claude", "api_key": "k-not-opted-in"}
            }))
            .unwrap(),
            serde_json::from_value(serde_json::json!({
                "model_name": "b",
                "litellm_params": {"model": "anthropic/claude", "api_key": "k-deploy",
                                    "use_in_pass_through": true}
            }))
            .unwrap(),
        ];
        let anthropic = PROVIDER_ROUTES
            .iter()
            .find(|r| r.prefix == "anthropic")
            .unwrap();
        let no_env = |_: &str| None;
        assert_eq!(
            provider_credentials(&config, anthropic, &no_env),
            Some(("k-deploy".into(), "https://api.anthropic.com".into()))
        );
        let gemini = PROVIDER_ROUTES
            .iter()
            .find(|r| r.prefix == "gemini")
            .unwrap();
        assert_eq!(provider_credentials(&config, gemini, &no_env), None);
        let env = |name: &str| match name {
            "GOOGLE_API_KEY" => Some("k-env".to_string()),
            "GEMINI_API_BASE" => Some("https://gemini.example".to_string()),
            _ => None,
        };
        assert_eq!(
            provider_credentials(&config, gemini, &env),
            Some(("k-env".into(), "https://gemini.example".into()))
        );
    }

    #[test]
    fn credentials_and_hop_by_hop_headers_are_not_forwarded() {
        let mut headers = HeaderMap::new();
        headers.insert("authorization", HeaderValue::from_static("Bearer sk-proxy"));
        headers.insert("x-api-key", HeaderValue::from_static("sk-proxy"));
        headers.insert("host", HeaderValue::from_static("proxy"));
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        headers.insert("x-pass-anthropic-beta", HeaderValue::from_static("b1"));
        headers.insert("x-pass-authorization", HeaderValue::from_static("nope"));
        let out = client_headers(&headers, |_| true, true);
        assert!(out.get("authorization").is_none());
        assert!(out.get("x-api-key").is_none());
        assert!(out.get("host").is_none());
        assert_eq!(out["content-type"], "application/json");
        assert_eq!(out["anthropic-beta"], "b1");
    }
}
