//! Plugin hook definitions and lifecycle events

use super::PluginContext;

/// Plugin hook types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum PluginHook {
    /// Called when request is received, before any processing
    /// Can modify request or abort early
    OnRequest,

    /// Called before authentication
    /// Can implement custom auth logic
    OnAuth,

    /// Called before routing decision
    /// Can influence which deployment is selected
    OnRoute,

    /// Called before cache lookup
    /// Can modify cache key or bypass cache
    OnCacheCheck,

    /// Called on cache hit, before returning cached response
    /// Can modify or invalidate cached response
    OnCacheHit,

    /// Called before budget check
    /// Can modify budget limits or bypass check
    OnBudgetCheck,

    /// Called before executing request to provider
    /// Last chance to modify request
    OnProviderRequest,

    /// Called after receiving response from provider
    /// Can modify response before caching
    OnProviderResponse,

    /// Called before calculating cost
    /// Can modify token counts or pricing
    OnCostCalculate,

    /// Called before storing response in cache
    /// Can modify what gets cached or prevent caching
    OnCacheStore,

    /// Called before updating budget usage
    /// Can modify cost that gets recorded
    OnBudgetUpdate,

    /// Called before logging request
    /// Can add metadata or prevent logging
    OnLog,

    /// Called before triggering webhooks
    /// Can modify webhook data or prevent webhook
    OnWebhook,

    /// Called before returning response to client
    /// Final chance to modify response
    OnResponse,

    /// Called when error occurs
    /// Can handle error, retry, or fallback
    OnError,

    /// Called after request completes (success or error)
    /// For cleanup or analytics
    OnComplete,
}

impl PluginHook {
    /// Get hook name as string
    pub fn name(&self) -> &'static str {
        match self {
            PluginHook::OnRequest => "on_request",
            PluginHook::OnAuth => "on_auth",
            PluginHook::OnRoute => "on_route",
            PluginHook::OnCacheCheck => "on_cache_check",
            PluginHook::OnCacheHit => "on_cache_hit",
            PluginHook::OnBudgetCheck => "on_budget_check",
            PluginHook::OnProviderRequest => "on_provider_request",
            PluginHook::OnProviderResponse => "on_provider_response",
            PluginHook::OnCostCalculate => "on_cost_calculate",
            PluginHook::OnCacheStore => "on_cache_store",
            PluginHook::OnBudgetUpdate => "on_budget_update",
            PluginHook::OnLog => "on_log",
            PluginHook::OnWebhook => "on_webhook",
            PluginHook::OnResponse => "on_response",
            PluginHook::OnError => "on_error",
            PluginHook::OnComplete => "on_complete",
        }
    }

    /// Get all available hooks
    pub fn all() -> Vec<PluginHook> {
        vec![
            PluginHook::OnRequest,
            PluginHook::OnAuth,
            PluginHook::OnRoute,
            PluginHook::OnCacheCheck,
            PluginHook::OnCacheHit,
            PluginHook::OnBudgetCheck,
            PluginHook::OnProviderRequest,
            PluginHook::OnProviderResponse,
            PluginHook::OnCostCalculate,
            PluginHook::OnCacheStore,
            PluginHook::OnBudgetUpdate,
            PluginHook::OnLog,
            PluginHook::OnWebhook,
            PluginHook::OnResponse,
            PluginHook::OnError,
            PluginHook::OnComplete,
        ]
    }

    /// Get description of what this hook does
    pub fn description(&self) -> &'static str {
        match self {
            PluginHook::OnRequest => "Called when request is received, before any processing",
            PluginHook::OnAuth => "Called before authentication, can implement custom auth",
            PluginHook::OnRoute => {
                "Called before routing decision, can influence deployment selection"
            }
            PluginHook::OnCacheCheck => "Called before cache lookup, can modify cache key",
            PluginHook::OnCacheHit => "Called on cache hit, can validate or modify cached response",
            PluginHook::OnBudgetCheck => "Called before budget check, can modify limits",
            PluginHook::OnProviderRequest => "Called before executing provider request",
            PluginHook::OnProviderResponse => "Called after provider response received",
            PluginHook::OnCostCalculate => "Called before cost calculation, can modify pricing",
            PluginHook::OnCacheStore => "Called before caching response",
            PluginHook::OnBudgetUpdate => "Called before updating budget usage",
            PluginHook::OnLog => "Called before logging request",
            PluginHook::OnWebhook => "Called before triggering webhooks",
            PluginHook::OnResponse => "Called before returning response to client",
            PluginHook::OnError => "Called when error occurs, can handle or retry",
            PluginHook::OnComplete => "Called after request completes, for cleanup",
        }
    }
}

/// Result of plugin hook execution
#[derive(Debug, Clone)]
pub enum HookResult {
    /// Continue with original or modified context
    Continue(PluginContext),

    /// Context was modified by plugin
    Modified(PluginContext),

    /// Abort request with reason
    Abort(String),
}

impl HookResult {
    /// Get context if result is Continue or Modified
    pub fn context(self) -> Option<PluginContext> {
        match self {
            HookResult::Continue(ctx) | HookResult::Modified(ctx) => Some(ctx),
            HookResult::Abort(_) => None,
        }
    }

    /// Check if result is abort
    pub fn is_abort(&self) -> bool {
        matches!(self, HookResult::Abort(_))
    }

    /// Get abort reason if applicable
    pub fn abort_reason(&self) -> Option<&str> {
        match self {
            HookResult::Abort(reason) => Some(reason),
            _ => None,
        }
    }
}
