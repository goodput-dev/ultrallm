//! Model routing and load balancing, with LiteLLM's router semantics:
//! routing strategies, per-deployment `rpm`/`tpm` and `order`, tag routing, wildcard
//! deployments, retries per error kind, cooldowns and fallbacks (including
//! context-window and content-policy fallbacks).
#![allow(dead_code)]

use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::providers::registry::ProviderConfig;
use crate::providers::registry::ProviderRegistry;
use crate::providers::ProviderTrait;
use crate::proxy::config::{ModelConfig, RouterSettings};
use crate::proxy::cost::CostService;

pub mod affinity;
pub mod deployments;
pub mod health;
pub mod semantic;
pub mod strategy;
pub mod tags;

pub use deployments::{DeploymentLoad, DeploymentTracker, ErrorKind};
pub use health::{HealthChecker, ProviderHealth};
pub use semantic::{AutoRouter, AutoRouters, MatchMethod, RouteMatch};
pub use strategy::{
    ComplexityLevel, ExtendedRouteContext, Intent, IntentClassification, RoutingStrategy,
};

/// Per-request routing inputs beyond the model name.
#[derive(Debug, Clone, Default)]
pub struct RouteOptions {
    /// Request tags (body `tags` / `metadata.tags`, `x-litellm-tags` / `x-ultrallm-tags`),
    /// applied when `router_settings.enable_tag_filtering` is on (see [`tags`]).
    pub tags: Vec<String>,
    /// Fallback model groups for this request (an auto-router route's pool after its
    /// first model). Tried in order on 429s, timeouts and 5xx, before the requested
    /// group's own configured `fallbacks`.
    pub fallbacks: Vec<String>,
    /// The auto-router's decision, kept with a session pin.
    pub route: Option<RouteMatch>,
    /// The request's session, when it sent `X-Model-Affinity` / `X-Session-Id` (see
    /// [`affinity`]). A successful request pins the deployment that served it.
    pub session: Option<affinity::Session>,
}

/// Callback metadata describing the routing decision: the auto-router's
/// (`ultrallm_route`, ...) and session affinity's (`ultrallm_affinity`).
pub fn callback_metadata(
    matched: Option<&RouteMatch>,
    options: &RouteOptions,
) -> HashMap<String, serde_json::Value> {
    let mut m = matched
        .map(RouteMatch::callback_metadata)
        .unwrap_or_default();
    if let Some(a) = options.affinity() {
        m.insert("ultrallm_affinity".to_string(), serde_json::Value::from(a));
    }
    m
}

impl RouteOptions {
    /// What session affinity did (`pinned`, `new`, `repicked`), if the request named a
    /// session.
    pub fn affinity(&self) -> Option<&'static str> {
        self.session.as_ref().map(|s| s.outcome.as_str())
    }
}

/// Router for handling model selection and request routing
pub struct ModelRouter {
    /// Available model configurations
    models: Vec<ModelConfig>,

    /// Index for O(1) model lookup: model_name -> indices into `models` vector
    model_index: HashMap<String, Vec<usize>>,

    /// Indices of wildcard deployments (`model_name` containing `*`), in config order
    wildcard_indices: Vec<usize>,

    /// Router settings
    settings: RouterSettings,

    /// Strategy name as configured (LiteLLM names are handled in `pick`)
    strategy_name: String,

    /// Routing strategy for ultrallm's own strategy names (round_robin, adaptive, ...)
    strategy: Arc<dyn RoutingStrategy>,

    /// Latency observations shared with the latency-aware ultrallm strategies
    latency_tracker: Arc<strategy::LatencyTracker>,

    /// Per-deployment load, failures and cooldowns
    tracker: DeploymentTracker,

    /// Health statistics for `/health/deployments`
    health_checker: Arc<HealthChecker>,

    /// Cost service for cost-based routing
    cost_service: Option<Arc<CostService>>,

    /// Provider registry for creating provider instances
    provider_registry: Arc<ProviderRegistry>,

    /// Model group aliases (resolved at lookup time)
    model_aliases: HashMap<String, String>,

    /// Content policy fallbacks (when content is blocked, try these)
    content_policy_fallbacks: HashMap<String, Vec<String>>,

    /// Context window fallbacks (when context exceeds limit, try these)
    context_window_fallbacks: HashMap<String, Vec<String>>,

    /// Session pins (`None` when `session_affinity.enabled: false`)
    affinity: Option<affinity::AffinityStore>,
}

/// LiteLLM's default `cooldown_time` in seconds.
const DEFAULT_COOLDOWN_SECS: u64 = 5;
/// LiteLLM's default `allowed_fails` per minute before a cooldown.
const DEFAULT_ALLOWED_FAILS: u32 = 3;
/// Retries after the first attempt when `num_retries` is not configured.
const DEFAULT_NUM_RETRIES: u32 = 2;
/// LiteLLM's default `max_fallbacks`.
const DEFAULT_MAX_FALLBACKS: usize = 5;

/// Routing-strategy names handled by the router itself, with LiteLLM's semantics.
fn is_litellm_strategy(name: &str) -> bool {
    matches!(
        name,
        "simple-shuffle"
            | "shuffle"
            | "random"
            | "least-busy"
            | "usage-based-routing"
            | "usage-based-routing-v2"
            | "latency-based-routing"
    )
}

/// Error returned when no deployment of a model group can take the request right now.
/// Classified as a rate limit, so the client gets a 429 (as with LiteLLM).
#[derive(Debug)]
pub struct NoDeploymentAvailable {
    pub model: String,
    pub reason: String,
}

impl std::fmt::Display for NoDeploymentAvailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "No deployments available for model '{}': {} (status 429)",
            self.model, self.reason
        )
    }
}

impl std::error::Error for NoDeploymentAvailable {}

impl ModelRouter {
    /// Create a new model router
    pub fn new(
        models: Vec<ModelConfig>,
        settings: RouterSettings,
        cost_service: Option<Arc<CostService>>,
    ) -> Self {
        Self::with_registry(models, settings, cost_service, None)
    }

