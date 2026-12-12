//! Semantic routing strategy using intent classification
//!
//! Routes requests to specialized models based on detected intent:
//! - Code queries → Code-specialized models (CodeLlama, DeepSeek Coder)
//! - Math queries → Math-specialized models (DeepSeek Math)
//! - Creative writing → Creative models (Claude, GPT-4)
//! - Simple queries → Cost-effective models (Llama 3.1 8B)

use anyhow::Result;
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use crate::proxy::cache::semantic::EmbeddingProvider;
use crate::proxy::config::ModelConfig;

use super::strategy::{
    ComplexityLevel, ExtendedRouteContext, Intent, IntentClassification, RouteDecision,
    RoutingStrategy,
};

/// Reference embedding for an intent
#[derive(Debug, Clone)]
pub struct IntentReference {
    /// Intent this reference represents
    pub intent: Intent,
    /// Example phrases for this intent
    pub examples: Vec<String>,
    /// Computed mean embedding of examples
    pub embedding: Option<Vec<f32>>,
    /// Similarity threshold for matching
    pub threshold: f32,
}

/// Cached embedding entry
struct EmbeddingCacheEntry {
    embedding: Vec<f32>,
    created_at: std::time::Instant,
}

/// Configuration for semantic routing
#[derive(Debug, Clone)]
pub struct SemanticRoutingConfig {
    /// Default similarity threshold
    pub default_threshold: f32,
    /// Minimum confidence for intent match
    pub min_confidence: f32,
    /// Default model when no intent matches
    pub default_model: Option<String>,
    /// Models by complexity level
    pub complexity_models: HashMap<ComplexityLevel, Vec<String>>,
    /// Models by intent
    pub intent_models: HashMap<Intent, Vec<String>>,
    /// Embedding cache TTL in seconds
    pub cache_ttl_secs: u64,
    /// Enable complexity-based routing
    pub use_complexity: bool,
}

impl Default for SemanticRoutingConfig {
    fn default() -> Self {
        Self {
            default_threshold: 0.75,
            min_confidence: 0.5,
            default_model: None,
            complexity_models: HashMap::new(),
            intent_models: HashMap::new(),
            cache_ttl_secs: 3600,
            use_complexity: true,
        }
    }
}

/// Semantic routing strategy using embeddings for intent classification
pub struct SemanticRoutingStrategy {
    /// Embedding provider for computing embeddings
    embedding_provider: Arc<dyn EmbeddingProvider>,
    /// Intent reference embeddings
    intent_references: Arc<RwLock<HashMap<Intent, IntentReference>>>,
    /// Embedding cache for requests
    embedding_cache: Arc<RwLock<HashMap<String, EmbeddingCacheEntry>>>,
    /// Configuration
    config: SemanticRoutingConfig,
    /// Fallback strategy when semantic routing fails
    fallback_strategy: Arc<dyn RoutingStrategy>,
}

impl SemanticRoutingStrategy {
    /// Create a new semantic routing strategy
    pub fn new(
        embedding_provider: Arc<dyn EmbeddingProvider>,
        config: SemanticRoutingConfig,
        fallback_strategy: Arc<dyn RoutingStrategy>,
    ) -> Self {
        Self {
            embedding_provider,
            intent_references: Arc::new(RwLock::new(HashMap::new())),
            embedding_cache: Arc::new(RwLock::new(HashMap::new())),
            config,
            fallback_strategy,
        }
    }

