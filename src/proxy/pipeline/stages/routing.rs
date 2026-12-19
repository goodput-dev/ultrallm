//! Auto-routing stage: resolves a router alias (`model: "auto"`) to a route's models.

use anyhow::Result;
use async_trait::async_trait;
use axum::http::{HeaderMap, HeaderValue};
use serde_json::Value;
use std::collections::HashMap;

use crate::proxy::auth::UserContext;
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::router::strategy::RequestContext as ConditionContext;
use crate::proxy::router::{RouteMatch, RouteOptions};
use crate::proxy::server::AppState;

/// Response header naming the matched route (`default` when none matched).
pub const ROUTE_HEADER: &str = "x-ultrallm-route";
/// Response header with the best similarity score, when one was computed.
pub const ROUTE_SCORE_HEADER: &str = "x-ultrallm-route-score";
/// Response header with how the route was chosen (`semantic`, `condition`, `default`).
pub const ROUTE_METHOD_HEADER: &str = "x-ultrallm-route-method";

/// If `model` names an auto-router, match the request to a route: `model` becomes the
/// route's first model and `options.fallbacks` the rest of its pool.
pub async fn resolve_auto_route(
    state: &AppState,
    model: &mut String,
    options: &mut RouteOptions,
    messages: &Value,
    params: &HashMap<String, Value>,
    metadata: &HashMap<String, Value>,
    user: Option<&UserContext>,
) -> Option<RouteMatch> {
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
    Some(matched)
}

/// The route headers for a response.
pub fn route_headers(matched: &RouteMatch) -> HeaderMap {
    let mut headers = HeaderMap::new();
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
    headers
}

/// Add the route headers, if the request was auto-routed.
pub fn add_route_headers(response: &mut axum::response::Response, matched: Option<&RouteMatch>) {
    if let Some(m) = matched {
        response.headers_mut().extend(route_headers(m));
    }
}

/// Pipeline stage running [`resolve_auto_route`] after authentication, so the budget
/// check, cache and provider call all see the routed model.
pub struct AutoRouteStage;

#[async_trait]
impl PipelineStage for AutoRouteStage {
    fn name(&self) -> &'static str {
        "auto_route"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let mut model = ctx.model_name.clone();
        let matched = resolve_auto_route(
            state,
            &mut model,
            &mut ctx.route_options,
            &ctx.messages,
            &ctx.params,
            &ctx.metadata,
            ctx.user_context.as_ref(),
        )
        .await;
        if let Some(matched) = matched {
            ctx.model_name = model;
            ctx.estimated_cost = state.cost_service.estimate_request_cost(
                state.router.models(),
                &ctx.model_name,
                ctx.estimated_input_tokens as u64,
                crate::proxy::cost::model_map::requested_max_output_tokens(&ctx.params),
            );
            ctx.route_match = Some(matched);
        }
        Ok(StageResult::Continue)
    }
}
