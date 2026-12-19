//! `POST /v1/responses` (OpenAI Responses API) and `POST /v1/messages` (Anthropic
//! Messages API) on the server.
//!
//! Both are translated to Chat Completions with the pure translators in
//! [`crate::embedded::formats`] and then served exactly like `/v1/chat/completions`:
//!
//! - non-streaming requests run the full chat pipeline (auth, permissions, input
//!   guardrails, cache, budgets, the [`ModelRouter`](crate::proxy::router::ModelRouter)
//!   with retries and fallbacks, cost, output guardrails, request log, webhooks);
//! - streaming requests run the same admission stages, open the upstream stream through
//!   the router, translate each `chat.completion.chunk` into the caller's SSE events, and
//!   record cost, budget usage and the request log when the stream ends.
//!
//! The answer is translated back into a Responses `response` object or an Anthropic
//! `message`. Any deployment in the router works, whatever its provider.
//!
//! `/v1/responses` is stateless: `previous_response_id`, `conversation`, background mode
//! and hosted tools are rejected with a 400, and `GET`/`DELETE /v1/responses/{id}`,
//! `/input_items` and `/cancel` answer 404 because no response is ever stored.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use axum::{
    body::{Body, Bytes},
    extract::rejection::JsonRejection,
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::{Stream, StreamExt};
use serde_json::{json, Value};

use super::infer_status_code_from_error;
use crate::embedded::formats::{self, ChatRequest, FormatError, SseEvent};
use crate::embedded::GatewayError;
use crate::providers::ProviderTrait;
use crate::proxy::pipeline::stages::{
    add_route_headers, AuthStage, AuthorizationStage, AutoRouteStage, BudgetCheckStage,
    BudgetUpdateStage, CallbackEndStage, CallbackStartStage, CostCalculateStage,
    InputGuardrailStage, LoggingStage, WebhookStage,
};
use crate::proxy::pipeline::{
    PipelineBuilder, PipelineStage, RequestContext, StageError, StageResult,
};
use crate::proxy::server::AppState;

/// The public API shape a request arrived in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inbound {
    /// OpenAI Responses API.
    Responses,
    /// Anthropic Messages API.
    Messages,
}

impl Inbound {
    fn endpoint(self) -> &'static str {
        match self {
            Inbound::Responses => "/v1/responses",
            Inbound::Messages => "/v1/messages",
        }
    }

    fn to_chat(self, body: &Value) -> Result<ChatRequest, FormatError> {
        match self {
            Inbound::Responses => formats::responses::request_to_chat(body),
            Inbound::Messages => formats::anthropic::request_to_chat(body),
        }
    }

    fn answer_from_chat(self, response: &Value, model: &str) -> Value {
        match self {
            Inbound::Responses => formats::responses::chat_to_response(response, model),
            Inbound::Messages => formats::anthropic::chat_to_response(response, model),
        }
    }

    /// An error in this format's own shape.
    fn error(self, status: StatusCode, message: &str) -> Response {
        let body = match self {
            Inbound::Responses => formats::responses::error_body(status.as_u16(), message),
            Inbound::Messages => formats::anthropic::error_body(status.as_u16(), message),
        };
        (status, Json(body)).into_response()
    }

    fn stage_error(self, err: &StageError) -> Response {
        let mut status = err.status_code;
        // Provider failures surface as 500s carrying the upstream status in the message.
        if status == StatusCode::INTERNAL_SERVER_ERROR {
            status = infer_status_code_from_error(&err.message);
        }
        self.error(status, &err.message)
    }
}

/// `POST /v1/responses`
pub async fn responses(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    handle(state, headers, body, Inbound::Responses).await
}

/// `POST /v1/messages`
pub async fn messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    handle(state, headers, body, Inbound::Messages).await
}

/// `GET`/`DELETE /v1/responses/{id}`, `GET /v1/responses/{id}/input_items` and
/// `POST /v1/responses/{id}/cancel`: nothing is stored, so there is nothing to find.
pub async fn stored_response(Path(params): Path<HashMap<String, String>>) -> Response {
    let id = params.get("response_id").map(String::as_str).unwrap_or("");
    Inbound::Responses.error(
        StatusCode::NOT_FOUND,
        &format!(
            "Response '{id}' not found: ultrallm's /v1/responses is stateless and does not \
             store responses, so they cannot be retrieved, listed, deleted or cancelled. \
             Send the whole conversation in `input` instead of `previous_response_id`."
        ),
    )
}

