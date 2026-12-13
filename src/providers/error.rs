//! Typed error types for LLM provider operations
//!
//! Provides structured error types that map to appropriate HTTP status codes,
//! replacing the blanket `anyhow::Result` that collapsed all provider errors
//! into generic 500 responses.
//!
//! Provider adapters return [`ProviderError`] wrapped in `anyhow::Error`. Use
//! [`ProviderError::find`] to get it back from an `anyhow::Error`, then the
//! classifiers ([`ProviderError::is_context_window_exceeded`],
//! [`ProviderError::is_content_policy_violation`],
//! [`ProviderError::is_retryable`], ...) and [`ProviderError::status_code`] /
//! [`ProviderError::openai_error_body`] to decide what to do and what to tell
//! the client.

use serde_json::{json, Value};
use std::fmt;

/// A non-2xx response from an upstream provider, with the parts of the
/// error body that matter for classification and for the client.
#[derive(Debug, Clone)]
pub struct UpstreamError {
    /// Provider name (e.g. "openai", "anthropic", "bedrock").
    pub provider: String,
    /// The upstream HTTP status.
    pub status: u16,
    /// Human-readable message (from `error.message`, `message`, ... or the raw body).
    pub message: String,
    /// Upstream error code if there was one (OpenAI `error.code`, e.g.
    /// `context_length_exceeded`, Azure `content_filter`, Google `error.status`).
    pub code: Option<String>,
    /// Upstream error type if there was one (OpenAI/Anthropic `error.type`,
    /// Bedrock `x-amzn-ErrorType`/`__type`, e.g. `ValidationException`).
    pub error_type: Option<String>,
    /// OpenAI `error.param`, when present.
    pub param: Option<String>,
    /// Seconds from a `Retry-After` header, when present.
    pub retry_after: Option<u64>,
}

