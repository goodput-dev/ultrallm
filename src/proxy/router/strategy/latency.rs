//! Latency-based routing strategy and latency tracking

use anyhow::Result;
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use super::{RouteDecision, RoutingStrategy};
use crate::proxy::config::ModelConfig;

/// Latency statistics for a deployment
#[derive(Debug, Clone)]
pub struct LatencyStats {
    /// Exponential moving average of latency in milliseconds
    pub avg_latency_ms: f64,
    /// Minimum latency observed
    pub min_latency_ms: f64,
    /// Maximum latency observed
    pub max_latency_ms: f64,
    /// P95 estimate using exponential histogram
    pub p95_latency_ms: f64,
    /// Number of samples
    pub sample_count: u64,
    /// Success rate (0.0 to 1.0)
    pub success_rate: f64,
    /// Last update time
    pub last_updated: Instant,
}

impl Default for LatencyStats {
    fn default() -> Self {
        Self {
            avg_latency_ms: 0.0,
            min_latency_ms: f64::MAX,
            max_latency_ms: 0.0,
            p95_latency_ms: 0.0,
            sample_count: 0,
            success_rate: 1.0,
            last_updated: Instant::now(),
        }
    }
}

impl LatencyStats {
    /// Record a new latency observation
    pub fn record(&mut self, latency_ms: f64, success: bool) {
        self.sample_count += 1;
        self.last_updated = Instant::now();

        // Update min/max
        if latency_ms < self.min_latency_ms {
            self.min_latency_ms = latency_ms;
        }
        if latency_ms > self.max_latency_ms {
            self.max_latency_ms = latency_ms;
        }

        // Exponential moving average with alpha = 0.1 for smoothing
        let alpha = 0.1;
        if self.sample_count == 1 {
            self.avg_latency_ms = latency_ms;
            self.p95_latency_ms = latency_ms;
        } else {
            self.avg_latency_ms = (1.0 - alpha) * self.avg_latency_ms + alpha * latency_ms;
            // Approximate P95 by tracking high values more aggressively
            if latency_ms > self.p95_latency_ms {
                self.p95_latency_ms =
                    (1.0 - alpha * 2.0) * self.p95_latency_ms + alpha * 2.0 * latency_ms;
            } else {
                self.p95_latency_ms =
                    (1.0 - alpha * 0.5) * self.p95_latency_ms + alpha * 0.5 * latency_ms;
            }
        }

        // Update success rate
        let success_value = if success { 1.0 } else { 0.0 };
        self.success_rate = (1.0 - alpha) * self.success_rate + alpha * success_value;
    }

    /// Check if stats are stale (older than 5 minutes)
    pub fn is_stale(&self) -> bool {
        self.last_updated.elapsed() > Duration::from_secs(300)
    }

    /// Get a score combining latency and success rate (lower is better)
    pub fn score(&self) -> f64 {
        // Penalize high latency and low success rate
        // Score = latency * (2 - success_rate) to penalize failures
        if self.sample_count == 0 {
            return f64::MAX; // Unknown deployments get worst score
        }
        self.avg_latency_ms * (2.0 - self.success_rate)
    }
}

/// Latency tracker for monitoring deployment performance
pub struct LatencyTracker {
    stats: Arc<RwLock<HashMap<String, LatencyStats>>>,
}

impl LatencyTracker {
    /// Create a new latency tracker
    pub fn new() -> Self {
        Self {
            stats: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Record a latency observation for a deployment
    pub async fn record(&self, deployment_id: &str, latency_ms: f64, success: bool) {
        let mut stats = self.stats.write().await;
        let entry = stats
            .entry(deployment_id.to_string())
            .or_insert_with(LatencyStats::default);
        entry.record(latency_ms, success);
    }

    /// Get latency stats for a deployment
    pub async fn get_stats(&self, deployment_id: &str) -> Option<LatencyStats> {
        let stats = self.stats.read().await;
        stats.get(deployment_id).cloned()
    }

    /// Get all stats
    pub async fn get_all_stats(&self) -> HashMap<String, LatencyStats> {
        let stats = self.stats.read().await;
        stats.clone()
    }

    /// Clear stale entries
    pub async fn cleanup_stale(&self) {
        let mut stats = self.stats.write().await;
        stats.retain(|_, v| !v.is_stale());
    }
}

impl Default for LatencyTracker {
    fn default() -> Self {
        Self::new()
    }
}

/// Lowest latency strategy - select deployment with lowest average latency
pub struct LowestLatencyStrategy {
    tracker: Arc<LatencyTracker>,
}

impl LowestLatencyStrategy {
    pub fn new(tracker: Arc<LatencyTracker>) -> Self {
        Self { tracker }
    }

    /// Create with a new tracker
    pub fn with_new_tracker() -> Self {
        Self {
            tracker: Arc::new(LatencyTracker::new()),
        }
    }

    /// Get the latency tracker for external use
    pub fn tracker(&self) -> Arc<LatencyTracker> {
        self.tracker.clone()
    }
}

#[async_trait]
impl RoutingStrategy for LowestLatencyStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        _model_name: &str,
        _input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        if deployments.is_empty() {
            anyhow::bail!("No deployments available");
        }

        let stats = self.tracker.get_all_stats().await;
        let mut best_index = 0;
        let mut best_latency = f64::MAX;

        for (i, deployment) in deployments.iter().enumerate() {
            let deployment_id = format!(
                "{}:{}",
                deployment.model_name, deployment.litellm_params.model
            );

            let latency = stats
                .get(&deployment_id)
                .map(|s| s.avg_latency_ms)
                .unwrap_or(0.0); // Unknown deployments get priority to collect data

            if latency < best_latency {
                best_latency = latency;
                best_index = i;
            }
        }

        Ok(RouteDecision {
            deployment: deployments[best_index],
            index: best_index,
            estimated_cost: None,
            reason: format!("lowest_latency_{:.2}ms", best_latency),
        })
    }

    fn name(&self) -> &str {
        "lowest_latency"
    }
}
