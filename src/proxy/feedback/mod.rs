//! Feedback Collection System
//!
//! Collects feedback on LLM inferences for optimization and analytics.
//! Inspired by TensorZero's feedback system.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub mod repository;
pub mod service;

pub use repository::{
    FeedbackRepository, InMemoryFeedbackRepository, PostgresFeedbackRepository,
    SqliteFeedbackRepository,
};
pub use service::FeedbackService;

/// Feedback on an inference
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feedback {
    /// Unique feedback ID
    pub id: Uuid,
    /// Associated inference ID
    pub inference_id: Option<Uuid>,
    /// Associated episode ID (for multi-step workflows)
    pub episode_id: Option<Uuid>,
    /// Metric name (if metric feedback)
    pub metric_name: Option<String>,
    /// Feedback type
    pub feedback_type: FeedbackType,
    /// Feedback value
    pub value: FeedbackValue,
    /// User who provided feedback
    pub user_id: Option<Uuid>,
    /// Additional metadata
    #[serde(default)]
    pub metadata: HashMap<String, serde_json::Value>,
    /// When feedback was created
    pub created_at: DateTime<Utc>,
}

/// Types of feedback
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackType {
    /// Boolean metric (thumbs up/down, success/failure)
    BooleanMetric,
    /// Float metric (rating, score)
    FloatMetric,
    /// Free-form comment
    Comment,
    /// Ground truth demonstration (correct output)
    Demonstration,
}

/// Feedback value union
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FeedbackValue {
    /// Boolean value
    Boolean(bool),
    /// Float value
    Float(f64),
    /// String value (comment or demonstration)
    String(String),
    /// No value (for certain feedback types)
    None,
}

impl FeedbackValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            FeedbackValue::Boolean(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            FeedbackValue::Float(f) => Some(*f),
            FeedbackValue::Boolean(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_string(&self) -> Option<&str> {
        match self {
            FeedbackValue::String(s) => Some(s),
            _ => None,
        }
    }
}

/// Metric configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricConfig {
    /// Metric name
    pub name: String,
    /// Feedback level
    pub level: MetricLevel,
    /// Optimization direction
    pub optimize: OptimizeDirection,
    /// Value type
    pub value_type: MetricValueType,
}

/// Whether metric applies to inference or episode
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MetricLevel {
    /// Applies to individual inference
    Inference,
    /// Applies to entire episode
    Episode,
}

/// Optimization direction
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OptimizeDirection {
    /// Higher is better
    Max,
    /// Lower is better
    Min,
}

/// Metric value type
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MetricValueType {
    Boolean,
    Float,
}

/// Episode for multi-step workflows
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Episode {
    /// Unique episode ID
    pub id: Uuid,
    /// User ID
    pub user_id: Option<Uuid>,
    /// Episode metadata
    #[serde(default)]
    pub metadata: HashMap<String, serde_json::Value>,
    /// Inference IDs in this episode
    pub inference_ids: Vec<Uuid>,
    /// When episode started
    pub started_at: DateTime<Utc>,
    /// When episode ended
    pub ended_at: Option<DateTime<Utc>>,
}

/// Inference record for feedback association
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Inference {
    /// Unique inference ID
    pub id: Uuid,
    /// Request log ID
    pub request_log_id: Uuid,
    /// Episode ID if part of episode
    pub episode_id: Option<Uuid>,
    /// Function/model name
    pub function_name: String,
    /// Variant name
    pub variant_name: Option<String>,
    /// Input content (for DICL)
    pub input_hash: String,
    /// When inference was made
    pub created_at: DateTime<Utc>,
}