impl UpstreamError {
    /// Build from an upstream status, the `Retry-After` header and an
    /// `x-amzn-ErrorType`-style header (both optional), and the raw body.
    pub fn from_parts(
        provider: &str,
        status: u16,
        retry_after: Option<&str>,
        amzn_error_type: Option<&str>,
        body: &str,
    ) -> Self {
        let parsed: Option<Value> = serde_json::from_str(body).ok().map(|v: Value| match v {
            // Vertex sometimes wraps the Google error in a list: [{"error": {...}}].
            Value::Array(mut a) if !a.is_empty() => a.swap_remove(0),
            other => other,
        });
        let err_obj = parsed.as_ref().and_then(|v| {
            // OpenAI / Anthropic / Google: {"error": {...}}; some send a list.
            match v.get("error") {
                Some(Value::Object(_)) => v.get("error"),
                Some(Value::Array(a)) => a.first().and_then(|e| e.get("error").or(Some(e))),
                _ => None,
            }
        });
        let str_at = |v: Option<&Value>| -> Option<String> {
            v.and_then(|x| match x {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
        };
        let message = str_at(err_obj.and_then(|e| e.get("message")))
            .or_else(|| str_at(parsed.as_ref().and_then(|v| v.get("message"))))
            .or_else(|| str_at(parsed.as_ref().and_then(|v| v.get("Message"))))
            .or_else(|| str_at(parsed.as_ref().and_then(|v| v.get("detail"))))
            .or_else(|| str_at(parsed.as_ref().and_then(|v| v.get("error"))))
            .unwrap_or_else(|| {
                if body.trim().is_empty() {
                    format!("HTTP {status}")
                } else {
                    body.to_string()
                }
            });
        // Google puts a numeric `code` and a textual `status`; prefer the text.
        let code = str_at(err_obj.and_then(|e| e.get("status")))
            .filter(|_| {
                err_obj
                    .and_then(|e| e.get("code"))
                    .is_some_and(Value::is_number)
            })
            .or_else(|| {
                str_at(err_obj.and_then(|e| e.get("code"))).filter(|c| c.parse::<u16>().is_err())
            })
            .or_else(|| {
                // Azure content filter: {"error": {"code": "content_filter", "innererror": {"code": "ResponsibleAIPolicyViolation"}}}
                str_at(err_obj.and_then(|e| e.pointer("/innererror/code")))
            });
        let error_type = amzn_error_type
            .map(|t| t.split(':').next().unwrap_or(t).to_string())
            .or_else(|| str_at(err_obj.and_then(|e| e.get("type"))))
            .or_else(|| str_at(parsed.as_ref().and_then(|v| v.get("__type"))))
            .map(|t| t.rsplit('#').next().unwrap_or(&t).to_string());
        let param = str_at(err_obj.and_then(|e| e.get("param")));
        let retry_after = retry_after
            .and_then(|h| h.trim().parse::<f64>().ok())
            .map(|s| s.ceil() as u64);
        Self {
            provider: provider.to_string(),
            status,
            message: truncate(&message, 2000),
            code,
            error_type,
            param,
            retry_after,
        }
    }

    /// Build from a non-2xx `reqwest::Response`, consuming its body.
    pub async fn from_response(provider: &str, response: reqwest::Response) -> Self {
        let status = response.status().as_u16();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let retry_after = header("retry-after");
        let amzn = header("x-amzn-errortype");
        let body = response.text().await.unwrap_or_default();
        Self::from_parts(
            provider,
            status,
            retry_after.as_deref(),
            amzn.as_deref(),
            &body,
        )
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}

/// Errors returned by LLM provider operations.
///
/// Each variant maps to a specific HTTP status code when bridged to `AppError`,
/// enabling accurate error responses to API clients.
#[derive(Debug)]
pub enum ProviderError {
    /// The upstream answered with a non-2xx status. Built by the shared HTTP
    /// helpers for every provider that goes through them; carries the
    /// upstream status and the parsed error body.
    Upstream(UpstreamError),

    /// Provider rejected the API key or auth token (HTTP 401)
    AuthFailed(String),

    /// Provider rate-limited the request (HTTP 429)
    RateLimited {
        provider: String,
        retry_after: Option<u64>,
    },

    /// Requested model does not exist at the provider (HTTP 404)
    ModelNotFound(String),

    /// Request payload exceeds provider limits (HTTP 413)
    RequestTooLarge(String),

    /// Provider returned an API error (HTTP 502)
    ApiError {
        provider: String,
        status: u16,
        message: String,
    },

    /// Network-level failure communicating with provider (HTTP 502)
    NetworkError(String),

    /// The upstream call exceeded the deployment's `timeout` (HTTP 408, as LiteLLM's `Timeout`).
    Timeout(String),

    /// Failed to parse provider response (HTTP 502)
    ParseError(String),

    /// Provider is temporarily unavailable (HTTP 503)
    Unavailable(String),

    /// Requested capability is not supported by this provider (HTTP 501)
    Unsupported(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Upstream(e) => {
                write!(f, "{} API error {}: {}", e.provider, e.status, e.message)
            }
            Self::AuthFailed(msg) => write!(f, "Authentication failed: {}", msg),
            Self::RateLimited {
                provider,
                retry_after,
            } => {
                write!(f, "Rate limited by {}", provider)?;
                if let Some(secs) = retry_after {
                    write!(f, " (retry after {}s)", secs)?;
                }
                Ok(())
            }
            Self::ModelNotFound(msg) => write!(f, "Model not found: {}", msg),
            Self::RequestTooLarge(msg) => write!(f, "Request too large: {}", msg),
            Self::ApiError {
                provider,
                status,
                message,
            } => {
                write!(f, "{} API error {}: {}", provider, status, message)
            }
            Self::NetworkError(msg) => write!(f, "Network error: {}", msg),
            Self::Timeout(msg) => write!(f, "Request timed out: {}", msg),
            Self::ParseError(msg) => write!(f, "Response parse error: {}", msg),
            Self::Unavailable(msg) => write!(f, "Provider unavailable: {}", msg),
            Self::Unsupported(msg) => write!(f, "Not supported: {}", msg),
        }
    }
}

impl std::error::Error for ProviderError {}

/// Message fragments that mean "the prompt does not fit the model's context
/// window", across providers (lower-case).
const CONTEXT_WINDOW_MARKERS: &[&str] = &[
    "context_length_exceeded", // OpenAI / Azure / most OpenAI-compatible servers (code)
    "maximum context length",  // OpenAI message
    "context length",          // vLLM, Groq, Together, ...
    "context window",          // "exceeds the context window" (OpenAI Responses, Mistral)
    "prompt is too long",      // Anthropic (and Anthropic on Vertex / Bedrock invoke)
    "input is too long",       // Bedrock (ValidationException)
    "too many tokens",         // Cohere, misc
    "too many input tokens",   // Bedrock Converse
    "exceeds the maximum number of tokens", // Gemini / Vertex
    "input token count",       // Gemini "The input token count (N) exceeds ..."
    "maximum input length",    // Bedrock Titan
    "reduce the length of the messages", // OpenAI message suffix
    "string_above_max_length", // OpenAI code
];

/// Message fragments / codes that mean "blocked by the provider's content
/// policy" (lower-case).
const CONTENT_POLICY_MARKERS: &[&str] = &[
    "content_policy_violation",     // OpenAI images / moderation (code)
    "content_filter",               // Azure OpenAI (code)
    "responsibleaipolicyviolation", // Azure innererror code
    "content management policy",    // Azure message
    "content policy",               // OpenAI / generic
    "safety system",                // OpenAI images
    "flagged by our moderation",    // misc OpenAI-compatible
    "blocked due to safety",        // Gemini / Vertex
    "prohibited_content",           // Gemini finish/block reason
    "guardrail intervened",         // Bedrock guardrails
];

impl ProviderError {
    /// Create a ProviderError from an HTTP status code and error body.
    ///
    /// Maps common HTTP status codes to the appropriate error variant.
    /// Kept for providers that build their own messages; the shared helpers
    /// use [`UpstreamError`] instead so the body is not lost.
    pub fn from_status(provider: &str, status: u16, message: String) -> Self {
        match status {
            401 => Self::AuthFailed(format!("{}: {}", provider, message)),
            403 => Self::AuthFailed(format!("{} forbidden: {}", provider, message)),
            404 => Self::ModelNotFound(format!("{}: {}", provider, message)),
            413 => Self::RequestTooLarge(format!("{}: {}", provider, message)),
            429 => Self::RateLimited {
                provider: provider.to_string(),
                retry_after: None,
            },
            503 => Self::Unavailable(format!("{}: {}", provider, message)),
            _ => Self::ApiError {
                provider: provider.to_string(),
                status,
                message,
            },
        }
    }

    /// Build an [`ProviderError::Upstream`] from a non-2xx `reqwest::Response`.
    pub async fn from_response(provider: &str, response: reqwest::Response) -> Self {
        Self::Upstream(UpstreamError::from_response(provider, response).await)
    }

    /// Map a `reqwest` send/read failure: timeouts become [`ProviderError::Timeout`].
    pub fn from_reqwest(provider: &str, err: reqwest::Error) -> Self {
        if err.is_timeout() {
            Self::Timeout(format!("{}: {}", provider, err))
        } else {
            Self::NetworkError(format!("{}: {}", provider, err))
        }
    }

    /// The `ProviderError` inside an `anyhow::Error`, looking through any
    /// `.context(...)` layers. `None` if the error did not come from a provider.
    pub fn find(err: &anyhow::Error) -> Option<&ProviderError> {
        err.chain().find_map(|e| e.downcast_ref::<ProviderError>())
    }

    /// The upstream HTTP status, when the provider answered at all.
    pub fn upstream_status(&self) -> Option<u16> {
        match self {
            Self::Upstream(e) => Some(e.status),
            Self::AuthFailed(_) => Some(401),
            Self::RateLimited { .. } => Some(429),
            Self::ModelNotFound(_) => Some(404),
            Self::RequestTooLarge(_) => Some(413),
            Self::ApiError { status, .. } => Some(*status),
            Self::Unavailable(_) => Some(503),
            _ => None,
        }
    }

    /// The HTTP status to return to the client (LiteLLM semantics):
    /// 400/401/403/404/408/409/413/422/429 pass through as they are, upstream
    /// 5xx stay 5xx, a timeout is 408, a network or parse failure is 502,
    /// an unsupported operation is 501 and any other upstream status is 502.
    pub fn status_code(&self) -> u16 {
        match self {
            Self::Timeout(_) => 408,
            Self::NetworkError(_) | Self::ParseError(_) => 502,
            Self::Unsupported(_) => 501,
            _ => match self.upstream_status().unwrap_or(502) {
                s @ (400 | 401 | 403 | 404 | 408 | 409 | 413 | 422 | 429) => s,
                s @ 500..=599 => s,
                _ => 502,
            },
        }
    }

    /// The message without the provider/status decoration.
    pub fn message(&self) -> String {
        match self {
            Self::Upstream(e) => e.message.clone(),
            other => other.to_string(),
        }
    }

    /// Upstream error code, if any (e.g. `context_length_exceeded`, `content_filter`).
    pub fn upstream_code(&self) -> Option<&str> {
        match self {
            Self::Upstream(e) => e.code.as_deref(),
            _ => None,
        }
    }

    /// `Retry-After` seconds, when the upstream sent one.
    pub fn retry_after(&self) -> Option<u64> {
        match self {
            Self::Upstream(e) => e.retry_after,
            Self::RateLimited { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    fn haystack(&self) -> String {
        match self {
            Self::Upstream(e) => format!(
                "{} {} {}",
                e.code.as_deref().unwrap_or(""),
                e.error_type.as_deref().unwrap_or(""),
                e.message
            )
            .to_lowercase(),
            other => other.to_string().to_lowercase(),
        }
    }

    /// The prompt (plus `max_tokens`) does not fit the model's context window.
    ///
    /// Recognises OpenAI/Azure `context_length_exceeded` and "maximum context
    /// length", Anthropic "prompt is too long", Bedrock `ValidationException`
    /// "input is too long" / "too many input tokens", Gemini/Vertex "exceeds
    /// the maximum number of tokens", and the wording used by common
    /// OpenAI-compatible servers. Only client-error statuses (4xx) or
    /// status-less errors count: a 5xx is never a context-window error.
    /// Use it to trigger `context_window_fallbacks`.
    pub fn is_context_window_exceeded(&self) -> bool {
        if matches!(self.upstream_status(), Some(500..=599)) {
            return false;
        }
        if matches!(self, Self::RequestTooLarge(_)) {
            return true;
        }
        let text = self.haystack();
        if CONTEXT_WINDOW_MARKERS.iter().any(|m| text.contains(m)) {
            return true;
        }
        // Bedrock: ValidationException with "too long" / "exceed" wording.
        text.contains("validationexception")
            && (text.contains("too long") || text.contains("exceed") && text.contains("token"))
    }

    /// The provider refused the request (or its output) under its content
    /// policy: OpenAI `content_policy_violation`, Azure `content_filter` /
    /// `ResponsibleAIPolicyViolation`, Gemini/Vertex safety blocks, Bedrock
    /// guardrail interventions. Use it to trigger `content_policy_fallbacks`.
    pub fn is_content_policy_violation(&self) -> bool {
        if matches!(self.upstream_status(), Some(500..=599)) {
            return false;
        }
        let text = self.haystack();
        CONTENT_POLICY_MARKERS.iter().any(|m| text.contains(m))
    }

    /// Whether retrying (the same or another deployment) can succeed:
    /// timeouts, network failures, 408, 409, 429 and 5xx. Never for
    /// 400/401/403/404/413/422, context-window or content-policy errors.
    pub fn is_retryable(&self) -> bool {
        if self.is_context_window_exceeded() || self.is_content_policy_violation() {
            return false;
        }
        match self {
            Self::Timeout(_) | Self::NetworkError(_) | Self::Unavailable(_) => true,
            Self::RateLimited { .. } => true,
            Self::ParseError(_) | Self::Unsupported(_) => false,
            _ => matches!(self.upstream_status(), Some(408 | 409 | 429 | 500..=599)),
        }
    }

    /// The upstream rate-limited the request (429).
    pub fn is_rate_limited(&self) -> bool {
        self.upstream_status() == Some(429)
    }

    /// The upstream rejected the credentials (401/403).
    pub fn is_auth_error(&self) -> bool {
        matches!(self.upstream_status(), Some(401 | 403))
    }

    /// OpenAI error `type` for the client-facing body.
    pub fn openai_error_type(&self) -> &'static str {
        if self.is_context_window_exceeded() || self.is_content_policy_violation() {
            return "invalid_request_error";
        }
        match self.status_code() {
            400 | 409 | 413 | 422 => "invalid_request_error",
            401 => "authentication_error",
            403 => "permission_error",
            404 => "not_found_error",
            408 => "timeout_error",
            429 => "rate_limit_error",
            501 => "not_implemented_error",
            _ => "api_error",
        }
    }

    /// OpenAI error `code` for the client-facing body: the upstream code when
    /// there is one, else a normalised one for context-window / content-policy
    /// errors, else the status as a string (as LiteLLM does).
    pub fn openai_error_code(&self) -> String {
        if self.is_context_window_exceeded() {
            return "context_length_exceeded".to_string();
        }
        if self.is_content_policy_violation() {
            return "content_policy_violation".to_string();
        }
        self.upstream_code()
            .map(str::to_string)
            .unwrap_or_else(|| self.status_code().to_string())
    }

    /// The client-facing OpenAI-shaped body:
    /// `{"error": {"message", "type", "param", "code"}}`.
    /// HTTP status and OpenAI error body for any provider-call failure:
    /// the [`ProviderError`] in the chain if there is one, else 500.
    pub fn http_parts(err: &anyhow::Error) -> (u16, Value) {
        match Self::find(err) {
            Some(pe) => (pe.status_code(), pe.openai_error_body()),
            None => (
                500,
                json!({"error": {"message": err.to_string(), "type": "internal_server_error", "param": null, "code": "500"}}),
            ),
        }
    }

    pub fn openai_error_body(&self) -> Value {
        let param = match self {
            Self::Upstream(e) => e.param.clone(),
            _ => None,
        };
        json!({
            "error": {
                "message": self.to_string(),
                "type": self.openai_error_type(),
                "param": param,
                "code": self.openai_error_code(),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(status: u16, body: &str) -> ProviderError {
        ProviderError::Upstream(UpstreamError::from_parts("p", status, None, None, body))
    }

    #[test]
    fn test_from_status_401() {
        let err = ProviderError::from_status("openai", 401, "Invalid API key".into());
        assert!(matches!(err, ProviderError::AuthFailed(_)));
        assert!(err.to_string().contains("openai"));
    }

    #[test]
    fn test_from_status_429() {
        let err = ProviderError::from_status("groq", 429, "Too many requests".into());
        assert!(matches!(err, ProviderError::RateLimited { .. }));
    }

    #[test]
    fn test_from_status_404() {
        let err = ProviderError::from_status("anthropic", 404, "Model not found".into());
        assert!(matches!(err, ProviderError::ModelNotFound(_)));
    }

    #[test]
    fn test_from_status_generic() {
        let err = ProviderError::from_status("openai", 500, "Internal error".into());
        assert!(matches!(err, ProviderError::ApiError { status: 500, .. }));
    }

    #[test]
    fn test_display() {
        let err = ProviderError::RateLimited {
            provider: "groq".into(),
            retry_after: Some(30),
        };
        assert_eq!(err.to_string(), "Rate limited by groq (retry after 30s)");
    }

    #[test]
    fn test_into_anyhow() {
        let err = ProviderError::Unsupported("embeddings".into());
        let anyhow_err = anyhow::Error::new(err);
        assert!(anyhow_err.to_string().contains("Not supported"));
    }

    #[test]
    fn status_codes_pass_through() {
        for s in [
            400, 401, 403, 404, 408, 409, 413, 422, 429, 500, 502, 503, 504, 529,
        ] {
            assert_eq!(up(s, "{}").status_code(), s, "status {s}");
        }
        assert_eq!(up(418, "{}").status_code(), 502);
        assert_eq!(ProviderError::Timeout("x".into()).status_code(), 408);
        assert_eq!(ProviderError::NetworkError("x".into()).status_code(), 502);
    }

    #[test]
    fn openai_context_length_exceeded() {
        let e = up(
            400,
            r#"{"error":{"message":"This model's maximum context length is 8192 tokens. However, your messages resulted in 9000 tokens.","type":"invalid_request_error","param":"messages","code":"context_length_exceeded"}}"#,
        );
        assert!(e.is_context_window_exceeded());
        assert!(!e.is_retryable());
        assert!(!e.is_content_policy_violation());
        let body = e.openai_error_body();
        assert_eq!(body["error"]["code"], "context_length_exceeded");
        assert_eq!(body["error"]["param"], "messages");
        assert_eq!(body["error"]["type"], "invalid_request_error");
    }

    #[test]
    fn anthropic_prompt_too_long() {
        let e = up(
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 210000 tokens > 200000 maximum"}}"#,
        );
        assert!(e.is_context_window_exceeded());
        assert_eq!(
            e.message(),
            "prompt is too long: 210000 tokens > 200000 maximum"
        );
    }

    #[test]
    fn bedrock_validation_too_long() {
        let e = ProviderError::Upstream(UpstreamError::from_parts(
            "bedrock",
            400,
            None,
            Some("ValidationException:http://internal.amazon.com/coral/com.amazon.bedrock/"),
            r#"{"message":"Input is too long for requested model."}"#,
        ));
        assert!(e.is_context_window_exceeded());
        let e2 = ProviderError::Upstream(UpstreamError::from_parts(
            "bedrock",
            400,
            None,
            None,
            r#"{"__type":"ValidationException","message":"The model returned the following errors: prompt is too long"}"#,
        ));
        assert!(e2.is_context_window_exceeded());
    }

    #[test]
    fn gemini_token_limit() {
        let e = up(
            400,
            r#"{"error":{"code":400,"message":"The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).","status":"INVALID_ARGUMENT"}}"#,
        );
        assert!(e.is_context_window_exceeded());
        let listed = UpstreamError::from_parts(
            "vertex_ai",
            400,
            None,
            None,
            r#"[{"error":{"code":400,"message":"The input token count (1200000) exceeds the maximum number of tokens allowed (1048576).","status":"INVALID_ARGUMENT"}}]"#,
        );
        assert_eq!(listed.code.as_deref(), Some("INVALID_ARGUMENT"));
        assert_eq!(e.upstream_code(), Some("INVALID_ARGUMENT"));
    }

    #[test]
    fn azure_content_filter() {
        let e = up(
            400,
            r#"{"error":{"message":"The response was filtered due to the prompt triggering Azure OpenAI's content management policy.","type":null,"param":"prompt","code":"content_filter","status":400,"innererror":{"code":"ResponsibleAIPolicyViolation"}}}"#,
        );
        assert!(e.is_content_policy_violation());
        assert!(!e.is_context_window_exceeded());
        assert!(!e.is_retryable());
        assert_eq!(
            e.openai_error_body()["error"]["code"],
            "content_policy_violation"
        );
    }

    #[test]
    fn retryable_classification() {
        assert!(up(429, r#"{"error":{"message":"slow down"}}"#).is_retryable());
        assert!(up(503, "overloaded").is_retryable());
        assert!(up(
            529,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#
        )
        .is_retryable());
        assert!(up(408, "").is_retryable());
        assert!(!up(400, r#"{"error":{"message":"bad"}}"#).is_retryable());
        assert!(!up(401, "nope").is_retryable());
        assert!(!up(404, "nope").is_retryable());
        assert!(ProviderError::Timeout("t".into()).is_retryable());
        assert!(ProviderError::NetworkError("n".into()).is_retryable());
        assert!(up(401, "").is_auth_error());
        assert!(up(429, "").is_rate_limited());
    }

    #[test]
    fn retry_after_header_parsed() {
        let e = ProviderError::Upstream(UpstreamError::from_parts("p", 429, Some("7"), None, ""));
        assert_eq!(e.retry_after(), Some(7));
    }

    #[test]
    fn five_hundreds_never_context_window() {
        assert!(!up(500, "context length").is_context_window_exceeded());
    }

    #[test]
    fn find_through_context() {
        let err = anyhow::Error::new(up(429, "x")).context("calling provider");
        assert_eq!(ProviderError::find(&err).unwrap().status_code(), 429);
        assert!(ProviderError::find(&anyhow::anyhow!("plain")).is_none());
    }
}
