//! OAuth 2.0 device authorization grant (RFC 8628) as implemented by GitHub
//! (github.com and GitHub Enterprise), used for Copilot sign-in.
//!
//! ```ignore
//! let base = github_base_url(enterprise_uri.as_deref());
//! let code = request_code(&http, &base, my_client_id, "read:user").await?;
//! show_to_user(&code.user_code, &code.verification_uri);
//! let tokens = poll(&http, &base, my_client_id, &code, None).await?;
//! ```

use std::time::Duration;

use serde_json::Value;

use super::oauth::{parse_json, LoginCancel};
use super::token::{now_unix, redact_body, AuthError, TokenSet};

/// Client id of GitHub's own Copilot OAuth app (the one VS Code / Copilot
/// language server / Zed use for Copilot sign-in).
///
/// **Belongs to GitHub, not to this project.** Using it from a third-party
/// app needs legal/ToS review; it is never used implicitly — pass it (or your
/// own registered client id) explicitly to [`request_code`]/[`poll`].
pub const GITHUB_COPILOT_CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";

/// Default scope requested for Copilot sign-in.
pub const GITHUB_COPILOT_SCOPE: &str = "read:user";

const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// Web base URL of a GitHub instance: `https://github.com`, or the
/// `https://<host>` of a GitHub Enterprise instance given as a host or URL.
pub fn github_base_url(enterprise: Option<&str>) -> String {
    match enterprise.map(str::trim).filter(|s| !s.is_empty()) {
        None => "https://github.com".to_string(),
        Some(e) => {
            let without_scheme = e
                .strip_prefix("https://")
                .or_else(|| e.strip_prefix("http://"))
                .unwrap_or(e);
            let host = without_scheme.split('/').next().unwrap_or(without_scheme);
            format!("https://{host}")
        }
    }
}

/// The codes returned by the device-authorization endpoint.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceCode {
    /// Secret polled with; never shown to the user.
    pub device_code: String,
    /// Short code the user types at `verification_uri`.
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    /// Minimum seconds between polls.
    pub interval: u64,
    /// Seconds until `device_code` expires.
    pub expires_in: u64,
}

impl std::fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCode")
            .field("device_code", &"<redacted>")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("interval", &self.interval)
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

