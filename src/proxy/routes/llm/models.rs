//! List models endpoint handler

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};

use super::types::{ListModelsResponse, ModelInfo};
use super::{collect_visible_model_names, extract_user_context};
use crate::proxy::{auth::Permission, routes::ErrorResponse, server::AppState};

/// List models endpoint
#[utoipa::path(
    get,
    path = "/v1/models",
    responses(
        (status = 200, description = "Models listed successfully", body = ListModelsResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse)
    ),
    tag = "llm",
    security(
        ("Bearer" = [])
    )
)]
pub async fn list_models(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    // Extract user context from authentication
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            let error =
                ErrorResponse::new("unauthorized", "UNAUTHORIZED", "Authentication required");
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new("auth_error", "UNAUTHORIZED", err.to_string());
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check permissions
    if !user_context.has_permission(&Permission::ReadModels) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Read models permission required",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    }

    // Return configured models, deduplicated by id and including alias names
    let models: Vec<ModelInfo> = collect_visible_model_names(&state.config)
        .into_iter()
        .map(|model_name| {
            ModelInfo {
                id: model_name,
                object: "model".to_string(),
                created: 1677610602, // Static timestamp
                owned_by: "ultrallm".to_string(),
            }
        })
        .collect();

    let response = ListModelsResponse {
        object: "list".to_string(),
        data: models,
    };

    (StatusCode::OK, Json(response)).into_response()
}
