//! Image generation API endpoints (OpenAI compatible)

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Instant;
use utoipa::ToSchema;

use super::llm::resolve_requested_model_name;
use super::llm::types::is_forwardable_param;
use super::ErrorResponse;
use crate::providers::error::ProviderError;
use crate::proxy::{auth::Permission, server::AppState};

/// Image generation request (OpenAI format)
#[derive(Deserialize, ToSchema, Clone)]
pub struct ImageGenerationRequest {
    /// The model to use for image generation (e.g., "dall-e-3", "dall-e-2")
    /// If not specified, uses the default image generation model from config.
    #[serde(default)]
    pub model: Option<String>,
    /// A text description of the desired image(s). Maximum 4000 characters for dall-e-3.
    pub prompt: String,
    /// The number of images to generate. For dall-e-3, only n=1 is supported.
    #[serde(default = "default_n")]
    pub n: u32,
    /// The size of the generated images. Must be one of 256x256, 512x512, or 1024x1024 for dall-e-2.
    /// Must be one of 1024x1024, 1792x1024, or 1024x1792 for dall-e-3 models.
    pub size: Option<String>,
    /// The quality of the image that will be generated. "hd" creates images with finer details.
    /// Only supported for dall-e-3.
    pub quality: Option<String>,
    /// The style of the generated images. Must be one of "vivid" or "natural".
    /// Only supported for dall-e-3.
    pub style: Option<String>,
    /// The format in which the generated images are returned. Must be one of "url" or "b64_json".
    pub response_format: Option<String>,
    /// A unique identifier representing your end-user.
    pub user: Option<String>,
}

impl ImageGenerationRequest {
    /// Get the model to use, falling back to the default from config
    pub fn get_model(&self, state: &AppState) -> String {
        self.model.clone().unwrap_or_else(|| {
            state
                .config
                .general_settings
                .as_ref()
                .and_then(|s| s.image_generation_model.clone())
                .unwrap_or_else(|| "dall-e-3".to_string())
        })
    }
}

fn default_n() -> u32 {
    1
}

/// Image generation response (OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct ImageGenerationResponse {
    /// Unix timestamp of when the images were created
    pub created: i64,
    /// The list of generated images
    pub data: Vec<ImageData>,
}

/// Individual image data
#[derive(Serialize, ToSchema)]
pub struct ImageData {
    /// The URL of the generated image, if response_format is "url"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The base64-encoded JSON of the generated image, if response_format is "b64_json"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b64_json: Option<String>,
    /// The prompt that was used to generate the image, if different from the request prompt
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revised_prompt: Option<String>,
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

/// Generate images from a text prompt
///
/// Creates image(s) given a prompt using DALL-E or other image generation models.
#[utoipa::path(
    post,
    path = "/v1/images/generations",
    request_body = ImageGenerationRequest,
    responses(
        (status = 200, description = "Image generated successfully", body = ImageGenerationResponse),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 403, description = "Forbidden", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Images",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn image_generations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw): Json<Value>,
) -> impl IntoResponse {
    let start_time = Instant::now();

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

    // Check permissions - using ChatCompletions permission for now
    // In a full implementation, we'd add a Permission::ImageGeneration variant
    if !user_context.has_permission(&Permission::ChatCompletions) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Image generation permission required",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    }

    let request = match <ImageGenerationRequest as serde::Deserialize>::deserialize(&raw) {
        Ok(r) => r,
        Err(err) => {
            let error = ErrorResponse::new("invalid_request", "BAD_REQUEST", err.to_string());
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };
    if request.prompt.is_empty() {
        let error = ErrorResponse::new("invalid_request", "BAD_REQUEST", "Prompt cannot be empty");
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // The model group from the model_list (with default from config if not specified)
    let requested = request.get_model(&state);
    let Some(model_name) = resolve_requested_model_name(&state, &requested) else {
        let error = ErrorResponse::new(
            "model_not_found",
            "BAD_REQUEST",
            format!("Model '{}' not found in model_list", requested),
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    };

    // Every OpenAI parameter the client sent goes upstream; the deployment
    // sets the model.
    let params: HashMap<String, Value> = raw
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(k, v)| k.as_str() != "model" && is_forwardable_param(k, v))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();

    let result = state
        .router
        .execute_with_retries(&model_name, None, |provider| {
            let params = params.clone();
            async move { provider.image_generation(params).await }
        })
        .await;

    match result {
        Ok((mut body, route)) => {
            if body.get("created").is_none() {
                body["created"] = Value::from(Utc::now().timestamp());
            }
            tracing::info!(
                "Image generation completed in {:?} for model {} via {} by user {:?}",
                start_time.elapsed(),
                model_name,
                route.provider.get_provider_name(),
                user_context.user_id
            );
            (StatusCode::OK, Json(body)).into_response()
        }
        Err(err) => {
            tracing::warn!("Image generation failed for {}: {:#}", model_name, err);
            let (status, body) = ProviderError::http_parts(&err);
            (
                StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
                Json(body),
            )
                .into_response()
        }
    }
}

/// Image edit request (OpenAI format) - for future implementation
#[derive(Deserialize, ToSchema)]
pub struct ImageEditRequest {
    /// The image to edit. Must be a valid PNG file, less than 4MB, and square.
    pub image: String,
    /// A text description of the desired image(s).
    pub prompt: String,
    /// An additional image whose fully transparent areas indicate where image should be edited.
    pub mask: Option<String>,
    /// The model to use for image generation.
    pub model: Option<String>,
    /// The number of images to generate.
    pub n: Option<u32>,
    /// The size of the generated images.
    pub size: Option<String>,
    /// The format in which the generated images are returned.
    pub response_format: Option<String>,
    /// A unique identifier representing your end-user.
    pub user: Option<String>,
}

/// Image variation request (OpenAI format) - for future implementation
#[derive(Deserialize, ToSchema)]
pub struct ImageVariationRequest {
    /// The image to use as the basis for the variation(s).
    pub image: String,
    /// The model to use for image generation.
    pub model: Option<String>,
    /// The number of images to generate.
    pub n: Option<u32>,
    /// The size of the generated images.
    pub size: Option<String>,
    /// The format in which the generated images are returned.
    pub response_format: Option<String>,
    /// A unique identifier representing your end-user.
    pub user: Option<String>,
}
