#![cfg(feature = "server")]
//! Server `POST /v1/responses` and `POST /v1/messages` against an in-process mock of an
//! OpenAI-compatible upstream. Asserts the exact upstream request (URL, method, auth
//! header, translated JSON) and the translated answers, streaming included, plus auth,
//! stateless errors and the request log (spend).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, Method, Uri},
    response::{IntoResponse, Response},
    routing::any,
    Router,
};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use ultrallm::proxy::config::{ModelConfig, PoolConfig, ProxyConfig};
use ultrallm::proxy::database::{DatabaseAdapter, RequestLog};
use ultrallm::proxy::server::ProxyServer;

fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// One request the mock upstream received.
#[derive(Debug, Clone)]
struct Captured {
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Value,
}

type Log = Arc<Mutex<Vec<Captured>>>;

const SSE_CHUNKS: [&str; 4] = [
    r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{"role":"assistant","content":"Hello"},"finish_reason":null}]}"#,
    r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{"content":" there"},"finish_reason":null}]}"#,
    r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
    r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[],"usage":{"prompt_tokens":7,"completion_tokens":3,"total_tokens":10}}"#,
];

/// A mock OpenAI chat completions endpoint: records every request and answers
/// "Hello there" (7 prompt / 3 completion tokens), as JSON or as an SSE stream.
async fn upstream(
    State(log): State<Log>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let stream = body["stream"].as_bool().unwrap_or(false);
    log.lock().unwrap().push(Captured {
        method,
        uri,
        headers,
        body,
    });
    if stream {
        let mut text = String::new();
        for chunk in SSE_CHUNKS {
            text.push_str(&format!("data: {chunk}\n\n"));
        }
        text.push_str("data: [DONE]\n\n");
        return ([("content-type", "text/event-stream")], text).into_response();
    }
    axum::Json(json!({
        "id": "chatcmpl-1",
        "object": "chat.completion",
        "created": 1,
        "model": "gpt-4o-mini",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": "Hello there"},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 7, "completion_tokens": 3, "total_tokens": 10}
    }))
    .into_response()
}

struct Harness {
    base: String,
    client: Client,
    master_key: String,
    user_key: String,
    upstream_key: String,
    log: Log,
    database: Arc<dyn DatabaseAdapter>,
}

impl Harness {
    async fn start() -> Self {
        let log: Log = Arc::default();
        let mock = Router::new()
            .fallback(any(upstream))
            .with_state(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });

        let master_key = random_secret("sk-gw-master");
        let upstream_key = random_secret("sk-upstream");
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
        if let Some(auth) = config.ultrallm_auth.as_mut() {
            auth.master_key = Some(master_key.clone());
        }
        let model: ModelConfig = serde_json::from_value(json!({
            "model_name": "gw-model",
            "litellm_params": {
                "model": "openai/gpt-4o-mini",
                "api_key": upstream_key,
                "api_base": format!("http://{mock_addr}/v1"),
            }
        }))
        .unwrap();
        config.model_list = vec![model];

        let server = ProxyServer::new(config).await.expect("server init");
        let auth = server.auth_service().clone();
        let user = auth
            .register(
                "user@example.com".into(),
                "user".into(),
                uuid::Uuid::new_v4().simple().to_string().repeat(2),
                false,
            )
            .await
            .expect("register user");
        let (user_key, _) = auth
            .create_api_key(
                user.id,
                "user-key".into(),
                vec!["chat_completions".to_string()],
                None,
                None,
                None,
                None,
            )
            .await
            .expect("user key");
        let database = server.database().clone();

