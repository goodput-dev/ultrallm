//! Budgets and rate limits for virtual keys, teams, organisations and users, with
//! LiteLLM's semantics:
//!
//! - `max_budget` / spend per key, team, organisation and user; a request is refused once
//!   any of them has spent its budget. `budget_duration` (`30s`, `10m`, `24h`, `30d`,
//!   `1mo`) resets spend when it runs out.
//! - `rpm_limit`, `tpm_limit` and `max_parallel_requests` per key, team, organisation and
//!   user (minute windows), and `model_rpm_limit` / `model_tpm_limit` per key and team.
//! - `models` lists on keys, teams and organisations restrict which model groups they use.
//!
//! The checks run in [`governance_middleware`] before each LLM request. Requests are
//! counted when admitted; tokens are counted from the response's `usage` (JSON or the
//! final SSE chunk). Spend is added when the request log is written
//! (`RequestLogRepository::create`). Entities without limits are not limited: there is no
//! default per-key rate limit.

use axum::{
    body::{Body, Bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use dashmap::DashMap;
use futures_util::StreamExt;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use super::auth::AuthResult;
use super::database::{DatabaseAdapter, EntityKind, EntityLimits, LimitsUpdate};
use super::routes::ErrorResponse;
use super::server::AppState;

/// How long limits and spend read from the database are reused.
const CACHE_TTL: Duration = Duration::from_secs(1);

/// Largest request body read to find the `model` field.
const MAX_INSPECT_BYTES: usize = 64 * 1024 * 1024;

/// Paths whose requests are budgeted and rate limited.
pub fn is_llm_path(path: &str) -> bool {
    let p = path.strip_prefix("/v1").unwrap_or(path);
    [
        "/chat/completions",
        "/completions",
        "/embeddings",
        "/rerank",
        "/v2/rerank",
        "/moderations",
        "/images/",
        "/audio/",
        "/responses",
        "/messages",
        "/openai/deployments/",
        "/engines/",
    ]
    .iter()
    .any(|prefix| p.starts_with(prefix))
}

/// Parse a LiteLLM `budget_duration`: `30s`, `10m`, `24h`, `30d`, `1mo`.
pub fn parse_duration(s: &str) -> Option<ChronoDuration> {
    let s = s.trim();
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let (num, unit) = s.split_at(split);
    let n: i64 = num.parse().ok()?;
    match unit {
        "s" => Some(ChronoDuration::seconds(n)),
        "m" => Some(ChronoDuration::minutes(n)),
        "h" => Some(ChronoDuration::hours(n)),
        "d" => Some(ChronoDuration::days(n)),
        "w" => Some(ChronoDuration::weeks(n)),
        "mo" => Some(ChronoDuration::days(30 * n)),
        _ => None,
    }
}

fn current_minute() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 60)
        .unwrap_or(0)
}

fn seconds_to_next_minute() -> u64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    60 - secs % 60
}

#[derive(Default)]
struct MinuteWindow {
    minute: u64,
    requests: u64,
    tokens: u64,
}

impl MinuteWindow {
    fn roll(&mut self) {
        let now = current_minute();
        if self.minute != now {
            *self = Self {
                minute: now,
                ..Default::default()
            };
        }
    }
}

/// A request that was refused.
#[derive(Debug, Clone)]
pub struct Rejection {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub retry_after: Option<u64>,
}

impl IntoResponse for Rejection {
    fn into_response(self) -> Response {
        let error = ErrorResponse::new(self.code, self.status.as_str(), self.message);
        let mut response = (self.status, Json(error)).into_response();
        if let Some(secs) = self.retry_after {
            if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
                response.headers_mut().insert("retry-after", v);
            }
        }
        response
    }
}