async fn handle(
    state: AppState,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
    inbound: Inbound,
) -> Response {
    // The body is parsed by axum's JSON extractor; a rejection (bad JSON, wrong
    // content type) is answered in the caller's API format.
    let parsed = match body {
        Ok(Json(value)) => value,
        Err(rejection) => return inbound.error(rejection.status(), &rejection.body_text()),
    };
    let request = match inbound.to_chat(&parsed) {
        Ok(request) => request,
        Err(FormatError::Invalid(message)) => {
            return inbound.error(StatusCode::BAD_REQUEST, &message)
        }
        Err(FormatError::Unsupported(message)) => {
            return inbound.error(
                StatusCode::BAD_REQUEST,
                &format!("Not supported by ultrallm: {message}"),
            )
        }
    };
    let ChatRequest {
        model,
        messages,
        mut params,
        stream,
    } = request;
    if stream {
        params.insert("stream".into(), json!(true));
    }

    let mut ctx = RequestContext::new(model.clone(), messages, params, stream, headers);
    ctx.endpoint = inbound.endpoint();
    // Per-request guardrail selection (`guardrails` or `metadata.guardrails`), as on chat.
    ctx.requested_guardrails = crate::proxy::guardrails::manager::requested_guardrails(&parsed);
    ctx.route_options.tags = crate::proxy::router::tags::request_tags(&ctx.headers, &parsed);
    if let Some(Value::Object(meta)) = parsed.get("metadata") {
        ctx.metadata = meta.clone().into_iter().collect();
    }

    if stream {
        return stream_response(state, ctx, inbound, model).await;
    }

    match PipelineBuilder::chat_completions()
        .execute(ctx, &state)
        .await
    {
        Ok(ctx) => match ctx.response {
            Some(response) => {
                let mut resp = (
                    StatusCode::OK,
                    Json(inbound.answer_from_chat(&response, &model)),
                )
                    .into_response();
                add_route_headers(&mut resp, ctx.route_match.as_ref());
                resp
            }
            None => inbound.error(
                StatusCode::INTERNAL_SERVER_ERROR,
                ctx.error.as_deref().unwrap_or("No response generated"),
            ),
        },
        Err(err) => inbound.stage_error(&err),
    }
}

/// Runs pipeline stages in order, stopping at the first error or short-circuit.
async fn run_stages(
    stages: &[&dyn PipelineStage],
    ctx: &mut RequestContext,
    state: &AppState,
) -> Result<(), StageError> {
    for stage in stages {
        match stage.process(ctx, state).await {
            Ok(StageResult::Continue) => {}
            Ok(StageResult::ShortCircuit) => break,
            Ok(StageResult::Error(err)) => return Err(err),
            Err(err) => {
                return Err(StageError::internal_error(format!(
                    "Pipeline stage '{}' failed: {err}",
                    stage.name()
                )))
            }
        }
    }
    Ok(())
}

/// Records cost, budget usage, callbacks, the request log and webhooks for a finished
/// (or failed) stream, in the background.
fn finish_stream(state: AppState, mut ctx: RequestContext) {
    tokio::spawn(async move {
        let stages: [&dyn PipelineStage; 5] = [
            &CostCalculateStage,
            &BudgetUpdateStage,
            &CallbackEndStage,
            &LoggingStage,
            &WebhookStage,
        ];
        if let Err(err) = run_stages(&stages, &mut ctx, &state).await {
            tracing::warn!("post-stream bookkeeping failed: {}", err.message);
        }
    });
}

type Chunks = Pin<Box<dyn Stream<Item = anyhow::Result<Value>> + Send>>;

/// What the chosen deployment answered with.
enum Upstream {
    Stream(reqwest::Response),
    /// The provider cannot stream; its complete answer is replayed as chunks.
    Complete(Value),
}

