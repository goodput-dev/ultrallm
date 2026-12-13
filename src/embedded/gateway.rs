//! The gateway: one axum `Router` serving
//!
//! * `POST /v1/chat/completions` (OpenAI Chat Completions; the canonical form),
//! * `POST /v1/messages` (Anthropic Messages, e.g. Claude Code),
//! * `POST /v1/responses` (OpenAI Responses, e.g. Codex CLI),
//! * `POST /v1/embeddings`,
//! * `GET /v1/models` (OpenAI shape, or Anthropic's when `anthropic-version` is sent).
//!
//! Every request is authenticated by the host ([`Authenticator`]), routed to an
//! ordered list of upstreams ([`Resolver`]; later ones are fallbacks), admitted
//! ([`Admission`]: budgets, prepaid credit) and recorded ([`UsageSink`]). The
//! gateway never sees how credentials are stored: a [`Route`] carries a ready
//! provider.

use std::collections::{BTreeMap, HashMap};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use async_trait::async_trait;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};

use super::formats::{self, ChatRequest, FormatError, SseEvent};
use crate::providers::error::ProviderError;
use crate::providers::ProviderTrait;

/// Who is calling, as the host's [`Authenticator`] established it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Caller {
    /// The virtual key's id (never the key itself).
    pub key_id: String,
    /// The account / tenant the key belongs to.
    pub tenant: String,
    /// What uses the key (an agent's id, a device…).
    pub subject: String,
    /// Free-form labels the host wants back in usage events.
    pub labels: BTreeMap<String, String>,
}

/// The API shape a request came in as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    ChatCompletions,
    Messages,
    Responses,
    Embeddings,
}

/// A failure with an HTTP status and a stable code, rendered in the caller's
/// format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayError {
    pub status: u16,
    /// Stable machine code: `unauthorized`, `model_not_found`, `out_of_credit`,
    /// `budget_reached`, `sign_in_again`, `rate_limited`, `upstream_error`, …
    pub code: String,
    pub message: String,
    pub retry_after: Option<u64>,
}

impl GatewayError {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            retry_after: None,
        }
    }
    pub fn unauthorized() -> Self {
        Self::new(401, "unauthorized", "Invalid or missing API key.")
    }
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, "invalid_request", message)
    }
    pub fn model_not_found(model: &str) -> Self {
        Self::new(
            404,
            "model_not_found",
            format!("No model named {model} is available to this key."),
        )
    }
    pub fn out_of_credit() -> Self {
        Self::new(
            402,
            "out_of_credit",
            "Out of credit. Add credit to keep using this model.",
        )
    }
    pub fn budget_reached() -> Self {
        Self::new(429, "budget_reached", "This month's AI budget is used up.")
    }
    pub fn sign_in_again(provider: &str) -> Self {
        Self::new(
            401,
            "sign_in_again",
            format!("Sign in to {provider} again."),
        )
    }

    /// Whether another upstream might succeed where this one failed.
    fn retryable(&self) -> bool {
        matches!(self.status, 408 | 429 | 500 | 502 | 503 | 504 | 529)
    }

    /// From a provider failure (typed [`ProviderError`] or a message carrying
    /// the upstream status).
    pub fn from_provider(error: &anyhow::Error) -> Self {
        if let Some(typed) = error.downcast_ref::<ProviderError>() {
            return match typed {
                ProviderError::Upstream(e) => {
                    let status = upstream_status(e.status);
                    let code = match status {
                        401 | 403 => "upstream_auth_failed",
                        404 => "model_not_found",
                        413 => "prompt_too_large",
                        429 => "rate_limited",
                        _ => "upstream_error",
                    };
                    Self {
                        retry_after: e.retry_after,
                        ..Self::new(status, code, e.message.clone())
                    }
                }
                ProviderError::Timeout(m) => Self::new(408, "upstream_timeout", m.clone()),
                ProviderError::AuthFailed(m) => Self::new(401, "upstream_auth_failed", m.clone()),
                ProviderError::RateLimited { retry_after, .. } => Self {
                    retry_after: *retry_after,
                    ..Self::new(429, "rate_limited", typed.to_string())
                },
                ProviderError::ModelNotFound(m) => Self::new(404, "model_not_found", m.clone()),
                ProviderError::RequestTooLarge(m) => Self::new(413, "prompt_too_large", m.clone()),
                ProviderError::ApiError {
                    status, message, ..
                } => Self::new(upstream_status(*status), "upstream_error", message.clone()),
                ProviderError::Unavailable(m) => Self::new(503, "upstream_unavailable", m.clone()),
                ProviderError::Unsupported(m) => Self::new(501, "unsupported", m.clone()),
                ProviderError::NetworkError(m) | ProviderError::ParseError(m) => {
                    Self::new(502, "upstream_error", m.clone())
                }
            };
        }
        let message = error.to_string();
        let status = status_in(&message).map(upstream_status).unwrap_or(502);
        let code = match status {
            401 | 403 => "upstream_auth_failed",
            404 => "model_not_found",
            413 => "prompt_too_large",
            429 => "rate_limited",
            _ => "upstream_error",
        };
        Self::new(status, code, message)
    }
}

