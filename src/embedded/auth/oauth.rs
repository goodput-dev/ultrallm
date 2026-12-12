//! Browser OAuth 2.0 authorization-code flow with PKCE and a one-shot loopback
//! callback server (RFC 8252 §7.3), plus refresh-token grants.
//!
//! ```ignore
//! let client = OAuthClient::chatgpt(my_registered_client_id);
//! let pending = client.start().await?;
//! open_in_browser(&pending.authorize_url);
//! let tokens = pending.wait().await?;          // TokenSet
//! // later:
//! let tokens = client.refresh(tokens.refresh_token.as_deref().unwrap()).await?;
//! ```

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use subtle::ConstantTimeEq as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::pkce::{random_state, Pkce};
use super::token::{now_unix, redact_body, AuthError, TokenSet};

/// Configuration of one OAuth client (one authorization server + one
/// registered `client_id`). All fields are public; the constructors only fill
/// defaults.
///
/// `client_id` is always supplied by the host. Well-known third-party client
/// ids exist as documented constants (see [`super::chatgpt`],
/// [`super::supergrok`], [`super::device`]) but are never used implicitly.
#[derive(Clone, Debug)]
pub struct OAuthClient {
    pub authorize_url: String,
    pub token_url: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    /// Host written into `redirect_uri` (`127.0.0.1` or `localhost`); must match
    /// the redirect URI registered for `client_id`. The listener always binds
    /// 127.0.0.1.
    pub redirect_host: String,
    /// Ports tried in order for the loopback listener (`0` = any free port).
    pub redirect_ports: Vec<u16>,
    /// Callback path, e.g. `/auth/callback`.
    pub redirect_path: String,
    /// Extra query parameters appended to the authorize URL.
    pub extra_authorize_params: Vec<(String, String)>,
    /// Also send `nonce` (= a fresh random value) on the authorize URL (OIDC).
    pub send_nonce: bool,
    /// How long [`PendingLogin::wait`] waits for the browser round trip.
    pub timeout: Duration,
    pub http: reqwest::Client,
}

impl OAuthClient {
    pub fn new(
        authorize_url: impl Into<String>,
        token_url: impl Into<String>,
        client_id: impl Into<String>,
    ) -> Self {
        Self {
            authorize_url: authorize_url.into(),
            token_url: token_url.into(),
            client_id: client_id.into(),
            scopes: Vec::new(),
            redirect_host: "127.0.0.1".into(),
            redirect_ports: vec![0],
            redirect_path: "/callback".into(),
            extra_authorize_params: Vec::new(),
            send_nonce: false,
            timeout: Duration::from_secs(300),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
        }
    }

