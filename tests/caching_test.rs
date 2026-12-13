#![cfg(feature = "server")]
//! End-to-end tests of response caching: the real server in-process, in front of a mock
//! OpenAI-compatible upstream (chat + embeddings) and, for S3, a mock S3 endpoint.
//!
//! Redis, Redis Stack and Qdrant variants run when `ULTRALLM_TEST_REDIS_URL`,
//! `ULTRALLM_TEST_REDIS_STACK_URL` and `ULTRALLM_TEST_QDRANT_URL` are set (CI sets them).

use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, post},
    Json, Router,
};
use reqwest::Client;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ultrallm::proxy::config::{PoolConfig, ProxyConfig};
use ultrallm::proxy::server::ProxyServer;

fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

// ---------------------------------------------------------------------------------------
// Mock OpenAI-compatible upstream
// ---------------------------------------------------------------------------------------

#[derive(Default)]
struct Upstream {
    chat_calls: AtomicUsize,
    embed_calls: AtomicUsize,
}

/// A deterministic embedding: prompts about France's capital point one way, prompts
/// about the weather another, everything else a third.
fn embed(text: &str) -> Vec<f32> {
    let t = text.to_lowercase();
    if t.contains("france") {
        if t.contains("capital") {
            vec![1.0, 0.02, 0.0]
        } else {
            vec![0.7, 0.7, 0.0]
        }
    } else if t.contains("weather") {
        vec![0.0, 1.0, 0.0]
    } else {
        vec![0.0, 0.0, 1.0]
    }
}

