#![cfg(feature = "server")]
//! End-to-end checks for the model cost map:
//! - a chat completion through a mock upstream is priced at the map's rate for the
//!   DEPLOYMENT model (`litellm_params.model`), not the user-facing `model_name`;
//! - `lowest_cost` routing picks the cheaper deployment of a group;
//! - `GET /model/info` and `GET /model_group/info` return map data and never secrets.

use reqwest::Client;
use serde_json::{json, Value};
use ultrallm::proxy::config::{
    LiteLLMParams, ModelConfig, PoolConfig, ProxyConfig, RouterSettings,
};
use ultrallm::proxy::cost::model_map;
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

fn deployment(name: &str, model: &str, api_base: &str, api_key: &str) -> ModelConfig {
    ModelConfig {
        model_name: name.into(),
        litellm_params: LiteLLMParams {
            model: model.into(),
            api_key: Some(api_key.into()),
            api_base: Some(api_base.into()),
            ..Default::default()
        },
        model_info: None,
        rpm: None,
        tpm: None,
        tags: None,
    }
}

fn completion(usage: Value) -> Value {
    json!({
        "id": "chatcmpl-1", "object": "chat.completion", "created": 1, "model": "x",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": "hi"},
                     "finish_reason": "stop"}],
        "usage": usage
    })
}