    pub fn with_scopes<I, S>(mut self, scopes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.scopes = scopes.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_redirect(
        mut self,
        host: impl Into<String>,
        ports: Vec<u16>,
        path: impl Into<String>,
    ) -> Self {
        self.redirect_host = host.into();
        self.redirect_ports = if ports.is_empty() { vec![0] } else { ports };
        self.redirect_path = path.into();
        self
    }

    pub fn with_authorize_param(
        mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.extra_authorize_params.push((key.into(), value.into()));
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn with_http_client(mut self, http: reqwest::Client) -> Self {
        self.http = http;
        self
    }

    /// Build the authorize URL for a given redirect URI / PKCE challenge / state.
    pub fn authorize_url_for(
        &self,
        redirect_uri: &str,
        code_challenge: &str,
        state: &str,
        nonce: Option<&str>,
    ) -> Result<String, AuthError> {
        let mut url = url::Url::parse(&self.authorize_url)
            .map_err(|e| AuthError::InvalidResponse(format!("bad authorize_url: {e}")))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("response_type", "code")
                .append_pair("client_id", &self.client_id)
                .append_pair("redirect_uri", redirect_uri);
            if !self.scopes.is_empty() {
                q.append_pair("scope", &self.scopes.join(" "));
            }
            q.append_pair("code_challenge", code_challenge)
                .append_pair("code_challenge_method", Pkce::METHOD)
                .append_pair("state", state);
            if let Some(nonce) = nonce {
                q.append_pair("nonce", nonce);
            }
            for (k, v) in &self.extra_authorize_params {
                q.append_pair(k, v);
            }
        }
        Ok(url.into())
    }

    /// Bind the loopback listener, then return the URL the host should open in
    /// the user's browser together with a handle that completes the flow.
    /// The callback server runs in a background task from this point on.
    pub async fn start(&self) -> Result<PendingLogin, AuthError> {
        let listener = bind_loopback(&self.redirect_ports).await?;
        let port = listener
            .local_addr()
            .map_err(|e| AuthError::Bind(e.to_string()))?
            .port();
        let redirect_uri = format!(
            "http://{}:{}{}",
            self.redirect_host, port, self.redirect_path
        );
        let pkce = Pkce::generate();
        let state = random_state();
        let nonce = self.send_nonce.then(random_state);
        let authorize_url =
            self.authorize_url_for(&redirect_uri, &pkce.challenge, &state, nonce.as_deref())?;

        let cancel = Arc::new(Notify::new());
        let ctx = CallbackCtx {
            client: self.clone(),
            redirect_uri: redirect_uri.clone(),
            verifier: pkce.verifier,
            state,
        };
        let timeout = self.timeout;
        let cancel_task = cancel.clone();
        let task = tokio::spawn(async move {
            tokio::select! {
                _ = cancel_task.notified() => Err(AuthError::Cancelled),
                _ = tokio::time::sleep(timeout) => Err(AuthError::Timeout),
                result = ctx.serve(listener) => result,
            }
        });

        Ok(PendingLogin {
            authorize_url,
            redirect_uri,
            cancel: LoginCancel(cancel),
            task: AbortOnDrop(task),
        })
    }

    /// Exchange an authorization code (exposed for hosts that run their own
    /// redirect handling, e.g. a custom URL scheme).
    pub async fn exchange_code(
        &self,
        code: &str,
        code_verifier: &str,
        redirect_uri: &str,
    ) -> Result<TokenSet, AuthError> {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("client_id", self.client_id.as_str()),
            ("code_verifier", code_verifier),
        ];
        let (status, body) = self.post_token(&form).await?;
        if !(200..300).contains(&status) {
            return Err(token_error(status, &body, false));
        }
        TokenSet::from_token_response(parse_json(&body)?, now_unix())
    }

    /// Refresh-token grant. The returned set carries the *new* refresh token
    /// when the server rotates it (OpenAI and xAI do) and the old one otherwise;
    /// the host must persist the result. 400/401/403 yield
    /// [`AuthError::RefreshRejected`] (sign in again); other failures are
    /// transient.
    pub async fn refresh(&self, refresh_token: &str) -> Result<TokenSet, AuthError> {
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", self.client_id.as_str()),
        ];
        let (status, body) = self.post_token(&form).await?;
        if !(200..300).contains(&status) {
            return Err(token_error(status, &body, true));
        }
        let mut set = TokenSet::from_token_response(parse_json(&body)?, now_unix())?;
        if set.refresh_token.is_none() {
            set.refresh_token = Some(refresh_token.to_string());
        }
        Ok(set)
    }

    async fn post_token(&self, form: &[(&str, &str)]) -> Result<(u16, String), AuthError> {
        let resp = self
            .http
            .post(&self.token_url)
            .header("Accept", "application/json")
            .form(form)
            .send()
            .await
            .map_err(|e| AuthError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        let body = resp
            .text()
            .await
            .map_err(|e| AuthError::Network(e.to_string()))?;
        Ok((status, body))
    }
}

pub(crate) fn parse_json(body: &str) -> Result<Value, AuthError> {
    serde_json::from_str(body)
        .map_err(|e| AuthError::InvalidResponse(format!("{e}: {}", redact_body(body))))
}

fn token_error(status: u16, body: &str, refreshing: bool) -> AuthError {
    let body = redact_body(body);
    if refreshing && matches!(status, 400 | 401 | 403) {
        AuthError::RefreshRejected { status, body }
    } else {
        AuthError::TokenEndpoint { status, body }
    }
}

async fn bind_loopback(ports: &[u16]) -> Result<TcpListener, AuthError> {
    let mut last_err = None;
    for &port in ports {
        match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(l) => return Ok(l),
            Err(e) => last_err = Some(format!("127.0.0.1:{port}: {e}")),
        }
    }
    Err(AuthError::Bind(
        last_err.unwrap_or_else(|| "no ports configured".into()),
    ))
}

