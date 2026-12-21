#![cfg(feature = "server")]
//! `litellm_settings.turn_off_message_logging` must keep prompt and response
//! text out of the stored request logs on every LLM endpoint, not only the
//! non-streaming chat pipeline. Metadata (model, tokens, latency, status) is
//! still stored.
//!
//! A fresh streamed chat does not write a request log row yet (#59); the
//! streaming handler writes one when it answers from the response cache, so
//! the streamed request is sent twice with the cache on.

mod common;

use std::time::Duration;

use chrono::Utc;
use common::*;
use serde_json::{json, Value};
use ultrallm::proxy::config::LiteLLMSettings;
use ultrallm::proxy::database::RequestLog;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Text that appears in every prompt and every upstream answer.
const PROMPT_MARK: &str = "prompt-marker-7f3c";
const ANSWER_MARK: &str = "answer-marker-91be";

async fn upstream() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_partial_json(json!({"stream": true})))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(openai_sse("gpt-4o-mini", &[ANSWER_MARK, " done"])),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    // Text completions reach OpenAI as a chat request.
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(openai_chat_response("gpt-4o-mini", ANSWER_MARK)),
        )
        .with_priority(2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "cmpl-test", "object": "text_completion", "created": 1_700_000_000,
            "model": "gpt-3.5-turbo-instruct",
            "choices": [{"text": ANSWER_MARK, "index": 0, "logprobs": null, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 4, "completion_tokens": 2, "total_tokens": 6}
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [{"object": "embedding", "embedding": [0.1, 0.2], "index": 0}],
            "model": "text-embedding-3-small",
            "usage": {"prompt_tokens": 3, "total_tokens": 3}
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/rerank"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [{"relevance_score": 0.9, "index": 0, "document": ANSWER_MARK}],
            "model": "rerank-2.5", "usage": {"total_tokens": 8}
        })))
        .mount(&server)
        .await;
    server
}

async fn start_proxy(upstream: &MockServer, message_logging_off: bool) -> Proxy {
    let key = random_secret("sk-upstream");
    let base = format!("{}/v1", upstream.uri());
    Proxy::start_with(
        vec![
            deployment(
                "chat",
                json!({"model": "openai/gpt-4o-mini", "api_key": key, "api_base": base}),
            ),
            deployment(
                "instruct",
                json!({"model": "openai/gpt-3.5-turbo-instruct", "api_key": key, "api_base": base}),
            ),
            deployment(
                "embed",
                json!({"model": "openai/text-embedding-3-small", "api_key": key, "api_base": base}),
            ),
            deployment(
                "rerank",
                json!({"model": "voyage/rerank-2.5", "api_key": key, "api_base": base}),
            ),
        ],
        move |config| {
            // The streaming handler logs cache hits, so keep the dev cache.
            config.caching = ultrallm::proxy::config::ProxyConfig::default_dev().caching;
            let yaml = format!("turn_off_message_logging: {message_logging_off}\n");
            config.litellm_settings =
                Some(serde_saphyr::from_str::<LiteLLMSettings>(&yaml).expect("litellm_settings"));
        },
    )
    .await
}

/// Send `body` to `endpoint` (twice for streamed chat, so the second answer
/// comes from the cache), then wait for its request log row.
async fn logged(proxy: &Proxy, endpoint: &str, body: Value) -> RequestLog {
    let since = Utc::now() - chrono::Duration::seconds(5);
    let sends = if body["stream"] == json!(true) { 2 } else { 1 };
    for _ in 0..sends {
        let resp = proxy.post(endpoint, &body).await;
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        assert_eq!(status, 200, "{endpoint}: {text}");
        // Let the cache write of the finished stream land.
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    for _ in 0..100 {
        let logs = proxy
            .database
            .request_logs()
            .find_by_date_range(since, Utc::now() + chrono::Duration::seconds(5), 0, 100)
            .await
            .expect("read request logs");
        if let Some(log) = logs.into_iter().find(|l| l.endpoint == endpoint) {
            return log;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no request log stored for {endpoint}");
}

fn stored_text(log: &RequestLog) -> String {
    format!(
        "{} {}",
        log.request_body.as_deref().unwrap_or(""),
        log.response_body.as_deref().unwrap_or("")
    )
}

fn requests() -> Vec<(&'static str, Value)> {
    vec![
        (
            "/v1/chat/completions",
            json!({"model": "chat", "stream": true,
                   "messages": [{"role": "user", "content": PROMPT_MARK}]}),
        ),
        (
            "/v1/completions",
            json!({"model": "instruct", "prompt": PROMPT_MARK, "max_tokens": 5}),
        ),
        (
            "/v1/embeddings",
            json!({"model": "embed", "input": [PROMPT_MARK]}),
        ),
        (
            "/v1/rerank",
            json!({"model": "rerank", "query": PROMPT_MARK,
                   "documents": [ANSWER_MARK, "other"]}),
        ),
    ]
}

#[tokio::test]
async fn message_logging_off_keeps_text_out_of_every_endpoint_log() {
    let upstream = upstream().await;
    let proxy = start_proxy(&upstream, true).await;

    let mut leaks = Vec::new();
    for (endpoint, body) in requests() {
        let log = logged(&proxy, endpoint, body).await;
        let stored = stored_text(&log);
        if stored.contains(PROMPT_MARK) || stored.contains(ANSWER_MARK) {
            leaks.push(format!("{endpoint}: {stored}"));
        }
        // Metadata is still recorded.
        assert_eq!(log.status_code, 200, "{endpoint}");
        assert!(!log.model.is_empty(), "{endpoint}");
    }
    assert!(
        leaks.is_empty(),
        "message text stored with turn_off_message_logging on:\n{}",
        leaks.join("\n")
    );
}

#[tokio::test]
async fn message_logging_on_still_stores_the_prompt() {
    let upstream = upstream().await;
    let proxy = start_proxy(&upstream, false).await;

    for (endpoint, body) in requests() {
        let log = logged(&proxy, endpoint, body).await;
        assert!(
            stored_text(&log).contains(PROMPT_MARK),
            "{endpoint} should store the prompt when message logging is on"
        );
    }
}
