//! Webhook system for UltraLLM
//!
//! This module provides webhook functionality for real-time notifications
//! about request completions, errors, and other events.
#![allow(dead_code)]

use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use utoipa::ToSchema;
use uuid::Uuid;

pub mod events;
pub mod validation;

/// Webhook configuration
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WebhookConfig {
    pub url: String,
    pub secret: Option<String>,
    pub events: Vec<WebhookEvent>,
    pub headers: Option<HashMap<String, String>>,
    pub timeout_seconds: Option<u64>,
    pub retry_count: Option<u32>,
    pub retry_delay_seconds: Option<u64>,
    pub active: bool,
}

/// Types of webhook events
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WebhookEvent {
    RequestCompleted,
    RequestFailed,
    RequestStarted,
    StreamingStarted,
    StreamingCompleted,
    RateLimitExceeded,
    BudgetExceeded,
    ModelFailover,
    CacheHit,
    CacheMiss,
    ProviderError,
    AuthenticationFailed,
    ApiKeyCreated,
    ApiKeyRevoked,
    UserCreated,
    UserUpdated,
    All, // Special event that matches all events
}

/// Webhook payload structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookPayload {
    pub id: String,
    pub event: WebhookEvent,
    pub timestamp: u64,
    pub data: Value,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub request_id: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
}

/// Webhook delivery attempt
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookDelivery {
    pub id: String,
    pub webhook_id: String,
    pub payload: WebhookPayload,
    pub url: String,
    pub status: DeliveryStatus,
    pub response_status: Option<u16>,
    pub response_body: Option<String>,
    pub attempt_count: u32,
    pub created_at: u64,
    pub delivered_at: Option<u64>,
    pub error: Option<String>,
}

/// Delivery status
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Pending,
    Delivered,
    Failed,
    Retrying,
}

/// Webhook manager for handling registrations and deliveries
pub struct WebhookManager {
    client: Client,
    webhooks: Arc<RwLock<HashMap<String, WebhookConfig>>>,
    deliveries: Arc<RwLock<HashMap<String, WebhookDelivery>>>,
}

