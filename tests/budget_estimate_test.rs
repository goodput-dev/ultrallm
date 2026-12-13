#![cfg(feature = "server")]
//! Regression test for premature budget refusals.
//!
//! v0.1.0 estimated every request at a flat $10/M input and $30/M output tokens before
//! the budget check, many times the real price of a small model. A key whose daily budget
//! was ten requests' worth of `gpt-4o-mini` was refused with `BUDGET_EXCEEDED` after five
//! requests, with only a tenth of the budget spent. From v0.2.0 the estimate comes from
//! the model cost map and the request's own `max_tokens`; this test pins that: the key
//! gets close to its whole budget, and is then refused with 402.

use reqwest::Client;
use serde_json::{json, Value};
use ultrallm::proxy::config::{LiteLLMParams, ModelConfig, PoolConfig, ProxyConfig};
use ultrallm::proxy::server::ProxyServer;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

async fn start(api_base: &str) -> (String, String) {
    let master_key = random_secret("sk-master");
    let mut config = ProxyConfig::default_dev();
    config.model_list = vec![ModelConfig {
        model_name: "gpt-4o-mini".into(),
        litellm_params: LiteLLMParams {
            model: "openai/gpt-4o-mini".into(),
            api_key: Some(random_secret("sk-upstream")),
            api_base: Some(api_base.into()),
            ..Default::default()
        },
        model_info: None,
        rpm: None,
        tpm: None,
        tags: None,
    }];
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
    let server = ProxyServer::new(config).await.expect("server init");
    let app = server.create_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}"), master_key)
}

async fn post(client: &Client, url: String, key: &str, body: Value) -> (u16, Value) {
    let resp = client
        .post(url)
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    (status, resp.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn key_budget_is_not_refused_early_by_the_cost_estimate() {
    let upstream = MockServer::start().await;
    // 12 prompt + 5 completion tokens of gpt-4o-mini: $0.0000048 at $0.15/$0.60 per M.
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl-1", "object": "chat.completion", "created": 1,
            "model": "gpt-4o-mini",
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "Hello"},
                         "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 5, "total_tokens": 17}
        })))
        .mount(&upstream)
        .await;

    let (base, master) = start(&upstream.uri()).await;
    let client = Client::new();

    let (s, user) = post(
        &client,
        format!("{base}/admin/users"),
        &master,
        json!({"email": "search@example.com", "username": "search",
               "password": random_secret("Pw1!")}),
    )
    .await;
    assert!(s < 300, "create user: {s} {user}");
    let user_id = user["data"]["id"].as_str().expect("user id").to_string();

    let (s, key) = post(
        &client,
        format!("{base}/admin/api-keys"),
        &master,
        json!({"user_id": user_id, "key_name": "search-team",
               "permissions": ["chat_completions"]}),
    )
    .await;
    assert!(s < 300, "create key: {s} {key}");
    let key_id = key["data"]["id"].as_str().expect("key id").to_string();
    let api_key = key["data"]["key"].as_str().expect("key").to_string();

    // Ten requests' worth.
    let (s, budget) = post(
        &client,
        format!("{base}/admin/budgets"),
        &master,
        json!({"limit_type": "api_key", "entity_id": key_id,
               "limit_amount": 0.000048, "period": "daily"}),
    )
    .await;
    assert!(s < 300, "create budget: {s} {budget}");

    let mut ok = 0;
    let mut refused = None;
    for i in 0..15 {
        let (s, body) = post(
            &client,
            format!("{base}/v1/chat/completions"),
            &api_key,
            // A different prompt each time, so no request is a cache hit.
            json!({"model": "gpt-4o-mini", "max_tokens": 5,
                   "messages": [{"role": "user", "content": format!("Hi {i}")}]}),
        )
        .await;
        match s {
            200 => ok += 1,
            402 => {
                refused = Some((i, body));
                break;
            }
            other => panic!("request {i}: unexpected {other}: {body}"),
        }
    }

    // Budget spent / estimate: each request costs 4.8e-6 and is estimated at about that,
    // so at least 9 of the 10 fit. v0.1.0 stopped at 5.
    assert!(
        ok >= 9,
        "only {ok} requests admitted before the budget refused"
    );
    let (_, body) = refused.expect("the budget was never enforced");
    assert_eq!(body["error"]["code"], "BUDGET_EXCEEDED", "{body}");
}