async fn mock_chat(State(up): State<Arc<Upstream>>, Json(body): Json<Value>) -> Response {
    let n = up.chat_calls.fetch_add(1, Ordering::SeqCst) + 1;
    let last = body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .and_then(|m| m["content"].as_str())
        .unwrap_or_default()
        .to_string();
    let content = format!("answer #{n} to: {last}");
    if body["stream"].as_bool() == Some(true) {
        let id = format!("chatcmpl-mock{n}");
        let mut out = String::new();
        let mut push = |v: Value| out.push_str(&format!("data: {v}\n\n"));
        push(
            json!({"id": id, "object": "chat.completion.chunk", "created": 1, "model": "gpt-4o-mini",
            "choices": [{"index": 0, "delta": {"role": "assistant", "content": "answer "}, "finish_reason": null}]}),
        );
        push(
            json!({"id": id, "object": "chat.completion.chunk", "created": 1, "model": "gpt-4o-mini",
            "choices": [{"index": 0, "delta": {"content": content.trim_start_matches("answer ")}, "finish_reason": null}]}),
        );
        push(
            json!({"id": id, "object": "chat.completion.chunk", "created": 1, "model": "gpt-4o-mini",
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
        );
        push(
            json!({"id": id, "object": "chat.completion.chunk", "created": 1, "model": "gpt-4o-mini",
            "choices": [], "usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7}}),
        );
        out.push_str("data: [DONE]\n\n");
        return ([("content-type", "text/event-stream")], out).into_response();
    }
    Json(json!({
        "id": format!("chatcmpl-mock{n}"),
        "object": "chat.completion",
        "created": 1,
        "model": "gpt-4o-mini",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 3, "completion_tokens": 4, "total_tokens": 7}
    }))
    .into_response()
}

async fn mock_embeddings(State(up): State<Arc<Upstream>>, Json(body): Json<Value>) -> Response {
    up.embed_calls.fetch_add(1, Ordering::SeqCst);
    let inputs: Vec<String> = match &body["input"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect(),
        _ => vec![],
    };
    let data: Vec<Value> = inputs
        .iter()
        .enumerate()
        .map(|(i, t)| json!({"object": "embedding", "index": i, "embedding": embed(t)}))
        .collect();
    Json(
        json!({"object": "list", "data": data, "model": "text-embedding-3-small",
        "usage": {"prompt_tokens": 1, "total_tokens": 1}}),
    )
    .into_response()
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

async fn start_upstream() -> (String, Arc<Upstream>) {
    let up = Arc::new(Upstream::default());
    let app = Router::new()
        .route("/v1/chat/completions", post(mock_chat))
        .route("/v1/embeddings", post(mock_embeddings))
        .with_state(up.clone());
    (serve(app).await, up)
}

// ---------------------------------------------------------------------------------------
// Gateway
// ---------------------------------------------------------------------------------------

struct Gateway {
    base: String,
    master_key: String,
    client: Client,
    server: ProxyServer,
}

fn model_list(upstream: &str) -> String {
    let key = random_secret("sk-upstream");
    format!(
        "model_list:\n  - model_name: chat\n    litellm_params:\n      model: openai/gpt-4o-mini\n      api_base: {upstream}/v1\n      api_key: {key}\n  - model_name: embed\n    litellm_params:\n      model: openai/text-embedding-3-small\n      api_base: {upstream}/v1\n      api_key: {key}\n"
    )
}

fn gateway_config(yaml: &str) -> ProxyConfig {
    let mut config = ProxyConfig::from_yaml(yaml).expect("config parses");
    if let Some(db) = config.ultrallm_database.as_mut() {
        db.url = "sqlite::memory:".to_string();
        db.pool = Some(PoolConfig {
            max_connections: Some(1),
            min_connections: Some(1),
            connect_timeout: Some(30),
            idle_timeout: None,
        });
    }
    config
}

async fn try_start(yaml: &str) -> anyhow::Result<Gateway> {
    let master_key = random_secret("sk-master");
    let mut config = gateway_config(yaml);
    if let Some(auth) = config.ultrallm_auth.as_mut() {
        auth.master_key = Some(master_key.clone());
    }
    let server = ProxyServer::new(config).await?;
    let base = serve(server.create_router()).await;
    Ok(Gateway {
        base,
        master_key,
        client: Client::new(),
        server,
    })
}

async fn start(yaml: &str) -> Gateway {
    match try_start(yaml).await {
        Ok(g) => g,
        Err(e) => panic!("gateway failed to start: {e:#}"),
    }
}

struct Reply {
    status: reqwest::StatusCode,
    cache_key: Option<String>,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text)
            .unwrap_or_else(|_| panic!("not JSON ({}): {}", self.status, self.text))
    }
    fn content(&self) -> String {
        self.json()["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }
}

impl Gateway {
    async fn chat_as(&self, bearer: &str, body: Value) -> Reply {
        let resp = self
            .client
            .post(format!("{}/v1/chat/completions", self.base))
            .bearer_auth(bearer)
            .json(&body)
            .send()
            .await
            .expect("request");
        let status = resp.status();
        let cache_key = resp
            .headers()
            .get("x-litellm-cache-key")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        let text = resp.text().await.unwrap();
        Reply {
            status,
            cache_key,
            text,
        }
    }

    async fn chat(&self, body: Value) -> Reply {
        self.chat_as(&self.master_key.clone(), body).await
    }

    /// Create a user with an API key allowed to call chat completions.
    async fn user_key(&self, name: &str) -> String {
        let auth = self.server.auth_service().clone();
        let user = auth
            .register(
                format!("{name}@example.com"),
                name.to_string(),
                uuid::Uuid::new_v4().simple().to_string(),
                false,
            )
            .await
            .expect("register");
        let (key, _) = auth
            .create_api_key(
                user.id,
                format!("{name}-key"),
                vec!["chat_completions".to_string()],
                None,
                None,
                None,
                None,
            )
            .await
            .expect("key");
        key
    }
}

fn ask(text: &str) -> Value {
    json!({"model": "chat", "messages": [{"role": "user", "content": text}]})
}

fn with(mut body: Value, key: &str, value: Value) -> Value {
    body[key] = value;
    body
}

// ---------------------------------------------------------------------------------------
// Exact cache
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn litellm_local_cache_hits_and_returns_cache_key() {
    let (upstream, up) = start_upstream().await;
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    type: local\n    ttl: 600\n",
        model_list(&upstream)
    ))
    .await;

    let first = gw.chat(ask("hello")).await;
    assert_eq!(first.status, 200, "{}", first.text);
    let second = gw.chat(ask("hello")).await;
    assert_eq!(second.status, 200, "{}", second.text);
    assert_eq!(
        up.chat_calls.load(Ordering::SeqCst),
        1,
        "second call is a hit"
    );
    assert_eq!(first.content(), "answer #1 to: hello");
    assert_eq!(second.json(), first.json());
    let key = first
        .cache_key
        .clone()
        .expect("x-litellm-cache-key on a miss");
    assert_eq!(second.cache_key.as_deref(), Some(key.as_str()));

    // A different prompt misses.
    gw.chat(ask("goodbye")).await;
    assert_eq!(up.chat_calls.load(Ordering::SeqCst), 2);

    // /cache/delete removes the entry named by the header.
    let resp = gw
        .client
        .post(format!("{}/cache/delete", gw.base))
        .bearer_auth(&gw.master_key)
        .json(&json!({"keys": [key]}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["deleted_count"], 1, "{body}");
    gw.chat(ask("hello")).await;
    assert_eq!(
        up.chat_calls.load(Ordering::SeqCst),
        3,
        "deleted entry misses"
    );

    let ping: Value = gw
        .client
        .get(format!("{}/cache/ping", gw.base))
        .bearer_auth(&gw.master_key)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ping["status"], "healthy", "{ping}");
    assert_eq!(ping["cache_type"], "local");
}

#[tokio::test]
async fn key_covers_tools_tool_choice_and_parameters() {
    let (upstream, up) = start_upstream().await;
    let gw = start(&format!(
        "{}caching:\n  cache_type: memory\n",
        model_list(&upstream)
    ))
    .await;

    let tools = json!([{"type": "function", "function": {"name": "get_weather", "parameters": {"type": "object"}}}]);
    let base = ask("weather in Paris?");
    let variants = [
        base.clone(),
        with(base.clone(), "tools", tools.clone()),
        with(
            with(base.clone(), "tools", tools.clone()),
            "tool_choice",
            json!("required"),
        ),
        with(base.clone(), "temperature", json!(0.2)),
        with(base.clone(), "max_tokens", json!(5)),
    ];
    for (i, body) in variants.iter().enumerate() {
        let r = gw.chat(body.clone()).await;
        assert_eq!(r.status, 200, "{}", r.text);
        assert_eq!(
            up.chat_calls.load(Ordering::SeqCst),
            i + 1,
            "variant {i} must not be served another variant's answer"
        );
    }
    // Each variant repeated is a hit.
    for body in &variants {
        gw.chat(body.clone()).await;
    }
    assert_eq!(up.chat_calls.load(Ordering::SeqCst), variants.len());
}

#[tokio::test]
async fn entries_are_partitioned_by_caller() {
    let (upstream, up) = start_upstream().await;
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n",
        model_list(&upstream)
    ))
    .await;
    let alice = gw.user_key("alice").await;
    let bob = gw.user_key("bob").await;

    let a1 = gw.chat_as(&alice, ask("secret plan")).await;
    assert_eq!(a1.status, 200, "{}", a1.text);
    let b1 = gw.chat_as(&bob, ask("secret plan")).await;
    assert_eq!(b1.status, 200, "{}", b1.text);
    assert_eq!(
        up.chat_calls.load(Ordering::SeqCst),
        2,
        "bob must not get alice's cached answer"
    );
    assert_ne!(a1.cache_key, b1.cache_key);

    let a2 = gw.chat_as(&alice, ask("secret plan")).await;
    assert_eq!(
        up.chat_calls.load(Ordering::SeqCst),
        2,
        "alice hits her own entry"
    );
    assert_eq!(a2.content(), a1.content());
}

