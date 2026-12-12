//! Feedback collection API endpoints
//!
//! Provides endpoints for submitting and querying feedback on LLM inferences.
//! Supports episodes for multi-step workflows and metrics for optimization.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
    Extension,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

use super::{ErrorResponse, SuccessResponse};
use crate::proxy::auth::AuthResult;
use crate::proxy::feedback::{
    CreateFeedback, Feedback, FeedbackFilter, FeedbackType, FeedbackValue,
};
use crate::proxy::server::AppState;

/// Request to submit feedback
#[derive(Debug, Deserialize, Serialize)]
pub struct SubmitFeedbackRequest {
    /// Inference ID to associate feedback with
    pub inference_id: Option<Uuid>,
    /// Episode ID to associate feedback with
    pub episode_id: Option<Uuid>,
    /// Metric name (for metric feedback)
    pub metric_name: Option<String>,
    /// Feedback value - can be boolean, float, or string
    pub value: serde_json::Value,
    /// Additional metadata
    #[serde(default)]
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Response after submitting feedback
#[derive(Debug, Serialize)]
pub struct FeedbackResponse {
    pub id: Uuid,
    pub inference_id: Option<Uuid>,
    pub episode_id: Option<Uuid>,
    pub metric_name: Option<String>,
    pub feedback_type: FeedbackType,
    pub created_at: DateTime<Utc>,
}

impl From<Feedback> for FeedbackResponse {
    fn from(f: Feedback) -> Self {
        Self {
            id: f.id,
            inference_id: f.inference_id,
            episode_id: f.episode_id,
            metric_name: f.metric_name,
            feedback_type: f.feedback_type,
            created_at: f.created_at,
        }
    }
}

/// Query parameters for listing feedback
#[derive(Debug, Deserialize)]
pub struct ListFeedbackQuery {
    pub inference_id: Option<Uuid>,
    pub episode_id: Option<Uuid>,
    pub metric_name: Option<String>,
    pub feedback_type: Option<FeedbackType>,
    pub start_time: Option<DateTime<Utc>>,
    pub end_time: Option<DateTime<Utc>>,
    pub positive_only: Option<bool>,
    #[serde(default = "default_offset")]
    pub offset: i64,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

fn default_offset() -> i64 {
    0
}

fn default_limit() -> i64 {
    100
}

/// Request to create an episode
#[derive(Debug, Deserialize)]
pub struct CreateEpisodeRequest {
    #[serde(default)]
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Episode response
#[derive(Debug, Serialize)]
pub struct EpisodeResponse {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub inference_ids: Vec<Uuid>,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
}

/// Request to add inference to episode
#[derive(Debug, Deserialize)]
pub struct AddInferenceToEpisodeRequest {
    pub inference_id: Uuid,
}

/// Submit feedback on an inference or episode
pub async fn submit_feedback(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Json(request): Json<SubmitFeedbackRequest>,
) -> impl IntoResponse {
    // Parse the value into FeedbackValue
    let value = parse_feedback_value(&request.value);

    // Determine user ID from auth
    let user_id = match &auth_result {
        AuthResult::User(user) => Some(user.id),
        AuthResult::ApiKey(_, Some(user)) => Some(user.id),
        _ => None,
    };

    let create_feedback = CreateFeedback {
        inference_id: request.inference_id,
        episode_id: request.episode_id,
        metric_name: request.metric_name,
        value,
        feedback_type: None, // Will be inferred
        metadata: request.metadata,
    };

    match state
        .feedback_service
        .submit_feedback(create_feedback, user_id)
        .await
    {
        Ok(feedback) => {
            let response: FeedbackResponse = feedback.into();
            (StatusCode::CREATED, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new("feedback_failed", "BAD_REQUEST", err.to_string());
            (StatusCode::BAD_REQUEST, Json(error)).into_response()
        }
    }
}

/// Get feedback by ID
pub async fn get_feedback(
    State(state): State<AppState>,
    Path(feedback_id): Path<Uuid>,
) -> impl IntoResponse {
    match state.feedback_service.get_feedback(feedback_id).await {
        Ok(Some(feedback)) => {
            (StatusCode::OK, Json(SuccessResponse::new(feedback))).into_response()
        }
        Ok(None) => {
            let error = ErrorResponse::new("not_found", "NOT_FOUND", "Feedback not found");
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
        Err(err) => {
            let error =
                ErrorResponse::new("fetch_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// List feedback with filters
pub async fn list_feedback(
    State(state): State<AppState>,
    Query(query): Query<ListFeedbackQuery>,
) -> impl IntoResponse {
    let filter = FeedbackFilter {
        inference_id: query.inference_id,
        episode_id: query.episode_id,
        metric_name: query.metric_name,
        feedback_type: query.feedback_type,
        start_time: query.start_time,
        end_time: query.end_time,
        positive_only: query.positive_only,
        user_id: None,
        min_value: None,
    };

    match state
        .feedback_service
        .list_feedback(filter, query.offset, query.limit)
        .await
    {
        Ok(feedback_list) => {
            (StatusCode::OK, Json(SuccessResponse::new(feedback_list))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new("list_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get feedback statistics for a metric
pub async fn get_metric_stats(
    State(state): State<AppState>,
    Path(metric_name): Path<String>,
) -> impl IntoResponse {
    match state.feedback_service.get_metric_stats(&metric_name).await {
        Ok(stats) => (StatusCode::OK, Json(SuccessResponse::new(stats))).into_response(),
        Err(err) => {
            let error =
                ErrorResponse::new("stats_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Create a new episode
pub async fn create_episode(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Json(_request): Json<CreateEpisodeRequest>,
) -> impl IntoResponse {
    let user_id = match &auth_result {
        AuthResult::User(user) => Some(user.id),
        AuthResult::ApiKey(_, Some(user)) => Some(user.id),
        _ => None,
    };

    match state.feedback_service.create_episode(user_id).await {
        Ok(episode) => {
            let response = EpisodeResponse {
                id: episode.id,
                user_id: episode.user_id,
                inference_ids: episode.inference_ids,
                started_at: episode.started_at,
                ended_at: episode.ended_at,
            };
            (StatusCode::CREATED, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "create_episode_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Check that the caller may modify an episode: admins may modify any episode,
/// everyone else only episodes they started.
async fn authorize_episode_access(
    state: &AppState,
    auth_result: &AuthResult,
    episode_id: Uuid,
) -> Result<(), axum::response::Response> {
    let context = super::require_permissions(auth_result, &[])
        .map_err(|(status, body)| (status, body).into_response())?;
    if context.is_admin {
        return Ok(());
    }

    match state.feedback_service.get_episode(episode_id).await {
        Ok(Some(episode)) => {
            if episode.user_id.is_some() && episode.user_id == context.user_id {
                Ok(())
            } else {
                let error = ErrorResponse::new(
                    "insufficient_permissions",
                    "FORBIDDEN",
                    "Insufficient permissions for this operation",
                );
                Err((StatusCode::FORBIDDEN, Json(error)).into_response())
            }
        }
        Ok(None) => {
            let error = ErrorResponse::new("episode_not_found", "NOT_FOUND", "Episode not found");
            Err((StatusCode::NOT_FOUND, Json(error)).into_response())
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "get_episode_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            Err((StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response())
        }
    }
}

/// Add inference to an episode
pub async fn add_to_episode(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(episode_id): Path<Uuid>,
    Json(request): Json<AddInferenceToEpisodeRequest>,
) -> impl IntoResponse {
    if let Err(response) = authorize_episode_access(&state, &auth_result, episode_id).await {
        return response;
    }
    match state
        .feedback_service
        .add_to_episode(episode_id, request.inference_id)
        .await
    {
        Ok(episode) => {
            let response = EpisodeResponse {
                id: episode.id,
                user_id: episode.user_id,
                inference_ids: episode.inference_ids,
                started_at: episode.started_at,
                ended_at: episode.ended_at,
            };
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new("add_to_episode_failed", "BAD_REQUEST", err.to_string());
            (StatusCode::BAD_REQUEST, Json(error)).into_response()
        }
    }
}

/// End an episode
pub async fn end_episode(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(episode_id): Path<Uuid>,
) -> impl IntoResponse {
    if let Err(response) = authorize_episode_access(&state, &auth_result, episode_id).await {
        return response;
    }
    match state.feedback_service.end_episode(episode_id).await {
        Ok(episode) => {
            let response = EpisodeResponse {
                id: episode.id,
                user_id: episode.user_id,
                inference_ids: episode.inference_ids,
                started_at: episode.started_at,
                ended_at: episode.ended_at,
            };
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new("end_episode_failed", "BAD_REQUEST", err.to_string());
            (StatusCode::BAD_REQUEST, Json(error)).into_response()
        }
    }
}

/// Helper to parse JSON value into FeedbackValue
fn parse_feedback_value(value: &serde_json::Value) -> FeedbackValue {
    match value {
        serde_json::Value::Bool(b) => FeedbackValue::Boolean(*b),
        serde_json::Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                FeedbackValue::Float(f)
            } else {
                FeedbackValue::None
            }
        }
        serde_json::Value::String(s) => FeedbackValue::String(s.clone()),
        _ => FeedbackValue::None,
    }
}