/// An in-progress browser sign-in. Dropping it stops the callback server.
pub struct PendingLogin {
    /// Open this in the user's browser.
    pub authorize_url: String,
    /// The redirect URI registered on the authorize URL.
    pub redirect_uri: String,
    cancel: LoginCancel,
    task: AbortOnDrop,
}

impl std::fmt::Debug for PendingLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingLogin")
            .field("authorize_url", &self.authorize_url)
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

impl PendingLogin {
    /// A cloneable handle that cancels the sign-in from elsewhere (e.g. the
    /// user closed the dialog).
    pub fn cancel_handle(&self) -> LoginCancel {
        self.cancel.clone()
    }

    /// Wait for the browser callback and the code exchange.
    pub async fn wait(mut self) -> Result<TokenSet, AuthError> {
        match (&mut self.task.0).await {
            Ok(result) => result,
            Err(_) => Err(AuthError::Cancelled),
        }
    }
}

/// Cancels a [`PendingLogin`] or a device-flow poll.
#[derive(Clone, Default, Debug)]
pub struct LoginCancel(Arc<Notify>);

impl LoginCancel {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        // notify_one stores a permit, so a cancel before the waiter parks is not lost.
        self.0.notify_one();
    }
    pub(crate) async fn cancelled(&self) {
        self.0.notified().await
    }
}

struct AbortOnDrop(JoinHandle<Result<TokenSet, AuthError>>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct CallbackCtx {
    client: OAuthClient,
    redirect_uri: String,
    verifier: String,
    state: String,
}

enum Callback {
    /// Unrelated or forged request; keep waiting.
    Ignore,
    Done(Result<TokenSet, AuthError>),
}

impl CallbackCtx {
    async fn serve(self, listener: TcpListener) -> Result<TokenSet, AuthError> {
        loop {
            let (stream, _) = listener
                .accept()
                .await
                .map_err(|e| AuthError::Bind(format!("accept failed: {e}")))?;
            // A stalled connection must not block the real callback forever.
            match tokio::time::timeout(Duration::from_secs(15), self.handle(stream)).await {
                Ok(Callback::Done(result)) => return result,
                Ok(Callback::Ignore) | Err(_) => continue,
            }
        }
    }

    async fn handle(&self, mut stream: TcpStream) -> Callback {
        let Some(target) = read_request_target(&mut stream).await else {
            let _ = write_page(&mut stream, 400, "Bad request", "Malformed request.").await;
            return Callback::Ignore;
        };
        let Ok(url) = url::Url::parse(&format!("http://loopback{target}")) else {
            let _ = write_page(&mut stream, 400, "Bad request", "Malformed request.").await;
            return Callback::Ignore;
        };
        if url.path() != self.client.redirect_path {
            let _ = write_page(&mut stream, 404, "Not found", "Nothing here.").await;
            return Callback::Ignore;
        }
        let param = |name: &str| {
            url.query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
        };
        let state_ok = param("state")
            .map(|s| bool::from(s.as_bytes().ct_eq(self.state.as_bytes())))
            .unwrap_or(false);
        if !state_ok {
            // Possibly a forged request from another local page: refuse it but
            // keep waiting for the genuine redirect.
            let _ = write_page(
                &mut stream,
                400,
                "Sign-in failed",
                "This sign-in link is invalid or has expired (state mismatch).",
            )
            .await;
            return Callback::Ignore;
        }
        if let Some(error) = param("error") {
            let description = param("error_description");
            let _ = write_page(
                &mut stream,
                400,
                "Sign-in failed",
                &format!(
                    "The authorization server returned an error: {}",
                    description.as_deref().unwrap_or(&error)
                ),
            )
            .await;
            return Callback::Done(Err(if error == "access_denied" {
                AuthError::AccessDenied
            } else {
                AuthError::Authorization { error, description }
            }));
        }
        let Some(code) = param("code") else {
            let _ = write_page(
                &mut stream,
                400,
                "Sign-in failed",
                "Missing authorization code.",
            )
            .await;
            return Callback::Ignore;
        };
        let result = self
            .client
            .exchange_code(&code, &self.verifier, &self.redirect_uri)
            .await;
        let _ = match &result {
            Ok(_) => {
                write_page(
                    &mut stream,
                    200,
                    "Signed in",
                    "Sign-in complete. You can close this window and return to the app.",
                )
                .await
            }
            Err(e) => {
                write_page(
                    &mut stream,
                    500,
                    "Sign-in failed",
                    &format!("Token exchange failed: {e}"),
                )
                .await
            }
        };
        Callback::Done(result)
    }
}

/// Read an HTTP/1.x request head and return the request target of a GET.
async fn read_request_target(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        if buf.len() > 16 * 1024 {
            return None;
        }
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&buf);
    let mut parts = head.lines().next()?.split_whitespace();
    let (method, target) = (parts.next()?, parts.next()?);
    (method == "GET" && target.starts_with('/')).then(|| target.to_string())
}

