//! Spend tracking and cost management endpoints

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

use super::{ErrorResponse, SuccessResponse};
use crate::proxy::server::AppState;

/// Query parameters for spend analytics
#[derive(Deserialize)]
pub struct SpendAnalyticsQuery {
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub user_id: Option<Uuid>,
    pub granularity: Option<String>, // "hour", "day", "week"
}

/// Spend analytics response matching UI expectations
#[derive(Serialize)]
pub struct SpendAnalyticsResponse {
    pub total_spend: f64,
    pub period_spend: f64,
    pub by_model: HashMap<String, f64>,
    pub by_provider: HashMap<String, f64>,
    pub by_user: HashMap<String, f64>,
    pub trend: Vec<SpendTrendPoint>,
}

/// Spend trend data point
#[derive(Serialize)]
pub struct SpendTrendPoint {
    pub date: String,
    pub spend: f64,
    pub requests: i64,
    pub tokens: i64,
}

/// Top spender information matching UI expectations
#[derive(Serialize)]
pub struct TopSpender {
    pub user_id: Uuid,
    pub username: String,
    pub email: String,
    pub total_spend: f64,
    pub request_count: i64,
}

/// Cost trend data point (legacy)
#[derive(Serialize)]
pub struct CostTrendPoint {
    pub timestamp: DateTime<Utc>,
    pub cost: f64,
}