#[tokio::test]
async fn per_request_cache_controls() {
    let (upstream, up) = start_upstream().await;
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    type: local\n",
        model_list(&upstream)
    ))
    .await;
    let calls = || up.chat_calls.load(Ordering::SeqCst);

    gw.chat(ask("q1")).await; // stored
    assert_eq!(calls(), 1);

    // no-cache: skip the lookup (the fresh answer replaces the entry).
    let r = gw
        .chat(with(ask("q1"), "cache", json!({"no-cache": true})))
        .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(calls(), 2);
    assert_eq!(gw.chat(ask("q1")).await.content(), "answer #2 to: q1");
    assert_eq!(calls(), 2);

    // no-store: the answer is not kept.
    gw.chat(with(ask("q2"), "cache", json!({"no-store": true})))
        .await;
    gw.chat(ask("q2")).await;
    assert_eq!(calls(), 4);

    // namespace: separate entries.
    gw.chat(with(ask("q2"), "cache", json!({"namespace": "other-app"})))
        .await;
    assert_eq!(calls(), 5);
    gw.chat(with(ask("q2"), "cache", json!({"namespace": "other-app"})))
        .await;
    assert_eq!(calls(), 5);

    // ttl: an entry stored with ttl 1 is gone after 2 s.
    gw.chat(with(ask("q3"), "cache", json!({"ttl": 1}))).await;
    assert_eq!(calls(), 6);
    tokio::time::sleep(Duration::from_millis(2100)).await;
    gw.chat(ask("q3")).await;
    assert_eq!(calls(), 7);

    // s-maxage: only accept entries at most N seconds old.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    gw.chat(with(ask("q3"), "cache", json!({"s-maxage": 0})))
        .await;
    assert_eq!(calls(), 8, "the q3 entry is older than 0 s");
    gw.chat(with(ask("q3"), "cache", json!({"s-maxage": 600})))
        .await;
    assert_eq!(calls(), 8);

    // Headers still work.
    let resp = gw
        .client
        .post(format!("{}/v1/chat/completions", gw.base))
        .bearer_auth(&gw.master_key)
        .header("cache-control", "no-cache")
        .json(&ask("q3"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(calls(), 9);
}

#[tokio::test]
async fn default_off_mode_needs_opt_in() {
    let (upstream, up) = start_upstream().await;
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    mode: default_off\n",
        model_list(&upstream)
    ))
    .await;
    gw.chat(ask("x")).await;
    gw.chat(ask("x")).await;
    assert_eq!(
        up.chat_calls.load(Ordering::SeqCst),
        2,
        "no caching without opt-in"
    );
    let opt_in = with(ask("x"), "cache", json!({"use-cache": true}));
    gw.chat(opt_in.clone()).await;
    gw.chat(opt_in).await;
    assert_eq!(up.chat_calls.load(Ordering::SeqCst), 3);
}

