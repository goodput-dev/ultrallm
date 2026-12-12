//! Authentication stage

use anyhow::Result;
use async_trait::async_trait;

use crate::proxy::auth::UserContext;
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageError, StageResult};
use crate::proxy::server::AppState;

/// Authentication stage - extracts and validates user context from headers
pub struct AuthStage;

#[async_trait]
impl PipelineStage for AuthStage {
    fn name(&self) -> &'static str {
        "auth"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        let auth_header = ctx
            .headers
            .get("authorization")
            .and_then(|h| h.to_str().ok());

        match state.auth_service.authenticate_request(auth_header).await {
            Ok(result) => match result {
                crate::proxy::auth::AuthResult::User(user) => {
                    ctx.user_context = Some(UserContext::from_user(&user));
                    Ok(StageResult::Continue)
                }
                crate::proxy::auth::AuthResult::ApiKey(api_key, user) => {
                    match UserContext::from_api_key(&api_key, user.as_ref()) {
                        Ok(user_ctx) => {
                            ctx.user_context = Some(user_ctx);
                            Ok(StageResult::Continue)
                        }
                        Err(err) => Ok(StageResult::Error(StageError::unauthorized(
                            err.to_string(),
                        ))),
                    }
                }
                crate::proxy::auth::AuthResult::MasterKey => {
                    ctx.user_context = Some(UserContext::from_master_key());
                    Ok(StageResult::Continue)
                }
                crate::proxy::auth::AuthResult::None => Ok(StageResult::Error(
                    StageError::unauthorized("Authentication required"),
                )),
                crate::proxy::auth::AuthResult::Failed(msg) => {
                    Ok(StageResult::Error(StageError::unauthorized(msg)))
                }
            },
            Err(err) => Ok(StageResult::Error(StageError::unauthorized(
                err.to_string(),
            ))),
        }
    }
}
