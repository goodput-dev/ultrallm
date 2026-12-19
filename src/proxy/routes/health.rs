//! Health check endpoints

use axum::{extract::State, response::Json};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;
use utoipa::ToSchema;

use crate::proxy::router::health::CircuitState;
use crate::proxy::server::AppState;

/// When the server started. Set by [`mark_started`] from `ProxyServer::new`; if it was
/// never called (embedders that build a router by hand), the first health check sets it.
static STARTED_AT: OnceLock<Instant> = OnceLock::new();

/// Record the server start time used for `uptime_seconds`. Later calls are no-ops.
pub fn mark_started() {
    STARTED_AT.get_or_init(Instant::now);
}

/// Seconds since the server started.
pub fn uptime_seconds() -> u64 {
    STARTED_AT.get_or_init(Instant::now).elapsed().as_secs()
}

/// `90061` -> `"1d 1h 1m 1s"`; the leading zero units are dropped.
fn format_uptime(total: u64) -> String {
    let (d, h, m, s) = (
        total / 86_400,
        (total % 86_400) / 3_600,
        (total % 3_600) / 60,
        total % 60,
    );
    if d > 0 {
        format!("{d}d {h}h {m}m {s}s")
    } else if h > 0 {
        format!("{h}h {m}m {s}s")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

/// Health check response
#[derive(Serialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub version: String,
    /// Human-readable uptime, for example `"2h 5m 13s"`.
    pub uptime: String,
    /// Seconds since the server started.
    pub uptime_seconds: u64,
}

/// Readiness check response
#[derive(Serialize, ToSchema)]
pub struct ReadinessResponse {
    pub ready: bool,
    pub checks: HashMap<String, bool>,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Health check endpoint
#[utoipa::path(
    get,
    path = "/health",
    responses(
        (status = 200, description = "Health check successful", body = HealthResponse)
    ),
    tag = "health"
)]
pub async fn health_check(State(_state): State<AppState>) -> Json<HealthResponse> {
    let uptime_seconds = uptime_seconds();
    Json(HealthResponse {
        status: "healthy".to_string(),
        timestamp: chrono::Utc::now(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime: format_uptime(uptime_seconds),
        uptime_seconds,
    })
}

/// Readiness check endpoint
#[utoipa::path(
    get,
    path = "/ready",
    responses(
        (status = 200, description = "Readiness check", body = ReadinessResponse)
    ),
    tag = "health"
)]
pub async fn readiness_check(State(state): State<AppState>) -> Json<ReadinessResponse> {
    let mut checks = HashMap::new();

    // Check database connection
    let db_healthy = (state.database.users().count().await).is_ok();
    checks.insert("database".to_string(), db_healthy);

    // Check if any models are configured
    let models_configured = !state.config.model_list.is_empty();
    checks.insert("models_configured".to_string(), models_configured);

    let ready = checks.values().all(|&v| v);

    Json(ReadinessResponse {
        ready,
        checks,
        timestamp: chrono::Utc::now(),
    })
}

/// Liveliness check response (LiteLLM compatible)
#[derive(Serialize, ToSchema)]
pub struct LivelinessResponse {
    pub status: String,
}

/// Liveliness check endpoint (LiteLLM compatible: /health/liveliness)
///
/// Returns a simple "I'm alive" response. Used by orchestrators to
/// determine if the process is responsive.
#[utoipa::path(
    get,
    path = "/health/liveliness",
    responses(
        (status = 200, description = "Process is alive", body = LivelinessResponse)
    ),
    tag = "health"
)]
pub async fn liveliness_check() -> Json<LivelinessResponse> {
    Json(LivelinessResponse {
        status: "alive".to_string(),
    })
}

/// Services check response (LiteLLM compatible)
#[derive(Serialize, ToSchema)]
pub struct ServicesResponse {
    pub database: ServiceStatus,
    pub cache: ServiceStatus,
    pub providers: HashMap<String, ServiceStatus>,
}

