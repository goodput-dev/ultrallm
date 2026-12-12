//! Cost tracking and spend logging
//!
//! Records all LLM request costs to database for analytics, billing,
//! and compliance purposes.

use anyhow::Result;
use chrono::{DateTime, Timelike, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

use super::SpendRecord;
use crate::proxy::config::ProxyConfig;
use crate::proxy::database::{DatabaseAdapter, RequestLog};

/// Cost tracker for recording spend data
pub struct CostTracker {
    database: Arc<dyn DatabaseAdapter>,
    /// Configuration reference for checking spend logging settings
    config: Arc<ProxyConfig>,
}

impl CostTracker {
    /// Create new cost tracker
    pub async fn new(database: Arc<dyn DatabaseAdapter>, config: Arc<ProxyConfig>) -> Result<Self> {
        Ok(Self { database, config })
    }

    /// Check if spend logging is disabled
    fn is_spend_logging_disabled(&self) -> bool {
        self.config
            .general_settings
            .as_ref()
            .and_then(|s| s.disable_spend_logs)
            .unwrap_or(false)
    }

    /// Check if all spend updates (including aggregates) are disabled
    fn is_spend_updates_disabled(&self) -> bool {
        self.config
            .general_settings
            .as_ref()
            .and_then(|s| s.disable_spend_updates)
            .unwrap_or(false)
    }

    /// Record spend for a completed request
    pub async fn record_spend(&self, spend_record: SpendRecord) -> Result<()> {
        // Check if spend updates are completely disabled
        if self.is_spend_updates_disabled() {
            tracing::debug!("Spend updates disabled, skipping spend recording");
            return Ok(());
        }

        // Check if spend logging (request logs) is disabled
        // If disabled, we skip the request log but still update aggregates
        if !self.is_spend_logging_disabled() {
            // Convert to request log format for database storage
            let request_log = RequestLog {
                id: spend_record.id,
                user_id: spend_record.user_id,
                api_key_id: spend_record.api_key_id,
                model: spend_record.model.clone(),
                provider: spend_record.provider.clone(),
                endpoint: "/v1/chat/completions".to_string(),
                method: "POST".to_string(),
                status_code: 200,
                request_body: None,
                response_body: None,
                error_message: None,
                latency_ms: (spend_record.end_time - spend_record.start_time).num_milliseconds()
                    as i32,
                input_tokens: Some(spend_record.input_tokens as i32),
                output_tokens: Some(spend_record.output_tokens as i32),
                cost: Some(spend_record.cost),
                created_at: spend_record.start_time,
            };

            // Store in request logs table
            self.database.request_logs().create(request_log).await?;
        }

        // Create metrics aggregates for reporting (always runs unless spend_updates disabled)
        self.create_cost_aggregates(&spend_record).await?;

        Ok(())
    }

    /// Create aggregated metrics for different time periods
    async fn create_cost_aggregates(&self, spend_record: &SpendRecord) -> Result<()> {
        use crate::proxy::database::models::MetricsAggregate;

        let time_buckets = vec![
            ("minute", self.truncate_to_minute(spend_record.start_time)),
            ("hour", self.truncate_to_hour(spend_record.start_time)),
            ("day", self.truncate_to_day(spend_record.start_time)),
        ];

        for (period, bucket_time) in time_buckets {
            // Cost aggregate
            let cost_aggregate = MetricsAggregate {
                id: Uuid::new_v4(),
                metric_type: "cost".to_string(),
                aggregation_period: period.to_string(),
                time_bucket: bucket_time,
                model: Some(spend_record.model.clone()),
                provider: Some(spend_record.provider.clone()),
                user_id: spend_record.user_id,
                value: spend_record.cost,
                count: 1,
                created_at: Utc::now(),
            };

            // Token aggregate
            let token_aggregate = MetricsAggregate {
                id: Uuid::new_v4(),
                metric_type: "tokens".to_string(),
                aggregation_period: period.to_string(),
                time_bucket: bucket_time,
                model: Some(spend_record.model.clone()),
                provider: Some(spend_record.provider.clone()),
                user_id: spend_record.user_id,
                value: (spend_record.input_tokens + spend_record.output_tokens) as f64,
                count: 1,
                created_at: Utc::now(),
            };

            // Request count aggregate
            let request_aggregate = MetricsAggregate {
                id: Uuid::new_v4(),
                metric_type: "requests".to_string(),
                aggregation_period: period.to_string(),
                time_bucket: bucket_time,
                model: Some(spend_record.model.clone()),
                provider: Some(spend_record.provider.clone()),
                user_id: spend_record.user_id,
                value: 1.0,
                count: 1,
                created_at: Utc::now(),
            };

            // Store aggregates (using upsert to combine with existing)
            self.database
                .metrics()
                .upsert_aggregate(cost_aggregate)
                .await?;
            self.database
                .metrics()
                .upsert_aggregate(token_aggregate)
                .await?;
            self.database
                .metrics()
                .upsert_aggregate(request_aggregate)
                .await?;
        }

        Ok(())
    }

    /// Get spend analytics for date range
    pub async fn get_spend_analytics(
        &self,
        user_id: Option<Uuid>,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Value> {
        // Get aggregated metrics from database
        let cost_metrics = self
            .database
            .metrics()
            .find_by_type_and_range(
                "cost", start, end, None, // model
                None, // provider
                user_id,
            )
            .await?;

        let token_metrics = self
            .database
            .metrics()
            .find_by_type_and_range("tokens", start, end, None, None, user_id)
            .await?;

        let request_metrics = self
            .database
            .metrics()
            .find_by_type_and_range("requests", start, end, None, None, user_id)
            .await?;

        // Aggregate by provider and model
        // Pre-allocate with expected capacity to reduce allocations
        let mut provider_costs = HashMap::with_capacity(32); // ~30 providers max
        let mut model_costs = HashMap::with_capacity(128); // ~100 models typical
        let mut daily_costs = HashMap::with_capacity(31); // Max 31 days in a month

        let mut total_cost = 0.0;
        let mut total_tokens = 0.0;
        let mut total_requests = 0.0;

        for metric in &cost_metrics {
            total_cost += metric.value;

            if let Some(provider) = &metric.provider {
                *provider_costs.entry(provider.clone()).or_insert(0.0) += metric.value;
            }

            if let Some(model) = &metric.model {
                *model_costs.entry(model.clone()).or_insert(0.0) += metric.value;
            }

            if metric.aggregation_period == "day" {
                let day = metric.time_bucket.format("%Y-%m-%d").to_string();
                *daily_costs.entry(day).or_insert(0.0) += metric.value;
            }
        }

        for metric in &token_metrics {
            total_tokens += metric.value;
        }

        for metric in &request_metrics {
            total_requests += metric.value;
        }

        let avg_cost_per_request = if total_requests > 0.0 {
            total_cost / total_requests
        } else {
            0.0
        };

        let avg_cost_per_token = if total_tokens > 0.0 {
            total_cost / total_tokens
        } else {
            0.0
        };

        Ok(serde_json::json!({
            "summary": {
                "total_cost": total_cost,
                "total_tokens": total_tokens,
                "total_requests": total_requests,
                "avg_cost_per_request": avg_cost_per_request,
                "avg_cost_per_token": avg_cost_per_token,
                "period": {
                    "start": start,
                    "end": end
                }
            },
            "breakdown": {
                "by_provider": provider_costs,
                "by_model": model_costs,
                "by_day": daily_costs
            },
            "metadata": {
                "user_id": user_id,
                "generated_at": Utc::now()
            }
        }))
    }

    /// Get top spending users
    pub async fn get_top_spenders(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<(Uuid, f64)>> {
        // Get cost metrics grouped by user
        let cost_metrics = self
            .database
            .metrics()
            .find_by_type_and_range(
                "cost", start, end, None, None, None, // All users
            )
            .await?;

        // Pre-allocate with limit as upper bound (most users will have spending)
        let mut user_spending = HashMap::with_capacity(limit.min(1000));

        for metric in cost_metrics {
            if let Some(user_id) = metric.user_id {
                *user_spending.entry(user_id).or_insert(0.0) += metric.value;
            }
        }

        let mut sorted_spenders: Vec<(Uuid, f64)> = user_spending.into_iter().collect();
        sorted_spenders.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        sorted_spenders.truncate(limit);

        Ok(sorted_spenders)
    }

    /// Get cost trend over time
    pub async fn get_cost_trend(
        &self,
        user_id: Option<Uuid>,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        granularity: &str, // "hour", "day", "week"
    ) -> Result<Vec<(DateTime<Utc>, f64)>> {
        let cost_metrics = self
            .database
            .metrics()
            .find_by_type_and_range("cost", start, end, None, None, user_id)
            .await?;

        // Pre-allocate based on expected data points
        // hourly: ~720 per month, daily: ~31 per month, weekly: ~5 per month
        let expected_capacity = match granularity {
            "hour" => 168, // One week of hours
            "day" => 31,   // One month of days
            "week" => 12,  // ~3 months of weeks
            _ => 64,       // Reasonable default
        };
        let mut time_series = HashMap::with_capacity(expected_capacity);

        for metric in cost_metrics {
            if metric.aggregation_period == granularity {
                *time_series.entry(metric.time_bucket).or_insert(0.0) += metric.value;
            }
        }

        let mut sorted_series: Vec<(DateTime<Utc>, f64)> = time_series.into_iter().collect();
        sorted_series.sort_by_key(|&(time, _)| time);

        Ok(sorted_series)
    }

    // Time truncation helpers
    fn truncate_to_minute(&self, time: DateTime<Utc>) -> DateTime<Utc> {
        time.date_naive()
            .and_hms_opt(time.hour(), time.minute(), 0)
            .unwrap()
            .and_utc()
    }

    fn truncate_to_hour(&self, time: DateTime<Utc>) -> DateTime<Utc> {
        time.date_naive()
            .and_hms_opt(time.hour(), 0, 0)
            .unwrap()
            .and_utc()
    }

    fn truncate_to_day(&self, time: DateTime<Utc>) -> DateTime<Utc> {
        time.date_naive().and_hms_opt(0, 0, 0).unwrap().and_utc()
    }
}
