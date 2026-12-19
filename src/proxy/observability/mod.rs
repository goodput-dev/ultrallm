//! Request-completed observability: LiteLLM-style success / failure callbacks and
//! LLM Prometheus metrics.
//!
//! Every LLM route builds one [`RequestEvent`] when a request finishes (next to where it
//! writes its request log) and hands it to [`ObservabilityHub::emit`]. The hub:
//!
//! - records the `litellm_*` Prometheus metrics (see [`prometheus`]);
//! - sends the event to the callbacks named in `litellm_settings.success_callback`
//!   (successful requests), `failure_callback` (failed requests) and `callbacks` (both).
//!
//! Supported callback names: `otel` (OTLP/HTTP traces), `lmstore` (an OTLP preset for
//! LMStore), `langfuse` (Langfuse ingestion API) and `prometheus` (the metrics are always
//! on while the Prometheus metrics backend is active; the name is accepted for LiteLLM
//! configs). Any other name is reported once at startup.

pub mod otlp;
pub mod prometheus;
pub mod stream;

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use dashmap::DashMap;
use serde_json::Value;
use uuid::Uuid;

use crate::proxy::auth::UserContext;
use crate::proxy::callbacks::LangfuseCallback;
use crate::proxy::config::ProxyConfig;
use crate::proxy::database::{DatabaseAdapter, RequestLog};

pub use otlp::{OtlpConfig, OtlpExporter, OtlpProtocol};
pub use prometheus::LlmMetrics;

/// The kind of LLM call, mapped to `gen_ai.operation.name`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Chat,
    TextCompletion,
    Embeddings,
    Rerank,
}

impl Operation {
    /// The GenAI semconv `gen_ai.operation.name` value. Rerank has no well-known value,
    /// so `rerank` is used.
    pub fn semconv_name(self) -> &'static str {
        match self {
            Operation::Chat => "chat",
            Operation::TextCompletion => "text_completion",
            Operation::Embeddings => "embeddings",
            Operation::Rerank => "rerank",
        }
    }
}

/// One finished LLM request, as seen by the gateway.
#[derive(Debug, Clone)]
pub struct RequestEvent {
    pub request_id: String,
    pub operation: Operation,
    pub endpoint: String,
    /// The model name the client asked for (the `model_list` alias).
    pub requested_model: String,
    /// The model the provider reported in its response.
    pub response_model: Option<String>,
    pub response_id: Option<String>,
    pub finish_reasons: Vec<String>,
    pub provider: Option<String>,
    pub deployment_id: Option<String>,
    pub user_id: Option<String>,
    pub api_key_id: Option<Uuid>,
    pub api_key_alias: Option<String>,
    pub team_id: Option<String>,
    pub start_time: SystemTime,
    pub end_time: SystemTime,
    /// Time to first streamed chunk.
    pub ttft: Option<Duration>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub status_code: u16,
    pub error: Option<String>,
    pub stream: bool,
    pub cache_hit: bool,
    /// Request input (messages, prompt or embedding input). Dropped before callbacks
    /// when `turn_off_message_logging` is set.
    pub input: Option<Value>,
    /// Response output. Dropped before callbacks when `turn_off_message_logging` is set.
    pub output: Option<Value>,
    /// Sampling parameters (temperature, top_p, max_tokens, ...).
    pub request_params: HashMap<String, Value>,
    /// Request tags (body `tags` / `metadata.tags`, tag headers).
    pub tags: Vec<String>,
    /// The auto-router's decision, when the request named a router alias.
    pub route: Option<crate::proxy::router::RouteMatch>,
    /// What session affinity did (`pinned`, `new`, `repicked`).
    pub affinity: Option<&'static str>,
}

impl RequestEvent {
    /// Start an event for `requested_model`, ending now.
    pub fn new(operation: Operation, endpoint: &str, requested_model: &str) -> Self {
        let now = SystemTime::now();
        Self {
            request_id: Uuid::new_v4().to_string(),
            operation,
            endpoint: endpoint.to_string(),
            requested_model: requested_model.to_string(),
            response_model: None,
            response_id: None,
            finish_reasons: Vec::new(),
            provider: None,
            deployment_id: None,
            user_id: None,
            api_key_id: None,
            api_key_alias: None,
            team_id: None,
            start_time: now,
            end_time: now,
            ttft: None,
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            status_code: 200,
            error: None,
            stream: false,
            cache_hit: false,
            input: None,
            output: None,
            request_params: HashMap::new(),
            tags: Vec::new(),
            route: None,
            affinity: None,
        }
    }

