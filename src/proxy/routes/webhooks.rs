//! Webhook management endpoints

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use utoipa::ToSchema;

use super::ErrorResponse;
use crate::proxy::server::AppState;
use crate::webhooks::{WebhookConfig, WebhookEvent};

/// Request to create/update a webhook
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CreateWebhookRequest {
    pub url: String,
    pub secret: Option<String>,
    pub events: Vec<WebhookEvent>,
    pub headers: Option<HashMap<String, String>>,
    pub timeout_seconds: Option<u64>,
    pub retry_count: Option<u32>,
    pub retry_delay_seconds: Option<u64>,
    #[serde(default = "default_active")]
    pub active: bool,
}

fn default_active() -> bool {
    true
}

/// Query parameters for webhook delivery history
#[derive(Debug, Deserialize, ToSchema)]
pub struct DeliveryQuery {
    pub webhook_id: Option<String>,
    pub limit: Option<usize>,
}

/// List all webhooks
#[utoipa::path(
    get,
    path = "/admin/webhooks",
    tag = "webhooks",
    responses(
        (status = 200, description = "List of webhooks", body = Value),
    )
)]
pub async fn list_webhooks(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let webhooks = state.webhook_manager.list_webhooks().await;
    Ok(Json(json!({"webhooks": webhooks})))
}

/// Get a specific webhook
#[utoipa::path(
    get,
    path = "/admin/webhooks/{webhook_id}",
    tag = "webhooks",
    params(
        ("webhook_id" = String, Path, description = "Webhook ID")
    ),
    responses(
        (status = 200, description = "Webhook configuration", body = Value),
        (status = 404, description = "Webhook not found"),
    )
)]
pub async fn get_webhook(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    match state.webhook_manager.get_webhook(&webhook_id).await {
        Some(webhook) => Ok(Json(json!({"webhook": webhook}))),
        None => {
            let error = ErrorResponse::new(
                "webhook_not_found",
                "NOT_FOUND",
                format!("Webhook {} not found", webhook_id),
            );
            Err((StatusCode::NOT_FOUND, Json(error)))
        }
    }
}

/// Create a new webhook
#[utoipa::path(
    post,
    path = "/admin/webhooks",
    tag = "webhooks",
    request_body = CreateWebhookRequest,
    responses(
        (status = 201, description = "Webhook created", body = Value),
        (status = 400, description = "Invalid request"),
    )
)]
pub async fn create_webhook(
    State(state): State<AppState>,
    Json(request): Json<CreateWebhookRequest>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let webhook_id = uuid::Uuid::new_v4().to_string();

    let config = WebhookConfig {
        url: request.url,
        secret: request.secret,
        events: request.events,
        headers: request.headers,
        timeout_seconds: request.timeout_seconds,
        retry_count: request.retry_count,
        retry_delay_seconds: request.retry_delay_seconds,
        active: request.active,
    };

    match state
        .webhook_manager
        .register_webhook(webhook_id.clone(), config)
        .await
    {
        Ok(_) => Ok((
            StatusCode::CREATED,
            Json(json!({
                "webhook_id": webhook_id,
                "message": "Webhook created successfully"
            })),
        )),
        Err(err) => {
            let error =
                ErrorResponse::new("webhook_creation_failed", "BAD_REQUEST", err.to_string());
            Err((StatusCode::BAD_REQUEST, Json(error)))
        }
    }
}

/// Update an existing webhook
#[utoipa::path(
    put,
    path = "/admin/webhooks/{webhook_id}",
    tag = "webhooks",
    params(
        ("webhook_id" = String, Path, description = "Webhook ID")
    ),
    request_body = CreateWebhookRequest,
    responses(
        (status = 200, description = "Webhook updated", body = Value),
        (status = 404, description = "Webhook not found"),
    )
)]
pub async fn update_webhook(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    Json(request): Json<CreateWebhookRequest>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let config = WebhookConfig {
        url: request.url,
        secret: request.secret,
        events: request.events,
        headers: request.headers,
        timeout_seconds: request.timeout_seconds,
        retry_count: request.retry_count,
        retry_delay_seconds: request.retry_delay_seconds,
        active: request.active,
    };

    match state
        .webhook_manager
        .update_webhook(&webhook_id, config)
        .await
    {
        Ok(_) => Ok(Json(json!({
            "webhook_id": webhook_id,
            "message": "Webhook updated successfully"
        }))),
        Err(err) => {
            let error = ErrorResponse::new("webhook_update_failed", "NOT_FOUND", err.to_string());
            Err((StatusCode::NOT_FOUND, Json(error)))
        }
    }
}

