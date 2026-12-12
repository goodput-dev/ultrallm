//! Cache management endpoints (LiteLLM compatible)

use axum::{extract::State, http::StatusCode, response::Json};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::proxy::server::AppState;

/// Cache ping response
#[derive(Serialize, ToSchema)]
pub struct CachePingResponse {
    pub status: String,
    pub cache_type: String,
    pub connected: bool,
}

/// Cache delete request
#[derive(Debug, Deserialize, ToSchema)]
pub struct CacheDeleteRequest {
    /// Keys to delete (values of the `x-litellm-cache-key` response header)
    pub keys: Option<Vec<String>>,
    /// Accepted for LiteLLM compatibility; keys already include their namespace
    pub namespace: Option<String>,
}

/// Cache delete response
#[derive(Serialize, ToSchema)]
pub struct CacheDeleteResponse {
    pub success: bool,
    pub deleted_count: usize,
    pub message: String,
}

/// Ping cache endpoint (LiteLLM compatible: /cache/ping)
///
/// Round-trips to the cache backend and returns its status.
#[utoipa::path(
    get,
    path = "/cache/ping",
    responses(
        (status = 200, description = "Cache ping result", body = CachePingResponse)
    ),
    tag = "cache"
)]
pub async fn cache_ping(State(state): State<AppState>) -> Json<CachePingResponse> {
    let Some(cache_manager) = &state.cache_manager else {
        return Json(CachePingResponse {
            status: "disabled".to_string(),
            cache_type: "none".to_string(),
            connected: false,
        });
    };
    let connected = match cache_manager.ping().await {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("cache ping failed: {e:#}");
            false
        }
    };
    Json(CachePingResponse {
        status: if connected { "healthy" } else { "unhealthy" }.to_string(),
        cache_type: cache_manager.type_name().to_string(),
        connected,
    })
}

/// Delete cache entries (LiteLLM compatible: /cache/delete)
///
/// Deletes the entries named in `keys`: the values of the `x-litellm-cache-key` response
/// header. Flushing the whole cache is not supported.
#[utoipa::path(
    post,
    path = "/cache/delete",
    request_body = CacheDeleteRequest,
    responses(
        (status = 200, description = "Cache deleted", body = CacheDeleteResponse),
        (status = 400, description = "No keys given", body = CacheDeleteResponse),
        (status = 501, description = "Cache not configured", body = CacheDeleteResponse)
    ),
    tag = "cache"
)]
pub async fn cache_delete(
    State(state): State<AppState>,
    Json(request): Json<CacheDeleteRequest>,
) -> (StatusCode, Json<CacheDeleteResponse>) {
    let Some(cache_manager) = &state.cache_manager else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(CacheDeleteResponse {
                success: false,
                deleted_count: 0,
                message: "Cache not configured".to_string(),
            }),
        );
    };
    let keys = request.keys.unwrap_or_default();
    if keys.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(CacheDeleteResponse {
                success: false,
                deleted_count: 0,
                message: "Pass the keys to delete (from the x-litellm-cache-key response \
                          header); flushing the whole cache is not supported"
                    .to_string(),
            }),
        );
    }
    let mut deleted = 0;
    for key in &keys {
        match cache_manager.delete(key).await {
            Ok(true) => deleted += 1,
            Ok(false) => {}
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(CacheDeleteResponse {
                        success: false,
                        deleted_count: deleted,
                        message: format!("Deleting {key} failed: {e}"),
                    }),
                )
            }
        }
    }
    (
        StatusCode::OK,
        Json(CacheDeleteResponse {
            success: true,
            deleted_count: deleted,
            message: format!("Deleted {deleted} of {} cache entries", keys.len()),
        }),
    )
}
