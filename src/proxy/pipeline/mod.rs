//! Request Pipeline for LLM Proxy
//!
//! Provides a composable pipeline for processing LLM requests through
//! discrete stages: authentication, caching, guardrails, provider execution,
//! cost tracking, and callbacks.

pub mod context;
pub mod stages;

use anyhow::Result;
use async_trait::async_trait;
use axum::http::StatusCode;
use std::sync::Arc;

pub use context::RequestContext;

#[cfg(feature = "plugins")]
use crate::plugins::hooks::PluginHook;

/// Result of a pipeline stage execution
#[derive(Debug)]
pub enum StageResult {
    /// Continue to the next stage
    Continue,
    /// Skip remaining stages and return the response in context
    ShortCircuit,
    /// Abort pipeline with an error
    Error(StageError),
}

/// Error from a pipeline stage
#[derive(Debug, Clone)]
pub struct StageError {
    pub status_code: StatusCode,
    pub error_code: String,
    pub message: String,
    /// A complete OpenAI-shaped error body to return instead of one built
    /// from `error_code`/`message` (set for upstream provider errors).
    pub body: Option<serde_json::Value>,
}

impl StageError {
    pub fn new(
        status_code: StatusCode,
        error_code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status_code,
            error_code: error_code.into(),
            message: message.into(),
            body: None,
        }
    }

    /// From a failed provider call: the upstream status (400/401/403/404/
    /// 408/409/413/422/429 as they are, 5xx as 5xx) and the OpenAI-shaped
    /// error body when the error is a typed `ProviderError`; 500 otherwise.
    pub fn from_provider_failure(err: &anyhow::Error) -> Self {
        match crate::providers::error::ProviderError::find(err) {
            Some(pe) => {
                let status =
                    StatusCode::from_u16(pe.status_code()).unwrap_or(StatusCode::BAD_GATEWAY);
                let mut e = Self::new(status, pe.openai_error_code(), pe.to_string());
                e.body = Some(pe.openai_error_body());
                e
            }
            // Every deployment is cooling down or at its rpm/tpm limit: a rate limit,
            // as on the streaming path and in LiteLLM, not a server error.
            None if err.chain().any(|e| {
                e.downcast_ref::<crate::proxy::router::NoDeploymentAvailable>()
                    .is_some()
            }) =>
            {
                Self::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "rate_limit_exceeded",
                    err.to_string(),
                )
            }
            None => Self::internal_error(err.to_string()),
        }
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }

    pub fn bad_request(error_code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, error_code, message)
    }

    pub fn payment_required(message: impl Into<String>) -> Self {
        Self::new(StatusCode::PAYMENT_REQUIRED, "budget_exceeded", message)
    }

    pub fn internal_error(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", message)
    }
}

/// A single stage in the request pipeline
#[async_trait]
pub trait PipelineStage: Send + Sync {
    /// Get the stage name for logging and debugging
    fn name(&self) -> &'static str;

    /// Process the request context through this stage
    async fn process(
        &self,
        ctx: &mut RequestContext,
        state: &crate::proxy::server::AppState,
    ) -> Result<StageResult>;
}

/// The request processing pipeline
pub struct RequestPipeline {
    stages: Vec<Arc<dyn PipelineStage>>,
}

impl RequestPipeline {
    /// Create a new empty pipeline
    pub fn new() -> Self {
        Self { stages: Vec::new() }
    }

    /// Add a stage to the pipeline
    pub fn add_stage(mut self, stage: Arc<dyn PipelineStage>) -> Self {
        self.stages.push(stage);
        self
    }

    /// Execute the pipeline on a request context
    pub async fn execute(
        &self,
        mut ctx: RequestContext,
        state: &crate::proxy::server::AppState,
    ) -> Result<RequestContext, StageError> {
        // Fire OnRequest plugin hook before pipeline stages
        #[cfg(feature = "plugins")]
        Self::fire_plugin_hook(state, &ctx, PluginHook::OnRequest).await;

        for stage in &self.stages {
            tracing::debug!("Executing pipeline stage: {}", stage.name());

            match stage.process(&mut ctx, state).await {
                Ok(StageResult::Continue) => {
                    tracing::trace!("Stage {} completed, continuing", stage.name());

                    // Fire relevant plugin hooks after key stages
                    #[cfg(feature = "plugins")]
                    match stage.name() {
                        "provider_execute" if ctx.response.is_some() => {
                            Self::fire_plugin_hook(state, &ctx, PluginHook::OnProviderResponse)
                                .await;
                        }
                        _ => {}
                    }

                    continue;
                }
                Ok(StageResult::ShortCircuit) => {
                    tracing::debug!("Stage {} triggered short-circuit", stage.name());
                    break;
                }
                Ok(StageResult::Error(err)) => {
                    tracing::warn!(
                        "Stage {} returned error: {} - {}",
                        stage.name(),
                        err.error_code,
                        err.message
                    );

                    // Fire OnError plugin hook
                    #[cfg(feature = "plugins")]
                    Self::fire_plugin_hook(state, &ctx, PluginHook::OnError).await;

                    // Fire OnComplete plugin hook (always fires)
                    #[cfg(feature = "plugins")]
                    Self::fire_plugin_hook(state, &ctx, PluginHook::OnComplete).await;

                    return Err(err);
                }
                Err(err) => {
                    tracing::error!("Stage {} failed unexpectedly: {}", stage.name(), err);

                    #[cfg(feature = "plugins")]
                    Self::fire_plugin_hook(state, &ctx, PluginHook::OnError).await;
                    #[cfg(feature = "plugins")]
                    Self::fire_plugin_hook(state, &ctx, PluginHook::OnComplete).await;

                    return Err(StageError::internal_error(format!(
                        "Pipeline stage '{}' failed: {}",
                        stage.name(),
                        err
                    )));
                }
            }
        }

        // Fire OnResponse and OnComplete plugin hooks on success
        #[cfg(feature = "plugins")]
        {
            Self::fire_plugin_hook(state, &ctx, PluginHook::OnResponse).await;
            Self::fire_plugin_hook(state, &ctx, PluginHook::OnComplete).await;
        }

        Ok(ctx)
    }

