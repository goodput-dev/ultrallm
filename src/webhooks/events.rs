//! Webhook event definitions and helpers
#![allow(clippy::too_many_arguments)]

use super::*;

/// Request completion event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestCompletedData {
    pub request_id: String,
    pub model: String,
    pub provider: String,
    pub duration_ms: u64,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub total_tokens: u32,
    pub cost: f64,
    pub cached: bool,
    pub status_code: u16,
}

/// Request failed event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestFailedData {
    pub request_id: String,
    pub model: String,
    pub provider: String,
    pub error_type: String,
    pub error_message: String,
    pub duration_ms: u64,
    pub status_code: Option<u16>,
    pub retry_count: u32,
}

/// Request started event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestStartedData {
    pub request_id: String,
    pub model: String,
    pub provider: String,
    pub timestamp: u64,
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub endpoint: String,
    pub stream: bool,
}

/// Rate limit exceeded event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimitExceededData {
    pub request_id: String,
    pub model: String,
    pub provider: String,
    pub limit_type: String, // "rpm", "tpm", "concurrent", etc.
    pub current_usage: u64,
    pub limit: u64,
    pub reset_time: Option<u64>,
    pub retry_after: Option<u64>,
}

/// Budget exceeded event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetExceededData {
    pub user_id: Option<String>,
    pub api_key_id: Option<String>,
    pub budget_type: String, // "user", "api_key", "global"
    pub current_spend: f64,
    pub budget_limit: f64,
    pub period: String, // "daily", "monthly", etc.
    pub period_start: u64,
    pub period_end: u64,
}

/// Model failover event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelFailoverData {
    pub request_id: String,
    pub original_model: String,
    pub original_provider: String,
    pub fallback_model: String,
    pub fallback_provider: String,
    pub failure_reason: String,
    pub attempt_count: u32,
}

/// Cache hit/miss event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEventData {
    pub request_id: String,
    pub model: String,
    pub cache_key: String,
    pub cache_type: String, // "redis", "memory"
    pub ttl_seconds: Option<u64>,
    pub size_bytes: Option<u64>,
}

/// Provider error event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderErrorData {
    pub request_id: String,
    pub model: String,
    pub provider: String,
    pub error_code: String,
    pub error_message: String,
    pub http_status: Option<u16>,
    pub response_headers: Option<HashMap<String, String>>,
    pub retry_able: bool,
}

/// Authentication failed event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthenticationFailedData {
    pub request_id: String,
    pub api_key_prefix: Option<String>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub endpoint: String,
    pub failure_reason: String, // "invalid_key", "expired_key", "insufficient_permissions", etc.
}

/// API key lifecycle event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyEventData {
    pub api_key_id: String,
    pub api_key_name: Option<String>,
    pub user_id: Option<String>,
    pub permissions: Vec<String>,
    pub expires_at: Option<u64>,
    pub created_by: Option<String>,
}

/// User lifecycle event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserEventData {
    pub user_id: String,
    pub email: Option<String>,
    pub name: Option<String>,
    pub role: Option<String>,
    pub created_by: Option<String>,
    pub changes: Option<HashMap<String, Value>>, // For update events
}

/// Streaming event data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamingEventData {
    pub request_id: String,
    pub model: String,
    pub provider: String,
    pub connection_id: String,
    pub chunk_count: Option<u32>,
    pub total_tokens: Option<u32>,
    pub duration_ms: Option<u64>,
}

