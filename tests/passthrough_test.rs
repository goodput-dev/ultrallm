#![cfg(feature = "server")]
//! Pass-through endpoints against an in-process mock upstream: provider routes
//! (`/openai`, `/anthropic`, `/gemini`, `/cohere`, `/mistral`) and custom
//! `general_settings.pass_through_endpoints`. Asserts the exact upstream URL, method,
//! headers and body, the relayed answer (streaming and error statuses included) and auth.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, Uri},
    response::{IntoResponse, Response},
    routing::any,
    Router,
};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use ultrallm::proxy::config::{GeneralSettings, ModelConfig, PoolConfig, ProxyConfig};
use ultrallm::proxy::database::DatabaseAdapter;
use ultrallm::proxy::server::ProxyServer;

fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

#[derive(Debug, Clone)]
struct Captured {
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
}

type Log = Arc<Mutex<Vec<Captured>>>;

const SSE: &str =
    "data: {\"id\":\"c1\",\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\ndata: [DONE]\n\n";

async fn upstream(
    State(log): State<Log>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let streaming = serde_json::from_slice::<Value>(&body)
        .map(|b| b["stream"] == json!(true))
        .unwrap_or(false);
    let path = uri.path().to_string();
    log.lock().unwrap().push(Captured {
        method,
        uri,
        headers,
        body,
    });
    if path.ends_with("/ratelimited") {
        return (
            axum::http::StatusCode::TOO_MANY_REQUESTS,
            [("retry-after", "7")],
            axum::Json(json!({"error": {"message": "slow down"}})),
        )
            .into_response();
    }
    if streaming {
        return ([("content-type", "text/event-stream")], SSE).into_response();
    }
    (
        [("x-upstream", "yes")],
        axum::Json(json!({"ok": true, "path": path})),
    )
        .into_response()
}

struct Keys {
    openai: String,
    anthropic: String,
    gemini: String,
    cohere: String,
    mistral: String,
    custom: String,
}

struct Harness {
    base: String,
    client: Client,
    master_key: String,
    user_key: String,
    keys: Keys,
    log: Log,
    database: Arc<dyn DatabaseAdapter>,
    counter: std::sync::atomic::AtomicU32,
}

fn deployment(name: &str, model: &str, key: &str, base: &str) -> ModelConfig {
    serde_json::from_value(json!({
        "model_name": name,
        "litellm_params": {
            "model": model,
            "api_key": key,
            "api_base": base,
            "use_in_pass_through": true,
        }
    }))
    .unwrap()
}

