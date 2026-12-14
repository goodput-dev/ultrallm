#![cfg(feature = "server")]
//! OpenAI-compatible providers through the real proxy, against wiremock:
//! each LiteLLM `model_list` deployment reaches its `api_base` with its own
//! key and the deployment's model (prefix stripped once), OpenAI parameters
//! pass through, upstream error statuses are preserved, and the deployment
//! `timeout` applies.

mod common;

use common::*;
use serde_json::{json, Value};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// (model_name, litellm_params.model, extra litellm_params, path prefix, expected upstream model)
fn cases() -> Vec<(
    &'static str,
    &'static str,
    Value,
    &'static str,
    &'static str,
)> {
    vec![
        (
            "oa",
            "openai/gpt-4o-2024-08-06",
            json!({}),
            "/openai/v1",
            "gpt-4o-2024-08-06",
        ),
        (
            "oa-bare",
            "gpt-4.1-mini",
            json!({}),
            "/openai2/v1",
            "gpt-4.1-mini",
        ),
        (
            "groq",
            "groq/llama-3.1-8b-instant",
            json!({}),
            "/groq/openai/v1",
            "llama-3.1-8b-instant",
        ),
        (
            "mistral",
            "mistral/mistral-small-latest",
            json!({}),
            "/mistral/v1",
            "mistral-small-latest",
        ),
        (
            "deepseek",
            "deepseek/deepseek-chat",
            json!({}),
            "/deepseek",
            "deepseek-chat",
        ),
        (
            "xai",
            "xai/grok-3-mini",
            json!({}),
            "/xai/v1",
            "grok-3-mini",
        ),
        (
            "fireworks",
            "fireworks_ai/accounts/fireworks/models/llama-v3p1-8b-instruct",
            json!({}),
            "/fireworks/inference/v1",
            "accounts/fireworks/models/llama-v3p1-8b-instruct",
        ),
        (
            "openrouter",
            "openrouter/anthropic/claude-3.5-sonnet",
            json!({}),
            "/openrouter/api/v1",
            "anthropic/claude-3.5-sonnet",
        ),
        (
            "together",
            "together_ai/meta-llama/Llama-3.3-70B-Instruct-Turbo",
            json!({}),
            "/together/v1",
            "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        ),
        (
            "hosted-vllm",
            "hosted_vllm/Qwen/Qwen2.5-7B-Instruct",
            json!({}),
            "/vllm/v1",
            "Qwen/Qwen2.5-7B-Instruct",
        ),
        (
            "vllm",
            "vllm/facebook/opt-125m",
            json!({}),
            "/vllm2/v1",
            "facebook/opt-125m",
        ),
        (
            "custom",
            "meta-llama/Llama-3.1-8B-Instruct",
            json!({"custom_llm_provider": "openai"}),
            "/custom/v1",
            "meta-llama/Llama-3.1-8B-Instruct",
        ),
        (
            "openai-any",
            "openai/my-org/my-finetune",
            json!({}),
            "/any/v1",
            "my-org/my-finetune",
        ),
    ]
}

#[tokio::test]
async fn each_deployment_reaches_its_api_base_with_its_model_and_key() {
    let upstream = MockServer::start().await;
    let mut model_list = Vec::new();
    for (name, model, extra, prefix, expected) in cases() {
        let key = random_secret(&format!("key-{name}"));
        let mut params = json!({
            "model": model,
            "api_key": key,
            "api_base": format!("{}{}", upstream.uri(), prefix),
        });
        for (k, v) in extra.as_object().unwrap() {
            params[k] = v.clone();
        }
        model_list.push(deployment(name, params));
        Mock::given(method("POST"))
            .and(path(format!("{prefix}/chat/completions")))
            .and(header("authorization", format!("Bearer {key}").as_str()))
            .and(body_partial_json(
                json!({"model": expected, "stream": false}),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(openai_chat_response(expected, "hi")),
            )
            .expect(1)
            .named(name)
            .mount(&upstream)
            .await;
    }
    let proxy = Proxy::start(model_list).await;
    for (name, _, _, _, expected) in cases() {
        let (status, body) = proxy
            .post_json(
                "/v1/chat/completions",
                &json!({"model": name, "messages": [{"role": "user", "content": "hello"}]}),
            )
            .await;
        assert_eq!(status, 200, "{name}: {body}");
        assert_eq!(body["choices"][0]["message"]["content"], "hi", "{name}");
        assert_eq!(body["model"], expected, "{name}");
    }
    // `expect(1)` on every mock is verified when `upstream` drops.
}

/// Issue #5: two OpenAI deployments with different models must each send
/// their own model (it used to be gpt-4o-mini whatever the config said).
#[tokio::test]
async fn openai_sends_the_deployment_model_not_a_default() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_chat_response("x", "ok")))
        .mount(&upstream)
        .await;
    let key = random_secret("sk-openai");
    let proxy = Proxy::start(vec![
        deployment(
            "smart",
            json!({"model": "openai/gpt-4o", "api_key": key, "api_base": format!("{}/v1", upstream.uri())}),
        ),
        deployment(
            "fast",
            json!({"model": "openai/gpt-4.1-nano", "api_key": key, "api_base": format!("{}/v1", upstream.uri())}),
        ),
    ])
    .await;
    for name in ["smart", "fast"] {
        let (status, _) = proxy
            .post_json(
                "/v1/chat/completions",
                &json!({"model": name, "messages": [{"role": "user", "content": "hi"}]}),
            )
            .await;
        assert_eq!(status, 200);
    }
    let models: Vec<Value> = received_bodies(&upstream)
        .await
        .into_iter()
        .map(|b| b["model"].clone())
        .collect();
    assert_eq!(models, vec![json!("gpt-4o"), json!("gpt-4.1-nano")]);
}