/// Helper functions for creating webhook events
impl WebhookManager {
    /// Send a request completed event
    pub async fn send_request_completed(
        &self,
        request_id: String,
        model: String,
        provider: String,
        duration_ms: u64,
        input_tokens: u32,
        output_tokens: u32,
        cost: f64,
        cached: bool,
        metadata: WebhookMetadata,
    ) {
        let data = RequestCompletedData {
            request_id: request_id.clone(),
            model,
            provider,
            duration_ms,
            input_tokens,
            output_tokens,
            total_tokens: input_tokens + output_tokens,
            cost,
            cached,
            status_code: 200,
        };

        self.send_webhook(
            WebhookEvent::RequestCompleted,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send a request failed event
    pub async fn send_request_failed(
        &self,
        request_id: String,
        model: String,
        provider: String,
        error_type: String,
        error_message: String,
        duration_ms: u64,
        status_code: Option<u16>,
        retry_count: u32,
        metadata: WebhookMetadata,
    ) {
        let data = RequestFailedData {
            request_id: request_id.clone(),
            model,
            provider,
            error_type,
            error_message,
            duration_ms,
            status_code,
            retry_count,
        };

        self.send_webhook(
            WebhookEvent::RequestFailed,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send a request started event
    pub async fn send_request_started(
        &self,
        request_id: String,
        model: String,
        provider: String,
        endpoint: String,
        stream: bool,
        metadata: WebhookMetadata,
    ) {
        let data = RequestStartedData {
            request_id: request_id.clone(),
            model,
            provider,
            timestamp: chrono::Utc::now().timestamp() as u64,
            user_id: metadata.user_id.clone(),
            api_key_id: metadata.api_key_id.clone(),
            endpoint,
            stream,
        };

        self.send_webhook(
            WebhookEvent::RequestStarted,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send a rate limit exceeded event
    pub async fn send_rate_limit_exceeded(
        &self,
        request_id: String,
        model: String,
        provider: String,
        limit_type: String,
        current_usage: u64,
        limit: u64,
        reset_time: Option<u64>,
        metadata: WebhookMetadata,
    ) {
        let data = RateLimitExceededData {
            request_id: request_id.clone(),
            model,
            provider,
            limit_type,
            current_usage,
            limit,
            reset_time,
            retry_after: reset_time
                .map(|t| t.saturating_sub(chrono::Utc::now().timestamp() as u64)),
        };

        self.send_webhook(
            WebhookEvent::RateLimitExceeded,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send a budget exceeded event
    pub async fn send_budget_exceeded(
        &self,
        budget_type: String,
        current_spend: f64,
        budget_limit: f64,
        period: String,
        period_start: u64,
        period_end: u64,
        metadata: WebhookMetadata,
    ) {
        let data = BudgetExceededData {
            user_id: metadata.user_id.clone(),
            api_key_id: metadata.api_key_id.clone(),
            budget_type,
            current_spend,
            budget_limit,
            period,
            period_start,
            period_end,
        };

        self.send_webhook(
            WebhookEvent::BudgetExceeded,
            serde_json::to_value(data).unwrap(),
            metadata,
        )
        .await;
    }

    /// Send a model failover event
    pub async fn send_model_failover(
        &self,
        request_id: String,
        original_model: String,
        original_provider: String,
        fallback_model: String,
        fallback_provider: String,
        failure_reason: String,
        attempt_count: u32,
        metadata: WebhookMetadata,
    ) {
        let data = ModelFailoverData {
            request_id: request_id.clone(),
            original_model,
            original_provider,
            fallback_model,
            fallback_provider,
            failure_reason,
            attempt_count,
        };

        self.send_webhook(
            WebhookEvent::ModelFailover,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send a cache hit event
    pub async fn send_cache_hit(
        &self,
        request_id: String,
        model: String,
        cache_key: String,
        cache_type: String,
        ttl_seconds: Option<u64>,
        size_bytes: Option<u64>,
        metadata: WebhookMetadata,
    ) {
        let data = CacheEventData {
            request_id: request_id.clone(),
            model,
            cache_key,
            cache_type,
            ttl_seconds,
            size_bytes,
        };

        self.send_webhook(
            WebhookEvent::CacheHit,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send a cache miss event
    pub async fn send_cache_miss(
        &self,
        request_id: String,
        model: String,
        cache_key: String,
        cache_type: String,
        metadata: WebhookMetadata,
    ) {
        let data = CacheEventData {
            request_id: request_id.clone(),
            model,
            cache_key,
            cache_type,
            ttl_seconds: None,
            size_bytes: None,
        };

        self.send_webhook(
            WebhookEvent::CacheMiss,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send a provider error event
    pub async fn send_provider_error(
        &self,
        request_id: String,
        model: String,
        provider: String,
        error_code: String,
        error_message: String,
        http_status: Option<u16>,
        response_headers: Option<HashMap<String, String>>,
        retry_able: bool,
        metadata: WebhookMetadata,
    ) {
        let data = ProviderErrorData {
            request_id: request_id.clone(),
            model,
            provider,
            error_code,
            error_message,
            http_status,
            response_headers,
            retry_able,
        };

        self.send_webhook(
            WebhookEvent::ProviderError,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send an authentication failed event
    pub async fn send_authentication_failed(
        &self,
        request_id: String,
        api_key_prefix: Option<String>,
        ip_address: Option<String>,
        user_agent: Option<String>,
        endpoint: String,
        failure_reason: String,
        metadata: WebhookMetadata,
    ) {
        let data = AuthenticationFailedData {
            request_id: request_id.clone(),
            api_key_prefix,
            ip_address,
            user_agent,
            endpoint,
            failure_reason,
        };

        self.send_webhook(
            WebhookEvent::AuthenticationFailed,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send an API key created event
    pub async fn send_api_key_created(
        &self,
        api_key_id: String,
        api_key_name: Option<String>,
        user_id: Option<String>,
        permissions: Vec<String>,
        expires_at: Option<u64>,
        created_by: Option<String>,
        metadata: WebhookMetadata,
    ) {
        let data = ApiKeyEventData {
            api_key_id: api_key_id.clone(),
            api_key_name,
            user_id: user_id.clone(),
            permissions,
            expires_at,
            created_by,
        };

        self.send_webhook(
            WebhookEvent::ApiKeyCreated,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                api_key_id: Some(api_key_id),
                user_id,
                ..metadata
            },
        )
        .await;
    }

    /// Send streaming started event
    pub async fn send_streaming_started(
        &self,
        request_id: String,
        model: String,
        provider: String,
        connection_id: String,
        metadata: WebhookMetadata,
    ) {
        let data = StreamingEventData {
            request_id: request_id.clone(),
            model,
            provider,
            connection_id,
            chunk_count: None,
            total_tokens: None,
            duration_ms: None,
        };

        self.send_webhook(
            WebhookEvent::StreamingStarted,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }

    /// Send streaming completed event
    pub async fn send_streaming_completed(
        &self,
        request_id: String,
        model: String,
        provider: String,
        connection_id: String,
        chunk_count: u32,
        total_tokens: u32,
        duration_ms: u64,
        metadata: WebhookMetadata,
    ) {
        let data = StreamingEventData {
            request_id: request_id.clone(),
            model,
            provider,
            connection_id,
            chunk_count: Some(chunk_count),
            total_tokens: Some(total_tokens),
            duration_ms: Some(duration_ms),
        };

        self.send_webhook(
            WebhookEvent::StreamingCompleted,
            serde_json::to_value(data).unwrap(),
            WebhookMetadata {
                request_id: Some(request_id),
                ..metadata
            },
        )
        .await;
    }
}
