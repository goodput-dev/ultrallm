//! Rhai-based plugin system for UltraLLM
//!
//! This module provides a safe, embeddable plugin system that allows extending
//! the proxy's functionality without recompilation.
#![allow(dead_code)]
//!
//! ## Plugin Capabilities
//!
//! Plugins can hook into various points in the request lifecycle:
//! - **on_request**: Modify incoming requests before processing
//! - **on_route**: Custom routing decisions
//! - **on_response**: Modify responses before returning to client
//! - **on_error**: Handle errors and potentially retry
//! - **on_cache_check**: Custom cache lookup logic
//! - **on_budget_check**: Custom budget enforcement
//! - **on_cost_calculate**: Modify cost calculations
//! - **on_webhook**: React to webhook events
//!
//! ## Example Plugin
//!
//! ```rhai
//! // plugins/request_logger.rhai
//!
//! fn on_request(context) {
//!     let model = context.request.model;
//!     let user_id = context.user_id;
//!
//!     print(`Request from user ${user_id} for model ${model}`);
//!
//!     // Return modified context or null to continue
//!     context
//! }
//! ```

pub mod api;
pub mod context;
pub mod hooks;
pub mod manager;

pub use api::{PluginCache, PluginMetrics};
pub use context::PluginContext;
pub use hooks::{HookResult, PluginHook};
pub use manager::PluginManager;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Plugin metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginMetadata {
    /// Plugin name
    pub name: String,

    /// Plugin version
    pub version: String,

    /// Plugin description
    pub description: Option<String>,

    /// Plugin author
    pub author: Option<String>,

    /// Hooks this plugin implements
    pub hooks: Vec<String>,

    /// Plugin priority (higher = runs first)
    pub priority: i32,

    /// Whether plugin is enabled
    pub enabled: bool,
}

impl Default for PluginMetadata {
    fn default() -> Self {
        Self {
            name: "unknown".to_string(),
            version: "0.1.0".to_string(),
            description: None,
            author: None,
            hooks: vec![],
            priority: 0,
            enabled: true,
        }
    }
}

/// Plugin configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginConfig {
    /// Path to plugin file (.rhai)
    pub path: PathBuf,

    /// Plugin metadata
    #[serde(flatten)]
    pub metadata: PluginMetadata,

    /// Plugin-specific configuration
    #[serde(default)]
    pub config: serde_json::Value,
}

/// A loaded plugin instance
#[derive(Debug, Clone)]
pub struct Plugin {
    /// Plugin metadata
    pub metadata: PluginMetadata,

    /// Plugin source code
    pub source: String,

    /// Plugin-specific configuration
    pub config: serde_json::Value,
}

impl Plugin {
    /// Load a plugin from file
    pub fn load(config: PluginConfig) -> Result<Self> {
        let source = std::fs::read_to_string(&config.path)?;

        Ok(Self {
            metadata: config.metadata,
            source,
            config: config.config,
        })
    }

    /// Check if plugin implements a specific hook
    pub fn has_hook(&self, hook_name: &str) -> bool {
        self.metadata.hooks.contains(&hook_name.to_string())
    }
}
