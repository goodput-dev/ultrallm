//! Audio API endpoints (OpenAI compatible)
//! Supports transcription (speech-to-text) and text-to-speech

use axum::{
    body::Body,
    extract::{Multipart, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Json, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Instant;
use utoipa::ToSchema;

use super::llm::resolve_requested_model_name;
use super::llm::types::is_forwardable_param;
use super::ErrorResponse;
use crate::providers::error::ProviderError;
use crate::providers::{AudioFile, RawResponse};
use crate::proxy::{auth::Permission, server::AppState};

/// Audio transcription request (OpenAI Whisper format)
#[derive(Deserialize, ToSchema)]
pub struct AudioTranscriptionRequest {
    /// The audio file object (base64 encoded) to transcribe.
    /// Supported formats: flac, mp3, mp4, mpeg, mpga, m4a, ogg, wav, or webm.
    pub file: String,
    /// ID of the model to use. Only "whisper-1" is currently available.
    pub model: String,
    /// The language of the input audio. Supplying the input language in ISO-639-1 format will improve accuracy and latency.
    pub language: Option<String>,
    /// An optional text to guide the model's style or continue a previous audio segment.
    pub prompt: Option<String>,
    /// The format of the transcript output, in one of these options: json, text, srt, verbose_json, or vtt.
    #[serde(default = "default_response_format")]
    pub response_format: String,
    /// The sampling temperature, between 0 and 1. Higher values will make the output more random.
    pub temperature: Option<f64>,
    /// Timestamp granularities to populate for this transcription.
    /// Options: word, segment. Requires response_format to be verbose_json.
    pub timestamp_granularities: Option<Vec<String>>,
}

fn default_response_format() -> String {
    "json".to_string()
}

/// Audio transcription response (OpenAI format)
#[derive(Serialize, ToSchema)]
pub struct AudioTranscriptionResponse {
    /// The transcribed text
    pub text: String,
    /// The language of the input audio (only in verbose_json format)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The duration of the input audio in seconds (only in verbose_json format)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// Extracted words and their corresponding timestamps (only in verbose_json with word timestamps)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<TranscriptionWord>>,
    /// Segments of the transcribed text and their timestamps (only in verbose_json)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub segments: Option<Vec<TranscriptionSegment>>,
}

/// Word-level transcription detail
#[derive(Serialize, ToSchema)]
pub struct TranscriptionWord {
    pub word: String,
    pub start: f64,
    pub end: f64,
}

/// Segment-level transcription detail
#[derive(Serialize, ToSchema)]
pub struct TranscriptionSegment {
    pub id: i32,
    pub seek: i32,
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub tokens: Vec<i32>,
    pub temperature: f64,
    pub avg_logprob: f64,
    pub compression_ratio: f64,
    pub no_speech_prob: f64,
}

/// Text-to-speech request (OpenAI format)
#[derive(Deserialize, ToSchema)]
pub struct TextToSpeechRequest {
    /// One of the available TTS models: "tts-1" or "tts-1-hd"
    pub model: String,
    /// The text to generate audio for. Maximum length is 4096 characters.
    pub input: String,
    /// The voice to use when generating the audio.
    /// Supported voices are: alloy, echo, fable, onyx, nova, and shimmer.
    pub voice: String,
    /// The format to audio in. Supported formats are mp3, opus, aac, flac, wav, and pcm.
    #[serde(default = "default_audio_format")]
    pub response_format: String,
    /// The speed of the generated audio. Select a value from 0.25 to 4.0. Default is 1.0.
    #[serde(default = "default_speed")]
    pub speed: f64,
}

fn default_audio_format() -> String {
    "mp3".to_string()
}

fn default_speed() -> f64 {
    1.0
}

/// Audio translation request (OpenAI format)
#[derive(Deserialize, ToSchema)]
pub struct AudioTranslationRequest {
    /// The audio file object (base64 encoded) to translate.
    pub file: String,
    /// ID of the model to use. Only "whisper-1" is currently available.
    pub model: String,
    /// An optional text to guide the model's style or continue a previous audio segment.
    pub prompt: Option<String>,
    /// The format of the transcript output.
    pub response_format: Option<String>,
    /// The sampling temperature.
    pub temperature: Option<f64>,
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

fn error_response(status: StatusCode, kind: &str, message: impl Into<String>) -> Response {
    let error = ErrorResponse::new(kind, status.as_str(), message);
    (status, Json(error)).into_response()
}

fn provider_failure(err: &anyhow::Error) -> Response {
    let (status, body) = ProviderError::http_parts(err);
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
        Json(body),
    )
        .into_response()
}

fn raw_response(raw: RawResponse) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, raw.content_type)
        .body(Body::from(raw.body))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Authenticate and check the permission audio endpoints use.
async fn authorize(
    state: &AppState,
    headers: &HeaderMap,
    what: &str,
) -> Result<crate::proxy::auth::UserContext, Response> {
    let user_context = match extract_user_context(state, headers).await {
        Ok(Some(context)) => context,
        Ok(None) => {
            return Err(error_response(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "Authentication required",
            ))
        }
        Err(err) => {
            return Err(error_response(
                StatusCode::UNAUTHORIZED,
                "auth_error",
                err.to_string(),
            ))
        }
    };
    if !user_context.has_permission(&Permission::ChatCompletions) {
        return Err(error_response(
            StatusCode::FORBIDDEN,
            "insufficient_permissions",
            format!("{what} permission required"),
        ));
    }
    Ok(user_context)
}

fn resolve_model(state: &AppState, requested: &str) -> Result<String, Response> {
    resolve_requested_model_name(state, requested).ok_or_else(|| {
        error_response(
            StatusCode::BAD_REQUEST,
            "model_not_found",
            format!("Model '{requested}' not found in model_list"),
        )
    })
}

/// Shared transcription / translation handler: the uploaded file and every
/// other form field go to the deployment's provider as multipart.
async fn transcribe(
    state: AppState,
    headers: HeaderMap,
    mut multipart: Multipart,
    translate: bool,
) -> Response {
    let start_time = Instant::now();
    let what = if translate {
        "Audio translation"
    } else {
        "Audio transcription"
    };
    let user_context = match authorize(&state, &headers, what).await {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let mut model: Option<String> = None;
    let mut file: Option<AudioFile> = None;
    let mut fields: Vec<(String, String)> = Vec::new();
    loop {
        let field = match multipart.next_field().await {
            Ok(Some(field)) => field,
            Ok(None) => break,
            Err(err) => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_multipart",
                    format!("Invalid multipart form data: {err}"),
                )
            }
        };
        let name = field.name().unwrap_or_default().to_string();
        if name == "file" {
            let filename = field.file_name().unwrap_or("audio.wav").to_string();
            let content_type = field.content_type().map(str::to_string);
            match field.bytes().await {
                Ok(bytes) => {
                    file = Some(AudioFile {
                        bytes: bytes.to_vec(),
                        filename,
                        content_type,
                    })
                }
                Err(err) => {
                    return error_response(
                        StatusCode::BAD_REQUEST,
                        "invalid_file",
                        format!("Failed to read uploaded file: {err}"),
                    )
                }
            }
            continue;
        }
        let value = match field.text().await {
            Ok(v) => v,
            Err(err) => {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_multipart",
                    format!("Invalid form field '{name}': {err}"),
                )
            }
        };
        if name == "model" {
            model = Some(value);
        } else if is_forwardable_param(&name, &Value::String(value.clone())) {
            fields.push((name, value));
        }
    }

    let Some(file) = file else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_file",
            "Missing required field: file",
        );
    };
    let requested = model.unwrap_or_else(|| "whisper-1".to_string());
    let model_name = match resolve_model(&state, &requested) {
        Ok(m) => m,
        Err(resp) => return resp,
    };

    let result = state
        .router
        .execute_with_retries(&model_name, None, |provider| {
            let file = file.clone();
            let fields = fields.clone();
            async move { provider.audio_transcription(translate, file, fields).await }
        })
        .await;
    match result {
        Ok((raw, route)) => {
            tracing::info!(
                "{} completed in {:?} for model {} via {} by user {:?}",
                what,
                start_time.elapsed(),
                model_name,
                route.provider.get_provider_name(),
                user_context.user_id
            );
            raw_response(raw)
        }
        Err(err) => {
            tracing::warn!("{} failed for {}: {:#}", what, model_name, err);
            provider_failure(&err)
        }
    }
}

