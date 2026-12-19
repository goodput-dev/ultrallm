//! OTLP/HTTP trace exporter for request events.
//!
//! Each completed LLM request becomes one span that follows the OpenTelemetry GenAI
//! semantic conventions (`gen_ai.*`), plus the Goodput suite's `agent.*` cost and latency
//! attributes. Spans are batched in memory and sent with OTLP/HTTP, encoded as protobuf
//! (`http/protobuf`, the OTLP default) or JSON (`http/json`). The encoder is hand-written
//! (OTLP's trace messages are small and stable), so no OpenTelemetry SDK is pulled in.
//! OTLP/gRPC is not implemented.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::{EventSink, RequestEvent};

/// How the exporter encodes and sends spans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtlpProtocol {
    /// OTLP/HTTP with protobuf bodies (`application/x-protobuf`).
    HttpProtobuf,
    /// OTLP/HTTP with JSON bodies (`application/json`).
    HttpJson,
    /// Write each batch to the log as OTLP JSON instead of sending it.
    Console,
}

/// Resolved settings for one OTLP exporter instance.
#[derive(Debug, Clone)]
pub struct OtlpConfig {
    /// Callback name this exporter was created for (`otel`, `lmstore`).
    pub name: String,
    /// Full traces URL, e.g. `http://collector:4318/v1/traces`.
    pub endpoint: String,
    pub protocol: OtlpProtocol,
    pub headers: Vec<(String, String)>,
    pub service_name: String,
    pub resource_attributes: Vec<(String, String)>,
    /// Delay between batch exports (`OTEL_BSP_SCHEDULE_DELAY`, default 5000 ms).
    pub schedule_delay: Duration,
    /// Maximum spans per export request (`OTEL_BSP_MAX_EXPORT_BATCH_SIZE`, default 512).
    pub max_batch_size: usize,
    /// Maximum queued spans; newer spans are dropped when full (`OTEL_BSP_MAX_QUEUE_SIZE`).
    pub max_queue_size: usize,
    /// Per-request timeout (`OTEL_EXPORTER_OTLP_TIMEOUT`, default 10000 ms).
    pub timeout: Duration,
}

/// Default OTLP/HTTP endpoint from the OTLP exporter spec.
pub const DEFAULT_OTLP_HTTP_ENDPOINT: &str = "http://localhost:4318";

impl OtlpConfig {
    /// Build the `otel` exporter config.
    ///
    /// Precedence: the `callbacks.opentelemetry` section, then the standard
    /// `OTEL_EXPORTER_OTLP_*` variables, then LiteLLM's `OTEL_EXPORTER` / `OTEL_ENDPOINT` /
    /// `OTEL_HEADERS`, then the spec default (`http://localhost:4318`, `http/protobuf`).
    /// Returns the config plus any warnings to log.
    pub fn otel_from(
        section: Option<&crate::proxy::config::OTelCallbackConfig>,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let env_nonempty = |k: &str| env(k).filter(|v| !v.trim().is_empty());

        let section_endpoint = section.and_then(|s| s.endpoint.clone());
        let endpoint = if let Some(ep) = section_endpoint {
            normalize_traces_endpoint(&ep)
        } else if let Some(ep) = env_nonempty("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT") {
            // Per the spec the signal-specific variable is used as-is.
            ep
        } else if let Some(ep) =
            env_nonempty("OTEL_EXPORTER_OTLP_ENDPOINT").or_else(|| env_nonempty("OTEL_ENDPOINT"))
        {
            normalize_traces_endpoint(&ep)
        } else {
            normalize_traces_endpoint(DEFAULT_OTLP_HTTP_ENDPOINT)
        };

        let protocol_raw = section
            .and_then(|s| s.exporter.clone())
            .or_else(|| env_nonempty("OTEL_EXPORTER_OTLP_TRACES_PROTOCOL"))
            .or_else(|| env_nonempty("OTEL_EXPORTER_OTLP_PROTOCOL"))
            .or_else(|| env_nonempty("OTEL_EXPORTER"));
        let protocol = parse_protocol(protocol_raw.as_deref(), &mut warnings);

        let mut headers = env_nonempty("OTEL_EXPORTER_OTLP_TRACES_HEADERS")
            .or_else(|| env_nonempty("OTEL_EXPORTER_OTLP_HEADERS"))
            .or_else(|| env_nonempty("OTEL_HEADERS"))
            .map(|h| parse_headers(&h))
            .unwrap_or_default();
        if let Some(extra) = section.and_then(|s| s.headers.as_ref()) {
            let mut extra: Vec<_> = extra.iter().collect();
            extra.sort();
            for (k, v) in extra {
                headers.retain(|(hk, _)| !hk.eq_ignore_ascii_case(k));
                headers.push((k.clone(), v.clone()));
            }
        }

        let service_name = section
            .and_then(|s| s.service_name.clone())
            .or_else(|| env_nonempty("OTEL_SERVICE_NAME"))
            .unwrap_or_else(|| "ultrallm".to_string());

        let config = Self {
            name: "otel".to_string(),
            endpoint,
            protocol,
            headers,
            service_name,
            resource_attributes: env_nonempty("OTEL_RESOURCE_ATTRIBUTES")
                .map(|v| parse_headers(&v))
                .unwrap_or_default(),
            ..Self::batch_defaults(env)
        };
        (config, warnings)
    }