/// Counters an admitted request holds: it adds its tokens to `token_windows` and releases
/// its `in_flight` slots when dropped.
pub struct Admission {
    service: Arc<GovernanceService>,
    token_windows: Vec<String>,
    in_flight: Vec<Arc<AtomicI64>>,
    tokens: AtomicU64,
    /// `x-ratelimit-*` headers for the response.
    pub headers: Vec<(&'static str, String)>,
}

impl Admission {
    /// Record the tokens the request used (from the response's `usage`).
    pub fn set_tokens(&self, tokens: u64) {
        self.tokens.store(tokens, Ordering::Relaxed);
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        let tokens = self.tokens.load(Ordering::Relaxed);
        if tokens > 0 {
            for key in &self.token_windows {
                self.service.add_tokens(key, tokens);
            }
        }
        for slot in &self.in_flight {
            slot.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// Budget and rate-limit enforcement (see the module docs).
pub struct GovernanceService {
    db: Arc<dyn DatabaseAdapter>,
    cache: DashMap<(EntityKind, Uuid), (Instant, EntityLimits)>,
    windows: DashMap<String, Mutex<MinuteWindow>>,
    in_flight: DashMap<String, Arc<AtomicI64>>,
}

struct Entity {
    kind: EntityKind,
    id: Uuid,
    limits: EntityLimits,
}

impl Entity {
    fn window_key(&self) -> String {
        format!("{}:{}", self.kind.label(), self.id)
    }

    fn describe(&self) -> String {
        format!("{} {}", self.kind.label(), self.id)
    }
}

fn model_allowed(models: &[String], model: &str) -> bool {
    models.is_empty()
        || models.iter().any(|m| {
            m == model
                || m == "*"
                || m == "all-proxy-models"
                || (m.ends_with('*') && model.starts_with(m.trim_end_matches('*')))
        })
}

impl GovernanceService {
    pub fn new(db: Arc<dyn DatabaseAdapter>) -> Self {
        Self {
            db,
            cache: DashMap::new(),
            windows: DashMap::new(),
            in_flight: DashMap::new(),
        }
    }

    /// Forget cached limits of an entity (after an admin change).
    pub fn invalidate(&self, kind: EntityKind, id: Uuid) {
        self.cache.remove(&(kind, id));
    }

    async fn limits(&self, kind: EntityKind, id: Uuid) -> Option<EntityLimits> {
        if let Some(entry) = self.cache.get(&(kind, id)) {
            if entry.0.elapsed() < CACHE_TTL {
                return Some(entry.1.clone());
            }
        }
        match self.db.governance().get_limits(kind, id).await {
            Ok(Some(mut limits)) => {
                self.apply_budget_reset(kind, id, &mut limits).await;
                self.cache
                    .insert((kind, id), (Instant::now(), limits.clone()));
                Some(limits)
            }
            Ok(None) => None,
            Err(e) => {
                tracing::warn!("Failed to read limits of {} {id}: {e}", kind.label());
                None
            }
        }
    }

    /// Reset spend when the entity's `budget_duration` has run out.
    async fn apply_budget_reset(&self, kind: EntityKind, id: Uuid, limits: &mut EntityLimits) {
        let Some(duration) = limits.budget_duration.as_deref().and_then(parse_duration) else {
            return;
        };
        let now = Utc::now();
        let due = limits.budget_reset_at.is_none_or(|t| t <= now);
        if !due {
            return;
        }
        let next: DateTime<Utc> = now + duration;
        let reset_spend = limits.budget_reset_at.is_some();
        let update = LimitsUpdate {
            budget_reset_at: Some(Some(next)),
            spend: reset_spend.then_some(0.0),
            ..Default::default()
        };
        if let Err(e) = self.db.governance().update_limits(kind, id, update).await {
            tracing::warn!("Failed to reset budget of {} {id}: {e}", kind.label());
            return;
        }
        if reset_spend {
            tracing::info!("Budget period of {} {id} ended; spend reset", kind.label());
            limits.spend = 0.0;
        }
        limits.budget_reset_at = Some(next);
    }

    async fn entities(&self, auth: &AuthResult) -> Vec<Entity> {
        let mut ids: Vec<(EntityKind, Uuid)> = Vec::new();
        match auth {
            AuthResult::ApiKey(key, _) => {
                // The key's team and organisation as stored now (the authenticated key
                // may have been read before an admin change).
                let stored = self.limits(EntityKind::Key, key.id).await;
                let team = stored.as_ref().and_then(|l| l.team_id).or(key.team_id);
                let org = stored
                    .as_ref()
                    .and_then(|l| l.organization_id)
                    .or(key.organization_id);
                ids.push((EntityKind::Key, key.id));
                if let Some(team) = team {
                    ids.push((EntityKind::Team, team));
                }
                if let Some(org) = org {
                    ids.push((EntityKind::Organization, org));
                }
                ids.push((EntityKind::User, key.user_id));
            }
            AuthResult::User(user) => ids.push((EntityKind::User, user.id)),
            _ => {}
        }
        let mut out = Vec::with_capacity(ids.len() + 1);
        for (kind, id) in ids {
            if let Some(limits) = self.limits(kind, id).await {
                // A team key's organisation comes from the team when the key has none.
                if kind == EntityKind::Team
                    && !out
                        .iter()
                        .any(|e: &Entity| e.kind == EntityKind::Organization)
                {
                    if let Some(org) = limits.organization_id {
                        if let Some(org_limits) = self.limits(EntityKind::Organization, org).await {
                            out.push(Entity {
                                kind: EntityKind::Organization,
                                id: org,
                                limits: org_limits,
                            });
                        }
                    }
                }
                if out.iter().any(|e| e.kind == kind && e.id == id) {
                    continue;
                }
                out.push(Entity { kind, id, limits });
            }
        }
        out
    }

    fn window(&self, key: &str) -> (u64, u64) {
        match self.windows.get(key) {
            Some(w) => {
                let mut w = w.lock().unwrap_or_else(|e| e.into_inner());
                w.roll();
                (w.requests, w.tokens)
            }
            None => (0, 0),
        }
    }

    fn add_request(&self, key: &str) {
        let entry = self.windows.entry(key.to_string()).or_default();
        let mut w = entry.lock().unwrap_or_else(|e| e.into_inner());
        w.roll();
        w.requests += 1;
    }

    fn add_tokens(&self, key: &str, tokens: u64) {
        let entry = self.windows.entry(key.to_string()).or_default();
        let mut w = entry.lock().unwrap_or_else(|e| e.into_inner());
        w.roll();
        w.tokens += tokens;
    }

    fn slot(&self, key: &str) -> Arc<AtomicI64> {
        self.in_flight
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(AtomicI64::new(0)))
            .clone()
    }

    /// Check a request against every budget and limit that applies, and count it.
    pub async fn admit(
        self: &Arc<Self>,
        auth: &AuthResult,
        model: Option<&str>,
    ) -> Result<Admission, Rejection> {
        let entities = self.entities(auth).await;
        let too_many = |message: String| Rejection {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "rate_limit_exceeded",
            message,
            retry_after: Some(seconds_to_next_minute()),
        };

        for e in &entities {
            if e.limits.blocked {
                return Err(Rejection {
                    status: StatusCode::UNAUTHORIZED,
                    code: "blocked",
                    message: format!("This {} is blocked", e.kind.label()),
                    retry_after: None,
                });
            }
            if let Some(max) = e.limits.max_budget {
                if e.limits.spend >= max {
                    return Err(Rejection {
                        status: StatusCode::PAYMENT_REQUIRED,
                        code: "budget_exceeded",
                        message: format!(
                            "Budget has been exceeded for {}: current spend {:.6}, max budget {:.6}",
                            e.describe(),
                            e.limits.spend,
                            max
                        ),
                        retry_after: None,
                    });
                }
            }
            if let Some(model) = model {
                if !model_allowed(&e.limits.models, model) {
                    return Err(Rejection {
                        status: StatusCode::UNAUTHORIZED,
                        code: "model_not_allowed",
                        message: format!("{} is not allowed to use model '{model}'", e.describe()),
                        retry_after: None,
                    });
                }
            }
        }

        let mut token_windows = Vec::new();
        let mut request_windows = Vec::new();
        let mut slots = Vec::new();
        for e in &entities {
            let key = e.window_key();
            let (requests, tokens) = self.window(&key);
            if let Some(rpm) = e.limits.rpm_limit.filter(|r| *r >= 0) {
                if requests >= rpm as u64 {
                    return Err(too_many(format!(
                        "Rate limit exceeded for {}: {rpm} requests per minute",
                        e.describe()
                    )));
                }
            }
            if let Some(tpm) = e.limits.tpm_limit.filter(|t| *t >= 0) {
                if tokens >= tpm as u64 {
                    return Err(too_many(format!(
                        "Rate limit exceeded for {}: {tpm} tokens per minute",
                        e.describe()
                    )));
                }
            }
            if let Some(max) = e.limits.max_parallel_requests.filter(|m| *m > 0) {
                let slot = self.slot(&key);
                if slot.load(Ordering::Relaxed) >= max {
                    return Err(too_many(format!(
                        "Max parallel requests reached for {}: {max}",
                        e.describe()
                    )));
                }
                slots.push(slot);
            }
            if let Some(model) = model {
                let model_key = format!("{key}:model:{model}");
                let (m_requests, m_tokens) = self.window(&model_key);
                if let Some(rpm) = e.limits.model_rpm_limit.get(model) {
                    if m_requests >= *rpm as u64 {
                        return Err(too_many(format!(
                            "Rate limit exceeded for {} on model '{model}': {rpm} requests per minute",
                            e.describe()
                        )));
                    }
                }
                if let Some(tpm) = e.limits.model_tpm_limit.get(model) {
                    if m_tokens >= *tpm as u64 {
                        return Err(too_many(format!(
                            "Rate limit exceeded for {} on model '{model}': {tpm} tokens per minute",
                            e.describe()
                        )));
                    }
                }
                if e.limits.model_rpm_limit.contains_key(model)
                    || e.limits.model_tpm_limit.contains_key(model)
                {
                    request_windows.push(model_key.clone());
                    token_windows.push(model_key);
                }
            }
            request_windows.push(key.clone());
            token_windows.push(key);
        }

        // Admitted: count the request and take the parallel slots.
        for key in &request_windows {
            self.add_request(key);
        }
        for slot in &slots {
            slot.fetch_add(1, Ordering::Relaxed);
        }

        // Headers describe the most specific entity with limits (the key first).
        let mut headers = Vec::new();
        if let Some(e) = entities
            .iter()
            .find(|e| e.limits.rpm_limit.is_some() || e.limits.tpm_limit.is_some())
        {
            let (requests, tokens) = self.window(&e.window_key());
            if let Some(rpm) = e.limits.rpm_limit {
                headers.push(("x-ratelimit-limit-requests", rpm.to_string()));
                headers.push((
                    "x-ratelimit-remaining-requests",
                    (rpm as u64).saturating_sub(requests).to_string(),
                ));
            }
            if let Some(tpm) = e.limits.tpm_limit {
                headers.push(("x-ratelimit-limit-tokens", tpm.to_string()));
                headers.push((
                    "x-ratelimit-remaining-tokens",
                    (tpm as u64).saturating_sub(tokens).to_string(),
                ));
            }
        }

        Ok(Admission {
            service: self.clone(),
            token_windows,
            in_flight: slots,
            tokens: AtomicU64::new(0),
            headers,
        })
    }
}

/// Total tokens in a response's `usage` object (OpenAI or Anthropic shape).
fn usage_tokens(value: &serde_json::Value) -> Option<u64> {
    let usage = value.get("usage")?;
    if let Some(total) = usage.get("total_tokens").and_then(|v| v.as_u64()) {
        return Some(total);
    }
    let get = |k: &str| usage.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    let sum = get("prompt_tokens")
        + get("completion_tokens")
        + get("input_tokens")
        + get("output_tokens");
    (sum > 0).then_some(sum)
}

/// Find the last `usage` in a chunk of SSE data.
fn sse_usage_tokens(chunk: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(chunk).ok()?;
    if !text.contains("\"usage\"") {
        return None;
    }
    text.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .filter_map(|data| serde_json::from_str::<serde_json::Value>(data.trim()).ok())
        .filter_map(|v| usage_tokens(&v))
        .last()
}

fn request_model(headers: &HeaderMap, body: &[u8]) -> Option<String> {
    let is_json = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_none_or(|ct| ct.contains("json"));
    if !is_json {
        return None;
    }
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()?
        .get("model")?
        .as_str()
        .map(str::to_string)
}

/// Enforce budgets and rate limits on LLM requests (see the module docs).
pub async fn governance_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if !is_llm_path(request.uri().path()) {
        return next.run(request).await;
    }
    let auth = request
        .extensions()
        .get::<AuthResult>()
        .cloned()
        .unwrap_or(AuthResult::None);
    if !matches!(auth, AuthResult::ApiKey(..) | AuthResult::User(_)) {
        return next.run(request).await;
    }

    // Read the model name from JSON bodies (multipart bodies are not inspected).
    let is_multipart = request
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("multipart/"));
    let (request, model) = if is_multipart {
        (request, None)
    } else {
        let (parts, body) = request.into_parts();
        let bytes = match axum::body::to_bytes(body, MAX_INSPECT_BYTES).await {
            Ok(b) => b,
            Err(_) => {
                return Rejection {
                    status: StatusCode::PAYLOAD_TOO_LARGE,
                    code: "request_too_large",
                    message: "Request body is too large".to_string(),
                    retry_after: None,
                }
                .into_response()
            }
        };
        let model = request_model(&parts.headers, &bytes);
        (Request::from_parts(parts, Body::from(bytes)), model)
    };

