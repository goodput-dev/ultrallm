//! LiteLLM-compatible Prometheus metrics for LLM requests.
//!
//! Metric names follow LiteLLM's `litellm_*` names so existing dashboards and alerts keep
//! working. Labels are a bounded subset of LiteLLM's: model names come from the config,
//! `team` is a team id and `api_key_alias` is a key's name (both bounded by the number of
//! teams and keys). No per-request or per-user labels are used.

use prometheus::{CounterVec, HistogramOpts, HistogramVec, IntCounterVec, Opts, Registry};

use super::RequestEvent;

/// Labels shared by the request, token, spend and latency metrics.
const REQUEST_LABELS: &[&str] = &["model", "requested_model", "team", "api_key_alias"];
/// Labels for the per-deployment metrics.
/// Labels for the per-deployment metrics. ultrallm's router does not expose which
/// deployment a failed attempt used, so deployments are identified by provider.
const DEPLOYMENT_LABELS: &[&str] = &["requested_model", "api_provider"];

/// Latency buckets in seconds (LiteLLM uses seconds for its latency histograms).
const LATENCY_BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0,
];

/// The registered metric families.
pub struct LlmMetrics {
    total_requests: IntCounterVec,
    failed_requests: IntCounterVec,
    input_tokens: IntCounterVec,
    output_tokens: IntCounterVec,
    total_tokens: IntCounterVec,
    spend: CounterVec,
    total_latency: HistogramVec,
    ttft: HistogramVec,
    deployment_total: IntCounterVec,
    deployment_success: IntCounterVec,
    deployment_failure: IntCounterVec,
}

impl LlmMetrics {
    /// Create the metric families and register them in `registry`.
    pub fn register(registry: &Registry) -> prometheus::Result<Self> {
        let counter =
            |name: &str, help: &str, labels: &[&str]| -> prometheus::Result<IntCounterVec> {
                let c = IntCounterVec::new(Opts::new(name, help), labels)?;
                registry.register(Box::new(c.clone()))?;
                Ok(c)
            };
        let histogram =
            |name: &str, help: &str, labels: &[&str]| -> prometheus::Result<HistogramVec> {
                let h = HistogramVec::new(
                    HistogramOpts::new(name, help).buckets(LATENCY_BUCKETS.to_vec()),
                    labels,
                )?;
                registry.register(Box::new(h.clone()))?;
                Ok(h)
            };
        let spend = CounterVec::new(
            Opts::new(
                "litellm_spend_metric",
                "Total spend on LLM requests, in USD (list-price estimate)",
            ),
            REQUEST_LABELS,
        )?;
        registry.register(Box::new(spend.clone()))?;

        Ok(Self {
            total_requests: counter(
                "litellm_proxy_total_requests_metric",
                "Total LLM requests handled by the proxy, by status code",
                &["requested_model", "team", "api_key_alias", "status_code"],
            )?,
            failed_requests: counter(
                "litellm_proxy_failed_requests_metric",
                "LLM requests that did not return a success response to the client",
                &[
                    "requested_model",
                    "team",
                    "api_key_alias",
                    "exception_status",
                    "exception_class",
                ],
            )?,
            input_tokens: counter(
                "litellm_input_tokens_metric",
                "Input (prompt) tokens",
                REQUEST_LABELS,
            )?,
            output_tokens: counter(
                "litellm_output_tokens_metric",
                "Output (completion) tokens",
                REQUEST_LABELS,
            )?,
            total_tokens: counter(
                "litellm_total_tokens_metric",
                "Input plus output tokens",
                REQUEST_LABELS,
            )?,
            spend,
            total_latency: histogram(
                "litellm_request_total_latency_metric",
                "Total request latency through the proxy, in seconds",
                REQUEST_LABELS,
            )?,
            ttft: histogram(
                "litellm_llm_api_time_to_first_token_metric",
                "Time to first streamed chunk, in seconds (streaming requests only)",
                &["model", "requested_model"],
            )?,
            deployment_total: counter(
                "litellm_deployment_total_requests",
                "Calls made to a deployment, including retries and fallbacks",
                DEPLOYMENT_LABELS,
            )?,
            deployment_success: counter(
                "litellm_deployment_success_responses",
                "Successful calls to a deployment",
                DEPLOYMENT_LABELS,
            )?,
            deployment_failure: counter(
                "litellm_deployment_failure_responses",
                "Failed calls to a deployment, including ones later retried",
                DEPLOYMENT_LABELS,
            )?,
        })
    }

    /// Record a completed request.
    pub fn record_request(&self, ev: &RequestEvent) {
        let model = ev
            .response_model
            .as_deref()
            .unwrap_or(ev.requested_model.as_str());
        let team = ev.team_id.as_deref().unwrap_or("");
        let alias = ev.api_key_alias.as_deref().unwrap_or("");
        let requested = ev.requested_model.as_str();
        let status = ev.status_code.to_string();
        let status = status.as_str();

        self.total_requests
            .with_label_values(&[requested, team, alias, status])
            .inc();

        if ev.is_failure() {
            let error_type = ev.error_type();
            self.failed_requests
                .with_label_values(&[requested, team, alias, status, error_type.as_str()])
                .inc();
        }

        let labels = [model, requested, team, alias];
        let input = ev.input_tokens.unwrap_or(0);
        let output = ev.output_tokens.unwrap_or(0);
        if input > 0 {
            self.input_tokens.with_label_values(&labels).inc_by(input);
        }
        if output > 0 {
            self.output_tokens.with_label_values(&labels).inc_by(output);
        }
        if input + output > 0 {
            self.total_tokens
                .with_label_values(&labels)
                .inc_by(input + output);
        }
        if let Some(cost) = ev.cost_usd.filter(|c| c.is_finite() && *c > 0.0) {
            self.spend.with_label_values(&labels).inc_by(cost);
        }
        self.total_latency
            .with_label_values(&labels)
            .observe(ev.latency_ms() as f64 / 1000.0);
        if let Some(ttft) = ev.ttft {
            self.ttft
                .with_label_values(&[model, requested])
                .observe(ttft.as_secs_f64());
        }
    }

    /// Record one call to a deployment (one attempt of a request).
    pub fn record_deployment_call(&self, requested_model: &str, api_provider: &str, success: bool) {
        let labels = [requested_model, api_provider];
        self.deployment_total.with_label_values(&labels).inc();
        if success {
            self.deployment_success.with_label_values(&labels).inc();
        } else {
            self.deployment_failure.with_label_values(&labels).inc();
        }
    }
}