    /// Build the `lmstore` preset: OTLP/HTTP protobuf to `LMSTORE_ENDPOINT` (the LMStore
    /// OTLP/HTTP base URL, default `http://localhost:4318`) with
    /// `Authorization: Bearer $LMSTORE_API_KEY` when a key is set.
    pub fn lmstore_from(env: &dyn Fn(&str) -> Option<String>) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let endpoint = env("LMSTORE_ENDPOINT")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| {
                warnings.push(format!(
                    "lmstore callback: LMSTORE_ENDPOINT is not set; sending to {DEFAULT_OTLP_HTTP_ENDPOINT}"
                ));
                DEFAULT_OTLP_HTTP_ENDPOINT.to_string()
            });
        let mut headers = Vec::new();
        if let Some(key) = env("LMSTORE_API_KEY").filter(|v| !v.trim().is_empty()) {
            headers.push((
                "authorization".to_string(),
                format!("Bearer {}", key.trim()),
            ));
        }
        let service_name = env("OTEL_SERVICE_NAME")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "ultrallm".to_string());
        let config = Self {
            name: "lmstore".to_string(),
            endpoint: normalize_traces_endpoint(&endpoint),
            protocol: OtlpProtocol::HttpProtobuf,
            headers,
            service_name,
            resource_attributes: Vec::new(),
            ..Self::batch_defaults(env)
        };
        (config, warnings)
    }

    fn batch_defaults(env: &dyn Fn(&str) -> Option<String>) -> Self {
        let num = |k: &str, d: u64| {
            env(k)
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(d)
        };
        Self {
            name: String::new(),
            endpoint: String::new(),
            protocol: OtlpProtocol::HttpProtobuf,
            headers: Vec::new(),
            service_name: String::new(),
            resource_attributes: Vec::new(),
            schedule_delay: Duration::from_millis(num("OTEL_BSP_SCHEDULE_DELAY", 5000).max(1)),
            max_batch_size: num("OTEL_BSP_MAX_EXPORT_BATCH_SIZE", 512).max(1) as usize,
            max_queue_size: num("OTEL_BSP_MAX_QUEUE_SIZE", 2048).max(1) as usize,
            timeout: Duration::from_millis(num("OTEL_EXPORTER_OTLP_TIMEOUT", 10_000).max(1)),
        }
    }
}

fn parse_protocol(raw: Option<&str>, warnings: &mut Vec<String>) -> OtlpProtocol {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("http/protobuf") | Some("otlp_http") | Some("otlp") => {
            OtlpProtocol::HttpProtobuf
        }
        Some("http/json") => OtlpProtocol::HttpJson,
        Some("console") => OtlpProtocol::Console,
        Some(other @ ("grpc" | "otlp_grpc")) => {
            warnings.push(format!(
                "otel callback: protocol '{other}' (OTLP/gRPC) is not supported; using \
                 http/protobuf. Point the endpoint at the collector's OTLP/HTTP port (4318)."
            ));
            OtlpProtocol::HttpProtobuf
        }
        Some(other) => {
            warnings.push(format!(
                "otel callback: unknown OTLP protocol '{other}'; using http/protobuf"
            ));
            OtlpProtocol::HttpProtobuf
        }
    }
}

