//! Feedback Service
//!
//! High-level service for feedback collection and DICL.

use anyhow::Result;
use chrono::{Duration, Utc};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::{debug, info};
use uuid::Uuid;

use super::{
    CreateFeedback, Episode, Feedback, FeedbackFilter, FeedbackRepository, FeedbackStats,
    FeedbackType, FeedbackValue, Inference, MetricConfig,
};
use crate::proxy::cache::semantic::EmbeddingProvider;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Feedback service for collection and DICL
pub struct FeedbackService {
    /// Feedback repository
    repository: Arc<dyn FeedbackRepository>,
    /// Metric configurations
    metrics: HashMap<String, MetricConfig>,
    /// DICL configuration
    dicl_config: Option<DiclConfig>,
    /// Embedding provider for DICL
    embedding_provider: Option<Arc<dyn EmbeddingProvider>>,
    /// DICL cache
    dicl_cache: Option<Arc<DiclCache>>,
}

/// DICL (Dynamic In-Context Learning) configuration
#[derive(Debug, Clone)]
pub struct DiclConfig {
    /// Number of examples to include
    pub k: usize,
    /// Minimum similarity threshold
    pub similarity_threshold: f64,
    /// Metric to filter examples by
    pub metric_name: String,
    /// Whether to require positive feedback
    pub positive_only: bool,
    /// Maximum age of examples
    pub max_age_days: Option<i64>,
}

impl Default for DiclConfig {
    fn default() -> Self {
        Self {
            k: 5,
            similarity_threshold: 0.7,
            metric_name: "quality".to_string(),
            positive_only: true,
            max_age_days: Some(30),
        }
    }
}

/// DICL cache for storing examples with embeddings
pub struct DiclCache {
    /// Examples by function name
    examples: tokio::sync::RwLock<HashMap<String, Vec<DiclExample>>>,
    /// Maximum examples per function
    max_examples: usize,
}

/// DICL example with embedding
#[derive(Debug, Clone)]
pub struct DiclExample {
    /// Original input
    pub input: String,
    /// Correct/good output
    pub output: String,
    /// Input embedding (f32 to match semantic cache)
    pub embedding: Vec<f32>,
    /// Feedback score
    pub score: f64,
    /// Inference ID
    pub inference_id: Uuid,
}

impl DiclCache {
    pub fn new(max_examples: usize) -> Self {
        Self {
            examples: tokio::sync::RwLock::new(HashMap::new()),
            max_examples,
        }
    }

    /// Add example to cache
    pub async fn add_example(&self, function_name: &str, example: DiclExample) {
        let mut examples = self.examples.write().await;
        let func_examples = examples.entry(function_name.to_string()).or_default();

        func_examples.push(example);

        // Keep only top examples by score
        if func_examples.len() > self.max_examples {
            func_examples.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap());
            func_examples.truncate(self.max_examples);
        }
    }

    /// Find similar examples
    pub async fn find_similar(
        &self,
        function_name: &str,
        query_embedding: &[f32],
        k: usize,
        threshold: f64,
    ) -> Vec<DiclExample> {
        let examples = self.examples.read().await;
        let func_examples = match examples.get(function_name) {
            Some(e) => e,
            None => return vec![],
        };

        let mut scored: Vec<(f64, &DiclExample)> = func_examples
            .iter()
            .map(|e| (cosine_similarity_f32(query_embedding, &e.embedding), e))
            .filter(|(sim, _)| *sim >= threshold)
            .collect();

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());

        scored.into_iter().take(k).map(|(_, e)| e.clone()).collect()
    }

    /// Get example count
    pub async fn count(&self, function_name: &str) -> usize {
        let examples = self.examples.read().await;
        examples.get(function_name).map(|e| e.len()).unwrap_or(0)
    }
}

impl FeedbackService {
    /// Create new feedback service
    pub fn new(repository: Arc<dyn FeedbackRepository>) -> Self {
        Self {
            repository,
            metrics: HashMap::new(),
            dicl_config: None,
            embedding_provider: None,
            dicl_cache: None,
        }
    }

    /// Configure metrics
    pub fn with_metrics(mut self, metrics: Vec<MetricConfig>) -> Self {
        self.metrics = metrics.into_iter().map(|m| (m.name.clone(), m)).collect();
        self
    }

