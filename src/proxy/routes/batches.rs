//! Batch API endpoints (OpenAI compatible)
//! Supports asynchronous batch processing for large-scale requests

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Instant;
use utoipa::ToSchema;
use uuid::Uuid;

use super::ErrorResponse;
use crate::proxy::{auth::Permission, database::BatchJob, server::AppState};

/// Create batch request
#[derive(Deserialize, ToSchema)]
pub struct CreateBatchRequest {
    /// The ID of the input file that contains the requests
    pub input_file_id: String,
    /// The endpoint to use for all requests in the batch
    pub endpoint: String,
    /// The time frame within which the batch should be processed
    pub completion_window: String,
    /// Optional custom metadata for the batch
    pub metadata: Option<Value>,
}

/// Batch request counts
#[derive(Serialize, ToSchema)]
pub struct BatchRequestCounts {
    /// Number of requests in the batch
    pub total: i32,
    /// Number of requests that completed successfully
    pub completed: i32,
    /// Number of requests that failed
    pub failed: i32,
}

/// Batch object response (OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct BatchObject {
    /// The batch identifier
    pub id: String,
    /// The object type, which is always "batch"
    pub object: String,
    /// The endpoint used for all requests in the batch
    pub endpoint: String,
    /// The current status of the batch
    pub status: String,
    /// The ID of the input file
    pub input_file_id: String,
    /// The ID of the output file (if completed)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_file_id: Option<String>,
    /// The ID of the error file (if there were errors)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_file_id: Option<String>,
    /// The Unix timestamp (in seconds) for when the batch was created
    pub created_at: i64,
    /// The Unix timestamp (in seconds) for when the batch started processing
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_progress_at: Option<i64>,
    /// The Unix timestamp (in seconds) for when the batch will expire
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// The Unix timestamp (in seconds) for when the batch started finalizing
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finalizing_at: Option<i64>,
    /// The Unix timestamp (in seconds) for when the batch was completed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<i64>,
    /// The Unix timestamp (in seconds) for when the batch failed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<i64>,
    /// The Unix timestamp (in seconds) for when the batch expired
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expired_at: Option<i64>,
    /// The Unix timestamp (in seconds) for when the batch started cancelling
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelling_at: Option<i64>,
    /// The Unix timestamp (in seconds) for when the batch was cancelled
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled_at: Option<i64>,
    /// Request counts for the batch
    pub request_counts: BatchRequestCounts,
    /// Custom metadata for the batch
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
    /// Error details if the batch failed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Value>,
}

/// List batches response
#[derive(Serialize, ToSchema)]
pub struct ListBatchesResponse {
    pub object: String,
    pub data: Vec<BatchObject>,
    pub first_id: Option<String>,
    pub last_id: Option<String>,
    pub has_more: bool,
}

/// List batches query parameters
#[derive(Deserialize, ToSchema)]
pub struct ListBatchesParams {
    /// A cursor for use in pagination
    pub after: Option<String>,
    /// Number of batches to retrieve
    pub limit: Option<i32>,
}

/// Convert a BatchJob to a BatchObject response
fn batch_job_to_object(job: &BatchJob) -> BatchObject {
    BatchObject {
        id: job.id.clone(),
        object: "batch".to_string(),
        endpoint: job.endpoint.clone(),
        status: job.status.clone(),
        input_file_id: job.input_file_id.clone().unwrap_or_default(),
        output_file_id: job.output_file_id.clone(),
        error_file_id: job.error_file_id.clone(),
        created_at: job.created_at.timestamp(),
        in_progress_at: job.in_progress_at.map(|t| t.timestamp()),
        expires_at: job.expires_at.map(|t| t.timestamp()),
        finalizing_at: job.finalizing_at.map(|t| t.timestamp()),
        completed_at: job.completed_at.map(|t| t.timestamp()),
        failed_at: if job.status == "failed" {
            job.completed_at.map(|t| t.timestamp())
        } else {
            None
        },
        expired_at: None,
        cancelling_at: None,
        cancelled_at: job.cancelled_at.map(|t| t.timestamp()),
        request_counts: BatchRequestCounts {
            total: job.request_count,
            completed: job.completed_count,
            failed: job.failed_count,
        },
        metadata: job
            .metadata
            .as_ref()
            .and_then(|m| serde_json::from_str(m).ok()),
        errors: job
            .errors
            .as_ref()
            .and_then(|e| serde_json::from_str(e).ok()),
    }
}

