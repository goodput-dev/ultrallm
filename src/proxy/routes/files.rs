//! File management API endpoints (OpenAI compatible)
//! Supports file upload and retrieval for batch processing

use axum::{
    body::Body,
    extract::{Multipart, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Instant;
use utoipa::ToSchema;
use uuid::Uuid;

use super::ErrorResponse;
use crate::proxy::{
    auth::{Permission, UserContext},
    database::BatchFile,
    server::AppState,
};

/// File upload request
#[derive(Deserialize, ToSchema)]
pub struct FileUploadRequest {
    /// The file content (base64 encoded for JSON API)
    pub file: String,
    /// The intended purpose of the uploaded file.
    /// Use "batch" for Batch API, "fine-tune" for fine-tuning
    pub purpose: String,
    /// Optional filename
    pub filename: Option<String>,
}

/// File object response (OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct FileObject {
    /// The file identifier
    pub id: String,
    /// The object type, which is always "file"
    pub object: String,
    /// The size of the file, in bytes
    pub bytes: i64,
    /// The Unix timestamp (in seconds) for when the file was created
    pub created_at: i64,
    /// The name of the file
    pub filename: String,
    /// The intended purpose of the file
    pub purpose: String,
    /// The current status of the file
    pub status: String,
    /// For fine-tuning, additional details about the status
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_details: Option<String>,
}

/// List files response
#[derive(Serialize, ToSchema)]
pub struct ListFilesResponse {
    pub object: String,
    pub data: Vec<FileObject>,
}

/// List files query parameters
#[derive(Deserialize, ToSchema)]
pub struct ListFilesParams {
    /// Filter by purpose
    pub purpose: Option<String>,
    /// Maximum number of files
    pub limit: Option<i64>,
}

/// Delete file response
#[derive(Serialize, ToSchema)]
pub struct DeleteFileResponse {
    pub id: String,
    pub object: String,
    pub deleted: bool,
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

fn unauthorized(message: impl Into<String>) -> axum::response::Response {
    let error = ErrorResponse::new("unauthorized", "UNAUTHORIZED", message.into());
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::to_value(error).unwrap()),
    )
        .into_response()
}

fn internal_error(message: impl Into<String>) -> axum::response::Response {
    let error = ErrorResponse::new("internal_error", "INTERNAL_SERVER_ERROR", message.into());
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::to_value(error).unwrap()),
    )
        .into_response()
}

fn not_found(message: impl Into<String>) -> axum::response::Response {
    let error = ErrorResponse::new("not_found", "NOT_FOUND", message.into());
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::to_value(error).unwrap()),
    )
        .into_response()
}

fn bad_request(message: impl Into<String>) -> axum::response::Response {
    let error = ErrorResponse::new("bad_request", "BAD_REQUEST", message.into());
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::to_value(error).unwrap()),
    )
        .into_response()
}

fn can_access_file(user_context: &UserContext, owner_user_id: Option<&str>) -> bool {
    if user_context.is_admin {
        return true;
    }

    match (user_context.user_id, owner_user_id) {
        (Some(user_id), Some(owner_id)) => {
            let user_id = user_id.to_string();
            owner_id == user_id
        }
        (None, None) if user_context.api_key_id.is_some() => true,
        _ => false,
    }
}

fn file_to_object(file: &BatchFile) -> FileObject {
    FileObject {
        id: file.id.clone(),
        object: "file".to_string(),
        bytes: file.bytes,
        created_at: file.created_at.timestamp(),
        filename: file.filename.clone(),
        purpose: file.purpose.clone(),
        status: file.status.clone(),
        status_details: None,
    }
}

/// Validate file_id to prevent path traversal attacks.
/// Valid file IDs must match the pattern: file-[32 hex chars]
fn validate_file_id(file_id: &str) -> Result<(), &'static str> {
    // Check for path traversal attempts
    if file_id.contains("..") || file_id.contains('/') || file_id.contains('\\') {
        return Err("Invalid file ID: path traversal detected");
    }

    // Validate format: must be "file-" followed by 32 hex characters
    if !file_id.starts_with("file-") {
        return Err("Invalid file ID format: must start with 'file-'");
    }

    let hex_part = &file_id[5..]; // Skip "file-" prefix
    if hex_part.len() != 32 {
        return Err("Invalid file ID format: must be file-[32 hex chars]");
    }

    if !hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid file ID format: must contain only hex characters");
    }

    Ok(())
}