/// Upstream statuses passed on as they are when meaningful to the caller;
/// anything else is a bad gateway.
fn upstream_status(status: u16) -> u16 {
    match status {
        400 | 401 | 403 | 404 | 408 | 413 | 422 | 429 | 503 | 529 => status,
        _ => 502,
    }
}

/// The first `status NNN` / `status: NNN` in a provider's error message.
fn status_in(message: &str) -> Option<u16> {
    let lower = message.to_ascii_lowercase();
    let at = lower.find("status")?;
    lower[at + 6..]
        .trim_start_matches([' ', ':', '='])
        .get(..3)
        .and_then(|digits| digits.parse().ok())
        .filter(|status| (100..600).contains(status))
}

/// Turns a bearer token into a [`Caller`].
#[async_trait]
pub trait Authenticator: Send + Sync {
    async fn authenticate(&self, token: &str) -> Result<Caller, GatewayError>;
}

/// One upstream for a request.
#[derive(Clone)]
pub struct Route {
    pub provider: Arc<dyn ProviderTrait>,
    /// The host's id for the upstream (`anthropic`, `chatgpt`, `ollama@desktop`…).
    pub provider_id: String,
    /// The model name the upstream expects.
    pub upstream_model: String,
}

/// A model as listed to callers.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ModelInfo {
    pub id: String,
    /// Display name of where it runs (`Anthropic`, `Ollama on Studio`…).
    pub owned_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    pub supports_tools: bool,
    pub supports_images: bool,
    pub supports_thinking: bool,
}

/// Where a model's requests go, and which models a caller sees.
#[async_trait]
pub trait Resolver: Send + Sync {
    /// Upstreams for `model`, in order (later ones are fallbacks). Empty or
    /// `model_not_found` when the caller can't use it.
    async fn resolve(&self, caller: &Caller, model: &str) -> Result<Vec<Route>, GatewayError>;
    async fn models(&self, caller: &Caller) -> Result<Vec<ModelInfo>, GatewayError>;
}

/// What the gateway knows about a request before sending it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Estimate {
    /// Rough input size (characters / 4).
    pub input_tokens: u64,
    /// The caller's output limit, if any.
    pub max_output_tokens: Option<u64>,
}

/// Token counts of one request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub reasoning_tokens: u64,
}

impl Usage {
    /// From an OpenAI `usage` object.
    pub fn from_openai(usage: &Value) -> Option<Self> {
        let n = |v: &Value| v.as_u64().unwrap_or(0);
        usage.as_object()?;
        Some(Self {
            input_tokens: n(&usage["prompt_tokens"]),
            output_tokens: n(&usage["completion_tokens"]),
            cached_input_tokens: n(&usage["prompt_tokens_details"]["cached_tokens"]),
            reasoning_tokens: n(&usage["completion_tokens_details"]["reasoning_tokens"]),
        })
    }
}

/// An admission granted for one request; handed back on settlement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ticket(pub String);

/// Budgets and prepaid credit: asked before a request goes upstream, told
/// exactly once afterwards what it used (zero when it failed).
#[async_trait]
pub trait Admission: Send + Sync {
    async fn admit(
        &self,
        caller: &Caller,
        route: &Route,
        estimate: &Estimate,
    ) -> Result<Ticket, GatewayError>;
    async fn settle(
        &self,
        caller: &Caller,
        ticket: Ticket,
        route_id: &str,
        model: &str,
        usage: Usage,
        ok: bool,
    );
}

