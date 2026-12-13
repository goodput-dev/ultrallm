#![cfg(feature = "server")]
//! End-to-end tests for `litellm_settings` success / failure callbacks and the LLM
//! Prometheus metrics.
//!
//! Every test starts the gateway in-process against a mock OpenAI upstream (a small axum
//! server; no real provider is called), plus mock OTLP/HTTP collectors and a mock Langfuse
//! ingestion API, then asserts what each destination received.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use prost::Message;
use reqwest::Client;
use serde_json::{json, Value};
use ultrallm::proxy::config::{
    LiteLLMSettings, ModelConfig, PoolConfig, ProxyConfig, RouterSettings,
};
use ultrallm::proxy::server::ProxyServer;

// ---------------------------------------------------------------------------------------
// OTLP protobuf messages (subset of opentelemetry/proto/trace/v1, decoded with prost so
// the gateway's hand-written encoder is checked against an independent decoder).
// ---------------------------------------------------------------------------------------

#[derive(Clone, PartialEq, prost::Message)]
struct ExportTraceServiceRequest {
    #[prost(message, repeated, tag = "1")]
    resource_spans: Vec<ResourceSpans>,
}
#[derive(Clone, PartialEq, prost::Message)]
struct ResourceSpans {
    #[prost(message, optional, tag = "1")]
    resource: Option<Resource>,
    #[prost(message, repeated, tag = "2")]
    scope_spans: Vec<ScopeSpans>,
}
#[derive(Clone, PartialEq, prost::Message)]
struct Resource {
    #[prost(message, repeated, tag = "1")]
    attributes: Vec<KeyValue>,
}
#[derive(Clone, PartialEq, prost::Message)]
struct ScopeSpans {
    #[prost(message, optional, tag = "1")]
    scope: Option<Scope>,
    #[prost(message, repeated, tag = "2")]
    spans: Vec<Span>,
}
#[derive(Clone, PartialEq, prost::Message)]
struct Scope {
    #[prost(string, tag = "1")]
    name: String,
}
#[derive(Clone, PartialEq, prost::Message)]
struct Span {
    #[prost(bytes = "vec", tag = "1")]
    trace_id: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    span_id: Vec<u8>,
    #[prost(string, tag = "5")]
    name: String,
    #[prost(int32, tag = "6")]
    kind: i32,
    #[prost(fixed64, tag = "7")]
    start_time_unix_nano: u64,
    #[prost(fixed64, tag = "8")]
    end_time_unix_nano: u64,
    #[prost(message, repeated, tag = "9")]
    attributes: Vec<KeyValue>,
    #[prost(message, optional, tag = "15")]
    status: Option<Status>,
}
#[derive(Clone, PartialEq, prost::Message)]
struct Status {
    #[prost(string, tag = "2")]
    message: String,
    #[prost(int32, tag = "3")]
    code: i32,
}
#[derive(Clone, PartialEq, prost::Message)]
struct KeyValue {
    #[prost(string, tag = "1")]
    key: String,
    #[prost(message, optional, tag = "2")]
    value: Option<AnyValue>,
}
#[derive(Clone, PartialEq, prost::Message)]
struct AnyValue {
    #[prost(oneof = "any_value::Value", tags = "1, 2, 3, 4, 5")]
    value: Option<any_value::Value>,
}
#[allow(clippy::enum_variant_names)]
mod any_value {
    #[derive(Clone, PartialEq, prost::Oneof)]
    pub enum Value {
        #[prost(string, tag = "1")]
        StringValue(String),
        #[prost(bool, tag = "2")]
        BoolValue(bool),
        #[prost(int64, tag = "3")]
        IntValue(i64),
        #[prost(double, tag = "4")]
        DoubleValue(f64),
        #[prost(message, tag = "5")]
        ArrayValue(super::ArrayValue),
    }
}
#[derive(Clone, PartialEq, prost::Message)]
struct ArrayValue {
    #[prost(message, repeated, tag = "1")]
    values: Vec<AnyValue>,
}

/// A decoded span: name, status code and attributes as JSON values.
#[derive(Debug, Clone)]
struct GotSpan {
    name: String,
    kind: i32,
    status_code: i32,
    start: u64,
    end: u64,
    attrs: HashMap<String, Value>,
    service_name: Option<String>,
}