/// Get file storage path (only call after validate_file_id succeeds)
fn get_storage_path(file_id: &str) -> PathBuf {
    let storage_dir = std::env::var("ULTRALLM_FILE_STORAGE")
        .unwrap_or_else(|_| "/tmp/ultrallm_files".to_string());
    PathBuf::from(storage_dir).join(file_id)
}

/// Sanitize filename for use in Content-Disposition header
///
/// SECURITY: Removes CRLF characters that could enable HTTP header injection,
/// and escapes special characters that could break the header format.
fn sanitize_filename(filename: &str) -> String {
    filename
        .replace(['\r', '\n'], "") // Remove newlines
        .replace('"', "'") // Replace quotes with single quotes
        .replace('\\', "_") // Replace backslashes with underscores
        .replace('\0', "") // Remove null bytes
        .chars()
        .filter(|c| !c.is_control()) // Remove other control characters
        .collect()
}

/// Upload a file
///
/// Upload a file that can be used across various endpoints.
#[utoipa::path(
    post,
    path = "/v1/files",
    request_body = FileUploadRequest,
    responses(
        (status = 200, description = "File uploaded successfully", body = FileObject),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 413, description = "File too large", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Files",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn upload_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> impl IntoResponse {
    let start_time = Instant::now();

    // Extract user context from authentication
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => return unauthorized("Authentication required"),
        Err(err) => return unauthorized(err.to_string()),
    };

    // Check permissions
    if !user_context.has_permission(&Permission::ChatCompletions) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "File upload permission required",
        );
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let mut purpose: Option<String> = None;
    let mut filename: Option<String> = None;
    let mut file_content: Option<Vec<u8>> = None;

    loop {
        let maybe_field = match multipart.next_field().await {
            Ok(field) => field,
            Err(err) => {
                let error = ErrorResponse::new(
                    "invalid_multipart",
                    "BAD_REQUEST",
                    format!("Invalid multipart form data: {}", err),
                );
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::to_value(error).unwrap()),
                )
                    .into_response();
            }
        };

        let Some(field) = maybe_field else {
            break;
        };

        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            "purpose" => match field.text().await {
                Ok(value) => purpose = Some(value),
                Err(err) => {
                    let error = ErrorResponse::new(
                        "invalid_purpose",
                        "BAD_REQUEST",
                        format!("Failed to parse purpose: {}", err),
                    );
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::to_value(error).unwrap()),
                    )
                        .into_response();
                }
            },
            "filename" => match field.text().await {
                Ok(value) => filename = Some(value),
                Err(err) => {
                    let error = ErrorResponse::new(
                        "invalid_filename",
                        "BAD_REQUEST",
                        format!("Failed to parse filename: {}", err),
                    );
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::to_value(error).unwrap()),
                    )
                        .into_response();
                }
            },
            "file" => {
                if filename.is_none() {
                    filename = field.file_name().map(ToString::to_string);
                }
                match field.bytes().await {
                    Ok(bytes) => file_content = Some(bytes.to_vec()),
                    Err(err) => {
                        let error = ErrorResponse::new(
                            "invalid_file",
                            "BAD_REQUEST",
                            format!("Failed to read uploaded file: {}", err),
                        );
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(serde_json::to_value(error).unwrap()),
                        )
                            .into_response();
                    }
                }
            }
            _ => {}
        }
    }

    let Some(purpose) = purpose else {
        let error = ErrorResponse::new(
            "invalid_request",
            "BAD_REQUEST",
            "Missing required field: purpose",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    };

    let valid_purposes = ["batch", "fine-tune", "assistants"];
    if !valid_purposes.contains(&purpose.as_str()) {
        let error = ErrorResponse::new(
            "invalid_purpose",
            "BAD_REQUEST",
            format!("Purpose must be one of: {:?}", valid_purposes),
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let Some(file_content) = file_content else {
        let error = ErrorResponse::new(
            "invalid_request",
            "BAD_REQUEST",
            "Missing required field: file",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    };

    // Check file size (max 100MB)
    let max_size = 100 * 1024 * 1024;
    if file_content.len() > max_size {
        let error = ErrorResponse::new(
            "file_too_large",
            "PAYLOAD_TOO_LARGE",
            format!("File size exceeds maximum of {} bytes", max_size),
        );
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Generate file ID
    let file_id = format!("file-{}", Uuid::new_v4().to_string().replace('-', ""));
    let filename = filename.unwrap_or_else(|| format!("{}.jsonl", file_id));

    // Store file content
    let storage_path = get_storage_path(&file_id);
    if let Some(parent) = storage_path.parent() {
        if let Err(err) = tokio::fs::create_dir_all(parent).await {
            return internal_error(format!("Failed to create storage directory: {}", err));
        }
    }

    if let Err(err) = tokio::fs::write(&storage_path, &file_content).await {
        return internal_error(format!("Failed to store file: {}", err));
    }

    // Store metadata in DB
    let batch_file = BatchFile {
        id: file_id.clone(),
        user_id: user_context.user_id.map(|u| u.to_string()),
        purpose: purpose.clone(),
        filename: filename.clone(),
        bytes: file_content.len() as i64,
        status: "uploaded".to_string(),
        storage_path: Some(storage_path.to_string_lossy().to_string()),
        created_at: Utc::now(),
    };

    if let Err(err) = state.database.batch_files().create(&batch_file).await {
        tracing::error!("Failed to persist file metadata: {}", err);
        let _ = tokio::fs::remove_file(&storage_path).await;
        return internal_error("Failed to store file metadata");
    }

    let elapsed = start_time.elapsed();
    tracing::info!(
        "File uploaded in {:?}: {} ({} bytes) by user {:?}",
        elapsed,
        file_id,
        file_content.len(),
        user_context.user_id
    );

    let file_object = FileObject {
        id: file_id,
        object: "file".to_string(),
        bytes: file_content.len() as i64,
        created_at: Utc::now().timestamp(),
        filename,
        purpose,
        status: "uploaded".to_string(),
        status_details: None,
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(file_object).unwrap()),
    )
        .into_response()
}

/// List files
///
/// Returns a list of files that belong to the authenticated user.
#[utoipa::path(
    get,
    path = "/v1/files",
    params(
        ("purpose" = Option<String>, Query, description = "Filter by purpose")
    ),
    responses(
        (status = 200, description = "List of files", body = ListFilesResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Files",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn list_files(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ListFilesParams>,
) -> impl IntoResponse {
    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => return unauthorized("Authentication required"),
        Err(err) => return unauthorized(err.to_string()),
    };

    let limit = params.limit.unwrap_or(100).clamp(1, 1000);
    let repo = state.database.batch_files();
    let mut files = if let Some(user_id) = user_context.user_id {
        match repo.get_by_user(&user_id.to_string(), limit).await {
            Ok(rows) => rows,
            Err(err) => {
                tracing::error!("Failed to list files: {}", err);
                return internal_error("Failed to list files");
            }
        }
    } else if user_context.api_key_id.is_some() {
        match repo.get_all(limit).await {
            Ok(rows) => rows.into_iter().filter(|f| f.user_id.is_none()).collect(),
            Err(err) => {
                tracing::error!("Failed to list files: {}", err);
                return internal_error("Failed to list files");
            }
        }
    } else if user_context.is_admin {
        match repo.get_all(limit).await {
            Ok(rows) => rows,
            Err(err) => {
                tracing::error!("Failed to list files: {}", err);
                return internal_error("Failed to list files");
            }
        }
    } else {
        return unauthorized("Unable to determine identity for file listing");
    };

    if let Some(purpose) = params.purpose {
        files.retain(|f| f.purpose == purpose);
    }

    let response = ListFilesResponse {
        object: "list".to_string(),
        data: files.iter().map(file_to_object).collect(),
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(response).unwrap()),
    )
        .into_response()
}

/// Retrieve file
///
/// Returns information about a specific file.
#[utoipa::path(
    get,
    path = "/v1/files/{file_id}",
    params(
        ("file_id" = String, Path, description = "The ID of the file to retrieve")
    ),
    responses(
        (status = 200, description = "File object", body = FileObject),
        (status = 404, description = "File not found", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
    ),
    tag = "Files",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn retrieve_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
) -> impl IntoResponse {
    // Security: Validate file_id to prevent path traversal
    if let Err(msg) = validate_file_id(&file_id) {
        return bad_request(msg);
    }

    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => return unauthorized("Authentication required"),
        Err(err) => return unauthorized(err.to_string()),
    };

    let repo = state.database.batch_files();
    let file = match repo.get(&file_id).await {
        Ok(Some(file)) => file,
        Ok(None) => return not_found(format!("File {} not found", file_id)),
        Err(err) => {
            tracing::error!("Failed to retrieve file {}: {}", file_id, err);
            return internal_error("Failed to retrieve file");
        }
    };

    if !can_access_file(&user_context, file.user_id.as_deref()) {
        return not_found(format!("File {} not found", file_id));
    }

    (
        StatusCode::OK,
        Json(serde_json::to_value(file_to_object(&file)).unwrap()),
    )
        .into_response()
}

/// Retrieve file content
///
/// Returns the contents of a specific file.
#[utoipa::path(
    get,
    path = "/v1/files/{file_id}/content",
    params(
        ("file_id" = String, Path, description = "The ID of the file to retrieve content for")
    ),
    responses(
        (status = 200, description = "File content"),
        (status = 404, description = "File not found", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
    ),
    tag = "Files",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn retrieve_file_content(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
) -> impl IntoResponse {
    // Security: Validate file_id to prevent path traversal
    if let Err(msg) = validate_file_id(&file_id) {
        return bad_request(msg);
    }

    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => return unauthorized("Authentication required"),
        Err(err) => return unauthorized(err.to_string()),
    };

    let repo = state.database.batch_files();
    let file = match repo.get(&file_id).await {
        Ok(Some(file)) => file,
        Ok(None) => return not_found(format!("File {} not found", file_id)),
        Err(err) => {
            tracing::error!("Failed to retrieve file {}: {}", file_id, err);
            return internal_error("Failed to retrieve file");
        }
    };

    if !can_access_file(&user_context, file.user_id.as_deref()) {
        return not_found(format!("File {} not found", file_id));
    }

    let storage_path = file
        .storage_path
        .map(PathBuf::from)
        .unwrap_or_else(|| get_storage_path(&file_id));

    let content = match tokio::fs::read(&storage_path).await {
        Ok(c) => c,
        Err(_) => return not_found(format!("File {} not found", file_id)),
    };

    // SECURITY: Sanitize filename to prevent HTTP header injection
    let safe_filename = sanitize_filename(&file.filename);

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", safe_filename),
        )
        .body(Body::from(content))
        .unwrap()
        .into_response()
}

