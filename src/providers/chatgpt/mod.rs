//! ChatGPT subscription provider: the Codex backend at
//! `https://chatgpt.com/backend-api/codex`, authenticated with a ChatGPT
//! OAuth access token (see `crate::embedded::auth::OAuthClient::chatgpt`).
//!
//! The backend speaks only the OpenAI **Responses** API and only streams, so
//! requests are translated from Chat Completions ([`request`]) and responses
//! translated back ([`stream`]); non-streaming calls consume the stream.
//!
//! Headers (from openai/codex and Zed's `openai_subscribed`):
//! `Authorization: Bearer <access token>`, `chatgpt-account-id: <account>`,
//! `OpenAI-Beta: responses=experimental`, `originator: <app>`,
//! `Accept: text/event-stream`, and when a `prompt_cache_key` / `session_id`
//! param is supplied, `session-id` + `thread-id` (routing / cache affinity).

pub(crate) mod common;
pub mod request;
pub mod stream;

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{json, Value};

use self::common::{error_from_response, network, parse_error, resolve_model, unsupported};
use crate::providers::ProviderTrait;

pub const CHATGPT_CODEX_BASE_URL: &str = "https://chatgpt.com/backend-api/codex";
const PROVIDER: &str = "chatgpt";
const MODEL_PREFIXES: &[&str] = &["chatgpt/", "openai-subscribed/", "codex/"];

/// Client compatibility version sent to the model catalogue
/// (`GET {base}/models?client_version=`); the backend hides models whose
/// `minimal_client_version` is higher. Same value Zed uses.
pub const DEFAULT_CATALOG_CLIENT_VERSION: &str = "0.999.0";

/// Fallback model list used when the catalogue endpoint is unavailable
/// (404 / 5xx / network). Mirrors the current Codex lineup as of 2026-11
/// (`(id, display name, context window)`); the live catalogue is preferred.
pub const STATIC_MODELS: &[(&str, &str, u64)] = &[
    ("gpt-5.6-sol", "GPT-5.6 Sol", 372_000),
    ("gpt-5.6-terra", "GPT-5.6 Terra", 372_000),
    ("gpt-5.6-luna", "GPT-5.6 Luna", 372_000),
    ("gpt-5.5", "GPT-5.5", 272_000),
    ("gpt-5.4", "GPT-5.4", 272_000),
    ("gpt-5.4-mini", "GPT-5.4 Mini", 272_000),
];

/// ChatGPT (Codex backend) provider for one signed-in account.
pub struct ChatGptProvider {
    client: reqwest::Client,
    access_token: String,
    account_id: Option<String>,
    base_url: String,
    originator: String,
    default_model: Option<String>,
    catalog_client_version: String,
}

impl ChatGptProvider {
    /// `account_id` is the `chatgpt_account_id` claim (`TokenSet::account_id`).
    pub fn new(
        access_token: impl Into<String>,
        account_id: Option<String>,
        base_url: Option<String>,
    ) -> Self {
        Self {
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(30))
                .pool_max_idle_per_host(10)
                .build()
                .unwrap_or_default(),
            access_token: access_token.into(),
            account_id: account_id.filter(|s| !s.is_empty()),
            base_url: base_url
                .unwrap_or_else(|| CHATGPT_CODEX_BASE_URL.to_string())
                .trim_end_matches('/')
                .to_string(),
            originator: "ultrallm".into(),
            default_model: None,
            catalog_client_version: DEFAULT_CATALOG_CLIENT_VERSION.into(),
        }
    }

    /// Model used when the request has no `model` param.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.default_model = Some(model.into());
        self
    }

    /// `originator` header value identifying the calling app.
    pub fn with_originator(mut self, originator: impl Into<String>) -> Self {
        self.originator = originator.into();
        self
    }

    pub fn with_http_client(mut self, client: reqwest::Client) -> Self {
        self.client = client;
        self
    }

    pub fn with_catalog_client_version(mut self, v: impl Into<String>) -> Self {
        self.catalog_client_version = v.into();
        self
    }

    fn headers(&self, session: Option<&str>) -> HeaderMap {
        let mut h = HeaderMap::new();
        let mut put = |name: &'static str, value: &str| {
            if let Ok(v) = HeaderValue::from_str(value) {
                h.insert(HeaderName::from_static(name), v);
            }
        };
        put("authorization", &format!("Bearer {}", self.access_token));
        put("openai-beta", "responses=experimental");
        put("originator", &self.originator);
        if let Some(acct) = &self.account_id {
            put("chatgpt-account-id", acct);
        }
        if let Some(s) = session {
            put("session-id", s);
            put("thread-id", s);
        }
        h
    }

    /// Build the Responses body for a chat request.
    pub fn build_request(
        &self,
        messages: &Value,
        params: &HashMap<String, Value>,
    ) -> Result<(String, Value)> {
        let model = resolve_model(
            PROVIDER,
            params,
            self.default_model.as_deref(),
            MODEL_PREFIXES,
        )?;
        let mut params = params.clone();
        if !params.contains_key("prompt_cache_key") {
            if let Some(s) = params.get("session_id").cloned() {
                params.insert("prompt_cache_key".into(), s);
            }
        }
        let body = request::chat_to_responses(&model, messages, &params).map_err(|e| {
            crate::providers::error::ProviderError::ApiError {
                provider: PROVIDER.into(),
                status: 400,
                message: e.to_string(),
            }
        })?;
        Ok((model, body))
    }

    /// POST `{base}/responses`; returns the raw SSE response or a typed error.
    pub async fn send_responses(&self, body: &Value) -> Result<reqwest::Response> {
        let session = body.get("prompt_cache_key").and_then(Value::as_str);
        let resp = self
            .client
            .post(format!("{}/responses", self.base_url))
            .headers(self.headers(session))
            .header("accept", "text/event-stream")
            .json(body)
            .send()
            .await
            .map_err(|e| network(PROVIDER, e))?;
        if !resp.status().is_success() {
            return Err(error_from_response(PROVIDER, resp).await);
        }
        Ok(resp)
    }

    fn static_models() -> Value {
        let data: Vec<Value> = STATIC_MODELS
            .iter()
            .map(|(id, name, ctx)| {
                json!({"id": id, "object": "model", "created": 0, "owned_by": "openai",
                       "display_name": name, "context_window": ctx})
            })
            .collect();
        json!({"object": "list", "data": data})
    }
}

