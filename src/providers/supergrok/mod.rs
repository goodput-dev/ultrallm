//! SuperGrok (xAI subscription) provider: the OpenAI-compatible xAI API at
//! `https://api.x.ai/v1` with an OAuth access token from auth.x.ai (see
//! [`oauth`] and `crate::embedded::auth::OAuthClient::supergrok`), sent as
//! `Authorization: Bearer`. Design follows Zed's `x_ai_subscribed`: same API
//! and headers as the API-key xAI provider, chat completions with
//! `max_completion_tokens`, no `reasoning_effort: "none"`.
//!
//! A 403 means the account's plan does not include API access; it is returned
//! as `ProviderError::ApiError { status: 403 }` (not `AuthFailed`) so hosts
//! don't loop the user through sign-in.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use serde_json::{json, Value};

use crate::providers::chatgpt::common::{
    error_from_response, error_message, network, openai_chat_body, parse_error, resolve_model,
    unsupported,
};
use crate::providers::error::ProviderError;
use crate::providers::ProviderTrait;

/// auth.x.ai OAuth constants (from Zed's `x_ai_subscribed`).
pub mod oauth {
    pub const XAI_AUTHORIZE_URL: &str = "https://auth.x.ai/oauth2/authorize";
    pub const XAI_TOKEN_URL: &str = "https://auth.x.ai/oauth2/token";
    pub const XAI_SCOPES: &[&str] = &[
        "openid",
        "profile",
        "email",
        "offline_access",
        "grok-cli:access",
        "api:access",
    ];
    /// Loopback redirect registered for the client below:
    /// `http://127.0.0.1:56121/callback`.
    pub const XAI_REDIRECT_HOST: &str = "127.0.0.1";
    pub const XAI_REDIRECT_PORTS: &[u16] = &[56121];
    pub const XAI_REDIRECT_PATH: &str = "/callback";

    /// Public OAuth client id Zed uses for SuperGrok sign-in.
    ///
    /// **Belongs to xAI / its registrant (Zed), not to this project.** Using
    /// it needs legal/ToS review; it is never used implicitly.
    pub const XAI_ZED_CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
}

pub const XAI_API_BASE: &str = "https://api.x.ai/v1";
const PROVIDER: &str = "supergrok";
const MODEL_PREFIXES: &[&str] = &["supergrok/", "x_ai_subscribed/", "xai/"];

/// Models offered to SuperGrok subscribers (Zed's list, 2026-11):
/// `(id, display name, context window, supports images)`. xAI exposes no
/// subscription-specific catalogue, so this list is static.
pub const STATIC_MODELS: &[(&str, &str, u64, bool)] = &[
    ("grok-4.7", "Grok 4.7", 500_000, true),
    ("grok-4.6", "Grok 4.6", 500_000, true),
    ("grok-4.5", "Grok 4.5", 500_000, true),
    ("grok-build-0.1", "Grok Build 0.1", 256_000, false),
];

pub struct SuperGrokProvider {
    client: reqwest::Client,
    access_token: String,
    base_url: String,
    default_model: Option<String>,
}