/// Make an OTLP base URL point at the traces path, as LiteLLM and the OTLP exporters do:
/// `http://h:4318` -> `http://h:4318/v1/traces`; `/v1` -> `/v1/traces`;
/// `/v1/logs` or `/v1/metrics` -> `/v1/traces`; a URL ending in `/v1/traces` is kept.
pub fn normalize_traces_endpoint(endpoint: &str) -> String {
    let ep = endpoint.trim().trim_end_matches('/');
    if ep.ends_with("/v1/traces") || ep.contains("/v2/trace/otlp") {
        return ep.to_string();
    }
    for other in ["/v1/logs", "/v1/metrics"] {
        if let Some(base) = ep.strip_suffix(other) {
            return format!("{base}/v1/traces");
        }
    }
    if ep.ends_with("/v1") {
        format!("{ep}/traces")
    } else {
        format!("{ep}/v1/traces")
    }
}

/// Parse the `key1=value1,key2=value2` list format used by `OTEL_EXPORTER_OTLP_HEADERS`
/// and `OTEL_RESOURCE_ATTRIBUTES`. Values are percent-decoded, as the spec requires.
pub fn parse_headers(raw: &str) -> Vec<(String, String)> {
    raw.split(',')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let k = k.trim();
            if k.is_empty() {
                return None;
            }
            let v = v.trim();
            let v = urlencoding::decode(v)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| v.to_string());
            Some((k.to_string(), v))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// Span model
// ---------------------------------------------------------------------------------------

/// Attribute value (the subset of OTLP `AnyValue` used here).
#[derive(Debug, Clone, PartialEq)]
pub enum AttrValue {
    Str(String),
    Int(i64),
    Double(f64),
    Bool(bool),
    StrArray(Vec<String>),
}

/// One finished span, ready to encode.
#[derive(Debug, Clone)]
pub struct SpanData {
    pub trace_id: [u8; 16],
    pub span_id: [u8; 8],
    pub name: String,
    /// OTLP SpanKind (3 = CLIENT).
    pub kind: i32,
    pub start_unix_nano: u64,
    pub end_unix_nano: u64,
    pub attributes: Vec<(String, AttrValue)>,
    /// OTLP StatusCode (0 = unset, 2 = error).
    pub status_code: i32,
    pub status_message: String,
}

/// Map an ultrallm provider name to the `gen_ai.provider.name` well-known value.
pub fn semconv_provider_name(provider: &str) -> String {
    match provider {
        "openai" => "openai",
        "anthropic" => "anthropic",
        "azure_openai" | "azure" => "azure.ai.openai",
        "bedrock" => "aws.bedrock",
        "vertex_ai" => "gcp.vertex_ai",
        "google_ai_studio" | "gemini" => "gcp.gemini",
        "cohere" => "cohere",
        "deepseek" => "deepseek",
        "groq" => "groq",
        "mistral" => "mistral_ai",
        "perplexity" => "perplexity",
        "xai" => "x_ai",
        "watsonx" => "ibm.watsonx.ai",
        other => other,
    }
    .to_string()
}