    /// Configure DICL
    pub fn with_dicl(
        mut self,
        config: DiclConfig,
        embedding_provider: Arc<dyn EmbeddingProvider>,
    ) -> Self {
        self.dicl_config = Some(config);
        self.embedding_provider = Some(embedding_provider);
        self.dicl_cache = Some(Arc::new(DiclCache::new(1000)));
        self
    }

    /// Submit feedback
    pub async fn submit_feedback(
        &self,
        request: CreateFeedback,
        user_id: Option<Uuid>,
    ) -> Result<Feedback> {
        // Determine feedback type
        let feedback_type = request.feedback_type.unwrap_or_else(|| {
            if request.metric_name.is_some() {
                match &request.value {
                    FeedbackValue::Boolean(_) => FeedbackType::BooleanMetric,
                    FeedbackValue::Float(_) => FeedbackType::FloatMetric,
                    FeedbackValue::String(_) => FeedbackType::Comment,
                    FeedbackValue::None => FeedbackType::Comment,
                }
            } else {
                match &request.value {
                    FeedbackValue::String(_) => FeedbackType::Comment,
                    _ => FeedbackType::BooleanMetric,
                }
            }
        });

        // Validate metric if provided
        if let Some(ref metric_name) = request.metric_name {
            if let Some(metric_config) = self.metrics.get(metric_name) {
                // Validate value type matches metric type
                match (&metric_config.value_type, &request.value) {
                    (super::MetricValueType::Boolean, FeedbackValue::Boolean(_)) => {}
                    (super::MetricValueType::Float, FeedbackValue::Float(_)) => {}
                    _ => {
                        anyhow::bail!(
                            "Value type mismatch for metric '{}': expected {:?}",
                            metric_name,
                            metric_config.value_type
                        );
                    }
                }
            }
        }

        let feedback = Feedback {
            id: Uuid::new_v4(),
            inference_id: request.inference_id,
            episode_id: request.episode_id,
            metric_name: request.metric_name,
            feedback_type,
            value: request.value,
            user_id,
            metadata: request.metadata,
            created_at: Utc::now(),
        };

        let feedback = self.repository.create_feedback(feedback).await?;

        // Update DICL cache if this is positive feedback
        if self.dicl_config.is_some() {
            self.maybe_update_dicl_cache(&feedback).await;
        }

        info!(
            feedback_id = %feedback.id,
            inference_id = ?feedback.inference_id,
            feedback_type = ?feedback.feedback_type,
            "Feedback submitted"
        );

        Ok(feedback)
    }

    /// Get feedback by ID
    pub async fn get_feedback(&self, id: Uuid) -> Result<Option<Feedback>> {
        self.repository.get_feedback(id).await
    }

    /// List feedback with filters
    pub async fn list_feedback(
        &self,
        filter: FeedbackFilter,
        offset: i64,
        limit: i64,
    ) -> Result<Vec<Feedback>> {
        self.repository.list_feedback(filter, offset, limit).await
    }

    /// Get feedback statistics for a metric
    pub async fn get_metric_stats(&self, metric_name: &str) -> Result<FeedbackStats> {
        let end = Utc::now();
        let start = end - Duration::days(30);
        self.repository
            .get_feedback_stats(metric_name, start, end)
            .await
    }

    /// Create a new episode
    pub async fn create_episode(&self, user_id: Option<Uuid>) -> Result<Episode> {
        let mut episode = Episode::new();
        episode.user_id = user_id;
        self.repository.create_episode(episode).await
    }

    /// Get an episode by ID
    pub async fn get_episode(&self, episode_id: Uuid) -> Result<Option<Episode>> {
        self.repository.get_episode(episode_id).await
    }

