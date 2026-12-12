//! GitHub Copilot provider (OpenAI-compatible `/chat/completions`), using a
//! GitHub OAuth token obtained with the device flow
//! (`crate::embedded::auth::device`).
//!
//! Two authentication modes:
//! - [`CopilotAuthMode::TokenExchange`] (default): exchange the GitHub token
//!   for a short-lived Copilot API token at
//!   `GET {github api}/copilot_internal/v2/token` (`Authorization: token <gh>`
//!   → `{token, expires_at, refresh_in, endpoints.api}`), cached in the
//!   provider and refreshed 60 s before expiry. The chat endpoint comes from
//!   `endpoints.api`.
//! - [`CopilotAuthMode::Direct`]: send the GitHub OAuth token itself as
//!   `Bearer` to the Copilot API (Zed's current approach); the API endpoint is
//!   discovered via GraphQL `viewer { copilotEndpoints { api } }` and cached.
//!
//! Request headers: `Editor-Version`, `Editor-Plugin-Version` (optional),
//! `Copilot-Integration-Id` (optional), `User-Agent`, `X-GitHub-Api-Version`
//! (optional), `Openai-Intent` / `X-Interaction-Type`, `X-Initiator`
//! (`user` when the last message is from the user, else `agent`), and
//! `Copilot-Vision-Request: true` when any message carries an image.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::providers::chatgpt::common::{
    error_from_response, network, openai_chat_body, parse_error, resolve_model, unsupported,
};
use crate::providers::ProviderTrait;

const PROVIDER: &str = "copilot";
const MODEL_PREFIXES: &[&str] = &["copilot/", "github_copilot/", "github-copilot/"];

pub const DEFAULT_COPILOT_API: &str = "https://api.githubcopilot.com";

/// `Copilot-Integration-Id` used by VS Code Copilot Chat.
///
/// **Belongs to GitHub/VS Code.** Sending it from another app impersonates
/// that integration and needs legal/ToS review; it is never sent implicitly.
pub const VSCODE_CHAT_INTEGRATION_ID: &str = "vscode-chat";

/// `X-GitHub-Api-Version` value sent by Zed's Copilot client (2026-11).
pub const DEFAULT_COPILOT_API_VERSION: &str = "2026-08-01";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CopilotAuthMode {
    #[default]
    TokenExchange,
    Direct,
}

/// Header and endpoint configuration.
#[derive(Debug, Clone)]
pub struct CopilotConfig {
    pub auth_mode: CopilotAuthMode,
    /// `Editor-Version`, e.g. `deputyOS/1.2.0`.
    pub editor_version: String,
    /// `Editor-Plugin-Version`; omitted when `None`.
    pub editor_plugin_version: Option<String>,
    /// `Copilot-Integration-Id`; omitted when `None`.
    pub integration_id: Option<String>,
    pub user_agent: String,
    /// `Openai-Intent` / `X-Interaction-Type`.
    pub intent: String,
    /// `X-GitHub-Api-Version`; omitted when `None`.
    pub api_version: Option<String>,
    /// GitHub REST/GraphQL base (default `https://api.github.com`, or
    /// `https://api.<enterprise host>`).
    pub github_api_base: Option<String>,
    /// Force the Copilot API base instead of the discovered one.
    pub copilot_api_base: Option<String>,
    /// Refresh the exchanged token this many seconds before it expires.
    pub refresh_skew_secs: i64,
}

impl Default for CopilotConfig {
    fn default() -> Self {
        Self {
            auth_mode: CopilotAuthMode::TokenExchange,
            editor_version: format!("ultrallm/{}", env!("CARGO_PKG_VERSION")),
            editor_plugin_version: None,
            integration_id: None,
            user_agent: format!("ultrallm/{}", env!("CARGO_PKG_VERSION")),
            intent: "conversation-agent".into(),
            api_version: Some(DEFAULT_COPILOT_API_VERSION.into()),
            github_api_base: None,
            copilot_api_base: None,
            refresh_skew_secs: 60,
        }
    }
}

/// A Copilot API token from the exchange endpoint.
#[derive(Clone)]
pub struct CopilotApiToken {
    pub token: String,
    /// Unix seconds.
    pub expires_at: i64,
    pub refresh_in: Option<i64>,
    /// `endpoints.api` — base URL for chat/models.
    pub api_endpoint: Option<String>,
}