#[async_trait]
impl ProviderTrait for ChatGptProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let (model, body) = self.build_request(&messages, &params)?;
        let resp = self.send_responses(&body).await?;
        stream::collect_chat_completion(stream::chunk_stream(resp, &model)).await
    }

    /// Returns the raw **Responses** SSE response; translate it with
    /// [`stream::chunk_stream`].
    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let (_, body) = self.build_request(&messages, &params)?;
        Ok(Some(self.send_responses(&body).await?))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(unsupported(PROVIDER, "embeddings"))
    }

    /// Live catalogue (`GET {base}/models?client_version=`; listed models,
    /// sorted by priority) with [`STATIC_MODELS`] as fallback when the
    /// endpoint is missing or failing. Auth errors are returned.
    async fn list_models(&self) -> Result<Value> {
        let resp = self
            .client
            .get(format!("{}/models", self.base_url))
            .query(&[("client_version", self.catalog_client_version.as_str())])
            .headers(self.headers(None))
            .header("accept", "application/json")
            .send()
            .await;
        let resp = match resp {
            Ok(r) => r,
            Err(_) => return Ok(Self::static_models()),
        };
        let status = resp.status().as_u16();
        if matches!(status, 401 | 403 | 429) {
            return Err(error_from_response(PROVIDER, resp).await);
        }
        if !resp.status().is_success() {
            return Ok(Self::static_models());
        }
        let v: Value = resp.json().await.map_err(|e| parse_error(PROVIDER, e))?;
        let mut models: Vec<&Value> = v
            .get("models")
            .and_then(Value::as_array)
            .map(|m| m.iter().collect())
            .unwrap_or_default();
        models.retain(|m| {
            m.get("visibility")
                .and_then(Value::as_str)
                .unwrap_or("list")
                == "list"
        });
        models.sort_by_key(|m| {
            m.get("priority")
                .and_then(Value::as_i64)
                .unwrap_or(i64::MAX)
        });
        if models.is_empty() {
            return Ok(Self::static_models());
        }
        let data: Vec<Value> = models
            .into_iter()
            .map(|m| {
                let efforts: Vec<Value> = m
                    .get("supported_reasoning_levels")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|l| l.get("effort").cloned()).collect())
                    .unwrap_or_default();
                let supports_images = m
                    .get("input_modalities")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().any(|x| x == "image"))
                    .unwrap_or(true);
                json!({
                    "id": m.get("slug"),
                    "object": "model",
                    "created": 0,
                    "owned_by": "openai",
                    "display_name": m.get("display_name"),
                    "context_window": m.get("context_window").or_else(|| m.get("max_context_window")),
                    "supports_images": supports_images,
                    "supports_tools": true,
                    "default_reasoning_effort": m.get("default_reasoning_level"),
                    "reasoning_efforts": efforts,
                })
            })
            .collect();
        Ok(json!({"object": "list", "data": data}))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": PROVIDER,
            "api": "responses",
            "base_url": self.base_url,
            "default_model": self.default_model,
            "supports_streaming": true,
            "supports_tools": true,
            "supports_vision": true,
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