    /// Build an event from the request-log row a route writes. The log's `created_at` is
    /// taken as the end time and `latency_ms` gives the start time.
    pub fn from_log(log: &RequestLog, operation: Operation) -> Self {
        let mut ev = Self::new(operation, &log.endpoint, &log.model);
        ev.request_id = log.id.to_string();
        let end: SystemTime = log.created_at.into();
        ev.end_time = end;
        ev.start_time = end
            .checked_sub(Duration::from_millis(log.latency_ms.max(0) as u64))
            .unwrap_or(end);
        ev.provider = Some(log.provider.clone()).filter(|p| !p.is_empty() && p != "unknown");
        ev.user_id = log.user_id.map(|u| u.to_string());
        ev.api_key_id = log.api_key_id;
        ev.status_code = log.status_code.clamp(0, 999) as u16;
        ev.error = log.error_message.clone();
        ev.input_tokens = log.input_tokens.map(|t| t.max(0) as u64);
        ev.output_tokens = log.output_tokens.map(|t| t.max(0) as u64);
        ev.cost_usd = log.cost;
        ev
    }

    /// Take team and user identity from the authenticated caller.
    pub fn with_user(mut self, user: Option<&UserContext>) -> Self {
        if let Some(u) = user {
            self.team_id = u.team_id.map(|t| t.to_string());
            if self.user_id.is_none() {
                self.user_id = u.user_id.map(|t| t.to_string());
            }
            if self.api_key_id.is_none() {
                self.api_key_id = u.api_key_id;
            }
        }
        self
    }

    /// Fill response model, id, finish reasons and output from an OpenAI-shaped body.
    pub fn with_response(mut self, response: &Value) -> Self {
        if let Some(m) = response.get("model").and_then(|m| m.as_str()) {
            self.response_model = Some(m.to_string());
        }
        if let Some(id) = response.get("id").and_then(|m| m.as_str()) {
            self.response_id = Some(id.to_string());
        }
        if let Some(choices) = response.get("choices").and_then(|c| c.as_array()) {
            self.finish_reasons = choices
                .iter()
                .filter_map(|c| c.get("finish_reason").and_then(|f| f.as_str()))
                .map(str::to_string)
                .collect();
            let outputs: Vec<Value> = choices
                .iter()
                .filter_map(|c| c.get("message").or_else(|| c.get("text")).cloned())
                .collect();
            if !outputs.is_empty() {
                self.output = Some(if outputs.len() == 1 {
                    outputs.into_iter().next().unwrap_or(Value::Null)
                } else {
                    Value::Array(outputs)
                });
            }
        }
        self
    }

    pub fn with_input(mut self, input: Value) -> Self {
        self.input = Some(input);
        self
    }

    pub fn with_params(mut self, params: &HashMap<String, Value>) -> Self {
        for key in [
            "temperature",
            "top_p",
            "max_tokens",
            "max_completion_tokens",
        ] {
            if let Some(v) = params.get(key) {
                let key = if key == "max_completion_tokens" {
                    "max_tokens"
                } else {
                    key
                };
                self.request_params.insert(key.to_string(), v.clone());
            }
        }
        self
    }

    pub fn with_deployment(mut self, deployment_id: Option<String>) -> Self {
        self.deployment_id = deployment_id;
        self
    }