impl std::fmt::Debug for CopilotApiToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CopilotApiToken")
            .field("token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("api_endpoint", &self.api_endpoint)
            .finish()
    }
}

#[derive(Default)]
struct Cache {
    token: Option<CopilotApiToken>,
    direct_endpoint: Option<String>,
}

pub struct CopilotProvider {
    client: reqwest::Client,
    github_token: String,
    enterprise_base: Option<String>,
    config: CopilotConfig,
    default_model: Option<String>,
    cache: Mutex<Cache>,
}

impl CopilotProvider {
    /// `enterprise_base`: GitHub Enterprise host or URL (`acme.ghe.com`).
    pub fn new(github_token: impl Into<String>, enterprise_base: Option<String>) -> Self {
        Self::with_config(github_token, enterprise_base, CopilotConfig::default())
    }

    pub fn with_config(
        github_token: impl Into<String>,
        enterprise_base: Option<String>,
        config: CopilotConfig,
    ) -> Self {
        Self {
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(30))
                .pool_max_idle_per_host(10)
                .build()
                .unwrap_or_default(),
            github_token: github_token.into(),
            enterprise_base: enterprise_base.filter(|s| !s.trim().is_empty()),
            config,
            default_model: None,
            cache: Mutex::new(Cache::default()),
        }
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.default_model = Some(model.into());
        self
    }

    pub fn with_http_client(mut self, client: reqwest::Client) -> Self {
        self.client = client;
        self
    }

    pub fn config(&self) -> &CopilotConfig {
        &self.config
    }

    fn enterprise_host(&self) -> Option<String> {
        self.enterprise_base.as_deref().map(|e| {
            let e = e.trim();
            let e = e
                .strip_prefix("https://")
                .or_else(|| e.strip_prefix("http://"))
                .unwrap_or(e);
            e.split('/').next().unwrap_or(e).to_string()
        })
    }

    fn github_api_base(&self) -> String {
        if let Some(b) = &self.config.github_api_base {
            return b.trim_end_matches('/').to_string();
        }
        match self.enterprise_host() {
            Some(host) => format!("https://api.{host}"),
            None => "https://api.github.com".into(),
        }
    }

    fn default_api_endpoint(&self) -> String {
        match self.enterprise_host() {
            Some(host) => format!("https://copilot-api.{host}"),
            None => DEFAULT_COPILOT_API.into(),
        }
    }

    /// The exchanged Copilot API token, from cache unless within
    /// `refresh_skew_secs` of expiry. Only meaningful in `TokenExchange` mode.
    pub async fn api_token(&self) -> Result<CopilotApiToken> {
        let mut cache = self.cache.lock().await;
        let now = chrono::Utc::now().timestamp();
        if let Some(t) = &cache.token {
            if now + self.config.refresh_skew_secs < t.expires_at {
                return Ok(t.clone());
            }
        }
        let resp = self
            .client
            .get(format!(
                "{}/copilot_internal/v2/token",
                self.github_api_base()
            ))
            .header("authorization", format!("token {}", self.github_token))
            .header("accept", "application/json")
            .headers(self.editor_headers())
            .send()
            .await
            .map_err(|e| network(PROVIDER, e))?;
        if !resp.status().is_success() {
            return Err(error_from_response(PROVIDER, resp).await);
        }
        let v: Value = resp.json().await.map_err(|e| parse_error(PROVIDER, e))?;
        let token = v
            .get("token")
            .and_then(Value::as_str)
            .ok_or_else(|| parse_error(PROVIDER, "token exchange response has no token"))?
            .to_string();
        let refresh_in = v.get("refresh_in").and_then(Value::as_i64);
        let expires_at = v
            .get("expires_at")
            .and_then(Value::as_i64)
            .or_else(|| refresh_in.map(|r| now + r + 60))
            .unwrap_or(now + 25 * 60);
        let t = CopilotApiToken {
            token,
            expires_at,
            refresh_in,
            api_endpoint: v
                .pointer("/endpoints/api")
                .and_then(Value::as_str)
                .map(|s| s.trim_end_matches('/').to_string()),
        };
        cache.token = Some(t.clone());
        Ok(t)
    }

    /// Drop the cached Copilot token / endpoint (e.g. after a 401).
    pub async fn invalidate(&self) {
        *self.cache.lock().await = Cache::default();
    }

    async fn discover_direct_endpoint(&self) -> String {
        if let Some(e) = self.cache.lock().await.direct_endpoint.clone() {
            return e;
        }
        let discovered = async {
            let resp = self
                .client
                .post(format!("{}/graphql", self.github_api_base()))
                .bearer_auth(&self.github_token)
                .header("user-agent", &self.config.user_agent)
                .json(&json!({"query": "query { viewer { copilotEndpoints { api } } }"}))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let v: Value = resp.json().await.ok()?;
            v.pointer("/data/viewer/copilotEndpoints/api")
                .and_then(Value::as_str)
                .map(|s| s.trim_end_matches('/').to_string())
        }
        .await;
        let endpoint = discovered.unwrap_or_else(|| self.default_api_endpoint());
        self.cache.lock().await.direct_endpoint = Some(endpoint.clone());
        endpoint
    }

    /// `(api base, bearer token)` for the Copilot API.
    async fn credentials(&self) -> Result<(String, String)> {
        let (base, token) = match self.config.auth_mode {
            CopilotAuthMode::TokenExchange => {
                let t = self.api_token().await?;
                (
                    t.api_endpoint
                        .unwrap_or_else(|| self.default_api_endpoint()),
                    t.token,
                )
            }
            CopilotAuthMode::Direct => {
                let base = match &self.config.copilot_api_base {
                    Some(_) => String::new(),
                    None => self.discover_direct_endpoint().await,
                };
                (base, self.github_token.clone())
            }
        };
        let base = self
            .config
            .copilot_api_base
            .clone()
            .unwrap_or(base)
            .trim_end_matches('/')
            .to_string();
        Ok((base, token))
    }

    fn editor_headers(&self) -> HeaderMap {
        let mut h = HeaderMap::new();
        let mut put = |name: &'static str, value: &str| {
            if let Ok(v) = HeaderValue::from_str(value) {
                h.insert(HeaderName::from_static(name), v);
            }
        };
        put("editor-version", &self.config.editor_version);
        put("user-agent", &self.config.user_agent);
        if let Some(v) = &self.config.editor_plugin_version {
            put("editor-plugin-version", v);
        }
        if let Some(v) = &self.config.integration_id {
            put("copilot-integration-id", v);
        }
        if let Some(v) = &self.config.api_version {
            put("x-github-api-version", v);
        }
        h
    }

    fn chat_headers(&self, token: &str, messages: &Value) -> HeaderMap {
        let mut h = self.editor_headers();
        let mut put = |name: &'static str, value: &str| {
            if let Ok(v) = HeaderValue::from_str(value) {
                h.insert(HeaderName::from_static(name), v);
            }
        };
        put("authorization", &format!("Bearer {token}"));
        put("openai-intent", &self.config.intent);
        put("x-interaction-type", &self.config.intent);
        let last_role = messages
            .as_array()
            .and_then(|m| m.last())
            .and_then(|m| m.get("role"))
            .and_then(Value::as_str);
        put(
            "x-initiator",
            if last_role == Some("user") {
                "user"
            } else {
                "agent"
            },
        );
        if has_image(messages) {
            put("copilot-vision-request", "true");
        }
        h
    }

    async fn post_chat(
        &self,
        messages: Value,
        params: &HashMap<String, Value>,
        stream: bool,
    ) -> Result<reqwest::Response> {
        let model = resolve_model(
            PROVIDER,
            params,
            self.default_model.as_deref(),
            MODEL_PREFIXES,
        )?;
        let (base, token) = self.credentials().await?;
        let headers = self.chat_headers(&token, &messages);
        let body = openai_chat_body(&model, messages, params, stream);
        let resp = self
            .client
            .post(format!("{base}/chat/completions"))
            .headers(headers)
            .header(
                "accept",
                if stream {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            )
            .json(&body)
            .send()
            .await
            .map_err(|e| network(PROVIDER, e))?;
        if !resp.status().is_success() {
            if resp.status().as_u16() == 401 {
                self.invalidate().await;
            }
            return Err(error_from_response(PROVIDER, resp).await);
        }
        Ok(resp)
    }
}

