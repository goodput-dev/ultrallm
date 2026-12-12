//! The token set returned by every sign-in / refresh flow, its parsing from an
//! OAuth token-endpoint response, and the typed sign-in error.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Credentials produced by a sign-in or refresh. The host stores this (it is
/// `Serialize`/`Deserialize`) and hands `access_token` (plus `account_id` where
/// relevant) to the matching provider for each request.
#[derive(Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TokenSet {
    pub access_token: String,
    /// Absent for flows that issue non-expiring tokens (e.g. classic GitHub
    /// OAuth-app tokens). Refresh tokens may rotate: always persist the one
    /// from the latest refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    /// Access-token expiry, unix seconds. `None` = does not expire / unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// Provider account the token acts for (ChatGPT: `chatgpt_account_id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Remaining token-response fields plus derived claims (`email`,
    /// `chatgpt_plan_type`, `chatgpt_user_id`, ...).
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
}

impl std::fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSet")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("id_token", &self.id_token.as_ref().map(|_| "<redacted>"))
            .field("expires_at", &self.expires_at)
            .field("account_id", &self.account_id)
            .field("scope", &self.scope)
            .field("extra_keys", &self.extra.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl TokenSet {
    /// True when the access token expires within `skew_secs` of `now` (unix
    /// seconds). Tokens without an expiry never need a refresh.
    pub fn needs_refresh(&self, now: i64, skew_secs: i64) -> bool {
        match self.expires_at {
            Some(exp) => now.saturating_add(skew_secs) >= exp,
            None => false,
        }
    }

    /// Parse an OAuth 2.0 token-endpoint success body (RFC 6749 §5.1).
    /// `now` is unix seconds, used to turn `expires_in` into `expires_at`.
    pub fn from_token_response(body: Value, now: i64) -> Result<Self, AuthError> {
        let Value::Object(mut map) = body else {
            return Err(AuthError::InvalidResponse(
                "token response is not a JSON object".into(),
            ));
        };
        let take_str = |map: &mut Map<String, Value>, key: &str| -> Option<String> {
            match map.remove(key) {
                Some(Value::String(s)) if !s.is_empty() => Some(s),
                _ => None,
            }
        };
        let access_token = take_str(&mut map, "access_token").ok_or_else(|| {
            AuthError::InvalidResponse("token response has no access_token".into())
        })?;
        let refresh_token = take_str(&mut map, "refresh_token");
        let id_token = take_str(&mut map, "id_token");
        let scope = take_str(&mut map, "scope");
        let expires_in = match map.remove("expires_in") {
            Some(Value::Number(n)) => n.as_i64(),
            Some(Value::String(s)) => s.parse::<i64>().ok(),
            _ => None,
        };
        let mut set = TokenSet {
            access_token,
            refresh_token,
            id_token,
            expires_at: expires_in.map(|s| now.saturating_add(s)),
            account_id: None,
            scope,
            extra: map,
        };
        set.apply_jwt_claims();
        Ok(set)
    }

    /// Read (unverified) JWT claims from the id_token — or the access token if
    /// it is a JWT — to fill `account_id`, a missing `expires_at`, and
    /// informational `extra` fields. Signature verification is deliberately
    /// skipped: the token came straight from the token endpoint over TLS and
    /// the claims are only used for routing headers and display.
    pub(crate) fn apply_jwt_claims(&mut self) {
        let id_claims = self
            .id_token
            .as_deref()
            .and_then(decode_jwt_claims_unverified);
        let access_claims = decode_jwt_claims_unverified(&self.access_token);

        if self.expires_at.is_none() {
            self.expires_at = access_claims
                .as_ref()
                .and_then(|c| c.get("exp"))
                .and_then(Value::as_i64);
        }
        for claims in [id_claims.as_ref(), access_claims.as_ref()]
            .into_iter()
            .flatten()
        {
            if !self.extra.contains_key("email") {
                if let Some(email) = claims.get("email").and_then(Value::as_str) {
                    self.extra
                        .insert("email".into(), Value::String(email.into()));
                }
            }
            if let Some(chatgpt) = super::chatgpt::ChatGptClaims::from_claims(claims) {
                if self.account_id.is_none() {
                    self.account_id = chatgpt.account_id.clone();
                }
                for (key, value) in [
                    ("chatgpt_plan_type", chatgpt.plan_type),
                    ("chatgpt_user_id", chatgpt.user_id),
                ] {
                    if let Some(value) = value {
                        self.extra.entry(key).or_insert(Value::String(value));
                    }
                }
            }
        }
    }
}

/// Decode a JWT payload without verifying the signature. Returns `None` for
/// anything that is not a three-part JWT with a JSON-object payload.
pub fn decode_jwt_claims_unverified(jwt: &str) -> Option<Value> {
    let mut parts = jwt.split('.');
    let (_header, payload, _sig) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    value.is_object().then_some(value)
}

/// Current unix time in seconds.
pub(crate) fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Sign-in / refresh failure. Convert into `anyhow::Error` with `?`; hosts can
/// downcast to decide between "retry later" and "sign in again"
/// ([`AuthError::requires_sign_in`]).
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("could not start the loopback callback listener: {0}")]
    Bind(String),
    #[error("authorization failed: {error}{}", description.as_deref().map(|d| format!(" ({d})")).unwrap_or_default())]
    Authorization {
        error: String,
        description: Option<String>,
    },
    #[error("sign-in timed out")]
    Timeout,
    #[error("sign-in was cancelled")]
    Cancelled,
    #[error("the sign-in code expired before it was approved")]
    Expired,
    #[error("the sign-in request was denied")]
    AccessDenied,
    #[error("refresh token rejected (HTTP {status}): {body}")]
    RefreshRejected { status: u16, body: String },
    #[error("token endpoint returned HTTP {status}: {body}")]
    TokenEndpoint { status: u16, body: String },
    #[error("network error: {0}")]
    Network(String),
    #[error("invalid response: {0}")]
    InvalidResponse(String),
}