/// Delete a webhook
#[utoipa::path(
    delete,
    path = "/admin/webhooks/{webhook_id}",
    tag = "webhooks",
    params(
        ("webhook_id" = String, Path, description = "Webhook ID")
    ),
    responses(
        (status = 200, description = "Webhook deleted", body = Value),
        (status = 404, description = "Webhook not found"),
    )
)]
pub async fn delete_webhook(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    match state.webhook_manager.unregister_webhook(&webhook_id).await {
        Ok(_) => Ok(Json(json!({
            "webhook_id": webhook_id,
            "message": "Webhook deleted successfully"
        }))),
        Err(err) => {
            let error = ErrorResponse::new("webhook_deletion_failed", "NOT_FOUND", err.to_string());
            Err((StatusCode::NOT_FOUND, Json(error)))
        }
    }
}

/// Get webhook delivery history
#[utoipa::path(
    get,
    path = "/admin/webhooks/deliveries",
    tag = "webhooks",
    params(
        ("webhook_id" = Option<String>, Query, description = "Filter by webhook ID"),
        ("limit" = Option<usize>, Query, description = "Limit number of results")
    ),
    responses(
        (status = 200, description = "Webhook delivery history", body = Value),
    )
)]
pub async fn get_deliveries(
    State(state): State<AppState>,
    Query(query): Query<DeliveryQuery>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let deliveries = state
        .webhook_manager
        .get_deliveries(query.webhook_id.as_deref(), query.limit)
        .await;

    Ok(Json(json!({"deliveries": deliveries})))
}

/// Get webhook delivery statistics
#[utoipa::path(
    get,
    path = "/admin/webhooks/stats",
    tag = "webhooks",
    params(
        ("webhook_id" = Option<String>, Query, description = "Filter by webhook ID")
    ),
    responses(
        (status = 200, description = "Webhook delivery statistics", body = Value),
    )
)]
pub async fn get_delivery_stats(
    State(state): State<AppState>,
    Query(query): Query<DeliveryQuery>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    let stats = state
        .webhook_manager
        .get_delivery_stats(query.webhook_id.as_deref())
        .await;

    Ok(Json(json!({"stats": stats})))
}

/// Get deliveries for a specific webhook
#[utoipa::path(
    get,
    path = "/admin/webhooks/{webhook_id}/deliveries",
    tag = "webhooks",
    params(
        ("webhook_id" = String, Path, description = "Webhook ID"),
        ("limit" = Option<usize>, Query, description = "Limit number of results")
    ),
    responses(
        (status = 200, description = "Webhook deliveries", body = Value),
        (status = 404, description = "Webhook not found"),
    )
)]
pub async fn get_webhook_deliveries(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
    Query(query): Query<DeliveryQuery>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    // First verify webhook exists
    match state.webhook_manager.get_webhook(&webhook_id).await {
        Some(_) => {
            let deliveries = state
                .webhook_manager
                .get_deliveries(Some(&webhook_id), query.limit)
                .await;

            Ok(Json(json!({"deliveries": deliveries})))
        }
        None => {
            let error = ErrorResponse::new(
                "webhook_not_found",
                "NOT_FOUND",
                format!("Webhook {} not found", webhook_id),
            );
            Err((StatusCode::NOT_FOUND, Json(error)))
        }
    }
}

/// Test a webhook by sending a test event
#[utoipa::path(
    post,
    path = "/admin/webhooks/{webhook_id}/test",
    tag = "webhooks",
    params(
        ("webhook_id" = String, Path, description = "Webhook ID")
    ),
    responses(
        (status = 200, description = "Test webhook result", body = Value),
        (status = 404, description = "Webhook not found"),
        (status = 500, description = "Test failed"),
    )
)]
pub async fn test_webhook(
    State(state): State<AppState>,
    Path(webhook_id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorResponse>)> {
    // First verify webhook exists
    match state.webhook_manager.get_webhook(&webhook_id).await {
        Some(webhook) => {
            // Create a test event payload
            let test_payload = json!({
                "event": "webhook.test",
                "webhook_id": webhook_id,
                "timestamp": chrono::Utc::now().to_rfc3339(),
                "test": true,
                "message": "This is a test webhook delivery"
            });

            // Attempt to send the test webhook
            match state
                .webhook_manager
                .send_test_webhook(&webhook_id, test_payload.clone())
                .await
            {
                Ok(delivery) => Ok(Json(json!({
                    "success": true,
                    "message": "Test webhook sent successfully",
                    "delivery": delivery,
                    "webhook_url": webhook.url
                }))),
                Err(err) => {
                    // Return success=false but 200 status since the test itself worked
                    Ok(Json(json!({
                        "success": false,
                        "message": format!("Test webhook failed: {}", err),
                        "webhook_url": webhook.url
                    })))
                }
            }
        }
        None => {
            let error = ErrorResponse::new(
                "webhook_not_found",
                "NOT_FOUND",
                format!("Webhook {} not found", webhook_id),
            );
            Err((StatusCode::NOT_FOUND, Json(error)))
        }
    }
}
