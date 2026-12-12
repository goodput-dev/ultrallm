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
use std::time::Instant;
use utoipa::ToSchema;

use super::ErrorResponse;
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
    mut multipart: Multipart,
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
            "Audio transcription permission required",
        );
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let mut model: Option<String> = None;
    let mut language: Option<String> = None;
    let mut prompt: Option<String> = None;
    let mut response_format = default_response_format();
    let mut temperature: Option<f64> = None;
    let mut audio_filename = "audio.wav".to_string();
    let mut audio_bytes: Option<Vec<u8>> = None;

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
            "file" => {
                if let Some(filename) = field.file_name() {
                    audio_filename = filename.to_string();
                }
                match field.bytes().await {
                    Ok(bytes) => audio_bytes = Some(bytes.to_vec()),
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
            "model" => {
                if let Ok(value) = field.text().await {
                    model = Some(value);
                }
            }
            "language" => {
                if let Ok(value) = field.text().await {
                    language = Some(value);
                }
            }
            "prompt" => {
                if let Ok(value) = field.text().await {
                    prompt = Some(value);
                }
            }
            "response_format" => {
                if let Ok(value) = field.text().await {
                    response_format = value;
                }
            }
            "temperature" => {
                if let Ok(value) = field.text().await {
                    temperature = value.parse::<f64>().ok();
                }
            }
            _ => {}
        }
    }

    let model = model.unwrap_or_else(|| "whisper-1".to_string());
    let Some(audio_bytes) = audio_bytes else {
        let error = ErrorResponse::new(
            "invalid_file",
            "BAD_REQUEST",
            "Missing required field: file",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    };

    // Validate model
    if model != "whisper-1" && model != "openai/whisper-1" {
        let error = ErrorResponse::new(
            "invalid_model",
            "BAD_REQUEST",
            "Only whisper-1 model is supported for transcriptions",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Validate response format
    let valid_formats = ["json", "text", "srt", "verbose_json", "vtt"];
    if !valid_formats.contains(&response_format.as_str()) {
        let error = ErrorResponse::new(
            "invalid_format",
            "BAD_REQUEST",
            format!(
                "Invalid response_format. Must be one of: {:?}",
                valid_formats
            ),
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Get API key
    let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_default();
    if api_key.is_empty() {
        let error = ErrorResponse::new(
            "configuration_error",
            "INTERNAL_SERVER_ERROR",
            "OpenAI API key not configured",
        );
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Build multipart form
    let client = reqwest::Client::new();
    let file_part = reqwest::multipart::Part::bytes(audio_bytes)
        .file_name(audio_filename)
        .mime_str("application/octet-stream")
        .unwrap();

    let mut form = reqwest::multipart::Form::new()
        .part("file", file_part)
        .text("model", "whisper-1")
        .text("response_format", response_format.clone());

    if let Some(language) = &language {
        form = form.text("language", language.clone());
    }
    if let Some(prompt) = &prompt {
        form = form.text("prompt", prompt.clone());
    }
    if let Some(temp) = temperature {
        form = form.text("temperature", temp.to_string());
    }

    let response = client
        .post("https://api.openai.com/v1/audio/transcriptions")
        .header("Authorization", format!("Bearer {}", api_key))
        .multipart(form)
        .send()
        .await;

    let response = match response {
        Ok(resp) => resp,
        Err(err) => {
            tracing::error!("Failed to call OpenAI transcription API: {}", err);
            let error = ErrorResponse::new(
                "provider_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to transcribe audio: {}", err),
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    let status = response.status();

    // Handle different response formats
    if response_format == "text" || response_format == "srt" || response_format == "vtt" {
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let error = ErrorResponse::new("transcription_error", status.as_str(), text);
            return (
                StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
        return (StatusCode::OK, text).into_response();
    }

    let response_body: Value = match response.json().await {
        Ok(body) => body,
        Err(err) => {
            tracing::error!("Failed to parse OpenAI response: {}", err);
            let error = ErrorResponse::new(
                "parse_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to parse response: {}", err),
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    if !status.is_success() {
        let error_message = response_body
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");

        let error = ErrorResponse::new("transcription_error", status.as_str(), error_message);
        return (
            StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let elapsed = start_time.elapsed();
    tracing::info!(
        "Audio transcription completed in {:?} by user {:?}",
        elapsed,
        user_context.user_id
    );

    (StatusCode::OK, Json(response_body)).into_response()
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
    Json(request): Json<TextToSpeechRequest>,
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

    // Check permissions
    if !user_context.has_permission(&Permission::ChatCompletions) {
        let error = ErrorResponse::new(
            "insufficient_permissions",
            "FORBIDDEN",
            "Text-to-speech permission required",
        );
        return (StatusCode::FORBIDDEN, Json(error)).into_response();
    }

    // Validate model
    let valid_models = ["tts-1", "tts-1-hd", "openai/tts-1", "openai/tts-1-hd"];
    if !valid_models
        .iter()
        .any(|m| request.model == *m || request.model.ends_with(m))
    {
        let error = ErrorResponse::new(
            "invalid_model",
            "BAD_REQUEST",
            "Model must be one of: tts-1, tts-1-hd",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Validate voice
    let valid_voices = ["alloy", "echo", "fable", "onyx", "nova", "shimmer"];
    if !valid_voices.contains(&request.voice.as_str()) {
        let error = ErrorResponse::new(
            "invalid_voice",
            "BAD_REQUEST",
            format!("Voice must be one of: {:?}", valid_voices),
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Validate response format
    let valid_formats = ["mp3", "opus", "aac", "flac", "wav", "pcm"];
    if !valid_formats.contains(&request.response_format.as_str()) {
        let error = ErrorResponse::new(
            "invalid_format",
            "BAD_REQUEST",
            format!("Response format must be one of: {:?}", valid_formats),
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Validate speed
    if request.speed < 0.25 || request.speed > 4.0 {
        let error = ErrorResponse::new(
            "invalid_speed",
            "BAD_REQUEST",
            "Speed must be between 0.25 and 4.0",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Validate input length
    if request.input.len() > 4096 {
        let error = ErrorResponse::new(
            "input_too_long",
            "BAD_REQUEST",
            "Input text must be 4096 characters or less",
        );
        return (StatusCode::BAD_REQUEST, Json(error)).into_response();
    }

    // Get API key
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
    let model = request.model.trim_start_matches("openai/");

    let body = serde_json::json!({
        "model": model,
        "input": request.input,
        "voice": request.voice,
        "response_format": request.response_format,
        "speed": request.speed,
    });

    let response = client
        .post("https://api.openai.com/v1/audio/speech")
        .header("Authorization", format!("Bearer {}", api_key))
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await;

    let response = match response {
        Ok(resp) => resp,
        Err(err) => {
            tracing::error!("Failed to call OpenAI TTS API: {}", err);
            let error = ErrorResponse::new(
                "provider_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to generate speech: {}", err),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    };

    let status = response.status();

    if !status.is_success() {
        let error_body: Value = response.json().await.unwrap_or(serde_json::json!({}));
        let error_message = error_body
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");

        let error = ErrorResponse::new("tts_error", status.as_str(), error_message);
        return (
            StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(error),
        )
            .into_response();
    }

    // Get audio bytes
    let audio_bytes = match response.bytes().await {
        Ok(bytes) => bytes,
        Err(err) => {
            tracing::error!("Failed to read audio response: {}", err);
            let error = ErrorResponse::new(
                "read_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to read audio: {}", err),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    };

    let elapsed = start_time.elapsed();
    tracing::info!(
        "Text-to-speech completed in {:?} for {} characters by user {:?}",
        elapsed,
        request.input.len(),
        user_context.user_id
    );

    // Determine content type based on format
    let content_type = match request.response_format.as_str() {
        "mp3" => "audio/mpeg",
        "opus" => "audio/opus",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "pcm" => "audio/pcm",
        _ => "audio/mpeg",
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(audio_bytes))
        .unwrap()
        .into_response()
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
    mut multipart: Multipart,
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
            "Audio translation permission required",
        );
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let mut model: Option<String> = None;
    let mut prompt: Option<String> = None;
    let mut response_format: Option<String> = None;
    let mut temperature: Option<f64> = None;
    let mut audio_filename = "audio.wav".to_string();
    let mut audio_bytes: Option<Vec<u8>> = None;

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
            "file" => {
                if let Some(filename) = field.file_name() {
                    audio_filename = filename.to_string();
                }
                match field.bytes().await {
                    Ok(bytes) => audio_bytes = Some(bytes.to_vec()),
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
            "model" => {
                if let Ok(value) = field.text().await {
                    model = Some(value);
                }
            }
            "prompt" => {
                if let Ok(value) = field.text().await {
                    prompt = Some(value);
                }
            }
            "response_format" => {
                if let Ok(value) = field.text().await {
                    response_format = Some(value);
                }
            }
            "temperature" => {
                if let Ok(value) = field.text().await {
                    temperature = value.parse::<f64>().ok();
                }
            }
            _ => {}
        }
    }

    let model = model.unwrap_or_else(|| "whisper-1".to_string());
    let Some(audio_bytes) = audio_bytes else {
        let error = ErrorResponse::new(
            "invalid_file",
            "BAD_REQUEST",
            "Missing required field: file",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    };

    // Validate model
    if model != "whisper-1" && model != "openai/whisper-1" {
        let error = ErrorResponse::new(
            "invalid_model",
            "BAD_REQUEST",
            "Only whisper-1 model is supported for translations",
        );
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Get API key
    let api_key = std::env::var("OPENAI_API_KEY").unwrap_or_default();
    if api_key.is_empty() {
        let error = ErrorResponse::new(
            "configuration_error",
            "INTERNAL_SERVER_ERROR",
            "OpenAI API key not configured",
        );
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    // Build multipart form
    let client = reqwest::Client::new();
    let file_part = reqwest::multipart::Part::bytes(audio_bytes)
        .file_name(audio_filename)
        .mime_str("application/octet-stream")
        .unwrap();

    let mut form = reqwest::multipart::Form::new()
        .part("file", file_part)
        .text("model", "whisper-1");

    if let Some(prompt) = &prompt {
        form = form.text("prompt", prompt.clone());
    }
    if let Some(response_format) = &response_format {
        form = form.text("response_format", response_format.clone());
    }
    if let Some(temp) = temperature {
        form = form.text("temperature", temp.to_string());
    }

    let response = client
        .post("https://api.openai.com/v1/audio/translations")
        .header("Authorization", format!("Bearer {}", api_key))
        .multipart(form)
        .send()
        .await;

    let response = match response {
        Ok(resp) => resp,
        Err(err) => {
            tracing::error!("Failed to call OpenAI translation API: {}", err);
            let error = ErrorResponse::new(
                "provider_error",
                "INTERNAL_SERVER_ERROR",
                format!("Failed to translate audio: {}", err),
            );
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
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
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    if !status.is_success() {
        let error_message = response_body
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
            .unwrap_or("Unknown error");

        let error = ErrorResponse::new("translation_error", status.as_str(), error_message);
        return (
            StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(serde_json::to_value(error).unwrap()),
        )
            .into_response();
    }

    let elapsed = start_time.elapsed();
    tracing::info!(
        "Audio translation completed in {:?} by user {:?}",
        elapsed,
        user_context.user_id
    );

    (StatusCode::OK, Json(response_body)).into_response()
}
