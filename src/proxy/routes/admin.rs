//! Admin API endpoints

use axum::{
    extract::{Extension, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{ErrorResponse, SuccessResponse};
use crate::proxy::auth::AuthResult;
use crate::proxy::server::AppState;

/// Paginated response wrapper
#[derive(Serialize, ToSchema)]
pub struct PaginatedResponse<T: Serialize> {
    pub data: Vec<T>,
    pub total: i64,
    pub page: i32,
    pub per_page: i32,
    pub total_pages: i32,
}

impl<T: Serialize> PaginatedResponse<T> {
    pub fn new(data: Vec<T>, total: i64, page: i32, per_page: i32) -> Self {
        let total_pages = if per_page > 0 {
            ((total as f64) / (per_page as f64)).ceil() as i32
        } else {
            0
        };
        Self {
            data,
            total,
            page,
            per_page,
            total_pages,
        }
    }
}

/// Query parameters for pagination
#[derive(Deserialize, ToSchema, utoipa::IntoParams)]
pub struct PaginationQuery {
    /// Offset for pagination (legacy support)
    pub offset: Option<i64>,
    /// Limit for pagination (legacy support)
    pub limit: Option<i64>,
    /// Page number (1-indexed)
    pub page: Option<i32>,
    /// Items per page
    pub per_page: Option<i32>,
}

impl PaginationQuery {
    /// Get offset and limit from query params, supporting both page/per_page and offset/limit
    pub fn get_offset_limit(&self) -> (i64, i64) {
        // Prefer page/per_page if provided
        if let (Some(page), Some(per_page)) = (self.page, self.per_page) {
            let page = page.max(1); // Ensure page is at least 1
            let per_page = per_page.clamp(1, 100); // Clamp per_page between 1 and 100
            let offset = ((page - 1) * per_page) as i64;
            (offset, per_page as i64)
        } else {
            // Fall back to offset/limit
            let offset = self.offset.unwrap_or(0).max(0);
            let limit = self.limit.unwrap_or(50).clamp(1, 100);
            (offset, limit)
        }
    }

    /// Get page and per_page values
    pub fn get_page_info(&self, offset: i64, limit: i64) -> (i32, i32) {
        if let (Some(page), Some(per_page)) = (self.page, self.per_page) {
            (page.max(1), per_page.clamp(1, 100))
        } else {
            // Calculate page from offset/limit
            let per_page = limit as i32;
            let page = if per_page > 0 {
                (offset as i32 / per_page) + 1
            } else {
                1
            };
            (page, per_page)
        }
    }
}

/// User creation request
#[derive(Deserialize, ToSchema)]
pub struct CreateUserRequest {
    pub email: String,
    pub username: String,
    pub password: String,
    pub is_admin: Option<bool>,
}

/// API key creation request
#[derive(Deserialize, ToSchema)]
pub struct CreateApiKeyRequest {
    pub user_id: Option<uuid::Uuid>,
    pub key_name: String,
    pub permissions: Vec<String>,
    pub max_budget: Option<f64>,
    pub rate_limit_rpm: Option<i32>,
    pub rate_limit_tpm: Option<i32>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// List users
pub async fn list_users(
    State(state): State<AppState>,
    Query(query): Query<PaginationQuery>,
) -> impl IntoResponse {
    let (offset, limit) = query.get_offset_limit();
    let (page, per_page) = query.get_page_info(offset, limit);

    // Get total count
    let total = state.database.users().count().await.unwrap_or(0);

    match state.database.users().list(offset, limit).await {
        Ok(users) => {
            let public_users: Vec<_> = users.into_iter().map(|u| u.to_public()).collect();
            let response = PaginatedResponse::new(public_users, total, page, per_page);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "list_users_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Create user
pub async fn create_user(
    State(state): State<AppState>,
    Json(request): Json<CreateUserRequest>,
) -> impl IntoResponse {
    match state
        .auth_service
        .register(
            request.email,
            request.username,
            request.password,
            request.is_admin.unwrap_or(false),
        )
        .await
    {
        Ok(user) => (
            StatusCode::CREATED,
            Json(SuccessResponse::new(user.to_public())),
        )
            .into_response(),
        Err(err) => {
            let error = ErrorResponse::new("create_user_failed", "BAD_REQUEST", err.to_string());
            (StatusCode::BAD_REQUEST, Json(error)).into_response()
        }
    }
}

/// Get user by ID
pub async fn get_user(
    State(state): State<AppState>,
    Path(user_id): Path<uuid::Uuid>,
) -> impl IntoResponse {
    match state.database.users().find_by_id(user_id).await {
        Ok(Some(user)) => {
            (StatusCode::OK, Json(SuccessResponse::new(user.to_public()))).into_response()
        }
        Ok(None) => {
            let error = ErrorResponse::new("user_not_found", "NOT_FOUND", "User not found");
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
        Err(err) => {
            let error =
                ErrorResponse::new("get_user_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// User update request
#[derive(Deserialize, ToSchema)]
pub struct UpdateUserRequest {
    pub email: Option<String>,
    pub username: Option<String>,
    pub is_active: Option<bool>,
    pub is_admin: Option<bool>,
}

/// Update user
pub async fn update_user(
    State(state): State<AppState>,
    Path(user_id): Path<uuid::Uuid>,
    Json(request): Json<UpdateUserRequest>,
) -> impl IntoResponse {
    let update_data = crate::proxy::database::models::UpdateUser {
        email: request.email,
        username: request.username,
        is_active: request.is_active,
        is_admin: request.is_admin,
    };

    match state.database.users().update(user_id, update_data).await {
        Ok(user) => (StatusCode::OK, Json(SuccessResponse::new(user.to_public()))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "update_user_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Delete user
pub async fn delete_user(
    State(state): State<AppState>,
    Path(user_id): Path<uuid::Uuid>,
) -> impl IntoResponse {
    match state.database.users().delete(user_id).await {
        Ok(_) => {
            let response = serde_json::json!({"message": "User deleted successfully"});
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "delete_user_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Query params for API keys list
#[derive(Deserialize, ToSchema)]
pub struct ApiKeyListQuery {
    /// Offset for pagination (legacy support)
    pub offset: Option<i64>,
    /// Limit for pagination (legacy support)
    pub limit: Option<i64>,
    /// Page number (1-indexed)
    pub page: Option<i32>,
    /// Items per page
    pub per_page: Option<i32>,
    /// Filter by user ID
    pub user_id: Option<uuid::Uuid>,
}

/// List API keys
pub async fn list_api_keys(
    State(state): State<AppState>,
    Query(query): Query<ApiKeyListQuery>,
) -> impl IntoResponse {
    let pagination = PaginationQuery {
        offset: query.offset,
        limit: query.limit,
        page: query.page,
        per_page: query.per_page,
    };
    let (offset, limit) = pagination.get_offset_limit();
    let (page, per_page) = pagination.get_page_info(offset, limit);

    // Get total count
    let total = state.database.api_keys().count().await.unwrap_or(0);

    // If user_id filter is provided, use find_by_user_id
    let result = if let Some(user_id) = query.user_id {
        state.database.api_keys().find_by_user_id(user_id).await
    } else {
        state.database.api_keys().list(offset, limit).await
    };

    match result {
        Ok(api_keys) => {
            let masked_keys: Vec<_> = api_keys.into_iter().map(|k| k.to_masked()).collect();
            let response = PaginatedResponse::new(masked_keys, total, page, per_page);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "list_api_keys_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Create API key
pub async fn create_api_key(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Json(request): Json<CreateApiKeyRequest>,
) -> impl IntoResponse {
    let resolved_user_id = request.user_id.or(match auth_result {
        AuthResult::User(user) => Some(user.id),
        AuthResult::ApiKey(_, Some(user)) => Some(user.id),
        _ => None,
    });

    let Some(user_id) = resolved_user_id else {
        let error = ErrorResponse::new(
            "missing_user_id",
            "BAD_REQUEST",
            "user_id is required when a user context is not available",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    };

    match state
        .auth_service
        .create_api_key(
            user_id,
            request.key_name,
            request.permissions,
            request.max_budget,
            request.rate_limit_rpm,
            request.rate_limit_tpm,
            request.expires_at,
        )
        .await
    {
        Ok((key, api_key_record)) => {
            let response = serde_json::json!({
                "id": api_key_record.id,
                "key": key,
                "key_name": api_key_record.key_name,
                "created_at": api_key_record.created_at
            });
            (StatusCode::CREATED, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new("create_api_key_failed", "BAD_REQUEST", err.to_string());
            (StatusCode::BAD_REQUEST, Json(error)).into_response()
        }
    }
}

/// Get API key by ID
pub async fn get_api_key(
    State(state): State<AppState>,
    Path(key_id): Path<uuid::Uuid>,
) -> impl IntoResponse {
    match state.database.api_keys().find_by_id(key_id).await {
        Ok(Some(api_key)) => (
            StatusCode::OK,
            Json(SuccessResponse::new(api_key.to_masked())),
        )
            .into_response(),
        Ok(None) => {
            let error = ErrorResponse::new("api_key_not_found", "NOT_FOUND", "API key not found");
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "get_api_key_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Delete API key
pub async fn delete_api_key(
    State(state): State<AppState>,
    Path(key_id): Path<uuid::Uuid>,
) -> impl IntoResponse {
    match state.auth_service.revoke_api_key(key_id).await {
        Ok(_) => {
            let response = serde_json::json!({"message": "API key revoked successfully"});
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "delete_api_key_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Update API key request
#[derive(Deserialize, ToSchema)]
pub struct UpdateApiKeyRequest {
    /// Key ID (for LiteLLM compatibility)
    pub key: Option<uuid::Uuid>,
    /// Is key active
    pub is_active: Option<bool>,
}

/// Update API key (LiteLLM compatible: POST /key/update)
///
/// Currently supports updating the is_active status of an API key.
pub async fn update_api_key(
    State(state): State<AppState>,
    Json(request): Json<UpdateApiKeyRequest>,
) -> impl IntoResponse {
    // Get key ID from request body (LiteLLM style)
    let key_id = match request.key {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "missing_key_id",
                "BAD_REQUEST",
                "Key ID is required in the 'key' field",
            );
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    // Determine the new is_active status
    let is_active = request.is_active.unwrap_or(true);

    // Update the key
    match state.database.api_keys().update(key_id, is_active).await {
        Ok(updated_key) => {
            let response = serde_json::json!({
                "message": "API key updated successfully",
                "key_id": key_id,
                "is_active": updated_key.is_active,
            });
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "update_api_key_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Metrics summary response matching UI expectations
#[derive(Serialize, ToSchema)]
pub struct MetricsSummary {
    pub total_requests: i64,
    pub total_tokens: i64,
    pub total_cost: f64,
    pub avg_latency_ms: f64,
    pub success_rate: f64,
    pub active_users: i64,
    pub active_keys: i64,
}

/// Get metrics
pub async fn get_metrics(State(state): State<AppState>) -> impl IntoResponse {
    // Gather metrics from various sources
    let active_users = state.database.users().count().await.unwrap_or(0);
    let active_keys = state.database.api_keys().count().await.unwrap_or(0);
    let total_requests = state.database.request_logs().count().await.unwrap_or(0);

    // Get dashboard metrics for the last 24 hours from database
    let end = chrono::Utc::now();
    let start = end - chrono::Duration::hours(24);

    let dashboard_metrics = state
        .database
        .metrics()
        .get_dashboard_metrics(start, end)
        .await
        .unwrap_or_default();

    // Extract specific metrics from dashboard_metrics
    let total_tokens = dashboard_metrics
        .get("total_tokens")
        .copied()
        .unwrap_or(0.0) as i64;
    let total_cost = dashboard_metrics.get("total_cost").copied().unwrap_or(0.0);
    let avg_latency_ms = dashboard_metrics
        .get("avg_latency_ms")
        .copied()
        .unwrap_or(0.0);
    let success_rate = dashboard_metrics
        .get("success_rate")
        .copied()
        .unwrap_or(100.0);

    let response = MetricsSummary {
        total_requests,
        total_tokens,
        total_cost,
        avg_latency_ms,
        success_rate,
        active_users,
        active_keys,
    };

    (StatusCode::OK, Json(response)).into_response()
}

/// Query parameters for request logs
#[derive(Deserialize, ToSchema)]
pub struct RequestLogsQuery {
    pub offset: Option<i64>,
    pub limit: Option<i64>,
    pub page: Option<i32>,
    pub per_page: Option<i32>,
    pub user_id: Option<uuid::Uuid>,
    pub start_date: Option<String>, // ISO 8601 format
    pub end_date: Option<String>,   // ISO 8601 format
    pub model: Option<String>,
    pub provider: Option<String>,
    pub status: Option<String>,
}

/// Get request logs
pub async fn get_request_logs(
    State(state): State<AppState>,
    Query(query): Query<RequestLogsQuery>,
) -> impl IntoResponse {
    let pagination = PaginationQuery {
        offset: query.offset,
        limit: query.limit,
        page: query.page,
        per_page: query.per_page,
    };
    let (offset, limit) = pagination.get_offset_limit();
    let (page, per_page) = pagination.get_page_info(offset, limit);

    // Get total count
    let total = state.database.request_logs().count().await.unwrap_or(0);

    // Parse dates or use defaults (last 24 hours)
    let end = if let Some(end_str) = &query.end_date {
        chrono::DateTime::parse_from_rfc3339(end_str)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .unwrap_or_else(|_| chrono::Utc::now())
    } else {
        chrono::Utc::now()
    };

    let start = if let Some(start_str) = &query.start_date {
        chrono::DateTime::parse_from_rfc3339(start_str)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .unwrap_or_else(|_| end - chrono::Duration::hours(24))
    } else {
        end - chrono::Duration::hours(24)
    };

    // Fetch logs based on user_id or date range
    let logs = if let Some(user_id) = query.user_id {
        state
            .database
            .request_logs()
            .find_by_user_id(user_id, offset, limit)
            .await
    } else {
        state
            .database
            .request_logs()
            .find_by_date_range(start, end, offset, limit)
            .await
    };

    match logs {
        Ok(logs) => {
            let response = PaginatedResponse::new(logs, total, page, per_page);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "get_request_logs_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}
