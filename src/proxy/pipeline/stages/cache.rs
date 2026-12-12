//! Cache stages for reading and writing cached responses

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;

use crate::proxy::cache::{CachedResponse, TokenUsage as CacheTokenUsage};
use crate::proxy::pipeline::{PipelineStage, RequestContext, StageResult};
use crate::proxy::server::AppState;

/// Cache read stage - checks for cached responses
pub struct CacheReadStage;

#[async_trait]
impl PipelineStage for CacheReadStage {
    fn name(&self) -> &'static str {
        "cache_read"
    }

    async fn process(&self, ctx: &mut RequestContext, state: &AppState) -> Result<StageResult> {
        // Skip cache for streaming requests
        if ctx.is_streaming {
            return Ok(StageResult::Continue);
        }

        // Skip cache read if no-cache directive is set
        if ctx.cache_control_no_cache {
            tracing::debug!(
                "Cache read skipped for request_id={} due to Cache-Control: no-cache",
                ctx.request_id
            );
            return Ok(StageResult::Continue);
        }

        let Some(cache_manager) = &state.cache_manager else {
            return Ok(StageResult::Continue);
        };

        // Generate cache key
        let cache_key = cache_manager.key_generator().generate_chat_key(
            &ctx.model_name,
            &ctx.messages,
            &ctx.params,
        );

        ctx.cache_key = Some(cache_key.clone());

        // Check cache
        if let Ok(Some(cached)) = cache_manager.get(&cache_key).await {
            tracing::info!(
                "Cache hit for request_id={}, model={}",
                ctx.request_id,
                ctx.model_name
            );

            ctx.response = Some(cached.response.clone());
            ctx.provider_name = Some(cached.provider.clone());
            ctx.cost = cached.cost;
            ctx.cache_hit = true;

            if let Some(ref tokens) = cached.tokens {
                ctx.actual_input_tokens = Some(tokens.input_tokens as i32);
                ctx.actual_output_tokens = Some(tokens.output_tokens as i32);
            }

            return Ok(StageResult::ShortCircuit);
        }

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

        // Skip cache write if no-store directive is set
        if ctx.cache_control_no_store {
            tracing::debug!(
                "Cache write skipped for request_id={} due to Cache-Control: no-store",
                ctx.request_id
            );
            return Ok(StageResult::Continue);
        }

        let Some(cache_manager) = &state.cache_manager else {
            return Ok(StageResult::Continue);
        };

        // Get or generate cache key (might not be set if no-cache was used)
        let cache_key = match &ctx.cache_key {
            Some(key) => key.clone(),
            None => {
                // Generate cache key if not already set (e.g., if no-cache was used)
                cache_manager.key_generator().generate_chat_key(
                    &ctx.model_name,
                    &ctx.messages,
                    &ctx.params,
                )
            }
        };

        let Some(response) = &ctx.response else {
            return Ok(StageResult::Continue);
        };

        // Use custom TTL from request headers, or fall back to config default
        let ttl = ctx.cache_control_ttl.unwrap_or_else(|| {
            state
                .config
                .caching
                .as_ref()
                .and_then(|c| c.default_ttl)
                .unwrap_or(300)
        });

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

        if let Err(err) = cache_manager.set(&cache_key, cached_response, ttl).await {
            tracing::warn!("Failed to cache response: {}", err);
        } else {
            tracing::debug!("Cached response for key: {} with TTL: {}s", &cache_key, ttl);
        }

        Ok(StageResult::Continue)
    }
}
