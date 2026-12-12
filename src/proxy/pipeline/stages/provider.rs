//! Provider execution stage

use anyhow::Result;
use async_trait::async_trait;

use crate::proxy::pipeline::{PipelineStage, RequestContext, StageError, StageResult};
use crate::proxy::server::AppState;

/// Provider execution stage - routes and executes the LLM request
pub struct ProviderExecuteStage;

#[async_trait]
impl PipelineStage for ProviderExecuteStage {
    fn name(&self) -> &'static str {
        "provider_execute"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Skip if cache hit
        if ctx.cache_hit {
            return Ok(StageResult::Continue);
        }

        // Skip streaming requests (handled separately in route handler for now)
        if ctx.is_streaming {
            return Ok(StageResult::Continue);
        }

        let messages = ctx.messages.clone();
        let params = ctx.params.clone();
        let model_name = ctx.model_name.clone();
        let estimated_input_tokens = ctx.estimated_input_tokens;

        // Execute request with retries and fallbacks via router
        let result = state
            .router
            .execute_with_retries(&model_name, Some(estimated_input_tokens), |provider| {
                let msgs = messages.clone();
                let prms = params.clone();
                async move { provider.chat_completion(msgs, prms).await }
            })
            .await;

        match result {
            Ok((response, route_result)) => {
                let provider_name = route_result.provider.get_provider_name().to_string();

                // Extract usage information
                let input_tokens = response
                    .get("usage")
                    .and_then(|u| u.get("prompt_tokens"))
                    .and_then(|t| t.as_i64())
                    .map(|t| t as i32);
                let output_tokens = response
                    .get("usage")
                    .and_then(|u| u.get("completion_tokens"))
                    .and_then(|t| t.as_i64())
                    .map(|t| t as i32);

                ctx.response = Some(response);
                ctx.provider = Some(route_result.provider);
                ctx.provider_name = Some(provider_name);
                ctx.deployment_id = Some(route_result.deployment_id);
                ctx.actual_input_tokens = input_tokens;
                ctx.actual_output_tokens = output_tokens;
                ctx.status_code = 200;

                Ok(StageResult::Continue)
            }
            Err(err) => {
                tracing::error!(
                    "Request failed after all retries: request_id={}, model={}, error={}",
                    ctx.request_id,
                    ctx.model_name,
                    err
                );

                let stage_error = StageError::from_provider_failure(&err);
                ctx.error = Some(err.to_string());
                ctx.status_code = stage_error.status_code.as_u16();

                Ok(StageResult::Error(stage_error))
            }
        }
    }
}
