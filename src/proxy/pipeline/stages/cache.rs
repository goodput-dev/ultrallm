//! Cache stages for reading and writing cached responses

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;

use crate::proxy::cache::{CachedResponse, ChatCacheRequest, TokenUsage as CacheTokenUsage};
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::server::AppState;

/// Cache read stage - checks for cached responses.
///
/// A hit fills `ctx.response`, sets `ctx.cache_hit` and a cost of 0; the provider,
/// cost and budget-update stages skip cache hits, while callbacks, request logging and
/// webhooks still run.
pub struct CacheReadStage;

#[async_trait]
impl PipelineStage for CacheReadStage {
    fn name(&self) -> &'static str {
        "cache_read"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Streaming requests are cached by the streaming handler.
        if ctx.is_streaming {
            return Ok(StageResult::Continue);
        }

        let Some(cache_manager) = &state.cache_manager else {
            return Ok(StageResult::Continue);
        };

        let lookup = cache_manager
            .lookup_chat(ChatCacheRequest {
                model: &ctx.model_name,
                messages: &ctx.messages,
                params: &ctx.params,
                user: ctx.user_context.as_ref(),
                control: &ctx.cache_control,
            })
            .await;
        let Some(lookup) = lookup else {
            return Ok(StageResult::Continue);
        };

        if let Some(hit) = &lookup.hit {
            tracing::info!(
                "Cache hit for request_id={}, model={}{}",
                ctx.request_id,
                ctx.model_name,
                hit.similarity
                    .map(|s| format!(", similarity={s:.3}"))
                    .unwrap_or_default()
            );
            ctx.cache_key = Some(hit.key.clone());
            ctx.response = Some(hit.response.response.clone());
            ctx.provider_name = Some(hit.response.provider.clone());
            // Nothing was spent upstream for this request.
            ctx.cost = Some(0.0);
            ctx.cache_hit = true;
            if let Some(ref tokens) = hit.response.tokens {
                ctx.actual_input_tokens = Some(tokens.input_tokens as i32);
                ctx.actual_output_tokens = Some(tokens.output_tokens as i32);
            }
        } else {
            ctx.cache_key = Some(lookup.key.clone());
        }
        ctx.cache_lookup = Some(lookup);

        Ok(StageResult::Continue)
    }
}

/// Cache write stage - stores successful responses in cache
pub struct CacheWriteStage;

#[async_trait]
impl PipelineStage for CacheWriteStage {
    fn name(&self) -> &'static str {
        "cache_write"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Skip if streaming, cache hit, or no response
        if ctx.is_streaming || ctx.cache_hit || ctx.response.is_none() {
            return Ok(StageResult::Continue);
        }

        let (Some(cache_manager), Some(lookup)) = (&state.cache_manager, &ctx.cache_lookup) else {
            return Ok(StageResult::Continue);
        };
        if !lookup.store_allowed {
            tracing::debug!(
                "Cache write skipped for request_id={} (no-store or no embedding)",
                ctx.request_id
            );
            return Ok(StageResult::Continue);
        }

        let Some(response) = &ctx.response else {
            return Ok(StageResult::Continue);
        };

        let cached_response = CachedResponse {
            response: response.clone(),
            cached_at: Utc::now(),
            model: ctx.model_name.clone(),
            provider: ctx
                .provider_name
                .clone()
                .unwrap_or_else(|| "unknown".to_string()),
            cost: ctx.cost,
            tokens: match (ctx.actual_input_tokens, ctx.actual_output_tokens) {
                (Some(input), Some(output)) => Some(CacheTokenUsage {
                    input_tokens: input.max(0) as u32,
                    output_tokens: output.max(0) as u32,
                    total_tokens: (input.max(0) + output.max(0)) as u32,
                }),
                _ => None,
            },
        };

        cache_manager.store_chat(lookup, cached_response).await;

        Ok(StageResult::Continue)
    }
}