    /// Create a new model router with a custom provider registry
    pub fn with_registry(
        models: Vec<ModelConfig>,
        settings: RouterSettings,
        cost_service: Option<Arc<CostService>>,
        provider_registry: Option<Arc<ProviderRegistry>>,
    ) -> Self {
        // Auto-router entries are resolved before routing (see `semantic`); they are not
        // deployments.
        let models: Vec<ModelConfig> = models
            .into_iter()
            .filter(|m| !semantic::is_auto_router(m))
            .collect();
        // LiteLLM's default strategy is simple-shuffle.
        let strategy_name = settings
            .routing_strategy
            .clone()
            .unwrap_or_else(|| "simple-shuffle".to_string());
        let latency_tracker = Arc::new(strategy::LatencyTracker::new());
        let legacy_name = match strategy_name.as_str() {
            "cost-based-routing" => "lowest_cost",
            other => other,
        };
        let strategy = if is_litellm_strategy(&strategy_name) {
            Arc::new(strategy::SimpleStrategy) as Arc<dyn RoutingStrategy>
        } else {
            strategy::create_strategy_with_tracker(
                legacy_name,
                cost_service.clone(),
                Some(latency_tracker.clone()),
            )
        };

        let health_checker = Arc::new(HealthChecker::with_config(
            settings.cooldown_time.unwrap_or(DEFAULT_COOLDOWN_SECS),
            settings.allowed_fails.unwrap_or(DEFAULT_ALLOWED_FAILS),
        ));

        let provider_registry =
            provider_registry.unwrap_or_else(|| Arc::new(ProviderRegistry::with_defaults()));

        let model_aliases = settings.model_group_alias.clone().unwrap_or_default();
        let content_policy_fallbacks = settings
            .content_policy_fallbacks
            .clone()
            .unwrap_or_default();
        let context_window_fallbacks = settings
            .context_window_fallbacks
            .clone()
            .unwrap_or_default();

        let mut model_index: HashMap<String, Vec<usize>> = HashMap::new();
        let mut wildcard_indices = Vec::new();
        for (idx, model) in models.iter().enumerate() {
            if model.model_name.contains('*') {
                wildcard_indices.push(idx);
            } else {
                model_index
                    .entry(model.model_name.clone())
                    .or_default()
                    .push(idx);
            }
        }

        let affinity_settings = settings.session_affinity.clone().unwrap_or_default();
        let affinity = affinity_settings
            .enabled
            .then(|| affinity::AffinityStore::new(affinity_settings));

        Self {
            affinity,
            models,
            model_index,
            wildcard_indices,
            settings,
            strategy_name,
            strategy,
            latency_tracker,
            tracker: DeploymentTracker::new(),
            health_checker,
            cost_service,
            provider_registry,
            model_aliases,
            content_policy_fallbacks,
            context_window_fallbacks,
        }
    }