/// Transcribe audio to text
///
/// Transcribes audio into the input language using the Whisper model.
#[utoipa::path(
    post,
    path = "/v1/audio/transcriptions",
    request_body = AudioTranscriptionRequest,
    responses(
        (status = 200, description = "Audio transcribed successfully", body = AudioTranscriptionResponse),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 403, description = "Forbidden", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Audio",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn audio_transcriptions(
    State(state): State<AppState>,
    headers: HeaderMap,
    multipart: Multipart,
) -> impl IntoResponse {
    transcribe(state, headers, multipart, false).await
}

/// Generate speech from text
///
/// Generates audio from the input text using the TTS model.
#[utoipa::path(
    post,
    path = "/v1/audio/speech",
    request_body = TextToSpeechRequest,
    responses(
        (status = 200, description = "Audio generated successfully"),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 403, description = "Forbidden", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Audio",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn text_to_speech(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(raw): Json<Value>,
) -> impl IntoResponse {
    let start_time = Instant::now();
    let user_context = match authorize(&state, &headers, "Text-to-speech").await {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let request = match <TextToSpeechRequest as serde::Deserialize>::deserialize(&raw) {
        Ok(r) => r,
        Err(err) => {
            return error_response(StatusCode::BAD_REQUEST, "invalid_request", err.to_string())
        }
    };
    if request.input.is_empty() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "input cannot be empty",
        );
    }
    let model_name = match resolve_model(&state, &request.model) {
        Ok(m) => m,
        Err(resp) => return resp,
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
            async move { provider.audio_speech(params).await }
        })
        .await;
    match result {
        Ok((raw, route)) => {
            tracing::info!(
                "Text-to-speech completed in {:?} for {} characters via {} by user {:?}",
                start_time.elapsed(),
                request.input.len(),
                route.provider.get_provider_name(),
                user_context.user_id
            );
            raw_response(raw)
        }
        Err(err) => {
            tracing::warn!("Text-to-speech failed for {}: {:#}", model_name, err);
            provider_failure(&err)
        }
    }
}

/// Translate audio to English
///
/// Translates audio into English text using the Whisper model.
#[utoipa::path(
    post,
    path = "/v1/audio/translations",
    request_body = AudioTranslationRequest,
    responses(
        (status = 200, description = "Audio translated successfully", body = AudioTranscriptionResponse),
        (status = 400, description = "Bad request", body = ErrorResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 403, description = "Forbidden", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    tag = "Audio",
    security(
        ("bearer_auth" = [])
    )
)]
pub async fn audio_translations(
    State(state): State<AppState>,
    headers: HeaderMap,
    multipart: Multipart,
) -> impl IntoResponse {
    transcribe(state, headers, multipart, true).await
}
