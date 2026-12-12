//! Moderations endpoint handler

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use serde_json::Value;
use uuid::Uuid;

use super::extract_user_context;
use super::types::{
    ModerationCategories, ModerationCategoryScores, ModerationRequest, ModerationResponse,
    ModerationResult,
};
use crate::proxy::{routes::ErrorResponse, server::AppState};

/// Moderations endpoint (OpenAI-compatible)
///
/// Classifies text for potentially harmful content using the guardrails framework.
#[utoipa::path(
    post,
    path = "/v1/moderations",
    request_body = ModerationRequest,
    responses(
        (status = 200, description = "Moderation check successful", body = ModerationResponse),
        (status = 401, description = "Unauthorized", body = ErrorResponse),
        (status = 400, description = "Bad request", body = ErrorResponse)
    ),
    tag = "llm",
    security(
        ("Bearer" = [])
    )
)]
pub async fn moderations(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ModerationRequest>,
) -> impl IntoResponse {
    use crate::proxy::guardrails::GuardrailContext;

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

    // Parse input - can be string or array of strings
    let inputs: Vec<String> = match &request.input {
        Value::String(s) => vec![s.clone()],
        Value::Array(arr) => {
            let mut strings = Vec::new();
            for item in arr {
                match item {
                    Value::String(s) => strings.push(s.clone()),
                    _ => {
                        let error = ErrorResponse::new(
                            "invalid_input",
                            "BAD_REQUEST",
                            "Input array must contain only strings",
                        );
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(serde_json::to_value(error).unwrap()),
                        )
                            .into_response();
                    }
                }
            }
            strings
        }
        _ => {
            let error = ErrorResponse::new(
                "invalid_input",
                "BAD_REQUEST",
                "Input must be a string or array of strings",
            );
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::to_value(error).unwrap()),
            )
                .into_response();
        }
    };

    // Get model (with default from config if not specified)
    let model_name = request.get_model(&state);

    // Create guardrail context
    let guardrail_context = GuardrailContext {
        user_id: user_context.user_id.map(|id| id.to_string()),
        api_key_id: user_context.api_key_id.map(|id| id.to_string()),
        model: Some(model_name.clone()),
        metadata: std::collections::HashMap::new(),
        is_output: false,
    };

    // Run guardrails on each input and collect results
    let mut results = Vec::new();
    for input in &inputs {
        let check_result = state
            .guardrail_manager
            .check_input(input, &guardrail_context)
            .await;
        let moderation_result = convert_guardrail_to_moderation(&check_result);
        results.push(moderation_result);
    }

    // Create response
    let response = ModerationResponse {
        id: format!("modr-{}", Uuid::new_v4()),
        model: model_name,
        results,
    };

    (StatusCode::OK, Json(response)).into_response()
}

/// Convert guardrail check result to OpenAI moderation format
fn convert_guardrail_to_moderation(
    check_result: &crate::proxy::guardrails::GuardrailCheckResult,
) -> ModerationResult {
    let mut categories = ModerationCategories::default();
    let mut category_scores = ModerationCategoryScores::default();

    // Map guardrail detections to OpenAI categories
    for result in &check_result.results {
        for detection in &result.detections {
            let confidence = detection.confidence;
            let flagged = confidence > 0.5;

            match detection.detection_type.as_str() {
                // Toxicity guardrail mappings
                "toxic_content" | "toxicity" => {
                    if flagged {
                        categories.harassment = true;
                    }
                    category_scores.harassment = category_scores.harassment.max(confidence);
                    if flagged {
                        categories.violence = true;
                    }
                    category_scores.violence = category_scores.violence.max(confidence);
                }
                "profanity" => {
                    if flagged {
                        categories.harassment = true;
                    }
                    category_scores.harassment = category_scores.harassment.max(confidence);
                }
                "hate" | "hate_speech" => {
                    if flagged {
                        categories.hate = true;
                    }
                    category_scores.hate = category_scores.hate.max(confidence);
                }
                "hate/threatening" | "hate_threatening" => {
                    if flagged {
                        categories.hate_threatening = true;
                    }
                    category_scores.hate_threatening =
                        category_scores.hate_threatening.max(confidence);
                }
                "harassment" => {
                    if flagged {
                        categories.harassment = true;
                    }
                    category_scores.harassment = category_scores.harassment.max(confidence);
                }
                "harassment/threatening" | "harassment_threatening" => {
                    if flagged {
                        categories.harassment_threatening = true;
                    }
                    category_scores.harassment_threatening =
                        category_scores.harassment_threatening.max(confidence);
                }
                "self-harm" | "self_harm" => {
                    if flagged {
                        categories.self_harm = true;
                    }
                    category_scores.self_harm = category_scores.self_harm.max(confidence);
                }
                "self-harm/intent" | "self_harm_intent" => {
                    if flagged {
                        categories.self_harm_intent = true;
                    }
                    category_scores.self_harm_intent =
                        category_scores.self_harm_intent.max(confidence);
                }
                "self-harm/instructions" | "self_harm_instructions" => {
                    if flagged {
                        categories.self_harm_instructions = true;
                    }
                    category_scores.self_harm_instructions =
                        category_scores.self_harm_instructions.max(confidence);
                }
                "sexual" | "sexual_content" => {
                    if flagged {
                        categories.sexual = true;
                    }
                    category_scores.sexual = category_scores.sexual.max(confidence);
                }
                "sexual/minors" | "sexual_minors" => {
                    if flagged {
                        categories.sexual_minors = true;
                    }
                    category_scores.sexual_minors = category_scores.sexual_minors.max(confidence);
                }
                "violence" | "violent_content" => {
                    if flagged {
                        categories.violence = true;
                    }
                    category_scores.violence = category_scores.violence.max(confidence);
                }
                "violence/graphic" | "violence_graphic" => {
                    if flagged {
                        categories.violence_graphic = true;
                    }
                    category_scores.violence_graphic =
                        category_scores.violence_graphic.max(confidence);
                }
                // Prompt injection mappings (map to harassment as closest category)
                "prompt_injection_pattern" | "prompt_injection_keyword" | "prompt_injection" => {
                    if flagged {
                        categories.harassment = true;
                    }
                    category_scores.harassment = category_scores.harassment.max(confidence);
                }
                // PII detections don't map to OpenAI categories but we flag them
                "ssn" | "credit_card" | "email" | "phone" | "ip_address" => {
                    // PII is flagged but doesn't map to standard OpenAI categories
                    // We'll indicate harassment as a catch-all for sensitive content
                    if flagged {
                        categories.harassment = true;
                    }
                    category_scores.harassment = category_scores.harassment.max(confidence * 0.5);
                }
                _ => {
                    // Unknown detection types - log and skip
                    tracing::debug!("Unknown detection type: {}", detection.detection_type);
                }
            }
        }
    }

    // Determine if flagged based on any category being true
    let flagged = categories.hate
        || categories.hate_threatening
        || categories.harassment
        || categories.harassment_threatening
        || categories.self_harm
        || categories.self_harm_intent
        || categories.self_harm_instructions
        || categories.sexual
        || categories.sexual_minors
        || categories.violence
        || categories.violence_graphic;

    ModerationResult {
        flagged,
        categories,
        category_scores,
    }
}
