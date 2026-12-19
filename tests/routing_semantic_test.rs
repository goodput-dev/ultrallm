#![cfg(feature = "server")]
//! Semantic auto-routing through the real HTTP path, against simllm: a `model_list`
//! entry `model: auto_router/...` (LiteLLM's shape) with ultrallm's ordered `models`
//! pools and `when` conditions, embeddings from a configured embedding deployment,
//! the default model under the threshold, and the `x-ultrallm-route*` headers.
//!
//! simllm's embeddings are bags of hashed words, so texts that share words are similar.

mod common;

use common::*;
use serde_json::{json, Value};
use ultrallm::proxy::config::ModelConfig;

fn auto_router(alias: &str, coding_pool: &[&str]) -> ModelConfig {
    deployment(
        alias,
        json!({
            "model": "auto_router/support",
            "auto_router_default_model": "small",
            "auto_router_embedding_model": "embedder",
            "auto_router_config": {
                "score_threshold": 0.5,
                "routes": [
                    {"name": "coding", "description": "programming help",
                     "utterances": ["write a python function to parse json",
                                    "fix this bug in my rust code"],
                     "models": coding_pool},
                    {"name": "creative",
                     "utterances": ["write a poem about the sea",
                                    "tell me a bedtime story about dragons"],
                     "models": ["writer"]},
                    {"name": "vip", "when": {"field": "metadata.tier", "eq": "vip"},
                     "models": ["writer"]}
                ]
            }
        }),
    )
}

fn ask(model: &str, text: &str) -> Value {
    json!({"model": model, "max_tokens": 8, "messages": [
        {"role": "system", "content": "Be brief."},
        {"role": "user", "content": text}
    ]})
}

struct Answer {
    status: u16,
    route: Option<String>,
    method: Option<String>,
    score: Option<f32>,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
    fn model(&self) -> String {
        self.json()["model"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }
}

async fn send(proxy: &Proxy, path: &str, body: &Value) -> Answer {
    let resp = proxy.post(path, body).await;
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let route = header("x-ultrallm-route");
    let method = header("x-ultrallm-route-method");
    let score = header("x-ultrallm-route-score").and_then(|s| s.parse().ok());
    let status = resp.status().as_u16();
    Answer {
        status,
        route,
        method,
        score,
        body: resp.text().await.unwrap_or_default(),
    }
}

#[tokio::test]
async fn auto_router_matches_routes_by_embedding_similarity() {
    let Some(sim) = Simllm::start().await else {
        return;
    };
    let proxy = Proxy::start_with(
        vec![
            sim.deployment("embedder", "text-embedding-3-small"),
            sim.deployment("coder-large", "coder-large-model"),
            sim.deployment("coder-small", "coder-small-model"),
            sim.deployment("writer", "writer-model"),
            sim.deployment("small", "small-model"),
            // simllm answers model `always-429` with HTTP 429.
            sim.deployment("broken", "always-429"),
            auto_router("auto", &["coder-large", "coder-small"]),
            auto_router("auto-failover", &["broken", "coder-small"]),
        ],
        |config| {
            config
                .router_settings
                .get_or_insert_with(Default::default)
                .num_retries = Some(0);
        },
    )
    .await;

    // Close to a coding utterance: the coding route's first model.
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &ask("auto", "write a python function to parse yaml"),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.route.as_deref(), Some("coding"));
    assert_eq!(a.method.as_deref(), Some("semantic"));
    assert!(a.score.unwrap() >= 0.5, "score {:?}", a.score);
    assert_eq!(a.model(), "coder-large-model");

    let a = send(
        &proxy,
        "/v1/chat/completions",
        &ask("auto", "please write a short poem about the sea"),
    )
    .await;
    assert_eq!(a.route.as_deref(), Some("creative"));
    assert_eq!(a.model(), "writer-model");

    // Nothing similar enough: the default model, with the best score seen.
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &ask("auto", "what time is it in tokyo right now"),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.route.as_deref(), Some("default"));
    assert_eq!(a.method.as_deref(), Some("default"));
    assert!(a.score.unwrap() < 0.5, "score {:?}", a.score);
    assert_eq!(a.model(), "small-model");

    // A `when` condition wins without matching text.
    let mut vip = ask("auto", "write a python function to parse json");
    vip["metadata"] = json!({"tier": "vip"});
    let a = send(&proxy, "/v1/chat/completions", &vip).await;
    assert_eq!(a.route.as_deref(), Some("vip"));
    assert_eq!(a.method.as_deref(), Some("condition"));
    assert_eq!(a.score, None);
    assert_eq!(a.model(), "writer-model");

    // The route's pool is its fallback order: the first model fails with 429, so the
    // second serves.
    let a = send(
        &proxy,
        "/v1/chat/completions",
        &ask("auto-failover", "fix this bug in my rust code"),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.route.as_deref(), Some("coding"));
    assert_eq!(a.model(), "coder-small-model");

    // Streaming carries the same headers and model.
    let mut stream = ask("auto", "write a python function to parse yaml");
    stream["stream"] = json!(true);
    let a = send(&proxy, "/v1/chat/completions", &stream).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.route.as_deref(), Some("coding"));
    assert!(
        a.body.contains("\"model\":\"coder-large-model\""),
        "{}",
        a.body
    );

    // Anthropic Messages, plain and streamed.
    let messages = json!({"model": "auto", "max_tokens": 8, "messages": [
        {"role": "user", "content": [{"type": "text", "text": "tell me a bedtime story about dragons"}]}
    ]});
    let a = send(&proxy, "/v1/messages", &messages).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.route.as_deref(), Some("creative"));
    let mut streamed = messages.clone();
    streamed["stream"] = json!(true);
    let a = send(&proxy, "/v1/messages", &streamed).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.route.as_deref(), Some("creative"));

    // A plain model name is not auto-routed.
    let a = send(&proxy, "/v1/chat/completions", &ask("writer", "hello")).await;
    assert_eq!(a.status, 200, "{}", a.body);
    assert_eq!(a.route, None);

    // The alias is listed like a model.
    let resp = proxy
        .client
        .get(format!("{}/v1/models", proxy.base))
        .bearer_auth(&proxy.master_key)
        .send()
        .await
        .unwrap();
    let models: Value = resp.json().await.unwrap();
    assert!(
        models["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "auto"),
        "{models}"
    );
}

/// `examples/auto_router_config.yaml` parses, and its auto-router builds and only sends
/// to models it lists.
#[test]
fn the_example_config_builds() {
    std::env::set_var(
        "ULTRALLM_MASTER_KEY",
        random_secret("sk-example-master-key"),
    );
    let yaml = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/auto_router_config.yaml"
    ))
    .unwrap();
    let config = ultrallm::proxy::config::ProxyConfig::from_yaml(&yaml).expect("valid config");
    let routers = ultrallm::proxy::router::AutoRouters::from_model_list(&config.model_list, |_| {
        std::sync::Arc::new(ultrallm::proxy::cache::semantic::SimpleEmbeddingProvider::new(8))
    })
    .expect("auto-router builds");
    let auto = routers.get("auto").expect("the `auto` alias");
    let names: Vec<&str> = config
        .model_list
        .iter()
        .map(|m| m.model_name.as_str())
        .collect();
    for model in auto.target_models() {
        assert!(
            names.contains(&model.as_str()),
            "{model} is not in model_list"
        );
    }
    let router = config.router_settings.as_ref().unwrap();
    assert_eq!(router.enable_tag_filtering, Some(true));
    assert!(router.session_affinity.as_ref().unwrap().route_on_user_only);
}