    /// Route a request to an appropriate model deployment
    pub async fn route_request(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteResult> {
        self.route_with(model_name, input_tokens, None, &HashSet::new(), None)
            .await
    }

    /// Route a request with optional tag filtering (see [`tags::filter_by_tags`]).
    pub async fn route_request_with_tags(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
        request_tags: Option<&[String]>,
    ) -> Result<RouteResult> {
        self.route_with(
            model_name,
            input_tokens,
            request_tags,
            &HashSet::new(),
            None,
        )
        .await
    }

    /// Pick a deployment of `model_name`, skipping `exclude` (deployments already tried
    /// for this request) when others are available.
    async fn route_with(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
        request_tags: Option<&[String]>,
        exclude: &HashSet<String>,
        preferred: Option<&str>,
    ) -> Result<RouteResult> {
        let group = self.resolve_model_alias(model_name);
        let mut candidates = self.find_model_deployments_owned(&group);
        if candidates.is_empty() {
            anyhow::bail!(crate::providers::error::ProviderError::ModelNotFound(
                format!("Model '{}' not found in configuration", model_name)
            ));
        }
        let group_size = candidates.len();

        if self.settings.enable_tag_filtering.unwrap_or(false) {
            let match_any = self.settings.tag_filtering_match_any.unwrap_or(true);
            candidates = tags::filter_by_tags(candidates, request_tags.unwrap_or(&[]), match_any)
                .map_err(|e| NoDeploymentAvailable {
                model: group.clone(),
                reason: e.0,
            })?;
        }

        // Prefer deployments not yet tried for this request.
        let untried: Vec<ModelConfig> = candidates
            .iter()
            .filter(|d| !exclude.contains(&Self::deployment_id_of(d)))
            .cloned()
            .collect();
        if !untried.is_empty() {
            candidates = untried;
        }

        // Cooldowns.
        let available: Vec<ModelConfig> = candidates
            .iter()
            .filter(|d| !self.tracker.in_cooldown(&Self::deployment_id_of(d)))
            .cloned()
            .collect();
        if available.is_empty() {
            return Err(NoDeploymentAvailable {
                model: group.clone(),
                reason: format!(
                    "all {} deployment(s) are cooling down after failures",
                    candidates.len()
                ),
            }
            .into());
        }

        // Per-deployment rpm / tpm for the current minute.
        let est = u64::from(input_tokens.unwrap_or(0));
        let under_limits: Vec<ModelConfig> = available
            .iter()
            .filter(|d| {
                let load = self.tracker.load(&Self::deployment_id_of(d));
                let rpm = d.litellm_params.rpm.or(d.rpm);
                let tpm = d.litellm_params.tpm.or(d.tpm);
                rpm.is_none_or(|r| load.requests_this_minute < u64::from(r))
                    && tpm.is_none_or(|t| load.tokens_this_minute + est <= u64::from(t))
            })
            .cloned()
            .collect();
        if under_limits.is_empty() {
            return Err(NoDeploymentAvailable {
                model: group.clone(),
                reason: format!(
                    "all {} deployment(s) are at their rpm/tpm limit for this minute",
                    available.len()
                ),
            }
            .into());
        }

        // `order`: only the deployments with the lowest order value are eligible.
        let min_order = under_limits
            .iter()
            .filter_map(|d| d.litellm_params.order)
            .min();
        let eligible: Vec<ModelConfig> = match min_order {
            Some(min) => under_limits
                .into_iter()
                .filter(|d| d.litellm_params.order.unwrap_or(i32::MAX) == min)
                .collect(),
            None => under_limits,
        };

        // A session's pinned deployment, while it can take the request.
        let pinned = preferred.and_then(|id| {
            eligible
                .iter()
                .find(|d| Self::deployment_id_of(d) == id)
                .cloned()
        });
        let chosen = match pinned {
            Some(d) => d,
            None => self.pick(&eligible, &group, input_tokens).await?,
        };
        let deployment_id = Self::deployment_id_of(&chosen);
        let provider_config = self.create_provider_config(&chosen);
        let provider = self
            .provider_registry
            .create_provider(&provider_config)
            .context("Failed to create provider")?;
        let estimated_cost = None;

        Ok(RouteResult {
            provider,
            deployment: chosen,
            deployment_id,
            estimated_cost,
            model_group: group,
            group_size,
            attempted_retries: 0,
            attempted_fallbacks: 0,
        })
    }

    /// Choose one deployment with the configured strategy.
    async fn pick(
        &self,
        eligible: &[ModelConfig],
        group: &str,
        input_tokens: Option<u32>,
    ) -> Result<ModelConfig> {
        if eligible.len() == 1 {
            return Ok(eligible[0].clone());
        }
        let loads: Vec<_> = eligible
            .iter()
            .map(|d| self.tracker.load(&Self::deployment_id_of(d)))
            .collect();
        let random_min = |scores: Vec<f64>| -> usize {
            let best = scores.iter().cloned().fold(f64::INFINITY, f64::min);
            let ties: Vec<usize> = (0..scores.len()).filter(|&i| scores[i] <= best).collect();
            ties[rand::random::<usize>() % ties.len()]
        };
        let idx = match self.strategy_name.as_str() {
            "simple-shuffle" | "shuffle" | "random" => weighted_shuffle(eligible),
            "least-busy" => random_min(loads.iter().map(|l| l.in_flight as f64).collect()),
            "usage-based-routing" | "usage-based-routing-v2" => {
                random_min(loads.iter().map(|l| l.tokens_this_minute as f64).collect())
            }
            // Deployments with no latency data yet are tried first.
            "latency-based-routing" => {
                random_min(loads.iter().map(|l| l.latency_ms.unwrap_or(0.0)).collect())
            }
            _ => {
                let refs: Vec<&ModelConfig> = eligible.iter().collect();
                let decision = self
                    .strategy
                    .select_deployment(&refs, group, input_tokens)
                    .await?;
                return Ok(decision.deployment.clone());
            }
        };
        Ok(eligible[idx].clone())
    }

    /// Retries allowed after the first attempt for an error kind: LiteLLM's per-exception
    /// `retry_policy` count if set, else `num_retries`.
    fn retries_for(&self, kind: ErrorKind) -> u32 {
        let policy = self.settings.retry_policy.as_ref();
        let per_kind = policy.and_then(|p| match kind {
            ErrorKind::BadRequest => p.bad_request_error_retries,
            ErrorKind::Authentication | ErrorKind::NotFound => p.authentication_error_retries,
            ErrorKind::Timeout => p.timeout_error_retries,
            ErrorKind::RateLimit => p.rate_limit_error_retries,
            ErrorKind::ContentPolicyViolation => p.content_policy_violation_error_retries,
            ErrorKind::InternalServer => p.internal_server_error_retries,
            ErrorKind::ContextWindowExceeded => None,
        });
        if let Some(n) = per_kind {
            return n;
        }
        if !kind.is_retryable() {
            return 0;
        }
        self.settings
            .num_retries
            .or_else(|| {
                policy
                    .and_then(|p| p.max_retries)
                    .map(|m| m.saturating_sub(1))
            })
            .unwrap_or(DEFAULT_NUM_RETRIES)
    }

    fn backoff(&self, retry: u32, err: &anyhow::Error) -> Duration {
        use crate::providers::error::ProviderError;
        let policy = self.settings.retry_policy.as_ref();
        let max = Duration::from_secs(policy.and_then(|p| p.max_backoff).unwrap_or(10));
        if let Some(ProviderError::RateLimited {
            retry_after: Some(secs),
            ..
        }) = err.downcast_ref::<ProviderError>()
        {
            return Duration::from_secs(*secs).min(max);
        }
        let base = policy
            .and_then(|p| p.backoff_factor)
            .unwrap_or(0.5)
            .max(0.0);
        Duration::from_secs_f64(base * 2f64.powi(retry.saturating_sub(1) as i32)).min(max)
    }

    /// Fallback model groups for an error, in order. `extra` (the request's own
    /// fallbacks) come first for errors that use the general `fallbacks` list.
    fn fallbacks_for(&self, group: &str, kind: ErrorKind, extra: &[String]) -> Vec<String> {
        let list = match kind {
            ErrorKind::ContextWindowExceeded => self.context_window_fallbacks.get(group).cloned(),
            ErrorKind::ContentPolicyViolation => self.content_policy_fallbacks.get(group).cloned(),
            // The same request would be refused by any model.
            ErrorKind::BadRequest => None,
            _ => {
                let mut chain = extra.to_vec();
                for m in self.get_fallback_chain(group) {
                    if !chain.contains(&m) {
                        chain.push(m);
                    }
                }
                Some(chain)
            }
        };
        let max = self.settings.max_fallbacks.unwrap_or(DEFAULT_MAX_FALLBACKS);
        list.unwrap_or_default()
            .into_iter()
            .filter(|m| m != group)
            .take(max)
            .collect()
    }

    /// Execute a request with retries, cooldowns and fallbacks, with LiteLLM's semantics:
    ///
    /// - retryable errors (429, timeouts, 5xx) are retried `num_retries` times (or the
    ///   per-exception count in `retry_policy`), preferring a deployment not tried yet;
    /// - other errors are not retried;
    /// - a deployment is cooled down for `cooldown_time` after a 429/401/404/408, or after
    ///   more than `allowed_fails` failures in a minute (not when it's the group's only one);
    /// - when the group is exhausted, a context-window error tries
    ///   `context_window_fallbacks`, a content-policy error `content_policy_fallbacks`, and
    ///   any other non-400 error `fallbacks` (or `default_fallbacks`).
    pub async fn execute_with_retries<F, Fut, T>(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
        request_fn: F,
    ) -> Result<(T, RouteResult)>
    where
        F: Fn(Arc<dyn ProviderTrait>) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        self.execute_with_options(
            model_name,
            input_tokens,
            &RouteOptions::default(),
            request_fn,
        )
        .await
    }

    /// [`Self::execute_with_retries`] with per-request [`RouteOptions`] (tags, ...).
    pub async fn execute_with_options<F, Fut, T>(
        &self,
        model_name: &str,
        input_tokens: Option<u32>,
        options: &RouteOptions,
        request_fn: F,
    ) -> Result<(T, RouteResult)>
    where
        F: Fn(Arc<dyn ProviderTrait>) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let request_tags = Some(options.tags.as_slice());
        let preferred = options
            .session
            .as_ref()
            .and_then(|s| s.preferred_deployment.as_deref());
        let original_group = self.resolve_model_alias(model_name);
        let mut groups: Vec<String> = vec![original_group.clone()];
        let mut fallback_list: Option<Vec<String>> = None;
        let mut total_retries = 0u32;
        let mut group_idx = 0usize;
        let cooldown = if self.settings.disable_cooldowns.unwrap_or(false) {
            Duration::ZERO
        } else {
            Duration::from_secs(self.settings.cooldown_time.unwrap_or(DEFAULT_COOLDOWN_SECS))
        };
        let allowed_fails = self.settings.allowed_fails.unwrap_or(DEFAULT_ALLOWED_FAILS);

