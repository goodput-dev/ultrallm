//! Pipeline stages for request processing
//!
//! Each stage handles a specific concern in the request lifecycle.

mod auth;
mod authorization;
mod budget;
mod cache;
mod callbacks;
mod cost;
mod guardrails;
mod logging;
mod provider;
mod routing;
mod webhook;

pub use auth::AuthStage;
pub use authorization::AuthorizationStage;
pub use budget::{BudgetCheckStage, BudgetUpdateStage};
pub use cache::{CacheReadStage, CacheWriteStage};
pub use callbacks::{CallbackEndStage, CallbackStartStage};
pub use cost::CostCalculateStage;
pub use guardrails::{InputGuardrailStage, OutputGuardrailStage};
pub use logging::LoggingStage;
pub use provider::ProviderExecuteStage;
pub use routing::{
    add_route_headers, resolve_auto_route, route_headers, AutoRouteStage, ROUTE_HEADER,
    ROUTE_METHOD_HEADER, ROUTE_SCORE_HEADER,
};
pub use webhook::WebhookStage;