/// One finished request, for usage accounting and analytics.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UsageEvent {
    pub request_id: String,
    pub caller: Caller,
    pub format: Format,
    /// The model the caller asked for.
    pub model: String,
    /// The upstream that served it (empty when none did).
    pub provider_id: String,
    pub upstream_model: String,
    pub usage: Usage,
    /// HTTP status returned to the caller.
    pub status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub stream: bool,
    /// Unix milliseconds when the request arrived.
    pub started_at_ms: u64,
    pub latency_ms: u64,
    /// Upstreams tried before the one that answered.
    pub fallbacks: u32,
}

#[async_trait]
pub trait UsageSink: Send + Sync {
    async fn record(&self, event: UsageEvent);
}

/// The embedded gateway. Build with [`Gateway::builder`], mount
/// [`Gateway::router`].
#[derive(Clone)]
pub struct Gateway {
    inner: Arc<Inner>,
}

struct Inner {
    auth: Arc<dyn Authenticator>,
    resolver: Arc<dyn Resolver>,
    admission: Option<Arc<dyn Admission>>,
    usage: Option<Arc<dyn UsageSink>>,
}

pub struct GatewayBuilder {
    auth: Arc<dyn Authenticator>,
    resolver: Arc<dyn Resolver>,
    admission: Option<Arc<dyn Admission>>,
    usage: Option<Arc<dyn UsageSink>>,
}

impl GatewayBuilder {
    pub fn admission(mut self, admission: Arc<dyn Admission>) -> Self {
        self.admission = Some(admission);
        self
    }
    pub fn usage(mut self, sink: Arc<dyn UsageSink>) -> Self {
        self.usage = Some(sink);
        self
    }
    pub fn build(self) -> Gateway {
        Gateway {
            inner: Arc::new(Inner {
                auth: self.auth,
                resolver: self.resolver,
                admission: self.admission,
                usage: self.usage,
            }),
        }
    }
}

impl Gateway {
    pub fn builder(auth: Arc<dyn Authenticator>, resolver: Arc<dyn Resolver>) -> GatewayBuilder {
        GatewayBuilder {
            auth,
            resolver,
            admission: None,
            usage: None,
        }
    }

    /// The routes, at `/v1/...`. Nest it wherever the host wants.
    pub fn router(&self) -> Router {
        Router::new()
            .route("/v1/chat/completions", post(chat_completions))
            .route("/v1/messages", post(messages))
            .route("/v1/responses", post(responses))
            .route("/v1/embeddings", post(embeddings))
            .route("/v1/models", get(models))
            .with_state(self.clone())
    }
}

// ------------------------------------------------------------------ handlers

/// The caller's key: `Authorization: Bearer`, `x-api-key` (Anthropic
/// clients) or `api-key` (Azure-style clients).
fn bearer(headers: &HeaderMap) -> Option<&str> {
    if let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let token = value
            .strip_prefix("Bearer ")
            .or_else(|| value.strip_prefix("bearer "))
            .unwrap_or(value)
            .trim();
        if !token.is_empty() {
            return Some(token);
        }
    }
    ["x-api-key", "api-key"]
        .iter()
        .find_map(|name| headers.get(*name).and_then(|v| v.to_str().ok()))
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

async fn caller(gateway: &Gateway, headers: &HeaderMap) -> Result<Caller, GatewayError> {
    let token = bearer(headers).ok_or_else(GatewayError::unauthorized)?;
    gateway.inner.auth.authenticate(token).await
}