        let last_error: anyhow::Error = loop {
            let group = groups[group_idx].clone();
            let mut exclude = HashSet::new();
            let mut retries = 0u32;
            let (err, kind) = loop {
                let mut route = match self
                    .route_with(
                        &group,
                        input_tokens,
                        request_tags,
                        &exclude,
                        if group_idx == 0 { preferred } else { None },
                    )
                    .await
                {
                    Ok(r) => r,
                    Err(e) => {
                        let kind = ErrorKind::classify(&e);
                        break (e, kind);
                    }
                };
                let id = route.deployment_id.clone();
                let guard = self
                    .tracker
                    .start(&id, u64::from(input_tokens.unwrap_or(0)));
                let start = Instant::now();
                let timeout = route
                    .deployment
                    .litellm_params
                    .timeout
                    .or(self.settings.timeout)
                    .filter(|t| *t > 0)
                    .map(Duration::from_secs);
                let call = request_fn(route.provider.clone());
                let outcome = match timeout {
                    Some(t) => match tokio::time::timeout(t, call).await {
                        Ok(r) => r,
                        Err(_) => Err(anyhow::Error::new(
                            crate::providers::error::ProviderError::Timeout(format!(
                                "request to '{}' timed out after {}s",
                                id,
                                t.as_secs()
                            )),
                        )),
                    },
                    None => call.await,
                };
                drop(guard);
                let latency = start.elapsed();
                match outcome {
                    Ok(result) => {
                        self.tracker.record_success(&id, latency, 0);
                        self.health_checker.record_success(&id, latency).await;
                        self.latency_tracker
                            .record(&id, latency.as_secs_f64() * 1000.0, true)
                            .await;
                        tracing::info!(
                            "Request succeeded: model={}, deployment={}, retries={}, fallbacks={}, latency={:?}",
                            group, id, total_retries, group_idx, latency
                        );
                        route.attempted_retries = total_retries;
                        route.attempted_fallbacks = group_idx as u32;
                        self.pin_session(options, &route);
                        return Ok((result, route));
                    }
                    Err(e) => {
                        let kind = ErrorKind::classify(&e);
                        self.health_checker.record_failure(&id, latency).await;
                        self.latency_tracker
                            .record(&id, latency.as_secs_f64() * 1000.0, false)
                            .await;
                        if route.group_size > 1
                            && self
                                .tracker
                                .record_failure(&id, kind, allowed_fails, cooldown)
                        {
                            tracing::warn!(
                                "Deployment '{}' cooling down for {:?} after {:?}",
                                id,
                                cooldown,
                                kind
                            );
                        }
                        tracing::warn!(
                            "Request failed: model={}, deployment={}, kind={:?}, error={}",
                            group,
                            id,
                            kind,
                            e
                        );
                        if retries < self.retries_for(kind) {
                            retries += 1;
                            total_retries += 1;
                            exclude.insert(id);
                            // No wait when another deployment can take the retry.
                            let others =
                                self.find_model_deployments_owned(&group).iter().any(|d| {
                                    let did = Self::deployment_id_of(d);
                                    !exclude.contains(&did) && !self.tracker.in_cooldown(&did)
                                });
                            if !others {
                                tokio::time::sleep(self.backoff(retries, &e)).await;
                            }
                            continue;
                        }
                        break (e, kind);
                    }
                }
            };

            // Fallbacks are taken from the original model's lists, in order.
            if fallback_list.is_none() {
                let list = self.fallbacks_for(&original_group, kind, &options.fallbacks);
                if !list.is_empty() {
                    tracing::info!(
                        "Model '{}' failed ({:?}); trying fallbacks {:?}",
                        original_group,
                        kind,
                        list
                    );
                }
                groups.extend(list.iter().cloned());
                fallback_list = Some(list);
            }
            group_idx += 1;
            if group_idx >= groups.len() {
                break err;
            }
        };
        Err(last_error)
    }

    /// Pin the request's session to the deployment that served it.
    fn pin_session(&self, options: &RouteOptions, route: &RouteResult) {
        let (Some(store), Some(session)) = (&self.affinity, &options.session) else {
            return;
        };
        store.put(
            &session.key,
            affinity::Pin {
                model_group: route.model_group.clone(),
                deployment_id: route.deployment_id.clone(),
                fallbacks: options
                    .fallbacks
                    .iter()
                    .filter(|m| **m != route.model_group)
                    .cloned()
                    .collect(),
                route: options.route.clone(),
            },
        );
    }

    /// Session pins, unless `session_affinity.enabled: false`.
    pub fn affinity(&self) -> Option<&affinity::AffinityStore> {
        self.affinity.as_ref()
    }

    /// Deployments serving `model_name`: exact matches, else the first wildcard
    /// deployment pattern that matches (with `*` in `litellm_params.model` replaced by the
    /// matched part, as LiteLLM does for `model_name: "openai/*"` or `"*"`).
    fn find_model_deployments_owned(&self, model_name: &str) -> Vec<ModelConfig> {
        if let Some(indices) = self.model_index.get(model_name) {
            return indices.iter().map(|&i| self.models[i].clone()).collect();
        }
        let mut matched = Vec::new();
        let mut matched_pattern: Option<&str> = None;
        for &i in &self.wildcard_indices {
            let d = &self.models[i];
            if matched_pattern.is_some_and(|p| p != d.model_name) {
                continue;
            }
            if let Some(captured) = wildcard_capture(&d.model_name, model_name) {
                let mut concrete = d.clone();
                concrete.model_name = model_name.to_string();
                if concrete.litellm_params.model.contains('*') {
                    concrete.litellm_params.model =
                        concrete.litellm_params.model.replacen('*', &captured, 1);
                }
                if concrete
                    .model_info
                    .as_ref()
                    .and_then(|i| i.id.as_ref())
                    .is_none()
                {
                    // Distinct id per concrete model so cooldowns don't spread across models.
                    concrete.model_info.get_or_insert_with(Default::default).id =
                        Some(format!("{}:{}", Self::deployment_id_of(d), model_name));
                }
                matched_pattern = Some(&d.model_name);
                matched.push(concrete);
            }
        }
        matched
    }

    /// Find all deployments of a model (exact names only)
    fn find_model_deployments(&self, model_name: &str) -> Vec<&ModelConfig> {
        self.model_index
            .get(model_name)
            .map(|indices| indices.iter().map(|&idx| &self.models[idx]).collect())
            .unwrap_or_default()
    }

    /// Whether `model_name` (or an alias of it) is served by any deployment, wildcards
    /// included.
    pub fn has_model(&self, model_name: &str) -> bool {
        !self
            .find_model_deployments_owned(&self.resolve_model_alias(model_name))
            .is_empty()
    }

    /// Fallback models for a model: its own `fallbacks` entry, else `default_fallbacks`.
    fn get_fallback_chain(&self, model_name: &str) -> Vec<String> {
        self.settings
            .fallbacks
            .as_ref()
            .and_then(|f| f.get(model_name))
            .cloned()
            .or_else(|| self.settings.default_fallbacks.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m != model_name)
            .collect()
    }

    /// Resolve a model alias to the actual model name
    fn resolve_model_alias(&self, model_name: &str) -> String {
        if let Some(aliased_to) = self.model_aliases.get(model_name) {
            tracing::debug!("Resolved model alias '{}' -> '{}'", model_name, aliased_to);
            aliased_to.clone()
        } else {
            model_name.to_string()
        }
    }

    /// Get content policy fallbacks for a model
    pub fn get_content_policy_fallbacks(&self, model_name: &str) -> Vec<String> {
        self.content_policy_fallbacks
            .get(model_name)
            .cloned()
            .unwrap_or_default()
    }

    /// Get context window fallbacks for a model
    pub fn get_context_window_fallbacks(&self, model_name: &str) -> Vec<String> {
        self.context_window_fallbacks
            .get(model_name)
            .cloned()
            .unwrap_or_default()
    }

    /// Check if error indicates content policy violation
    pub fn is_content_policy_error(error: &anyhow::Error) -> bool {
        let error_str = error.to_string().to_lowercase();
        error_str.contains("content_policy")
            || error_str.contains("content policy")
            || error_str.contains("flagged")
            || error_str.contains("moderation")
            || error_str.contains("content_filter")
    }

    /// Check if error indicates context window exceeded
    pub fn is_context_window_error(error: &anyhow::Error) -> bool {
        let error_str = error.to_string().to_lowercase();
        error_str.contains("context_length")
            || error_str.contains("context length")
            || error_str.contains("token limit")
            || error_str.contains("maximum context")
            || error_str.contains("too many tokens")
    }

    /// Create provider configuration from model config
    fn create_provider_config(&self, model_config: &ModelConfig) -> ProviderConfig {
        Self::provider_config_for(model_config)
    }

    /// Everything a deployment's `litellm_params` says about reaching its
    /// provider, as a [`ProviderConfig`]: typed fields for the parameters
    /// LiteLLM documents (api_version, organization, timeouts, extra_headers,
    /// aws_*, vertex_*, azure_ad_token, custom_llm_provider) and every other
    /// key as JSON in `additional_params`.
    pub fn provider_config_for(model_config: &ModelConfig) -> ProviderConfig {
        use std::time::Duration;
        let p = &model_config.litellm_params;
        let mut extra = p.additional_params.clone();
        let mut take_str = |key: &str| -> Option<String> {
            match extra.remove(key) {
                Some(serde_json::Value::String(s)) if !s.is_empty() => Some(s),
                Some(serde_json::Value::Null) | None => None,
                Some(serde_json::Value::String(_)) => None,
                Some(other) => Some(other.to_string()),
            }
        };
        let organization = take_str("organization");
        let vertex_credentials = take_str("vertex_credentials");
        let azure_ad_token = take_str("azure_ad_token");
        let custom_llm_provider = take_str("custom_llm_provider");
        let aws_bedrock_runtime_endpoint = take_str("aws_bedrock_runtime_endpoint");
        let mut extra_headers = std::collections::HashMap::new();
        for key in ["headers", "extra_headers"] {
            if let Some(serde_json::Value::Object(map)) = extra.remove(key) {
                for (k, v) in map {
                    let v = match v {
                        serde_json::Value::String(s) => s,
                        other => other.to_string(),
                    };
                    extra_headers.insert(k, v);
                }
            }
        }
        ProviderConfig {
            provider_type: String::new(), // custom_llm_provider, else the model prefix
            model: p.model.clone(),
            api_key: p.api_key.clone().filter(|k| !k.is_empty()),
            api_base: p.api_base.clone().filter(|b| !b.is_empty()),
            api_version: p.api_version.clone(),
            organization,
            timeout: p.timeout.filter(|t| *t > 0).map(Duration::from_secs),
            stream_timeout: p.stream_timeout.filter(|t| *t > 0).map(Duration::from_secs),
            extra_headers,
            aws_access_key_id: p.aws_access_key_id.clone(),
            aws_secret_access_key: p.aws_secret_access_key.clone(),
            aws_session_token: p.aws_session_token.clone(),
            aws_region_name: p.aws_region_name.clone(),
            aws_bedrock_runtime_endpoint,
            vertex_project: p.vertex_project.clone(),
            vertex_location: p.vertex_location.clone(),
            vertex_credentials,
            azure_ad_token,
            custom_llm_provider,
            additional_params: extra,
        }
    }

    /// Deployment id: `model_info.id` when set (LiteLLM), else `name:model:api_base`.
    pub fn deployment_id_of(model_config: &ModelConfig) -> String {
        if let Some(id) = model_config.model_info.as_ref().and_then(|i| i.id.as_ref()) {
            return id.clone();
        }
        format!(
            "{}:{}:{}",
            model_config.model_name,
            model_config.litellm_params.model,
            model_config
                .litellm_params
                .api_base
                .as_deref()
                .unwrap_or("default")
        )
    }

    /// Deployment id of a configured deployment (see [`Self::deployment_id_of`]).
    fn get_deployment_id(&self, model_config: &ModelConfig) -> String {
        Self::deployment_id_of(model_config)
    }

    /// Current-minute load, in-flight requests and latency of a deployment.
    pub fn deployment_load(&self, deployment_id: &str) -> DeploymentLoad {
        self.tracker.load(deployment_id)
    }

    /// Seconds left in a deployment's cooldown, if it is cooling down.
    pub fn cooldown_remaining(&self, deployment_id: &str) -> Option<Duration> {
        self.tracker.cooldown_remaining(deployment_id)
    }

    /// Get router statistics
    pub async fn get_stats(&self) -> RouterStats {
        let health_stats = self.health_checker.get_all_stats().await;

        RouterStats {
            total_models: self.models.len(),
            healthy_deployments: health_stats.values().filter(|h| h.is_healthy).count(),
            total_deployments: health_stats.len(),
            deployment_stats: health_stats,
        }
    }

    /// Get a reference to the health checker
    pub fn health_checker(&self) -> Arc<HealthChecker> {
        self.health_checker.clone()
    }

    /// Get the configured models
    pub fn models(&self) -> &[ModelConfig] {
        &self.models
    }
}

