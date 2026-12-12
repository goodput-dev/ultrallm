//! Parameter validation and transformation for UltraLLM

use crate::providers::openai_models::ChatCompletionRequest;
use crate::utils::error::AppError;

/// Validate a chat completion request
pub fn validate_chat_completion_request(request: &ChatCompletionRequest) -> Result<(), AppError> {
    // Check that we have at least one message
    if request.messages.is_empty() {
        return Err(AppError::ProviderError(
            "At least one message is required".to_string(),
        ));
    }

    // Check that the model is specified
    if request.model.is_empty() {
        return Err(AppError::ProviderError("Model is required".to_string()));
    }

    // Validate temperature (should be between 0 and 2)
    if let Some(temp) = request.temperature {
        if !(0.0..=2.0).contains(&temp) {
            return Err(AppError::ProviderError(
                "Temperature must be between 0 and 2".to_string(),
            ));
        }
    }

    // Validate top_p (should be between 0 and 1)
    if let Some(top_p) = request.top_p {
        if !(0.0..=1.0).contains(&top_p) {
            return Err(AppError::ProviderError(
                "Top-p must be between 0 and 1".to_string(),
            ));
        }
    }

    // Validate max_tokens (should be positive)
    if let Some(max_tokens) = request.max_tokens {
        if max_tokens == 0 {
            return Err(AppError::ProviderError(
                "Max tokens must be positive".to_string(),
            ));
        }
    }

    // Validate presence_penalty (should be between -2 and 2)
    if let Some(penalty) = request.presence_penalty {
        if !(-2.0..=2.0).contains(&penalty) {
            return Err(AppError::ProviderError(
                "Presence penalty must be between -2 and 2".to_string(),
            ));
        }
    }

    // Validate frequency_penalty (should be between -2 and 2)
    if let Some(penalty) = request.frequency_penalty {
        if !(-2.0..=2.0).contains(&penalty) {
            return Err(AppError::ProviderError(
                "Frequency penalty must be between -2 and 2".to_string(),
            ));
        }
    }

    Ok(())
}