    /// Initialize intent references with example phrases
    pub async fn initialize_intents(&self, intents: Vec<IntentReference>) -> Result<()> {
        let mut references = self.intent_references.write().await;

        for mut intent_ref in intents {
            if !intent_ref.examples.is_empty() {
                // Compute mean embedding for examples
                let embeddings = self
                    .embedding_provider
                    .embed_batch(&intent_ref.examples)
                    .await?;

                if !embeddings.is_empty() {
                    let dim = embeddings[0].len();
                    let mut mean = vec![0.0f32; dim];

                    for emb in &embeddings {
                        for (i, &v) in emb.iter().enumerate() {
                            mean[i] += v;
                        }
                    }

                    let count = embeddings.len() as f32;
                    for v in &mut mean {
                        *v /= count;
                    }

                    // Normalize the mean embedding
                    let norm: f32 = mean.iter().map(|x| x * x).sum::<f32>().sqrt();
                    if norm > 0.0 {
                        for v in &mut mean {
                            *v /= norm;
                        }
                    }

                    intent_ref.embedding = Some(mean);
                }
            }

            references.insert(intent_ref.intent.clone(), intent_ref);
        }

        tracing::info!(
            "Initialized {} intent references for semantic routing",
            references.len()
        );

        Ok(())
    }

    /// Classify request intent
    pub async fn classify_intent(&self, text: &str) -> Result<IntentClassification> {
        // Check cache first
        let cache_key = Self::compute_cache_key(text);
        if let Some(cached) = self.get_cached_embedding(&cache_key).await {
            return self.classify_from_embedding(&cached).await;
        }

        // Compute embedding
        let embedding = self.embedding_provider.embed(text).await?;

        // Cache it
        self.cache_embedding(&cache_key, embedding.clone()).await;

        // Classify
        self.classify_from_embedding(&embedding).await
    }

    /// Classify from a pre-computed embedding
    async fn classify_from_embedding(&self, embedding: &[f32]) -> Result<IntentClassification> {
        let references = self.intent_references.read().await;

        if references.is_empty() {
            // No intent references configured, return general
            return Ok(IntentClassification {
                intent: Intent::General,
                confidence: 0.0,
                secondary_intents: vec![],
                complexity: self.estimate_complexity_heuristic(""),
            });
        }

        let mut scores: Vec<(Intent, f32)> = Vec::new();

        for (intent, reference) in references.iter() {
            if let Some(ref_embedding) = &reference.embedding {
                let similarity = cosine_similarity(embedding, ref_embedding);
                scores.push((intent.clone(), similarity));
            }
        }

        // Sort by similarity descending
        scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        if scores.is_empty() {
            return Ok(IntentClassification {
                intent: Intent::General,
                confidence: 0.0,
                secondary_intents: vec![],
                complexity: ComplexityLevel::Moderate,
            });
        }

        let (primary_intent, primary_score) = scores[0].clone();
        let secondary_intents: Vec<(Intent, f32)> = scores
            .into_iter()
            .skip(1)
            .filter(|(_, score)| *score >= self.config.min_confidence)
            .take(3)
            .collect();

        // Check if primary meets threshold
        let intent = if primary_score >= self.config.default_threshold {
            primary_intent
        } else {
            Intent::General
        };

        Ok(IntentClassification {
            intent,
            confidence: primary_score,
            secondary_intents,
            complexity: self.estimate_complexity_heuristic(""),
        })
    }

    /// Estimate complexity using heuristics
    fn estimate_complexity_heuristic(&self, text: &str) -> ComplexityLevel {
        let len = text.len();
        let word_count = text.split_whitespace().count();

        // Simple heuristics based on length and content
        if word_count <= 5 || len < 20 {
            return ComplexityLevel::Simple;
        }

        // Check for complexity indicators
        let has_technical_terms = text.contains("implement")
            || text.contains("algorithm")
            || text.contains("architecture")
            || text.contains("optimize");

        let has_reasoning_terms = text.contains("explain")
            || text.contains("analyze")
            || text.contains("compare")
            || text.contains("evaluate");

        let has_complex_math = text.contains("integral")
            || text.contains("derivative")
            || text.contains("theorem")
            || text.contains("proof");

        if has_complex_math || (has_technical_terms && has_reasoning_terms) {
            return ComplexityLevel::Expert;
        }

        if has_technical_terms || has_reasoning_terms || word_count > 50 {
            return ComplexityLevel::Complex;
        }

        if word_count > 20 || len > 100 {
            return ComplexityLevel::Moderate;
        }

        ComplexityLevel::Simple
    }