/// Result of routing a request
pub struct RouteResult {
    /// Selected provider instance
    pub provider: Arc<dyn ProviderTrait>,

    /// Selected model deployment
    pub deployment: ModelConfig,

    /// Deployment identifier
    pub deployment_id: String,

    /// Estimated cost for this route
    pub estimated_cost: Option<f64>,

    /// Model group that served the request (after alias resolution and fallbacks)
    pub model_group: String,

    /// Number of deployments in that group
    pub group_size: usize,

    /// Retries made before this result (across all groups tried)
    pub attempted_retries: u32,

    /// Fallback groups tried before this result
    pub attempted_fallbacks: u32,
}

impl std::fmt::Debug for RouteResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RouteResult")
            .field("provider", &self.provider.get_provider_name())
            .field("deployment_id", &self.deployment_id)
            .field("model_group", &self.model_group)
            .field("group_size", &self.group_size)
            .field("attempted_retries", &self.attempted_retries)
            .field("attempted_fallbacks", &self.attempted_fallbacks)
            .finish()
    }
}

/// Router statistics
#[derive(Debug, Clone)]
pub struct RouterStats {
    pub total_models: usize,
    pub healthy_deployments: usize,
    pub total_deployments: usize,
    pub deployment_stats: HashMap<String, ProviderHealth>,
}

