//! Conditional routing strategy with query expressions and intent classification

use anyhow::Result;
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

use super::{RouteDecision, RoutingStrategy};
use crate::proxy::config::ModelConfig;

/// Conditional routing strategy - route based on request metadata
pub struct ConditionalStrategy {
    /// Routing conditions
    conditions: Vec<RoutingCondition>,
    /// Default strategy when no conditions match
    default_strategy: Arc<dyn RoutingStrategy>,
}

/// A routing condition with query and target
#[derive(Debug, Clone)]
pub struct RoutingCondition {
    /// Query expression
    pub query: QueryExpression,
    /// Target model/variant to route to when condition matches
    pub target_model: Option<String>,
    /// Target strategy to use
    pub target_strategy: Option<String>,
    /// Priority (higher runs first)
    pub priority: i32,
}

/// Query expression for conditional routing
#[derive(Debug, Clone)]
pub enum QueryExpression {
    /// Field equals value
    Eq { field: String, value: QueryValue },
    /// Field not equals value
    Ne { field: String, value: QueryValue },
    /// Field is in list
    In {
        field: String,
        values: Vec<QueryValue>,
    },
    /// Field is not in list
    NotIn {
        field: String,
        values: Vec<QueryValue>,
    },
    /// Field matches regex
    Regex { field: String, pattern: String },
    /// Field greater than value
    Gt { field: String, value: f64 },
    /// Field greater than or equal
    Gte { field: String, value: f64 },
    /// Field less than value
    Lt { field: String, value: f64 },
    /// Field less than or equal
    Lte { field: String, value: f64 },
    /// All conditions must match
    And(Vec<QueryExpression>),
    /// Any condition must match
    Or(Vec<QueryExpression>),
    /// Negate condition
    Not(Box<QueryExpression>),
}

/// Query value types
#[derive(Debug, Clone)]
pub enum QueryValue {
    String(String),
    Number(f64),
    Bool(bool),
}

impl QueryValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            QueryValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            QueryValue::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            QueryValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/// Request context for conditional routing
#[derive(Debug, Clone, Default)]
pub struct RequestContext {
    /// Request metadata
    pub metadata: std::collections::HashMap<String, serde_json::Value>,
    /// Request parameters
    pub params: std::collections::HashMap<String, serde_json::Value>,
    /// User ID
    pub user_id: Option<String>,
    /// API key ID
    pub api_key_id: Option<String>,
    /// Model name
    pub model: Option<String>,
    /// Request tags
    pub tags: Vec<String>,
}

impl RequestContext {
    /// Get a field value from the context: `metadata.<key>`, `params.<key>`, `user.id`,
    /// `api_key.id`, `model` or `tags` (a list; list fields match when any element does).
    pub fn get_field(&self, field: &str) -> Option<serde_json::Value> {
        match field {
            "tags" => {
                return Some(serde_json::Value::Array(
                    self.tags
                        .iter()
                        .cloned()
                        .map(serde_json::Value::String)
                        .collect(),
                ))
            }
            "model" => return self.model.clone().map(serde_json::Value::String),
            _ => {}
        }
        let parts: Vec<&str> = field.splitn(2, '.').collect();
        if parts.len() != 2 {
            return None;
        }

        match parts[0] {
            "metadata" => self.metadata.get(parts[1]).cloned(),
            "params" => self.params.get(parts[1]).cloned(),
            "user" => match parts[1] {
                "id" => self.user_id.clone().map(serde_json::Value::String),
                _ => None,
            },
            "api_key" => match parts[1] {
                "id" => self.api_key_id.clone().map(serde_json::Value::String),
                _ => None,
            },
            _ => None,
        }
    }
}

