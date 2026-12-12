//! Rate limiting functionality for UltraLLM
//!
//! Uses DashMap for concurrent access without lock contention.

use dashmap::DashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Rate limiter for controlling request rates
///
/// Uses DashMap for concurrent access to per-model rate limiters,
/// avoiding the lock contention of a global mutex.
#[derive(Clone)]
pub struct RateLimiter {
    /// Map of model names to their rate limiters (concurrent access)
    model_limiters: Arc<DashMap<String, ModelRateLimiter>>,
    /// Current number of tracked models (for eviction)
    model_count: Arc<AtomicUsize>,
    /// Maximum number of models to track
    max_models: usize,
    /// Eviction lock (only needed during eviction)
    eviction_lock: Arc<Mutex<()>>,
}

impl RateLimiter {
    /// Create a new rate limiter
    pub fn new() -> Self {
        Self {
            model_limiters: Arc::new(DashMap::new()),
            model_count: Arc::new(AtomicUsize::new(0)),
            max_models: 1000, // Default maximum of 1,000 models
            eviction_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Create a new rate limiter with a custom max models limit
    pub fn with_max_models(max_models: usize) -> Self {
        Self {
            model_limiters: Arc::new(DashMap::new()),
            model_count: Arc::new(AtomicUsize::new(0)),
            max_models,
            eviction_lock: Arc::new(Mutex::new(())),
        }
    }

    /// Check if a request is allowed for a model
    pub async fn is_allowed(&self, model_name: &str, rpm_limit: u32) -> bool {
        // Fast path: check existing limiter without acquiring any locks
        if let Some(mut entry) = self.model_limiters.get_mut(model_name) {
            // Update the RPM limit if it has changed
            if entry.rpm_limit != rpm_limit {
                entry.rpm_limit = rpm_limit;
            }
            return entry.is_allowed();
        }

        // Slow path: need to insert a new limiter
        // Check if we need to evict old entries
        let current_count = self.model_count.load(Ordering::Relaxed);
        if current_count >= self.max_models {
            self.evict_old_entries().await;
        }

        // Insert new limiter using entry API for atomic insert-or-get
        let mut entry = self
            .model_limiters
            .entry(model_name.to_string())
            .or_insert_with(|| {
                self.model_count.fetch_add(1, Ordering::Relaxed);
                ModelRateLimiter::new(rpm_limit)
            });

        // Update RPM limit if needed and check if allowed
        if entry.rpm_limit != rpm_limit {
            entry.rpm_limit = rpm_limit;
        }
        entry.is_allowed()
    }

    /// Evict old entries to make room for new ones
    async fn evict_old_entries(&self) {
        // Only one task should evict at a time
        let _guard = self.eviction_lock.lock().await;

        // Re-check count after acquiring lock (another task might have evicted)
        let current_count = self.model_count.load(Ordering::Relaxed);
        if current_count < self.max_models {
            return;
        }

        // Find and remove entries that haven't been accessed in the last 5 minutes
        let five_minutes_ago = Instant::now() - Duration::from_secs(300);
        let mut to_remove = Vec::new();

        for entry in self.model_limiters.iter() {
            if entry.last_access < five_minutes_ago {
                to_remove.push(entry.key().clone());
            }
        }

        // Remove stale entries
        for key in to_remove {
            if self.model_limiters.remove(&key).is_some() {
                self.model_count.fetch_sub(1, Ordering::Relaxed);
            }
        }

        // If still at capacity, remove oldest entries until we're at 90% capacity
        let target = self.max_models * 9 / 10;
        let mut current = self.model_count.load(Ordering::Relaxed);

        if current > target {
            // Collect entries with their last access time
            let mut entries: Vec<_> = self
                .model_limiters
                .iter()
                .map(|e| (e.key().clone(), e.last_access))
                .collect();

            // Sort by last access (oldest first)
            entries.sort_by_key(|e| e.1);

            // Remove oldest entries until we reach target
            for (key, _) in entries {
                if current <= target {
                    break;
                }
                if self.model_limiters.remove(&key).is_some() {
                    self.model_count.fetch_sub(1, Ordering::Relaxed);
                    current -= 1;
                }
            }
        }
    }

    /// Get the current number of tracked models (for monitoring)
    pub fn tracked_model_count(&self) -> usize {
        self.model_count.load(Ordering::Relaxed)
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

/// Rate limiter for a specific model
struct ModelRateLimiter {
    /// Requests per minute limit
    rpm_limit: u32,
    /// Timestamps of recent requests
    request_timestamps: Vec<Instant>,
    /// Last access time for cleanup purposes
    last_access: Instant,
}

impl ModelRateLimiter {
    /// Create a new model rate limiter
    fn new(rpm_limit: u32) -> Self {
        Self {
            rpm_limit,
            request_timestamps: Vec::with_capacity(rpm_limit as usize),
            last_access: Instant::now(),
        }
    }

    /// Check if a request is allowed
    fn is_allowed(&mut self) -> bool {
        self.last_access = Instant::now();
        let now = Instant::now();
        let one_minute_ago = now - Duration::from_secs(60);

        // Remove timestamps older than one minute
        self.request_timestamps
            .retain(|&timestamp| timestamp > one_minute_ago);

        // Check if we're under the limit
        if self.request_timestamps.len() < self.rpm_limit as usize {
            // Add the current request
            self.request_timestamps.push(now);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_rate_limiter_allows_under_limit() {
        let limiter = RateLimiter::new();

        // Should allow 3 requests with a limit of 5
        for _ in 0..3 {
            assert!(limiter.is_allowed("test-model", 5).await);
        }
    }

    #[tokio::test]
    async fn test_rate_limiter_blocks_over_limit() {
        let limiter = RateLimiter::new();

        // Use up the limit
        for _ in 0..5 {
            assert!(limiter.is_allowed("test-model", 5).await);
        }

        // 6th request should be blocked
        assert!(!limiter.is_allowed("test-model", 5).await);
    }

    #[tokio::test]
    async fn test_rate_limiter_independent_models() {
        let limiter = RateLimiter::new();

        // Fill up model-a
        for _ in 0..5 {
            assert!(limiter.is_allowed("model-a", 5).await);
        }
        assert!(!limiter.is_allowed("model-a", 5).await);

        // model-b should still be allowed
        assert!(limiter.is_allowed("model-b", 5).await);
    }

    #[tokio::test]
    async fn test_rate_limiter_concurrent_access() {
        let limiter = RateLimiter::new();
        let limiter = Arc::new(limiter);

        // Spawn multiple concurrent tasks
        let mut handles = Vec::new();
        for i in 0..10 {
            let limiter = limiter.clone();
            let model = format!("model-{}", i % 3);
            handles.push(tokio::spawn(async move {
                limiter.is_allowed(&model, 100).await
            }));
        }

        // All should complete without deadlock
        for handle in handles {
            let _ = handle.await;
        }
    }
}
