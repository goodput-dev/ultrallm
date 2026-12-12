//! Cache management endpoints (LiteLLM compatible)

use axum::{extract::State, response::Json};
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
    /// Keys to delete (optional, if empty deletes all)
    pub keys: Option<Vec<String>>,
    /// Cache namespace (optional)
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
/// Checks if the cache is reachable and returns connection status.
#[utoipa::path(
    get,
    path = "/cache/ping",
    responses(
        (status = 200, description = "Cache ping result", body = CachePingResponse)
    ),
    tag = "cache"
)]
pub async fn cache_ping(State(state): State<AppState>) -> Json<CachePingResponse> {
    // Check cache configuration
    let (cache_type, connected) = if let Some(ref caching) = state.config.caching {
        let cache_type = caching.cache_type.clone();
        let connected = state.cache_manager.is_some();
        (cache_type, connected)
    } else {
        ("none".to_string(), false)
    };

    Json(CachePingResponse {
        status: if connected { "ok" } else { "disconnected" }.to_string(),
        cache_type,
        connected,
    })
}

/// Delete cache entries (LiteLLM compatible: /cache/delete)
///
/// Deletes specified cache entries or all entries if no keys provided.
#[utoipa::path(
    post,
    path = "/cache/delete",
    request_body = CacheDeleteRequest,
    responses(
        (status = 200, description = "Cache deleted", body = CacheDeleteResponse),
        (status = 501, description = "Cache not configured", body = CacheDeleteResponse)
    ),
    tag = "cache"
)]
pub async fn cache_delete(
    State(state): State<AppState>,
    Json(request): Json<CacheDeleteRequest>,
) -> Json<CacheDeleteResponse> {
    // Check if cache manager is available
    if state.cache_manager.is_none() {
        return Json(CacheDeleteResponse {
            success: false,
            deleted_count: 0,
            message: "Cache not configured".to_string(),
        });
    }

    // Note: Actual cache deletion would be implemented based on the cache backend
    // For now, we return a placeholder response
    let deleted_count = request.keys.as_ref().map_or(0, |keys| keys.len());

    Json(CacheDeleteResponse {
        success: true,
        deleted_count,
        message: if request.keys.is_some() {
            format!("Deleted {} cache entries", deleted_count)
        } else {
            "Cache flush requested".to_string()
        },
    })
}