impl Harness {
    async fn start() -> Self {
        let log: Log = Arc::default();
        let mock = Router::new()
            .fallback(any(upstream))
            .with_state(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
        let mock = format!("http://{mock_addr}");

        let keys = Keys {
            openai: random_secret("k-openai"),
            anthropic: random_secret("k-anthropic"),
            gemini: random_secret("k-gemini"),
            cohere: random_secret("k-cohere"),
            mistral: random_secret("k-mistral"),
            custom: random_secret("k-custom"),
        };
        let master_key = random_secret("sk-gw-master");
        let mut config = ProxyConfig::default_dev();
        if let Some(db) = config.ultrallm_database.as_mut() {
            db.url = "sqlite::memory:".to_string();
            db.pool = Some(PoolConfig {
                max_connections: Some(1),
                min_connections: Some(1),
                connect_timeout: Some(30),
                idle_timeout: None,
            });
        }
        if let Some(auth) = config.ultrallm_auth.as_mut() {
            auth.master_key = Some(master_key.clone());
        }
        config.model_list = vec![
            deployment(
                "gpt",
                "openai/gpt-4o-mini",
                &keys.openai,
                &format!("{mock}/v1"),
            ),
            deployment(
                "claude",
                "anthropic/claude-3-5-haiku",
                &keys.anthropic,
                &mock,
            ),
            deployment(
                "gem",
                "gemini/gemini-1.5-flash",
                &keys.gemini,
                &format!("{mock}/gemini-root"),
            ),
            deployment("cmd", "cohere/command-r", &keys.cohere, &mock),
            deployment("mis", "mistral/mistral-small", &keys.mistral, &mock),
        ];
        let mut general = config.general_settings.clone().unwrap_or_default();
        general.pass_through_endpoints = Some(
            serde_json::from_value(json!([
                {
                    "path": "/custom/echo",
                    "target": format!("{mock}/target"),
                    "headers": {"x-target-key": keys.custom},
                    "include_subpath": true
                },
                {
                    "path": "/open/hook",
                    "target": format!("{mock}/hook"),
                    "auth": false,
                    "forward_headers": ["x-client-trace"],
                    "methods": ["POST"]
                },
                {
                    "path": "/all/headers",
                    "target": format!("{mock}/all"),
                    "forward_headers": true
                },
                // Collides with a built-in route: must not panic, built-in route wins.
                {"path": "/v1/models", "target": format!("{mock}/models")},
                // Not a valid target: logged and never served.
                {"path": "/broken", "target": "not a url"}
            ]))
            .unwrap(),
        );
        config.general_settings = Some::<GeneralSettings>(general);

        let server = ProxyServer::new(config).await.expect("server init");
        let auth = server.auth_service().clone();
        let user = auth
            .register(
                "user@example.com".into(),
                "user".into(),
                uuid::Uuid::new_v4().simple().to_string().repeat(2),
                false,
            )
            .await
            .expect("register user");
        let (user_key, _) = auth
            .create_api_key(
                user.id,
                "user-key".into(),
                vec!["chat_completions".to_string()],
                None,
                None,
                None,
                None,
            )
            .await
            .expect("user key");
        let database = server.database().clone();
        let app = server.create_router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        Self {
            base: format!("http://{addr}"),
            client: Client::new(),
            master_key,
            user_key,
            keys,
            log,
            database,
            counter: std::sync::atomic::AtomicU32::new(1),
        }
    }

    /// A request from a distinct client IP, so the unauthenticated per-IP limit never
    /// interferes.
    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let n = self
            .counter
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.client
            .request(method, format!("{}{}", self.base, path))
            .header("x-forwarded-for", format!("10.1.{}.{}", n / 250, n % 250))
    }

    /// The upstream requests whose path is `path`.
    fn calls_to(&self, path: &str) -> Vec<Captured> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.uri.path() == path)
            .cloned()
            .collect()
    }

    fn only_call_to(&self, path: &str) -> Captured {
        let calls = self.calls_to(path);
        assert_eq!(calls.len(), 1, "one upstream call to {path}: {calls:?}");
        calls[0].clone()
    }
}

fn header<'a>(call: &'a Captured, name: &str) -> Option<&'a str> {
    call.headers.get(name).map(|v| v.to_str().unwrap())
}