/// Delete file
///
/// Delete a file.
#[utoipa::path(
    delete,
    path = "/v1/files/{file_id}",
    params(
        ("file_id" = String, Path, description = "The ID of the file to delete")
    ),
    responses(
        (status = 200, description = "File deleted", body = DeleteFileResponse),
        (status = 404, description = "File not found", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
    ),
    tag = "Files",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn delete_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(file_id): Path<String>,
) -> impl IntoResponse {
    // Security: Validate file_id to prevent path traversal
    if let Err(msg) = validate_file_id(&file_id) {
        return bad_request(msg);
    }

    let user_context = match extract_user_context(&state, &headers).await {
        Ok(Some(context)) => context,
        Ok(None) => return unauthorized("Authentication required"),
        Err(err) => return unauthorized(err.to_string()),
    };

    let repo = state.database.batch_files();
    let file = match repo.get(&file_id).await {
        Ok(Some(file)) => file,
        Ok(None) => return not_found(format!("File {} not found", file_id)),
        Err(err) => {
            tracing::error!("Failed to retrieve file {}: {}", file_id, err);
            return internal_error("Failed to retrieve file");
        }
    };

    if !can_access_file(&user_context, file.user_id.as_deref()) {
        return not_found(format!("File {} not found", file_id));
    }

    if let Some(storage_path) = file.storage_path {
        let _ = tokio::fs::remove_file(storage_path).await;
    }

    if let Err(err) = repo.delete(&file_id).await {
        tracing::error!("Failed to delete file {} metadata: {}", file_id, err);
        return internal_error("Failed to delete file");
    }

    let response = DeleteFileResponse {
        id: file_id,
        object: "file".to_string(),
        deleted: true,
    };

    (
        StatusCode::OK,
        Json(serde_json::to_value(response).unwrap()),
    )
        .into_response()
}
