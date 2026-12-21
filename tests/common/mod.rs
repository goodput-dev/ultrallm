//! Shared harness for provider wire-format tests: starts the real proxy
//! in-process with a given `model_list`, pointed at wiremock upstreams.
#![allow(dead_code)]

use serde_json::{json, Value};
use std::collections::HashMap;
use ultrallm::proxy::config::{LiteLLMParams, ModelConfig, PoolConfig, ProxyConfig, RetryPolicy};
use ultrallm::proxy::server::ProxyServer;

/// Random per-run secret so no credential is hard-coded in the test.
pub fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// A deployment: `model_name` -> `litellm_params` given as JSON (the way a
/// LiteLLM config.yaml would write it).
pub fn deployment(model_name: &str, litellm_params: Value) -> ModelConfig {
    let params: LiteLLMParams =
        serde_json::from_value(litellm_params).expect("valid litellm_params");
    ModelConfig {
        model_name: model_name.to_string(),
        litellm_params: params,
        model_info: None,
        rpm: None,
        tpm: None,
        tags: None,
    }
}

pub struct Proxy {
    pub base: String,
    pub master_key: String,
    pub client: reqwest::Client,
}

impl Proxy {
    /// Start the proxy with `model_list`, one attempt per request (no
    /// retries, so error tests see the first upstream answer).
    pub async fn start(model_list: Vec<ModelConfig>) -> Self {
        Self::start_with(model_list, |_| {}).await
    }

    /// [`Self::start`], then `configure` adjusts the config before the server starts.
    pub async fn start_with(
        model_list: Vec<ModelConfig>,
        configure: impl FnOnce(&mut ProxyConfig),
    ) -> Self {
        let master_key = random_secret("sk-proxy-master");
        let mut config = ProxyConfig::default_dev();
        config.model_list = model_list;
        // Provider tests send the same prompt more than once and must reach the upstream
        // every time; the dev config's in-memory cache would answer repeats.
        config.caching = None;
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
        if let Some(router) = config.router_settings.as_mut() {
            router.retry_policy = Some(RetryPolicy {
                max_retries: Some(1),
                backoff_factor: Some(1.0),
                max_backoff: Some(0),
                ..Default::default()
            });
        }
        configure(&mut config);
        let server = ProxyServer::new(config).await.expect("server init");
        let app = server.create_router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self {
            base: format!("http://{addr}"),
            master_key,
            client: reqwest::Client::new(),
        }
    }

    pub async fn post(&self, path: &str, body: &Value) -> reqwest::Response {
        self.client
            .post(format!("{}{}", self.base, path))
            .bearer_auth(&self.master_key)
            .json(body)
            .send()
            .await
            .expect("proxy reachable")
    }

    /// POST and return (status, JSON body).
    pub async fn post_json(&self, path: &str, body: &Value) -> (u16, Value) {
        let resp = self.post(path, body).await;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        let json = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
        (status, json)
    }
}

/// A minimal OpenAI chat completion response for `model`.
pub fn openai_chat_response(model: &str, text: &str) -> Value {
    json!({
        "id": "chatcmpl-test",
        "object": "chat.completion",
        "created": 1_700_000_000,
        "model": model,
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": text},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7}
    })
}

/// SSE body of OpenAI chat chunks: one per text piece, then a usage chunk and `[DONE]`.
pub fn openai_sse(model: &str, pieces: &[&str]) -> String {
    let mut out = String::new();
    for (i, p) in pieces.iter().enumerate() {
        let delta = if i == 0 {
            json!({"role": "assistant", "content": p})
        } else {
            json!({"content": p})
        };
        let chunk = json!({
            "id": "chatcmpl-s", "object": "chat.completion.chunk", "created": 1_700_000_000,
            "model": model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": null}]
        });
        out.push_str(&format!("data: {chunk}\n\n"));
    }
    let last = json!({
        "id": "chatcmpl-s", "object": "chat.completion.chunk", "created": 1_700_000_000,
        "model": model,
        "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5}
    });
    out.push_str(&format!("data: {last}\n\ndata: [DONE]\n\n"));
    out
}

/// The JSON bodies wiremock received, in order.
pub async fn received_bodies(server: &wiremock::MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap_or(Value::Null))
        .collect()
}

/// Concatenate the `delta.content` of OpenAI SSE chunks in `body`.
pub fn sse_text(body: &str) -> String {
    let mut text = String::new();
    for line in body.lines() {
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        if data.trim() == "[DONE]" {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(data) {
            if let Some(c) = v
                .pointer("/choices/0/delta/content")
                .and_then(Value::as_str)
            {
                text.push_str(c);
            }
        }
    }
    text
}

pub fn map(pairs: &[(&str, Value)]) -> HashMap<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// A simllm server (the synthetic upstream) for end-to-end tests, killed on drop.
pub struct Simllm {
    child: std::process::Child,
    pub base: String,
    _storage: tempfile::TempDir,
}

impl Drop for Simllm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Simllm {
    /// Start simllm from `SIMLLM_BIN` with `tests/fixtures/simllm/simllm.yaml`, or
    /// `None` (the caller skips) when `SIMLLM_BIN` is not set.
    pub async fn start() -> Option<Self> {
        let Ok(bin) = std::env::var("SIMLLM_BIN") else {
            eprintln!("SIMLLM_BIN is not set; skipping this simllm test");
            return None;
        };
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let storage = tempfile::tempdir().unwrap();
        let config = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/simllm/simllm.yaml"
        );
        let child = std::process::Command::new(bin)
            .args(["serve", "--config", config, "--listen"])
            .arg(format!("127.0.0.1:{port}"))
            .arg("--storage")
            .arg(storage.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .expect("start simllm");
        let sim = Self {
            child,
            base: format!("http://127.0.0.1:{port}"),
            _storage: storage,
        };
        let client = reqwest::Client::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if let Ok(r) = client.get(format!("{}/v1/models", sim.base)).send().await {
                if r.status().is_success() {
                    break;
                }
            }
            assert!(std::time::Instant::now() < deadline, "simllm did not start");
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        Some(sim)
    }

    /// An OpenAI-compatible deployment of `model_name` that asks simllm for
    /// `upstream_model` (simllm echoes it back as the response `model`).
    pub fn deployment(&self, model_name: &str, upstream_model: &str) -> ModelConfig {
        deployment(
            model_name,
            json!({
                "model": format!("openai/{upstream_model}"),
                "api_base": format!("{}/v1", self.base),
                "api_key": random_secret("sk-sim"),
            }),
        )
    }
}