#[tokio::test]
async fn openai_route_forwards_with_the_deployment_key() {
    let h = Harness::start().await;
    let body = json!({"model": "gpt-4o-mini", "messages": [{"role": "user", "content": "hi"}]});
    let resp = h
        .req(
            reqwest::Method::POST,
            "/openai/v1/chat/completions?api-version=1&x=y",
        )
        .bearer_auth(&h.user_key)
        .header("openai-organization", "org-1")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["x-upstream"], "yes");
    let answer: Value = resp.json().await.unwrap();
    assert_eq!(answer, json!({"ok": true, "path": "/v1/chat/completions"}));

    let call = h.only_call_to("/v1/chat/completions");
    assert_eq!(call.method, Method::POST);
    assert_eq!(call.uri.query(), Some("api-version=1&x=y"));
    assert_eq!(
        header(&call, "authorization"),
        Some(format!("Bearer {}", h.keys.openai).as_str())
    );
    assert_eq!(header(&call, "openai-organization"), Some("org-1"));
    assert_eq!(header(&call, "content-type"), Some("application/json"));
    assert_eq!(serde_json::from_slice::<Value>(&call.body).unwrap(), body);

    // The call is in the request log, attributed to the caller's key.
    let mut found = false;
    for _ in 0..50 {
        let logs = h
            .database
            .request_logs()
            .find_by_date_range(
                chrono::Utc::now() - chrono::Duration::hours(1),
                chrono::Utc::now() + chrono::Duration::hours(1),
                0,
                100,
            )
            .await
            .unwrap();
        if let Some(log) = logs
            .iter()
            .find(|l| l.endpoint == "/openai/v1/chat/completions")
        {
            assert_eq!(log.status_code, 200);
            assert_eq!(log.provider, "passthrough/openai");
            assert!(log.api_key_id.is_some());
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(found, "pass-through call logged");
}

#[tokio::test]
async fn openai_route_streams_and_relays_error_statuses() {
    let h = Harness::start().await;
    let resp = h
        .req(
            reqwest::Method::POST,
            "/openai_passthrough/v1/chat/completions",
        )
        .bearer_auth(&h.user_key)
        .json(&json!({"model": "gpt-4o-mini", "stream": true, "messages": []}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    assert_eq!(resp.text().await.unwrap(), SSE);

    let resp = h
        .req(reqwest::Method::POST, "/openai/v1/ratelimited")
        .bearer_auth(&h.user_key)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(resp.headers()["retry-after"], "7");
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["message"], "slow down");
}

#[tokio::test]
async fn anthropic_route_uses_x_api_key_both_ways() {
    let h = Harness::start().await;
    let body = json!({"model": "claude-3-5-haiku", "max_tokens": 8, "messages": []});
    let resp = h
        .req(reqwest::Method::POST, "/anthropic/v1/messages")
        .header("x-api-key", &h.user_key)
        .header("anthropic-beta", "tools-2024-04-04")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let call = h.only_call_to("/v1/messages");
    assert_eq!(call.method, Method::POST);
    assert_eq!(header(&call, "x-api-key"), Some(h.keys.anthropic.as_str()));
    assert_eq!(header(&call, "anthropic-version"), Some("2023-06-01"));
    assert_eq!(header(&call, "anthropic-beta"), Some("tools-2024-04-04"));
    assert_eq!(header(&call, "authorization"), None);
    assert_eq!(serde_json::from_slice::<Value>(&call.body).unwrap(), body);
}

#[tokio::test]
async fn gemini_route_accepts_the_key_query_parameter() {
    let h = Harness::start().await;
    let path = "/v1beta/models/gemini-1.5-flash:generateContent";
    let resp = h
        .req(reqwest::Method::POST, &format!("/gemini{path}"))
        .query(&[("alt", "sse"), ("key", h.user_key.as_str())])
        .json(&json!({"contents": []}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let call = h.only_call_to(&format!("/gemini-root{path}"));
    assert_eq!(
        call.uri.query(),
        Some(format!("alt=sse&key={}", h.keys.gemini).as_str()),
        "the caller's key is replaced by the provider key"
    );
    assert_eq!(header(&call, "x-goog-api-key"), None);

    // x-goog-api-key works too.
    let resp = h
        .req(reqwest::Method::GET, "/gemini/v1beta/models")
        .header("x-goog-api-key", &h.user_key)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let call = h.only_call_to("/gemini-root/v1beta/models");
    assert_eq!(call.method, Method::GET);
    assert_eq!(header(&call, "x-goog-api-key"), None);
}

#[tokio::test]
async fn cohere_and_mistral_routes_use_bearer_keys() {
    let h = Harness::start().await;
    let resp = h
        .req(reqwest::Method::GET, "/cohere/v2/models")
        .bearer_auth(&h.user_key)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let call = h.only_call_to("/v2/models");
    assert_eq!(call.method, Method::GET);
    assert_eq!(
        header(&call, "authorization"),
        Some(format!("Bearer {}", h.keys.cohere).as_str())
    );
    assert!(call.body.is_empty());

    let resp = h
        .req(reqwest::Method::POST, "/mistral/v1/embeddings")
        .bearer_auth(&h.master_key)
        .json(&json!({"input": ["a"]}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let call = h.only_call_to("/v1/embeddings");
    assert_eq!(
        header(&call, "authorization"),
        Some(format!("Bearer {}", h.keys.mistral).as_str())
    );
}

#[tokio::test]
async fn provider_routes_require_a_valid_key() {
    let h = Harness::start().await;
    for path in [
        "/openai/v1/models",
        "/openai_passthrough/v1/models",
        "/anthropic/v1/models",
        "/gemini/v1beta/models",
        "/cohere/v2/models",
        "/mistral/v1/models",
    ] {
        let resp = h.req(reqwest::Method::GET, path).send().await.unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{path} without key"
        );
        let resp = h
            .req(reqwest::Method::GET, path)
            .bearer_auth("sk-not-a-real-key")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{path} bad key");
        let resp = h
            .req(reqwest::Method::GET, path)
            .header("x-api-key", "sk-not-a-real-key")
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{path} bad x-api-key"
        );
    }
    assert!(h
        .log
        .lock()
        .unwrap()
        .iter()
        .all(|c| !c.uri.path().contains("models")));
}

#[tokio::test]
async fn custom_endpoint_is_served_at_its_path_with_subpaths() {
    let h = Harness::start().await;
    let resp = h
        .req(reqwest::Method::PUT, "/custom/echo/a/b?x=1")
        .bearer_auth(&h.user_key)
        .header("x-not-forwarded", "1")
        .body("raw body")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let call = h.only_call_to("/target/a/b");
    assert_eq!(call.method, Method::PUT);
    assert_eq!(call.uri.query(), Some("x=1"));
    assert_eq!(header(&call, "x-target-key"), Some(h.keys.custom.as_str()));
    assert_eq!(header(&call, "authorization"), None, "proxy key stays here");
    assert_eq!(header(&call, "x-not-forwarded"), None);
    assert_eq!(&call.body[..], b"raw body");

    let resp = h
        .req(reqwest::Method::POST, "/custom/echo")
        .bearer_auth(&h.user_key)
        .json(&json!({"q": 1}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let call = h.only_call_to("/target");
    assert_eq!(header(&call, "content-type"), Some("application/json"));

    // Auth is on by default.
    let resp = h
        .req(reqwest::Method::POST, "/custom/echo/a")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    // The old /passthrough/ prefix is gone.
    let resp = h
        .req(reqwest::Method::POST, "/passthrough/custom/echo")
        .bearer_auth(&h.user_key)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn custom_endpoint_options_auth_methods_and_forward_headers() {
    let h = Harness::start().await;
    let resp = h
        .req(reqwest::Method::POST, "/open/hook")
        .header("x-client-trace", "t-1")
        .header("x-other", "no")
        .header("x-pass-x-upstream-flag", "on")
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "auth: false needs no key");
    let call = h.only_call_to("/hook");
    assert_eq!(header(&call, "x-client-trace"), Some("t-1"));
    assert_eq!(header(&call, "x-other"), None);
    assert_eq!(header(&call, "x-upstream-flag"), Some("on"));

    let resp = h
        .req(reqwest::Method::GET, "/open/hook")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    let resp = h
        .req(reqwest::Method::POST, "/open/hook/sub")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND, "no include_subpath");

    let resp = h
        .req(reqwest::Method::GET, "/all/headers")
        .bearer_auth(&h.user_key)
        .header("x-any", "1")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let call = h.only_call_to("/all");
    assert_eq!(header(&call, "x-any"), Some("1"));
    assert_eq!(header(&call, "authorization"), None);
}

#[tokio::test]
async fn built_in_routes_win_and_bad_entries_do_not_break_startup() {
    let h = Harness::start().await;
    let resp = h
        .req(reqwest::Method::GET, "/v1/models")
        .bearer_auth(&h.master_key)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["object"], "list");
    assert!(h.calls_to("/models").is_empty());

    let resp = h
        .req(reqwest::Method::GET, "/broken")
        .bearer_auth(&h.master_key)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let resp = h
        .req(reqwest::Method::GET, "/no/such/route")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}