async fn open_stream(
    provider: Arc<dyn ProviderTrait>,
    messages: Value,
    params: HashMap<String, Value>,
) -> anyhow::Result<Upstream> {
    if provider.supports_streaming() {
        if let Some(response) = provider
            .chat_completion_stream(messages.clone(), params.clone())
            .await?
        {
            let status = response.status();
            if !status.is_success() {
                let text = response.text().await.unwrap_or_default();
                anyhow::bail!(
                    "{} status {}: {}",
                    provider.get_provider_name(),
                    status.as_u16(),
                    text
                );
            }
            return Ok(Upstream::Stream(response));
        }
    }
    let mut params = params;
    params.remove("stream");
    params.remove("stream_options");
    provider
        .chat_completion(messages, params)
        .await
        .map(Upstream::Complete)
}

fn usage_tokens(usage: &Value) -> Option<(i32, i32)> {
    let prompt = usage.get("prompt_tokens")?.as_i64()?;
    let completion = usage.get("completion_tokens")?.as_i64()?;
    Some((prompt as i32, completion as i32))
}

async fn stream_response(
    state: AppState,
    mut ctx: RequestContext,
    inbound: Inbound,
    model: String,
) -> Response {
    // Admission: the same checks the non-streaming pipeline runs before the provider call.
    let admission: [&dyn PipelineStage; 6] = [
        &AuthStage,
        &AuthorizationStage,
        &AutoRouteStage,
        &InputGuardrailStage,
        &BudgetCheckStage,
        &CallbackStartStage,
    ];
    if let Err(err) = run_stages(&admission, &mut ctx, &state).await {
        return inbound.stage_error(&err);
    }

    let messages = ctx.messages.clone();
    let params = ctx.params.clone();
    let attempt = state
        .router
        .execute_with_options(
            &ctx.model_name,
            Some(ctx.estimated_input_tokens),
            &ctx.route_options,
            |provider| open_stream(provider, messages.clone(), params.clone()),
        )
        .await;

    let (upstream, route) = match attempt {
        Ok(result) => result,
        Err(err) => {
            let error = GatewayError::from_provider(&err);
            tracing::warn!(model = %model, "streaming request failed: {}", error.message);
            ctx.error = Some(error.message.clone());
            ctx.status_code = error.status;
            finish_stream(state, ctx);
            let status = StatusCode::from_u16(error.status).unwrap_or(StatusCode::BAD_GATEWAY);
            return inbound.error(status, &error.message);
        }
    };

    let provider_name = route.provider.get_provider_name().to_string();
    let upstream_model = route.deployment.litellm_params.model.clone();
    ctx.provider = Some(route.provider.clone());
    ctx.provider_name = Some(provider_name.clone());
    ctx.deployment_id = Some(route.deployment_id.clone());

    let chunks: Chunks = match upstream {
        Upstream::Stream(response) if provider_name == "chatgpt" => {
            crate::providers::chatgpt::stream::chunk_stream(response, &upstream_model)
        }
        Upstream::Stream(response) => {
            crate::streaming::chunks::chunk_stream(&provider_name, response, &upstream_model)
        }
        Upstream::Complete(response) => Box::pin(futures_util::stream::iter(
            crate::embedded::completion_as_chunks(&response),
        )),
    };

    translate_stream(state, ctx, chunks, inbound, &model)
}

enum Translator {
    Responses(Box<formats::responses::ResponsesStream>),
    Messages(Box<formats::anthropic::MessagesStream>),
}

struct StreamState {
    translator: Translator,
    /// Taken when the stream ends; `None` afterwards.
    ctx: Option<RequestContext>,
    app: AppState,
    usage: Option<(i32, i32)>,
    failed: Option<GatewayError>,
    finished: bool,
}

impl StreamState {
    fn on_chunk(&mut self, chunk: &Value) -> Vec<SseEvent> {
        if let Some(tokens) = chunk.get("usage").and_then(usage_tokens) {
            self.usage = Some(tokens);
        }
        match &mut self.translator {
            Translator::Responses(t) => t.on_chunk(chunk),
            Translator::Messages(t) => t.on_chunk(chunk),
        }
    }