    /// Fire a plugin hook (best-effort, errors are logged but don't abort the pipeline)
    #[cfg(feature = "plugins")]
    async fn fire_plugin_hook(
        state: &crate::proxy::server::AppState,
        ctx: &RequestContext,
        hook: PluginHook,
    ) {
        use crate::plugins::context::PluginRequest;
        use crate::plugins::PluginContext;

        let plugin_request = PluginRequest {
            model: ctx.model_name.clone(),
            messages: ctx.messages.clone(),
            params: ctx.params.clone(),
            stream: ctx.is_streaming,
            headers: Default::default(),
        };

        let user_id = ctx.user_context.as_ref().and_then(|u| u.user_id);
        let api_key_id = ctx.user_context.as_ref().and_then(|u| u.api_key_id);
        let plugin_ctx = PluginContext::new(plugin_request, user_id, api_key_id);

        match state.plugin_manager.execute_hook(hook, plugin_ctx).await {
            Ok(_) => {}
            Err(e) => {
                tracing::warn!("Plugin hook {:?} failed: {}", hook, e);
            }
        }
    }

    /// Get the number of stages in the pipeline
    pub fn stage_count(&self) -> usize {
        self.stages.len()
    }
}

impl Default for RequestPipeline {
    fn default() -> Self {
        Self::new()
    }
}

/// Builder for creating pre-configured pipelines
pub struct PipelineBuilder;

impl PipelineBuilder {
    /// Create the default chat completions pipeline
    pub fn chat_completions() -> RequestPipeline {
        use stages::*;

        RequestPipeline::new()
            .add_stage(Arc::new(AuthStage))
            .add_stage(Arc::new(AuthorizationStage))
            .add_stage(Arc::new(AutoRouteStage))
            .add_stage(Arc::new(InputGuardrailStage))
            // Budgets are checked before the cache, so a caller over budget is refused
            // even when the answer is cached (as in LiteLLM).
            .add_stage(Arc::new(BudgetCheckStage))
            .add_stage(Arc::new(CacheReadStage))
            .add_stage(Arc::new(CallbackStartStage))
            .add_stage(Arc::new(ProviderExecuteStage))
            .add_stage(Arc::new(CostCalculateStage))
            .add_stage(Arc::new(BudgetUpdateStage))
            .add_stage(Arc::new(OutputGuardrailStage))
            .add_stage(Arc::new(CacheWriteStage))
            .add_stage(Arc::new(CallbackEndStage))
            .add_stage(Arc::new(LoggingStage))
            .add_stage(Arc::new(WebhookStage))
    }

    /// Create a minimal pipeline (auth + execute only)
    pub fn minimal() -> RequestPipeline {
        use stages::*;

        RequestPipeline::new()
            .add_stage(Arc::new(AuthStage))
            .add_stage(Arc::new(AuthorizationStage))
            .add_stage(Arc::new(ProviderExecuteStage))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestStage {
        name: &'static str,
        result: StageResult,
    }

    #[async_trait]
    impl PipelineStage for TestStage {
        fn name(&self) -> &'static str {
            self.name
        }

        async fn process(
            &self,
            _ctx: &mut RequestContext,
            _state: &crate::proxy::server::AppState,
        ) -> Result<StageResult> {
            match &self.result {
                StageResult::Continue => Ok(StageResult::Continue),
                StageResult::ShortCircuit => Ok(StageResult::ShortCircuit),
                StageResult::Error(e) => Ok(StageResult::Error(e.clone())),
            }
        }
    }

    #[test]
    fn test_pipeline_builder() {
        let pipeline = RequestPipeline::new()
            .add_stage(Arc::new(TestStage {
                name: "test1",
                result: StageResult::Continue,
            }))
            .add_stage(Arc::new(TestStage {
                name: "test2",
                result: StageResult::Continue,
            }));

        assert_eq!(pipeline.stage_count(), 2);
    }
}

#[cfg(test)]
mod stage_error_tests {
    use super::*;

    #[test]
    fn no_deployment_available_is_a_429() {
        let err: anyhow::Error = crate::proxy::router::NoDeploymentAvailable {
            model: "gpt-4o".into(),
            reason: "all 2 deployment(s) are at their rpm/tpm limit for this minute".into(),
        }
        .into();
        let e = StageError::from_provider_failure(&err.context("routing failed"));
        assert_eq!(e.status_code, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(e.error_code, "rate_limit_exceeded");

        let other = anyhow::anyhow!("something else");
        assert_eq!(
            StageError::from_provider_failure(&other).status_code,
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}