    pub fn latency_ms(&self) -> u64 {
        self.end_time
            .duration_since(self.start_time)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    /// Whether the client did not get a success response.
    pub fn is_failure(&self) -> bool {
        self.error.is_some() || self.status_code >= 400
    }

    /// Low-cardinality error class for `error.type` and metric labels: the HTTP status
    /// class the gateway returned (`RateLimitError`, `AuthenticationError`, ...), as in
    /// LiteLLM's exception names, or `_OTHER` per the OTel convention.
    pub fn error_type(&self) -> String {
        match self.status_code {
            400 => "BadRequestError",
            401 => "AuthenticationError",
            403 => "PermissionDeniedError",
            404 => "NotFoundError",
            408 => "Timeout",
            422 => "UnprocessableEntityError",
            429 => "RateLimitError",
            500 => "InternalServerError",
            502 => "BadGatewayError",
            503 => "ServiceUnavailableError",
            504 => "Timeout",
            s if s >= 400 => "APIError",
            _ => "_OTHER",
        }
        .to_string()
    }
}

/// A destination for request events.
#[async_trait]
pub trait EventSink: Send + Sync {
    fn name(&self) -> &str;
    /// Queue the event for export. Must not block on the network.
    async fn export(&self, event: &RequestEvent);
}

/// Callback names ultrallm drives from the `litellm_settings` lists.
pub const SUPPORTED_CALLBACKS: &[&str] = &["otel", "lmstore", "langfuse", "prometheus"];

/// Callbacks ultrallm supports only through its own `callbacks:` section.
const SECTION_ONLY_CALLBACKS: &[&str] = &["datadog", "sentry", "langsmith"];

/// Dispatches request events to metrics and callbacks.
#[derive(Default)]
pub struct ObservabilityHub {
    success: Vec<Arc<dyn EventSink>>,
    failure: Vec<Arc<dyn EventSink>>,
    metrics: Option<Arc<LlmMetrics>>,
    database: Option<Arc<dyn DatabaseAdapter>>,
    key_aliases: DashMap<Uuid, String>,
    message_logging: bool,
    redact_user_info: bool,
    warnings: Vec<String>,
}

/// The callback names from `litellm_settings`, normalised.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CallbackLists {
    pub success: Vec<String>,
    pub failure: Vec<String>,
}

impl CallbackLists {
    /// Read `success_callback`, `failure_callback` and `callbacks` (both) from
    /// `litellm_settings`, plus `callbacks.opentelemetry.enabled: true` as `otel` (both).
    pub fn from_config(config: &ProxyConfig) -> Self {
        let mut lists = Self::default();
        let norm = |v: &Option<Vec<String>>| -> Vec<String> {
            v.iter()
                .flatten()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        };
        if let Some(s) = &config.litellm_settings {
            lists.success.extend(norm(&s.success_callback));
            lists.failure.extend(norm(&s.failure_callback));
            let both = norm(&s.callbacks);
            lists.success.extend(both.iter().cloned());
            lists.failure.extend(both);
        }
        let otel_section = config
            .callbacks
            .as_ref()
            .and_then(|c| c.opentelemetry.as_ref())
            .map(|o| o.enabled)
            .unwrap_or(false);
        if otel_section {
            lists.success.push("otel".to_string());
            lists.failure.push("otel".to_string());
        }
        for l in [&mut lists.success, &mut lists.failure] {
            let mut seen = std::collections::HashSet::new();
            l.retain(|n| seen.insert(n.clone()));
        }
        lists
    }

    fn all(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for n in self.success.iter().chain(self.failure.iter()) {
            if !all.contains(n) {
                all.push(n.clone());
            }
        }
        all
    }
}

impl ObservabilityHub {
    /// A hub that records nothing.
    pub fn disabled() -> Self {
        Self::default()
    }

    /// Build the hub from config, reading callback credentials from the process
    /// environment. Logs every warning.
    pub fn from_config(
        config: &ProxyConfig,
        registry: Option<&::prometheus::Registry>,
        database: Option<Arc<dyn DatabaseAdapter>>,
    ) -> Self {
        let hub =
            Self::from_config_with_env(config, registry, database, &|k| std::env::var(k).ok());
        for w in &hub.warnings {
            tracing::warn!("{w}");
        }
        hub
    }