    fn on_end(&mut self) -> Vec<SseEvent> {
        self.finished = true;
        match &mut self.translator {
            Translator::Responses(t) => t.finish(),
            Translator::Messages(t) => t.finish(),
        }
    }

    fn on_error(&mut self, error: &anyhow::Error) -> Vec<SseEvent> {
        let error = GatewayError::from_provider(error);
        let events = match &mut self.translator {
            Translator::Responses(t) => t.fail(&error.message),
            Translator::Messages(t) => t.fail(error.status, &error.message),
        };
        self.failed = Some(error);
        events
    }

    /// Hands the request to the post-stream bookkeeping, once.
    fn settle(&mut self) {
        let Some(mut ctx) = self.ctx.take() else {
            return;
        };
        if let Some((input, output)) = self.usage {
            ctx.actual_input_tokens = Some(input);
            ctx.actual_output_tokens = Some(output);
        }
        match self.failed.take() {
            Some(error) => {
                ctx.status_code = error.status;
                ctx.error = Some(error.message);
            }
            None if self.finished => {
                ctx.status_code = 200;
                ctx.response = Some(json!({
                    "object": "stream",
                    "usage": self.usage.map(|(input, output)| json!({
                        "prompt_tokens": input,
                        "completion_tokens": output,
                        "total_tokens": input + output,
                    })),
                }));
            }
            None => {
                ctx.status_code = 499;
                ctx.error = Some("client closed the stream".into());
            }
        }
        finish_stream(self.app.clone(), ctx);
    }
}

/// Settles the request however the body ends, including the client going away.
struct Guard(Arc<Mutex<StreamState>>);

impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.lock() {
            state.settle();
        }
    }
}

fn render(events: Vec<SseEvent>) -> Bytes {
    Bytes::from(events.iter().map(SseEvent::to_wire).collect::<String>())
}

fn translate_stream(
    app: AppState,
    ctx: RequestContext,
    chunks: Chunks,
    inbound: Inbound,
    model: &str,
) -> Response {
    let route_headers = ctx
        .route_match
        .as_ref()
        .map(crate::proxy::pipeline::stages::route_headers);
    let translator = match inbound {
        Inbound::Responses => {
            Translator::Responses(Box::new(formats::responses::ResponsesStream::new(model)))
        }
        Inbound::Messages => {
            Translator::Messages(Box::new(formats::anthropic::MessagesStream::new(model)))
        }
    };
    let state = Arc::new(Mutex::new(StreamState {
        translator,
        ctx: Some(ctx),
        app,
        usage: None,
        failed: None,
        finished: false,
    }));
    let guard = Arc::new(Guard(state.clone()));

    let body = chunks
        .map(Some)
        .chain(futures_util::stream::once(async { None }))
        .scan(false, move |stopped, item| {
            if *stopped {
                return futures_util::future::ready(None);
            }
            let mut state = state.lock().expect("stream state");
            let events = match item {
                Some(Ok(chunk)) => state.on_chunk(&chunk),
                Some(Err(error)) => {
                    *stopped = true;
                    state.on_error(&error)
                }
                None => {
                    *stopped = true;
                    let events = state.on_end();
                    state.settle();
                    events
                }
            };
            futures_util::future::ready(Some(events))
        })
        .filter(|events| futures_util::future::ready(!events.is_empty()))
        .map(move |events| {
            let _keep = &guard;
            Ok::<_, std::convert::Infallible>(render(events))
        });

    let mut response = Response::new(Body::from_stream(body));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    if let Some(route_headers) = route_headers {
        headers.extend(route_headers);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_is_read_from_openai_usage() {
        assert_eq!(
            usage_tokens(&json!({"prompt_tokens": 7, "completion_tokens": 3})),
            Some((7, 3))
        );
        assert_eq!(usage_tokens(&json!({"prompt_tokens": 7})), None);
    }

    #[test]
    fn errors_use_each_format_shape() {
        let r = Inbound::Messages.error(StatusCode::NOT_FOUND, "nope");
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
        let r = Inbound::Responses.error(StatusCode::BAD_REQUEST, "bad");
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    }
}