fn unix_nanos(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Derive a 16-byte trace id from the request id (a UUID when possible) so the span can be
/// joined with the request log row.
fn trace_id_for(request_id: &str) -> [u8; 16] {
    match uuid::Uuid::parse_str(request_id) {
        Ok(u) if !u.is_nil() => *u.as_bytes(),
        _ => *uuid::Uuid::new_v4().as_bytes(),
    }
}

fn random_span_id() -> [u8; 8] {
    let mut id = [0u8; 8];
    loop {
        let bytes = uuid::Uuid::new_v4();
        id.copy_from_slice(&bytes.as_bytes()[..8]);
        if id != [0u8; 8] {
            return id;
        }
    }
}

/// Build the GenAI span for a request event.
pub fn span_from_event(ev: &RequestEvent) -> SpanData {
    let op = ev.operation.semconv_name();
    let mut attrs: Vec<(String, AttrValue)> = Vec::new();
    let mut s = |k: &str, v: AttrValue| attrs.push((k.to_string(), v));

    s("gen_ai.operation.name", AttrValue::Str(op.to_string()));
    s(
        "gen_ai.request.model",
        AttrValue::Str(ev.requested_model.clone()),
    );
    if let Some(provider) = ev.provider.as_deref().filter(|p| *p != "unknown") {
        let name = semconv_provider_name(provider);
        s("gen_ai.provider.name", AttrValue::Str(name.clone()));
        // Deprecated in semconv 1.37 in favour of gen_ai.provider.name; still read by
        // many backends, so both are sent.
        s("gen_ai.system", AttrValue::Str(name));
    }
    if let Some(m) = &ev.response_model {
        s("gen_ai.response.model", AttrValue::Str(m.clone()));
    }
    if let Some(id) = &ev.response_id {
        s("gen_ai.response.id", AttrValue::Str(id.clone()));
    }
    if !ev.finish_reasons.is_empty() {
        s(
            "gen_ai.response.finish_reasons",
            AttrValue::StrArray(ev.finish_reasons.clone()),
        );
    }
    if let Some(t) = ev.input_tokens {
        s("gen_ai.usage.input_tokens", AttrValue::Int(t as i64));
    }
    if let Some(t) = ev.output_tokens {
        s("gen_ai.usage.output_tokens", AttrValue::Int(t as i64));
    }
    for (param, key) in [
        ("temperature", "gen_ai.request.temperature"),
        ("top_p", "gen_ai.request.top_p"),
        ("max_tokens", "gen_ai.request.max_tokens"),
    ] {
        if let Some(v) = ev.request_params.get(param) {
            if let Some(i) = v.as_i64() {
                if param == "max_tokens" {
                    s(key, AttrValue::Int(i));
                    continue;
                }
            }
            if let Some(f) = v.as_f64() {
                s(key, AttrValue::Double(f));
            }
        }
    }
    if ev.stream {
        s("gen_ai.request.stream", AttrValue::Bool(true));
    }
    if let Some(cost) = ev.cost_usd {
        s("agent.cost.usd", AttrValue::Double(cost));
        s("agent.cost.basis", AttrValue::Str("estimate".to_string()));
    }
    s("agent.latency.ms", AttrValue::Int(ev.latency_ms() as i64));
    if let Some(ttft) = ev.ttft {
        s("agent.ttft.ms", AttrValue::Int(ttft.as_millis() as i64));
    }
    s(
        "http.response.status_code",
        AttrValue::Int(ev.status_code as i64),
    );
    s("ultrallm.request.id", AttrValue::Str(ev.request_id.clone()));
    if let Some(d) = &ev.deployment_id {
        s("ultrallm.deployment.id", AttrValue::Str(d.clone()));
    }
    if let Some(t) = &ev.team_id {
        s("ultrallm.team.id", AttrValue::Str(t.clone()));
    }
    if let Some(alias) = &ev.api_key_alias {
        s("ultrallm.api_key.alias", AttrValue::Str(alias.clone()));
    }
    if let Some(u) = &ev.user_id {
        s("user.id", AttrValue::Str(u.clone()));
    }
    if ev.cache_hit {
        s("ultrallm.cache_hit", AttrValue::Bool(true));
    }
    if !ev.tags.is_empty() {
        s(
            "ultrallm.request.tags",
            AttrValue::StrArray(ev.tags.clone()),
        );
    }
    if let Some(affinity) = ev.affinity {
        s(
            "ultrallm.session.affinity",
            AttrValue::Str(affinity.to_string()),
        );
    }
    if let Some(route) = &ev.route {
        s("ultrallm.router", AttrValue::Str(route.router.clone()));
        s(
            "ultrallm.route.name",
            AttrValue::Str(route.route_name().to_string()),
        );
        s(
            "ultrallm.route.method",
            AttrValue::Str(route.method.as_str().to_string()),
        );
        if let Some(score) = route.score {
            s("ultrallm.route.score", AttrValue::Double(f64::from(score)));
        }
    }
    let failed = ev.is_failure();
    if failed {
        s("error.type", AttrValue::Str(ev.error_type()));
    }

    SpanData {
        trace_id: trace_id_for(&ev.request_id),
        span_id: random_span_id(),
        name: format!("{op} {}", ev.requested_model),
        kind: 3,
        start_unix_nano: unix_nanos(ev.start_time),
        end_unix_nano: unix_nanos(ev.end_time).max(unix_nanos(ev.start_time)),
        attributes: attrs,
        status_code: if failed { 2 } else { 0 },
        status_message: if failed {
            ev.error.clone().unwrap_or_default()
        } else {
            String::new()
        },
    }
}

// ---------------------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------------------

/// Minimal protobuf writer (proto3 wire format).
struct Pb(Vec<u8>);

impl Pb {
    fn new() -> Self {
        Pb(Vec::new())
    }
    fn varint(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.0.push((v as u8) | 0x80);
            v >>= 7;
        }
        self.0.push(v as u8);
    }
    fn key(&mut self, field: u32, wire: u8) {
        self.varint(((field as u64) << 3) | wire as u64);
    }
    fn bytes(&mut self, field: u32, b: &[u8]) {
        self.key(field, 2);
        self.varint(b.len() as u64);
        self.0.extend_from_slice(b);
    }
    fn string(&mut self, field: u32, s: &str) {
        if !s.is_empty() {
            self.bytes(field, s.as_bytes());
        }
    }
    fn message(&mut self, field: u32, m: Pb) {
        self.bytes(field, &m.0);
    }
    fn int(&mut self, field: u32, v: i64) {
        if v != 0 {
            self.key(field, 0);
            self.varint(v as u64);
        }
    }
    fn fixed64(&mut self, field: u32, v: u64) {
        self.key(field, 1);
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn double(&mut self, field: u32, v: f64) {
        self.key(field, 1);
        self.0.extend_from_slice(&v.to_le_bytes());
    }
}

fn pb_any_value(v: &AttrValue) -> Pb {
    let mut m = Pb::new();
    match v {
        // AnyValue is a oneof: fields are written even when they hold the default value.
        AttrValue::Str(s) => m.bytes(1, s.as_bytes()),
        AttrValue::Bool(b) => {
            m.key(2, 0);
            m.varint(*b as u64);
        }
        AttrValue::Int(i) => {
            m.key(3, 0);
            m.varint(*i as u64);
        }
        AttrValue::Double(d) => m.double(4, *d),
        AttrValue::StrArray(items) => {
            let mut arr = Pb::new();
            for item in items {
                arr.message(1, pb_any_value(&AttrValue::Str(item.clone())));
            }
            m.message(5, arr);
        }
    }
    m
}

fn pb_key_value(k: &str, v: &AttrValue) -> Pb {
    let mut kv = Pb::new();
    kv.string(1, k);
    kv.message(2, pb_any_value(v));
    kv
}

fn resource_attrs(config: &OtlpConfig) -> Vec<(String, AttrValue)> {
    let mut attrs: Vec<(String, AttrValue)> = config
        .resource_attributes
        .iter()
        .filter(|(k, _)| k != "service.name")
        .map(|(k, v)| (k.clone(), AttrValue::Str(v.clone())))
        .collect();
    attrs.insert(
        0,
        (
            "service.name".to_string(),
            AttrValue::Str(config.service_name.clone()),
        ),
    );
    attrs.push((
        "telemetry.sdk.name".to_string(),
        AttrValue::Str("ultrallm".to_string()),
    ));
    attrs.push((
        "telemetry.sdk.version".to_string(),
        AttrValue::Str(env!("CARGO_PKG_VERSION").to_string()),
    ));
    attrs
}

const SCOPE_NAME: &str = "ultrallm.gateway";

/// Encode spans as an OTLP `ExportTraceServiceRequest` protobuf message.
pub fn encode_protobuf(config: &OtlpConfig, spans: &[SpanData]) -> Vec<u8> {
    let mut resource = Pb::new();
    for (k, v) in resource_attrs(config) {
        resource.message(1, pb_key_value(&k, &v));
    }

    let mut scope = Pb::new();
    scope.string(1, SCOPE_NAME);
    scope.string(2, env!("CARGO_PKG_VERSION"));

    let mut scope_spans = Pb::new();
    scope_spans.message(1, scope);
    for span in spans {
        let mut sp = Pb::new();
        sp.bytes(1, &span.trace_id);
        sp.bytes(2, &span.span_id);
        sp.string(5, &span.name);
        sp.int(6, span.kind as i64);
        sp.fixed64(7, span.start_unix_nano);
        sp.fixed64(8, span.end_unix_nano);
        for (k, v) in &span.attributes {
            sp.message(9, pb_key_value(k, v));
        }
        let mut status = Pb::new();
        status.string(2, &span.status_message);
        status.int(3, span.status_code as i64);
        sp.message(15, status);
        scope_spans.message(2, sp);
    }

    let mut resource_spans = Pb::new();
    resource_spans.message(1, resource);
    resource_spans.message(2, scope_spans);

    let mut req = Pb::new();
    req.message(1, resource_spans);
    req.0
}

fn json_any_value(v: &AttrValue) -> Value {
    match v {
        AttrValue::Str(s) => json!({ "stringValue": s }),
        AttrValue::Bool(b) => json!({ "boolValue": b }),
        // OTLP/JSON encodes 64-bit integers as decimal strings.
        AttrValue::Int(i) => json!({ "intValue": i.to_string() }),
        AttrValue::Double(d) => json!({ "doubleValue": d }),
        AttrValue::StrArray(items) => json!({
            "arrayValue": { "values": items.iter().map(|s| json!({ "stringValue": s })).collect::<Vec<_>>() }
        }),
    }
}

fn json_attrs(attrs: &[(String, AttrValue)]) -> Vec<Value> {
    attrs
        .iter()
        .map(|(k, v)| json!({ "key": k, "value": json_any_value(v) }))
        .collect()
}

/// Encode spans as an OTLP/JSON `ExportTraceServiceRequest`.
pub fn encode_json(config: &OtlpConfig, spans: &[SpanData]) -> Value {
    let spans: Vec<Value> = spans
        .iter()
        .map(|s| {
            let mut status = json!({ "code": s.status_code });
            if !s.status_message.is_empty() {
                status["message"] = json!(s.status_message);
            }
            json!({
                "traceId": hex::encode(s.trace_id),
                "spanId": hex::encode(s.span_id),
                "name": s.name,
                "kind": s.kind,
                "startTimeUnixNano": s.start_unix_nano.to_string(),
                "endTimeUnixNano": s.end_unix_nano.to_string(),
                "attributes": json_attrs(&s.attributes),
                "status": status,
            })
        })
        .collect();
    json!({
        "resourceSpans": [{
            "resource": { "attributes": json_attrs(&resource_attrs(config)) },
            "scopeSpans": [{
                "scope": { "name": SCOPE_NAME, "version": env!("CARGO_PKG_VERSION") },
                "spans": spans,
            }],
        }]
    })
}

// ---------------------------------------------------------------------------------------
// Exporter
// ---------------------------------------------------------------------------------------

/// Batching OTLP exporter. `export` only queues the span; a background task sends
/// batches every `schedule_delay` or when `max_batch_size` spans are waiting.
pub struct OtlpExporter {
    name: String,
    tx: mpsc::Sender<SpanData>,
}

impl OtlpExporter {
    /// Start the exporter's background task. Must be called inside a Tokio runtime.
    pub fn start(config: OtlpConfig) -> Self {
        let (tx, rx) = mpsc::channel(config.max_queue_size);
        let name = config.name.clone();
        tokio::spawn(run_exporter(config, rx));
        Self { name, tx }
    }
}

#[async_trait]
impl EventSink for OtlpExporter {
    fn name(&self) -> &str {
        &self.name
    }

    async fn export(&self, event: &RequestEvent) {
        if self.tx.try_send(span_from_event(event)).is_err() {
            tracing::warn!(
                callback = %self.name,
                "OTLP export queue is full or closed; dropping span"
            );
        }
    }
}

async fn run_exporter(config: OtlpConfig, mut rx: mpsc::Receiver<SpanData>) {
    let client = match reqwest::Client::builder().timeout(config.timeout).build() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(callback = %config.name, "Cannot build OTLP HTTP client: {e}");
            return;
        }
    };
    let mut batch: Vec<SpanData> = Vec::new();
    let mut ticker = tokio::time::interval(config.schedule_delay);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            maybe = rx.recv() => match maybe {
                Some(span) => {
                    batch.push(span);
                    if batch.len() >= config.max_batch_size {
                        send_batch(&client, &config, std::mem::take(&mut batch)).await;
                    }
                }
                None => {
                    send_batch(&client, &config, std::mem::take(&mut batch)).await;
                    return;
                }
            },
            _ = ticker.tick() => {
                if !batch.is_empty() {
                    send_batch(&client, &config, std::mem::take(&mut batch)).await;
                }
            }
        }
    }
}

