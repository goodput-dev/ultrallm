//! Per-deployment routing state: in-flight requests, the current minute's requests and
//! tokens, failures and cooldowns, and observed latency. This is what LiteLLM's
//! `least-busy`, `usage-based-routing`, `latency-based-routing`, per-deployment `rpm`/`tpm`
//! and `allowed_fails`/`cooldown_time` act on.

use dashmap::DashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Kinds of upstream failure, after LiteLLM's exception classes. They decide whether a
/// request is retried, which fallback list applies and whether the deployment cools down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// 400/422 and other caller mistakes: not retried.
    BadRequest,
    /// 401/403: not retried; the deployment cools down.
    Authentication,
    /// 404: not retried; the deployment cools down.
    NotFound,
    /// 408 and client-side timeouts: retried; the deployment cools down.
    Timeout,
    /// 429: retried; the deployment cools down.
    RateLimit,
    /// The prompt is longer than the model's context window: `context_window_fallbacks`.
    ContextWindowExceeded,
    /// The provider refused the content: `content_policy_fallbacks`.
    ContentPolicyViolation,
    /// 5xx and connection failures: retried.
    InternalServer,
}

impl ErrorKind {
    /// Classify an error from a provider call. Uses the typed [`ProviderError`] when the
    /// provider returned one, otherwise the status code and wording in the message.
    ///
    /// [`ProviderError`]: crate::providers::error::ProviderError
    pub fn classify(err: &anyhow::Error) -> Self {
        use crate::providers::error::ProviderError;
        let text = format!("{err:#}").to_lowercase();
        // Content-specific failures arrive as 400s; look at the wording first.
        if is_context_window_text(&text) {
            return Self::ContextWindowExceeded;
        }
        if is_content_policy_text(&text) {
            return Self::ContentPolicyViolation;
        }
        if let Some(pe) = ProviderError::find(err) {
            if pe.is_context_window_exceeded() {
                return Self::ContextWindowExceeded;
            }
            if pe.is_content_policy_violation() {
                return Self::ContentPolicyViolation;
            }
            return match pe {
                ProviderError::Upstream(_) => {
                    Self::from_status(pe.upstream_status().unwrap_or(500))
                }
                ProviderError::AuthFailed(_) => Self::Authentication,
                ProviderError::RateLimited { .. } => Self::RateLimit,
                ProviderError::ModelNotFound(_) => Self::NotFound,
                ProviderError::RequestTooLarge(_) => Self::BadRequest,
                ProviderError::ApiError { status, .. } => Self::from_status(*status),
                ProviderError::Timeout(_) => Self::Timeout,
                ProviderError::NetworkError(m) if m.to_lowercase().contains("timed out") => {
                    Self::Timeout
                }
                ProviderError::NetworkError(_) | ProviderError::Unavailable(_) => {
                    Self::InternalServer
                }
                ProviderError::ParseError(_) => Self::InternalServer,
                ProviderError::Unsupported(_) => Self::BadRequest,
            };
        }
        if let Some(e) = err.downcast_ref::<reqwest::Error>() {
            if e.is_timeout() {
                return Self::Timeout;
            }
            if let Some(status) = e.status() {
                return Self::from_status(status.as_u16());
            }
            return Self::InternalServer;
        }
        if let Some(status) = status_in_text(&text) {
            return Self::from_status(status);
        }
        if text.contains("timed out") || text.contains("timeout") {
            return Self::Timeout;
        }
        if text.contains("not supported") || text.contains("unsupported") {
            return Self::BadRequest;
        }
        Self::InternalServer
    }

    pub fn from_status(status: u16) -> Self {
        match status {
            401 | 403 => Self::Authentication,
            404 => Self::NotFound,
            408 => Self::Timeout,
            429 => Self::RateLimit,
            400..=499 => Self::BadRequest,
            _ => Self::InternalServer,
        }
    }

    /// Whether retrying the same model group can help.
    pub fn is_retryable(self) -> bool {
        matches!(self, Self::Timeout | Self::RateLimit | Self::InternalServer)
    }

    /// Errors that put a deployment into cooldown at once (LiteLLM: 429, 401, 404, 408).
    pub fn cools_down_immediately(self) -> bool {
        matches!(
            self,
            Self::RateLimit | Self::Authentication | Self::NotFound | Self::Timeout
        )
    }

    /// Errors that say nothing about the deployment's health.
    pub fn is_caller_error(self) -> bool {
        matches!(
            self,
            Self::BadRequest | Self::ContextWindowExceeded | Self::ContentPolicyViolation
        )
    }
}