        let app = server.create_router();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        Self {
            base: format!("http://{addr}"),
            client: Client::new(),
            master_key,
            user_key,
            upstream_key,
            log,
            database,
        }
    }

    fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.client.post(format!("{}{}", self.base, path))
    }

    fn captured(&self) -> Vec<Captured> {
        self.log.lock().unwrap().clone()
    }

    /// The single upstream call, with the checks every test shares.
    fn only_upstream_call(&self) -> Captured {
        let calls = self.captured();
        assert_eq!(calls.len(), 1, "exactly one upstream call: {calls:?}");
        let call = calls[0].clone();
        assert_eq!(call.method, Method::POST);
        assert_eq!(call.uri.path(), "/v1/chat/completions");
        assert_eq!(
            call.headers["authorization"].to_str().unwrap(),
            format!("Bearer {}", self.upstream_key),
            "the deployment's key goes upstream, never the caller's"
        );
        assert_eq!(call.body["model"], "gpt-4o-mini");
        call
    }

    /// Request logs for an endpoint, waiting for the background writer.
    async fn logs_for(&self, endpoint: &str) -> Vec<RequestLog> {
        for _ in 0..50 {
            let logs = self
                .database
                .request_logs()
                .find_by_date_range(
                    chrono::Utc::now() - chrono::Duration::hours(1),
                    chrono::Utc::now() + chrono::Duration::hours(1),
                    0,
                    100,
                )
                .await
                .unwrap();
            let logs: Vec<_> = logs
                .into_iter()
                .filter(|l| l.endpoint == endpoint)
                .collect();
            if !logs.is_empty() {
                return logs;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Vec::new()
    }
}

/// (event name, data JSON) pairs of an SSE body.
fn sse_events(text: &str) -> Vec<(String, Value)> {
    text.split("\n\n")
        .filter(|block| !block.trim().is_empty())
        .map(|block| {
            let mut event = String::new();
            let mut data = String::new();
            for line in block.lines() {
                if let Some(rest) = line.strip_prefix("event: ") {
                    event = rest.to_string();
                } else if let Some(rest) = line.strip_prefix("data: ") {
                    data.push_str(rest);
                }
            }
            (event, serde_json::from_str(&data).unwrap_or(Value::Null))
        })
        .collect()
}

#[tokio::test]
async fn responses_non_streaming_translates_both_ways_and_logs_spend() {
    let h = Harness::start().await;
    let resp = h
        .post("/v1/responses")
        .bearer_auth(&h.user_key)
        .json(&json!({
            "model": "gw-model",
            "instructions": "be terse",
            "input": "hi",
            "max_output_tokens": 50,
            "temperature": 0.2
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["object"], "response");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["model"], "gw-model");
    assert_eq!(body["output"][0]["type"], "message");
    assert_eq!(body["output"][0]["role"], "assistant");
    assert_eq!(body["output"][0]["content"][0]["type"], "output_text");
    assert_eq!(body["output"][0]["content"][0]["text"], "Hello there");
    assert_eq!(body["usage"]["input_tokens"], 7);
    assert_eq!(body["usage"]["output_tokens"], 3);
    assert_eq!(body["usage"]["total_tokens"], 10);

    let call = h.only_upstream_call();
    assert_eq!(
        call.body["messages"],
        json!([
            {"role": "system", "content": "be terse"},
            {"role": "user", "content": "hi"}
        ])
    );
    assert_eq!(call.body["max_tokens"], 50);
    assert_eq!(call.body["temperature"], 0.2);
    assert_eq!(call.body["stream"], false);

    let logs = h.logs_for("/v1/responses").await;
    assert_eq!(logs.len(), 1, "one request log for /v1/responses");
    assert_eq!(logs[0].status_code, 200);
    assert_eq!(logs[0].model, "gw-model");
    assert_eq!(logs[0].input_tokens, Some(7));
    assert_eq!(logs[0].output_tokens, Some(3));
    assert!(
        logs[0].api_key_id.is_some(),
        "spend is attributed to the key"
    );
}

#[tokio::test]
async fn responses_streaming_emits_responses_events() {
    let h = Harness::start().await;
    let resp = h
        .post("/v1/responses")
        .bearer_auth(&h.user_key)
        .json(&json!({"model": "gw-model", "input": "hi", "stream": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()["content-type"].to_str().unwrap(),
        "text/event-stream"
    );
    let events = sse_events(&resp.text().await.unwrap());
    let names: Vec<&str> = events.iter().map(|(e, _)| e.as_str()).collect();
    assert_eq!(names.first(), Some(&"response.created"));
    assert_eq!(names.last(), Some(&"response.completed"));
    assert!(names.contains(&"response.output_item.added"));
    assert!(names.contains(&"response.output_text.done"));
    for (name, data) in &events {
        assert_eq!(
            data["type"],
            name.as_str(),
            "data.type matches the event name"
        );
    }
    let text: String = events
        .iter()
        .filter(|(e, _)| e == "response.output_text.delta")
        .map(|(_, d)| d["delta"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(text, "Hello there");
    let seqs: Vec<u64> = events
        .iter()
        .map(|(_, d)| d["sequence_number"].as_u64().unwrap())
        .collect();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seqs:?}");
    let (_, completed) = events.last().unwrap();
    assert_eq!(completed["response"]["status"], "completed");
    assert_eq!(completed["response"]["usage"]["input_tokens"], 7);
    assert_eq!(completed["response"]["usage"]["output_tokens"], 3);
    assert_eq!(
        completed["response"]["output"][0]["content"][0]["text"],
        "Hello there"
    );

    let call = h.only_upstream_call();
    assert_eq!(call.body["stream"], true);
    assert_eq!(call.body["stream_options"]["include_usage"], true);
    assert_eq!(
        call.body["messages"],
        json!([{"role": "user", "content": "hi"}])
    );

    let logs = h.logs_for("/v1/responses").await;
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].status_code, 200);
    assert_eq!(logs[0].input_tokens, Some(7));
    assert_eq!(logs[0].output_tokens, Some(3));
}

#[tokio::test]
async fn messages_non_streaming_with_x_api_key() {
    let h = Harness::start().await;
    let resp = h
        .post("/v1/messages")
        .header("x-api-key", &h.user_key)
        .header("anthropic-version", "2023-06-01")
        .json(&json!({
            "model": "gw-model",
            "max_tokens": 64,
            "system": "be terse",
            "messages": [{"role": "user", "content": "hi"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["type"], "message");
    assert_eq!(body["role"], "assistant");
    assert_eq!(body["model"], "gw-model");
    assert_eq!(
        body["content"],
        json!([{"type": "text", "text": "Hello there"}])
    );
    assert_eq!(body["stop_reason"], "end_turn");
    assert_eq!(body["usage"]["input_tokens"], 7);
    assert_eq!(body["usage"]["output_tokens"], 3);

    let call = h.only_upstream_call();
    assert_eq!(
        call.body["messages"],
        json!([
            {"role": "system", "content": "be terse"},
            {"role": "user", "content": "hi"}
        ])
    );
    assert_eq!(call.body["max_tokens"], 64);
    assert!(
        call.headers.get("x-api-key").is_none(),
        "the caller's key is not forwarded"
    );

    let logs = h.logs_for("/v1/messages").await;
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].input_tokens, Some(7));
    assert_eq!(logs[0].output_tokens, Some(3));
}

#[tokio::test]
async fn messages_streaming_emits_anthropic_events() {
    let h = Harness::start().await;
    let resp = h
        .post("/v1/messages")
        .header("x-api-key", &h.user_key)
        .json(&json!({
            "model": "gw-model",
            "max_tokens": 64,
            "stream": true,
            "messages": [{"role": "user", "content": "hi"}]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let events = sse_events(&resp.text().await.unwrap());
    let names: Vec<&str> = events.iter().map(|(e, _)| e.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "message_start",
            "ping",
            "content_block_start",
            "content_block_delta",
            "content_block_delta",
            "content_block_stop",
            "message_delta",
            "message_stop"
        ]
    );
    assert_eq!(events[0].1["message"]["model"], "gw-model");
    assert_eq!(events[2].1["content_block"]["type"], "text");
    let text: String = events
        .iter()
        .filter(|(e, _)| e == "content_block_delta")
        .map(|(_, d)| {
            assert_eq!(d["delta"]["type"], "text_delta");
            d["delta"]["text"].as_str().unwrap().to_string()
        })
        .collect();
    assert_eq!(text, "Hello there");
    assert_eq!(events[6].1["delta"]["stop_reason"], "end_turn");
    assert_eq!(events[6].1["usage"]["output_tokens"], 3);

    let call = h.only_upstream_call();
    assert_eq!(call.body["stream"], true);
    assert_eq!(call.body["max_tokens"], 64);

    let logs = h.logs_for("/v1/messages").await;
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].input_tokens, Some(7));
    assert_eq!(logs[0].output_tokens, Some(3));
}

#[tokio::test]
async fn both_endpoints_require_a_key_and_answer_in_their_own_error_shape() {
    let h = Harness::start().await;
    for stream in [false, true] {
        let resp = h
            .post("/v1/messages")
            .header("x-forwarded-for", format!("10.9.0.{}", stream as u8))
            .json(
                &json!({"model": "gw-model", "max_tokens": 8, "stream": stream,
                           "messages": [{"role": "user", "content": "hi"}]}),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["type"], "error");
        assert_eq!(body["error"]["type"], "authentication_error");

        let resp = h
            .post("/v1/responses")
            .header("x-forwarded-for", format!("10.9.1.{}", stream as u8))
            .bearer_auth("sk-not-a-real-key")
            .json(&json!({"model": "gw-model", "input": "hi", "stream": stream}))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["error"]["type"], "authentication_error");
    }
    assert!(h.captured().is_empty(), "nothing reaches the upstream");
}

#[tokio::test]
async fn responses_is_stateless_and_says_so() {
    let h = Harness::start().await;
    let resp = h
        .post("/v1/responses")
        .bearer_auth(&h.master_key)
        .json(&json!({"model": "gw-model", "input": "hi", "previous_response_id": "resp_1"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body: Value = resp.json().await.unwrap();
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("previous_response_id"),
        "{body}"
    );

    for (method, path) in [
        (reqwest::Method::GET, "/v1/responses/resp_1"),
        (reqwest::Method::DELETE, "/v1/responses/resp_1"),
        (reqwest::Method::GET, "/v1/responses/resp_1/input_items"),
        (reqwest::Method::POST, "/v1/responses/resp_1/cancel"),
    ] {
        let url = format!("{}{}", h.base, path);
        let resp = h
            .client
            .request(method.clone(), &url)
            .bearer_auth(&h.master_key)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{method} {path}");
        let body: Value = resp.json().await.unwrap();
        assert!(body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("stateless"));

        let resp = h
            .client
            .request(method.clone(), &url)
            .header("x-forwarded-for", "10.9.2.1")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    assert!(h.captured().is_empty());
}

#[tokio::test]
async fn invalid_json_is_rejected_in_each_format() {
    let h = Harness::start().await;
    let resp = h
        .post("/v1/messages")
        .header("x-api-key", &h.user_key)
        .header("content-type", "application/json")
        .body("{not json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["type"], "error");
    assert_eq!(body["error"]["type"], "invalid_request_error");

    let resp = h
        .post("/v1/responses")
        .bearer_auth(&h.user_key)
        .header("content-type", "application/json")
        .body("[1, 2")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["type"], "invalid_request_error");
    assert!(h.captured().is_empty());
}