async fn send_batch(client: &reqwest::Client, config: &OtlpConfig, spans: Vec<SpanData>) {
    if spans.is_empty() {
        return;
    }
    let req = match config.protocol {
        OtlpProtocol::Console => {
            tracing::info!(
                callback = %config.name,
                otlp = %encode_json(config, &spans),
                "OTLP spans (console exporter)"
            );
            return;
        }
        OtlpProtocol::HttpProtobuf => client
            .post(&config.endpoint)
            .header("content-type", "application/x-protobuf")
            .body(encode_protobuf(config, &spans)),
        OtlpProtocol::HttpJson => client
            .post(&config.endpoint)
            .header("content-type", "application/json")
            .body(encode_json(config, &spans).to_string()),
    };
    let req = config
        .headers
        .iter()
        .fold(req, |r, (k, v)| r.header(k.as_str(), v.as_str()));
    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            tracing::debug!(callback = %config.name, spans = spans.len(), "Exported OTLP spans");
        }
        Ok(resp) => {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            tracing::warn!(
                callback = %config.name,
                endpoint = %config.endpoint,
                %status,
                body = %body.chars().take(500).collect::<String>(),
                "OTLP export rejected; {} spans dropped",
                spans.len()
            );
        }
        Err(e) => {
            tracing::warn!(
                callback = %config.name,
                endpoint = %config.endpoint,
                "OTLP export failed: {e}; {} spans dropped",
                spans.len()
            );
        }
    }
}