    /// Add inference to episode
    pub async fn add_to_episode(&self, episode_id: Uuid, inference_id: Uuid) -> Result<Episode> {
        let mut episode = self
            .repository
            .get_episode(episode_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Episode not found"))?;

        episode.add_inference(inference_id);
        self.repository.update_episode(episode).await
    }

    /// End an episode
    pub async fn end_episode(&self, episode_id: Uuid) -> Result<Episode> {
        let mut episode = self
            .repository
            .get_episode(episode_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Episode not found"))?;

        episode.end();
        self.repository.update_episode(episode).await
    }

    /// Record an inference for feedback tracking
    pub async fn record_inference(
        &self,
        request_log_id: Uuid,
        function_name: &str,
        variant_name: Option<String>,
        input: &str,
        episode_id: Option<Uuid>,
    ) -> Result<Inference> {
        let input_hash = {
            let mut hasher = DefaultHasher::new();
            input.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        };

        let inference = Inference {
            id: Uuid::new_v4(),
            request_log_id,
            episode_id,
            function_name: function_name.to_string(),
            variant_name,
            input_hash,
            created_at: Utc::now(),
        };

        self.repository.create_inference(inference).await
    }

    /// Get DICL examples for a query
    pub async fn get_dicl_examples(
        &self,
        function_name: &str,
        query: &str,
    ) -> Result<Vec<DiclExample>> {
        let config = match &self.dicl_config {
            Some(c) => c,
            None => return Ok(vec![]),
        };

        let embedding_provider = match &self.embedding_provider {
            Some(p) => p,
            None => return Ok(vec![]),
        };

        let dicl_cache = match &self.dicl_cache {
            Some(c) => c,
            None => return Ok(vec![]),
        };

        // Get query embedding
        let query_embedding = embedding_provider.embed(query).await?;

        // Find similar examples
        let examples = dicl_cache
            .find_similar(
                function_name,
                &query_embedding,
                config.k,
                config.similarity_threshold,
            )
            .await;

        debug!(
            function = function_name,
            examples_found = examples.len(),
            "DICL examples retrieved"
        );

        Ok(examples)
    }

    /// Format DICL examples for inclusion in prompt
    pub fn format_dicl_examples(&self, examples: &[DiclExample]) -> String {
        if examples.is_empty() {
            return String::new();
        }

        let mut formatted = String::from("Here are some relevant examples:\n\n");

        for (i, example) in examples.iter().enumerate() {
            formatted.push_str(&format!(
                "Example {}:\nInput: {}\nOutput: {}\n\n",
                i + 1,
                example.input,
                example.output
            ));
        }

        formatted
    }

    /// Update DICL cache with positive feedback
    async fn maybe_update_dicl_cache(&self, feedback: &Feedback) {
        let config = match &self.dicl_config {
            Some(c) => c,
            None => return,
        };

        // Check if this is the right metric
        if feedback.metric_name.as_deref() != Some(&config.metric_name) {
            return;
        }

        // Check if positive feedback
        let is_positive = match &feedback.value {
            FeedbackValue::Boolean(b) => *b,
            FeedbackValue::Float(f) => *f > 0.5,
            _ => return,
        };

        if config.positive_only && !is_positive {
            return;
        }

        // Would need to fetch inference and request log to get input/output
        // For now, this is a placeholder
        debug!(
            feedback_id = %feedback.id,
            "Would update DICL cache with positive feedback"
        );
    }

    /// Cleanup old feedback
    pub async fn cleanup(&self, days: i64) -> Result<u64> {
        let cutoff = Utc::now() - Duration::days(days);
        self.repository.delete_older_than(cutoff).await
    }
}

/// Calculate cosine similarity between two f32 vectors
fn cosine_similarity_f32(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }

    let dot_product: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();

    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }

    (dot_product / (norm_a * norm_b)) as f64
}

/// Calculate cosine similarity between two f64 vectors
#[allow(dead_code)]
fn cosine_similarity(a: &[f64], b: &[f64]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }

    let dot_product: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f64 = a.iter().map(|x| x * x).sum::<f64>().sqrt();
    let norm_b: f64 = b.iter().map(|x| x * x).sum::<f64>().sqrt();

    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }

    dot_product / (norm_a * norm_b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cosine_similarity() {
        let a = vec![1.0, 0.0, 0.0];
        let b = vec![1.0, 0.0, 0.0];
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 0.001);

        let c = vec![0.0, 1.0, 0.0];
        assert!((cosine_similarity(&a, &c)).abs() < 0.001);

        let d = vec![0.707, 0.707, 0.0];
        assert!((cosine_similarity(&a, &d) - 0.707).abs() < 0.01);
    }
}