async fn start(models: Vec<ModelConfig>, strategy: Option<&str>) -> (String, String) {
    let master_key = random_secret("sk-master");
    let mut config = ProxyConfig::default_dev();
    config.model_list = models;
    if let Some(s) = strategy {
        config.router_settings = Some(RouterSettings {
            routing_strategy: Some(s.to_string()),
            ..Default::default()
        });
    }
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

async fn logged_costs(client: &Client, base: &str, key: &str) -> Vec<f64> {
    for _ in 0..50 {
        let body: Value = client
            .get(format!("{base}/admin/logs"))
            .bearer_auth(key)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap_or(Value::Null);
        let mut costs = Vec::new();
        collect_costs(&body, &mut costs);
        if !costs.is_empty() {
            return costs;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Vec::new()
}

fn collect_costs(v: &Value, out: &mut Vec<f64>) {
    match v {
        Value::Object(m) => {
            if let (Some(c), Some(_)) = (m.get("cost").and_then(Value::as_f64), m.get("model")) {
                out.push(c);
            }
            m.values().for_each(|x| collect_costs(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| collect_costs(x, out)),
        _ => {}
    }
}

#[tokio::test]
async fn chat_completion_priced_by_deployment_model() {
    let upstream = MockServer::start().await;
    let usage = json!({"prompt_tokens": 1000, "completion_tokens": 200,
        "total_tokens": 1200, "prompt_tokens_details": {"cached_tokens": 400}});
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(completion(usage.clone())))
        .mount(&upstream)
        .await;

    // The user-facing name is a model the map prices differently from the deployment.
    let (base, key) = start(
        vec![deployment(
            "gpt-4o-mini",
            "openai/gpt-4o",
            &format!("{}/v1", upstream.uri()),
            &random_secret("sk-upstream"),
        )],
        None,
    )
    .await;
    let client = Client::new();
    let resp = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(&key)
        .json(&json!({"model": "gpt-4o-mini",
            "messages": [{"role": "user", "content": "hello"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "{}", resp.text().await.unwrap());

    let e = model_map::model_info("gpt-4o").unwrap();
    let expected = 600.0 * e.input_cost_per_token.unwrap()
        + 400.0 * e.cache_read_input_token_cost.unwrap()
        + 200.0 * e.output_cost_per_token.unwrap();
    let costs = logged_costs(&client, &base, &key).await;
    assert!(
        costs.iter().any(|c| (c - expected).abs() < 1e-12),
        "expected logged cost {expected}, got {costs:?}"
    );
}

#[tokio::test]
async fn lowest_cost_routes_to_cheaper_deployment() {
    let dear = MockServer::start().await;
    let cheap = MockServer::start().await;
    for (srv, n) in [(&dear, 0), (&cheap, 3)] {
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(completion(
                json!({"prompt_tokens": 5, "completion_tokens": 1, "total_tokens": 6}),
            )))
            .expect(n)
            .mount(srv)
            .await;
    }
    let (base, key) = start(
        vec![
            deployment(
                "chat",
                "openai/gpt-4o",
                &format!("{}/v1", dear.uri()),
                &random_secret("sk-a"),
            ),
            deployment(
                "chat",
                "openai/gpt-4o-mini",
                &format!("{}/v1", cheap.uri()),
                &random_secret("sk-b"),
            ),
        ],
        Some("lowest_cost"),
    )
    .await;
    let client = Client::new();
    for i in 0..3 {
        // Distinct prompts so the response cache does not answer repeats.
        let resp = client
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth(&key)
            .json(&json!({"model": "chat", "messages": [{"role": "user", "content": format!("hi {i}")}]}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
    }
    dear.verify().await;
    cheap.verify().await;
}

#[tokio::test]
async fn model_info_endpoints() {
    let upstream_key = random_secret("sk-upstream");
    let (base, key) = start(
        vec![
            deployment(
                "chat",
                "openai/gpt-4o",
                "https://api.example.com/v1",
                &upstream_key,
            ),
            deployment(
                "chat",
                "openai/gpt-4o-mini",
                "https://api.example.com/v1",
                &upstream_key,
            ),
        ],
        None,
    )
    .await;
    let client = Client::new();

    // Credentials are required.
    let resp = client
        .get(format!("{base}/model/info"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);

    for p in ["/model/info", "/v1/model/info"] {
        let resp = client
            .get(format!("{base}{p}"))
            .bearer_auth(&key)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
        let text = resp.text().await.unwrap();
        assert!(!text.contains(&upstream_key), "api_key leaked from {p}");
        let body: Value = serde_json::from_str(&text).unwrap();
        let data = body["data"].as_array().unwrap();
        assert_eq!(data.len(), 2);
        let first = &data[0];
        assert_eq!(first["model_name"], "chat");
        assert_eq!(first["litellm_params"]["model"], "openai/gpt-4o");
        assert!(first["litellm_params"].get("api_key").is_none());
        let e = model_map::model_info("gpt-4o").unwrap();
        assert_eq!(
            first["model_info"]["input_cost_per_token"],
            json!(e.input_cost_per_token)
        );
        assert_eq!(
            first["model_info"]["max_input_tokens"],
            json!(e.max_input_tokens)
        );
        assert_eq!(first["model_info"]["litellm_provider"], "openai");
        assert_eq!(first["model_info"]["mode"], "chat");
        assert!(first["model_info"]["id"].is_string());
    }

    let body: Value = client
        .get(format!("{base}/model_group/info"))
        .bearer_auth(&key)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let groups = body["data"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["model_group"], "chat");
    assert_eq!(groups[0]["providers"], json!(["openai"]));
    assert_eq!(groups[0]["mode"], "chat");

    // /pricing/model now reads the map.
    let body: Value = client
        .get(format!("{base}/pricing/model?model=openai/gpt-4o"))
        .bearer_auth(&key)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        body["data"]["input_cost_per_token"],
        json!(
            model_map::model_info("gpt-4o")
                .unwrap()
                .input_cost_per_token
        )
    );
    let resp = client
        .get(format!("{base}/pricing/model?model=acme/nothing"))
        .bearer_auth(&key)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn model_info_returns_custom_fields_and_tags_without_secrets() {
    let upstream_key = random_secret("sk-upstream");
    let custom_secret = random_secret("custom-secret");
    // Parsed from the same shape a config file has, so custom keys go through serde.
    let d: ModelConfig = serde_json::from_value(json!({
        "model_name": "chat-eu",
        "litellm_params": {
            "model": "openai/gpt-4o",
            "api_key": upstream_key,
            "api_base": "https://api.example.com/v1",
        },
        "model_info": {
            "region": "eu-west-1",
            "data_residency": "eu",
            "residency_signing_secret": custom_secret,
            "provider_meta": {"sovereign": true, "access_token": custom_secret},
        },
        "tags": ["eu", "prod"],
    }))
    .unwrap();
    let (base, key) = start(vec![d], None).await;
    let resp = Client::new()
        .get(format!("{base}/model/info"))
        .bearer_auth(&key)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let text = resp.text().await.unwrap();
    assert!(!text.contains(&upstream_key), "api_key leaked");
    assert!(
        !text.contains(&custom_secret),
        "custom model_info secret leaked"
    );
    let body: Value = serde_json::from_str(&text).unwrap();
    let entry = &body["data"][0];
    assert_eq!(entry["model_info"]["region"], "eu-west-1");
    assert_eq!(entry["model_info"]["data_residency"], "eu");
    assert_eq!(entry["model_info"]["provider_meta"]["sovereign"], true);
    assert!(entry["model_info"]
        .get("residency_signing_secret")
        .is_none());
    assert_eq!(entry["litellm_params"]["tags"], json!(["eu", "prod"]));
}