/// `POST {base}/login/device/code`.
pub async fn request_code(
    http: &reqwest::Client,
    base: &str,
    client_id: &str,
    scope: &str,
) -> Result<DeviceCode, AuthError> {
    let url = format!("{}/login/device/code", base.trim_end_matches('/'));
    let resp = http
        .post(url)
        .header("Accept", "application/json")
        .form(&[("client_id", client_id), ("scope", scope)])
        .send()
        .await
        .map_err(|e| AuthError::Network(e.to_string()))?;
    let status = resp.status().as_u16();
    let body = resp
        .text()
        .await
        .map_err(|e| AuthError::Network(e.to_string()))?;
    if !(200..300).contains(&status) {
        return Err(AuthError::TokenEndpoint {
            status,
            body: redact_body(&body),
        });
    }
    let v = parse_json(&body)?;
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(AuthError::Authorization {
            error: err.to_string(),
            description: v
                .get("error_description")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let n = |k: &str| v.get(k).and_then(Value::as_u64);
    Ok(DeviceCode {
        device_code: s("device_code")
            .ok_or_else(|| AuthError::InvalidResponse("missing device_code".into()))?,
        user_code: s("user_code")
            .ok_or_else(|| AuthError::InvalidResponse("missing user_code".into()))?,
        verification_uri: s("verification_uri")
            .or_else(|| s("verification_url"))
            .ok_or_else(|| AuthError::InvalidResponse("missing verification_uri".into()))?,
        verification_uri_complete: s("verification_uri_complete"),
        interval: n("interval").unwrap_or(5).max(1),
        expires_in: n("expires_in").unwrap_or(900),
    })
}

/// Poll `POST {base}/login/oauth/access_token` until the user approves,
/// honouring `interval`, `slow_down` (+5 s or the server-sent interval) and
/// the code's expiry. Returns [`AuthError::Expired`] / [`AuthError::AccessDenied`]
/// / [`AuthError::Cancelled`] on the respective outcomes.
pub async fn poll(
    http: &reqwest::Client,
    base: &str,
    client_id: &str,
    code: &DeviceCode,
    cancel: Option<&LoginCancel>,
) -> Result<TokenSet, AuthError> {
    poll_with_unit(http, base, client_id, code, cancel, Duration::from_secs(1)).await
}

/// [`poll`] with a configurable length of one "second" (tests use ms).
async fn poll_with_unit(
    http: &reqwest::Client,
    base: &str,
    client_id: &str,
    code: &DeviceCode,
    cancel: Option<&LoginCancel>,
    unit: Duration,
) -> Result<TokenSet, AuthError> {
    let url = format!("{}/login/oauth/access_token", base.trim_end_matches('/'));
    let deadline = tokio::time::Instant::now() + unit * code.expires_in as u32;
    let mut interval = code.interval.max(1);
    let never = LoginCancel::new();
    let cancel = cancel.unwrap_or(&never);

    loop {
        let wake = tokio::time::Instant::now() + unit * interval as u32;
        if wake > deadline {
            return Err(AuthError::Expired);
        }
        tokio::select! {
            _ = cancel.cancelled() => return Err(AuthError::Cancelled),
            _ = tokio::time::sleep_until(wake) => {}
        }

        let resp = http
            .post(&url)
            .header("Accept", "application/json")
            .form(&[
                ("client_id", client_id),
                ("device_code", code.device_code.as_str()),
                ("grant_type", DEVICE_GRANT_TYPE),
            ])
            .send()
            .await
            .map_err(|e| AuthError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        let body = resp
            .text()
            .await
            .map_err(|e| AuthError::Network(e.to_string()))?;
        let v = match parse_json(&body) {
            Ok(v) => v,
            Err(_) if !(200..300).contains(&status) => {
                return Err(AuthError::TokenEndpoint {
                    status,
                    body: redact_body(&body),
                })
            }
            Err(e) => return Err(e),
        };
        // GitHub answers 200 with {"error": ...}; RFC 8628 servers answer 400.
        match v.get("error").and_then(Value::as_str) {
            None if v.get("access_token").is_some() => {
                return TokenSet::from_token_response(v, now_unix());
            }
            None => {
                return Err(AuthError::TokenEndpoint {
                    status,
                    body: redact_body(&body),
                });
            }
            Some("authorization_pending") => {}
            Some("slow_down") => {
                interval = v
                    .get("interval")
                    .and_then(Value::as_u64)
                    .filter(|&i| i > interval)
                    .unwrap_or(interval + 5);
            }
            Some("expired_token") => return Err(AuthError::Expired),
            Some("access_denied") => return Err(AuthError::AccessDenied),
            Some(other) => {
                return Err(AuthError::Authorization {
                    error: other.to_string(),
                    description: v
                        .get("error_description")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::State;
    use axum::routing::post;
    use axum::{Form, Json, Router};
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Mock {
        script: Mutex<VecDeque<Value>>,
        polls: Mutex<Vec<(tokio::time::Instant, HashMap<String, String>)>>,
    }

    async fn device_code(Form(f): Form<HashMap<String, String>>) -> Json<Value> {
        assert_eq!(f["client_id"], "cid");
        assert_eq!(f["scope"], "read:user");
        Json(serde_json::json!({
            "device_code": "dc", "user_code": "ABCD-1234",
            "verification_uri": "https://github.com/login/device",
            "interval": 1, "expires_in": 60
        }))
    }

    async fn access_token(
        State(m): State<Arc<Mock>>,
        Form(f): Form<HashMap<String, String>>,
    ) -> Json<Value> {
        m.polls
            .lock()
            .unwrap()
            .push((tokio::time::Instant::now(), f));
        Json(
            m.script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(serde_json::json!({"error": "authorization_pending"})),
        )
    }

    async fn mock(script: Vec<Value>) -> (String, Arc<Mock>) {
        let m = Arc::new(Mock {
            script: Mutex::new(script.into()),
            ..Default::default()
        });
        let app = Router::new()
            .route("/login/device/code", post(device_code))
            .route("/login/oauth/access_token", post(access_token))
            .with_state(m.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}"), m)
    }

    const UNIT: Duration = Duration::from_millis(10);

    #[tokio::test]
    async fn pending_then_slow_down_then_success() {
        let (base, m) = mock(vec![
            serde_json::json!({"error": "authorization_pending"}),
            serde_json::json!({"error": "slow_down", "interval": 3}),
            serde_json::json!({"access_token": "gho_x", "token_type": "bearer", "scope": "read:user"}),
        ])
        .await;
        let http = reqwest::Client::new();
        let code = request_code(&http, &base, "cid", "read:user")
            .await
            .unwrap();
        assert_eq!(code.user_code, "ABCD-1234");
        assert_eq!(code.interval, 1);
        let t = poll_with_unit(&http, &base, "cid", &code, None, UNIT)
            .await
            .unwrap();
        assert_eq!(t.access_token, "gho_x");
        assert_eq!(t.scope.as_deref(), Some("read:user"));
        assert!(t.refresh_token.is_none() && t.expires_at.is_none());

        let polls = m.polls.lock().unwrap();
        assert_eq!(polls.len(), 3);
        assert_eq!(polls[0].1["grant_type"], DEVICE_GRANT_TYPE);
        assert_eq!(polls[0].1["device_code"], "dc");
        // After slow_down the wait grows from 1 to 3 units.
        let gap = polls[2].0 - polls[1].0;
        assert!(gap >= UNIT * 3, "gap {gap:?}");
    }

    #[tokio::test]
    async fn slow_down_without_interval_adds_five() {
        let (base, m) = mock(vec![
            serde_json::json!({"error": "slow_down"}),
            serde_json::json!({"access_token": "t"}),
        ])
        .await;
        let http = reqwest::Client::new();
        let code = request_code(&http, &base, "cid", "read:user")
            .await
            .unwrap();
        poll_with_unit(&http, &base, "cid", &code, None, UNIT)
            .await
            .unwrap();
        let polls = m.polls.lock().unwrap();
        assert!(polls[1].0 - polls[0].0 >= UNIT * 6);
    }

    #[tokio::test]
    async fn expired_denied_and_deadline() {
        let http = reqwest::Client::new();
        let (base, _) = mock(vec![serde_json::json!({"error": "expired_token"})]).await;
        let code = request_code(&http, &base, "cid", "read:user")
            .await
            .unwrap();
        assert!(matches!(
            poll_with_unit(&http, &base, "cid", &code, None, UNIT).await,
            Err(AuthError::Expired)
        ));

        let (base, _) = mock(vec![serde_json::json!({"error": "access_denied"})]).await;
        assert!(matches!(
            poll_with_unit(&http, &base, "cid", &code, None, UNIT).await,
            Err(AuthError::AccessDenied)
        ));

        // Local deadline: always pending, code lives 5 units.
        let (base, _) = mock(vec![]).await;
        let short = DeviceCode {
            expires_in: 5,
            ..code.clone()
        };
        assert!(matches!(
            poll_with_unit(&http, &base, "cid", &short, None, UNIT).await,
            Err(AuthError::Expired)
        ));

        let cancel = LoginCancel::new();
        cancel.cancel();
        assert!(matches!(
            poll_with_unit(&http, &base, "cid", &code, Some(&cancel), UNIT).await,
            Err(AuthError::Cancelled)
        ));
    }

    #[test]
    fn enterprise_base() {
        assert_eq!(github_base_url(None), "https://github.com");
        assert_eq!(github_base_url(Some("")), "https://github.com");
        assert_eq!(
            github_base_url(Some("acme.ghe.com")),
            "https://acme.ghe.com"
        );
        assert_eq!(
            github_base_url(Some("https://ghe.example.com/some/path/")),
            "https://ghe.example.com"
        );
    }
}
