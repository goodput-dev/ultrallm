#![cfg(feature = "server")]
//! Access-control regression tests for management routes.
//!
//! The LiteLLM-compatible key/user/cache routes must behave exactly like their
//! `/admin/*` counterparts: no credentials -> 401, non-admin credentials -> 403.
//! Feedback writes need valid credentials; feedback reads are admin-only.

use reqwest::{Client, Method, StatusCode};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use ultrallm::proxy::config::{PoolConfig, ProxyConfig};
use ultrallm::proxy::server::ProxyServer;

/// Random per-run password, so no credential is hard-coded in the test.
fn random_password() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Random per-run secret so no credential is hard-coded in the test.
fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

struct TestServer {
    base: String,
    master_key: String,
    client: Client,
    user_key: String,
    other_user_key: String,
    admin_user_id: String,
    counter: AtomicU32,
}

impl TestServer {
    async fn start() -> Self {
        let master_key = random_secret("sk-test-master");
        let mut config = ProxyConfig::default_dev();
        if let Some(db) = config.ultrallm_database.as_mut() {
            db.url = "sqlite::memory:".to_string();
            // One connection so every query sees the same in-memory database.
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

        let server = ProxyServer::new(config).await.expect("server init");
        let auth = server.auth_service().clone();

        let admin = auth
            .register(
                "admin@example.com".into(),
                "admin".into(),
                random_password(),
                true,
            )
            .await
            .expect("register admin");
        let user = auth
            .register(
                "user@example.com".into(),
                "user".into(),
                random_password(),
                false,
            )
            .await
            .expect("register user");
        let other = auth
            .register(
                "other@example.com".into(),
                "other".into(),
                random_password(),
                false,
            )
            .await
            .expect("register other user");

        let perms = vec!["chat_completions".to_string(), "read_models".to_string()];
        let (user_key, _) = auth
            .create_api_key(
                user.id,
                "user-key".into(),
                perms.clone(),
                None,
                None,
                None,
                None,
            )
            .await
            .expect("user key");
        let (other_user_key, _) = auth
            .create_api_key(other.id, "other-key".into(), perms, None, None, None, None)
            .await
            .expect("other key");

        let app = server.create_router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        Self {
            base: format!("http://{addr}"),
            master_key,
            client: Client::new(),
            user_key,
            other_user_key,
            admin_user_id: admin.id.to_string(),
            counter: AtomicU32::new(1),
        }
    }

    /// Send a request. Each request uses a distinct client IP so the strict
    /// unauthenticated per-IP rate limit never interferes with the assertions.
    async fn send(
        &self,
        method: Method,
        path: &str,
        bearer: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        let mut req = self
            .client
            .request(method, format!("{}{}", self.base, path))
            .header("x-forwarded-for", format!("10.0.{}.{}", n / 250, n % 250));
        if let Some(token) = bearer {
            req = req.bearer_auth(token);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await.expect("request");
        let status = resp.status();
        let body = resp.json::<Value>().await.unwrap_or(Value::Null);
        (status, body)
    }
}

fn management_routes(admin_user_id: &str) -> Vec<(Method, &'static str, Option<Value>)> {
    vec![
        (
            Method::POST,
            "/key/generate",
            Some(json!({
                "user_id": admin_user_id,
                "key_name": "minted",
                "permissions": ["admin"]
            })),
        ),
        (Method::GET, "/key/info", None),
        (Method::GET, "/key/list", None),
        (Method::POST, "/team/new", Some(json!({"team_alias": "t"}))),
        (Method::GET, "/team/list", None),
        (
            Method::POST,
            "/organization/new",
            Some(json!({"organization_alias": "o"})),
        ),
        (Method::GET, "/user/list", None),
        (Method::GET, "/spend/keys", None),
        (Method::GET, "/global/spend", None),
        (
            Method::POST,
            "/key/update",
            Some(json!({"key": uuid::Uuid::new_v4(), "is_active": false})),
        ),
        (Method::POST, "/key/delete", Some(json!({}))),
        (
            Method::POST,
            "/user/new",
            Some(json!({
                "email": "new@example.com",
                "username": "newuser",
                "password": random_password(),
                "is_admin": true
            })),
        ),
        (Method::GET, "/user/info", None),
        (
            Method::POST,
            "/user/update",
            Some(json!({"is_admin": true})),
        ),
        (Method::POST, "/user/delete", Some(json!({}))),
        (Method::POST, "/cache/delete", Some(json!({"keys": []}))),
        (Method::GET, "/cache/ping", None),
        (Method::GET, "/health/deployments", None),
        (Method::GET, "/health/services", None),
        (Method::GET, "/v1/feedback", None),
        (
            Method::GET,
            "/v1/feedback/00000000-0000-0000-0000-000000000000",
            None,
        ),
        (Method::GET, "/v1/feedback/metrics/accuracy", None),
    ]
}

#[tokio::test]
async fn management_routes_reject_missing_credentials() {
    let srv = TestServer::start().await;
    for (method, path, body) in management_routes(&srv.admin_user_id) {
        let (status, _) = srv.send(method.clone(), path, None, body).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {path} without credentials"
        );
    }
}

#[tokio::test]
async fn management_routes_reject_non_admin_keys() {
    let srv = TestServer::start().await;
    for (method, path, body) in management_routes(&srv.admin_user_id) {
        let (status, _) = srv
            .send(method.clone(), path, Some(&srv.user_key), body)
            .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{method} {path} with a non-admin key"
        );
    }
}