/// Individual service status
#[derive(Serialize, ToSchema)]
pub struct ServiceStatus {
    pub healthy: bool,
    pub latency_ms: Option<f64>,
    pub error: Option<String>,
}

/// Services health check endpoint (LiteLLM compatible: /health/services)
///
/// Returns detailed health status of all connected services.
#[utoipa::path(
    get,
    path = "/health/services",
    responses(
        (status = 200, description = "Service health status", body = ServicesResponse)
    ),
    tag = "health"
)]
pub async fn services_check(State(state): State<AppState>) -> Json<ServicesResponse> {
    let mut providers = HashMap::new();

    // Check database
    let db_start = std::time::Instant::now();
    let db_result = state.database.users().count().await;
    let db_latency = db_start.elapsed().as_secs_f64() * 1000.0;

    let database = match db_result {
        Ok(_) => ServiceStatus {
            healthy: true,
            latency_ms: Some(db_latency),
            error: None,
        },
        Err(e) => ServiceStatus {
            healthy: false,
            latency_ms: Some(db_latency),
            error: Some(e.to_string()),
        },
    };

    // Check cache if configured
    let cache = if state.cache_manager.is_some() {
        ServiceStatus {
            healthy: true,
            latency_ms: None,
            error: None,
        }
    } else {
        ServiceStatus {
            healthy: true, // Not configured is not unhealthy
            latency_ms: None,
            error: Some("Cache not configured".to_string()),
        }
    };

    // List configured providers
    for model in &state.config.model_list {
        let provider = model
            .litellm_params
            .model
            .split('/')
            .next()
            .unwrap_or("unknown");
        providers
            .entry(provider.to_string())
            .or_insert(ServiceStatus {
                healthy: true,
                latency_ms: None,
                error: None,
            });
    }

    Json(ServicesResponse {
        database,
        cache,
        providers,
    })
}

/// Deployment health status (from background health checks)
#[derive(Serialize, ToSchema)]
pub struct DeploymentHealth {
    /// Deployment identifier (model name)
    pub deployment_id: String,
    /// Whether the deployment is currently healthy
    pub is_healthy: bool,
    /// Total requests tracked
    pub total_requests: u64,
    /// Successful requests
    pub successful_requests: u64,
    /// Failed requests
    pub failed_requests: u64,
    /// Success rate (0.0 to 1.0)
    pub success_rate: f64,
    /// Average latency in milliseconds
    pub avg_latency_ms: f64,
    /// Circuit breaker state
    pub circuit_state: String,
    /// Whether the router is skipping this deployment because it is cooling down
    pub in_cooldown: bool,
    /// Seconds left in the cooldown, when cooling down
    pub cooldown_remaining_secs: Option<u64>,
    /// Last error message if any
    pub last_error: Option<String>,
}

/// Deployments health response
#[derive(Serialize, ToSchema)]
pub struct DeploymentsHealthResponse {
    /// Whether background health checks are enabled
    pub background_checks_enabled: bool,
    /// Health check interval in seconds
    pub health_check_interval: Option<u64>,
    /// Number of deployments being monitored
    pub deployment_count: usize,
    /// Health status for each deployment
    pub deployments: Vec<DeploymentHealth>,
    /// Timestamp of the response
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Model deployments health check endpoint
///
/// Returns health status of all model deployments from background health monitoring.
/// This endpoint provides circuit breaker state and latency metrics for each deployment.
#[utoipa::path(
    get,
    path = "/health/deployments",
    responses(
        (status = 200, description = "Deployment health status", body = DeploymentsHealthResponse)
    ),
    tag = "health"
)]
pub async fn deployments_health(State(state): State<AppState>) -> Json<DeploymentsHealthResponse> {
    // Check if background health checks are enabled
    let background_checks_enabled = state
        .config
        .general_settings
        .as_ref()
        .and_then(|s| s.background_health_checks)
        .unwrap_or(false);

    let health_check_interval = state
        .config
        .general_settings
        .as_ref()
        .and_then(|s| s.health_check_interval);

    // Get health status from the router's health checker
    let health_checker = state.router.health_checker();
    let all_stats = health_checker.get_all_stats().await;

    let deployments: Vec<DeploymentHealth> = all_stats
        .into_iter()
        .map(|(id, health)| {
            let cooldown = state.router.cooldown_remaining(&id);
            deployment_health(id, health, cooldown)
        })
        .collect();

    Json(DeploymentsHealthResponse {
        background_checks_enabled,
        health_check_interval,
        deployment_count: deployments.len(),
        deployments,
        timestamp: chrono::Utc::now(),
    })
}