    /// Get target models for an intent
    fn get_models_for_intent(&self, intent: &Intent) -> Vec<String> {
        self.config
            .intent_models
            .get(intent)
            .cloned()
            .unwrap_or_default()
    }

    /// Get target models for a complexity level
    fn get_models_for_complexity(&self, complexity: &ComplexityLevel) -> Vec<String> {
        self.config
            .complexity_models
            .get(complexity)
            .cloned()
            .unwrap_or_default()
    }

    /// Select deployment based on classification
    async fn select_by_classification<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        classification: &IntentClassification,
    ) -> Option<RouteDecision<'a>> {
        // Get candidate models for intent
        let mut candidate_models = self.get_models_for_intent(&classification.intent);

        // If using complexity, also consider complexity-based models
        if self.config.use_complexity {
            let complexity_models = self.get_models_for_complexity(&classification.complexity);
            // Interleave complexity models
            for model in complexity_models {
                if !candidate_models.contains(&model) {
                    candidate_models.push(model);
                }
            }
        }

        // Find matching deployment
        for (i, deployment) in deployments.iter().enumerate() {
            let model_name = &deployment.model_name;
            let provider_model = &deployment.litellm_params.model;

            for candidate in &candidate_models {
                if model_name.contains(candidate) || provider_model.contains(candidate) {
                    return Some(RouteDecision {
                        deployment,
                        index: i,
                        estimated_cost: None,
                        reason: format!(
                            "semantic_{}_{}_conf_{:.2}",
                            classification.intent.as_str(),
                            classification.complexity.as_str(),
                            classification.confidence
                        ),
                    });
                }
            }
        }

        None
    }

    /// Compute cache key for text
    fn compute_cache_key(text: &str) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        format!("{:x}", hasher.finish())
    }

    /// Get cached embedding
    async fn get_cached_embedding(&self, key: &str) -> Option<Vec<f32>> {
        let cache = self.embedding_cache.read().await;
        if let Some(entry) = cache.get(key) {
            if entry.created_at.elapsed().as_secs() < self.config.cache_ttl_secs {
                return Some(entry.embedding.clone());
            }
        }
        None
    }

    /// Cache an embedding
    async fn cache_embedding(&self, key: &str, embedding: Vec<f32>) {
        let mut cache = self.embedding_cache.write().await;
        cache.insert(
            key.to_string(),
            EmbeddingCacheEntry {
                embedding,
                created_at: std::time::Instant::now(),
            },
        );

        // Cleanup old entries if cache is too large
        if cache.len() > 10000 {
            let _now = std::time::Instant::now();
            cache.retain(|_, v| v.created_at.elapsed().as_secs() < self.config.cache_ttl_secs);
        }
    }

    /// Select deployment with extended context
    pub async fn select_deployment_with_context<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
        context: &ExtendedRouteContext,
    ) -> Result<RouteDecision<'a>> {
        // If no content provided, use fallback
        let content = match &context.request_content {
            Some(c) if !c.is_empty() => c,
            _ => {
                return self
                    .fallback_strategy
                    .select_deployment(deployments, model_name, input_tokens)
                    .await
            }
        };

        // Try to classify intent
        let classification = match &context.classification {
            Some(c) => c.clone(),
            None => match self.classify_intent(content).await {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!("Intent classification failed: {}, using fallback", e);
                    return self
                        .fallback_strategy
                        .select_deployment(deployments, model_name, input_tokens)
                        .await;
                }
            },
        };

        // Try to select based on classification
        if let Some(decision) = self
            .select_by_classification(deployments, &classification)
            .await
        {
            return Ok(decision);
        }

        // No matching deployment found, use fallback
        self.fallback_strategy
            .select_deployment(deployments, model_name, input_tokens)
            .await
    }
}

#[async_trait]
impl RoutingStrategy for SemanticRoutingStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        // Without context, fall back to default strategy
        self.fallback_strategy
            .select_deployment(deployments, model_name, input_tokens)
            .await
    }

    fn name(&self) -> &str {
        "semantic"
    }
}