impl AuthError {
    /// True when the stored credentials are unusable and the user must sign in
    /// again (as opposed to a transient failure worth retrying).
    pub fn requires_sign_in(&self) -> bool {
        matches!(
            self,
            Self::RefreshRejected { .. }
                | Self::Expired
                | Self::AccessDenied
                | Self::Authorization { .. }
        )
    }
}

/// Truncate an error body so tokens echoed by a misbehaving server are not
/// logged in full.
pub(crate) fn redact_body(body: &str) -> String {
    const MAX: usize = 240;
    if body.len() <= MAX {
        return body.to_string();
    }
    let mut end = MAX;
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &body[..end])
}

#[cfg(test)]
pub(crate) fn fake_jwt(claims: &Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).unwrap());
    format!("{header}.{payload}.sig")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_token_response_and_chatgpt_claims() {
        let id = fake_jwt(&json!({
            "email": "a@example.com",
            "https://api.openai.com/auth": {
                "chatgpt_account_id": "acct_1",
                "chatgpt_plan_type": "plus",
                "chatgpt_user_id": "user_1"
            }
        }));
        let set = TokenSet::from_token_response(
            json!({
                "access_token": "at", "refresh_token": "rt", "id_token": id,
                "expires_in": 3600, "scope": "openid", "token_type": "Bearer"
            }),
            1_000,
        )
        .unwrap();
        assert_eq!(set.expires_at, Some(4_600));
        assert_eq!(set.account_id.as_deref(), Some("acct_1"));
        assert_eq!(set.extra["chatgpt_plan_type"], "plus");
        assert_eq!(set.extra["chatgpt_user_id"], "user_1");
        assert_eq!(set.extra["email"], "a@example.com");
        assert_eq!(set.extra["token_type"], "Bearer");
        assert_eq!(set.scope.as_deref(), Some("openid"));
        let dbg = format!("{set:?}");
        assert!(!dbg.contains("\"at\"") && !dbg.contains("rt"));
    }

    #[test]
    fn expiry_from_access_token_jwt() {
        let at = fake_jwt(&json!({"exp": 9_999}));
        let set = TokenSet::from_token_response(json!({"access_token": at}), 0).unwrap();
        assert_eq!(set.expires_at, Some(9_999));
        assert!(set.account_id.is_none());
    }

    #[test]
    fn needs_refresh() {
        let mut set = TokenSet {
            access_token: "x".into(),
            expires_at: Some(1_000),
            ..Default::default()
        };
        assert!(!set.needs_refresh(800, 100));
        assert!(set.needs_refresh(900, 100));
        assert!(set.needs_refresh(1_001, 0));
        set.expires_at = None;
        assert!(!set.needs_refresh(i64::MAX, 100));
    }

    #[test]
    fn rejects_missing_access_token() {
        assert!(matches!(
            TokenSet::from_token_response(json!({"token_type": "bearer"}), 0),
            Err(AuthError::InvalidResponse(_))
        ));
        assert!(decode_jwt_claims_unverified("not-a-jwt").is_none());
    }
}
