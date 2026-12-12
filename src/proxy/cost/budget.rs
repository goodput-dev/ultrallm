//! Budget management and enforcement
//!
//! Provides comprehensive budget limits with pre-request checks to prevent
//! overspending across users, teams, organizations, and models.

use anyhow::Result;
use chrono::{DateTime, Datelike, Duration, Utc};
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

use super::{BudgetEntityType, BudgetLimit, BudgetLimitType};
use crate::proxy::database::DatabaseAdapter;

/// Budget manager for enforcing spending limits
pub struct BudgetManager {
    database: Arc<dyn DatabaseAdapter>,
    // In-memory cache for frequently checked budgets
    budget_cache: tokio::sync::RwLock<HashMap<String, BudgetStatus>>,
}

/// Budget status with current usage
#[derive(Debug, Clone)]
struct BudgetStatus {
    limit: BudgetLimit,
    last_updated: DateTime<Utc>,
}

impl BudgetManager {
    /// Create new budget manager
    pub async fn new(database: Arc<dyn DatabaseAdapter>) -> Result<Self> {
        Ok(Self {
            database,
            budget_cache: tokio::sync::RwLock::new(HashMap::new()),
        })
    }

    /// Check if request is within budget before processing
    pub async fn check_budget(
        &self,
        user_id: Option<Uuid>,
        api_key_id: Option<Uuid>,
        estimated_cost: f64,
    ) -> Result<bool> {
        // Check user budget
        if let Some(uid) = user_id {
            if !self
                .check_entity_budget(BudgetEntityType::User, uid.to_string(), estimated_cost)
                .await?
            {
                return Ok(false);
            }
        }

        // Check API key budget (if different from user)
        if let Some(key_id) = api_key_id {
            if Some(key_id.to_string()) != user_id.map(|u| u.to_string())
                && !self
                    .check_entity_budget(
                        BudgetEntityType::User, // API keys inherit user budgets
                        key_id.to_string(),
                        estimated_cost,
                    )
                    .await?
            {
                return Ok(false);
            }
        }

        // Check global budget
        self.check_entity_budget(
            BudgetEntityType::Global,
            "global".to_string(),
            estimated_cost,
        )
        .await
    }

    /// Check budget for specific entity
    async fn check_entity_budget(
        &self,
        entity_type: BudgetEntityType,
        entity_id: String,
        estimated_cost: f64,
    ) -> Result<bool> {
        let budget_key = format!("{:?}:{}", entity_type, entity_id);

        // Check cache first
        {
            let cache = self.budget_cache.read().await;
            if let Some(status) = cache.get(&budget_key) {
                // Use cache if less than 1 minute old
                if Utc::now() - status.last_updated < Duration::minutes(1) {
                    return Ok(
                        status.limit.current_usage + estimated_cost <= status.limit.limit_value
                    );
                }
            }
        }

        // Load budget from database
        let budgets = self.get_entity_budgets(&entity_type, &entity_id).await?;

        for budget in budgets {
            // Check if budget period is still valid
            if let Some(reset_at) = budget.reset_at {
                if Utc::now() > reset_at {
                    // Budget period expired, reset usage
                    self.reset_budget_usage(&budget).await?;
                    continue;
                }
            }

            // Check if adding estimated cost would exceed limit
            if budget.current_usage + estimated_cost > budget.limit_value {
                return Ok(false);
            }
        }

        Ok(true)
    }

    /// Update budget usage after successful request
    pub async fn update_usage(
        &self,
        user_id: Option<Uuid>,
        api_key_id: Option<Uuid>,
        actual_cost: f64,
    ) -> Result<()> {
        // Update user budget
        if let Some(uid) = user_id {
            self.increment_entity_usage(BudgetEntityType::User, uid.to_string(), actual_cost)
                .await?;
        }

        // Update API key budget
        if let Some(key_id) = api_key_id {
            self.increment_entity_usage(
                BudgetEntityType::User, // API keys use user budgets
                key_id.to_string(),
                actual_cost,
            )
            .await?;
        }

        // Update global budget
        self.increment_entity_usage(BudgetEntityType::Global, "global".to_string(), actual_cost)
            .await?;

        Ok(())
    }

