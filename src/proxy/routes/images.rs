//! Image generation API endpoints (OpenAI compatible)

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Instant;
use utoipa::ToSchema;

use super::ErrorResponse;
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
    Json(request): Json<ImageGenerationRequest>,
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

    // Validate request
    if request.prompt.is_empty() {
        let error = ErrorResponse::new("invalid_request", "BAD_REQUEST", "Prompt cannot be empty");
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Get model (with default from config if not specified)
    let model = request.get_model(&state);

    // Validate model - check if it's an image generation model
    let supported_models = ["dall-e-2", "dall-e-3", "openai/dall-e-2", "openai/dall-e-3"];
    let model_name = model.trim_start_matches("openai/");

    if !supported_models
        .iter()
        .any(|m| m.contains(model_name) || model_name.contains(m.trim_start_matches("openai/")))
    {
        let error = ErrorResponse::new(
            "model_not_found",
            "BAD_REQUEST",
            format!("Model '{}' is not supported for image generation. Supported models: dall-e-2, dall-e-3", model),
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Validate size based on model
    if let Some(ref size) = request.size {
        let valid_sizes = if model_name.contains("dall-e-3") {
            vec!["1024x1024", "1792x1024", "1024x1792"]
        } else {
            vec!["256x256", "512x512", "1024x1024"]
        };

        if !valid_sizes.contains(&size.as_str()) {
            let error = ErrorResponse::new(
                "invalid_size",
                "BAD_REQUEST",
                format!(
                    "Invalid size '{}'. Valid sizes for {}: {:?}",
                    size, model_name, valid_sizes
                ),
            );
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    }

    // Validate n for dall-e-3
    if model_name.contains("dall-e-3") && request.n != 1 {
        let error = ErrorResponse::new(
            "invalid_request",
            "BAD_REQUEST",
            "dall-e-3 only supports n=1",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Build the request to OpenAI
    let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_default();
    if api_key.is_empty() {
        let error = ErrorResponse::new(
            "configuration_error",
            "INTERNAL_SERVER_ERROR",
            "OpenAI API key not configured",
        );
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
    }

    let client = reqwest::Client::new();

    let mut body = serde_json::json!({
        "model": model_name,
        "prompt": request.prompt,
        "n": request.n,
    });

    if let Some(size) = &request.size {
        body["size"] = serde_json::Value::String(size.clone());
    }
    if let Some(quality) = &request.quality {
        body["quality"] = serde_json::Value::String(quality.clone());
    }
    if let Some(style) = &request.style {
        body["style"] = serde_json::Value::String(style.clone());
    }
    if let Some(response_format) = &request.response_format {
        body["response_format"] = serde_json::Value::String(response_format.clone());
    }
    if let Some(user) = &request.user {
        body["user"] = serde_json::Value::String(user.clone());
    }

    let response = client
        .post("https://api.openai.com/v1/images/generations")
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await;

    let response = match response {
        Ok(resp) => resp,
        Err(err) => {
            tracing::error!("Failed to call OpenAI image generation API: {}", err);
            let error = ErrorResponse::new(
                "provider_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to generate image: {}", err),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    };

    let status = response.status();
    let response_body: Value = match response.json().await {
        Ok(body) => body,
        Err(err) => {
            tracing::error!("Failed to parse OpenAI response: {}", err);
            let error = ErrorResponse::new(
                "parse_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to parse response: {}", err),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    };

    if !status.is_success() {
        let error_message = response_body
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");

        let error = ErrorResponse::new("generation_error", status.as_str(), error_message);
        return (
            StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(error),
        )
            .into_response();
    }

    let elapsed = start_time.elapsed();
    tracing::info!(
        "Image generation completed in {:?} for model {} by user {:?}",
        elapsed,
        model,
        user_context.user_id
    );

    // Parse and return the response
    let created = response_body
        .get("created")
        .and_then(|c| c.as_i64())
        .unwrap_or_else(|| Utc::now().timestamp());

    let data: Vec<ImageData> = response_body
        .get("data")
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .map(|item| ImageData {
                    url: item.get("url").and_then(|u| u.as_str()).map(String::from),
                    b64_json: item
                        .get("b64_json")
                        .and_then(|b| b.as_str())
                        .map(String::from),
                    revised_prompt: item
                        .get("revised_prompt")
                        .and_then(|r| r.as_str())
                        .map(String::from),
                })
                .collect()
        })
        .unwrap_or_default();

    let image_response = ImageGenerationResponse { created, data };

    (StatusCode::OK, Json(image_response)).into_response()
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