// ---------------------------------------------------------------------------------------
// Streaming
// ---------------------------------------------------------------------------------------

fn sse_content(text: &str) -> (String, Vec<Value>) {
    let mut content = String::new();
    let mut chunks = Vec::new();
    for line in text.lines() {
        let Some(data) = line
            .strip_prefix("data: ")
            .or_else(|| line.strip_prefix("data:"))
        else {
            continue;
        };
        if data.trim() == "[DONE]" {
            continue;
        }
        let v: Value = serde_json::from_str(data.trim()).expect("chunk JSON");
        if let Some(c) = v["choices"][0]["delta"]["content"].as_str() {
            content.push_str(c);
        }
        chunks.push(v);
    }
    (content, chunks)
}

#[tokio::test]
async fn streaming_requests_are_served_from_and_stored_in_the_cache() {
    let (upstream, up) = start_upstream().await;
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n",
        model_list(&upstream)
    ))
    .await;
    let calls = || up.chat_calls.load(Ordering::SeqCst);

    // A non-streaming answer is replayed to a streaming request.
    let plain = gw.chat(ask("tell me a story")).await;
    assert_eq!(calls(), 1);
    let streamed = gw
        .chat(with(
            with(ask("tell me a story"), "stream", json!(true)),
            "stream_options",
            json!({"include_usage": true}),
        ))
        .await;
    assert_eq!(streamed.status, 200, "{}", streamed.text);
    assert_eq!(calls(), 1, "streaming request served from the cache");
    assert!(streamed.text.contains("[DONE]"));
    let (content, chunks) = sse_content(&streamed.text);
    assert_eq!(content, plain.content());
    assert!(chunks
        .iter()
        .all(|c| c["object"] == "chat.completion.chunk"));
    // `include_usage`: the last chunk carries the usage and no choices, as from OpenAI.
    let last = chunks.last().unwrap();
    assert_eq!(last["choices"], json!([]));
    assert!(last["usage"]["total_tokens"].is_number(), "{last}");
    assert_eq!(
        chunks[chunks.len() - 2]["choices"][0]["finish_reason"],
        "stop"
    );
    assert_eq!(streamed.cache_key, plain.cache_key);

    // A streamed answer is stored and served to a later non-streaming request.
    let first = gw.chat(with(ask("a poem"), "stream", json!(true))).await;
    assert_eq!(first.status, 200, "{}", first.text);
    assert_eq!(calls(), 2);
    let (streamed_content, _) = sse_content(&first.text);
    assert_eq!(streamed_content, "answer #2 to: a poem");

    // The stream is stored right after it ends.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let later = gw.chat(ask("a poem")).await;
    assert_eq!(calls(), 2, "streamed answer was cached");
    assert_eq!(later.content(), "answer #2 to: a poem");
    assert_eq!(later.json()["usage"]["total_tokens"], 7);
}

// ---------------------------------------------------------------------------------------
// Semantic cache
// ---------------------------------------------------------------------------------------