#[tokio::test]
async fn admin_credentials_can_use_compat_routes() {
    let srv = TestServer::start().await;

    let (status, body) = srv
        .send(Method::GET, "/key/list", Some(&srv.master_key), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = srv
        .send(
            Method::POST,
            "/key/generate",
            Some(&srv.master_key),
            Some(json!({
                "user_id": srv.admin_user_id,
                "key_alias": "ops",
                "permissions": ["chat_completions"]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["key"].as_str().unwrap().starts_with("sk-"), "{body}");

    let (status, body) = srv
        .send(
            Method::POST,
            "/user/new",
            Some(&srv.master_key),
            Some(json!({
                "user_email": "made-by-admin@example.com",
                "user_role": "internal_user",
                "password": random_password()
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, _) = srv
        .send(Method::GET, "/v1/feedback", Some(&srv.master_key), None)
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn detailed_health_routes_answer_admins_and_probes_stay_public() {
    let srv = TestServer::start().await;
    for path in ["/health/deployments", "/health/services", "/cache/ping"] {
        let (status, body) = srv
            .send(Method::GET, path, Some(&srv.master_key), None)
            .await;
        assert_eq!(status, StatusCode::OK, "GET {path} as admin: {body}");
    }
    for path in [
        "/health",
        "/ready",
        "/health/readiness",
        "/health/liveliness",
    ] {
        let (status, body) = srv.send(Method::GET, path, None, None).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "GET {path} without credentials: {body}"
        );
    }
}

#[tokio::test]
async fn public_registration_still_works_and_cannot_self_promote() {
    let srv = TestServer::start().await;
    let (status, body) = srv
        .send(
            Method::POST,
            "/auth/register",
            None,
            Some(json!({
                "email": "self@example.com",
                "username": "self",
                "password": random_password(),
                "is_admin": true
            })),
        )
        .await;
    assert!(status.is_success(), "{status} {body}");
    assert_eq!(body["data"]["user"]["is_admin"], json!(false), "{body}");
}

#[tokio::test]
async fn feedback_writes_require_credentials_and_episode_ownership() {
    let srv = TestServer::start().await;

    // No credentials -> 401 on every write route.
    let episode = uuid::Uuid::new_v4();
    let writes = [
        (
            "/v1/feedback".to_string(),
            json!({"inference_id": episode, "metric_name": "thumbs", "value": true}),
        ),
        ("/v1/episodes".to_string(), json!({})),
        (
            format!("/v1/episodes/{episode}/inferences"),
            json!({"inference_id": uuid::Uuid::new_v4()}),
        ),
        (format!("/v1/episodes/{episode}/end"), json!({})),
    ];
    for (path, body) in writes {
        let (status, _) = srv.send(Method::POST, &path, None, Some(body)).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "POST {path} without credentials"
        );
    }

    // A user can create and manage their own episode...
    let (status, body) = srv
        .send(
            Method::POST,
            "/v1/episodes",
            Some(&srv.user_key),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let episode_id = body["data"]["id"].as_str().expect("episode id").to_string();

    let add_path = format!("/v1/episodes/{episode_id}/inferences");
    let add_body = json!({"inference_id": uuid::Uuid::new_v4()});
    let (status, body) = srv
        .send(
            Method::POST,
            &add_path,
            Some(&srv.user_key),
            Some(add_body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // ...but another non-admin user cannot touch it.
    let (status, _) = srv
        .send(
            Method::POST,
            &add_path,
            Some(&srv.other_user_key),
            Some(add_body),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let end_path = format!("/v1/episodes/{episode_id}/end");
    let (status, _) = srv
        .send(
            Method::POST,
            &end_path,
            Some(&srv.other_user_key),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, body) = srv
        .send(
            Method::POST,
            &end_path,
            Some(&srv.user_key),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
