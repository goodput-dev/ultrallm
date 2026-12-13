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

/// Shown in place of a secret: `****` plus the last four characters when the secret is
/// long enough that four characters reveal little, otherwise `****` alone.
fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() >= 16 {
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("****{tail}")
    } else {
        "****".to_string()
    }
}

/// Header names whose values are credentials and are masked on read.
fn is_sensitive_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "authorization",
        "cookie",
        "token",
        "secret",
        "key",
        "signature",
        "password",
    ]
    .iter()
    .any(|s| n.contains(s))
}

/// A webhook as returned to admins: the signing secret and credential-bearing header
/// values are masked, so reading the configuration never discloses them.
fn redacted(config: &WebhookConfig) -> serde_json::Value {
    let mut value = serde_json::to_value(config).unwrap_or_else(|_| json!({}));
    if let Some(obj) = value.as_object_mut() {
        obj.insert(
            "secret".to_string(),
            config
                .secret
                .as_deref()
                .map(|s| json!(mask_secret(s)))
                .unwrap_or(serde_json::Value::Null),
        );
        obj.insert("has_secret".to_string(), json!(config.secret.is_some()));
        if let Some(headers) = &config.headers {
            let masked: HashMap<&String, String> = headers
                .iter()
                .map(|(k, v)| {
                    let v = if is_sensitive_header(k) {
                        mask_secret(v)
                    } else {
                        v.clone()
                    };
                    (k, v)
                })
                .collect();
            obj.insert("headers".to_string(), json!(masked));
        }
    }
    value
}

/// On update, an omitted secret keeps the stored one and `""` removes it. A value equal
/// to the masked form of the stored secret (a read-modify-write round trip) keeps it too.
/// The same round-trip rule applies to masked header values.
fn merge_update(existing: Option<&WebhookConfig>, mut new: WebhookConfig) -> WebhookConfig {
    let Some(old) = existing else {
        return new;
    };
    new.secret = match new.secret.take() {
        None => old.secret.clone(),
        Some(s) if s.is_empty() => None,
        Some(s) if old.secret.as_deref().map(mask_secret).as_deref() == Some(s.as_str()) => {
            old.secret.clone()
        }
        Some(s) => Some(s),
    };
    if let (Some(new_headers), Some(old_headers)) = (new.headers.as_mut(), old.headers.as_ref()) {
        for (k, v) in new_headers.iter_mut() {
            if let Some(old_v) = old_headers.get(k) {
                if is_sensitive_header(k) && *v == mask_secret(old_v) {
                    *v = old_v.clone();
                }
            }
        }
    }
    new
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
    let webhooks: HashMap<String, serde_json::Value> = state
        .webhook_manager
        .list_webhooks()
        .await
        .iter()
        .map(|(id, config)| (id.clone(), redacted(config)))
        .collect();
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
        Some(webhook) => Ok(Json(json!({"webhook": redacted(&webhook)}))),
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
    let existing = state.webhook_manager.get_webhook(&webhook_id).await;
    let config = merge_update(existing.as_ref(), config);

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

#[cfg(test)]
mod tests {
    use super::*;

    fn config(secret: Option<&str>, headers: &[(&str, &str)]) -> WebhookConfig {
        WebhookConfig {
            url: "https://hooks.example.com/ultrallm".to_string(),
            secret: secret.map(str::to_string),
            events: vec![WebhookEvent::BudgetExceeded],
            headers: if headers.is_empty() {
                None
            } else {
                Some(
                    headers
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_string()))
                        .collect(),
                )
            },
            timeout_seconds: None,
            retry_count: None,
            retry_delay_seconds: None,
            active: true,
        }
    }

    #[test]
    fn masks_secret_and_credential_headers_on_read() {
        let secret = "whsec_5f1e2d3c4b5a69788796a5b4c3d2e1f0";
        let c = config(
            Some(secret),
            &[
                ("Authorization", "Bearer abcdefghijklmnopqrstuvwxyz"),
                ("X-Env", "prod"),
            ],
        );
        let v = redacted(&c);
        let text = v.to_string();
        assert!(!text.contains(secret), "secret leaked: {text}");
        assert!(!text.contains("abcdefghijklmnop"), "header leaked: {text}");
        assert_eq!(v["secret"], "****e1f0");
        assert_eq!(v["has_secret"], true);
        assert_eq!(v["headers"]["X-Env"], "prod");
        assert_eq!(v["url"], "https://hooks.example.com/ultrallm");
    }

    #[test]
    fn short_secrets_reveal_nothing() {
        assert_eq!(mask_secret("abc"), "****");
        let v = redacted(&config(None, &[]));
        assert!(v["secret"].is_null());
        assert_eq!(v["has_secret"], false);
    }

    #[test]
    fn update_keeps_secret_when_omitted_or_round_tripped() {
        let secret = "whsec_5f1e2d3c4b5a69788796a5b4c3d2e1f0";
        let old = config(
            Some(secret),
            &[("Authorization", "Bearer abcdefghijklmnopqrstuvwxyz")],
        );

        let kept = merge_update(Some(&old), config(None, &[]));
        assert_eq!(kept.secret.as_deref(), Some(secret));

        let masked = mask_secret(secret);
        let masked_header = mask_secret("Bearer abcdefghijklmnopqrstuvwxyz");
        let round_trip = merge_update(
            Some(&old),
            config(Some(&masked), &[("Authorization", &masked_header)]),
        );
        assert_eq!(round_trip.secret.as_deref(), Some(secret));
        assert_eq!(
            round_trip.headers.unwrap()["Authorization"],
            "Bearer abcdefghijklmnopqrstuvwxyz"
        );

        let cleared = merge_update(Some(&old), config(Some(""), &[]));
        assert_eq!(cleared.secret, None);

        let replaced = merge_update(Some(&old), config(Some("whsec_new_value_0123456789"), &[]));
        assert_eq!(
            replaced.secret.as_deref(),
            Some("whsec_new_value_0123456789")
        );
    }
}