impl QueryExpression {
    /// Evaluate the expression against a request context
    pub fn evaluate(&self, context: &RequestContext) -> bool {
        match self {
            QueryExpression::Eq { field, value } => context
                .get_field(field)
                .map(|v| Self::value_matches(&v, value))
                .unwrap_or(false),
            QueryExpression::Ne { field, value } => context
                .get_field(field)
                .map(|v| !Self::value_matches(&v, value))
                .unwrap_or(true),
            QueryExpression::In { field, values } => context
                .get_field(field)
                .map(|v| values.iter().any(|qv| Self::value_matches(&v, qv)))
                .unwrap_or(false),
            QueryExpression::NotIn { field, values } => context
                .get_field(field)
                .map(|v| !values.iter().any(|qv| Self::value_matches(&v, qv)))
                .unwrap_or(true),
            QueryExpression::Regex { field, pattern } => {
                if let Some(v) = context.get_field(field) {
                    if let Some(s) = v.as_str() {
                        regex::Regex::new(pattern)
                            .map(|r| r.is_match(s))
                            .unwrap_or(false)
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            QueryExpression::Gt { field, value } => context
                .get_field(field)
                .and_then(|v| v.as_f64())
                .map(|n| n > *value)
                .unwrap_or(false),
            QueryExpression::Gte { field, value } => context
                .get_field(field)
                .and_then(|v| v.as_f64())
                .map(|n| n >= *value)
                .unwrap_or(false),
            QueryExpression::Lt { field, value } => context
                .get_field(field)
                .and_then(|v| v.as_f64())
                .map(|n| n < *value)
                .unwrap_or(false),
            QueryExpression::Lte { field, value } => context
                .get_field(field)
                .and_then(|v| v.as_f64())
                .map(|n| n <= *value)
                .unwrap_or(false),
            QueryExpression::And(conditions) => conditions.iter().all(|c| c.evaluate(context)),
            QueryExpression::Or(conditions) => conditions.iter().any(|c| c.evaluate(context)),
            QueryExpression::Not(condition) => !condition.evaluate(context),
        }
    }

    fn value_matches(json_value: &serde_json::Value, query_value: &QueryValue) -> bool {
        match (json_value, query_value) {
            (serde_json::Value::Array(items), _) => {
                items.iter().any(|i| Self::value_matches(i, query_value))
            }
            (serde_json::Value::String(s), QueryValue::String(qs)) => s == qs,
            (serde_json::Value::Number(n), QueryValue::Number(qn)) => n
                .as_f64()
                .map(|f| (f - qn).abs() < f64::EPSILON)
                .unwrap_or(false),
            (serde_json::Value::Bool(b), QueryValue::Bool(qb)) => b == qb,
            _ => false,
        }
    }
}

impl ConditionalStrategy {
    /// Create a new conditional strategy
    pub fn new(
        conditions: Vec<RoutingCondition>,
        default_strategy: Arc<dyn RoutingStrategy>,
    ) -> Self {
        let mut sorted_conditions = conditions;
        sorted_conditions.sort_by_key(|c| std::cmp::Reverse(c.priority));
        Self {
            conditions: sorted_conditions,
            default_strategy,
        }
    }

    /// Evaluate conditions and get matching target
    pub fn evaluate(&self, context: &RequestContext) -> Option<&RoutingCondition> {
        self.conditions.iter().find(|c| c.query.evaluate(context))
    }
}

#[async_trait]
impl RoutingStrategy for ConditionalStrategy {
    async fn select_deployment<'a>(
        &self,
        deployments: &'a [&'a ModelConfig],
        model_name: &str,
        input_tokens: Option<u32>,
    ) -> Result<RouteDecision<'a>> {
        // For basic conditional routing without context, use default strategy
        // Full conditional routing requires RequestContext passed separately
        self.default_strategy
            .select_deployment(deployments, model_name, input_tokens)
            .await
    }

    fn name(&self) -> &str {
        "conditional"
    }
}

/// Extended routing context for semantic strategies
/// This includes request content for intent classification
#[derive(Debug, Clone, Default)]
pub struct ExtendedRouteContext {
    /// The actual request content for semantic analysis
    pub request_content: Option<String>,
    /// User ID
    pub user_id: Option<String>,
    /// Additional metadata
    pub metadata: HashMap<String, serde_json::Value>,
    /// Pre-computed intent classification (if available)
    pub classification: Option<IntentClassification>,
}

/// Intent categories for semantic routing
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Intent {
    /// Code generation, debugging, programming
    Code,
    /// Mathematical reasoning and calculations
    Math,
    /// Creative writing, stories, poetry
    Creative,
    /// Factual questions, information retrieval
    Factual,
    /// Casual conversation, greetings
    Conversation,
    /// Document analysis, summarization
    DocumentAnalysis,
    /// Language translation
    Translation,
    /// Image-related queries (for multimodal)
    Vision,
    /// General purpose (fallback)
    General,
}

impl Intent {
    /// Get the string name of the intent
    pub fn as_str(&self) -> &str {
        match self {
            Intent::Code => "code",
            Intent::Math => "math",
            Intent::Creative => "creative",
            Intent::Factual => "factual",
            Intent::Conversation => "conversation",
            Intent::DocumentAnalysis => "document_analysis",
            Intent::Translation => "translation",
            Intent::Vision => "vision",
            Intent::General => "general",
        }
    }

    /// Parse intent from string
    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(s: &str) -> Option<Intent> {
        match s.to_lowercase().as_str() {
            "code" | "coding" | "programming" => Some(Intent::Code),
            "math" | "mathematics" | "calculation" => Some(Intent::Math),
            "creative" | "writing" | "story" => Some(Intent::Creative),
            "factual" | "qa" | "question" => Some(Intent::Factual),
            "conversation" | "chat" | "greeting" => Some(Intent::Conversation),
            "document" | "document_analysis" | "summary" => Some(Intent::DocumentAnalysis),
            "translation" | "translate" => Some(Intent::Translation),
            "vision" | "image" | "visual" => Some(Intent::Vision),
            "general" | "default" => Some(Intent::General),
            _ => None,
        }
    }
}

/// Complexity levels for cost optimization
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ComplexityLevel {
    /// Simple queries - use cheap models
    Simple,
    /// Moderate complexity - use mid-tier models
    Moderate,
    /// Complex reasoning - use powerful models
    Complex,
    /// Expert-level - use top-tier models
    Expert,
}

impl ComplexityLevel {
    pub fn as_str(&self) -> &str {
        match self {
            ComplexityLevel::Simple => "simple",
            ComplexityLevel::Moderate => "moderate",
            ComplexityLevel::Complex => "complex",
            ComplexityLevel::Expert => "expert",
        }
    }
}

/// Intent classification result
#[derive(Debug, Clone)]
pub struct IntentClassification {
    /// Primary detected intent
    pub intent: Intent,
    /// Confidence score (0.0 to 1.0)
    pub confidence: f32,
    /// Secondary intents with their confidence scores
    pub secondary_intents: Vec<(Intent, f32)>,
    /// Estimated complexity level
    pub complexity: ComplexityLevel,
}