/// One deployment's entry in `/health/deployments`. A deployment the router has put in
/// cooldown is reported unhealthy: requests are not being routed to it.
fn deployment_health(
    id: String,
    health: crate::proxy::router::health::ProviderHealth,
    cooldown: Option<std::time::Duration>,
) -> DeploymentHealth {
    let circuit_state = match health.circuit_state {
        CircuitState::Closed => "closed".to_string(),
        CircuitState::Open(_) => "open".to_string(),
        CircuitState::HalfOpen => "half_open".to_string(),
    };
    DeploymentHealth {
        deployment_id: id,
        is_healthy: health.is_healthy && cooldown.is_none(),
        total_requests: health.total_requests,
        successful_requests: health.successful_requests,
        failed_requests: health.failed_requests,
        success_rate: health.success_rate,
        avg_latency_ms: health.avg_latency_ms,
        circuit_state,
        in_cooldown: cooldown.is_some(),
        // Round up so a cooldown with time left never reads as 0.
        cooldown_remaining_secs: cooldown.map(|d| d.as_millis().div_ceil(1000) as u64),
        last_error: health.last_error,
    }
}

#[cfg(test)]
mod uptime_tests {
    use super::*;

    #[test]
    fn formats_uptime() {
        assert_eq!(format_uptime(0), "0s");
        assert_eq!(format_uptime(59), "59s");
        assert_eq!(format_uptime(61), "1m 1s");
        assert_eq!(format_uptime(3_600), "1h 0m 0s");
        assert_eq!(format_uptime(90_061), "1d 1h 1m 1s");
    }

    #[test]
    fn uptime_is_monotonic() {
        mark_started();
        let a = uptime_seconds();
        let b = uptime_seconds();
        assert!(b >= a);
    }
}

#[cfg(test)]
mod deployment_health_tests {
    use super::*;
    use crate::proxy::router::health::ProviderHealth;
    use std::time::Duration;

    fn healthy(id: &str) -> ProviderHealth {
        ProviderHealth {
            deployment_id: id.to_string(),
            is_healthy: true,
            total_requests: 3,
            successful_requests: 2,
            failed_requests: 1,
            success_rate: 2.0 / 3.0,
            avg_latency_ms: 12.0,
            circuit_state: CircuitState::Closed,
            last_updated: Instant::now(),
            last_error: Some("429".to_string()),
        }
    }

    #[test]
    fn cooldown_marks_a_closed_deployment_unhealthy() {
        let d = deployment_health("d".into(), healthy("d"), Some(Duration::from_millis(4_200)));
        assert!(!d.is_healthy);
        assert!(d.in_cooldown);
        assert_eq!(d.cooldown_remaining_secs, Some(5));
        assert_eq!(d.circuit_state, "closed");
    }

    #[test]
    fn no_cooldown_keeps_the_health_checker_view() {
        let d = deployment_health("d".into(), healthy("d"), None);
        assert!(d.is_healthy);
        assert!(!d.in_cooldown);
        assert_eq!(d.cooldown_remaining_secs, None);

        let mut open = healthy("d");
        open.is_healthy = false;
        open.circuit_state = CircuitState::Open(Instant::now());
        let d = deployment_health("d".into(), open, None);
        assert!(!d.is_healthy);
        assert_eq!(d.circuit_state, "open");
    }
}
