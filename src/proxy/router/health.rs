//! Health checking for provider deployments
//!
//! Tracks the health status of each deployment based on:
//! - Success/failure rate
//! - Response latency
//! - Recent errors
//! - Circuit breaker state

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

/// Health status for a provider deployment
#[derive(Debug, Clone)]
pub struct ProviderHealth {
    /// Deployment identifier
    pub deployment_id: String,

    /// Is the deployment healthy?
    pub is_healthy: bool,

    /// Total requests sent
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
    pub circuit_state: CircuitState,

    /// Last updated timestamp
    pub last_updated: Instant,

    /// Last error message (if any)
    pub last_error: Option<String>,
}

impl ProviderHealth {
    fn new(deployment_id: String) -> Self {
        Self {
            deployment_id,
            is_healthy: true,
            total_requests: 0,
            successful_requests: 0,
            failed_requests: 0,
            success_rate: 1.0,
            avg_latency_ms: 0.0,
            circuit_state: CircuitState::Closed,
            last_updated: Instant::now(),
            last_error: None,
        }
    }

    /// Record a successful request
    fn record_success(&mut self, latency: Duration) {
        self.total_requests += 1;
        self.successful_requests += 1;
        self.last_updated = Instant::now();

        // Update average latency (exponential moving average)
        let latency_ms = latency.as_millis() as f64;
        if self.total_requests == 1 {
            self.avg_latency_ms = latency_ms;
        } else {
            self.avg_latency_ms = 0.9 * self.avg_latency_ms + 0.1 * latency_ms;
        }

        // Update success rate
        self.success_rate = self.successful_requests as f64 / self.total_requests as f64;

        // Update health status
        self.update_health();
    }

    /// Record a failed request
    fn record_failure(&mut self, _latency: Duration) {
        self.total_requests += 1;
        self.failed_requests += 1;
        self.last_updated = Instant::now();

        // Update success rate
        self.success_rate = self.successful_requests as f64 / self.total_requests as f64;

        // Update health status
        self.update_health();
    }

    /// Update health status based on metrics
    fn update_health(&mut self) {
        // Circuit breaker logic
        match self.circuit_state {
            CircuitState::Closed => {
                // Open circuit if success rate drops below threshold
                if self.total_requests >= 10 && self.success_rate < 0.5 {
                    self.circuit_state = CircuitState::Open(Instant::now());
                    self.is_healthy = false;
                    tracing::warn!(
                        "Circuit opened for deployment '{}' (success rate: {:.2}%)",
                        self.deployment_id,
                        self.success_rate * 100.0
                    );
                } else {
                    self.is_healthy = true;
                }
            }
            CircuitState::Open(opened_at) => {
                // Try half-open after 30 seconds
                if opened_at.elapsed() > Duration::from_secs(30) {
                    self.circuit_state = CircuitState::HalfOpen;
                    self.is_healthy = false;
                    tracing::info!("Circuit half-open for deployment '{}'", self.deployment_id);
                } else {
                    self.is_healthy = false;
                }
            }
            CircuitState::HalfOpen => {
                // Close circuit if we get successful requests
                if self.successful_requests > 0 && self.success_rate > 0.7 {
                    self.circuit_state = CircuitState::Closed;
                    self.is_healthy = true;
                    tracing::info!("Circuit closed for deployment '{}'", self.deployment_id);
                } else if self.total_requests >= 5 && self.success_rate < 0.5 {
                    // Re-open if still failing
                    self.circuit_state = CircuitState::Open(Instant::now());
                    self.is_healthy = false;
                    tracing::warn!("Circuit re-opened for deployment '{}'", self.deployment_id);
                } else {
                    self.is_healthy = false;
                }
            }
        }
    }

    /// Reset health statistics
    fn reset(&mut self) {
        self.total_requests = 0;
        self.successful_requests = 0;
        self.failed_requests = 0;
        self.success_rate = 1.0;
        self.avg_latency_ms = 0.0;
        self.circuit_state = CircuitState::Closed;
        self.is_healthy = true;
        self.last_error = None;
    }
}

/// Circuit breaker state
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitState {
    /// Circuit is closed, requests flow normally
    Closed,

    /// Circuit is open, requests are blocked (with timestamp when opened)
    Open(Instant),

    /// Circuit is half-open, testing with limited requests
    HalfOpen,
}