fn status_in_text(text: &str) -> Option<u16> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(?:status(?: code)?:?|api error|http)\s*(\d{3})\b").expect("valid")
    });
    re.captures(text)?.get(1)?.as_str().parse().ok()
}

fn is_context_window_text(text: &str) -> bool {
    [
        "context_length_exceeded",
        "context length",
        "context window",
        "maximum context",
        "prompt is too long",
        "input is too long",
        "too many tokens",
        "reduce the length of the messages",
        "exceeds the maximum number of tokens",
    ]
    .iter()
    .any(|p| text.contains(p))
}

fn is_content_policy_text(text: &str) -> bool {
    [
        "content_policy_violation",
        "content policy",
        "content_filter",
        "content management policy",
        "responsibleaipolicyviolation",
        "safety system",
    ]
    .iter()
    .any(|p| text.contains(p))
}

/// Live state of one deployment.
#[derive(Default)]
pub struct DeploymentState {
    in_flight: AtomicU64,
    inner: std::sync::Mutex<Window>,
}

impl DeploymentState {
    fn window(&self) -> std::sync::MutexGuard<'_, Window> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Default)]
struct Window {
    /// Start of the current one-minute window.
    minute_start: Option<Instant>,
    requests: u64,
    tokens: u64,
    fails: u32,
    cooldown_until: Option<Instant>,
    /// Exponentially weighted average latency of successful calls, in ms.
    latency_ms: Option<f64>,
}

impl Window {
    fn roll(&mut self, now: Instant) {
        match self.minute_start {
            Some(start) if now.duration_since(start) < Duration::from_secs(60) => {}
            _ => {
                self.minute_start = Some(now);
                self.requests = 0;
                self.tokens = 0;
                self.fails = 0;
            }
        }
    }
}

/// A snapshot used by the routing strategies.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeploymentLoad {
    pub in_flight: u64,
    pub requests_this_minute: u64,
    pub tokens_this_minute: u64,
    pub latency_ms: Option<f64>,
}

/// Routing state for every deployment, keyed by deployment id.
#[derive(Default, Clone)]
pub struct DeploymentTracker {
    states: Arc<DashMap<String, Arc<DeploymentState>>>,
}

/// Decrements the in-flight count when the request finishes.
pub struct InFlightGuard {
    state: Arc<DeploymentState>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.state.in_flight.fetch_sub(1, Ordering::Relaxed);
    }
}

