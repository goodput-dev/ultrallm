//! Authorization stage

use anyhow::Result;
use async_trait::async_trait;

use crate::proxy::auth::Permission;
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageError, StageResult};
use crate::proxy::server::AppState;

/// Authorization stage - checks user permissions
pub struct AuthorizationStage;

#[async_trait]
impl PipelineStage for AuthorizationStage {
    fn name(&self) -> &'static str {
        "authorization"
    }

    async fn process(&self, ctx: &mut RequestContext, _state: &AppState) -> Result<StageResult> {
        let user_context = match &ctx.user_context {
            Some(uc) => uc,
            None => {
                return Ok(StageResult::Error(StageError::unauthorized(
                    "User context not set",
                )));
            }
        };

        if !user_context.has_permission(&Permission::ChatCompletions) {
            return Ok(StageResult::Error(StageError::forbidden(
                "Chat completions permission required",
            )));
        }

        Ok(StageResult::Continue)
    }
}