/// Request to create feedback
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateFeedback {
    /// Inference ID to associate with
    pub inference_id: Option<Uuid>,
    /// Episode ID to associate with
    pub episode_id: Option<Uuid>,
    /// Metric name (for metric feedback)
    pub metric_name: Option<String>,
    /// Feedback value
    pub value: FeedbackValue,
    /// Feedback type (inferred from metric_name if not provided)
    pub feedback_type: Option<FeedbackType>,
    /// Additional metadata
    #[serde(default)]
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Aggregated feedback statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedbackStats {
    /// Total feedback count
    pub total_count: i64,
    /// Positive feedback count (for boolean metrics)
    pub positive_count: i64,
    /// Negative feedback count (for boolean metrics)
    pub negative_count: i64,
    /// Average value (for float metrics)
    pub average_value: Option<f64>,
    /// Minimum value
    pub min_value: Option<f64>,
    /// Maximum value
    pub max_value: Option<f64>,
    /// Standard deviation
    pub std_dev: Option<f64>,
}

/// Filter for querying feedback
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeedbackFilter {
    /// Filter by inference ID
    pub inference_id: Option<Uuid>,
    /// Filter by episode ID
    pub episode_id: Option<Uuid>,
    /// Filter by metric name
    pub metric_name: Option<String>,
    /// Filter by feedback type
    pub feedback_type: Option<FeedbackType>,
    /// Filter by user ID
    pub user_id: Option<Uuid>,
    /// Start time
    pub start_time: Option<DateTime<Utc>>,
    /// End time
    pub end_time: Option<DateTime<Utc>>,
    /// Only positive feedback (for boolean)
    pub positive_only: Option<bool>,
    /// Minimum value (for float)
    pub min_value: Option<f64>,
}

impl Feedback {
    /// Create new feedback
    pub fn new(
        inference_id: Option<Uuid>,
        episode_id: Option<Uuid>,
        feedback_type: FeedbackType,
        value: FeedbackValue,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            inference_id,
            episode_id,
            metric_name: None,
            feedback_type,
            value,
            user_id: None,
            metadata: HashMap::new(),
            created_at: Utc::now(),
        }
    }

    /// Create boolean metric feedback
    pub fn boolean_metric(inference_id: Uuid, metric_name: &str, value: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            inference_id: Some(inference_id),
            episode_id: None,
            metric_name: Some(metric_name.to_string()),
            feedback_type: FeedbackType::BooleanMetric,
            value: FeedbackValue::Boolean(value),
            user_id: None,
            metadata: HashMap::new(),
            created_at: Utc::now(),
        }
    }

    /// Create float metric feedback
    pub fn float_metric(inference_id: Uuid, metric_name: &str, value: f64) -> Self {
        Self {
            id: Uuid::new_v4(),
            inference_id: Some(inference_id),
            episode_id: None,
            metric_name: Some(metric_name.to_string()),
            feedback_type: FeedbackType::FloatMetric,
            value: FeedbackValue::Float(value),
            user_id: None,
            metadata: HashMap::new(),
            created_at: Utc::now(),
        }
    }

    /// Create comment feedback
    pub fn comment(inference_id: Uuid, comment: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            inference_id: Some(inference_id),
            episode_id: None,
            metric_name: None,
            feedback_type: FeedbackType::Comment,
            value: FeedbackValue::String(comment.to_string()),
            user_id: None,
            metadata: HashMap::new(),
            created_at: Utc::now(),
        }
    }

    /// Create demonstration feedback (ground truth)
    pub fn demonstration(inference_id: Uuid, correct_output: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            inference_id: Some(inference_id),
            episode_id: None,
            metric_name: None,
            feedback_type: FeedbackType::Demonstration,
            value: FeedbackValue::String(correct_output.to_string()),
            user_id: None,
            metadata: HashMap::new(),
            created_at: Utc::now(),
        }
    }
}

impl Episode {
    /// Create new episode
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            user_id: None,
            metadata: HashMap::new(),
            inference_ids: Vec::new(),
            started_at: Utc::now(),
            ended_at: None,
        }
    }

    /// Add inference to episode
    pub fn add_inference(&mut self, inference_id: Uuid) {
        self.inference_ids.push(inference_id);
    }

    /// End the episode
    pub fn end(&mut self) {
        self.ended_at = Some(Utc::now());
    }
}

impl Default for Episode {
    fn default() -> Self {
        Self::new()
    }
}