    let admission = match state.governance.admit(&auth, model.as_deref()).await {
        Ok(a) => a,
        Err(rejection) => return rejection.into_response(),
    };

    let mut response = next.run(request).await;
    for (name, value) in &admission.headers {
        if let Ok(v) = HeaderValue::from_str(value) {
            response.headers_mut().insert(*name, v);
        }
    }

    let is_sse = response
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("text/event-stream"));
    let (parts, body) = response.into_parts();
    if is_sse {
        // Count tokens from the stream's usage chunk; release the admission at the end.
        let stream = body.into_data_stream().map(move |chunk| {
            if let Ok(bytes) = &chunk {
                if let Some(tokens) = sse_usage_tokens(bytes) {
                    admission.set_tokens(tokens);
                }
            }
            chunk
        });
        return Response::from_parts(parts, Body::from_stream(stream));
    }
    match axum::body::to_bytes(body, MAX_INSPECT_BYTES).await {
        Ok(bytes) => {
            if let Some(tokens) = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .as_ref()
                .and_then(usage_tokens)
            {
                admission.set_tokens(tokens);
            }
            drop(admission);
            Response::from_parts(parts, Body::from(bytes))
        }
        Err(e) => {
            tracing::warn!("Failed to read response body: {e}");
            Response::from_parts(parts, Body::from(Bytes::new()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("30s"), Some(ChronoDuration::seconds(30)));
        assert_eq!(parse_duration("10m"), Some(ChronoDuration::minutes(10)));
        assert_eq!(parse_duration("24h"), Some(ChronoDuration::hours(24)));
        assert_eq!(parse_duration("30d"), Some(ChronoDuration::days(30)));
        assert_eq!(parse_duration("1mo"), Some(ChronoDuration::days(30)));
        assert_eq!(parse_duration("soon"), None);
    }

    #[test]
    fn llm_paths() {
        assert!(is_llm_path("/v1/chat/completions"));
        assert!(is_llm_path("/chat/completions"));
        assert!(is_llm_path("/v1/embeddings"));
        assert!(is_llm_path("/v1/audio/speech"));
        assert!(!is_llm_path("/v1/models"));
        assert!(!is_llm_path("/key/generate"));
        assert!(!is_llm_path("/health"));
    }

    #[test]
    fn usage_from_json_and_sse() {
        let v = serde_json::json!({"usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7}});
        assert_eq!(usage_tokens(&v), Some(7));
        let v = serde_json::json!({"usage": {"input_tokens": 3, "output_tokens": 4}});
        assert_eq!(usage_tokens(&v), Some(7));
        let sse = b"data: {\"choices\":[]}\n\ndata: {\"choices\":[],\"usage\":{\"total_tokens\":12}}\n\ndata: [DONE]\n\n";
        assert_eq!(sse_usage_tokens(sse), Some(12));
        assert_eq!(sse_usage_tokens(b"data: {\"choices\":[]}\n\n"), None);
    }

    #[test]
    fn model_lists() {
        assert!(model_allowed(&[], "gpt-4o"));
        assert!(model_allowed(&["gpt-4o".into()], "gpt-4o"));
        assert!(model_allowed(&["openai/*".into()], "openai/gpt-4o"));
        assert!(model_allowed(&["all-proxy-models".into()], "x"));
        assert!(!model_allowed(&["gpt-4o".into()], "claude"));
    }
}