fn has_image(messages: &Value) -> bool {
    messages.as_array().into_iter().flatten().any(|m| {
        m.get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|p| p.get("type").and_then(Value::as_str) == Some("image_url"))
    })
}

#[async_trait]
impl ProviderTrait for CopilotProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let resp = self.post_chat(messages, &params, false).await?;
        resp.json().await.map_err(|e| parse_error(PROVIDER, e))
    }

    /// Raw OpenAI-format SSE response.
    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        Ok(Some(self.post_chat(messages, &params, true).await?))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(unsupported(PROVIDER, "embeddings"))
    }

    /// `GET {api}/models`, keeping enabled chat models (default model first)
    /// and exposing capabilities: `supports_tools`, `supports_vision`,
    /// `supports_parallel_tool_calls`, `context_window`, `max_output_tokens`,
    /// `max_prompt_tokens`, `reasoning_efforts`, `is_premium`,
    /// `premium_multiplier`, `restricted_to`, `supported_endpoints`,
    /// `model_picker_enabled`, `is_default`. Models whose
    /// `supported_endpoints` lacks `/chat/completions` cannot be used through
    /// this provider's chat path.
    async fn list_models(&self) -> Result<Value> {
        let (base, token) = self.credentials().await?;
        let mut headers = self.editor_headers();
        if let Ok(v) = HeaderValue::from_str(&format!("Bearer {token}")) {
            headers.insert(reqwest::header::AUTHORIZATION, v);
        }
        let resp = self
            .client
            .get(format!("{base}/models"))
            .headers(headers)
            .send()
            .await
            .map_err(|e| network(PROVIDER, e))?;
        if !resp.status().is_success() {
            return Err(error_from_response(PROVIDER, resp).await);
        }
        let v: Value = resp.json().await.map_err(|e| parse_error(PROVIDER, e))?;
        Ok(json!({"object": "list", "data": map_models(&v)}))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": PROVIDER,
            "api": "chat_completions",
            "auth_mode": format!("{:?}", self.config.auth_mode),
            "enterprise": self.enterprise_base,
            "default_model": self.default_model,
            "supports_streaming": true,
            "supports_tools": true,
            "supports_embeddings": false,
        })
    }

    fn get_provider_name(&self) -> &str {
        PROVIDER
    }

    fn supports_streaming(&self) -> bool {
        true
    }
}