fn any_to_json(v: &AnyValue) -> Value {
    match &v.value {
        Some(any_value::Value::StringValue(s)) => json!(s),
        Some(any_value::Value::BoolValue(b)) => json!(b),
        Some(any_value::Value::IntValue(i)) => json!(i),
        Some(any_value::Value::DoubleValue(d)) => json!(d),
        Some(any_value::Value::ArrayValue(a)) => {
            Value::Array(a.values.iter().map(any_to_json).collect())
        }
        None => Value::Null,
    }
}

fn decode_protobuf(body: &[u8]) -> Vec<GotSpan> {
    let req = ExportTraceServiceRequest::decode(body).expect("valid OTLP protobuf");
    let mut out = Vec::new();
    for rs in req.resource_spans {
        let service_name = rs.resource.as_ref().and_then(|r| {
            r.attributes
                .iter()
                .find(|kv| kv.key == "service.name")
                .and_then(|kv| kv.value.as_ref())
                .map(any_to_json)
                .and_then(|v| v.as_str().map(str::to_string))
        });
        for ss in rs.scope_spans {
            assert_eq!(
                ss.scope.as_ref().map(|s| s.name.as_str()),
                Some("ultrallm.gateway")
            );
            for s in ss.spans {
                assert_eq!(s.trace_id.len(), 16);
                assert_eq!(s.span_id.len(), 8);
                out.push(GotSpan {
                    name: s.name,
                    kind: s.kind,
                    status_code: s.status.map(|st| st.code).unwrap_or(0),
                    start: s.start_time_unix_nano,
                    end: s.end_time_unix_nano,
                    attrs: s
                        .attributes
                        .iter()
                        .map(|kv| {
                            (
                                kv.key.clone(),
                                kv.value.as_ref().map(any_to_json).unwrap_or(Value::Null),
                            )
                        })
                        .collect(),
                    service_name: service_name.clone(),
                });
            }
        }
    }
    out
}

fn json_any(v: &Value) -> Value {
    if let Some(s) = v.get("stringValue") {
        return s.clone();
    }
    if let Some(b) = v.get("boolValue") {
        return b.clone();
    }
    if let Some(i) = v.get("intValue") {
        let n: i64 = i
            .as_str()
            .map(|s| s.parse().unwrap())
            .unwrap_or_else(|| i.as_i64().unwrap());
        return json!(n);
    }
    if let Some(d) = v.get("doubleValue") {
        return d.clone();
    }
    if let Some(a) = v.get("arrayValue") {
        return Value::Array(
            a["values"]
                .as_array()
                .unwrap()
                .iter()
                .map(json_any)
                .collect(),
        );
    }
    Value::Null
}