async fn write_page(
    stream: &mut TcpStream,
    status: u16,
    title: &str,
    message: &str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Bad Request",
    };
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{t}</title>\
         <style>body{{font-family:system-ui,sans-serif;display:flex;align-items:center;\
         justify-content:center;height:100vh;margin:0}}main{{max-width:28rem;padding:1rem;\
         text-align:center}}</style></head><body><main><h1>{t}</h1><p>{m}</p></main></body></html>",
        t = html_escape(title),
        m = html_escape(message)
    );
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::State;
    use axum::routing::post;
    use axum::{Form, Json, Router};
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockAs {
        forms: Mutex<Vec<HashMap<String, String>>>,
    }

    async fn token_endpoint(
        State(s): State<Arc<MockAs>>,
        Form(form): Form<HashMap<String, String>>,
    ) -> (axum::http::StatusCode, Json<Value>) {
        s.forms.lock().unwrap().push(form.clone());
        match form.get("grant_type").map(String::as_str) {
            Some("authorization_code") => {
                if form.get("code").map(String::as_str) != Some("the-code") {
                    return (
                        axum::http::StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({"error": "invalid_grant"})),
                    );
                }
                (
                    axum::http::StatusCode::OK,
                    Json(serde_json::json!({
                        "access_token": "at-1", "refresh_token": "rt-1",
                        "expires_in": 3600, "token_type": "Bearer"
                    })),
                )
            }
            Some("refresh_token") => match form.get("refresh_token").map(String::as_str) {
                Some("rt-1") => (
                    axum::http::StatusCode::OK,
                    Json(serde_json::json!({
                        "access_token": "at-2", "refresh_token": "rt-2", "expires_in": 60
                    })),
                ),
                Some("rt-norotate") => (
                    axum::http::StatusCode::OK,
                    Json(serde_json::json!({"access_token": "at-3", "expires_in": 60})),
                ),
                _ => (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": "invalid_grant"})),
                ),
            },
            _ => (
                axum::http::StatusCode::BAD_REQUEST,
                Json(serde_json::json!({})),
            ),
        }
    }

    async fn mock_as() -> (String, Arc<MockAs>) {
        let state = Arc::new(MockAs::default());
        let app = Router::new()
            .route("/oauth/token", post(token_endpoint))
            .with_state(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), state)
    }

    fn client(base: &str) -> OAuthClient {
        OAuthClient::new(
            format!("{base}/oauth/authorize"),
            format!("{base}/oauth/token"),
            "cid",
        )
        .with_scopes(["openid", "offline_access"])
        .with_redirect("127.0.0.1", vec![0], "/auth/callback")
        .with_authorize_param("originator", "test")
        .with_timeout(Duration::from_secs(10))
    }

    fn query(url: &str) -> HashMap<String, String> {
        url::Url::parse(url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect()
    }

    async fn get(url: &str) -> (u16, String) {
        let r = reqwest::get(url).await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }

    #[tokio::test]
    async fn loopback_flow_end_to_end_with_state_check() {
        let (base, mock) = mock_as().await;
        let pending = client(&base).start().await.unwrap();
        let q = query(&pending.authorize_url);
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["client_id"], "cid");
        assert_eq!(q["scope"], "openid offline_access");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["originator"], "test");
        assert_eq!(q["redirect_uri"], pending.redirect_uri);
        assert!(pending.redirect_uri.starts_with("http://127.0.0.1:"));
        assert!(pending.redirect_uri.ends_with("/auth/callback"));
        let state = q["state"].clone();
        let challenge = q["code_challenge"].clone();

        // Unrelated path and forged state are refused without ending the flow.
        let origin = pending
            .redirect_uri
            .trim_end_matches("/auth/callback")
            .to_string();
        assert_eq!(get(&format!("{origin}/favicon.ico")).await.0, 404);
        let (status, body) = get(&format!(
            "{}?code=the-code&state=forged",
            pending.redirect_uri
        ))
        .await;
        assert_eq!(status, 400);
        assert!(body.contains("state mismatch"));
        assert!(
            mock.forms.lock().unwrap().is_empty(),
            "no exchange on bad state"
        );

        let cb = format!("{}?code=the-code&state={}", pending.redirect_uri, state);
        let browser = tokio::spawn(async move { get(&cb).await });
        let tokens = pending.wait().await.unwrap();
        let (status, body) = browser.await.unwrap();
        assert_eq!(status, 200);
        assert!(body.contains("You can close this window"));
        assert_eq!(tokens.access_token, "at-1");
        assert_eq!(tokens.refresh_token.as_deref(), Some("rt-1"));
        assert!(tokens.expires_at.unwrap() > now_unix());

        let forms = mock.forms.lock().unwrap();
        let form = &forms[0];
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["client_id"], "cid");
        assert_eq!(
            super::super::pkce::challenge_s256(&form["code_verifier"]),
            challenge
        );
    }

    #[tokio::test]
    async fn callback_error_ends_flow() {
        let (base, _) = mock_as().await;
        let pending = client(&base).start().await.unwrap();
        let state = query(&pending.authorize_url)["state"].clone();
        let cb = format!("{}?error=access_denied&state={state}", pending.redirect_uri);
        let browser = tokio::spawn(async move { get(&cb).await });
        assert!(matches!(pending.wait().await, Err(AuthError::AccessDenied)));
        assert_eq!(browser.await.unwrap().0, 400);
    }

    #[tokio::test]
    async fn bad_code_reports_token_endpoint_error() {
        let (base, _) = mock_as().await;
        let pending = client(&base).start().await.unwrap();
        let state = query(&pending.authorize_url)["state"].clone();
        let cb = format!("{}?code=wrong&state={state}", pending.redirect_uri);
        let browser = tokio::spawn(async move { get(&cb).await });
        assert!(matches!(
            pending.wait().await,
            Err(AuthError::TokenEndpoint { status: 400, .. })
        ));
        assert_eq!(browser.await.unwrap().0, 500);
    }

    #[tokio::test]
    async fn cancel_and_timeout() {
        let (base, _) = mock_as().await;
        let pending = client(&base).start().await.unwrap();
        pending.cancel_handle().cancel();
        assert!(matches!(pending.wait().await, Err(AuthError::Cancelled)));

        let pending = client(&base)
            .with_timeout(Duration::from_millis(50))
            .start()
            .await
            .unwrap();
        assert!(matches!(pending.wait().await, Err(AuthError::Timeout)));
    }

    #[tokio::test]
    async fn port_fallback() {
        let (base, _) = mock_as().await;
        let busy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let busy_port = busy.local_addr().unwrap().port();
        let pending = client(&base)
            .with_redirect("localhost", vec![busy_port, 0], "/cb")
            .start()
            .await
            .unwrap();
        assert!(pending.redirect_uri.starts_with("http://localhost:"));
        assert!(!pending.redirect_uri.contains(&format!(":{busy_port}/")));

        let err = client(&base)
            .with_redirect("127.0.0.1", vec![busy_port], "/cb")
            .start()
            .await
            .unwrap_err();
        assert!(matches!(err, AuthError::Bind(_)));
    }

    #[tokio::test]
    async fn refresh_rotates_and_rejects() {
        let (base, mock) = mock_as().await;
        let c = client(&base);
        let t = c.refresh("rt-1").await.unwrap();
        assert_eq!(t.access_token, "at-2");
        assert_eq!(
            t.refresh_token.as_deref(),
            Some("rt-2"),
            "rotated token returned"
        );
        let t = c.refresh("rt-norotate").await.unwrap();
        assert_eq!(
            t.refresh_token.as_deref(),
            Some("rt-norotate"),
            "old token kept"
        );
        let err = c.refresh("revoked").await.unwrap_err();
        assert!(matches!(
            err,
            AuthError::RefreshRejected { status: 400, .. }
        ));
        assert!(err.requires_sign_in());
        assert_eq!(mock.forms.lock().unwrap()[0]["grant_type"], "refresh_token");
    }
}
