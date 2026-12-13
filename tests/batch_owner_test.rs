#![cfg(feature = "server")]
//! Batch lines run as the API key that submitted the batch, and only at the batch's
//! endpoint.
//!
//! The batch processor calls the gateway with the master key. Before this fix it did so
//! for every line, at whatever `url` the line named: a key allowed to create batches
//! could run requests outside its model allow-list, budget and rate limits, or call
//! admin routes such as `/key/generate`. Now a line whose `url` isn't the batch endpoint
//! fails, and each line is authenticated as the batch's owner.

use axum::{routing::post, Json, Router};
use reqwest::{multipart, Client};
use serde_json::{json, Value};
use ultrallm::proxy::batch::BatchProcessor;
use ultrallm::proxy::config::{LiteLLMParams, ModelConfig, PoolConfig, ProxyConfig, ServerConfig};
use ultrallm::proxy::server::ProxyServer;

fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

async fn start_upstream() -> String {
    let app = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            Json(json!({
                "id": "chatcmpl-mock", "object": "chat.completion", "created": 0,
                "model": body["model"],
                "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"},
                             "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 6, "completion_tokens": 4, "total_tokens": 10}
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}/v1")
}

async fn start_gateway() -> (String, String) {
    let upstream = start_upstream().await;
    // The processor calls back into the gateway at the configured host and port, so bind
    // first and put the real port in the config.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut config = ProxyConfig::default_dev();
    config.ultrallm_server = Some(ServerConfig {
        host: "127.0.0.1".into(),
        port: addr.port(),
        ..config.server()
    });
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
    let processor = BatchProcessor::new(
        server.database().clone(),
        std::sync::Arc::new(server.config().clone()),
    );
    tokio::spawn(async move { processor.run().await });
    let app = server.create_router();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), master)
}

fn line(custom_id: &str, url: &str, model: &str) -> String {
    json!({"custom_id": custom_id, "method": "POST", "url": url,
           "body": {"model": model, "messages": [{"role": "user", "content": "Hi"}]}})
    .to_string()
}

#[tokio::test]
async fn batch_lines_run_as_the_submitting_key_and_only_at_the_batch_endpoint() {
    let (base, master) = start_gateway().await;
    let client = Client::new();

    // A key that may use gpt-4o only.
    let key: Value = client
        .post(format!("{base}/key/generate"))
        .bearer_auth(&master)
        .json(&json!({"models": ["gpt-4o"], "key_alias": "batch-owner"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let key = key["key"].as_str().expect("generated key").to_string();

    let jsonl = [
        line("allowed", "/v1/chat/completions", "gpt-4o"),
        line("not-in-allow-list", "/v1/chat/completions", "gpt-4o-mini"),
        line("admin-route", "/key/generate", "gpt-4o"),
    ]
    .join("\n");
    let form = multipart::Form::new().text("purpose", "batch").part(
        "file",
        multipart::Part::bytes(jsonl.into_bytes()).file_name("lines.jsonl"),
    );
    let file: Value = client
        .post(format!("{base}/v1/files"))
        .bearer_auth(&key)
        .multipart(form)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let file_id = file["id"]
        .as_str()
        .unwrap_or_else(|| panic!("upload: {file}"));

    let batch: Value = client
        .post(format!("{base}/v1/batches"))
        .bearer_auth(&key)
        .json(
            &json!({"input_file_id": file_id, "endpoint": "/v1/chat/completions",
                      "completion_window": "24h"}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let batch_id = batch["id"]
        .as_str()
        .unwrap_or_else(|| panic!("create: {batch}"));

    let mut done = Value::Null;
    for _ in 0..120 {
        done = client
            .get(format!("{base}/v1/batches/{batch_id}"))
            .bearer_auth(&key)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if done["status"] == "completed" || done["status"] == "failed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert_eq!(done["status"], "completed", "{done}");
    assert_eq!(done["request_counts"]["completed"], 1, "{done}");
    assert_eq!(done["request_counts"]["failed"], 2, "{done}");

    // The admin-route line created no key: only the one generated above exists.
    let keys: Value = client
        .get(format!("{base}/key/list"))
        .bearer_auth(&master)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let count = keys["keys"].as_array().map(Vec::len).unwrap_or_default();
    assert_eq!(count, 1, "{keys}");
}

#[tokio::test]
async fn batch_owner_headers_mean_nothing_without_the_master_key() {
    let (base, master) = start_gateway().await;
    let client = Client::new();
    let owner: Value = client
        .post(format!("{base}/key/generate"))
        .bearer_auth(&master)
        .json(&json!({"models": ["gpt-4o"]}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let owner_key = owner["key"].as_str().unwrap().to_string();

    // The master key naming a key id acts as that key: gpt-4o-mini is refused.
    let owner_id = owner["token_id"].as_str().expect("token_id").to_string();
    let r = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(&master)
        .header("x-ultrallm-batch-api-key-id", owner_id)
        .json(&json!({"model": "gpt-4o-mini", "messages": [{"role": "user", "content": "Hi"}]}))
        .send()
        .await
        .unwrap();
    assert!(
        r.status().is_client_error(),
        "acting as the owner: {}",
        r.status()
    );

    // A malformed owner header with the master key fails closed.
    let r = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(&master)
        .header("x-ultrallm-batch-api-key-id", "not-a-uuid")
        .json(&json!({"model": "gpt-4o", "messages": [{"role": "user", "content": "Hi"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // A non-master caller can't use the header to act as anyone else: it is ignored, and
    // the caller's own allow-list still applies (gpt-4o is allowed, gpt-4o-mini isn't).
    let r = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(&owner_key)
        .header(
            "x-ultrallm-batch-api-key-id",
            uuid::Uuid::new_v4().to_string(),
        )
        .json(&json!({"model": "gpt-4o", "messages": [{"role": "user", "content": "Hi"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}
