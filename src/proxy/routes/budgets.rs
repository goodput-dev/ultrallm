//! Budget management endpoints

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::admin::{PaginatedResponse, PaginationQuery};
use super::{ErrorResponse, SuccessResponse};
use crate::proxy::cost::{BudgetEntityType, BudgetLimit, BudgetLimitType};
use crate::proxy::server::AppState;

/// Budget response DTO matching UI expectations
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BudgetResponse {
    pub id: Uuid,
    pub name: String,
    pub limit_type: String, // "global" | "team" | "user" | "api_key"
    pub limit_amount: f64,
    pub current_spend: f64,
    pub period: String, // "daily" | "weekly" | "monthly" | "yearly" | "total"
    pub reset_at: Option<DateTime<Utc>>,
    pub is_active: bool,
    pub alert_threshold: Option<f64>,
    pub created_at: DateTime<Utc>,
}

impl From<BudgetLimit> for BudgetResponse {
    fn from(budget: BudgetLimit) -> Self {
        let limit_type = match budget.entity_type {
            BudgetEntityType::User => "user",
            BudgetEntityType::Team => "team",
            BudgetEntityType::Organization => "team", // Map to team for UI
            BudgetEntityType::Model => "global",      // Map to global for UI
            BudgetEntityType::Global => "global",
        };

        let period = match budget.limit_type {
            BudgetLimitType::Daily => "daily",
            BudgetLimitType::Weekly => "weekly",
            BudgetLimitType::Monthly => "monthly",
            BudgetLimitType::Total => "total",
        };

        // Generate a name from entity type and ID
        let name = match budget.entity_type {
            BudgetEntityType::Global => format!("Global {}", capitalize(period)),
            BudgetEntityType::User => format!(
                "User {}",
                &budget.entity_id[..8.min(budget.entity_id.len())]
            ),
            BudgetEntityType::Team => format!(
                "Team {}",
                &budget.entity_id[..8.min(budget.entity_id.len())]
            ),
            BudgetEntityType::Organization => {
                format!("Org {}", &budget.entity_id[..8.min(budget.entity_id.len())])
            }
            BudgetEntityType::Model => format!("Model {}", budget.entity_id),
        };

        Self {
            id: budget.id,
            name,
            limit_type: limit_type.to_string(),
            limit_amount: budget.limit_value,
            current_spend: budget.current_usage,
            period: period.to_string(),
            reset_at: budget.reset_at,
            is_active: true,             // Budgets are always active if they exist
            alert_threshold: Some(80.0), // Default 80% threshold
            created_at: budget.created_at,
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// Create budget request
#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateBudgetRequest {
    /// Human-readable name (optional, will be auto-generated if not provided)
    pub name: Option<String>,
    /// Entity type: "global", "team", "user", "api_key"
    pub limit_type: String,
    /// Entity ID (e.g., user UUID, team name) - required for non-global budgets
    pub entity_id: Option<String>,
    /// Budget limit in USD
    pub limit_amount: f64,
    /// Period: "daily", "weekly", "monthly", "total"
    pub period: String,
    /// Alert threshold percentage (0-100)
    pub alert_threshold: Option<f64>,
}

/// Update budget request
#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateBudgetRequest {
    pub name: Option<String>,
    pub limit_amount: Option<f64>,
    pub period: Option<String>,
    pub alert_threshold: Option<f64>,
    pub is_active: Option<bool>,
}

fn parse_entity_type(s: &str) -> Result<BudgetEntityType, String> {
    match s.to_lowercase().as_str() {
        "global" => Ok(BudgetEntityType::Global),
        "team" => Ok(BudgetEntityType::Team),
        "user" => Ok(BudgetEntityType::User),
        "api_key" => Ok(BudgetEntityType::User), // API keys use user entity type
        "organization" | "org" => Ok(BudgetEntityType::Organization),
        "model" => Ok(BudgetEntityType::Model),
        _ => Err(format!("Invalid limit_type: {}", s)),
    }
}

fn parse_limit_type(s: &str) -> Result<BudgetLimitType, String> {
    match s.to_lowercase().as_str() {
        "daily" => Ok(BudgetLimitType::Daily),
        "weekly" => Ok(BudgetLimitType::Weekly),
        "monthly" => Ok(BudgetLimitType::Monthly),
        "yearly" | "total" => Ok(BudgetLimitType::Total),
        _ => Err(format!("Invalid period: {}", s)),
    }
}

/// List all budgets
#[utoipa::path(
    get,
    path = "/admin/budgets",
    params(PaginationQuery),
    responses(
        (status = 200, description = "List of budgets", body = PaginatedResponse<BudgetResponse>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "admin"
)]
pub async fn list_budgets(
    State(state): State<AppState>,
    Query(query): Query<PaginationQuery>,
) -> impl IntoResponse {
    let (offset, limit) = query.get_offset_limit();
    let (page, per_page) = query.get_page_info(offset, limit);

    match state.database.budgets().list(offset, limit).await {
        Ok(budgets) => {
            let total = budgets.len() as i64; // Budget repo doesn't have count method yet
            let budget_responses: Vec<BudgetResponse> =
                budgets.into_iter().map(Into::into).collect();
            let response = PaginatedResponse::new(budget_responses, total, page, per_page);
            (StatusCode::OK, Json(response)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "list_budgets_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Create a new budget
#[utoipa::path(
    post,
    path = "/admin/budgets",
    request_body = CreateBudgetRequest,
    responses(
        (status = 201, description = "Budget created", body = BudgetResponse),
        (status = 400, description = "Invalid request", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "admin"
)]
pub async fn create_budget(
    State(state): State<AppState>,
    Json(request): Json<CreateBudgetRequest>,
) -> impl IntoResponse {
    // Parse entity type
    let entity_type = match parse_entity_type(&request.limit_type) {
        Ok(t) => t,
        Err(e) => {
            let error = ErrorResponse::new("invalid_limit_type", "BAD_REQUEST", e);
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    // Parse period/limit type
    let limit_type = match parse_limit_type(&request.period) {
        Ok(t) => t,
        Err(e) => {
            let error = ErrorResponse::new("invalid_period", "BAD_REQUEST", e);
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    // Determine entity ID
    let entity_id = match &entity_type {
        BudgetEntityType::Global => "global".to_string(),
        _ => match &request.entity_id {
            Some(id) => id.clone(),
            None => {
                let error = ErrorResponse::new(
                    "missing_entity_id",
                    "BAD_REQUEST",
                    "entity_id is required for non-global budgets",
                );
                return (StatusCode::BAD_REQUEST, Json(error)).into_response();
            }
        },
    };

    // Use budget manager to create budget
    match state
        .cost_service
        .budget_manager
        .create_budget(entity_type, entity_id, limit_type, request.limit_amount)
        .await
    {
        Ok(budget) => {
            let response: BudgetResponse = budget.into();
            (StatusCode::CREATED, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "create_budget_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get budget by ID
#[utoipa::path(
    get,
    path = "/admin/budgets/{budget_id}",
    params(
        ("budget_id" = Uuid, Path, description = "Budget ID")
    ),
    responses(
        (status = 200, description = "Budget found", body = BudgetResponse),
        (status = 404, description = "Budget not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "admin"
)]
pub async fn get_budget(
    State(state): State<AppState>,
    Path(budget_id): Path<Uuid>,
) -> impl IntoResponse {
    match state.database.budgets().find_by_id(budget_id).await {
        Ok(Some(budget)) => {
            let response: BudgetResponse = budget.into();
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Ok(None) => {
            let error = ErrorResponse::new("budget_not_found", "NOT_FOUND", "Budget not found");
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "get_budget_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Update budget
#[utoipa::path(
    put,
    path = "/admin/budgets/{budget_id}",
    params(
        ("budget_id" = Uuid, Path, description = "Budget ID")
    ),
    request_body = UpdateBudgetRequest,
    responses(
        (status = 200, description = "Budget updated", body = BudgetResponse),
        (status = 404, description = "Budget not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "admin"
)]
pub async fn update_budget(
    State(state): State<AppState>,
    Path(budget_id): Path<Uuid>,
    Json(request): Json<UpdateBudgetRequest>,
) -> impl IntoResponse {
    // First get the existing budget
    let existing = match state.database.budgets().find_by_id(budget_id).await {
        Ok(Some(budget)) => budget,
        Ok(None) => {
            let error = ErrorResponse::new("budget_not_found", "NOT_FOUND", "Budget not found");
            return (StatusCode::NOT_FOUND, Json(error)).into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "get_budget_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
    };

    // For now, we can only update the limit_amount via updating the budget
    // A full update would require recreating the budget with new parameters
    // We'll update the usage to trigger a refresh and return the budget as-is with new limit

    // If limit_amount changed, we need to delete and recreate (simplified approach)
    if let Some(new_limit) = request.limit_amount {
        // Delete old budget
        if let Err(err) = state.database.budgets().delete(budget_id).await {
            let error = ErrorResponse::new(
                "update_budget_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }

        // Parse new period if provided
        let limit_type = if let Some(period) = &request.period {
            match parse_limit_type(period) {
                Ok(t) => t,
                Err(e) => {
                    let error = ErrorResponse::new("invalid_period", "BAD_REQUEST", e);
                    return (StatusCode::BAD_REQUEST, Json(error)).into_response();
                }
            }
        } else {
            existing.limit_type
        };

        // Create new budget with updated values
        match state
            .cost_service
            .budget_manager
            .create_budget(
                existing.entity_type,
                existing.entity_id,
                limit_type,
                new_limit,
            )
            .await
        {
            Ok(budget) => {
                let response: BudgetResponse = budget.into();
                (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "update_budget_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
            }
        }
    } else {
        // No changes, return existing
        let response: BudgetResponse = existing.into();
        (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
    }
}

/// Delete budget
#[utoipa::path(
    delete,
    path = "/admin/budgets/{budget_id}",
    params(
        ("budget_id" = Uuid, Path, description = "Budget ID")
    ),
    responses(
        (status = 200, description = "Budget deleted"),
        (status = 404, description = "Budget not found", body = ErrorResponse),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "admin"
)]
pub async fn delete_budget(
    State(state): State<AppState>,
    Path(budget_id): Path<Uuid>,
) -> impl IntoResponse {
    // Check if budget exists first
    match state.database.budgets().find_by_id(budget_id).await {
        Ok(None) => {
            let error = ErrorResponse::new("budget_not_found", "NOT_FOUND", "Budget not found");
            return (StatusCode::NOT_FOUND, Json(error)).into_response();
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "delete_budget_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
        }
        _ => {}
    }

    match state.database.budgets().delete(budget_id).await {
        Ok(_) => {
            let response = serde_json::json!({"message": "Budget deleted successfully"});
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "delete_budget_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get budget status for current user
#[utoipa::path(
    get,
    path = "/admin/budgets/status",
    responses(
        (status = 200, description = "Budget status", body = Vec<BudgetResponse>),
        (status = 500, description = "Internal server error", body = ErrorResponse)
    ),
    security(("bearer_auth" = [])),
    tag = "admin"
)]
pub async fn get_budget_status(State(state): State<AppState>) -> impl IntoResponse {
    // Get all budgets (global + any warnings)
    match state.cost_service.get_budget_status(None, None).await {
        Ok(budgets) => {
            let responses: Vec<BudgetResponse> = budgets.into_iter().map(Into::into).collect();
            (StatusCode::OK, Json(SuccessResponse::new(responses))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "get_budget_status_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}