impl SuperGrokProvider {
    pub fn new(access_token: impl Into<String>, base_url: Option<String>) -> Self {
        Self {
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(30))
                .pool_max_idle_per_host(10)
                .build()
                .unwrap_or_default(),
            access_token: access_token.into(),
            base_url: base_url
                .unwrap_or_else(|| XAI_API_BASE.to_string())
                .trim_end_matches('/')
                .to_string(),
            default_model: None,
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

    fn body(
        &self,
        messages: Value,
        params: &HashMap<String, Value>,
        stream: bool,
    ) -> Result<Value> {
        let model = resolve_model(
            PROVIDER,
            params,
            self.default_model.as_deref(),
            MODEL_PREFIXES,
        )?;
        let mut body = openai_chat_body(&model, messages, params, stream);
        let obj = body.as_object_mut().expect("object");
        if let Some(max) = obj.remove("max_tokens") {
            obj.entry("max_completion_tokens").or_insert(max);
        }
        if obj.get("reasoning_effort").and_then(Value::as_str) == Some("none") {
            obj.remove("reasoning_effort");
        }
        if stream && !obj.contains_key("stream_options") {
            obj.insert("stream_options".into(), json!({"include_usage": true}));
        }
        Ok(body)
    }

    async fn post(&self, body: &Value, stream: bool) -> Result<reqwest::Response> {
        let resp = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(&self.access_token)
            .header(
                "accept",
                if stream {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            )
            .json(body)
            .send()
            .await
            .map_err(|e| network(PROVIDER, e))?;
        if resp.status().as_u16() == 403 {
            let msg = error_message(&resp.text().await.unwrap_or_default());
            return Err(ProviderError::ApiError {
                provider: PROVIDER.into(),
                status: 403,
                message: format!(
                    "this Grok account cannot use the xAI API (plan does not include API access): {msg}"
                ),
            }
            .into());
        }
        if !resp.status().is_success() {
            return Err(error_from_response(PROVIDER, resp).await);
        }
        Ok(resp)
    }
}

#[async_trait]
impl ProviderTrait for SuperGrokProvider {
    async fn chat_completion(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Value> {
        let body = self.body(messages, &params, false)?;
        let resp = self.post(&body, false).await?;
        resp.json().await.map_err(|e| parse_error(PROVIDER, e))
    }

    /// Raw OpenAI-format SSE response.
    async fn chat_completion_stream(
        &self,
        messages: Value,
        params: HashMap<String, Value>,
    ) -> Result<Option<reqwest::Response>> {
        let body = self.body(messages, &params, true)?;
        Ok(Some(self.post(&body, true).await?))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(unsupported(PROVIDER, "embeddings"))
    }

    async fn list_models(&self) -> Result<Value> {
        let data: Vec<Value> = STATIC_MODELS
            .iter()
            .map(|(id, name, ctx, images)| {
                json!({"id": id, "object": "model", "created": 0, "owned_by": "xai",
                       "display_name": name, "context_window": ctx,
                       "supports_images": images, "supports_tools": true})
            })
            .collect();
        Ok(json!({"object": "list", "data": data}))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "provider": PROVIDER,
            "api": "chat_completions",
            "base_url": self.base_url,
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::routing::post;
    use axum::{Json, Router};
    use std::sync::{Arc, Mutex};

    async fn server() -> (String, Arc<Mutex<Vec<(HeaderMap, Value)>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s2 = seen.clone();
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |h: HeaderMap, Json(b): Json<Value>| {
                let seen = s2.clone();
                async move {
                    seen.lock().unwrap().push((h, b.clone()));
                    let r: Response = match b["model"].as_str() {
                        Some("noplan") => {
                            (StatusCode::FORBIDDEN, r#"{"error":"no access"}"#).into_response()
                        }
                        Some("expired") => (StatusCode::UNAUTHORIZED, "{}").into_response(),
                        Some("busy") => {
                            (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "3")], "{}")
                                .into_response()
                        }
                        _ => Json(json!({"choices": [{"message": {"content": "ok"}}]}))
                            .into_response(),
                    };
                    r
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}/v1"), seen)
    }

    #[tokio::test]
    async fn request_shape_and_errors() {
        let (base, seen) = server().await;
        let p = SuperGrokProvider::new("xat", Some(base)).with_model("grok-4.7");
        let params = HashMap::from([
            ("max_tokens".to_string(), json!(50)),
            ("reasoning_effort".to_string(), json!("none")),
        ]);
        let r = p
            .chat_completion(json!([{"role": "user", "content": "hi"}]), params)
            .await
            .unwrap();
        assert_eq!(r["choices"][0]["message"]["content"], "ok");
        {
            let s = seen.lock().unwrap();
            let (h, b) = &s[0];
            assert_eq!(h["authorization"], "Bearer xat");
            assert_eq!(b["model"], "grok-4.7");
            assert_eq!(b["max_completion_tokens"], 50);
            assert!(b.get("max_tokens").is_none() && b.get("reasoning_effort").is_none());
        }
        p.chat_completion_stream(json!([]), HashMap::new())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            seen.lock().unwrap()[1].1["stream_options"]["include_usage"],
            true
        );

        let m =
            |name: &str| HashMap::from([("model".to_string(), json!(format!("supergrok/{name}")))]);
        let e = p.chat_completion(json!([]), m("noplan")).await.unwrap_err();
        assert!(matches!(
            e.downcast_ref::<ProviderError>(),
            Some(ProviderError::ApiError { status: 403, .. })
        ));
        let e = p
            .chat_completion(json!([]), m("expired"))
            .await
            .unwrap_err();
        assert!(matches!(
            e.downcast_ref::<ProviderError>(),
            Some(ProviderError::AuthFailed(_))
        ));
        let e = p.chat_completion(json!([]), m("busy")).await.unwrap_err();
        assert!(matches!(
            e.downcast_ref::<ProviderError>(),
            Some(ProviderError::RateLimited {
                retry_after: Some(3),
                ..
            })
        ));
        assert_eq!(p.list_models().await.unwrap()["data"][0]["id"], "grok-4.7");
    }
}