/// LiteLLM's simple-shuffle: random, weighted by `weight`, else `rpm`, else `tpm`, else
/// uniform.
fn weighted_shuffle(deployments: &[ModelConfig]) -> usize {
    let pick_weights = |f: &dyn Fn(&ModelConfig) -> Option<f64>| -> Option<Vec<f64>> {
        let w: Vec<f64> = deployments.iter().map(|d| f(d).unwrap_or(0.0)).collect();
        (w.iter().any(|x| *x > 0.0)).then_some(w)
    };
    let weights = pick_weights(&|d| d.litellm_params.weight)
        .or_else(|| pick_weights(&|d| d.litellm_params.rpm.or(d.rpm).map(f64::from)))
        .or_else(|| pick_weights(&|d| d.litellm_params.tpm.or(d.tpm).map(f64::from)));
    match weights {
        Some(w) => {
            let total: f64 = w.iter().sum();
            let mut r = rand::random::<f64>() * total;
            for (i, x) in w.iter().enumerate() {
                if r < *x {
                    return i;
                }
                r -= x;
            }
            w.iter().rposition(|x| *x > 0.0).unwrap_or(0)
        }
        None => rand::random::<usize>() % deployments.len(),
    }
}

/// Match a `model_name` pattern containing `*` against a requested model name, returning
/// the part matched by the first `*`.
fn wildcard_capture(pattern: &str, name: &str) -> Option<String> {
    let (prefix, rest) = pattern.split_once('*')?;
    let suffix = rest.replace('*', "");
    if name.len() < prefix.len() + suffix.len()
        || !name.starts_with(prefix)
        || !name.ends_with(&suffix)
    {
        return None;
    }
    let captured = &name[prefix.len()..name.len() - suffix.len()];
    (!captured.is_empty()).then(|| captured.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::proxy::config::ModelInfo;

    fn create_test_model(name: &str, provider: &str) -> ModelConfig {
        use crate::proxy::config::LiteLLMParams;

        ModelConfig {
            model_name: name.to_string(),
            litellm_params: LiteLLMParams {
                model: provider.to_string(),
                api_key: Some("test-key".to_string()),
                ..Default::default()
            },
            model_info: None,
            rpm: None,
            tpm: None,
            tags: None,
        }
    }

    #[tokio::test]
    async fn test_find_model_deployments() {
        let models = vec![
            create_test_model("gpt-4", "openai/gpt-4"),
            create_test_model("gpt-4", "openai/gpt-4"), // Duplicate for load balancing
            create_test_model("claude", "anthropic/claude-3-opus"),
        ];

        let settings = RouterSettings {
            routing_strategy: Some("simple".to_string()),
            ..Default::default()
        };

        let router = ModelRouter::new(models, settings, None);

        let gpt4_deployments = router.find_model_deployments("gpt-4");
        assert_eq!(gpt4_deployments.len(), 2);

        let claude_deployments = router.find_model_deployments("claude");
        assert_eq!(claude_deployments.len(), 1);

        let nonexistent = router.find_model_deployments("nonexistent");
        assert_eq!(nonexistent.len(), 0);
    }

    use crate::providers::error::ProviderError;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn deployment(name: &str, model: &str, id: &str) -> ModelConfig {
        let mut d = create_test_model(name, model);
        d.model_info = Some(ModelInfo {
            id: Some(id.to_string()),
            ..Default::default()
        });
        d
    }

    fn api_error(status: u16, message: &str) -> anyhow::Error {
        ProviderError::ApiError {
            provider: "mock".to_string(),
            status,
            message: message.to_string(),
        }
        .into()
    }

    fn router(models: Vec<ModelConfig>, settings: RouterSettings) -> ModelRouter {
        ModelRouter::new(models, settings, None)
    }

    fn fast_retries() -> RouterSettings {
        RouterSettings {
            retry_policy: Some(crate::proxy::config::RetryPolicy {
                backoff_factor: Some(0.0),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn retries_server_errors_num_retries_times() {
        let r = router(
            vec![deployment("gpt", "openai/gpt-4o", "a")],
            RouterSettings {
                num_retries: Some(2),
                ..fast_retries()
            },
        );
        let calls = AtomicUsize::new(0);
        let (_, route) = r
            .execute_with_retries("gpt", None, |_| async {
                if calls.fetch_add(1, Ordering::SeqCst) < 2 {
                    Err(api_error(500, "upstream exploded"))
                } else {
                    Ok(())
                }
            })
            .await
            .expect("third attempt succeeds");
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(route.attempted_retries, 2);

        let calls = AtomicUsize::new(0);
        let err = r
            .execute_with_retries("gpt", None, |_| async {
                calls.fetch_add(1, Ordering::SeqCst);
                Err::<(), _>(api_error(500, "still down"))
            })
            .await
            .unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 3, "1 attempt + 2 retries");
        assert!(err.to_string().contains("still down"));
    }

    #[tokio::test]
    async fn bad_requests_are_not_retried_or_fallen_back() {
        let r = router(
            vec![
                deployment("gpt", "openai/gpt-4o", "a"),
                deployment("claude", "anthropic/claude-sonnet-4-5", "b"),
            ],
            RouterSettings {
                num_retries: Some(3),
                fallbacks: Some(HashMap::from([("gpt".into(), vec!["claude".into()])])),
                ..fast_retries()
            },
        );
        let calls = AtomicUsize::new(0);
        r.execute_with_retries("gpt", None, |_| async {
            calls.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>(api_error(400, "invalid 'temperature'"))
        })
        .await
        .unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn per_exception_retry_policy() {
        let r = router(
            vec![deployment("gpt", "openai/gpt-4o", "a")],
            RouterSettings {
                num_retries: Some(5),
                retry_policy: Some(crate::proxy::config::RetryPolicy {
                    backoff_factor: Some(0.0),
                    rate_limit_error_retries: Some(1),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let calls = AtomicUsize::new(0);
        r.execute_with_retries("gpt", None, |_| async {
            calls.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>(anyhow::Error::from(ProviderError::RateLimited {
                provider: "mock".into(),
                retry_after: Some(0),
            }))
        })
        .await
        .unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "RateLimitErrorRetries: 1");
    }

    #[tokio::test]
    async fn falls_back_to_the_next_model_group() {
        let r = router(
            vec![
                deployment("claude", "anthropic/claude-sonnet-4-5", "a"),
                deployment("gpt", "openai/gpt-4o", "b"),
            ],
            RouterSettings {
                num_retries: Some(0),
                fallbacks: Some(HashMap::from([("claude".into(), vec!["gpt".into()])])),
                ..fast_retries()
            },
        );
        let (provider, route) = r
            .execute_with_retries("claude", None, |p| async move {
                if p.get_provider_name() == "anthropic" {
                    Err(api_error(503, "overloaded"))
                } else {
                    Ok(p.get_provider_name().to_string())
                }
            })
            .await
            .expect("fallback succeeds");
        assert_eq!(provider, "openai");
        assert_eq!(route.model_group, "gpt");
        assert_eq!(route.attempted_fallbacks, 1);
    }

    #[tokio::test]
    async fn request_fallbacks_come_before_configured_ones() {
        let r = router(
            vec![
                deployment("claude", "anthropic/claude-sonnet-4-5", "a"),
                deployment("gpt", "openai/gpt-4o", "b"),
                deployment("mistral", "mistral/mistral-large", "c"),
            ],
            RouterSettings {
                num_retries: Some(0),
                fallbacks: Some(HashMap::from([("claude".into(), vec!["gpt".into()])])),
                ..fast_retries()
            },
        );
        let options = RouteOptions {
            fallbacks: vec!["mistral".into()],
            ..Default::default()
        };
        let tried = std::sync::Mutex::new(Vec::new());
        let (_, route) = r
            .execute_with_options("claude", None, &options, |p| {
                let name = p.get_provider_name().to_string();
                tried.lock().unwrap().push(name.clone());
                async move {
                    if name == "openai" {
                        Ok(())
                    } else {
                        Err(api_error(503, "overloaded"))
                    }
                }
            })
            .await
            .expect("second fallback succeeds");
        assert_eq!(*tried.lock().unwrap(), ["anthropic", "mistral", "openai"]);
        assert_eq!(route.model_group, "gpt");
        assert_eq!(route.attempted_fallbacks, 2);
    }

    #[tokio::test]
    async fn sessions_stay_on_their_deployment_and_repin_after_a_failure() {
        let r = router(
            vec![
                deployment("gpt", "openai/gpt-4o", "a"),
                deployment("gpt", "openai/gpt-4o", "b"),
                deployment("gpt", "openai/gpt-4o", "c"),
            ],
            RouterSettings {
                num_retries: Some(1),
                ..fast_retries()
            },
        );
        let store = r.affinity().expect("affinity is on by default");
        let session = |preferred: Option<String>| RouteOptions {
            session: Some(affinity::Session {
                key: "k".into(),
                outcome: affinity::AffinityOutcome::New,
                preferred_deployment: preferred,
            }),
            ..Default::default()
        };

        // First request: any deployment, then pinned.
        let (_, first) = r
            .execute_with_options("gpt", None, &session(None), |_| async { Ok(()) })
            .await
            .unwrap();
        let pinned = store.get("k").unwrap().deployment_id;
        assert_eq!(pinned, first.deployment_id);

        // Later requests prefer the pin, whatever the strategy would pick.
        for _ in 0..20 {
            let (_, route) = r
                .execute_with_options("gpt", None, &session(Some(pinned.clone())), |_| async {
                    Ok(())
                })
                .await
                .unwrap();
            assert_eq!(route.deployment_id, pinned);
        }

        // The pinned deployment fails: the retry goes elsewhere and becomes the pin.
        let attempts = std::sync::Mutex::new(0);
        let (_, route) = r
            .execute_with_options("gpt", None, &session(Some(pinned.clone())), |_| {
                let first_attempt = {
                    let mut a = attempts.lock().unwrap();
                    *a += 1;
                    *a == 1
                };
                async move {
                    if first_attempt {
                        Err(api_error(503, "pinned deployment down"))
                    } else {
                        Ok(())
                    }
                }
            })
            .await
            .unwrap();
        assert_ne!(route.deployment_id, pinned);
        assert_eq!(store.get("k").unwrap().deployment_id, route.deployment_id);

        // Requests without a session are not pinned.
        r.execute_with_retries("gpt", None, |_| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn session_affinity_can_be_turned_off() {
        let r = router(
            vec![deployment("gpt", "openai/gpt-4o", "a")],
            RouterSettings {
                session_affinity: Some(crate::proxy::config::SessionAffinitySettings {
                    enabled: false,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        assert!(r.affinity().is_none());
    }

    #[tokio::test]
    async fn default_fallbacks_apply_to_models_without_their_own() {
        let r = router(
            vec![
                deployment("claude", "anthropic/claude-sonnet-4-5", "a"),
                deployment("gpt", "openai/gpt-4o", "b"),
            ],
            RouterSettings {
                num_retries: Some(0),
                default_fallbacks: Some(vec!["gpt".into()]),
                ..fast_retries()
            },
        );
        let (_, route) = r
            .execute_with_retries("claude", None, |p| async move {
                if p.get_provider_name() == "anthropic" {
                    Err(api_error(500, "boom"))
                } else {
                    Ok(())
                }
            })
            .await
            .unwrap();
        assert_eq!(route.model_group, "gpt");
    }

    #[tokio::test]
    async fn context_window_and_content_policy_fallbacks() {
        let models = vec![
            deployment("small", "anthropic/claude-haiku-4-5", "a"),
            deployment("big", "openai/gpt-4.1", "b"),
            deployment("other", "openai/gpt-4o", "c"),
        ];
        let settings = RouterSettings {
            num_retries: Some(2),
            fallbacks: Some(HashMap::from([("small".into(), vec!["other".into()])])),
            context_window_fallbacks: Some(HashMap::from([("small".into(), vec!["big".into()])])),
            content_policy_fallbacks: Some(HashMap::from([("small".into(), vec!["other".into()])])),
            ..fast_retries()
        };
        let r = router(models, settings);
        let calls = AtomicUsize::new(0);
        let (model, route) = r
            .execute_with_retries("small", None, |p| {
                calls.fetch_add(1, Ordering::SeqCst);
                async move {
                    if p.get_provider_name() == "anthropic" {
                        Err(api_error(
                            400,
                            "This model's maximum context length is 200000 tokens \
                             (context_length_exceeded)",
                        ))
                    } else {
                        Ok(p.get_provider_name().to_string())
                    }
                }
            })
            .await
            .unwrap();
        assert_eq!(model, "openai");
        assert_eq!(
            route.model_group, "big",
            "context window list, not fallbacks"
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "no retry of the same group"
        );

        let (_, route) = r
            .execute_with_retries("small", None, |p| async move {
                if p.get_provider_name() == "anthropic" {
                    Err(api_error(400, "The response was filtered (content_filter)"))
                } else {
                    Ok(())
                }
            })
            .await
            .unwrap();
        assert_eq!(route.model_group, "other");
    }

    #[tokio::test]
    async fn rate_limited_deployment_cools_down_and_retry_uses_another() {
        let r = router(
            vec![
                deployment("gpt", "anthropic/claude-sonnet-4-5", "a"),
                deployment("gpt", "openai/gpt-4o", "b"),
            ],
            RouterSettings {
                num_retries: Some(1),
                cooldown_time: Some(60),
                ..fast_retries()
            },
        );
        // Whichever deployment is picked first, a 429 from "a" moves the retry to "b".
        for _ in 0..4 {
            let (_, route) = r
                .execute_with_retries("gpt", None, |p| async move {
                    if p.get_provider_name() == "anthropic" {
                        Err(anyhow::Error::from(ProviderError::RateLimited {
                            provider: "mock".into(),
                            retry_after: None,
                        }))
                    } else {
                        Ok(())
                    }
                })
                .await
                .unwrap();
            assert_eq!(route.deployment_id, "b");
        }
        // Once "a" has failed it is cooling down and never chosen.
        if r.cooldown_remaining("a").is_some() {
            for _ in 0..20 {
                assert_eq!(
                    r.route_request("gpt", None).await.unwrap().deployment_id,
                    "b"
                );
            }
        }
    }

    #[tokio::test]
    async fn single_deployment_group_is_never_cooled_down() {
        let r = router(
            vec![deployment("gpt", "openai/gpt-4o", "a")],
            RouterSettings {
                num_retries: Some(0),
                ..fast_retries()
            },
        );
        let _ = r
            .execute_with_retries("gpt", None, |_| async {
                Err::<(), _>(api_error(429, "slow down"))
            })
            .await;
        assert!(r.cooldown_remaining("a").is_none());
        assert!(r.route_request("gpt", None).await.is_ok());
    }

    #[tokio::test]
    async fn wildcard_deployments_serve_any_matching_model() {
        let r = router(
            vec![
                deployment("gpt", "openai/gpt-4o", "a"),
                create_test_model("openai/*", "openai/*"),
            ],
            RouterSettings::default(),
        );
        let route = r.route_request("openai/gpt-4o-mini", None).await.unwrap();
        assert_eq!(route.deployment.litellm_params.model, "openai/gpt-4o-mini");
        assert!(r.has_model("openai/o3"));
        assert!(!r.has_model("anthropic/claude"));
        assert_eq!(
            r.route_request("gpt", None).await.unwrap().deployment_id,
            "a"
        );
    }

    #[tokio::test]
    async fn lowest_order_wins() {
        let mut first = deployment("gpt", "openai/gpt-4o", "primary");
        first.litellm_params.order = Some(1);
        let mut second = deployment("gpt", "openai/gpt-4o", "secondary");
        second.litellm_params.order = Some(2);
        let r = router(vec![second, first], RouterSettings::default());
        for _ in 0..20 {
            assert_eq!(
                r.route_request("gpt", None).await.unwrap().deployment_id,
                "primary"
            );
        }
    }

    #[tokio::test]
    async fn deployment_rpm_limit_is_enforced() {
        let mut d = deployment("gpt", "openai/gpt-4o", "a");
        d.litellm_params.rpm = Some(2);
        let r = router(
            vec![d],
            RouterSettings {
                num_retries: Some(0),
                ..Default::default()
            },
        );
        for _ in 0..2 {
            r.execute_with_retries("gpt", None, |_| async { Ok(()) })
                .await
                .unwrap();
        }
        let err = r
            .execute_with_retries("gpt", None, |_| async { Ok(()) })
            .await
            .unwrap_err();
        assert!(err.downcast_ref::<NoDeploymentAvailable>().is_some());
        assert_eq!(ErrorKind::classify(&err), ErrorKind::RateLimit);
    }

    #[test]
    fn weighted_shuffle_respects_weights() {
        let mut heavy = create_test_model("gpt", "openai/gpt-4o");
        heavy.litellm_params.weight = Some(1.0);
        let mut zero = create_test_model("gpt", "openai/gpt-4o");
        zero.litellm_params.weight = Some(0.0);
        let ds = vec![zero, heavy];
        for _ in 0..50 {
            assert_eq!(weighted_shuffle(&ds), 1);
        }
    }

    #[test]
    fn wildcard_capture_matches_prefix_and_suffix() {
        assert_eq!(
            wildcard_capture("openai/*", "openai/gpt-4o").as_deref(),
            Some("gpt-4o")
        );
        assert_eq!(
            wildcard_capture("*", "anything").as_deref(),
            Some("anything")
        );
        assert_eq!(wildcard_capture("openai/*", "anthropic/x"), None);
        assert_eq!(wildcard_capture("openai/*", "openai/"), None);
    }
}