async fn check_semantic(gw: &Gateway, up: &Upstream) {
    let calls = || up.chat_calls.load(Ordering::SeqCst);
    let first = gw.chat(ask("What is the capital of France?")).await;
    assert_eq!(first.status, 200, "{}", first.text);
    assert_eq!(calls(), 1);
    assert_eq!(
        up.embed_calls.load(Ordering::SeqCst),
        1,
        "embedded via the router"
    );

    // A similar prompt is answered from the cache.
    let similar = gw.chat(ask("Tell me France's capital city")).await;
    assert_eq!(similar.status, 200, "{}", similar.text);
    assert_eq!(calls(), 1, "similar prompt hits");
    assert_eq!(similar.content(), first.content());

    // A dissimilar prompt misses.
    gw.chat(ask("What's the weather like?")).await;
    assert_eq!(calls(), 2);
    // Something about France that is not similar enough misses.
    gw.chat(ask("Describe France")).await;
    assert_eq!(calls(), 3);

    // Same prompt but different parameters or model scope: miss.
    gw.chat(with(
        ask("What is the capital of France?"),
        "temperature",
        json!(1.5),
    ))
    .await;
    assert_eq!(calls(), 4);
    // An extra message changes the conversation structure: miss.
    gw.chat(json!({"model": "chat", "messages": [
        {"role": "system", "content": "Be brief."},
        {"role": "user", "content": "What is the capital of France?"}
    ]}))
    .await;
    assert_eq!(calls(), 5);
}

#[tokio::test]
async fn in_memory_semantic_cache_through_the_router() {
    let (upstream, up) = start_upstream().await;
    let gw = start(&format!(
        "{}caching:\n  cache_type: memory\n  semantic_caching: true\n  embedding_model: embed\n  similarity_threshold: 0.95\n",
        model_list(&upstream)
    ))
    .await;
    check_semantic(&gw, &up).await;
}

#[tokio::test]
async fn redis_semantic_cache_through_the_router() {
    let Ok(url) = std::env::var("ULTRALLM_TEST_REDIS_STACK_URL") else {
        eprintln!("ULTRALLM_TEST_REDIS_STACK_URL not set; skipping");
        return;
    };
    let (upstream, up) = start_upstream().await;
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    type: redis-semantic\n    url: {url}\n    namespace: t{suffix}\n    redis_semantic_cache_index_name: idx_{suffix}\n    redis_semantic_cache_embedding_model: embed\n    similarity_threshold: 0.95\n",
        model_list(&upstream)
    ))
    .await;
    check_semantic(&gw, &up).await;
}

#[tokio::test]
async fn qdrant_semantic_cache_through_the_router() {
    let Ok(url) = std::env::var("ULTRALLM_TEST_QDRANT_URL") else {
        eprintln!("ULTRALLM_TEST_QDRANT_URL not set; skipping");
        return;
    };
    let (upstream, up) = start_upstream().await;
    let collection = format!("ultrallm_e2e_{}", uuid::Uuid::new_v4().simple());
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    type: qdrant-semantic\n    qdrant_api_base: {url}\n    qdrant_collection_name: {collection}\n    qdrant_semantic_cache_embedding_model: embed\n    similarity_threshold: 0.95\n",
        model_list(&upstream)
    ))
    .await;
    check_semantic(&gw, &up).await;
}

#[tokio::test]
async fn redis_exact_cache() {
    let Ok(url) = std::env::var("ULTRALLM_TEST_REDIS_URL").or_else(|_| std::env::var("REDIS_URL"))
    else {
        eprintln!("ULTRALLM_TEST_REDIS_URL / REDIS_URL not set; skipping");
        return;
    };
    let (upstream, up) = start_upstream().await;
    let ns = format!("t{}", uuid::Uuid::new_v4().simple());
    let gw = start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    type: redis\n    url: {url}\n    namespace: {ns}\n    ttl: 60\n",
        model_list(&upstream)
    ))
    .await;
    let first = gw.chat(ask("redis?")).await;
    assert_eq!(first.status, 200, "{}", first.text);
    gw.chat(ask("redis?")).await;
    assert_eq!(up.chat_calls.load(Ordering::SeqCst), 1);
    assert!(first.cache_key.unwrap().starts_with(&format!("{ns}:")));
}

// ---------------------------------------------------------------------------------------
// S3 (mock endpoint)
// ---------------------------------------------------------------------------------------

#[derive(Default)]
struct MockS3 {
    objects: Mutex<HashMap<String, Vec<u8>>>,
    puts: AtomicUsize,
    /// Respond 403 to everything (bad credentials).
    deny: bool,
}

