#![cfg(feature = "server")]
//! Budgets and rate limits on virtual keys, teams and organisations, enforced on LLM
//! requests against a mock OpenAI-compatible upstream.

use axum::{routing::post, Json, Router};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use std::sync::Arc;
use ultrallm::proxy::config::{LiteLLMParams, ModelConfig, PoolConfig, ProxyConfig};
use ultrallm::proxy::database::{
    CreateOrganization, CreateTeam, DatabaseAdapter, EntityKind, LimitsUpdate, RequestLog,
};
use ultrallm::proxy::server::ProxyServer;
use uuid::Uuid;

fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    )
}

/// Mock OpenAI upstream: every chat completion uses 10 tokens.
async fn start_upstream() -> String {
    let app = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            Json(json!({
                "id": "chatcmpl-mock",
                "object": "chat.completion",
                "created": 0,
                "model": body["model"],
                "choices": [{
                    "index": 0,
                    "message": {"role": "assistant", "content": "ok"},
                    "finish_reason": "stop"
                }],
                "usage": {"prompt_tokens": 6, "completion_tokens": 4, "total_tokens": 10}
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}/v1")
}

struct Gateway {
    base: String,
    client: Client,
    db: Arc<dyn DatabaseAdapter>,
    user_id: Uuid,
    key: String,
    key_id: Uuid,
    master: String,
}

impl Gateway {
    async fn start() -> Self {
        let upstream = start_upstream().await;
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
        let master = random_secret("sk-master");
        if let Some(auth) = config.ultrallm_auth.as_mut() {
            auth.master_key = Some(master.clone());
        }
        config.model_list = ["gpt-4o", "gpt-4o-mini"]
            .iter()
            .map(|name| ModelConfig {
                model_name: name.to_string(),
                litellm_params: LiteLLMParams {
                    model: format!("openai/{name}"),
                    api_key: Some(random_secret("sk-upstream")),
                    api_base: Some(upstream.clone()),
                    ..Default::default()
                },
                model_info: None,
                rpm: None,
                tpm: None,
                tags: None,
            })
            .collect();

        let server = ProxyServer::new(config).await.expect("server init");
        let auth = server.auth_service().clone();
        let user = auth
            .register(
                "user@example.com".into(),
                "user".into(),
                uuid::Uuid::new_v4().simple().to_string(),
                false,
            )
            .await
            .expect("register user");
        let (key, key_row) = auth
            .create_api_key(
                user.id,
                "key".into(),
                vec!["chat_completions".into(), "read_models".into()],
                None,
                None,
                None,
                None,
            )
            .await
            .expect("create key");
        let db = server.database().clone();

        let app = server.create_router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        Self {
            base: format!("http://{addr}"),
            client: Client::new(),
            db,
            user_id: user.id,
            key,
            key_id: key_row.id,
            master,
        }
    }

    async fn limit(&self, kind: EntityKind, id: Uuid, update: LimitsUpdate) {
        self.db
            .governance()
            .update_limits(kind, id, update)
            .await
            .expect("update limits");
        // Limits are cached for a second.
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    }

    async fn chat(&self, model: &str) -> reqwest::Response {
        self.chat_as(&self.key, model).await
    }

    async fn chat_as(&self, key: &str, model: &str) -> reqwest::Response {
        self.client
            .post(format!("{}/v1/chat/completions", self.base))
            .bearer_auth(key)
            .json(&json!({"model": model, "messages": [{"role": "user", "content": "hi"}]}))
            .send()
            .await
            .expect("request")
    }

    async fn admin(&self, method: reqwest::Method, path: &str, body: Value) -> (StatusCode, Value) {
        let resp = self
            .client
            .request(method, format!("{}{}", self.base, path))
            .bearer_auth(&self.master)
            .json(&body)
            .send()
            .await
            .expect("admin request");
        let status = resp.status();
        (status, resp.json().await.unwrap_or(Value::Null))
    }

    async fn team_with_org(&self) -> (Uuid, Uuid) {
        let org = self
            .db
            .organizations()
            .create(
                CreateOrganization {
                    name: format!("org-{}", Uuid::new_v4().simple()),
                    slug: None,
                    description: None,
                    metadata: None,
                },
                self.user_id,
            )
            .await
            .expect("org");
        let team = self
            .db
            .teams()
            .create(
                CreateTeam {
                    name: "team".into(),
                    description: None,
                    metadata: None,
                },
                org.id,
                self.user_id,
            )
            .await
            .expect("team");
        self.db
            .governance()
            .assign_key(self.key_id, Some(team.id), None)
            .await
            .expect("assign key");
        (team.id, org.id)
    }
}

#[tokio::test]
async fn keys_have_no_default_rate_limit() {
    let gw = Gateway::start().await;
    for _ in 0..70 {
        assert_eq!(gw.chat("gpt-4o").await.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn key_rpm_limit_returns_429_with_headers() {
    let gw = Gateway::start().await;
    gw.limit(
        EntityKind::Key,
        gw.key_id,
        LimitsUpdate {
            rpm_limit: Some(Some(2)),
            ..Default::default()
        },
    )
    .await;
    let first = gw.chat("gpt-4o").await;
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(
        first.headers()["x-ratelimit-limit-requests"]
            .to_str()
            .unwrap(),
        "2"
    );
    assert_eq!(
        first.headers()["x-ratelimit-remaining-requests"]
            .to_str()
            .unwrap(),
        "1"
    );
    assert_eq!(gw.chat("gpt-4o").await.status(), StatusCode::OK);
    let limited = gw.chat("gpt-4o").await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(limited.headers().contains_key("retry-after"));
}

#[tokio::test]
async fn key_tpm_limit_counts_response_usage() {
    let gw = Gateway::start().await;
    gw.limit(
        EntityKind::Key,
        gw.key_id,
        LimitsUpdate {
            tpm_limit: Some(Some(15)),
            ..Default::default()
        },
    )
    .await;
    // 0 then 10 tokens used: both admitted; 20 >= 15 refuses the third.
    assert_eq!(gw.chat("gpt-4o").await.status(), StatusCode::OK);
    assert_eq!(gw.chat("gpt-4o").await.status(), StatusCode::OK);
    assert_eq!(
        gw.chat("gpt-4o").await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn key_model_rpm_limit_applies_to_that_model_only() {
    let gw = Gateway::start().await;
    gw.limit(
        EntityKind::Key,
        gw.key_id,
        LimitsUpdate {
            model_rpm_limit: Some([("gpt-4o".to_string(), 1)].into()),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(gw.chat("gpt-4o").await.status(), StatusCode::OK);
    assert_eq!(
        gw.chat("gpt-4o").await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(gw.chat("gpt-4o-mini").await.status(), StatusCode::OK);
}

#[tokio::test]
async fn key_budget_is_enforced() {
    let gw = Gateway::start().await;
    gw.limit(
        EntityKind::Key,
        gw.key_id,
        LimitsUpdate {
            max_budget: Some(Some(1.0)),
            spend: Some(1.5),
            ..Default::default()
        },
    )
    .await;
    let resp = gw.chat("gpt-4o").await;
    assert_eq!(resp.status(), StatusCode::PAYMENT_REQUIRED);
    let body: Value = resp.json().await.unwrap();
    assert!(body.to_string().contains("budget"), "{body}");
}

#[tokio::test]
async fn team_and_org_budgets_and_models_are_enforced() {
    let gw = Gateway::start().await;
    let (team, org) = gw.team_with_org().await;

    gw.limit(
        EntityKind::Team,
        team,
        LimitsUpdate {
            models: Some(vec!["gpt-4o-mini".into()]),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(gw.chat("gpt-4o-mini").await.status(), StatusCode::OK);
    assert_eq!(gw.chat("gpt-4o").await.status(), StatusCode::UNAUTHORIZED);

    // The organisation (reached through the key's team) is over budget.
    gw.limit(
        EntityKind::Organization,
        org,
        LimitsUpdate {
            max_budget: Some(Some(10.0)),
            spend: Some(10.0),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        gw.chat("gpt-4o-mini").await.status(),
        StatusCode::PAYMENT_REQUIRED
    );
}

#[tokio::test]
async fn logged_spend_accumulates_on_key_team_org_and_user() {
    let gw = Gateway::start().await;
    let (team, org) = gw.team_with_org().await;
    for _ in 0..2 {
        gw.db
            .request_logs()
            .create(RequestLog {
                id: Uuid::new_v4(),
                user_id: Some(gw.user_id),
                api_key_id: Some(gw.key_id),
                model: "gpt-4o".into(),
                provider: "openai".into(),
                endpoint: "/v1/chat/completions".into(),
                method: "POST".into(),
                status_code: 200,
                request_body: None,
                response_body: None,
                error_message: None,
                latency_ms: 1,
                input_tokens: Some(1),
                output_tokens: Some(1),
                cost: Some(0.25),
                created_at: chrono::Utc::now(),
            })
            .await
            .expect("log");
    }
    let gov = gw.db.governance();
    for (kind, id) in [
        (EntityKind::Key, gw.key_id),
        (EntityKind::Team, team),
        (EntityKind::Organization, org),
        (EntityKind::User, gw.user_id),
    ] {
        let limits = gov.get_limits(kind, id).await.unwrap().unwrap();
        assert!(
            (limits.spend - 0.5).abs() < 1e-9,
            "{kind:?} spend {}",
            limits.spend
        );
    }
}

#[tokio::test]
async fn budget_duration_resets_spend() {
    let gw = Gateway::start().await;
    gw.limit(
        EntityKind::Key,
        gw.key_id,
        LimitsUpdate {
            max_budget: Some(Some(1.0)),
            spend: Some(5.0),
            budget_duration: Some(Some("30d".into())),
            budget_reset_at: Some(Some(chrono::Utc::now() - chrono::Duration::seconds(1))),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(gw.chat("gpt-4o").await.status(), StatusCode::OK);
    let limits = gw
        .db
        .governance()
        .get_limits(EntityKind::Key, gw.key_id)
        .await
        .unwrap()
        .unwrap();
    assert!(limits.budget_reset_at.unwrap() > chrono::Utc::now() + chrono::Duration::days(29));
}

#[tokio::test]
async fn litellm_management_api_flow() {
    use reqwest::Method;
    let gw = Gateway::start().await;

    let (status, org) = gw
        .admin(
            Method::POST,
            "/organization/new",
            json!({"organization_alias": "acme", "max_budget": 100.0}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{org}");
    assert_eq!(org["max_budget"], json!(100.0));

    let (status, team) = gw
        .admin(
            Method::POST,
            "/team/new",
            json!({
                "team_alias": "search",
                "organization_id": org["organization_id"],
                "models": ["gpt-4o"],
                "max_budget": 10.0,
                "budget_duration": "30d",
                "members_with_roles": [{"user_id": "alice@example.com", "role": "admin"}]
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{team}");
    assert_eq!(team["members_with_roles"][0]["role"], "admin", "{team}");

    let (status, key) = gw
        .admin(
            Method::POST,
            "/key/generate",
            json!({
                "user_id": "alice@example.com",
                "team_id": team["team_id"],
                "key_alias": "alice-search",
                "rpm_limit": 1,
                "metadata": {"env": "test"}
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{key}");
    let secret = key["key"].as_str().expect("key").to_string();
    assert_eq!(key["team_id"], team["team_id"]);
    assert_eq!(key["rpm_limit"], json!(1));

    // The team allows gpt-4o only; the key allows one request a minute.
    assert_eq!(
        gw.chat_as(&secret, "gpt-4o-mini").await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(gw.chat_as(&secret, "gpt-4o").await.status(), StatusCode::OK);
    assert_eq!(
        gw.chat_as(&secret, "gpt-4o").await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );

    let (status, info) = gw
        .admin(
            Method::POST,
            "/key/update",
            json!({"key": secret, "rpm_limit": 100}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["rpm_limit"], json!(100));

    let (status, info) = gw
        .admin(Method::POST, "/key/block", json!({"key": secret}))
        .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(
        gw.chat_as(&secret, "gpt-4o").await.status(),
        StatusCode::UNAUTHORIZED
    );
    gw.admin(Method::POST, "/key/unblock", json!({"key": secret}))
        .await;

    let (status, list) = gw.admin(Method::GET, "/team/list", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert!(list
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["team_id"] == team["team_id"]));

    let (status, deleted) = gw
        .admin(Method::POST, "/key/delete", json!({"keys": [secret]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{deleted}");
    assert_eq!(
        gw.chat_as(&secret, "gpt-4o").await.status(),
        StatusCode::UNAUTHORIZED
    );

    let (status, users) = gw
        .admin(
            Method::POST,
            "/user/delete",
            json!({"user_ids": ["alice@example.com"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{users}");
}

/// The governance repository against PostgreSQL (CI's `DATABASE_URL`); skipped elsewhere.
#[tokio::test]
async fn governance_repository_on_postgres() {
    use ultrallm::proxy::database::{CreateApiKey, CreateUser, DatabaseAdapterFactory};
    let Ok(url) = std::env::var("DATABASE_URL") else {
        return;
    };
    if !url.starts_with("postgres") {
        return;
    }
    let db = DatabaseAdapterFactory::create(&url, None)
        .await
        .expect("connect");
    db.initialize().await.expect("migrations");
    let tag = Uuid::new_v4().simple().to_string();
    let user = db
        .users()
        .create(CreateUser {
            email: format!("{tag}@example.com"),
            username: tag.clone(),
            password: uuid::Uuid::new_v4().simple().to_string(),
            is_admin: Some(false),
        })
        .await
        .expect("user");
    let org = db
        .organizations()
        .create(
            CreateOrganization {
                name: format!("org-{tag}"),
                slug: Some(format!("org-{tag}")),
                description: None,
                metadata: None,
            },
            user.id,
        )
        .await
        .expect("org");
    let team = db
        .teams()
        .create(
            CreateTeam {
                name: "team".into(),
                description: None,
                metadata: None,
            },
            org.id,
            user.id,
        )
        .await
        .expect("team");
    let key = db
        .api_keys()
        .create(
            CreateApiKey {
                user_id: user.id,
                key_name: "k".into(),
                permissions: vec!["chat_completions".into()],
                rate_limit_rpm: None,
                rate_limit_tpm: None,
                expires_at: None,
                allowed_models: None,
                budget_limit: None,
                budget_period: None,
            },
            format!("hash-{tag}"),
        )
        .await
        .expect("key");
    let gov = db.governance();
    gov.assign_key(key.id, Some(team.id), None)
        .await
        .expect("assign");
    gov.update_limits(
        EntityKind::Team,
        team.id,
        LimitsUpdate {
            max_budget: Some(Some(5.0)),
            rpm_limit: Some(Some(10)),
            models: Some(vec!["gpt-4o".into()]),
            model_rpm_limit: Some([("gpt-4o".to_string(), 3)].into()),
            blocked: Some(false),
            budget_duration: Some(Some("30d".into())),
            budget_reset_at: Some(Some(chrono::Utc::now())),
            alias: Some("renamed".into()),
            metadata: Some(json!({"a": 1})),
            ..Default::default()
        },
    )
    .await
    .expect("update team");
    gov.update_limits(
        EntityKind::User,
        user.id,
        LimitsUpdate {
            tpm_limit: Some(Some(100)),
            user_role: Some("internal_user".into()),
            ..Default::default()
        },
    )
    .await
    .expect("update user");
    gov.add_spend(Some(key.id), None, 0.5).await.expect("spend");

    let t = gov
        .get_limits(EntityKind::Team, team.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(t.max_budget, Some(5.0));
    assert_eq!(t.rpm_limit, Some(10));
    assert_eq!(t.models, vec!["gpt-4o".to_string()]);
    assert_eq!(t.model_rpm_limit.get("gpt-4o"), Some(&3));
    assert_eq!(t.organization_id, Some(org.id));
    assert!((t.spend - 0.5).abs() < 1e-9);
    let k = gov
        .get_limits(EntityKind::Key, key.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(k.team_id, Some(team.id));
    assert!((k.spend - 0.5).abs() < 1e-9);
    for kind in [EntityKind::Organization, EntityKind::User] {
        let id = if kind == EntityKind::User {
            user.id
        } else {
            org.id
        };
        let l = gov.get_limits(kind, id).await.unwrap().unwrap();
        assert!((l.spend - 0.5).abs() < 1e-9, "{kind:?}");
    }
    assert!(!gov.spend_by(EntityKind::Team, 10).await.unwrap().is_empty());
    gov.total_spend().await.expect("total spend");
}