fn decode_json(body: &[u8]) -> Vec<GotSpan> {
    let v: Value = serde_json::from_slice(body).expect("valid OTLP JSON");
    let mut out = Vec::new();
    for rs in v["resourceSpans"].as_array().unwrap() {
        let service_name = rs["resource"]["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|kv| kv["key"] == "service.name")
            .map(|kv| json_any(&kv["value"]).as_str().unwrap().to_string());
        for ss in rs["scopeSpans"].as_array().unwrap() {
            for s in ss["spans"].as_array().unwrap() {
                assert_eq!(s["traceId"].as_str().unwrap().len(), 32);
                assert_eq!(s["spanId"].as_str().unwrap().len(), 16);
                out.push(GotSpan {
                    name: s["name"].as_str().unwrap().to_string(),
                    kind: s["kind"].as_i64().unwrap() as i32,
                    status_code: s["status"]["code"].as_i64().unwrap_or(0) as i32,
                    start: s["startTimeUnixNano"].as_str().unwrap().parse().unwrap(),
                    end: s["endTimeUnixNano"].as_str().unwrap().parse().unwrap(),
                    attrs: s["attributes"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|kv| {
                            (
                                kv["key"].as_str().unwrap().to_string(),
                                json_any(&kv["value"]),
                            )
                        })
                        .collect(),
                    service_name: service_name.clone(),
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// Mock servers
// ---------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Recorder {
    requests: Arc<Mutex<Vec<(HeaderMap, Bytes)>>>,
}

impl Recorder {
    fn take_all(&self) -> Vec<(HeaderMap, Bytes)> {
        self.requests.lock().unwrap().clone()
    }
}

async fn record_otlp(State(rec): State<Recorder>, headers: HeaderMap, body: Bytes) -> StatusCode {
    rec.requests.lock().unwrap().push((headers, body));
    StatusCode::OK
}

async fn record_langfuse(
    State(rec): State<Recorder>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    rec.requests.lock().unwrap().push((headers, body));
    (
        StatusCode::MULTI_STATUS,
        Json(json!({ "successes": [], "errors": [] })),
    )
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

async fn start_collector() -> (String, Recorder) {
    let rec = Recorder::default();
    let app = Router::new()
        .route("/v1/traces", post(record_otlp))
        .with_state(rec.clone());
    (serve(app).await, rec)
}

async fn start_langfuse() -> (String, Recorder) {
    let rec = Recorder::default();
    let app = Router::new()
        .route("/api/public/ingestion", post(record_langfuse))
        .with_state(rec.clone());
    (serve(app).await, rec)
}

async fn mock_chat(Json(body): Json<Value>) -> Response {
    if body["stream"] == json!(true) {
        let chunks = [
            json!({"id": "chatcmpl-s1", "object": "chat.completion.chunk", "created": 1, "model": "gpt-4o-mini-2024-07-18",
                   "choices": [{"index": 0, "delta": {"role": "assistant", "content": "Hel"}, "finish_reason": null}]}),
            json!({"id": "chatcmpl-s1", "object": "chat.completion.chunk", "created": 1, "model": "gpt-4o-mini-2024-07-18",
                   "choices": [{"index": 0, "delta": {"content": "lo"}, "finish_reason": "stop"}]}),
            json!({"id": "chatcmpl-s1", "object": "chat.completion.chunk", "created": 1, "model": "gpt-4o-mini-2024-07-18",
                   "choices": [], "usage": {"prompt_tokens": 9, "completion_tokens": 2, "total_tokens": 11}}),
        ];
        let mut sse = String::new();
        for c in chunks {
            sse.push_str(&format!("data: {c}\n\n"));
        }
        sse.push_str("data: [DONE]\n\n");
        return ([("content-type", "text/event-stream")], sse).into_response();
    }
    Json(json!({
        "id": "chatcmpl-mock-1",
        "object": "chat.completion",
        "created": 1,
        "model": "gpt-4o-mini-2024-07-18",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": "hello"}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 11, "completion_tokens": 7, "total_tokens": 18}
    }))
    .into_response()
}

async fn mock_rate_limited() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({"error": {"message": "slow down", "type": "rate_limit_error"}})),
    )
        .into_response()
}

async fn mock_embeddings() -> Json<Value> {
    Json(json!({
        "object": "list",
        "data": [{"object": "embedding", "index": 0, "embedding": [0.1, 0.2, 0.3]}],
        "model": "text-embedding-3-small",
        "usage": {"prompt_tokens": 5, "total_tokens": 5}
    }))
}

async fn start_upstream() -> String {
    let app = Router::new()
        .route("/v1/chat/completions", post(mock_chat))
        .route("/v1/embeddings", post(mock_embeddings))
        .route("/fail/v1/chat/completions", post(mock_rate_limited));
    serve(app).await
}

// ---------------------------------------------------------------------------------------
// Gateway
// ---------------------------------------------------------------------------------------

/// Random per-run password, so no credential is hard-coded in the test.
fn random_password() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn random_secret(prefix: &str) -> String {
    format!(
        "{prefix}-{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Environment shared by every test in this binary (set once; tests run in parallel).
fn shared_env() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Export every 100 ms so tests don't wait for the 5 s default.
        std::env::set_var("OTEL_BSP_SCHEDULE_DELAY", "100");
        std::env::set_var("LANGFUSE_FLUSH_INTERVAL", "1");
    });
}

struct Gateway {
    base: String,
    master_key: String,
    user_key: String,
    client: Client,
    server: ProxyServer,
}

async fn start_gateway(
    upstream: &str,
    settings_yaml: &str,
    extra: impl FnOnce(&mut ProxyConfig),
) -> Gateway {
    let master_key = random_secret("sk-obs-master");
    let mut config = ProxyConfig::default_dev();
    // Every request must reach the upstream: no dev response cache.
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
    let upstream_key = random_secret("sk-upstream");
    let models = format!(
        r#"
- model_name: gpt-4o-mini
  litellm_params:
    model: openai/gpt-4o-mini
    api_base: {upstream}/v1
    api_key: {upstream_key}
- model_name: embed
  litellm_params:
    model: openai/text-embedding-3-small
    api_base: {upstream}/v1
    api_key: {upstream_key}
- model_name: bad
  litellm_params:
    model: openai/gpt-4o-mini
    api_base: {upstream}/fail/v1
    api_key: {upstream_key}
"#
    );
    config.model_list = serde_saphyr::from_str::<Vec<ModelConfig>>(&models).expect("model_list");
    // One attempt per request, so the failing deployment doesn't back off for seconds.
    config.router_settings = Some(
        serde_saphyr::from_str::<RouterSettings>(
            "routing_strategy: simple-shuffle\nretry_policy:\n  max_retries: 1\n",
        )
        .expect("router_settings"),
    );
    config.litellm_settings =
        Some(serde_saphyr::from_str::<LiteLLMSettings>(settings_yaml).expect("litellm_settings"));
    extra(&mut config);

    let server = ProxyServer::new(config).await.expect("server init");
    let auth = server.auth_service().clone();
    let user = auth
        .register(
            "obs@example.com".into(),
            "obs".into(),
            random_password(),
            false,
        )
        .await
        .expect("register user");
    let (user_key, _) = auth
        .create_api_key(
            user.id,
            "obs-key".into(),
            vec![
                "chat_completions".to_string(),
                "embeddings".to_string(),
                "read_models".to_string(),
            ],
            None,
            None,
            None,
            None,
        )
        .await
        .expect("api key");

    let base = serve(server.create_router()).await;
    Gateway {
        base,
        master_key,
        user_key,
        client: Client::new(),
        server,
    }
}

impl Gateway {
    async fn post(&self, path: &str, key: &str, body: Value) -> (u16, String) {
        let resp = self
            .client
            .post(format!("{}{path}", self.base))
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = resp.status().as_u16();
        (status, resp.text().await.unwrap())
    }

    async fn metrics(&self) -> String {
        self.client
            .get(format!("{}/metrics", self.base))
            .bearer_auth(&self.master_key)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap()
    }
}

/// Value of the first sample of `metric` whose labels include all of `labels`.
fn sample(metrics: &str, metric: &str, labels: &[(&str, &str)]) -> Option<f64> {
    metrics.lines().find_map(|line| {
        let rest = line.strip_prefix(metric)?;
        let (lbls, value) = if let Some(r) = rest.strip_prefix('{') {
            let (l, v) = r.split_once('}')?;
            (l, v)
        } else if rest.starts_with(' ') {
            ("", rest)
        } else {
            return None;
        };
        if labels
            .iter()
            .all(|(k, v)| lbls.contains(&format!("{k}=\"{v}\"")))
        {
            value.trim().parse().ok()
        } else {
            None
        }
    })
}

async fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    for _ in 0..150 {
        if let Some(v) = f() {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

fn chat(model: &str, stream: bool) -> Value {
    json!({
        "model": model,
        "messages": [{"role": "user", "content": "Say hello"}],
        "temperature": 0.2,
        "max_tokens": 20,
        "stream": stream,
    })
}

// ---------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------

/// `success_callback: [otel, langfuse, prometheus]`, `failure_callback: [lmstore, otel]`,
/// configured from the LiteLLM env vars. Checks spans, Langfuse batches, the
/// success/failure split and the Prometheus metrics.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn litellm_callback_lists_drive_otel_lmstore_langfuse_and_prometheus() {
    shared_env();
    let upstream = start_upstream().await;
    let (otel_url, otel) = start_collector().await;
    let (lmstore_url, lmstore) = start_collector().await;
    let (langfuse_url, langfuse) = start_langfuse().await;

    let otel_token = random_secret("otel");
    let lmstore_key = random_secret("lms_ingest");
    let lf_public = random_secret("pk-lf");
    let lf_secret = random_secret("sk-lf");
    std::env::set_var("OTEL_EXPORTER_OTLP_ENDPOINT", &otel_url);
    std::env::set_var(
        "OTEL_EXPORTER_OTLP_HEADERS",
        format!("x-otel-token={otel_token}"),
    );
    std::env::set_var("OTEL_SERVICE_NAME", "ultrallm-e2e");
    std::env::set_var("LMSTORE_ENDPOINT", &lmstore_url);
    std::env::set_var("LMSTORE_API_KEY", &lmstore_key);
    std::env::set_var("LANGFUSE_PUBLIC_KEY", &lf_public);
    std::env::set_var("LANGFUSE_SECRET_KEY", &lf_secret);
    std::env::set_var("LANGFUSE_HOST", &langfuse_url);

    let gw = start_gateway(
        &upstream,
        "success_callback: [\"otel\", \"langfuse\", \"prometheus\", \"helicone\"]\nfailure_callback: [\"lmstore\", \"otel\"]\n",
        |_| {},
    )
    .await;

    // Startup: the unknown name is reported once; the lists are wired as configured.
    let hub = gw.server.observability();
    let unknown: Vec<_> = hub
        .warnings()
        .iter()
        .filter(|w| w.contains("helicone"))
        .collect();
    assert_eq!(unknown.len(), 1, "warnings: {:?}", hub.warnings());
    assert_eq!(hub.success_callbacks(), vec!["otel", "langfuse"]);
    assert_eq!(hub.failure_callbacks(), vec!["lmstore", "otel"]);

    // 1. Non-streaming success with a virtual key (pipeline route).
    let (status, body) = gw
        .post(
            "/v1/chat/completions",
            &gw.user_key,
            chat("gpt-4o-mini", false),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // 2. Upstream 429 on the "bad" deployment.
    let (status, _) = gw
        .post("/v1/chat/completions", &gw.master_key, chat("bad", false))
        .await;
    assert!(status >= 400);
    // 3. Streaming success.
    let (status, sse) = gw
        .post(
            "/v1/chat/completions",
            &gw.user_key,
            chat("gpt-4o-mini", true),
        )
        .await;
    assert_eq!(status, 200);
    assert!(sse.contains("[DONE]"), "{sse}");
    // 4. Embeddings success.
    let (status, body) = gw
        .post(
            "/v1/embeddings",
            &gw.user_key,
            json!({"model": "embed", "input": "hi"}),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    // ---- otel: three success spans and one failure span, protobuf, with headers.
    let spans = wait_for("otel spans", || {
        let reqs = otel.take_all();
        let spans: Vec<GotSpan> = reqs.iter().flat_map(|(_, b)| decode_protobuf(b)).collect();
        (spans.len() >= 4).then_some((reqs, spans))
    })
    .await;
    let (reqs, spans) = spans;
    assert_eq!(spans.len(), 4, "{spans:#?}");
    for (headers, _) in &reqs {
        assert_eq!(headers["content-type"], "application/x-protobuf");
        assert_eq!(headers["x-otel-token"], otel_token.as_str());
    }
    let chat_ok = spans
        .iter()
        .find(|s| {
            s.status_code == 0
                && !s.attrs.contains_key("gen_ai.request.stream")
                && s.attrs["gen_ai.operation.name"] == "chat"
        })
        .expect("non-streaming chat span");
    assert_eq!(chat_ok.name, "chat gpt-4o-mini");
    assert_eq!(chat_ok.kind, 3, "SpanKind CLIENT");
    assert!(chat_ok.end >= chat_ok.start && chat_ok.start > 0);
    assert_eq!(chat_ok.service_name.as_deref(), Some("ultrallm-e2e"));
    let a = &chat_ok.attrs;
    assert_eq!(a["gen_ai.request.model"], "gpt-4o-mini");
    assert_eq!(a["gen_ai.response.model"], "gpt-4o-mini-2024-07-18");
    assert_eq!(a["gen_ai.provider.name"], "openai");
    assert_eq!(a["gen_ai.system"], "openai");
    assert_eq!(a["gen_ai.response.id"], "chatcmpl-mock-1");
    assert_eq!(a["gen_ai.response.finish_reasons"], json!(["stop"]));
    assert_eq!(a["gen_ai.usage.input_tokens"], 11);
    assert_eq!(a["gen_ai.usage.output_tokens"], 7);
    assert_eq!(a["gen_ai.request.max_tokens"], 20);
    assert_eq!(a["gen_ai.request.temperature"], 0.2);
    assert!(a["agent.cost.usd"].as_f64().unwrap() > 0.0, "{a:?}");
    assert_eq!(a["agent.cost.basis"], "estimate");
    assert_eq!(a["ultrallm.api_key.alias"], "obs-key");
    assert_eq!(a["http.response.status_code"], 200);
    assert!(a.get("error.type").is_none());

    let failed = spans
        .iter()
        .find(|s| s.status_code == 2)
        .expect("failure span");
    assert_eq!(failed.attrs["gen_ai.request.model"], "bad");
    assert!(failed.attrs["error.type"]
        .as_str()
        .unwrap()
        .ends_with("Error"));

    let streamed = spans
        .iter()
        .find(|s| s.attrs.get("gen_ai.request.stream") == Some(&json!(true)))
        .expect("streaming span");
    assert_eq!(streamed.attrs["gen_ai.usage.input_tokens"], 9);
    assert_eq!(streamed.attrs["gen_ai.usage.output_tokens"], 2);
    assert_eq!(
        streamed.attrs["gen_ai.response.model"],
        "gpt-4o-mini-2024-07-18"
    );
    assert!(streamed.attrs.contains_key("agent.ttft.ms"));
    assert!(streamed.attrs["agent.cost.usd"].as_f64().unwrap() > 0.0);

    let embed = spans
        .iter()
        .find(|s| s.attrs["gen_ai.operation.name"] == "embeddings")
        .expect("embeddings span");
    assert_eq!(embed.name, "embeddings embed");
    assert_eq!(embed.attrs["gen_ai.usage.input_tokens"], 5);

    // ---- lmstore: only the failure, with the bearer key.
    let lm = wait_for("lmstore span", || {
        let reqs = lmstore.take_all();
        (!reqs.is_empty()).then_some(reqs)
    })
    .await;
    // Give any (wrong) success spans time to arrive before asserting there are none.
    let _ = lm;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let lm = lmstore.take_all();
    let lm_spans: Vec<GotSpan> = lm.iter().flat_map(|(_, b)| decode_protobuf(b)).collect();
    assert_eq!(lm_spans.len(), 1, "{lm_spans:#?}");
    assert_eq!(lm_spans[0].status_code, 2);
    assert_eq!(lm_spans[0].attrs["gen_ai.request.model"], "bad");
    assert_eq!(
        lm[0].0["authorization"],
        format!("Bearer {lmstore_key}").as_str()
    );

    // ---- langfuse: trace + generation per successful request, none for the failure.
    let events = wait_for("langfuse batches", || {
        let events: Vec<Value> = langfuse
            .take_all()
            .iter()
            .flat_map(|(_, b)| {
                let v: Value = serde_json::from_slice(b).unwrap();
                v["batch"].as_array().unwrap().clone()
            })
            .collect();
        (events.len() >= 6).then_some(events)
    })
    .await;
    let auth = langfuse.take_all()[0].0["authorization"]
        .to_str()
        .unwrap()
        .to_string();
    use base64::Engine;
    let expected = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{lf_public}:{lf_secret}"))
    );
    assert_eq!(auth, expected);
    let generations: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "generation-create")
        .collect();
    let traces: Vec<&Value> = events
        .iter()
        .filter(|e| e["type"] == "trace-create")
        .collect();
    assert_eq!(generations.len(), 3, "{events:#?}");
    assert_eq!(traces.len(), 3);
    assert!(generations.iter().all(|g| g["body"]["level"] == "DEFAULT"));
    let g = generations
        .iter()
        .find(|g| g["body"]["usage"]["input"] == 11)
        .expect("chat generation");
    assert_eq!(g["body"]["model"], "gpt-4o-mini-2024-07-18");
    assert_eq!(g["body"]["usage"]["output"], 7);
    assert_eq!(g["body"]["output"]["content"], "hello");
    assert_eq!(g["body"]["input"][0]["content"], "Say hello");
    assert!(g["body"]["costDetails"]["total"].as_f64().unwrap() > 0.0);
    let trace_id = g["body"]["traceId"].clone();
    assert!(traces.iter().any(|t| t["body"]["id"] == trace_id));

    // ---- prometheus
    let m = gw.metrics().await;
    let ok = [("requested_model", "gpt-4o-mini"), ("status_code", "200")];
    assert!(
        sample(&m, "litellm_proxy_total_requests_metric", &ok).unwrap() >= 1.0,
        "{m}"
    );
    assert_eq!(
        sample(
            &m,
            "litellm_proxy_failed_requests_metric",
            &[("requested_model", "bad")]
        ),
        Some(1.0),
        "{m}"
    );
    let keyed = [
        ("requested_model", "gpt-4o-mini"),
        ("model", "gpt-4o-mini-2024-07-18"),
        ("api_key_alias", "obs-key"),
    ];
    // 11 (non-streaming) + 9 (streaming) input tokens, 7 + 2 output tokens. The streaming
    // request is recorded when its stream ends, so poll for it.
    let mut m = String::new();
    for _ in 0..100 {
        m = gw.metrics().await;
        if sample(&m, "litellm_input_tokens_metric", &keyed) == Some(20.0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        sample(&m, "litellm_input_tokens_metric", &keyed),
        Some(20.0),
        "{m}"
    );
    assert_eq!(
        sample(&m, "litellm_output_tokens_metric", &keyed),
        Some(9.0)
    );
    assert_eq!(
        sample(&m, "litellm_total_tokens_metric", &keyed),
        Some(29.0)
    );
    assert!(sample(&m, "litellm_spend_metric", &keyed).unwrap() > 0.0);
    assert_eq!(
        sample(&m, "litellm_request_total_latency_metric_count", &keyed),
        Some(2.0)
    );
    assert_eq!(
        sample(
            &m,
            "litellm_llm_api_time_to_first_token_metric_count",
            &[("requested_model", "gpt-4o-mini")]
        ),
        Some(1.0)
    );
    assert_eq!(
        sample(
            &m,
            "litellm_deployment_failure_responses",
            &[("requested_model", "bad"), ("api_provider", "openai")]
        ),
        Some(1.0),
        "{m}"
    );
    assert!(
        sample(
            &m,
            "litellm_deployment_success_responses",
            &[
                ("requested_model", "gpt-4o-mini"),
                ("api_provider", "openai")
            ]
        )
        .unwrap()
            >= 1.0
    );
    assert_eq!(
        sample(
            &m,
            "litellm_input_tokens_metric",
            &[("requested_model", "embed")]
        ),
        Some(5.0)
    );
}

/// The ultrallm `callbacks.opentelemetry` section starts the exporter on its own and can
/// select OTLP/JSON. Failures go to `failure_callback` only; successes are not exported
/// when `otel` is only a failure callback.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn opentelemetry_section_exports_otlp_json() {
    shared_env();
    let upstream = start_upstream().await;
    let (collector_url, collector) = start_collector().await;

    let gw = start_gateway(&upstream, "drop_params: true\n", |config| {
        let section: ultrallm::proxy::config::CallbacksConfig = serde_saphyr::from_str(&format!(
            "opentelemetry:\n  enabled: true\n  exporter: http/json\n  endpoint: {collector_url}\n  service_name: gw-json\n"
        ))
        .unwrap();
        config.callbacks = Some(section);
    })
    .await;
    assert_eq!(gw.server.observability().success_callbacks(), vec!["otel"]);

    let (status, body) = gw
        .post(
            "/v1/chat/completions",
            &gw.master_key,
            chat("gpt-4o-mini", false),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let reqs = wait_for("json spans", || {
        let r = collector.take_all();
        (!r.is_empty()).then_some(r)
    })
    .await;
    assert_eq!(reqs[0].0["content-type"], "application/json");
    let spans = decode_json(&reqs[0].1);
    assert_eq!(spans.len(), 1);
    let s = &spans[0];
    assert_eq!(s.service_name.as_deref(), Some("gw-json"));
    assert_eq!(s.kind, 3);
    assert_eq!(s.attrs["gen_ai.operation.name"], "chat");
    assert_eq!(s.attrs["gen_ai.usage.input_tokens"], 11);
    assert_eq!(s.attrs["gen_ai.response.finish_reasons"], json!(["stop"]));
    assert!(s.attrs["agent.cost.usd"].as_f64().unwrap() > 0.0);
}

/// `failure_callback` alone: successful requests are not exported.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failure_callback_only_fires_on_failures() {
    shared_env();
    let upstream = start_upstream().await;
    let (collector_url, collector) = start_collector().await;

    let gw = start_gateway(&upstream, "drop_params: true\n", |config| {
        let section: ultrallm::proxy::config::CallbacksConfig = serde_saphyr::from_str(&format!(
            "opentelemetry:\n  enabled: false\n  exporter: http/json\n  endpoint: {collector_url}\n"
        ))
        .unwrap();
        config.callbacks = Some(section);
        config.litellm_settings.as_mut().unwrap().failure_callback = Some(vec!["otel".to_string()]);
    })
    .await;
    assert!(gw.server.observability().success_callbacks().is_empty());
    assert_eq!(gw.server.observability().failure_callbacks(), vec!["otel"]);

    for _ in 0..2 {
        let (status, _) = gw
            .post(
                "/v1/chat/completions",
                &gw.master_key,
                chat("gpt-4o-mini", false),
            )
            .await;
        assert_eq!(status, 200);
    }
    let (status, _) = gw
        .post("/v1/chat/completions", &gw.master_key, chat("bad", false))
        .await;
    assert!(status >= 400);

    wait_for("failure span", || {
        (!collector.take_all().is_empty()).then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let spans: Vec<GotSpan> = collector
        .take_all()
        .iter()
        .flat_map(|(_, b)| decode_json(b))
        .collect();
    assert_eq!(spans.len(), 1, "{spans:#?}");
    assert_eq!(spans[0].status_code, 2);
    assert_eq!(spans[0].attrs["gen_ai.request.model"], "bad");
}

/// A streamed response is priced by the deployment's `litellm_params.model`, not by the
/// model alias the client asked for (`mini` here, which is not in the cost map).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streamed_cost_uses_the_deployment_model_not_the_alias() {
    shared_env();
    let upstream = start_upstream().await;
    let (collector_url, collector) = start_collector().await;
    let upstream_for_model = upstream.clone();

    let gw = start_gateway(&upstream, "drop_params: true\n", move |config| {
        let section: ultrallm::proxy::config::CallbacksConfig = serde_saphyr::from_str(&format!(
            "opentelemetry:\n  enabled: false\n  exporter: http/json\n  endpoint: {collector_url}\n"
        ))
        .unwrap();
        config.callbacks = Some(section);
        config.litellm_settings.as_mut().unwrap().success_callback = Some(vec!["otel".to_string()]);
        let alias: Vec<ModelConfig> = serde_saphyr::from_str(&format!(
            "- model_name: mini\n  litellm_params:\n    model: openai/gpt-4o-mini\n    api_base: {upstream_for_model}/v1\n    api_key: {}\n",
            random_secret("sk-upstream")
        ))
        .unwrap();
        config.model_list.extend(alias);
    })
    .await;

    for stream in [false, true] {
        let (status, body) = gw
            .post("/v1/chat/completions", &gw.master_key, chat("mini", stream))
            .await;
        assert_eq!(status, 200, "{body}");
    }

    let spans = wait_for("two spans", || {
        let spans: Vec<GotSpan> = collector
            .take_all()
            .iter()
            .flat_map(|(_, b)| decode_json(b))
            .collect();
        (spans.len() >= 2).then_some(spans)
    })
    .await;
    let price = |usage: Value| {
        ultrallm::proxy::cost::model_map::cost_for_usage(
            "openai/gpt-4o-mini",
            &usage,
            &Default::default(),
        )
    };
    let streamed = spans
        .iter()
        .find(|s| s.attrs.get("gen_ai.request.stream") == Some(&json!(true)))
        .expect("streaming span");
    assert_eq!(streamed.attrs["gen_ai.request.model"], "mini");
    let want = price(json!({"prompt_tokens": 9, "completion_tokens": 2}));
    assert!(want > 0.0);
    let got = streamed.attrs["agent.cost.usd"].as_f64().unwrap();
    assert!(
        (got - want).abs() < 1e-12,
        "streamed cost {got}, want {want}"
    );

    let plain = spans
        .iter()
        .find(|s| !s.attrs.contains_key("gen_ai.request.stream"))
        .expect("non-streaming span");
    let want = price(json!({"prompt_tokens": 11, "completion_tokens": 7}));
    let got = plain.attrs["agent.cost.usd"].as_f64().unwrap();
    assert!((got - want).abs() < 1e-12, "cost {got}, want {want}");
}
