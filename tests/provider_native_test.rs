#![cfg(feature = "server")]
//! Native-protocol providers through the real proxy, against wiremock mocks
//! of each provider's documented wire format: URL, auth headers, request body,
//! response translation and streaming translation.

mod common;

use common::*;
use serde_json::{json, Value};
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn chat(model: &str) -> Value {
    json!({"model": model, "messages": [
        {"role": "system", "content": "Be brief."},
        {"role": "user", "content": "Hello?"}
    ], "max_tokens": 64, "temperature": 0.3})
}

fn stream_chat(model: &str) -> Value {
    let mut c = chat(model);
    c["stream"] = json!(true);
    c
}

async fn stream_text(proxy: &Proxy, body: &Value) -> (u16, String) {
    let resp = proxy.post("/v1/chat/completions", body).await;
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (status, text)
}

fn body_of(r: &Request) -> Value {
    serde_json::from_slice(&r.body).unwrap()
}

// ---------------------------------------------------------------------------
// Anthropic (Messages API)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn anthropic_messages_wire_format() {
    let upstream = MockServer::start().await;
    let key = random_secret("sk-ant");
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(header("x-api-key", key.as_str()))
        .and(header("anthropic-version", "2023-06-01"))
        .and(body_partial_json(json!({
            "model": "claude-sonnet-4-5-20250929",
            "system": "Be brief.",
            "max_tokens": 64,
            "temperature": 0.3,
            "messages": [{"role": "user", "content": [{"type": "text", "text": "Hello?"}]}],
            "tools": [{"name": "get_weather", "input_schema": {"type": "object"}}]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1", "type": "message", "role": "assistant",
            "model": "claude-sonnet-4-5-20250929",
            "content": [{"type": "text", "text": "Checking."},
                        {"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {"city": "Paris"}}],
            "stop_reason": "tool_use",
            "usage": {"input_tokens": 12, "output_tokens": 7}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "claude",
        json!({"model": "anthropic/claude-sonnet-4-5-20250929", "api_key": key, "api_base": upstream.uri()}),
    )])
    .await;
    let mut req = chat("claude");
    req["tools"] = json!([{"type": "function", "function": {"name": "get_weather", "parameters": {"type": "object"}}}]);
    let (status, body) = proxy.post_json("/v1/chat/completions", &req).await;
    assert_eq!(status, 200, "{body}");
    let msg = &body["choices"][0]["message"];
    assert_eq!(msg["content"], "Checking.");
    assert_eq!(msg["tool_calls"][0]["function"]["name"], "get_weather");
    assert_eq!(
        msg["tool_calls"][0]["function"]["arguments"],
        "{\"city\":\"Paris\"}"
    );
    assert_eq!(body["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(body["usage"]["prompt_tokens"], 12);
}

#[tokio::test]
async fn anthropic_streaming_is_translated() {
    let upstream = MockServer::start().await;
    let sse = [
        r#"event: message_start
data: {"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"claude-x","content":[],"usage":{"input_tokens":5,"output_tokens":1}}}"#,
        r#"event: content_block_start
data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
        r#"event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Bon"}}"#,
        r#"event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"jour"}}"#,
        r#"event: content_block_stop
data: {"type":"content_block_stop","index":0}"#,
        r#"event: message_delta
data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}"#,
        r#"event: message_stop
data: {"type":"message_stop"}"#,
    ]
    .join("\n\n")
        + "\n\n";
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(body_partial_json(
            json!({"stream": true, "model": "claude-x"}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "claude",
        json!({"model": "anthropic/claude-x", "api_key": random_secret("k"), "api_base": format!("{}/v1", upstream.uri())}),
    )])
    .await;
    let (status, text) = stream_text(&proxy, &stream_chat("claude")).await;
    assert_eq!(status, 200, "{text}");
    assert_eq!(sse_text(&text), "Bonjour");
    assert!(text.contains("\"finish_reason\":\"stop\""), "{text}");
}

// ---------------------------------------------------------------------------
// Azure OpenAI
// ---------------------------------------------------------------------------

#[tokio::test]
async fn azure_chat_streaming_embeddings_and_ad_token() {
    let upstream = MockServer::start().await;
    let key = random_secret("azkey");
    Mock::given(method("POST"))
        .and(path("/openai/deployments/gpt4o-prod/chat/completions"))
        .and(query_param("api-version", "2024-10-21"))
        .and(header("api-key", key.as_str()))
        .and(body_partial_json(
            json!({"model": "gpt4o-prod", "stream": false, "max_tokens": 64}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(openai_chat_response("gpt-4o", "azure says hi")),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/openai/deployments/gpt4o-prod/chat/completions"))
        .and(body_partial_json(json!({"stream": true})))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(openai_sse("gpt-4o", &["az", "ure"])),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/openai/deployments/embed-prod/embeddings"))
        .and(query_param("api-version", "2024-10-21"))
        .and(header("api-key", key.as_str()))
        .and(body_partial_json(json!({"input": ["x"], "dimensions": 8})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list", "model": "text-embedding-3-small",
            "data": [{"object": "embedding", "index": 0, "embedding": [0.5]}],
            "usage": {"prompt_tokens": 1, "total_tokens": 1}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let token = random_secret("entra");
    Mock::given(method("POST"))
        .and(path("/openai/deployments/ad-dep/chat/completions"))
        .and(query_param("api-version", "2025-02-01-preview"))
        .and(header("authorization", format!("Bearer {token}").as_str()))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(openai_chat_response("gpt-4o", "ad ok")),
        )
        .expect(1)
        .mount(&upstream)
        .await;

    let proxy = Proxy::start(vec![
        deployment(
            "az",
            json!({"model": "azure/gpt4o-prod", "api_key": key, "api_base": upstream.uri(), "api_version": "2024-10-21"}),
        ),
        deployment(
            "az-embed",
            json!({"model": "azure/embed-prod", "api_key": key, "api_base": upstream.uri(), "api_version": "2024-10-21"}),
        ),
        deployment(
            "az-ad",
            json!({"model": "azure/ad-dep", "azure_ad_token": token, "api_base": upstream.uri()}),
        ),
    ])
    .await;
    let (status, body) = proxy.post_json("/v1/chat/completions", &chat("az")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["choices"][0]["message"]["content"], "azure says hi");
    let (status, text) = stream_text(&proxy, &stream_chat("az")).await;
    assert_eq!(status, 200);
    assert_eq!(sse_text(&text), "azure");
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "az-embed", "input": ["x"], "dimensions": 8}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][0]["embedding"], json!([0.5]));
    let (status, body) = proxy
        .post_json("/v1/chat/completions", &chat("az-ad"))
        .await;
    assert_eq!(status, 200, "{body}");
}

// ---------------------------------------------------------------------------
// Gemini (Google AI Studio, OpenAI-compatible endpoint)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn gemini_openai_compatible_endpoint() {
    let upstream = MockServer::start().await;
    let key = random_secret("gemini");
    Mock::given(method("POST"))
        .and(path("/v1beta/openai/chat/completions"))
        .and(header("authorization", format!("Bearer {key}").as_str()))
        .and(body_partial_json(
            json!({"model": "gemini-2.0-flash", "max_tokens": 64}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(openai_chat_response("gemini-2.0-flash", "gem")),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1beta/openai/embeddings"))
        .and(body_partial_json(
            json!({"model": "text-embedding-004", "input": "hi"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "object": "list", "model": "text-embedding-004",
            "data": [{"object": "embedding", "index": 0, "embedding": [0.25]}],
            "usage": {"prompt_tokens": 1, "total_tokens": 1}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    // api_base written LiteLLM's way (host only).
    let proxy = Proxy::start(vec![
        deployment("gem", json!({"model": "gemini/gemini-2.0-flash", "api_key": key, "api_base": upstream.uri()})),
        deployment("gem-embed", json!({"model": "gemini/text-embedding-004", "api_key": key, "api_base": upstream.uri()})),
    ])
    .await;
    let (status, body) = proxy.post_json("/v1/chat/completions", &chat("gem")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["choices"][0]["message"]["content"], "gem");
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "gem-embed", "input": "hi"}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
}

// ---------------------------------------------------------------------------
// Cohere v2
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cohere_v2_chat_stream_embed_rerank() {
    let upstream = MockServer::start().await;
    let key = random_secret("co");
    Mock::given(method("POST"))
        .and(path("/v2/chat"))
        .and(header("authorization", format!("Bearer {key}").as_str()))
        .and(body_partial_json(json!({
            "model": "command-r-plus-08-2024", "stream": false, "max_tokens": 64,
            "messages": [{"role": "system", "content": "Be brief."}, {"role": "user", "content": "Hello?"}]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "c1", "finish_reason": "COMPLETE",
            "message": {"role": "assistant", "content": [{"type": "text", "text": "Hi from Cohere"}]},
            "usage": {"billed_units": {"input_tokens": 4, "output_tokens": 3}, "tokens": {"input_tokens": 10, "output_tokens": 3}}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let sse = [
        r#"event: message-start
data: {"id":"c2","type":"message-start","delta":{"message":{"role":"assistant","content":[],"tool_plan":"","tool_calls":[],"citations":[]}}}"#,
        r#"event: content-start
data: {"type":"content-start","index":0,"delta":{"message":{"content":{"type":"text","text":""}}}}"#,
        r#"event: content-delta
data: {"type":"content-delta","index":0,"delta":{"message":{"content":{"text":"Co"}}}}"#,
        r#"event: content-delta
data: {"type":"content-delta","index":0,"delta":{"message":{"content":{"text":"here"}}}}"#,
        r#"event: content-end
data: {"type":"content-end","index":0}"#,
        r#"event: message-end
data: {"type":"message-end","delta":{"finish_reason":"COMPLETE","usage":{"billed_units":{"input_tokens":4,"output_tokens":2},"tokens":{"input_tokens":10,"output_tokens":2}}}}"#,
    ]
    .join("\n\n")
        + "\n\n";
    Mock::given(method("POST"))
        .and(path("/v2/chat"))
        .and(body_partial_json(json!({"stream": true})))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/v2/embed"))
        .and(body_partial_json(json!({
            "model": "embed-english-v3.0", "texts": ["a", "b"],
            "input_type": "search_document", "embedding_types": ["float"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "e1", "embeddings": {"float": [[0.1], [0.2]]},
            "texts": ["a", "b"], "meta": {"billed_units": {"input_tokens": 2}}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/v2/rerank"))
        .and(body_partial_json(json!({
            "model": "rerank-v3.5", "query": "q", "documents": ["d0", "d1"], "top_n": 1
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "r1", "results": [{"index": 1, "relevance_score": 0.9}],
            "meta": {"billed_units": {"search_units": 1}}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![
        deployment("co", json!({"model": "cohere_chat/command-r-plus-08-2024", "api_key": key, "api_base": upstream.uri()})),
        deployment("co-embed", json!({"model": "cohere/embed-english-v3.0", "api_key": key, "api_base": upstream.uri()})),
        deployment("co-rerank", json!({"model": "cohere/rerank-v3.5", "api_key": key, "api_base": upstream.uri()})),
    ])
    .await;
    let (status, body) = proxy.post_json("/v1/chat/completions", &chat("co")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["choices"][0]["message"]["content"], "Hi from Cohere");
    assert_eq!(body["usage"]["prompt_tokens"], 10);
    let (status, text) = stream_text(&proxy, &stream_chat("co")).await;
    assert_eq!(status, 200, "{text}");
    assert_eq!(sse_text(&text), "Cohere");
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "co-embed", "input": ["a", "b"]}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][1]["embedding"], json!([0.2]));
    let (status, body) = proxy
        .post_json(
            "/v1/rerank",
            &json!({"model": "co-rerank", "query": "q", "documents": ["d0", "d1"], "top_n": 1, "return_documents": true}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["results"][0]["index"], 1);
    assert_eq!(body["results"][0]["document"]["text"], "d1");
}

// ---------------------------------------------------------------------------
// Ollama
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ollama_chat_stream_and_embed() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .and(body_partial_json(json!({
            "model": "llama3.1:8b", "stream": false,
            "options": {"num_predict": 64, "temperature": 0.3},
            "messages": [{"role": "system", "content": "Be brief."}, {"role": "user", "content": "Hello?"}]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "llama3.1:8b", "created_at": "2024-01-01T00:00:00Z",
            "message": {"role": "assistant", "content": "llama here"},
            "done": true, "done_reason": "stop", "prompt_eval_count": 9, "eval_count": 3
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let ndjson = [
        json!({"model": "llama3.1:8b", "message": {"role": "assistant", "content": "lla"}, "done": false}),
        json!({"model": "llama3.1:8b", "message": {"role": "assistant", "content": "ma"}, "done": false}),
        json!({"model": "llama3.1:8b", "message": {"role": "assistant", "content": ""}, "done": true,
               "done_reason": "stop", "prompt_eval_count": 9, "eval_count": 2}),
    ]
    .iter()
    .map(|v| v.to_string())
    .collect::<Vec<_>>()
    .join("\n")
        + "\n";
    Mock::given(method("POST"))
        .and(path("/api/chat"))
        .and(body_partial_json(json!({"stream": true})))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/x-ndjson")
                .set_body_string(ndjson),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/embed"))
        .and(body_partial_json(
            json!({"model": "nomic-embed-text", "input": ["a"]}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "model": "nomic-embed-text", "embeddings": [[0.1, 0.2]], "prompt_eval_count": 1
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![
        deployment(
            "llama",
            json!({"model": "ollama_chat/llama3.1:8b", "api_base": upstream.uri()}),
        ),
        deployment(
            "llama2",
            json!({"model": "ollama/llama3.1:8b", "api_base": upstream.uri()}),
        ),
        deployment(
            "nomic",
            json!({"model": "ollama/nomic-embed-text", "api_base": upstream.uri()}),
        ),
    ])
    .await;
    let (status, body) = proxy
        .post_json("/v1/chat/completions", &chat("llama"))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["choices"][0]["message"]["content"], "llama here");
    assert_eq!(body["usage"]["total_tokens"], 12);
    let (status, text) = stream_text(&proxy, &stream_chat("llama2")).await;
    assert_eq!(status, 200, "{text}");
    assert_eq!(sse_text(&text), "llama");
    let (status, body) = proxy
        .post_json("/v1/embeddings", &json!({"model": "nomic", "input": ["a"]}))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][0]["embedding"], json!([0.1, 0.2]));
}

// ---------------------------------------------------------------------------
// Bedrock (SigV4 + Converse / ConverseStream / InvokeModel embeddings)
// ---------------------------------------------------------------------------

/// Re-sign the received request with the same credentials and check the
/// Authorization header matches (host, path, body and x-amz-date as received).
fn assert_sigv4(r: &Request, akid: &str, secret: &str, region: &str) {
    use ultrallm::providers::aws_sigv4::{sign, AwsCredentials, SignableRequest};
    let h = |n: &str| r.headers.get(n).map(|v| v.to_str().unwrap().to_string());
    let auth = h("authorization").expect("authorization header");
    assert!(
        auth.starts_with(&format!("AWS4-HMAC-SHA256 Credential={akid}/")),
        "{auth}"
    );
    assert!(
        auth.contains(&format!("/{region}/bedrock/aws4_request")),
        "{auth}"
    );
    let amz_date = h("x-amz-date").expect("x-amz-date");
    let time = chrono::NaiveDateTime::parse_from_str(&amz_date, "%Y%m%dT%H%M%SZ")
        .unwrap()
        .and_utc();
    let host = format!("{}:{}", r.url.host_str().unwrap(), r.url.port().unwrap());
    let mut signed = vec![];
    for name in ["content-type"] {
        if let Some(v) = h(name) {
            signed.push((name.to_string(), v));
        }
    }
    let out = sign(
        &SignableRequest {
            method: "POST",
            host: &host,
            path: r.url.path(),
            query: &[],
            headers: &signed,
            body: &r.body,
        },
        &AwsCredentials {
            access_key_id: akid.into(),
            secret_access_key: secret.into(),
            session_token: h("x-amz-security-token"),
        },
        region,
        "bedrock",
        time,
    );
    let expected = &out.iter().find(|(k, _)| k == "authorization").unwrap().1;
    assert_eq!(&auth, expected);
}

#[tokio::test]
async fn bedrock_converse_signed_with_sigv4() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/model/anthropic.claude-3-5-sonnet-20241022-v2%3A0/converse",
        ))
        .and(body_partial_json(json!({
            "system": [{"text": "Be brief."}],
            "messages": [{"role": "user", "content": [{"text": "Hello?"}]}],
            "inferenceConfig": {"maxTokens": 64, "temperature": 0.3}
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "output": {"message": {"role": "assistant", "content": [{"text": "From Bedrock"}]}},
            "stopReason": "end_turn",
            "usage": {"inputTokens": 8, "outputTokens": 3, "totalTokens": 11},
            "metrics": {"latencyMs": 100}
        })))
        .expect(1)
        .mount(&upstream)
        .await;
    let akid = "AKIDEXAMPLE";
    let secret = random_secret("aws-secret");
    let session = random_secret("aws-session");
    let proxy = Proxy::start(vec![deployment(
        "br",
        json!({"model": "bedrock/anthropic.claude-3-5-sonnet-20241022-v2:0",
               "aws_access_key_id": akid, "aws_secret_access_key": secret,
               "aws_session_token": session, "aws_region_name": "us-west-2",
               "aws_bedrock_runtime_endpoint": upstream.uri()}),
    )])
    .await;
    let (status, body) = proxy.post_json("/v1/chat/completions", &chat("br")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["choices"][0]["message"]["content"], "From Bedrock");
    assert_eq!(body["usage"]["total_tokens"], 11);
    let reqs = upstream.received_requests().await.unwrap();
    assert_eq!(
        reqs[0]
            .headers
            .get("x-amz-security-token")
            .unwrap()
            .to_str()
            .unwrap(),
        session
    );
    assert_sigv4(&reqs[0], akid, &secret, "us-west-2");
}

#[tokio::test]
async fn bedrock_converse_stream_event_stream_translated() {
    use ultrallm::providers::bedrock::encode_event_stream_message as frame;
    let upstream = MockServer::start().await;
    let ev = |t: &str, p: &str| {
        frame(
            &[
                (":event-type", t),
                (":content-type", "application/json"),
                (":message-type", "event"),
            ],
            p.as_bytes(),
        )
    };
    let mut body = Vec::new();
    body.extend(ev("messageStart", r#"{"role":"assistant","p":"abc"}"#));
    body.extend(ev(
        "contentBlockDelta",
        r#"{"contentBlockIndex":0,"delta":{"text":"Stre"}}"#,
    ));
    body.extend(ev(
        "contentBlockDelta",
        r#"{"contentBlockIndex":0,"delta":{"text":"amed"}}"#,
    ));
    body.extend(ev("contentBlockStop", r#"{"contentBlockIndex":0}"#));
    body.extend(ev("messageStop", r#"{"stopReason":"end_turn"}"#));
    body.extend(ev(
        "metadata",
        r#"{"usage":{"inputTokens":3,"outputTokens":2,"totalTokens":5},"metrics":{"latencyMs":1}}"#,
    ));
    Mock::given(method("POST"))
        .and(path(
            "/model/meta.llama3-1-8b-instruct-v1%3A0/converse-stream",
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/vnd.amazon.eventstream")
                .set_body_bytes(body),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    let secret = random_secret("aws-secret");
    let proxy = Proxy::start(vec![deployment(
        "llama",
        json!({"model": "bedrock/converse/meta.llama3-1-8b-instruct-v1:0",
               "aws_access_key_id": "AKIDEXAMPLE", "aws_secret_access_key": secret,
               "aws_region_name": "us-east-1", "api_base": upstream.uri()}),
    )])
    .await;
    let (status, text) = stream_text(&proxy, &stream_chat("llama")).await;
    assert_eq!(status, 200, "{text}");
    assert_eq!(sse_text(&text), "Streamed");
    assert!(text.contains("\"total_tokens\":5"), "{text}");
    let reqs = upstream.received_requests().await.unwrap();
    assert_sigv4(&reqs[0], "AKIDEXAMPLE", &secret, "us-east-1");
}

#[tokio::test]
async fn bedrock_titan_and_cohere_embeddings_and_api_key_auth() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/model/amazon.titan-embed-text-v2%3A0/invoke"))
        .and(body_partial_json(
            json!({"inputText": "a", "dimensions": 256}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"embedding": [0.1], "inputTextTokenCount": 1})),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    Mock::given(method("POST"))
        .and(path("/model/amazon.titan-embed-text-v2%3A0/invoke"))
        .and(body_partial_json(
            json!({"inputText": "b", "dimensions": 256}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"embedding": [0.2], "inputTextTokenCount": 2})),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    let api_key = random_secret("bedrock-api-key");
    Mock::given(method("POST"))
        .and(path("/model/cohere.embed-english-v3/invoke"))
        .and(header(
            "authorization",
            format!("Bearer {api_key}").as_str(),
        ))
        .and(body_partial_json(
            json!({"texts": ["x", "y"], "input_type": "search_document"}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"embeddings": [[1.0], [2.0]], "id": "e"})),
        )
        .expect(1)
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![
        deployment(
            "titan",
            json!({"model": "bedrock/amazon.titan-embed-text-v2:0", "aws_access_key_id": "AKIDEXAMPLE",
                   "aws_secret_access_key": random_secret("s"), "aws_bedrock_runtime_endpoint": upstream.uri()}),
        ),
        deployment(
            "co-br",
            json!({"model": "bedrock/cohere.embed-english-v3", "api_key": api_key,
                   "aws_bedrock_runtime_endpoint": upstream.uri()}),
        ),
    ])
    .await;
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "titan", "input": ["a", "b"], "dimensions": 256}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][1]["embedding"], json!([0.2]));
    let (status, body) = proxy
        .post_json(
            "/v1/embeddings",
            &json!({"model": "co-br", "input": ["x", "y"]}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["data"][1]["embedding"], json!([2.0]));
}

#[tokio::test]
async fn bedrock_validation_error_keeps_status_and_classifies() {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(400)
                .insert_header(
                    "x-amzn-ErrorType",
                    "ValidationException:http://internal.amazon.com/coral/com.amazon.bedrock/",
                )
                .set_body_json(json!({"message": "Input is too long for requested model."})),
        )
        .mount(&upstream)
        .await;
    let proxy = Proxy::start(vec![deployment(
        "br",
        json!({"model": "bedrock/anthropic.claude-3-haiku-20240307-v1:0", "aws_access_key_id": "AKIDEXAMPLE",
               "aws_secret_access_key": random_secret("s"), "aws_bedrock_runtime_endpoint": upstream.uri()}),
    )])
    .await;
    let (status, body) = proxy.post_json("/v1/chat/completions", &chat("br")).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["code"], "context_length_exceeded");
}