/// Health checker configuration
#[derive(Debug, Clone)]
pub struct HealthCheckerConfig {
    /// Cooldown time in seconds after failures
    pub cooldown_time: u64,
    /// Number of allowed failures before cooldown
    pub allowed_fails: u32,
    /// Success rate threshold for circuit breaker
    pub success_rate_threshold: f64,
    /// Minimum requests before evaluating health
    pub min_requests_for_evaluation: u64,
}

impl Default for HealthCheckerConfig {
    fn default() -> Self {
        Self {
            cooldown_time: 30,
            allowed_fails: 3,
            success_rate_threshold: 0.5,
            min_requests_for_evaluation: 10,
        }
    }
}

/// Health checker for tracking deployment health
pub struct HealthChecker {
    /// Health status for each deployment
    deployments: Arc<RwLock<HashMap<String, ProviderHealth>>>,
    /// Configuration
    config: HealthCheckerConfig,
}

impl HealthChecker {
    /// Create a new health checker with default settings
    pub fn new() -> Self {
        Self {
            deployments: Arc::new(RwLock::new(HashMap::new())),
            config: HealthCheckerConfig::default(),
        }
    }

    /// Create a health checker with custom configuration
    pub fn with_config(cooldown_time: u64, allowed_fails: u32) -> Self {
        Self {
            deployments: Arc::new(RwLock::new(HashMap::new())),
            config: HealthCheckerConfig {
                cooldown_time,
                allowed_fails,
                ..Default::default()
            },
        }
    }

    /// Get the cooldown duration
    pub fn cooldown_duration(&self) -> Duration {
        Duration::from_secs(self.config.cooldown_time)
    }

    /// Record a successful request
    pub async fn record_success(&self, deployment_id: &str, latency: Duration) {
        let mut deployments = self.deployments.write().await;
        let health = deployments
            .entry(deployment_id.to_string())
            .or_insert_with(|| ProviderHealth::new(deployment_id.to_string()));

        health.record_success(latency);
    }

    /// Record a failed request
    pub async fn record_failure(&self, deployment_id: &str, latency: Duration) {
        let mut deployments = self.deployments.write().await;
        let health = deployments
            .entry(deployment_id.to_string())
            .or_insert_with(|| ProviderHealth::new(deployment_id.to_string()));

        health.record_failure(latency);
    }

    /// Check if a deployment is healthy
    pub async fn is_healthy(&self, deployment_id: &str) -> bool {
        let mut deployments = self.deployments.write().await;

        if let Some(health) = deployments.get_mut(deployment_id) {
            // Check if we should transition from Open to HalfOpen based on cooldown
            if let CircuitState::Open(opened_at) = health.circuit_state {
                if opened_at.elapsed() > self.cooldown_duration() {
                    health.circuit_state = CircuitState::HalfOpen;
                    tracing::info!(
                        "Circuit half-open for deployment '{}' after cooldown",
                        deployment_id
                    );
                }
            }
            health.is_healthy
        } else {
            true // Unknown deployments are considered healthy
        }
    }

    /// Manually put a deployment into cooldown
    pub async fn put_in_cooldown(&self, deployment_id: &str) {
        let mut deployments = self.deployments.write().await;
        let health = deployments
            .entry(deployment_id.to_string())
            .or_insert_with(|| ProviderHealth::new(deployment_id.to_string()));

        health.circuit_state = CircuitState::Open(Instant::now());
        health.is_healthy = false;

        tracing::warn!(
            "Deployment '{}' manually put into cooldown for {} seconds",
            deployment_id,
            self.config.cooldown_time
        );
    }

    /// Get health status for a deployment
    pub async fn get_health(&self, deployment_id: &str) -> Option<ProviderHealth> {
        let deployments = self.deployments.read().await;
        deployments.get(deployment_id).cloned()
    }

    /// Get health status for all deployments
    pub async fn get_all_stats(&self) -> HashMap<String, ProviderHealth> {
        let deployments = self.deployments.read().await;
        deployments.clone()
    }