#[tokio::test]
async fn openai_params_pass_through_and_proxy_only_keys_do_not() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(openai_chat_response("m", "ok")))
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "m",
        json!({"model": "openai/gpt-4o", "api_key": random_secret("k"),
               "api_base": format!("{}/v1", upstream.uri()),
               "organization": "org-123",
               "extra_headers": {"X-Team": "search"}}),
    )])
    .await;
    let passthrough = json!({
        "response_format": {"type": "json_schema", "json_schema": {"name": "x", "schema": {"type": "object"}}},
        "seed": 42,
        "n": 2,
        "logprobs": true,
        "top_logprobs": 3,
        "user": "end-user-7",
        "parallel_tool_calls": false,
        "max_completion_tokens": 321,
        "reasoning_effort": "low",
        "logit_bias": {"50256": -100},
        "modalities": ["text"],
        "prediction": {"type": "content", "content": "abc"},
        "service_tier": "flex",
        "temperature": 0.2,
        "stop": ["END"],
    });
    let mut request = json!({
        "model": "m",
        "messages": [{"role": "user", "content": "hi"}],
        "metadata": {"trace": "t1"},
        "tags": ["a"],
        "num_retries": 0,
        "mock_response": "should not be sent",
    });
    for (k, v) in passthrough.as_object().unwrap() {
        request[k] = v.clone();
    }
    let (status, body) = proxy.post_json("/v1/chat/completions", &request).await;
    assert_eq!(status, 200, "{body}");

    let requests = upstream.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let sent: Value = serde_json::from_slice(&requests[0].body).unwrap();
    for (k, v) in passthrough.as_object().unwrap() {
        assert_eq!(&sent[k], v, "param {k} must pass through");
    }
    for k in ["metadata", "tags", "num_retries", "mock_response"] {
        assert!(sent.get(k).is_none(), "{k} is proxy-only: {sent}");
    }
    assert_eq!(sent["model"], "gpt-4o");
    let h = &requests[0].headers;
    assert_eq!(h.get("openai-organization").unwrap(), "org-123");
    assert_eq!(h.get("x-team").unwrap(), "search");
}

#[tokio::test]
async fn streaming_uses_the_deployment_and_forwards_params() {
    let upstream = MockServer::start().await;
    let key = random_secret("gsk");
    Mock::given(method("POST"))
        .and(path("/groq/openai/v1/chat/completions"))
        .and(header("authorization", format!("Bearer {key}").as_str()))
        .and(body_partial_json(json!({
            "model": "llama-3.3-70b-versatile",
            "stream": true,
            "stream_options": {"include_usage": true},
            "seed": 7,
            "max_completion_tokens": 64
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(openai_sse("llama-3.3-70b-versatile", &["Hel", "lo"])),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "chat",
        json!({"model": "groq/llama-3.3-70b-versatile", "api_key": key,
               "api_base": format!("{}/groq/openai/v1", upstream.uri())}),
    )])
    .await;
    let resp = proxy
        .post(
            "/v1/chat/completions",
            &json!({"model": "chat", "stream": true, "seed": 7, "max_completion_tokens": 64,
                    "messages": [{"role": "user", "content": "hi"}]}),
        )
        .await;
    assert_eq!(resp.status().as_u16(), 200);
    let body = resp.text().await.unwrap();
    assert_eq!(sse_text(&body), "Hello", "{body}");
    assert!(body.contains("[DONE]"));
}

async fn proxy_against_status(status: u16, upstream_body: Value) -> (u16, Value) {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(status).set_body_json(upstream_body))
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "m",
        json!({"model": "openai/gpt-4o", "api_key": random_secret("k"),
               "api_base": format!("{}/v1", upstream.uri())}),
    )])
    .await;
    proxy
        .post_json(
            "/v1/chat/completions",
            &json!({"model": "m", "messages": [{"role": "user", "content": "hi"}]}),
        )
        .await
}