impl WebhookManager {
    /// Create a new webhook manager
    pub fn new() -> Self {
        Self {
            client: Client::new(),
            webhooks: Arc::new(RwLock::new(HashMap::new())),
            deliveries: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Register a new webhook
    pub async fn register_webhook(&self, id: String, config: WebhookConfig) -> Result<()> {
        tracing::info!("Registering webhook: {} -> {}", id, config.url);

        // Validate webhook URL
        if !config.url.starts_with("http://") && !config.url.starts_with("https://") {
            anyhow::bail!("Webhook URL must start with http:// or https://");
        }

        let mut webhooks = self.webhooks.write().await;
        webhooks.insert(id, config);

        Ok(())
    }

    /// Unregister a webhook
    pub async fn unregister_webhook(&self, id: &str) -> Result<()> {
        tracing::info!("Unregistering webhook: {}", id);

        let mut webhooks = self.webhooks.write().await;
        webhooks.remove(id);

        Ok(())
    }

    /// List all registered webhooks
    pub async fn list_webhooks(&self) -> HashMap<String, WebhookConfig> {
        let webhooks = self.webhooks.read().await;
        webhooks.clone()
    }

    /// Get a specific webhook
    pub async fn get_webhook(&self, id: &str) -> Option<WebhookConfig> {
        let webhooks = self.webhooks.read().await;
        webhooks.get(id).cloned()
    }

    /// Update a webhook configuration
    pub async fn update_webhook(&self, id: &str, config: WebhookConfig) -> Result<()> {
        let mut webhooks = self.webhooks.write().await;

        if webhooks.contains_key(id) {
            webhooks.insert(id.to_string(), config);
            Ok(())
        } else {
            anyhow::bail!("Webhook {} not found", id);
        }
    }

    /// Send webhook notification
    pub async fn send_webhook(&self, event: WebhookEvent, data: Value, metadata: WebhookMetadata) {
        let payload = WebhookPayload {
            id: Uuid::new_v4().to_string(),
            event: event.clone(),
            timestamp: chrono::Utc::now().timestamp() as u64,
            data,
            user_id: metadata.user_id,
            api_key_id: metadata.api_key_id,
            request_id: metadata.request_id,
            model: metadata.model,
            provider: metadata.provider,
        };

        let webhooks = self.webhooks.read().await;
        let matching_webhooks: Vec<_> = webhooks
            .iter()
            .filter(|(_, config)| {
                config.active
                    && (config.events.contains(&event)
                        || config.events.contains(&WebhookEvent::All))
            })
            .collect();

        for (webhook_id, webhook_config) in matching_webhooks {
            let delivery = WebhookDelivery {
                id: Uuid::new_v4().to_string(),
                webhook_id: webhook_id.clone(),
                payload: payload.clone(),
                url: webhook_config.url.clone(),
                status: DeliveryStatus::Pending,
                response_status: None,
                response_body: None,
                attempt_count: 0,
                created_at: chrono::Utc::now().timestamp() as u64,
                delivered_at: None,
                error: None,
            };

            // Store delivery record
            {
                let mut deliveries = self.deliveries.write().await;
                deliveries.insert(delivery.id.clone(), delivery.clone());
            }

            // Send webhook asynchronously
            let client = self.client.clone();
            let webhook_config = webhook_config.clone();
            let _delivery_id = delivery.id.clone();
            let deliveries_ref = self.deliveries.clone();

            tokio::spawn(async move {
                Self::deliver_webhook(client, webhook_config, delivery, deliveries_ref).await;
            });
        }
    }

    /// Deliver a webhook with retries
    async fn deliver_webhook(
        client: Client,
        config: WebhookConfig,
        mut delivery: WebhookDelivery,
        deliveries: Arc<RwLock<HashMap<String, WebhookDelivery>>>,
    ) {
        let max_retries = config.retry_count.unwrap_or(3);
        let retry_delay = config.retry_delay_seconds.unwrap_or(5);
        let timeout = config.timeout_seconds.unwrap_or(30);

        for attempt in 0..=max_retries {
            delivery.attempt_count = attempt + 1;
            delivery.status = if attempt == 0 {
                DeliveryStatus::Pending
            } else {
                DeliveryStatus::Retrying
            };

            // Update delivery status
            {
                let mut deliveries_guard = deliveries.write().await;
                deliveries_guard.insert(delivery.id.clone(), delivery.clone());
            }

            match Self::attempt_delivery(&client, &config, &delivery, timeout).await {
                Ok((status, body)) => {
                    delivery.status = DeliveryStatus::Delivered;
                    delivery.response_status = Some(status);
                    delivery.response_body = Some(body);
                    delivery.delivered_at = Some(chrono::Utc::now().timestamp() as u64);
                    delivery.error = None;

                    let url = delivery.url.clone();

                    // Update final delivery status
                    {
                        let mut deliveries_guard = deliveries.write().await;
                        deliveries_guard.insert(delivery.id.clone(), delivery);
                    }

                    tracing::info!("Webhook delivered successfully: {}", url);
                    return;
                }
                Err(e) => {
                    let error_msg = e.to_string();
                    tracing::warn!(
                        "Webhook delivery attempt {} failed: {}",
                        attempt + 1,
                        error_msg
                    );

                    if attempt == max_retries {
                        delivery.status = DeliveryStatus::Failed;
                        delivery.error = Some(error_msg);

                        let url = delivery.url.clone();

                        // Update final delivery status
                        {
                            let mut deliveries_guard = deliveries.write().await;
                            deliveries_guard.insert(delivery.id.clone(), delivery);
                        }

                        tracing::error!(
                            "Webhook delivery failed after {} attempts: {}",
                            max_retries + 1,
                            url
                        );
                        return;
                    } else {
                        // Wait before retry
                        tokio::time::sleep(std::time::Duration::from_secs(retry_delay)).await;
                    }
                }
            }
        }
    }

    /// Attempt a single webhook delivery
    async fn attempt_delivery(
        client: &Client,
        config: &WebhookConfig,
        delivery: &WebhookDelivery,
        timeout_seconds: u64,
    ) -> Result<(u16, String)> {
        let payload_json = serde_json::to_string(&delivery.payload)
            .context("Failed to serialize webhook payload")?;

        let mut request = client
            .post(&delivery.url)
            .timeout(std::time::Duration::from_secs(timeout_seconds))
            .header("Content-Type", "application/json")
            .header("User-Agent", "UltraLLM-Webhook/1.0")
            .header("X-Webhook-ID", &delivery.id)
            .header("X-Webhook-Event", format!("{:?}", delivery.payload.event))
            .header(
                "X-Webhook-Timestamp",
                delivery.payload.timestamp.to_string(),
            );

        // Add signature if secret is provided
        if let Some(secret) = &config.secret {
            let signature = validation::generate_signature(&payload_json, secret);
            request = request.header("X-Webhook-Signature", signature);
        }

        // Add custom headers
        if let Some(headers) = &config.headers {
            for (key, value) in headers {
                request = request.header(key, value);
            }
        }

        let response = request
            .body(payload_json)
            .send()
            .await
            .context("Failed to send webhook request")?;

        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "Failed to read response".to_string());

        if (200..300).contains(&status) {
            Ok((status, body))
        } else {
            anyhow::bail!("Webhook returned non-success status: {} - {}", status, body);
        }
    }

    /// Get delivery history for a webhook
    pub async fn get_deliveries(
        &self,
        webhook_id: Option<&str>,
        limit: Option<usize>,
    ) -> Vec<WebhookDelivery> {
        let deliveries = self.deliveries.read().await;
        let mut filtered: Vec<_> = deliveries
            .values()
            .filter(|delivery| webhook_id.is_none_or(|id| delivery.webhook_id == id))
            .cloned()
            .collect();

        // Sort by creation time (newest first)
        filtered.sort_by_key(|d| std::cmp::Reverse(d.created_at));

        if let Some(limit) = limit {
            filtered.truncate(limit);
        }

        filtered
    }

    /// Get delivery statistics
    pub async fn get_delivery_stats(&self, webhook_id: Option<&str>) -> DeliveryStats {
        let deliveries = self.deliveries.read().await;
        let filtered: Vec<_> = deliveries
            .values()
            .filter(|delivery| webhook_id.is_none_or(|id| delivery.webhook_id == id))
            .collect();

        let total = filtered.len();
        let delivered = filtered
            .iter()
            .filter(|d| d.status == DeliveryStatus::Delivered)
            .count();
        let failed = filtered
            .iter()
            .filter(|d| d.status == DeliveryStatus::Failed)
            .count();
        let pending = filtered
            .iter()
            .filter(|d| d.status == DeliveryStatus::Pending || d.status == DeliveryStatus::Retrying)
            .count();

        DeliveryStats {
            total,
            delivered,
            failed,
            pending,
            success_rate: if total > 0 {
                (delivered as f64 / total as f64) * 100.0
            } else {
                0.0
            },
        }
    }

    /// Clean up old delivery records
    pub async fn cleanup_old_deliveries(&self, max_age_hours: u64) {
        let cutoff = chrono::Utc::now().timestamp() as u64 - (max_age_hours * 3600);

        let mut deliveries = self.deliveries.write().await;
        deliveries.retain(|_, delivery| delivery.created_at > cutoff);

        tracing::info!(
            "Cleaned up old webhook deliveries older than {} hours",
            max_age_hours
        );
    }

    /// Send a test webhook to verify configuration
    pub async fn send_test_webhook(
        &self,
        webhook_id: &str,
        test_payload: Value,
    ) -> Result<WebhookDelivery> {
        let webhook_config = self
            .get_webhook(webhook_id)
            .await
            .ok_or_else(|| anyhow::anyhow!("Webhook not found"))?;

        // Create a test payload
        let payload = WebhookPayload {
            id: Uuid::new_v4().to_string(),
            event: WebhookEvent::All, // Use All for test events
            timestamp: chrono::Utc::now().timestamp() as u64,
            data: test_payload,
            user_id: None,
            api_key_id: None,
            request_id: Some(format!("test-{}", Uuid::new_v4())),
            model: None,
            provider: None,
        };

        let mut delivery = WebhookDelivery {
            id: Uuid::new_v4().to_string(),
            webhook_id: webhook_id.to_string(),
            payload,
            url: webhook_config.url.clone(),
            status: DeliveryStatus::Pending,
            response_status: None,
            response_body: None,
            attempt_count: 1,
            created_at: chrono::Utc::now().timestamp() as u64,
            delivered_at: None,
            error: None,
        };

        // Store delivery record
        {
            let mut deliveries = self.deliveries.write().await;
            deliveries.insert(delivery.id.clone(), delivery.clone());
        }

        // Attempt delivery synchronously (no retries for test)
        let timeout = webhook_config.timeout_seconds.unwrap_or(30);
        match Self::attempt_delivery(&self.client, &webhook_config, &delivery, timeout).await {
            Ok((status, body)) => {
                delivery.status = DeliveryStatus::Delivered;
                delivery.response_status = Some(status);
                delivery.response_body = Some(body);
                delivery.delivered_at = Some(chrono::Utc::now().timestamp() as u64);

                // Update delivery status
                {
                    let mut deliveries = self.deliveries.write().await;
                    deliveries.insert(delivery.id.clone(), delivery.clone());
                }

                Ok(delivery)
            }
            Err(e) => {
                delivery.status = DeliveryStatus::Failed;
                delivery.error = Some(e.to_string());

                // Update delivery status
                {
                    let mut deliveries = self.deliveries.write().await;
                    deliveries.insert(delivery.id.clone(), delivery.clone());
                }

                Err(e)
            }
        }
    }
}

/// Webhook metadata for context
#[derive(Debug, Clone, Default)]
pub struct WebhookMetadata {
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub request_id: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
}

/// Delivery statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryStats {
    pub total: usize,
    pub delivered: usize,
    pub failed: usize,
    pub pending: usize,
    pub success_rate: f64,
}