fn map_models(v: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = v
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m.pointer("/capabilities/type").and_then(Value::as_str) == Some("chat"))
        .filter(|m| {
            m.pointer("/policy/state")
                .and_then(Value::as_str)
                .is_none_or(|s| s == "enabled")
        })
        .map(|m| {
            let caps = m.get("capabilities").unwrap_or(&Value::Null);
            let sup = caps.get("supports").unwrap_or(&Value::Null);
            let lim = caps.get("limits").unwrap_or(&Value::Null);
            let b = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
            json!({
                "id": m.get("id"),
                "object": "model",
                "created": 0,
                "owned_by": m.get("vendor"),
                "display_name": m.get("name"),
                "family": caps.get("family"),
                "context_window": lim.get("max_context_window_tokens"),
                "max_output_tokens": lim.get("max_output_tokens"),
                "max_prompt_tokens": lim.get("max_prompt_tokens"),
                "supports_tools": b(sup, "tool_calls"),
                "supports_parallel_tool_calls": b(sup, "parallel_tool_calls"),
                "supports_vision": b(sup, "vision"),
                "supports_streaming": b(sup, "streaming"),
                "supports_thinking": b(sup, "thinking"),
                "reasoning_efforts": sup.get("reasoning_effort").cloned().unwrap_or(json!([])),
                "is_premium": m.pointer("/billing/is_premium").and_then(Value::as_bool).unwrap_or(false),
                "premium_multiplier": m.pointer("/billing/multiplier"),
                "restricted_to": m.pointer("/billing/restricted_to"),
                "supported_endpoints": m.get("supported_endpoints").cloned().unwrap_or(json!([])),
                "model_picker_enabled": b(m, "model_picker_enabled"),
                "is_default": b(m, "is_chat_default"),
            })
        })
        .collect();
    if let Some(i) = out.iter().position(|m| m["is_default"] == true) {
        let d = out.remove(i);
        out.insert(0, d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::error::ProviderError;
    use axum::extract::State;
    use axum::http::{HeaderMap as AxHeaders, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};

    #[derive(Default)]
    struct Mock {
        base: StdMutex<String>,
        exchanges: AtomicUsize,
        expires_in: StdMutex<i64>,
        chat_headers: StdMutex<Vec<AxHeaders>>,
        chat_bodies: StdMutex<Vec<Value>>,
    }

    async fn token(State(m): State<Arc<Mock>>, h: AxHeaders) -> Response {
        if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("token gho_good") {
            return (StatusCode::UNAUTHORIZED, r#"{"message":"Bad credentials"}"#).into_response();
        }
        assert!(h.get("editor-version").is_some());
        let n = m.exchanges.fetch_add(1, Ordering::SeqCst) + 1;
        let exp = chrono::Utc::now().timestamp() + *m.expires_in.lock().unwrap();
        Json(json!({
            "token": format!("cop-{n}"), "expires_at": exp, "refresh_in": 1500,
            "endpoints": {"api": format!("{}/api", m.base.lock().unwrap())}
        }))
        .into_response()
    }

    async fn chat(State(m): State<Arc<Mock>>, h: AxHeaders, Json(body): Json<Value>) -> Response {
        m.chat_headers.lock().unwrap().push(h.clone());
        m.chat_bodies.lock().unwrap().push(body.clone());
        let auth = h
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if !auth.starts_with("Bearer cop-") && auth != "Bearer gho_good" {
            return (StatusCode::UNAUTHORIZED, "{}").into_response();
        }
        if body["model"] == "busy" {
            return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "9")], "{}").into_response();
        }
        if body["stream"] == true {
            return (
                [("content-type", "text/event-stream")],
                "data: {\"choices\":[]}\n\ndata: [DONE]\n\n",
            )
                .into_response();
        }
        Json(json!({"id": "x", "object": "chat.completion", "model": body["model"],
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}]}))
        .into_response()
    }

    async fn models() -> Json<Value> {
        Json(json!({"data": [
            {"id": "gpt-x", "name": "GPT X", "vendor": "OpenAI", "is_chat_default": false, "model_picker_enabled": true,
             "billing": {"is_premium": false},
             "capabilities": {"type": "chat", "family": "gpt", "limits": {"max_context_window_tokens": 128000},
                              "supports": {"tool_calls": true, "vision": false, "streaming": true}}},
            {"id": "claude-y", "name": "Claude Y", "vendor": "Anthropic", "is_chat_default": true, "model_picker_enabled": true,
             "billing": {"is_premium": true, "multiplier": 1.0}, "policy": {"state": "enabled"},
             "supported_endpoints": ["/chat/completions", "/v1/messages"],
             "capabilities": {"type": "chat", "family": "claude", "limits": {"max_context_window_tokens": 200000, "max_output_tokens": 64000},
                              "supports": {"tool_calls": true, "vision": true, "parallel_tool_calls": true}}},
            {"id": "embed", "name": "E", "vendor": "OpenAI", "capabilities": {"type": "embeddings", "supports": {}}},
            {"id": "off", "name": "Off", "vendor": "OpenAI", "policy": {"state": "disabled"},
             "capabilities": {"type": "chat", "supports": {}}}
        ]}))
    }

    async fn graphql(State(m): State<Arc<Mock>>) -> Json<Value> {
        Json(
            json!({"data": {"viewer": {"copilotEndpoints": {"api": format!("{}/api", m.base.lock().unwrap())}}}}),
        )
    }

    async fn server() -> (String, Arc<Mock>) {
        let m = Arc::new(Mock::default());
        *m.expires_in.lock().unwrap() = 1800;
        let app = Router::new()
            .route("/copilot_internal/v2/token", get(token))
            .route("/graphql", post(graphql))
            .route("/api/chat/completions", post(chat))
            .route("/api/models", get(models))
            .with_state(m.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        *m.base.lock().unwrap() = format!("http://{addr}");
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}"), m)
    }

    fn provider(base: &str, token: &str, mode: CopilotAuthMode) -> CopilotProvider {
        CopilotProvider::with_config(
            token,
            None,
            CopilotConfig {
                auth_mode: mode,
                github_api_base: Some(base.to_string()),
                editor_version: "deputyOS/1.0".into(),
                integration_id: Some("my-integration".into()),
                ..Default::default()
            },
        )
        .with_model("gpt-x")
    }

    #[tokio::test]
    async fn exchange_caches_and_sends_headers() {
        let (base, m) = server().await;
        let p = provider(&base, "gho_good", CopilotAuthMode::TokenExchange);
        let msgs = json!([{"role": "user", "content": [
            {"type": "text", "text": "look"}, {"type": "image_url", "image_url": {"url": "data:,"}}
        ]}]);
        let mut params = HashMap::new();
        params.insert("temperature".to_string(), json!(0.1));
        params.insert("internal_flag".to_string(), json!(true));
        let r = p
            .chat_completion(msgs.clone(), params.clone())
            .await
            .unwrap();
        assert_eq!(r["choices"][0]["message"]["content"], "hi");
        p.chat_completion(
            json!([{"role": "tool", "tool_call_id": "a", "content": "x"}]),
            HashMap::new(),
        )
        .await
        .unwrap();
        assert_eq!(m.exchanges.load(Ordering::SeqCst), 1, "token cached");

        let hs = m.chat_headers.lock().unwrap();
        assert_eq!(hs[0]["authorization"], "Bearer cop-1");
        assert_eq!(hs[0]["editor-version"], "deputyOS/1.0");
        assert_eq!(hs[0]["copilot-integration-id"], "my-integration");
        assert_eq!(hs[0]["openai-intent"], "conversation-agent");
        assert_eq!(hs[0]["x-initiator"], "user");
        assert_eq!(hs[0]["copilot-vision-request"], "true");
        assert_eq!(hs[0]["x-github-api-version"], DEFAULT_COPILOT_API_VERSION);
        assert_eq!(hs[1]["x-initiator"], "agent");
        assert!(hs[1].get("copilot-vision-request").is_none());
        let b = &m.chat_bodies.lock().unwrap()[0];
        assert_eq!(b["model"], "gpt-x");
        assert_eq!(b["temperature"], 0.1);
        assert!(b.get("internal_flag").is_none());
    }

    #[tokio::test]
    async fn exchange_refreshes_near_expiry() {
        let (base, m) = server().await;
        *m.expires_in.lock().unwrap() = 30; // inside the 60 s skew
        let p = provider(&base, "gho_good", CopilotAuthMode::TokenExchange);
        assert_eq!(p.api_token().await.unwrap().token, "cop-1");
        assert_eq!(p.api_token().await.unwrap().token, "cop-2");
        *m.expires_in.lock().unwrap() = 1800;
        assert_eq!(p.api_token().await.unwrap().token, "cop-3");
        assert_eq!(p.api_token().await.unwrap().token, "cop-3");
    }

    #[tokio::test]
    async fn errors_are_typed() {
        let (base, _) = server().await;
        let bad = provider(&base, "gho_bad", CopilotAuthMode::TokenExchange);
        let err = bad
            .chat_completion(json!([]), HashMap::new())
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::AuthFailed(_))
        ));

        let p = provider(&base, "gho_good", CopilotAuthMode::TokenExchange);
        let params = HashMap::from([("model".to_string(), json!("copilot/busy"))]);
        let err = p
            .chat_completion_stream(json!([]), params)
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::RateLimited {
                retry_after: Some(9),
                ..
            })
        ));
    }

    #[tokio::test]
    async fn direct_mode_streams_and_lists_models() {
        let (base, m) = server().await;
        let p = provider(&base, "gho_good", CopilotAuthMode::Direct);
        let resp = p
            .chat_completion_stream(json!([{"role": "user", "content": "x"}]), HashMap::new())
            .await
            .unwrap()
            .unwrap();
        assert!(resp.text().await.unwrap().contains("[DONE]"));
        assert_eq!(m.exchanges.load(Ordering::SeqCst), 0);
        assert_eq!(
            m.chat_headers.lock().unwrap()[0]["authorization"],
            "Bearer gho_good"
        );
        assert_eq!(m.chat_bodies.lock().unwrap()[0]["stream"], true);

        let models = p.list_models().await.unwrap();
        let data = models["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        assert_eq!(data[0]["id"], "claude-y", "default model first");
        assert_eq!(data[0]["is_premium"], true);
        assert_eq!(data[0]["supports_vision"], true);
        assert_eq!(data[0]["context_window"], 200000);
        assert_eq!(data[1]["supports_tools"], true);
    }

    #[test]
    fn enterprise_urls() {
        let p = CopilotProvider::new("t", Some("https://acme.ghe.com/".into()));
        assert_eq!(p.github_api_base(), "https://api.acme.ghe.com");
        assert_eq!(p.default_api_endpoint(), "https://copilot-api.acme.ghe.com");
        let p = CopilotProvider::new("t", None);
        assert_eq!(p.github_api_base(), "https://api.github.com");
        assert_eq!(p.default_api_endpoint(), DEFAULT_COPILOT_API);
    }
}