    /// Reset health statistics for a deployment
    pub async fn reset_deployment(&self, deployment_id: &str) {
        let mut deployments = self.deployments.write().await;
        if let Some(health) = deployments.get_mut(deployment_id) {
            health.reset();
        }
    }

    /// Reset all health statistics
    pub async fn reset_all(&self) {
        let mut deployments = self.deployments.write().await;
        for health in deployments.values_mut() {
            health.reset();
        }
    }

    /// Start background health monitoring for deployments
    ///
    /// This spawns a background task that periodically checks the health of all
    /// registered deployments by making lightweight health check requests.
    ///
    /// Returns a JoinHandle that can be used to abort the task if needed.
    pub fn start_background_checks(
        self: Arc<Self>,
        models: Vec<crate::proxy::config::ModelConfig>,
        interval_secs: u64,
    ) -> tokio::task::JoinHandle<()> {
        use crate::providers::http_client::create_health_check_client;

        let client = create_health_check_client();

        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(interval_secs));

            tracing::info!(
                "Starting background health checks with {} second interval for {} models",
                interval_secs,
                models.len()
            );

            loop {
                interval.tick().await;

                for model in &models {
                    let deployment_id = &super::ModelRouter::deployment_id_of(model);

                    // Get the API base for health check
                    let api_base = match &model.litellm_params.api_base {
                        Some(base) => base.clone(),
                        None => continue, // Skip if no API base configured
                    };

                    // Perform a lightweight health check (HEAD request or simple GET)
                    let health_url = format!("{}/health", api_base.trim_end_matches('/'));
                    let start = Instant::now();

                    match client.get(&health_url).send().await {
                        Ok(response) => {
                            let latency = start.elapsed();
                            if response.status().is_success() || response.status().as_u16() == 404 {
                                // 404 is acceptable - endpoint might not exist but server is up
                                self.record_success(deployment_id, latency).await;
                                tracing::debug!(
                                    "Background health check passed for '{}' ({}ms)",
                                    deployment_id,
                                    latency.as_millis()
                                );
                            } else {
                                self.record_failure(deployment_id, latency).await;
                                tracing::warn!(
                                    "Background health check failed for '{}': HTTP {}",
                                    deployment_id,
                                    response.status()
                                );
                            }
                        }
                        Err(err) => {
                            let latency = start.elapsed();
                            self.record_failure(deployment_id, latency).await;
                            tracing::warn!(
                                "Background health check error for '{}': {}",
                                deployment_id,
                                err
                            );
                        }
                    }
                }
            }
        })
    }
}

impl Default for HealthChecker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_health_tracking() {
        let checker = HealthChecker::new();

        // Initial state should be healthy
        assert!(checker.is_healthy("test-deployment").await);

        // Record successes
        for _ in 0..10 {
            checker
                .record_success("test-deployment", Duration::from_millis(100))
                .await;
        }

        let health = checker.get_health("test-deployment").await.unwrap();
        assert_eq!(health.total_requests, 10);
        assert_eq!(health.successful_requests, 10);
        assert_eq!(health.success_rate, 1.0);
        assert!(health.is_healthy);
    }

    #[tokio::test]
    async fn test_circuit_breaker() {
        let checker = HealthChecker::new();

        // Record enough failures to open circuit
        for _ in 0..10 {
            checker
                .record_failure("test-deployment", Duration::from_millis(100))
                .await;
        }

        let health = checker.get_health("test-deployment").await.unwrap();
        assert_eq!(health.success_rate, 0.0);
        assert!(!health.is_healthy);
        assert!(matches!(health.circuit_state, CircuitState::Open(_)));
    }

    #[tokio::test]
    async fn test_reset() {
        let checker = HealthChecker::new();

        // Record some requests
        for _ in 0..5 {
            checker
                .record_success("test-deployment", Duration::from_millis(100))
                .await;
        }
        for _ in 0..5 {
            checker
                .record_failure("test-deployment", Duration::from_millis(100))
                .await;
        }

        // Reset
        checker.reset_deployment("test-deployment").await;

        let health = checker.get_health("test-deployment").await.unwrap();
        assert_eq!(health.total_requests, 0);
        assert_eq!(health.successful_requests, 0);
        assert_eq!(health.failed_requests, 0);
        assert_eq!(health.success_rate, 1.0);
        assert!(health.is_healthy);
    }
}