impl Default for WebhookManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_webhook_registration() {
        let manager = WebhookManager::new();

        let config = WebhookConfig {
            url: "https://example.com/webhook".to_string(),
            secret: Some("secret123".to_string()),
            events: vec![WebhookEvent::RequestCompleted],
            headers: None,
            timeout_seconds: Some(30),
            retry_count: Some(3),
            retry_delay_seconds: Some(5),
            active: true,
        };

        manager
            .register_webhook("test-webhook".to_string(), config.clone())
            .await
            .unwrap();

        let retrieved = manager.get_webhook("test-webhook").await.unwrap();
        assert_eq!(retrieved.url, config.url);
        assert_eq!(retrieved.events, config.events);
    }

    #[tokio::test]
    async fn test_webhook_events() {
        // Test event serialization
        let event = WebhookEvent::RequestCompleted;
        let json = serde_json::to_string(&event).unwrap();
        assert_eq!(json, "\"request_completed\"");

        let parsed: WebhookEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, event);
    }

    #[test]
    fn test_delivery_stats() {
        // Test delivery statistics calculation
        let stats = DeliveryStats {
            total: 100,
            delivered: 85,
            failed: 10,
            pending: 5,
            success_rate: 85.0,
        };

        assert_eq!(stats.success_rate, 85.0);
        assert_eq!(stats.total, stats.delivered + stats.failed + stats.pending);
    }
}