/// Compute cosine similarity between two vectors
fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }

    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();

    if norm_a > 0.0 && norm_b > 0.0 {
        dot / (norm_a * norm_b)
    } else {
        0.0
    }
}

/// Default intent examples for initialization
pub fn default_intent_references() -> Vec<IntentReference> {
    vec![
        IntentReference {
            intent: Intent::Code,
            examples: vec![
                "Write a Python function to sort a list".to_string(),
                "Create a REST API endpoint in Node.js".to_string(),
                "Implement a binary search algorithm".to_string(),
                "Debug this JavaScript code".to_string(),
                "Write unit tests for this class".to_string(),
                "Refactor this function to be more efficient".to_string(),
            ],
            embedding: None,
            threshold: 0.72,
        },
        IntentReference {
            intent: Intent::Math,
            examples: vec![
                "Solve this calculus problem".to_string(),
                "Calculate the integral of x squared".to_string(),
                "Prove that the square root of 2 is irrational".to_string(),
                "What is the derivative of sin(x)".to_string(),
                "Solve this system of linear equations".to_string(),
            ],
            embedding: None,
            threshold: 0.72,
        },
        IntentReference {
            intent: Intent::Creative,
            examples: vec![
                "Write a short story about a dragon".to_string(),
                "Compose a poem about nature".to_string(),
                "Create a fictional character description".to_string(),
                "Write a creative essay about time travel".to_string(),
                "Generate a song lyrics about love".to_string(),
            ],
            embedding: None,
            threshold: 0.70,
        },
        IntentReference {
            intent: Intent::Factual,
            examples: vec![
                "What is the capital of France".to_string(),
                "Who invented the telephone".to_string(),
                "When did World War II end".to_string(),
                "How does photosynthesis work".to_string(),
                "What causes earthquakes".to_string(),
            ],
            embedding: None,
            threshold: 0.70,
        },
        IntentReference {
            intent: Intent::Conversation,
            examples: vec![
                "Hello".to_string(),
                "Hi there".to_string(),
                "How are you".to_string(),
                "Good morning".to_string(),
                "Thanks for your help".to_string(),
                "Bye".to_string(),
            ],
            embedding: None,
            threshold: 0.65,
        },
        IntentReference {
            intent: Intent::DocumentAnalysis,
            examples: vec![
                "Summarize this document".to_string(),
                "What are the key points in this article".to_string(),
                "Analyze the tone of this text".to_string(),
                "Extract the main arguments from this essay".to_string(),
            ],
            embedding: None,
            threshold: 0.72,
        },
        IntentReference {
            intent: Intent::Translation,
            examples: vec![
                "Translate this to Spanish".to_string(),
                "How do you say hello in Japanese".to_string(),
                "Convert this English text to French".to_string(),
                "Translate from German to English".to_string(),
            ],
            embedding: None,
            threshold: 0.75,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_intent_from_str() {
        assert_eq!(Intent::from_str("code"), Some(Intent::Code));
        assert_eq!(Intent::from_str("MATH"), Some(Intent::Math));
        assert_eq!(Intent::from_str("creative"), Some(Intent::Creative));
        assert_eq!(Intent::from_str("unknown"), None);
    }

    #[test]
    fn test_cosine_similarity() {
        let a = vec![1.0, 0.0, 0.0];
        let b = vec![1.0, 0.0, 0.0];
        assert!((cosine_similarity(&a, &b) - 1.0).abs() < 0.001);

        let a = vec![1.0, 0.0, 0.0];
        let b = vec![0.0, 1.0, 0.0];
        assert!((cosine_similarity(&a, &b) - 0.0).abs() < 0.001);
    }

    #[test]
    fn test_default_intent_references() {
        let refs = default_intent_references();
        assert!(refs.len() >= 5);
        assert!(refs.iter().any(|r| r.intent == Intent::Code));
        assert!(refs.iter().any(|r| r.intent == Intent::Math));
    }
}