#[cfg(test)]
mod tests {
    use super::stream::fixtures;
    use super::*;
    use crate::providers::error::ProviderError;
    use axum::extract::State;
    use axum::http::{HeaderMap as AxHeaders, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use futures_util::StreamExt;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Seen {
        headers: Mutex<Vec<AxHeaders>>,
        bodies: Mutex<Vec<Value>>,
    }

    async fn responses(
        State(s): State<Arc<Seen>>,
        headers: AxHeaders,
        Json(body): Json<Value>,
    ) -> Response {
        s.headers.lock().unwrap().push(headers);
        s.bodies.lock().unwrap().push(body.clone());
        let fixture = match body["model"].as_str() {
            Some("expired") => {
                return (
                    StatusCode::UNAUTHORIZED,
                    r#"{"error":{"message":"token expired"}}"#,
                )
                    .into_response()
            }
            Some("limited") => {
                return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "42")], "{}")
                    .into_response()
            }
            Some("fail") => fixtures::FAILED,
            Some("text") => fixtures::TEXT,
            _ => fixtures::TOOL_CALL,
        };
        ([("content-type", "text/event-stream")], fixture).into_response()
    }

    async fn models() -> Json<Value> {
        Json(json!({"models": [
            {"slug": "b", "display_name": "B", "visibility": "list", "priority": 2, "context_window": 1000,
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "high"}], "input_modalities": ["text"]},
            {"slug": "hidden", "display_name": "H", "visibility": "hide", "priority": 0},
            {"slug": "a", "display_name": "A", "visibility": "list", "priority": 1}
        ]}))
    }

    async fn server() -> (String, Arc<Seen>) {
        let seen = Arc::new(Seen::default());
        let app = Router::new()
            .route("/codex/responses", post(responses))
            .route("/codex/models", get(models))
            .with_state(seen.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}/codex"), seen)
    }

    fn params(model: &str) -> HashMap<String, Value> {
        HashMap::from([("model".to_string(), json!(model))])
    }

    #[tokio::test]
    async fn streams_from_local_server_with_headers() {
        let (base, seen) = server().await;
        let p = ChatGptProvider::new("tok", Some("acct-1".into()), Some(base))
            .with_originator("deputyos");
        let mut prm = params("chatgpt/gpt-5.5");
        prm.insert("session_id".into(), json!("sess-9"));
        let resp = p
            .chat_completion_stream(
                json!([{"role": "system", "content": "sys"}, {"role": "user", "content": "hi"}]),
                prm,
            )
            .await
            .unwrap()
            .unwrap();
        let chunks: Vec<Value> = stream::chunk_stream(resp, "gpt-5.5")
            .map(|c| c.unwrap())
            .collect()
            .await;
        assert_eq!(chunks.last().unwrap()["usage"]["prompt_tokens"], 100);

        let h = &seen.headers.lock().unwrap()[0];
        assert_eq!(h["authorization"], "Bearer tok");
        assert_eq!(h["chatgpt-account-id"], "acct-1");
        assert_eq!(h["openai-beta"], "responses=experimental");
        assert_eq!(h["originator"], "deputyos");
        assert_eq!(h["session-id"], "sess-9");
        assert_eq!(h["accept"], "text/event-stream");
        let b = &seen.bodies.lock().unwrap()[0];
        assert_eq!(b["model"], "gpt-5.5");
        assert_eq!(b["instructions"], "sys");
        assert_eq!(b["store"], false);
        assert_eq!(b["stream"], true);
        assert_eq!(b["prompt_cache_key"], "sess-9");
    }

    #[tokio::test]
    async fn non_streaming_consumes_stream() {
        let (base, _) = server().await;
        let p = ChatGptProvider::new("tok", None, Some(base));
        let c = p
            .chat_completion(json!([{"role": "user", "content": "hi"}]), params("text"))
            .await
            .unwrap();
        assert_eq!(c["choices"][0]["message"]["content"], "Hello, world");

        let err = p
            .chat_completion(json!([{"role": "user", "content": "hi"}]), params("fail"))
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::RateLimited { .. })
        ));
    }

    #[tokio::test]
    async fn http_errors_are_typed() {
        let (base, _) = server().await;
        let p = ChatGptProvider::new("tok", None, Some(base));
        let msgs = json!([{"role": "user", "content": "hi"}]);
        let err = p
            .chat_completion(msgs.clone(), params("expired"))
            .await
            .unwrap_err();
        match err.downcast_ref::<ProviderError>() {
            Some(ProviderError::AuthFailed(m)) => assert!(m.contains("token expired")),
            other => panic!("{other:?}"),
        }
        let err = p
            .chat_completion_stream(msgs, params("limited"))
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::RateLimited {
                retry_after: Some(42),
                ..
            })
        ));
        let err = p
            .chat_completion(json!([]), HashMap::new())
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ProviderError>(),
            Some(ProviderError::ModelNotFound(_))
        ));
    }

    #[tokio::test]
    async fn model_catalogue_and_fallback() {
        let (base, _) = server().await;
        let m = ChatGptProvider::new("tok", None, Some(base.clone()))
            .list_models()
            .await
            .unwrap();
        let ids: Vec<&str> = m["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["a", "b"]);
        assert_eq!(m["data"][1]["reasoning_efforts"], json!(["low", "high"]));
        assert_eq!(m["data"][1]["supports_images"], false);

        let m = ChatGptProvider::new("tok", None, Some(format!("{base}/nope")))
            .list_models()
            .await
            .unwrap();
        assert_eq!(m["data"].as_array().unwrap().len(), STATIC_MODELS.len());
    }
}