    /// As [`Self::from_config`], with an explicit environment lookup and without logging.
    pub fn from_config_with_env(
        config: &ProxyConfig,
        registry: Option<&::prometheus::Registry>,
        database: Option<Arc<dyn DatabaseAdapter>>,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        let lists = CallbackLists::from_config(config);
        let mut warnings = Vec::new();

        let metrics = registry.and_then(|r| match LlmMetrics::register(r) {
            Ok(m) => Some(Arc::new(m)),
            Err(e) => {
                warnings.push(format!("LLM Prometheus metrics not registered: {e}"));
                None
            }
        });

        let mut built: HashMap<String, Arc<dyn EventSink>> = HashMap::new();
        let mut unknown: Vec<String> = Vec::new();
        let mut section_only: Vec<String> = Vec::new();
        for name in lists.all() {
            match name.as_str() {
                "otel" => {
                    let section = config
                        .callbacks
                        .as_ref()
                        .and_then(|c| c.opentelemetry.as_ref());
                    let (cfg, w) = OtlpConfig::otel_from(section, env);
                    warnings.extend(w);
                    tracing::info!(
                        endpoint = %cfg.endpoint,
                        protocol = ?cfg.protocol,
                        "otel callback: exporting GenAI spans over OTLP/HTTP"
                    );
                    built.insert(name.clone(), Arc::new(OtlpExporter::start(cfg)));
                }
                "lmstore" => {
                    let (cfg, w) = OtlpConfig::lmstore_from(env);
                    warnings.extend(w);
                    tracing::info!(endpoint = %cfg.endpoint, "lmstore callback: exporting spans to LMStore over OTLP/HTTP");
                    built.insert(name.clone(), Arc::new(OtlpExporter::start(cfg)));
                }
                "langfuse" => match langfuse_from(config, env) {
                    LangfuseSetup::Start(cb) => {
                        built.insert(name.clone(), cb);
                    }
                    LangfuseSetup::AlreadyBySection => {
                        tracing::info!(
                            "langfuse callback: already enabled by the callbacks.langfuse section; \
                             the litellm_settings entry adds nothing"
                        );
                    }
                    LangfuseSetup::Missing(msg) => warnings.push(msg),
                },
                "prometheus" => {
                    if metrics.is_none() {
                        warnings.push(
                            "prometheus callback: the Prometheus metrics backend is disabled \
                             (metrics.backend), so no LLM metrics are exported"
                                .to_string(),
                        );
                    }
                }
                n if SECTION_ONLY_CALLBACKS.contains(&n) => section_only.push(name.clone()),
                _ => unknown.push(name.clone()),
            }
        }
        if !unknown.is_empty() {
            warnings.push(format!(
                "litellm_settings callbacks not supported by ultrallm and ignored: {}. \
                 Supported: {}",
                unknown.join(", "),
                SUPPORTED_CALLBACKS.join(", ")
            ));
        }
        if !section_only.is_empty() {
            warnings.push(format!(
                "litellm_settings callbacks ignored: {}. Configure them in ultrallm's \
                 `callbacks:` section instead (see docs/TELEMETRY.md)",
                section_only.join(", ")
            ));
        }

        let pick = |names: &[String]| -> Vec<Arc<dyn EventSink>> {
            names.iter().filter_map(|n| built.get(n).cloned()).collect()
        };
        let settings = config.litellm_settings.as_ref();
        Self {
            success: pick(&lists.success),
            failure: pick(&lists.failure),
            metrics,
            database,
            key_aliases: DashMap::new(),
            message_logging: !settings
                .and_then(|s| s.turn_off_message_logging)
                .unwrap_or(false),
            redact_user_info: settings
                .and_then(|s| s.redact_user_api_key_info)
                .unwrap_or(false),
            warnings,
        }
    }

    /// Startup warnings (unknown callback names, missing credentials, ...).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Names of the callbacks that receive successful requests.
    pub fn success_callbacks(&self) -> Vec<String> {
        self.success.iter().map(|s| s.name().to_string()).collect()
    }

    /// Names of the callbacks that receive failed requests.
    pub fn failure_callbacks(&self) -> Vec<String> {
        self.failure.iter().map(|s| s.name().to_string()).collect()
    }

    fn is_noop(&self) -> bool {
        self.metrics.is_none() && self.success.is_empty() && self.failure.is_empty()
    }

    async fn key_alias(&self, id: Uuid) -> Option<String> {
        if let Some(a) = self.key_aliases.get(&id) {
            return Some(a.clone());
        }
        let db = self.database.as_ref()?;
        match db.api_keys().find_by_id(id).await {
            Ok(Some(key)) => {
                // Bounded by the number of keys; an entry is never evicted, so a renamed
                // key keeps its old alias until restart.
                self.key_aliases.insert(id, key.key_name.clone());
                Some(key.key_name)
            }
            _ => None,
        }
    }

    /// Record a finished request: metrics, then success or failure callbacks.
    pub async fn emit(&self, mut ev: RequestEvent) {
        if self.is_noop() {
            return;
        }
        if ev.api_key_alias.is_none() {
            if let Some(id) = ev.api_key_id {
                ev.api_key_alias = self.key_alias(id).await;
            }
        }
        if let Some(m) = &self.metrics {
            m.record_request(&ev);
        }
        let sinks = if ev.is_failure() {
            &self.failure
        } else {
            &self.success
        };
        if sinks.is_empty() {
            return;
        }
        if !self.message_logging {
            ev.input = None;
            ev.output = None;
        }
        if self.redact_user_info {
            ev.user_id = None;
            ev.api_key_id = None;
            ev.api_key_alias = None;
            ev.team_id = None;
        }
        for sink in sinks {
            sink.export(&ev).await;
        }
    }