fn error_response(format: Format, error: &GatewayError) -> Response {
    let body = match format {
        Format::Messages => formats::anthropic::error_body(error.status, &error.message),
        _ => {
            let mut body = formats::responses::error_body(error.status, &error.message);
            if let Some(object) = body.get_mut("error").and_then(Value::as_object_mut) {
                object.insert("code".into(), json!(error.code));
            }
            body
        }
    };
    let status = StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut response = (status, Json(body)).into_response();
    if let Some(secs) = error.retry_after {
        if let Ok(value) = HeaderValue::from_str(&secs.to_string()) {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
    }
    response
}

fn format_error(error: FormatError) -> GatewayError {
    match error {
        FormatError::Invalid(message) => GatewayError::bad_request(message),
        FormatError::Unsupported(message) => GatewayError::new(400, "unsupported", message),
    }
}

async fn chat_completions(
    State(gateway): State<Gateway>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    handle(gateway, headers, body, Format::ChatCompletions).await
}

async fn messages(State(gateway): State<Gateway>, headers: HeaderMap, body: Bytes) -> Response {
    handle(gateway, headers, body, Format::Messages).await
}

async fn responses(State(gateway): State<Gateway>, headers: HeaderMap, body: Bytes) -> Response {
    handle(gateway, headers, body, Format::Responses).await
}

/// An OpenAI Chat Completions body in canonical form.
fn chat_request(body: &Value) -> Result<ChatRequest, FormatError> {
    let object = body
        .as_object()
        .ok_or_else(|| FormatError::Invalid("the body must be a JSON object".into()))?;
    let model = object
        .get("model")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| FormatError::Invalid("`model` is required".into()))?
        .to_string();
    let messages = object
        .get("messages")
        .filter(|m| m.is_array())
        .cloned()
        .ok_or_else(|| FormatError::Invalid("`messages` must be an array".into()))?;
    let stream = object
        .get("stream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let params = object
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "model" | "messages" | "stream"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Ok(ChatRequest {
        model,
        messages,
        params,
        stream,
    })
}

fn estimate(request: &ChatRequest) -> Estimate {
    let chars = request.messages.to_string().len() as u64;
    let max_output_tokens = ["max_tokens", "max_completion_tokens"]
        .iter()
        .find_map(|key| request.params.get(*key).and_then(Value::as_u64));
    Estimate {
        input_tokens: chars.div_ceil(4),
        max_output_tokens,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// What one request has done so far, recorded once when it ends.
struct Outcome {
    gateway: Gateway,
    event: UsageEvent,
    admitted: Option<(Ticket, Route)>,
    started: Instant,
}

impl Outcome {
    /// Settle the admission and record usage (in the background).
    fn finish(mut self, status: u16, error_code: Option<String>) {
        self.event.status = status;
        self.event.error_code = error_code;
        self.event.latency_ms = self.started.elapsed().as_millis() as u64;
        let inner = self.gateway.inner.clone();
        let admitted = self.admitted.take();
        let event = self.event;
        let ok = status < 400;
        tokio::spawn(async move {
            if let (Some(admission), Some((ticket, route))) = (&inner.admission, admitted) {
                admission
                    .settle(
                        &event.caller,
                        ticket,
                        &route.provider_id,
                        &event.model,
                        event.usage,
                        ok,
                    )
                    .await;
            }
            if let Some(sink) = &inner.usage {
                sink.record(event).await;
            }
        });
    }
}

async fn handle(gateway: Gateway, headers: HeaderMap, body: Bytes, format: Format) -> Response {
    let started = Instant::now();
    let started_at_ms = now_ms();
    let caller = match caller(&gateway, &headers).await {
        Ok(caller) => caller,
        Err(error) => return error_response(format, &error),
    };
    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(error) => {
            return error_response(
                format,
                &GatewayError::bad_request(format!("Invalid JSON: {error}")),
            )
        }
    };
    let request = match format {
        Format::Messages => formats::anthropic::request_to_chat(&parsed),
        Format::Responses => formats::responses::request_to_chat(&parsed),
        _ => chat_request(&parsed),
    };
    let mut request = match request {
        Ok(request) => request,
        Err(error) => return error_response(format, &format_error(error)),
    };
    // OpenAI-style clients only get a usage chunk when they ask; the gateway
    // always asks upstream (it needs the counts) and passes it on only then.
    let client_wants_usage = request
        .params
        .get("stream_options")
        .and_then(|o| o.get("include_usage"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if request.stream {
        request
            .params
            .insert("stream_options".into(), json!({"include_usage": true}));
        request.params.insert("stream".into(), json!(true));
    }

    let mut outcome = Outcome {
        gateway: gateway.clone(),
        event: UsageEvent {
            request_id: uuid::Uuid::new_v4().to_string(),
            caller: caller.clone(),
            format,
            model: request.model.clone(),
            provider_id: String::new(),
            upstream_model: String::new(),
            usage: Usage::default(),
            status: 0,
            error_code: None,
            stream: request.stream,
            started_at_ms,
            latency_ms: 0,
            fallbacks: 0,
        },
        admitted: None,
        started,
    };

    let routes = match gateway
        .inner
        .resolver
        .resolve(&caller, &request.model)
        .await
    {
        Ok(routes) if !routes.is_empty() => routes,
        Ok(_) => {
            let error = GatewayError::model_not_found(&request.model);
            outcome.finish(error.status, Some(error.code.clone()));
            return error_response(format, &error);
        }
        Err(error) => {
            outcome.finish(error.status, Some(error.code.clone()));
            return error_response(format, &error);
        }
    };

    if let Some(admission) = &gateway.inner.admission {
        match admission
            .admit(&caller, &routes[0], &estimate(&request))
            .await
        {
            Ok(ticket) => outcome.admitted = Some((ticket, routes[0].clone())),
            Err(error) => {
                outcome.finish(error.status, Some(error.code.clone()));
                return error_response(format, &error);
            }
        }
    }

    let mut last_error = GatewayError::new(502, "upstream_error", "No upstream answered.");
    for (attempt, route) in routes.iter().enumerate() {
        outcome.event.fallbacks = attempt as u32;
        outcome.event.provider_id = route.provider_id.clone();
        outcome.event.upstream_model = route.upstream_model.clone();
        if let Some((_, admitted)) = outcome.admitted.as_mut() {
            *admitted = route.clone();
        }
        let mut params = request.params.clone();
        params.insert("model".into(), json!(route.upstream_model));
        let result = if request.stream {
            start_stream(route, &request, params).await
        } else {
            route
                .provider
                .chat_completion(request.messages.clone(), params)
                .await
                .map(Upstream::Complete)
                .map_err(|error| GatewayError::from_provider(&error))
        };
        match result {
            Ok(Upstream::Complete(response)) => {
                if let Some(usage) = response.get("usage").and_then(Usage::from_openai) {
                    outcome.event.usage = usage;
                }
                let body = match format {
                    Format::Messages => {
                        formats::anthropic::chat_to_response(&response, &request.model)
                    }
                    Format::Responses => {
                        formats::responses::chat_to_response(&response, &request.model)
                    }
                    _ => with_model(response, &request.model),
                };
                outcome.finish(200, None);
                return (StatusCode::OK, Json(body)).into_response();
            }
            Ok(Upstream::Stream(chunks)) => {
                return stream_response(
                    chunks,
                    format,
                    &request.model,
                    client_wants_usage,
                    outcome,
                );
            }
            Err(error) => {
                let retry = error.retryable() && attempt + 1 < routes.len();
                tracing::warn!(
                    provider = %route.provider_id,
                    status = error.status,
                    retry,
                    "upstream failed: {}",
                    error.message
                );
                last_error = error;
                if !retry {
                    break;
                }
            }
        }
    }
    outcome.finish(last_error.status, Some(last_error.code.clone()));
    error_response(format, &last_error)
}

/// The caller sees the model name it asked for.
fn with_model(mut response: Value, model: &str) -> Value {
    if let Some(object) = response.as_object_mut() {
        object.insert("model".into(), json!(model));
    }
    response
}

type Chunks = Pin<Box<dyn Stream<Item = anyhow::Result<Value>> + Send>>;

enum Upstream {
    Complete(Value),
    Stream(Chunks),
}

async fn start_stream(
    route: &Route,
    request: &ChatRequest,
    params: HashMap<String, Value>,
) -> Result<Upstream, GatewayError> {
    if !route.provider.supports_streaming() {
        // Answer in one piece, delivered as a stream.
        let response = route
            .provider
            .chat_completion(request.messages.clone(), params)
            .await
            .map_err(|error| GatewayError::from_provider(&error))?;
        return Ok(Upstream::Stream(Box::pin(futures_util::stream::iter(
            completion_as_chunks(&response),
        ))));
    }
    let response = route
        .provider
        .chat_completion_stream(request.messages.clone(), params)
        .await
        .map_err(|error| GatewayError::from_provider(&error))?
        .ok_or_else(|| GatewayError::new(501, "unsupported", "This upstream can't stream."))?;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_default();
        let error = anyhow::anyhow!("{} status {}: {}", route.provider_id, status.as_u16(), text);
        return Err(GatewayError::from_provider(&error));
    }
    let provider = route.provider.get_provider_name();
    // The ChatGPT (Codex) backend streams the Responses API, not chat chunks.
    let chunks = if provider == "chatgpt" {
        crate::providers::chatgpt::stream::chunk_stream(response, &route.upstream_model)
    } else {
        crate::streaming::chunks::chunk_stream(provider, response, &route.upstream_model)
    };
    Ok(Upstream::Stream(chunks))
}

/// A complete response as the chunks a stream would have carried.
pub(crate) fn completion_as_chunks(response: &Value) -> Vec<anyhow::Result<Value>> {
    let message = &response["choices"][0]["message"];
    let mut delta = json!({"role": "assistant"});
    for key in ["content", "reasoning_content"] {
        if let Some(text) = message.get(key).filter(|v| v.is_string()) {
            delta[key] = text.clone();
        }
    }
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        delta["tool_calls"] = Value::Array(
            calls
                .iter()
                .enumerate()
                .map(|(index, call)| {
                    let mut call = call.clone();
                    call["index"] = json!(index);
                    call
                })
                .collect(),
        );
    }
    let mut chunks = vec![Ok(json!({
        "id": response.get("id").cloned().unwrap_or(json!("chatcmpl-gateway")),
        "object": "chat.completion.chunk",
        "created": response.get("created").cloned().unwrap_or(json!(0)),
        "model": response.get("model").cloned().unwrap_or(json!("")),
        "choices": [{"index": 0, "delta": delta,
                     "finish_reason": response["choices"][0].get("finish_reason").cloned().unwrap_or(json!("stop"))}],
    }))];
    if let Some(usage) = response.get("usage").filter(|u| u.is_object()) {
        chunks.push(Ok(json!({
            "id": response.get("id").cloned().unwrap_or(json!("chatcmpl-gateway")),
            "object": "chat.completion.chunk",
            "choices": [],
            "usage": usage,
        })));
    }
    chunks
}

/// Translate canonical chunks into the caller's stream format, keeping the
/// usage counts; the outcome is recorded when the stream ends or the caller
/// goes away.
fn stream_response(
    chunks: Chunks,
    format: Format,
    model: &str,
    client_wants_usage: bool,
    outcome: Outcome,
) -> Response {
    enum Translator {
        Chat { model: String, include_usage: bool },
        Messages(Box<formats::anthropic::MessagesStream>),
        Responses(Box<formats::responses::ResponsesStream>),
    }
    let translator = match format {
        Format::Messages => {
            Translator::Messages(Box::new(formats::anthropic::MessagesStream::new(model)))
        }
        Format::Responses => {
            Translator::Responses(Box::new(formats::responses::ResponsesStream::new(model)))
        }
        _ => Translator::Chat {
            model: model.to_string(),
            include_usage: client_wants_usage,
        },
    };
    let state = Arc::new(Mutex::new(StreamState {
        translator,
        outcome: Some(outcome),
        failed: None,
        finished: false,
    }));

    struct StreamState<T> {
        translator: T,
        outcome: Option<Outcome>,
        failed: Option<GatewayError>,
        finished: bool,
    }

    /// Records the outcome however the stream ends (including the caller
    /// disconnecting mid-way).
    struct Guard(Arc<Mutex<StreamState<Translator>>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            if let Ok(mut state) = self.0.lock() {
                if let Some(outcome) = state.outcome.take() {
                    match state.failed.take() {
                        Some(error) => outcome.finish(error.status, Some(error.code)),
                        None if state.finished => outcome.finish(200, None),
                        None => outcome.finish(499, Some("client_closed".into())),
                    }
                }
            }
        }
    }

    fn render(events: Vec<SseEvent>) -> Bytes {
        let mut out = String::new();
        for event in events {
            if let Some(name) = event.event {
                out.push_str("event: ");
                out.push_str(&name);
                out.push('\n');
            }
            for line in event.data.split('\n') {
                out.push_str("data: ");
                out.push_str(line);
                out.push('\n');
            }
            out.push('\n');
        }
        Bytes::from(out)
    }

    fn on_chunk(state: &mut StreamState<Translator>, chunk: &Value) -> Vec<SseEvent> {
        if let Some(usage) = chunk.get("usage").and_then(Usage::from_openai) {
            if let Some(outcome) = state.outcome.as_mut() {
                outcome.event.usage = usage;
            }
        }
        match &mut state.translator {
            Translator::Chat {
                model,
                include_usage,
            } => {
                let usage_only = chunk["choices"].as_array().is_some_and(Vec::is_empty)
                    && chunk.get("usage").is_some();
                if usage_only && !*include_usage {
                    return Vec::new();
                }
                let mut chunk = chunk.clone();
                if !*include_usage {
                    if let Some(object) = chunk.as_object_mut() {
                        object.remove("usage");
                    }
                }
                chunk["model"] = json!(model);
                vec![SseEvent {
                    event: None,
                    data: chunk.to_string(),
                }]
            }
            Translator::Messages(stream) => stream.on_chunk(chunk),
            Translator::Responses(stream) => stream.on_chunk(chunk),
        }
    }

    fn on_end(state: &mut StreamState<Translator>) -> Vec<SseEvent> {
        state.finished = true;
        match &mut state.translator {
            Translator::Chat { .. } => vec![SseEvent {
                event: None,
                data: "[DONE]".into(),
            }],
            Translator::Messages(stream) => stream.finish(),
            Translator::Responses(stream) => stream.finish(),
        }
    }

    fn on_error(state: &mut StreamState<Translator>, error: &anyhow::Error) -> Vec<SseEvent> {
        let error = GatewayError::from_provider(error);
        let events = match &mut state.translator {
            Translator::Chat { .. } => vec![SseEvent {
                event: None,
                data: formats::responses::error_body(error.status, &error.message).to_string(),
            }],
            Translator::Messages(stream) => stream.fail(error.status, &error.message),
            Translator::Responses(stream) => stream.fail(&error.message),
        };
        state.failed = Some(error);
        events
    }

    let guard = Arc::new(Guard(state.clone()));
    let body_state = state.clone();
    let body = chunks
        .map(Some)
        .chain(futures_util::stream::once(async { None }))
        .scan(false, move |stopped, item| {
            // Stop after an error or the end marker.
            if *stopped {
                return futures_util::future::ready(None);
            }
            let mut state = body_state.lock().expect("stream state");
            let events = match item {
                Some(Ok(chunk)) => on_chunk(&mut state, &chunk),
                Some(Err(error)) => {
                    *stopped = true;
                    on_error(&mut state, &error)
                }
                None => {
                    *stopped = true;
                    on_end(&mut state)
                }
            };
            futures_util::future::ready(Some(events))
        })
        .filter(|events| futures_util::future::ready(!events.is_empty()))
        .map(move |events| {
            let _keep = &guard;
            Ok::<_, std::convert::Infallible>(render(events))
        });

    let mut response = Response::new(Body::from_stream(body));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

async fn embeddings(State(gateway): State<Gateway>, headers: HeaderMap, body: Bytes) -> Response {
    let format = Format::Embeddings;
    let started = Instant::now();
    let caller = match caller(&gateway, &headers).await {
        Ok(caller) => caller,
        Err(error) => return error_response(format, &error),
    };
    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(error) => {
            return error_response(
                format,
                &GatewayError::bad_request(format!("Invalid JSON: {error}")),
            )
        }
    };
    let Some(model) = parsed
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return error_response(format, &GatewayError::bad_request("`model` is required"));
    };
    let Some(input) = parsed.get("input").cloned() else {
        return error_response(format, &GatewayError::bad_request("`input` is required"));
    };
    let outcome = Outcome {
        gateway: gateway.clone(),
        event: UsageEvent {
            request_id: uuid::Uuid::new_v4().to_string(),
            caller: caller.clone(),
            format,
            model: model.clone(),
            provider_id: String::new(),
            upstream_model: String::new(),
            usage: Usage::default(),
            status: 0,
            error_code: None,
            stream: false,
            started_at_ms: now_ms(),
            latency_ms: 0,
            fallbacks: 0,
        },
        admitted: None,
        started,
    };
    let routes = match gateway.inner.resolver.resolve(&caller, &model).await {
        Ok(routes) if !routes.is_empty() => routes,
        Ok(_) => {
            let error = GatewayError::model_not_found(&model);
            outcome.finish(error.status, Some(error.code.clone()));
            return error_response(format, &error);
        }
        Err(error) => {
            outcome.finish(error.status, Some(error.code.clone()));
            return error_response(format, &error);
        }
    };
    let route = &routes[0];
    let mut params: HashMap<String, Value> = parsed
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, _)| !matches!(k.as_str(), "model" | "input"))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    params.insert("model".into(), json!(route.upstream_model));
    let mut outcome = outcome;
    outcome.event.provider_id = route.provider_id.clone();
    outcome.event.upstream_model = route.upstream_model.clone();
    match route.provider.embedding(input, params).await {
        Ok(response) => {
            if let Some(usage) = response.get("usage").and_then(Usage::from_openai) {
                outcome.event.usage = usage;
            }
            outcome.finish(200, None);
            (StatusCode::OK, Json(with_model(response, &model))).into_response()
        }
        Err(error) => {
            let error = GatewayError::from_provider(&error);
            outcome.finish(error.status, Some(error.code.clone()));
            error_response(format, &error)
        }
    }
}