impl DeploymentTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self, id: &str) -> Arc<DeploymentState> {
        if let Some(s) = self.states.get(id) {
            return s.clone();
        }
        self.states
            .entry(id.to_string())
            .or_insert_with(|| Arc::new(DeploymentState::default()))
            .clone()
    }

    pub fn load(&self, id: &str) -> DeploymentLoad {
        let state = self.state(id);
        let mut w = state.window();
        w.roll(Instant::now());
        DeploymentLoad {
            in_flight: state.in_flight.load(Ordering::Relaxed),
            requests_this_minute: w.requests,
            tokens_this_minute: w.tokens,
            latency_ms: w.latency_ms,
        }
    }

    pub fn in_cooldown(&self, id: &str) -> bool {
        let state = self.state(id);
        let w = state.window();
        w.cooldown_until.is_some_and(|t| Instant::now() < t)
    }

    /// Seconds until the cooldown ends, if the deployment is cooling down.
    pub fn cooldown_remaining(&self, id: &str) -> Option<Duration> {
        let state = self.state(id);
        let w = state.window();
        w.cooldown_until
            .and_then(|t| t.checked_duration_since(Instant::now()))
    }

    /// Count a request against the deployment's per-minute usage and mark it in flight.
    pub fn start(&self, id: &str, estimated_tokens: u64) -> InFlightGuard {
        let state = self.state(id);
        {
            let mut w = state.window();
            w.roll(Instant::now());
            w.requests += 1;
            w.tokens += estimated_tokens;
        }
        state.in_flight.fetch_add(1, Ordering::Relaxed);
        InFlightGuard { state }
    }

    /// Record a success: latency, and the difference between estimated and actual tokens.
    pub fn record_success(&self, id: &str, latency: Duration, token_correction: i64) {
        let state = self.state(id);
        let mut w = state.window();
        w.roll(Instant::now());
        if token_correction >= 0 {
            w.tokens += token_correction as u64;
        } else {
            w.tokens = w.tokens.saturating_sub(token_correction.unsigned_abs());
        }
        let ms = latency.as_secs_f64() * 1000.0;
        w.latency_ms = Some(match w.latency_ms {
            None => ms,
            Some(avg) => 0.8 * avg + 0.2 * ms,
        });
    }

    /// Record a failure. Returns true when the deployment was put into cooldown.
    pub fn record_failure(
        &self,
        id: &str,
        kind: ErrorKind,
        allowed_fails: u32,
        cooldown: Duration,
    ) -> bool {
        if kind.is_caller_error() || cooldown.is_zero() {
            return false;
        }
        let state = self.state(id);
        let mut w = state.window();
        let now = Instant::now();
        w.roll(now);
        w.fails += 1;
        if kind.cools_down_immediately() || w.fails > allowed_fails {
            w.cooldown_until = Some(now + cooldown);
            w.fails = 0;
            return true;
        }
        false
    }

    pub fn clear_cooldown(&self, id: &str) {
        let state = self.state(id);
        state.window().cooldown_until = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::error::ProviderError;

    #[test]
    fn classifies_provider_errors() {
        let e = |pe: ProviderError| ErrorKind::classify(&anyhow::Error::new(pe));
        assert_eq!(
            e(ProviderError::RateLimited {
                provider: "x".into(),
                retry_after: None
            }),
            ErrorKind::RateLimit
        );
        assert_eq!(
            e(ProviderError::AuthFailed("x".into())),
            ErrorKind::Authentication
        );
        assert_eq!(
            e(ProviderError::from_status("x", 400, "bad".into())),
            ErrorKind::BadRequest
        );
        assert_eq!(
            e(ProviderError::from_status("x", 502, "bad gateway".into())),
            ErrorKind::InternalServer
        );
        assert_eq!(
            e(ProviderError::from_status(
                "openai",
                400,
                r#"{"error":{"code":"context_length_exceeded"}}"#.into()
            )),
            ErrorKind::ContextWindowExceeded
        );
        assert_eq!(
            e(ProviderError::from_status(
                "azure",
                400,
                r#"{"error":{"code":"content_filter"}}"#.into()
            )),
            ErrorKind::ContentPolicyViolation
        );
        assert_eq!(
            ErrorKind::classify(&anyhow::anyhow!(
                "anthropic API error 400: prompt is too long: 250000 tokens"
            )),
            ErrorKind::ContextWindowExceeded
        );
        assert_eq!(
            ErrorKind::classify(&anyhow::anyhow!(
                "OpenAI API request failed with status 503"
            )),
            ErrorKind::InternalServer
        );
        assert_eq!(
            ErrorKind::classify(&anyhow::anyhow!("request failed with status 429 Too Many")),
            ErrorKind::RateLimit
        );
    }

    #[test]
    fn retry_and_cooldown_rules() {
        assert!(ErrorKind::RateLimit.is_retryable());
        assert!(!ErrorKind::BadRequest.is_retryable());
        assert!(!ErrorKind::ContextWindowExceeded.is_retryable());
        let t = DeploymentTracker::new();
        let cd = Duration::from_secs(5);
        // Caller errors never cool a deployment down.
        assert!(!t.record_failure("d", ErrorKind::BadRequest, 0, cd));
        // 5xx: cools down after more than allowed_fails failures in the minute.
        assert!(!t.record_failure("d", ErrorKind::InternalServer, 2, cd));
        assert!(!t.record_failure("d", ErrorKind::InternalServer, 2, cd));
        assert!(t.record_failure("d", ErrorKind::InternalServer, 2, cd));
        assert!(t.in_cooldown("d"));
        // 429 cools down at once.
        assert!(t.record_failure("e", ErrorKind::RateLimit, 10, cd));
        // A zero cooldown disables cooldowns.
        assert!(!t.record_failure("f", ErrorKind::RateLimit, 0, Duration::ZERO));
    }

    #[test]
    fn cooldown_expires() {
        let t = DeploymentTracker::new();
        // Long enough that a slow (coverage-instrumented) run still sees the cooldown.
        t.record_failure("d", ErrorKind::RateLimit, 0, Duration::from_millis(500));
        assert!(t.in_cooldown("d"));
        std::thread::sleep(Duration::from_millis(700));
        assert!(!t.in_cooldown("d"));
    }

    #[test]
    fn tracks_load() {
        let t = DeploymentTracker::new();
        let g = t.start("d", 100);
        let load = t.load("d");
        assert_eq!(load.in_flight, 1);
        assert_eq!(load.requests_this_minute, 1);
        assert_eq!(load.tokens_this_minute, 100);
        t.record_success("d", Duration::from_millis(40), -30);
        drop(g);
        let load = t.load("d");
        assert_eq!(load.in_flight, 0);
        assert_eq!(load.tokens_this_minute, 70);
        assert!(load.latency_ms.unwrap() > 39.0);
    }
}