    /// Record one call to a deployment (each retry and fallback attempt counts).
    pub fn record_deployment_call(&self, requested_model: &str, provider: &str, success: bool) {
        if let Some(m) = &self.metrics {
            m.record_deployment_call(requested_model, provider, success);
        }
    }

    /// Wrap one provider call so its outcome is counted in the deployment metrics.
    pub fn observe_attempt<T, Fut>(
        self: &Arc<Self>,
        requested_model: &str,
        provider: &str,
        fut: Fut,
    ) -> impl Future<Output = anyhow::Result<T>>
    where
        Fut: Future<Output = anyhow::Result<T>>,
    {
        let hub = self.clone();
        let model = requested_model.to_string();
        let provider = provider.to_string();
        async move {
            let result = fut.await;
            hub.record_deployment_call(&model, &provider, result.is_ok());
            result
        }
    }
}

enum LangfuseSetup {
    Start(Arc<dyn EventSink>),
    AlreadyBySection,
    Missing(String),
}

/// Langfuse from the LiteLLM env vars (`LANGFUSE_PUBLIC_KEY`, `LANGFUSE_SECRET_KEY`,
/// `LANGFUSE_HOST` or `LANGFUSE_BASE_URL`, `LANGFUSE_FLUSH_INTERVAL` in seconds), with
/// keys from a `callbacks.langfuse` section taking precedence.
fn langfuse_from(config: &ProxyConfig, env: &dyn Fn(&str) -> Option<String>) -> LangfuseSetup {
    let section = config.callbacks.as_ref().and_then(|c| c.langfuse.as_ref());
    if section.map(|s| s.enabled).unwrap_or(false) {
        return LangfuseSetup::AlreadyBySection;
    }
    let get = |k: &str| env(k).filter(|v| !v.trim().is_empty());
    let public_key = section
        .and_then(|s| s.public_key.clone())
        .or_else(|| get("LANGFUSE_PUBLIC_KEY"));
    let secret_key = section
        .and_then(|s| s.secret_key.clone())
        .or_else(|| get("LANGFUSE_SECRET_KEY"));
    let (Some(public_key), Some(secret_key)) = (public_key, secret_key) else {
        return LangfuseSetup::Missing(
            "langfuse callback not started: set LANGFUSE_PUBLIC_KEY and LANGFUSE_SECRET_KEY"
                .to_string(),
        );
    };
    let host = section
        .and_then(|s| s.host.clone())
        .or_else(|| get("LANGFUSE_HOST"))
        .or_else(|| get("LANGFUSE_BASE_URL"))
        .map(|h| {
            let h = h.trim().trim_end_matches('/').to_string();
            if h.starts_with("http://") || h.starts_with("https://") {
                h
            } else {
                format!("http://{h}")
            }
        });
    let flush_ms = section
        .and_then(|s| s.flush_interval_ms)
        .or_else(|| {
            get("LANGFUSE_FLUSH_INTERVAL")
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|s| *s > 0)
                .map(|s| s * 1000)
        })
        .unwrap_or(5000);
    let batch = section.and_then(|s| s.batch_size).unwrap_or(100);
    tracing::info!(
        host = host.as_deref().unwrap_or("https://cloud.langfuse.com"),
        "langfuse callback: sending traces to the Langfuse ingestion API"
    );
    LangfuseSetup::Start(Arc::new(LangfuseCallback::new(
        public_key, secret_key, host, batch, flush_ms,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(yaml_settings: &str) -> ProxyConfig {
        let mut c = ProxyConfig::default_dev();
        let settings: crate::proxy::config::LiteLLMSettings =
            serde_saphyr::from_str(yaml_settings).expect("settings yaml");
        c.litellm_settings = Some(settings);
        c
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn lists_merge_and_dedupe() {
        let c = config(
            "success_callback: [\"OTEL\", \"langfuse\"]\nfailure_callback: [\"lmstore\"]\ncallbacks: [\"otel\", \"prometheus\"]\n",
        );
        let l = CallbackLists::from_config(&c);
        assert_eq!(l.success, vec!["otel", "langfuse", "prometheus"]);
        assert_eq!(l.failure, vec!["lmstore", "otel", "prometheus"]);
    }

    #[tokio::test]
    async fn unknown_names_give_one_warning() {
        let c = config("success_callback: [\"helicone\", \"prometheus\"]\nfailure_callback: [\"sentry\", \"lunary\"]\n");
        let registry = ::prometheus::Registry::new();
        let hub = ObservabilityHub::from_config_with_env(&c, Some(&registry), None, &no_env);
        let unknown: Vec<_> = hub
            .warnings()
            .iter()
            .filter(|w| w.contains("not supported"))
            .collect();
        assert_eq!(unknown.len(), 1, "{:?}", hub.warnings());
        assert!(unknown[0].contains("helicone") && unknown[0].contains("lunary"));
        assert!(hub
            .warnings()
            .iter()
            .any(|w| w.contains("sentry") && w.contains("callbacks:")));
        assert!(hub.success_callbacks().is_empty());
    }

    #[tokio::test]
    async fn langfuse_without_keys_warns_and_is_not_started() {
        let c = config("success_callback: [\"langfuse\"]\n");
        let hub = ObservabilityHub::from_config_with_env(&c, None, None, &no_env);
        assert!(hub.success_callbacks().is_empty());
        assert!(hub
            .warnings()
            .iter()
            .any(|w| w.contains("LANGFUSE_PUBLIC_KEY")));
    }

    #[tokio::test]
    async fn success_and_failure_sinks_are_separate() {
        let c = config("success_callback: [\"otel\"]\nfailure_callback: [\"lmstore\"]\n");
        let hub = ObservabilityHub::from_config_with_env(&c, None, None, &no_env);
        assert_eq!(hub.success_callbacks(), vec!["otel"]);
        assert_eq!(hub.failure_callbacks(), vec!["lmstore"]);
    }

    struct Recording(std::sync::Mutex<Vec<RequestEvent>>);

    #[async_trait]
    impl EventSink for Recording {
        fn name(&self) -> &str {
            "recording"
        }
        async fn export(&self, event: &RequestEvent) {
            self.0.lock().unwrap().push(event.clone());
        }
    }

    #[tokio::test]
    async fn emit_splits_success_and_failure_and_applies_privacy_settings() {
        let ok_sink = Arc::new(Recording(Default::default()));
        let fail_sink = Arc::new(Recording(Default::default()));
        let hub = ObservabilityHub {
            success: vec![ok_sink.clone()],
            failure: vec![fail_sink.clone()],
            message_logging: false,
            redact_user_info: true,
            ..Default::default()
        };
        let mut ok = RequestEvent::new(Operation::Chat, "/v1/chat/completions", "m")
            .with_input(serde_json::json!([{"role": "user", "content": "secret"}]));
        ok.user_id = Some("u1".into());
        ok.team_id = Some("t1".into());
        ok.api_key_alias = Some("k1".into());
        hub.emit(ok).await;
        let mut failed = RequestEvent::new(Operation::Chat, "/v1/chat/completions", "m");
        failed.status_code = 502;
        failed.error = Some("upstream".into());
        hub.emit(failed).await;

        let got = ok_sink.0.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert!(
            got[0].input.is_none(),
            "turn_off_message_logging drops input"
        );
        assert!(got[0].user_id.is_none() && got[0].team_id.is_none());
        assert!(got[0].api_key_alias.is_none());
        let got = fail_sink.0.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].error_type(), "BadGatewayError");
    }

    #[test]
    fn event_from_log_and_response() {
        let log = RequestLog {
            id: Uuid::new_v4(),
            user_id: None,
            api_key_id: None,
            model: "gpt-x".into(),
            provider: "openai".into(),
            endpoint: "/v1/chat/completions".into(),
            method: "POST".into(),
            status_code: 429,
            request_body: None,
            response_body: None,
            error_message: Some("rate limited".into()),
            latency_ms: 1500,
            input_tokens: Some(3),
            output_tokens: None,
            cost: None,
            created_at: chrono::Utc::now(),
        };
        let ev = RequestEvent::from_log(&log, Operation::Chat);
        assert_eq!(ev.latency_ms(), 1500);
        assert!(ev.is_failure());
        assert_eq!(ev.error_type(), "RateLimitError");
        let ev = ev.with_response(&serde_json::json!({
            "id": "c1", "model": "gpt-x-2024",
            "choices": [{"message": {"role": "assistant", "content": "hi"}, "finish_reason": "stop"}]
        }));
        assert_eq!(ev.response_model.as_deref(), Some("gpt-x-2024"));
        assert_eq!(ev.finish_reasons, vec!["stop"]);
        assert_eq!(ev.output.as_ref().unwrap()["content"], "hi");
    }
}