async fn mock_s3(
    State(s3): State<Arc<MockS3>>,
    method: axum::http::Method,
    Path(path): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if s3.deny {
        return (
            StatusCode::FORBIDDEN,
            "<Error><Code>AccessDenied</Code></Error>",
        )
            .into_response();
    }
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let date = headers
        .get("x-amz-date")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let content_sha = headers
        .get("x-amz-content-sha256")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let expected_prefix = format!(
        "AWS4-HMAC-SHA256 Credential=AKIDMOCK/{}/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature=",
        date.get(0..8).unwrap_or("?")
    );
    if !auth.starts_with(&expected_prefix) || content_sha != hex::encode(Sha256::digest(&body)) {
        return (
            StatusCode::BAD_REQUEST,
            format!("bad signature headers: {auth}"),
        )
            .into_response();
    }
    let mut objects = s3.objects.lock().unwrap();
    match method.as_str() {
        "PUT" => {
            s3.puts.fetch_add(1, Ordering::SeqCst);
            objects.insert(path, body.to_vec());
            StatusCode::OK.into_response()
        }
        "GET" => match objects.get(&path) {
            Some(b) => b.clone().into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        "HEAD" => {
            if objects.contains_key(&path) {
                StatusCode::OK.into_response()
            } else {
                StatusCode::NOT_FOUND.into_response()
            }
        }
        "DELETE" => {
            objects.remove(&path);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

async fn start_mock_s3(deny: bool) -> (String, Arc<MockS3>) {
    let s3 = Arc::new(MockS3 {
        deny,
        ..Default::default()
    });
    let app = Router::new()
        .route("/{*path}", any(mock_s3))
        .with_state(s3.clone());
    (serve(app).await, s3)
}

fn s3_params(endpoint: &str) -> String {
    format!(
        "litellm_settings:\n  cache: true\n  cache_params:\n    type: s3\n    s3_bucket_name: llm-cache\n    s3_region_name: us-east-1\n    s3_endpoint_url: {endpoint}\n    s3_aws_access_key_id: AKIDMOCK\n    s3_aws_secret_access_key: {}\n    s3_path: responses\n",
        random_secret("s3")
    )
}

#[tokio::test]
async fn s3_cache_against_mock_endpoint() {
    let (upstream, up) = start_upstream().await;
    let (endpoint, s3) = start_mock_s3(false).await;
    let gw = start(&format!(
        "{}{}",
        model_list(&upstream),
        s3_params(&endpoint)
    ))
    .await;

    let first = gw.chat(ask("s3 please")).await;
    assert_eq!(first.status, 200, "{}", first.text);
    let second = gw.chat(ask("s3 please")).await;
    assert_eq!(
        up.chat_calls.load(Ordering::SeqCst),
        1,
        "second call hits S3"
    );
    assert_eq!(second.content(), first.content());
    assert_eq!(s3.puts.load(Ordering::SeqCst), 1);
    let objects = s3.objects.lock().unwrap();
    assert_eq!(objects.len(), 1);
    let name = objects.keys().next().unwrap();
    assert!(
        name.starts_with("llm-cache/responses/") && name.ends_with(".json"),
        "path-style object {name}"
    );
}

#[tokio::test]
async fn s3_cache_rejected_credentials_stop_startup() {
    let (upstream, _) = start_upstream().await;
    let (endpoint, _) = start_mock_s3(true).await;
    let err = try_start(&format!(
        "{}{}",
        model_list(&upstream),
        s3_params(&endpoint)
    ))
    .await
    .err()
    .expect("startup must fail");
    assert!(err.to_string().contains("403"), "{err:#}");
}

// ---------------------------------------------------------------------------------------
// Configuration errors are loud
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn semantic_cache_with_unknown_embedding_model_stops_startup() {
    let (upstream, _) = start_upstream().await;
    let err = try_start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    type: qdrant-semantic\n    qdrant_api_base: http://127.0.0.1:9\n    qdrant_collection_name: c\n    qdrant_semantic_cache_embedding_model: text-embedding-ada-002\n    similarity_threshold: 0.8\n",
        model_list(&upstream)
    ))
    .await
    .err()
    .expect("startup must fail");
    assert!(
        err.to_string().contains("not a model_name in model_list"),
        "{err:#}"
    );
}

#[tokio::test]
async fn unreachable_redis_stops_startup() {
    let (upstream, _) = start_upstream().await;
    let err = try_start(&format!(
        "{}litellm_settings:\n  cache: true\n  cache_params:\n    type: redis\n    host: 127.0.0.1\n    port: 9\n",
        model_list(&upstream)
    ))
    .await
    .err()
    .expect("startup must fail");
    assert!(err.to_string().contains("cache"), "{err:#}");
}