fn can_access_batch(
    user_context: &crate::proxy::auth::UserContext,
    owner_user_id: Option<&str>,
    owner_api_key_id: Option<&str>,
) -> bool {
    if user_context.is_admin {
        return true;
    }

    if let Some(user_id) = user_context.user_id {
        let user_id = user_id.to_string();
        if owner_user_id == Some(user_id.as_str()) {
            return true;
        }
    }

    if let Some(api_key_id) = user_context.api_key_id {
        let api_key_id = api_key_id.to_string();
        if owner_api_key_id == Some(api_key_id.as_str()) {
            return true;
        }
    }

    owner_user_id.is_none() && owner_api_key_id.is_none() && user_context.api_key_id.is_some()
}

/// Extract user context from headers
async fn extract_user_context(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Option<crate::proxy::auth::UserContext>, crate::proxy::auth::AuthError> {
    use crate::proxy::auth::{AuthError, UserContext};

    let auth_header = headers.get("authorization").and_then(|h| h.to_str().ok());

    match state.auth_service.authenticate_request(auth_header).await? {
        crate::proxy::auth::AuthResult::User(user) => Ok(Some(UserContext::from_user(&user))),
        crate::proxy::auth::AuthResult::ApiKey(api_key, user) => {
            Ok(Some(UserContext::from_api_key(&api_key, user.as_ref())?))
        }
        crate::proxy::auth::AuthResult::MasterKey => Ok(Some(UserContext::from_master_key())),
        crate::proxy::auth::AuthResult::None => Ok(None),
        crate::proxy::auth::AuthResult::Failed(_msg) => Err(AuthError::InvalidCredentials),
    }
}

/// Create a batch
///
/// Creates and executes a batch from an uploaded file of requests.
#[utoipa::path(
    post,
    path = "/v1/batches",
    request_body = CreateBatchRequest,
    responses(
        (status = 200, description = "Batch created successfully", body = BatchObject),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 404, description = "Input file not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Batches",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn create_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateBatchRequest>,
) -> impl IntoResponse {
    let start_time = Instant::now();

    // Extract user context from authentication
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            let error =
                ErrorResponse::new("unauthorized", "UNAUTHORIZED", "Authentication required");
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new("auth_error", "UNAUTHORIZED", err.to_string());
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Check permissions
    if !user_context.has_permission(&Permission::ChatCompletions) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Batch API permission required",
        );
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Validate endpoint
    let valid_endpoints = ["/v1/chat/completions", "/v1/embeddings", "/v1/completions"];
    if !valid_endpoints.contains(&request.endpoint.as_str()) {
        let error = ErrorResponse::new(
            "invalid_endpoint",
            "BAD_REQUEST",
            format!("Endpoint must be one of: {:?}", valid_endpoints),
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Validate completion window
    if request.completion_window != "24h" {
        let error = ErrorResponse::new(
            "invalid_completion_window",
            "BAD_REQUEST",
            "Completion window must be '24h'",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Validate the input file exists
    let batch_file_repo = state.database.batch_files();
    let input_file = match batch_file_repo.get(&request.input_file_id).await {
        Ok(Some(file)) => file,
        Ok(None) => {
            let error = ErrorResponse::new(
                "file_not_found",
                "NOT_FOUND",
                format!("Input file {} not found", request.input_file_id),
            );
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        Err(err) => {
            tracing::error!("Failed to query input file: {}", err);
            let error = ErrorResponse::new(
                "database_error",
                "INTERNAL_SERVER_ERROR",
                "Failed to validate input file",
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    if !user_context.is_admin
        && !can_access_batch(&user_context, input_file.user_id.as_deref(), None)
    {
        let error = ErrorResponse::new(
            "file_not_found",
            "NOT_FOUND",
            format!("Input file {} not found", request.input_file_id),
        );
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Validate file is for batch purpose
    if input_file.purpose != "batch" {
        let error = ErrorResponse::new(
            "invalid_file_purpose",
            "BAD_REQUEST",
            "Input file must have purpose 'batch'",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Generate batch ID
    let batch_id = format!("batch_{}", Uuid::new_v4().to_string().replace("-", ""));
    let now = Utc::now();
    let expires_at = now + chrono::Duration::hours(24);

    // Create batch job record
    let batch_job = BatchJob {
        id: batch_id.clone(),
        user_id: user_context.user_id.map(|u| u.to_string()),
        api_key_id: user_context.api_key_id.map(|k| k.to_string()),
        endpoint: request.endpoint.clone(),
        status: "validating".to_string(),
        input_file_id: Some(request.input_file_id.clone()),
        output_file_id: None,
        error_file_id: None,
        request_count: 0,
        completed_count: 0,
        failed_count: 0,
        completion_window: request.completion_window.clone(),
        metadata: request
            .metadata
            .as_ref()
            .map(|m| serde_json::to_string(m).unwrap_or_default()),
        errors: None,
        created_at: now,
        in_progress_at: None,
        finalizing_at: None,
        completed_at: None,
        expires_at: Some(expires_at),
        cancelled_at: None,
    };

    // Store batch in database
    let batch_job_repo = state.database.batch_jobs();
    if let Err(err) = batch_job_repo.create(&batch_job).await {
        tracing::error!("Failed to create batch job: {}", err);
        let error = ErrorResponse::new(
            "database_error",
            "INTERNAL_SERVER_ERROR",
            "Failed to create batch job",
        );
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let elapsed = start_time.elapsed();
    tracing::info!(
        "Batch created in {:?}: {} for endpoint {} by user {:?}",
        elapsed,
        batch_id,
        request.endpoint,
        user_context.user_id
    );

    let batch_object = BatchObject {
        id: batch_id,
        object: "batch".to_string(),
        endpoint: request.endpoint,
        status: "validating".to_string(),
        input_file_id: request.input_file_id,
        output_file_id: None,
        error_file_id: None,
        created_at: now.timestamp(),
        in_progress_at: None,
        expires_at: Some(expires_at.timestamp()),
        finalizing_at: None,
        completed_at: None,
        failed_at: None,
        expired_at: None,
        cancelling_at: None,
        cancelled_at: None,
        request_counts: BatchRequestCounts {
            total: 0,
            completed: 0,
            failed: 0,
        },
        metadata: request.metadata,
        errors: None,
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(batch_object).unwrap()),
    )
        .into_response()
}

/// Retrieve a batch
///
/// Retrieves a batch.
#[utoipa::path(
    get,
    path = "/v1/batches/{batch_id}",
    params(
        ("batch_id" = String, Path, description = "The ID of the batch to retrieve")
    ),
    responses(
        (status = 200, description = "Batch object", body = BatchObject),
        (status = 404, description = "Batch not found", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
    ),
    tag = "Batches",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn retrieve_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(batch_id): Path<String>,
) -> impl IntoResponse {
    // Extract user context from authentication
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            let error =
                ErrorResponse::new("unauthorized", "UNAUTHORIZED", "Authentication required");
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new("auth_error", "UNAUTHORIZED", err.to_string());
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Query the database for the batch
    let batch_job_repo = state.database.batch_jobs();
    let batch_job = match batch_job_repo.get(&batch_id).await {
        Ok(Some(job)) => job,
        Ok(None) => {
            let error = ErrorResponse::new(
                "not_found",
                "NOT_FOUND",
                format!("Batch {} not found", batch_id),
            );
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        Err(err) => {
            tracing::error!("Failed to retrieve batch: {}", err);
            let error = ErrorResponse::new(
                "database_error",
                "INTERNAL_SERVER_ERROR",
                "Failed to retrieve batch",
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Check user has access to this batch
    if !can_access_batch(
        &user_context,
        batch_job.user_id.as_deref(),
        batch_job.api_key_id.as_deref(),
    ) {
        let error = ErrorResponse::new(
            "not_found",
            "NOT_FOUND",
            format!("Batch {} not found", batch_id),
        );
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let batch_object = batch_job_to_object(&batch_job);
    (
        StatusCode::OK,
        Json(serde_json::to_value(batch_object).unwrap()),
    )
        .into_response()
}

/// Cancel a batch
///
/// Cancels an in-progress batch.
#[utoipa::path(
    post,
    path = "/v1/batches/{batch_id}/cancel",
    params(
        ("batch_id" = String, Path, description = "The ID of the batch to cancel")
    ),
    responses(
        (status = 200, description = "Batch cancelled", body = BatchObject),
        (status = 404, description = "Batch not found", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 400, description = "Batch cannot be cancelled", body = ErrorResponse),
    ),
    tag = "Batches",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn cancel_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(batch_id): Path<String>,
) -> impl IntoResponse {
    // Extract user context from authentication
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            let error =
                ErrorResponse::new("unauthorized", "UNAUTHORIZED", "Authentication required");
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new("auth_error", "UNAUTHORIZED", err.to_string());
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Query the database for the batch
    let batch_job_repo = state.database.batch_jobs();
    let batch_job = match batch_job_repo.get(&batch_id).await {
        Ok(Some(job)) => job,
        Ok(None) => {
            let error = ErrorResponse::new(
                "not_found",
                "NOT_FOUND",
                format!("Batch {} not found", batch_id),
            );
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        Err(err) => {
            tracing::error!("Failed to retrieve batch: {}", err);
            let error = ErrorResponse::new(
                "database_error",
                "INTERNAL_SERVER_ERROR",
                "Failed to retrieve batch",
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Check user has access to this batch
    if !can_access_batch(
        &user_context,
        batch_job.user_id.as_deref(),
        batch_job.api_key_id.as_deref(),
    ) {
        let error = ErrorResponse::new(
            "not_found",
            "NOT_FOUND",
            format!("Batch {} not found", batch_id),
        );
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Check if batch is in a cancellable state
    let cancellable_states = ["validating", "in_progress"];
    if !cancellable_states.contains(&batch_job.status.as_str()) {
        let error = ErrorResponse::new(
            "batch_not_cancellable",
            "BAD_REQUEST",
            format!("Batch in status '{}' cannot be cancelled", batch_job.status),
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Update batch status to cancelled
    if let Err(err) = batch_job_repo.set_cancelled(&batch_id).await {
        tracing::error!("Failed to cancel batch: {}", err);
        let error = ErrorResponse::new(
            "database_error",
            "INTERNAL_SERVER_ERROR",
            "Failed to cancel batch",
        );
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Retrieve updated batch
    let updated_batch = match batch_job_repo.get(&batch_id).await {
        Ok(Some(job)) => job,
        Ok(None) | Err(_) => {
            // Return the original with updated status
            let mut cancelled_job = batch_job;
            cancelled_job.status = "cancelled".to_string();
            cancelled_job.cancelled_at = Some(Utc::now());
            cancelled_job
        }
    };

    let batch_object = batch_job_to_object(&updated_batch);
    (
        StatusCode::OK,
        Json(serde_json::to_value(batch_object).unwrap()),
    )
        .into_response()
}

/// List batches
///
/// List your organization's batches.
#[utoipa::path(
    get,
    path = "/v1/batches",
    params(
        ("after" = Option<String>, Query, description = "A cursor for use in pagination"),
        ("limit" = Option<i32>, Query, description = "Number of batches to retrieve (default 20, max 100)")
    ),
    responses(
        (status = 200, description = "List of batches", body = ListBatchesResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Batches",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn list_batches(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ListBatchesParams>,
) -> impl IntoResponse {
    // Extract user context from authentication
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            let error =
                ErrorResponse::new("unauthorized", "UNAUTHORIZED", "Authentication required");
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new("auth_error", "UNAUTHORIZED", err.to_string());
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Set limit (max 100, default 20)
    let limit = params.limit.unwrap_or(20).min(100) as i64;

    // Query batches from database
    let batch_job_repo = state.database.batch_jobs();
    let batches = if let Some(user_id) = user_context.user_id {
        match batch_job_repo
            .get_by_user(&user_id.to_string(), limit + 1, params.after.as_deref())
            .await
        {
            Ok(jobs) => jobs,
            Err(err) => {
                tracing::error!("Failed to list batches: {}", err);
                let error = ErrorResponse::new(
                    "database_error",
                    "INTERNAL_SERVER_ERROR",
                    "Failed to list batches",
                );
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::to_value(error).unwrap()),
                )
                    .into_response();
            }
        }
    } else if let Some(api_key_id) = user_context.api_key_id {
        match batch_job_repo
            .get_all(limit + 1, params.after.as_deref())
            .await
        {
            Ok(jobs) => {
                let api_key_id = api_key_id.to_string();
                jobs.into_iter()
                    .filter(|job| job.api_key_id.as_deref() == Some(api_key_id.as_str()))
                    .collect()
            }
            Err(err) => {
                tracing::error!("Failed to list batches: {}", err);
                let error = ErrorResponse::new(
                    "database_error",
                    "INTERNAL_SERVER_ERROR",
                    "Failed to list batches",
                );
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::to_value(error).unwrap()),
                )
                    .into_response();
            }
        }
    } else if user_context.is_admin {
        match batch_job_repo
            .get_all(limit + 1, params.after.as_deref())
            .await
        {
            Ok(jobs) => jobs,
            Err(err) => {
                tracing::error!("Failed to list batches: {}", err);
                let error = ErrorResponse::new(
                    "database_error",
                    "INTERNAL_SERVER_ERROR",
                    "Failed to list batches",
                );
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::to_value(error).unwrap()),
                )
                    .into_response();
            }
        }
    } else {
        let error = ErrorResponse::new("unauthorized", "UNAUTHORIZED", "Authentication required");
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    };

    // Check if there are more results
    let has_more = batches.len() > limit as usize;
    let batches: Vec<_> = batches.into_iter().take(limit as usize).collect();

    let first_id = batches.first().map(|b| b.id.clone());
    let last_id = batches.last().map(|b| b.id.clone());

    let data: Vec<BatchObject> = batches.iter().map(batch_job_to_object).collect();

    let response = ListBatchesResponse {
        object: "list".to_string(),
        data,
        first_id,
        last_id,
        has_more,
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(response).unwrap()),
    )
        .into_response()
}
