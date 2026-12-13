#![cfg(feature = "server")]
//! Provider conformance against a real simllm server (a synthetic upstream that
//! speaks each provider's wire format). The proxy is configured the way a
//! LiteLLM config.yaml would configure it, pointed at simllm, and every
//! adapter is exercised end to end: chat, streaming, embeddings, rerank,
//! images, speech and upstream errors.
//!
//! Needs a simllm binary: set `SIMLLM_BIN` (CI installs a tagged release). The
//! test is skipped, and says so, when it is not set.

mod common;

use common::*;
use serde_json::{json, Value};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Simllm {
    child: Child,
    base: String,
    _storage: tempfile::TempDir,
}

impl Drop for Simllm {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn start_simllm() -> Option<Simllm> {
    let Ok(bin) = std::env::var("SIMLLM_BIN") else {
        eprintln!("SIMLLM_BIN is not set; skipping the simllm conformance test");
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
    let child = Command::new(bin)
        .args(["serve", "--config", config, "--listen"])
        .arg(format!("127.0.0.1:{port}"))
        .arg("--storage")
        .arg(storage.path())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start simllm");
    let sim = Simllm {
        child,
        base: format!("http://127.0.0.1:{port}"),
        _storage: storage,
    };
    let client = reqwest::Client::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(r) = client.get(format!("{}/v1/models", sim.base)).send().await {
            if r.status().is_success() {
                break;
            }
        }
        assert!(Instant::now() < deadline, "simllm did not start");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Some(sim)
}

fn chat(model: &str, prompt: &str, stream: bool) -> Value {
    json!({"model": model, "stream": stream, "max_tokens": 32, "messages": [
        {"role": "system", "content": "Be brief."},
        {"role": "user", "content": prompt}
    ]})
}

/// Non-streaming and streaming chat through `model`; returns the first error.
async fn check_chat(proxy: &Proxy, model: &str) -> Result<(), String> {
    let (status, body) = proxy
        .post_json(
            "/v1/chat/completions",
            &chat(model, &format!("hello {model}"), false),
        )
        .await;
    if status != 200 {
        return Err(format!("{model}: chat returned {status}: {body}"));
    }
    let content = body["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("");
    if content.is_empty() {
        return Err(format!("{model}: empty chat content: {body}"));
    }
    if body["usage"]["completion_tokens"].as_u64().unwrap_or(0) == 0 {
        return Err(format!("{model}: no completion usage: {body}"));
    }
    let resp = proxy
        .post(
            "/v1/chat/completions",
            &chat(model, &format!("stream {model}"), true),
        )
        .await;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(format!("{model}: stream returned {status}: {text}"));
    }
    if sse_text(&text).is_empty() || !text.contains("[DONE]") {
        return Err(format!(
            "{model}: stream had no content or no [DONE]: {text}"
        ));
    }
    Ok(())
}

#[tokio::test]
async fn providers_against_simllm() {
    let Some(sim) = start_simllm().await else {
        return;
    };
    let s = &sim.base;
    let key = random_secret("sk-sim");
    let aws = json!({"aws_access_key_id": "AKIDEXAMPLE", "aws_secret_access_key": random_secret("aws"),
                     "aws_region_name": "us-east-1", "aws_bedrock_runtime_endpoint": s});
    let with = |base: Value, extra: Value| {
        let mut b = base;
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let proxy = Proxy::start(vec![
        deployment("openai", json!({"model": "openai/gpt-4o-mini", "api_key": key, "api_base": format!("{s}/v1")})),
        deployment("compat", json!({"model": "hosted_vllm/gpt-4o-mini", "api_base": format!("{s}/v1")})),
        deployment("azure", json!({"model": "azure/gpt-4o", "api_key": key, "api_base": s, "api_version": "2024-10-21"})),
        deployment("anthropic", json!({"model": "anthropic/claude-sonnet-4-5", "api_key": key, "api_base": s})),
        deployment("bedrock", with(json!({"model": "bedrock/amazon.nova-lite-v1:0"}), aws.clone())),
        deployment("bedrock-claude", with(json!({"model": "bedrock/anthropic.claude-3-5-sonnet-20241022-v2:0"}), aws.clone())),
        deployment("vertex-claude", json!({"model": "vertex_ai/claude-sonnet-4-5", "api_key": key, "api_base": s,
                                           "vertex_project": "p", "vertex_location": "us-central1"})),
        deployment("gemini", json!({"model": "gemini/gemini-2.5-flash", "api_key": key, "api_base": s})),
        deployment("vertex-gemini", json!({"model": "vertex_ai/gemini-2.5-flash", "api_key": key, "api_base": s,
                                           "vertex_project": "p", "vertex_location": "us-central1"})),
        deployment("cohere", json!({"model": "cohere_chat/command-r-plus", "api_key": key, "api_base": s})),
        deployment("ollama", json!({"model": "ollama_chat/llama3.2", "api_base": s})),
        deployment("openai-embed", json!({"model": "openai/text-embedding-3-small", "api_key": key, "api_base": format!("{s}/v1")})),
        deployment("azure-embed", json!({"model": "azure/text-embedding-3-small", "api_key": key, "api_base": s, "api_version": "2024-10-21"})),
        deployment("cohere-embed", json!({"model": "cohere/embed-english-v3.0", "api_key": key, "api_base": s})),
        deployment("gemini-embed", json!({"model": "gemini/text-embedding-004", "api_key": key, "api_base": s})),
        deployment("ollama-embed", json!({"model": "ollama/llama3.2", "api_base": s})),
        deployment("titan-embed", with(json!({"model": "bedrock/amazon.titan-embed-text-v2:0"}), aws.clone())),
        deployment("cohere-rerank", json!({"model": "cohere/rerank-v3.5", "api_key": key, "api_base": s})),
        deployment("dalle", json!({"model": "openai/dall-e-3", "api_key": key, "api_base": format!("{s}/v1")})),
        deployment("tts", json!({"model": "openai/tts-1", "api_key": key, "api_base": format!("{s}/v1")})),
        deployment("limited", json!({"model": "openai/always-429", "api_key": key, "api_base": format!("{s}/v1")})),
    ])
    .await;

    let mut failures = Vec::new();

    // Chat, plain and streaming, through every chat adapter.
    for model in [
        "openai",
        "compat",
        "azure",
        "anthropic",
        "bedrock",
        "bedrock-claude",
        "vertex-claude",
        "gemini",
        "vertex-gemini",
        "cohere",
        "ollama",
    ] {
        if let Err(e) = check_chat(&proxy, model).await {
            failures.push(e);
        }
    }

    // Embeddings.
    for model in [
        "openai-embed",
        "azure-embed",
        "cohere-embed",
        "gemini-embed",
        "ollama-embed",
        "titan-embed",
    ] {
        let (status, body) = proxy
            .post_json(
                "/v1/embeddings",
                &json!({"model": model, "input": ["one", "two"]}),
            )
            .await;
        let n = body["data"].as_array().map(Vec::len).unwrap_or(0);
        let dims = body["data"][0]["embedding"]
            .as_array()
            .map(Vec::len)
            .unwrap_or(0);
        if status != 200 || n != 2 || dims == 0 {
            failures.push(format!("{model}: embeddings returned {status}: {body}"));
        }
    }

    // Rerank.
    let (status, body) = proxy
        .post_json(
            "/v1/rerank",
            &json!({"model": "cohere-rerank", "query": "q", "documents": ["a", "b", "c"], "top_n": 2}),
        )
        .await;
    if status != 200 || body["results"].as_array().map(Vec::len) != Some(2) {
        failures.push(format!("cohere-rerank: rerank returned {status}: {body}"));
    }

    // Images and speech.
    let (status, body) = proxy
        .post_json(
            "/v1/images/generations",
            &json!({"model": "dalle", "prompt": "a cat", "n": 1, "size": "256x256"}),
        )
        .await;
    if status != 200 || body["data"].as_array().map(Vec::len) != Some(1) {
        failures.push(format!("dalle: images returned {status}: {body}"));
    }
    let resp = proxy
        .post(
            "/v1/audio/speech",
            &json!({"model": "tts", "input": "hello", "voice": "alloy"}),
        )
        .await;
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.unwrap_or_default();
    if status != 200 || bytes.is_empty() {
        failures.push(format!(
            "tts: speech returned {status} with {} bytes",
            bytes.len()
        ));
    }

    // An upstream 429 reaches the client as a 429.
    let (status, body) = proxy
        .post_json("/v1/chat/completions", &chat("limited", "hi", false))
        .await;
    if status != 429 {
        failures.push(format!("limited: expected 429, got {status}: {body}"));
    }

    assert!(
        failures.is_empty(),
        "simllm conformance failures:\n{}",
        failures.join("\n")
    );
}