#[tokio::test]
async fn upstream_error_statuses_are_preserved_in_openai_shape() {
    let (status, body) = proxy_against_status(
        400,
        json!({"error": {"message": "This model's maximum context length is 128000 tokens.",
                         "type": "invalid_request_error", "param": "messages",
                         "code": "context_length_exceeded"}}),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["code"], "context_length_exceeded");
    assert_eq!(body["error"]["type"], "invalid_request_error");
    assert_eq!(body["error"]["param"], "messages");
    assert!(body["error"]["message"]
        .as_str()
        .unwrap()
        .contains("maximum context length"));

    let (status, body) = proxy_against_status(
        429,
        json!({"error": {"message": "Rate limit reached", "type": "requests", "code": "rate_limit_exceeded"}}),
    )
    .await;
    assert_eq!(status, 429, "{body}");
    assert_eq!(body["error"]["type"], "rate_limit_error");

    for s in [401, 403, 404, 422] {
        let (status, body) =
            proxy_against_status(s, json!({"error": {"message": "nope", "type": "x"}})).await;
        assert_eq!(status, s, "{body}");
        assert!(body["error"]["message"].as_str().unwrap().contains("nope"));
    }

    let (status, _) = proxy_against_status(503, json!({"error": {"message": "overloaded"}})).await;
    assert_eq!(status, 503);
    let (status, _) = proxy_against_status(500, json!({"error": {"message": "boom"}})).await;
    assert_eq!(status, 500);
}

#[tokio::test]
async fn streaming_upstream_errors_keep_their_status() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(429).set_body_json(
                json!({"error": {"message": "slow down", "type": "rate_limit_error"}}),
            ),
        )
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "m",
        json!({"model": "openai/gpt-4o", "api_key": random_secret("k"),
               "api_base": format!("{}/v1", upstream.uri())}),
    )])
    .await;
    let (status, body) = proxy
        .post_json(
            "/v1/chat/completions",
            &json!({"model": "m", "stream": true, "messages": [{"role": "user", "content": "hi"}]}),
        )
        .await;
    assert_eq!(status, 429, "{body}");
    assert_eq!(body["error"]["type"], "rate_limit_error");
}

#[tokio::test]
async fn deployment_timeout_applies_to_the_upstream_call() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(openai_chat_response("x", "late"))
                .set_delay(std::time::Duration::from_secs(60)),
        )
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "slow",
        json!({"model": "openai/gpt-4o", "api_key": random_secret("k"),
               "api_base": format!("{}/v1", upstream.uri()), "timeout": 1}),
    )])
    .await;
    let started = std::time::Instant::now();
    let (status, body) = proxy
        .post_json(
            "/v1/chat/completions",
            &json!({"model": "slow", "messages": [{"role": "user", "content": "hi"}]}),
        )
        .await;
    assert_eq!(status, 408, "{body}");
    // Three 1 s attempts (timeouts are retried); far below the upstream's 60 s delay
    // even on a slow, coverage-instrumented run.
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[tokio::test]
async fn openai_embeddings_send_the_deployment_model_and_params() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/embeddings"))
        .and(body_partial_json(json!({
            "model": "text-embedding-3-small",
            "input": ["a", "b"],
            "dimensions": 256,
            "encoding_format": "float"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list",
            "data": [
                {"object": "embedding", "index": 0, "embedding": [0.1, 0.2]},
                {"object": "embedding", "index": 1, "embedding": [0.3, 0.4]}
            ],
            "model": "text-embedding-3-small",
            "usage": {"prompt_tokens": 2, "total_tokens": 2}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "embed",
        json!({"model": "openai/text-embedding-3-small", "api_key": random_secret("k"),
               "api_base": format!("{}/v1", upstream.uri())}),
    )])
    .await;
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "embed", "input": ["a", "b"], "dimensions": 256, "encoding_format": "float"}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][1]["embedding"], json!([0.3, 0.4]));
}
