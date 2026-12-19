//! Auto-routing stage: resolves a router alias (`model: "auto"`) to a route's models.

use anyhow::Result;
use async_trait::async_trait;
use axum::http::{HeaderMap, HeaderValue};
use serde_json::Value;
use std::collections::HashMap;

use crate::proxy::auth::UserContext;
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::router::affinity::{self, AffinityOutcome};
use crate::proxy::router::strategy::RequestContext as ConditionContext;
use crate::proxy::router::{RouteMatch, RouteOptions};
use crate::proxy::server::AppState;

/// Response header naming the matched route (`default` when none matched).
pub const ROUTE_HEADER: &str = "x-ultrallm-route";
/// Response header with the best similarity score, when one was computed.
pub const ROUTE_SCORE_HEADER: &str = "x-ultrallm-route-score";
/// Response header with how the route was chosen (`semantic`, `condition`, `default`).
pub const ROUTE_METHOD_HEADER: &str = "x-ultrallm-route-method";

/// Resolve what the router should call for a request:
///
/// 1. session affinity: with `X-Model-Affinity` / `X-Session-Id`, a fresh pin for this
///    caller, model and session is reused (unless `route_on_user_only` is set and the
///    request starts a new user turn);
/// 2. otherwise, if `model` names an auto-router, the request is matched to a route:
///    `model` becomes the route's first model and `options.fallbacks` the rest of its pool.
///
/// Returns the auto-router's decision (from the pin when one was used).
#[allow(clippy::too_many_arguments)]
pub async fn resolve_route(
    state: &AppState,
    model: &mut String,
    options: &mut RouteOptions,
    headers: &HeaderMap,
    messages: &Value,
    params: &HashMap<String, Value>,
    metadata: &HashMap<String, Value>,
    user: Option<&UserContext>,
) -> Option<RouteMatch> {
    let mut session = None;
    if let (Some(store), Some(id)) = (state.router.affinity(), affinity::session_id(headers)) {
        let caller = user
            .and_then(|u| u.api_key_id.or(u.user_id))
            .map(|k| k.to_string())
            .unwrap_or_else(|| "anonymous".to_string());
        let key = affinity::session_key(&caller, model, &id);
        let repick = store.settings().route_on_user_only && !affinity::in_tool_loop(messages);
        match store.get(&key) {
            Some(pin) if !repick => {
                tracing::debug!(
                    session = %id,
                    deployment = %pin.deployment_id,
                    "session affinity: using the pinned deployment"
                );
                *model = pin.model_group.clone();
                options.fallbacks = pin.fallbacks.clone();
                options.route = pin.route.clone();
                options.session = Some(affinity::Session {
                    key,
                    outcome: AffinityOutcome::Pinned,
                    preferred_deployment: Some(pin.deployment_id),
                });
                return pin.route;
            }
            Some(_) => session = Some((key, AffinityOutcome::Repicked)),
            None => session = Some((key, AffinityOutcome::New)),
        }
    }
    options.session = session.map(|(key, outcome)| affinity::Session {
        key,
        outcome,
        preferred_deployment: None,
    });

    let auto = state.routing.auto_routers.get(model)?;
    let context = ConditionContext {
        metadata: metadata.clone(),
        params: params.clone(),
        user_id: user.and_then(|u| u.user_id).map(|u| u.to_string()),
        api_key_id: user.and_then(|u| u.api_key_id).map(|k| k.to_string()),
        model: Some(model.clone()),
        tags: options.tags.clone(),
    };
    let matched = auto.route(messages, &context).await;
    tracing::info!(
        router = %matched.router,
        route = %matched.route_name(),
        method = matched.method.as_str(),
        score = ?matched.score,
        models = ?matched.models,
        "auto-router matched"
    );
    let mut pool = matched.models.clone().into_iter();
    if let Some(first) = pool.next() {
        *model = first;
    }
    options.fallbacks = pool.collect();
    options.route = Some(matched.clone());
    Some(matched)
}

/// The routing headers for a response: the route (if auto-routed) and what session
/// affinity did (if the request named a session).
pub fn route_headers(matched: Option<&RouteMatch>, options: &RouteOptions) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if let Some(matched) = matched {
        if let Ok(v) = HeaderValue::from_str(matched.route_name()) {
            headers.insert(ROUTE_HEADER, v);
        }
        headers.insert(
            ROUTE_METHOD_HEADER,
            HeaderValue::from_static(matched.method.as_str()),
        );
        if let Some(score) = matched.score {
            if let Ok(v) = HeaderValue::from_str(&format!("{score:.4}")) {
                headers.insert(ROUTE_SCORE_HEADER, v);
            }
        }
    }
    if let Some(session) = &options.session {
        headers.insert(
            affinity::AFFINITY_HEADER,
            HeaderValue::from_static(session.outcome.as_str()),
        );
    }
    headers
}

/// Add the routing headers (see [`route_headers`]).
pub fn add_route_headers(
    response: &mut axum::response::Response,
    matched: Option<&RouteMatch>,
    options: &RouteOptions,
) {
    response
        .headers_mut()
        .extend(route_headers(matched, options));
}

/// Pipeline stage running [`resolve_route`] after authentication, so the budget
/// check, cache and provider call all see the routed model.
pub struct AutoRouteStage;

#[async_trait]
impl PipelineStage for AutoRouteStage {
    fn name(&self) -> &'static str {
        "auto_route"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let mut model = ctx.model_name.clone();
        let matched = resolve_route(
            state,
            &mut model,
            &mut ctx.route_options,
            &ctx.headers,
            &ctx.messages,
            &ctx.params,
            &ctx.metadata,
            ctx.user_context.as_ref(),
        )
        .await;
        if model != ctx.model_name {
            ctx.model_name = model;
            ctx.estimated_cost = state.cost_service.estimate_request_cost(
                state.router.models(),
                &ctx.model_name,
                ctx.estimated_input_tokens as u64,
                crate::proxy::cost::model_map::requested_max_output_tokens(&ctx.params),
            );
        }
        ctx.route_match = matched;
        Ok(StageResult::Continue)
    }
}