    /// Increment usage for an entity
    async fn increment_entity_usage(
        &self,
        entity_type: BudgetEntityType,
        entity_id: String,
        cost: f64,
    ) -> Result<()> {
        let budgets = self.get_entity_budgets(&entity_type, &entity_id).await?;

        for mut budget in budgets {
            budget.current_usage += cost;

            // Update in database
            self.database
                .budgets()
                .update_usage(budget.id, budget.current_usage, Utc::now())
                .await?;

            // Update cache
            let budget_key = format!("{:?}:{}", entity_type, entity_id);
            let mut cache = self.budget_cache.write().await;
            cache.insert(
                budget_key,
                BudgetStatus {
                    limit: budget,
                    last_updated: Utc::now(),
                },
            );
        }

        Ok(())
    }

    /// Get budgets for an entity
    async fn get_entity_budgets(
        &self,
        entity_type: &BudgetEntityType,
        entity_id: &str,
    ) -> Result<Vec<BudgetLimit>> {
        let entity_type_str = format!("{:?}", entity_type);
        let budgets = self
            .database
            .budgets()
            .find_by_entity(&entity_type_str, entity_id)
            .await?;
        Ok(budgets)
    }

    /// Reset budget usage when period expires
    async fn reset_budget_usage(&self, budget: &BudgetLimit) -> Result<()> {
        let new_reset_at = self.get_next_reset_time(budget.limit_type.clone());
        self.database
            .budgets()
            .reset_usage(budget.id, new_reset_at)
            .await?;

        // Clear cache for this budget
        let budget_key = format!("{:?}:{}", budget.entity_type, budget.entity_id);
        let mut cache = self.budget_cache.write().await;
        cache.remove(&budget_key);

        Ok(())
    }

    /// Get next reset time for budget period
    fn get_next_reset_time(&self, limit_type: BudgetLimitType) -> DateTime<Utc> {
        let now = Utc::now();
        match limit_type {
            BudgetLimitType::Daily => {
                // Reset at midnight UTC
                (now.date_naive() + Duration::days(1))
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
            }
            BudgetLimitType::Weekly => {
                // Reset on Monday at midnight UTC
                let days_until_monday = (7 - now.weekday().num_days_from_monday()) % 7;
                let next_monday = now.date_naive() + Duration::days(days_until_monday as i64);
                next_monday.and_hms_opt(0, 0, 0).unwrap().and_utc()
            }
            BudgetLimitType::Monthly => {
                // Reset on first day of next month
                let next_month = if now.month() == 12 {
                    now.date_naive()
                        .with_year(now.year() + 1)
                        .unwrap()
                        .with_month(1)
                        .unwrap()
                } else {
                    now.date_naive().with_month(now.month() + 1).unwrap()
                };
                next_month
                    .with_day(1)
                    .unwrap()
                    .and_hms_opt(0, 0, 0)
                    .unwrap()
                    .and_utc()
            }
            BudgetLimitType::Total => {
                // No reset for total budgets
                now + Duration::days(365) // Far future
            }
        }
    }

    /// Create new budget limit
    pub async fn create_budget(
        &self,
        entity_type: BudgetEntityType,
        entity_id: String,
        limit_type: BudgetLimitType,
        limit_value: f64,
    ) -> Result<BudgetLimit> {
        let budget = BudgetLimit {
            id: Uuid::new_v4(),
            entity_type,
            entity_id,
            limit_type: limit_type.clone(),
            limit_value,
            current_usage: 0.0,
            reset_at: Some(self.get_next_reset_time(limit_type)),
            created_at: Utc::now(),
        };

        // Store in database
        let created_budget = self.database.budgets().create(budget).await?;

        Ok(created_budget)
    }

    /// Get budget status for entity
    pub async fn get_budget_status(
        &self,
        user_id: Option<Uuid>,
        _api_key_id: Option<Uuid>,
    ) -> Result<Vec<BudgetLimit>> {
        let mut budgets = Vec::new();

        // Get user budgets
        if let Some(uid) = user_id {
            let user_budgets = self
                .get_entity_budgets(&BudgetEntityType::User, &uid.to_string())
                .await?;
            budgets.extend(user_budgets);
        }

        // Get global budgets
        let global_budgets = self
            .get_entity_budgets(&BudgetEntityType::Global, "global")
            .await?;
        budgets.extend(global_budgets);

        Ok(budgets)
    }

    /// Check if any budget is close to limit (for warnings)
    pub async fn check_budget_warnings(
        &self,
        user_id: Option<Uuid>,
        threshold_percent: f64, // e.g., 0.8 for 80%
    ) -> Result<Vec<BudgetLimit>> {
        let budgets = self.get_budget_status(user_id, None).await?;

        Ok(budgets
            .into_iter()
            .filter(|budget| budget.current_usage / budget.limit_value >= threshold_percent)
            .collect())
    }
}