/// Convenience for tests and callers: look up env vars from a map.
pub fn env_from_map(map: HashMap<String, String>) -> impl Fn(&str) -> Option<String> {
    move |k: &str| map.get(k).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        env_from_map(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    #[test]
    fn span_carries_tags_and_the_matched_route() {
        use crate::proxy::router::{MatchMethod, RouteMatch};
        let mut ev = RequestEvent::new(
            crate::proxy::observability::Operation::Chat,
            "/v1/chat/completions",
            "coder",
        );
        ev.tags = vec!["team-a".into()];
        ev.route = Some(RouteMatch {
            router: "auto".into(),
            route: Some("coding".into()),
            score: Some(0.75),
            method: MatchMethod::Semantic,
            models: vec!["coder".into()],
            reason: None,
        });
        let span = span_from_event(&ev);
        let attr = |k: &str| {
            span.attributes
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| format!("{v:?}"))
        };
        assert_eq!(attr("ultrallm.router").as_deref(), Some("Str(\"auto\")"));
        assert_eq!(
            attr("ultrallm.route.name").as_deref(),
            Some("Str(\"coding\")")
        );
        assert_eq!(
            attr("ultrallm.route.method").as_deref(),
            Some("Str(\"semantic\")")
        );
        assert_eq!(
            attr("ultrallm.route.score").as_deref(),
            Some("Double(0.75)")
        );
        assert_eq!(
            attr("ultrallm.request.tags").as_deref(),
            Some("StrArray([\"team-a\"])")
        );
    }

    #[test]
    fn traces_endpoint_is_normalized_like_litellm() {
        assert_eq!(
            normalize_traces_endpoint("http://c:4318"),
            "http://c:4318/v1/traces"
        );
        assert_eq!(
            normalize_traces_endpoint("http://c:4318/"),
            "http://c:4318/v1/traces"
        );
        assert_eq!(
            normalize_traces_endpoint("http://c:4318/v1"),
            "http://c:4318/v1/traces"
        );
        assert_eq!(
            normalize_traces_endpoint("http://c:4318/v1/logs"),
            "http://c:4318/v1/traces"
        );
        assert_eq!(
            normalize_traces_endpoint("https://api.honeycomb.io/v1/traces"),
            "https://api.honeycomb.io/v1/traces"
        );
    }

    #[test]
    fn otel_config_reads_standard_env_vars() {
        let (c, w) = OtlpConfig::otel_from(
            None,
            &env(&[
                ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://collector:4318"),
                ("OTEL_EXPORTER_OTLP_PROTOCOL", "http/json"),
                (
                    "OTEL_EXPORTER_OTLP_HEADERS",
                    "x-honeycomb-team=abc,authorization=Bearer%20tok",
                ),
                ("OTEL_SERVICE_NAME", "gw"),
            ]),
        );
        assert!(w.is_empty());
        assert_eq!(c.endpoint, "http://collector:4318/v1/traces");
        assert_eq!(c.protocol, OtlpProtocol::HttpJson);
        assert_eq!(
            c.headers,
            vec![
                ("x-honeycomb-team".to_string(), "abc".to_string()),
                ("authorization".to_string(), "Bearer tok".to_string())
            ]
        );
        assert_eq!(c.service_name, "gw");
    }

    #[test]
    fn otel_config_accepts_litellm_legacy_env_and_defaults() {
        let (c, _) = OtlpConfig::otel_from(
            None,
            &env(&[
                ("OTEL_EXPORTER", "otlp_http"),
                ("OTEL_ENDPOINT", "http://h:4318/v1/traces"),
                ("OTEL_HEADERS", "k=v"),
            ]),
        );
        assert_eq!(c.endpoint, "http://h:4318/v1/traces");
        assert_eq!(c.protocol, OtlpProtocol::HttpProtobuf);
        assert_eq!(c.headers, vec![("k".to_string(), "v".to_string())]);

        let (d, _) = OtlpConfig::otel_from(None, &env(&[]));
        assert_eq!(d.endpoint, "http://localhost:4318/v1/traces");
        assert_eq!(d.protocol, OtlpProtocol::HttpProtobuf);
        assert_eq!(d.service_name, "ultrallm");
        assert_eq!(d.schedule_delay, Duration::from_millis(5000));
    }

    #[test]
    fn grpc_protocol_warns_and_falls_back() {
        let (c, w) = OtlpConfig::otel_from(None, &env(&[("OTEL_EXPORTER_OTLP_PROTOCOL", "grpc")]));
        assert_eq!(c.protocol, OtlpProtocol::HttpProtobuf);
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("gRPC"));
    }

    #[test]
    fn signal_specific_traces_endpoint_is_used_verbatim() {
        let (c, _) = OtlpConfig::otel_from(
            None,
            &env(&[
                ("OTEL_EXPORTER_OTLP_TRACES_ENDPOINT", "http://h:9999/custom"),
                ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://ignored:4318"),
            ]),
        );
        assert_eq!(c.endpoint, "http://h:9999/custom");
    }

    #[test]
    fn lmstore_preset_uses_bearer_key() {
        let (c, w) = OtlpConfig::lmstore_from(&env(&[
            ("LMSTORE_ENDPOINT", "http://lmstore:4318"),
            ("LMSTORE_API_KEY", "lms_ingest_x"),
        ]));
        assert!(w.is_empty());
        assert_eq!(c.name, "lmstore");
        assert_eq!(c.endpoint, "http://lmstore:4318/v1/traces");
        assert_eq!(c.protocol, OtlpProtocol::HttpProtobuf);
        assert_eq!(
            c.headers,
            vec![(
                "authorization".to_string(),
                "Bearer lms_ingest_x".to_string()
            )]
        );
        let (_, w) = OtlpConfig::lmstore_from(&env(&[]));
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn protobuf_varints_and_fixed64_are_correct() {
        let mut pb = Pb::new();
        pb.int(1, 300);
        assert_eq!(pb.0, vec![0x08, 0xAC, 0x02]);
        let mut pb = Pb::new();
        pb.fixed64(7, 1);
        assert_eq!(pb.0, vec![0x39, 1, 0, 0, 0, 0, 0, 0, 0]);
        let mut pb = Pb::new();
        pb.string(5, "hi");
        assert_eq!(pb.0, vec![0x2A, 2, b'h', b'i']);
    }
}