async fn models(State(gateway): State<Gateway>, headers: HeaderMap) -> Response {
    let anthropic = headers.contains_key("anthropic-version");
    let format = if anthropic {
        Format::Messages
    } else {
        Format::ChatCompletions
    };
    let caller = match caller(&gateway, &headers).await {
        Ok(caller) => caller,
        Err(error) => return error_response(format, &error),
    };
    let models = match gateway.inner.resolver.models(&caller).await {
        Ok(models) => models,
        Err(error) => return error_response(format, &error),
    };
    if anthropic {
        let data: Vec<Value> = models
            .iter()
            .map(|m| {
                json!({
                    "type": "model",
                    "id": m.id,
                    "display_name": m.display_name.clone().unwrap_or_else(|| m.id.clone()),
                    "created_at": "1970-01-01T00:00:00Z",
                })
            })
            .collect();
        let first = data.first().map(|m| m["id"].clone()).unwrap_or(Value::Null);
        let last = data.last().map(|m| m["id"].clone()).unwrap_or(Value::Null);
        return Json(json!({"data": data, "has_more": false, "first_id": first, "last_id": last}))
            .into_response();
    }
    let data: Vec<Value> = models
        .iter()
        .map(|m| {
            let mut entry = serde_json::to_value(m).unwrap_or_default();
            entry["object"] = json!("model");
            entry["created"] = json!(0);
            entry
        })
        .collect();
    Json(json!({"object": "list", "data": data})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_are_found_in_provider_messages() {
        assert_eq!(
            status_in("OpenAI API request failed with status 429 Too Many"),
            Some(429)
        );
        assert_eq!(
            status_in("Anthropic error status: 401 unauthorized"),
            Some(401)
        );
        assert_eq!(status_in("connection reset"), None);
        let error = GatewayError::from_provider(&anyhow::anyhow!("failed with status 500: boom"));
        assert_eq!((error.status, error.code.as_str()), (502, "upstream_error"));
        assert!(error.retryable());
        let error =
            GatewayError::from_provider(&anyhow::anyhow!("failed with status 401: bad key"));
        assert_eq!(error.code, "upstream_auth_failed");
        assert!(!error.retryable());
    }

    #[test]
    fn keys_come_from_any_client_header() {
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", HeaderValue::from_static("vk-1"));
        assert_eq!(bearer(&headers), Some("vk-1"));
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer vk-2"),
        );
        assert_eq!(bearer(&headers), Some("vk-2"));
        assert_eq!(bearer(&HeaderMap::new()), None);
    }

    #[test]
    fn a_complete_answer_becomes_stream_chunks() {
        let response = json!({
            "id": "c1", "model": "m", "created": 1,
            "choices": [{"message": {"role": "assistant", "content": null,
                "tool_calls": [{"id": "t1", "type": "function", "function": {"name": "f", "arguments": "{}"}}]},
                "finish_reason": "tool_calls"}],
            "usage": {"prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5}
        });
        let chunks: Vec<Value> = completion_as_chunks(&response)
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            chunks[0]["choices"][0]["delta"]["tool_calls"][0]["index"],
            0
        );
        assert_eq!(chunks[0]["choices"][0]["finish_reason"], "tool_calls");
        assert_eq!(
            Usage::from_openai(&chunks[1]["usage"])
                .unwrap()
                .input_tokens,
            3
        );
    }
}