/// Get spend analytics for date range
pub async fn get_spend_analytics(
    State(state): State<AppState>,
    Query(query): Query<SpendAnalyticsQuery>,
) -> impl IntoResponse {
    let start = query
        .start
        .unwrap_or_else(|| Utc::now() - chrono::Duration::days(30));
    let end = query.end.unwrap_or_else(Utc::now);
    let granularity = query
        .granularity
        .clone()
        .unwrap_or_else(|| "day".to_string());

    match state
        .cost_service
        .get_spend_analytics(query.user_id, start, end)
        .await
    {
        Ok(analytics) => {
            // Transform tracker response to UI expected format
            let total_spend = analytics
                .get("summary")
                .and_then(|s| s.get("total_cost"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);

            let by_provider: HashMap<String, f64> = analytics
                .get("breakdown")
                .and_then(|b| b.get("by_provider"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();

            let by_model: HashMap<String, f64> = analytics
                .get("breakdown")
                .and_then(|b| b.get("by_model"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();

            let _by_day: HashMap<String, f64> = analytics
                .get("breakdown")
                .and_then(|b| b.get("by_day"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();

            // Get trend data from cost trend API
            let trend_data = state
                .cost_service
                .tracker
                .get_cost_trend(query.user_id, start, end, &granularity)
                .await
                .unwrap_or_default();

            let trend: Vec<SpendTrendPoint> = trend_data
                .into_iter()
                .map(|(timestamp, cost)| SpendTrendPoint {
                    date: timestamp.format("%Y-%m-%d").to_string(),
                    spend: cost,
                    requests: 0, // Would be calculated from request metrics
                    tokens: 0,   // Would be calculated from token metrics
                })
                .collect();

            // Build by_user from top spenders (limited set for analytics)
            let mut by_user = HashMap::new();
            if let Ok(top_spenders) = state
                .cost_service
                .tracker
                .get_top_spenders(start, end, 10)
                .await
            {
                for (user_id, spend) in top_spenders {
                    by_user.insert(user_id.to_string(), spend);
                }
            }

            let response = SpendAnalyticsResponse {
                total_spend,
                period_spend: total_spend, // Same as total for the selected period
                by_model,
                by_provider,
                by_user,
                trend,
            };

            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error =
                ErrorResponse::new("analytics_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get cost trend over time
pub async fn get_cost_trend(
    State(state): State<AppState>,
    Query(query): Query<SpendAnalyticsQuery>,
) -> impl IntoResponse {
    let start = query
        .start
        .unwrap_or_else(|| Utc::now() - chrono::Duration::days(7));
    let end = query.end.unwrap_or_else(Utc::now);
    let granularity = query.granularity.unwrap_or_else(|| "day".to_string());

    match state
        .cost_service
        .tracker
        .get_cost_trend(query.user_id, start, end, &granularity)
        .await
    {
        Ok(trend_data) => {
            let trend_points: Vec<CostTrendPoint> = trend_data
                .into_iter()
                .map(|(timestamp, cost)| CostTrendPoint { timestamp, cost })
                .collect();

            (StatusCode::OK, Json(SuccessResponse::new(trend_points))).into_response()
        }
        Err(err) => {
            let error =
                ErrorResponse::new("trend_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Query params for top spenders
#[derive(Deserialize)]
pub struct TopSpendersQuery {
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub limit: Option<usize>,
}

/// Get top spending users
pub async fn get_top_spenders(
    State(state): State<AppState>,
    Query(query): Query<TopSpendersQuery>,
) -> impl IntoResponse {
    let start = query
        .start
        .unwrap_or_else(|| Utc::now() - chrono::Duration::days(30));
    let end = query.end.unwrap_or_else(Utc::now);
    let limit = query.limit.unwrap_or(10);

    match state
        .cost_service
        .tracker
        .get_top_spenders(start, end, limit)
        .await
    {
        Ok(top_spenders) => {
            let mut spender_info = Vec::new();

            for (user_id, total_spend) in top_spenders {
                // Get user info if available
                let (username, email) = match state.database.users().find_by_id(user_id).await {
                    Ok(Some(user)) => (user.username, user.email),
                    _ => (
                        format!("user-{}", &user_id.to_string()[..8]),
                        format!("{}@unknown", &user_id.to_string()[..8]),
                    ),
                };

                spender_info.push(TopSpender {
                    user_id,
                    username,
                    email,
                    total_spend,
                    request_count: 0, // Would calculate from request logs
                });
            }

            (StatusCode::OK, Json(SuccessResponse::new(spender_info))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "top_spenders_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get user spend summary
pub async fn get_user_spend(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
    Query(query): Query<SpendAnalyticsQuery>,
) -> impl IntoResponse {
    let start = query
        .start
        .unwrap_or_else(|| Utc::now() - chrono::Duration::days(30));
    let end = query.end.unwrap_or_else(Utc::now);

    match state
        .cost_service
        .get_spend_analytics(Some(user_id), start, end)
        .await
    {
        Ok(analytics) => (StatusCode::OK, Json(SuccessResponse::new(analytics))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "user_spend_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get budget status for user
pub async fn get_budget_status(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> impl IntoResponse {
    match state
        .cost_service
        .get_budget_status(Some(user_id), None)
        .await
    {
        Ok(budgets) => (StatusCode::OK, Json(SuccessResponse::new(budgets))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "budget_status_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Model pricing information request
#[derive(Deserialize)]
pub struct ModelPricingQuery {
    pub model: String,
    pub provider: Option<String>,
}

/// Get model pricing information from the model cost map. `model` is looked up like a
/// deployment model (`gpt-4o`, `openai/gpt-4o`, `bedrock/anthropic.claude-…`), with
/// `provider` as an optional hint. 404 when the map does not price the model.
pub async fn get_model_pricing(
    State(_state): State<AppState>,
    Query(query): Query<ModelPricingQuery>,
) -> impl IntoResponse {
    let overrides = crate::proxy::cost::CostOverrides {
        provider: query.provider.clone(),
        ..Default::default()
    };
    match crate::proxy::cost::model_map::resolve_pricing(&query.model, &overrides) {
        Some(entry) => {
            let pricing_info = serde_json::json!({
                "model": query.model,
                "provider": entry.litellm_provider,
                "matched_key": entry.key,
                "input_cost_per_token": entry.input_cost_per_token.unwrap_or(0.0),
                "output_cost_per_token": entry.output_cost_per_token.unwrap_or(0.0),
                "cache_read_input_token_cost": entry.cache_read_input_token_cost,
                "cache_creation_input_token_cost": entry.cache_creation_input_token_cost,
                "max_input_tokens": entry.max_input_tokens,
                "max_output_tokens": entry.max_output_tokens,
                "mode": entry.mode,
                "currency": "USD"
            });
            (StatusCode::OK, Json(SuccessResponse::new(pricing_info))).into_response()
        }
        None => {
            let error = ErrorResponse::new(
                "model_not_found",
                "NOT_FOUND",
                format!(
                    "No pricing for model '{}' in the model cost map",
                    query.model
                ),
            );
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
    }
}

/// Cost estimation request
#[derive(Deserialize)]
pub struct CostEstimationRequest {
    pub model: String,
    pub provider: Option<String>,
    pub estimated_input_tokens: u32,
    pub estimated_output_tokens: u32,
}

/// Estimate cost for a request
pub async fn estimate_cost(
    State(state): State<AppState>,
    Json(request): Json<CostEstimationRequest>,
) -> impl IntoResponse {
    let provider = request.provider.unwrap_or_else(|| "openai".to_string());

    match state
        .cost_service
        .calculate_cost(
            &request.model,
            &provider,
            request.estimated_input_tokens,
            request.estimated_output_tokens,
            None,
        )
        .await
    {
        Ok(cost_result) => {
            (StatusCode::OK, Json(SuccessResponse::new(cost_result))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "cost_estimation_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}
