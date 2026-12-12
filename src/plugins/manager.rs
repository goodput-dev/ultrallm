//! Plugin manager for loading and executing Rhai plugins

use super::api::{PluginCache, PluginMetrics};
use super::{HookResult, Plugin, PluginConfig, PluginContext, PluginHook};
use anyhow::{Context as AnyhowContext, Result};
use rhai::{Dynamic, Engine, Scope, AST};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Plugin manager handles loading, caching, and executing plugins
pub struct PluginManager {
    /// Loaded plugins by name
    plugins: Arc<RwLock<HashMap<String, Plugin>>>,

    /// Compiled ASTs (cached for performance)
    asts: Arc<RwLock<HashMap<String, AST>>>,

    /// Rhai engine (shared across all plugins)
    engine: Arc<Engine>,

    /// Plugin cache (shared across all plugins)
    cache: Arc<PluginCache>,

    /// Plugin metrics (shared across all plugins)
    metrics: Arc<PluginMetrics>,
}

impl PluginManager {
    /// Create a new plugin manager
    pub fn new() -> Self {
        Self::with_http_client(None)
    }

    /// Create a new plugin manager with optional HTTP client for plugin HTTP API
    pub fn with_http_client(http_client: Option<Arc<reqwest::Client>>) -> Self {
        let mut engine = Engine::new();

        // Configure engine for safe execution
        engine.set_max_expr_depths(128, 128); // Prevent stack overflow
        engine.set_max_operations(100_000); // Prevent infinite loops
        engine.set_max_string_size(1_000_000); // Limit string size
        engine.set_max_array_size(10_000); // Limit array size
        engine.set_max_map_size(10_000); // Limit map size

        // Register core API functions
        super::api::register_api(&mut engine);

        // Register HTTP API if client provided
        if let Some(client) = http_client {
            super::api::register_http_api(&mut engine, client);
        }

        // Create shared cache and metrics
        let cache = Arc::new(PluginCache::new());
        let metrics = Arc::new(PluginMetrics::new());

        // Register Cache API
        super::api::register_cache_api(&mut engine, cache.clone());

        // Register Metrics API
        super::api::register_metrics_api(&mut engine, metrics.clone());

        // Register Secrets API
        super::api::register_secrets_api(&mut engine);

        Self {
            plugins: Arc::new(RwLock::new(HashMap::new())),
            asts: Arc::new(RwLock::new(HashMap::new())),
            engine: Arc::new(engine),
            cache,
            metrics,
        }
    }

    /// Get plugin metrics
    pub async fn get_metrics(&self) -> serde_json::Value {
        self.metrics.get_all().await
    }

    /// Load a plugin from configuration
    pub async fn load_plugin(&self, config: PluginConfig) -> Result<()> {
        let plugin_name = config.metadata.name.clone();

        tracing::info!("Loading plugin: {}", plugin_name);

        // Load plugin source
        let plugin = Plugin::load(config)
            .with_context(|| format!("Failed to load plugin: {}", plugin_name))?;

        // Compile AST for faster execution
        let ast = self
            .engine
            .compile(&plugin.source)
            .with_context(|| format!("Failed to compile plugin: {}", plugin_name))?;

        // Validate plugin has required functions
        self.validate_plugin(&ast, &plugin)?;

        // Store plugin and AST
        {
            let mut plugins = self.plugins.write().await;
            plugins.insert(plugin_name.clone(), plugin);
        }

        {
            let mut asts = self.asts.write().await;
            asts.insert(plugin_name.clone(), ast);
        }

        tracing::info!("Successfully loaded plugin: {}", plugin_name);
        Ok(())
    }

    /// Load multiple plugins from directory
    pub async fn load_plugins_from_dir(&self, dir: &std::path::Path) -> Result<()> {
        if !dir.exists() {
            tracing::warn!("Plugin directory does not exist: {}", dir.display());
            return Ok(());
        }

        let mut entries = tokio::fs::read_dir(dir).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();

            // Only process .rhai files
            if path.extension().and_then(|s| s.to_str()) != Some("rhai") {
                continue;
            }

            // Try to load plugin metadata from companion .toml file
            let metadata_path = path.with_extension("toml");
            let config = if metadata_path.exists() {
                let metadata_content = tokio::fs::read_to_string(&metadata_path).await?;
                toml::from_str::<PluginConfig>(&metadata_content)?
            } else {
                // Create default config
                PluginConfig {
                    path: path.clone(),
                    metadata: super::PluginMetadata {
                        name: path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        ..Default::default()
                    },
                    config: serde_json::Value::Null,
                }
            };

            if let Err(e) = self.load_plugin(config).await {
                tracing::error!("Failed to load plugin from {:?}: {}", path, e);
            }
        }

        Ok(())
    }

    /// Execute a plugin hook
    pub async fn execute_hook(
        &self,
        hook: PluginHook,
        context: PluginContext,
    ) -> Result<HookResult> {
        let hook_name = hook.name();

        // Get all plugins that implement this hook, sorted by priority
        let mut plugin_order: Vec<(String, i32)> = {
            let plugins = self.plugins.read().await;
            plugins
                .iter()
                .filter(|(_, plugin)| plugin.metadata.enabled && plugin.has_hook(hook_name))
                .map(|(name, plugin)| (name.clone(), plugin.metadata.priority))
                .collect()
        };

        // Sort by priority (descending)
        plugin_order.sort_by_key(|p| std::cmp::Reverse(p.1));

        if plugin_order.is_empty() {
            // No plugins for this hook, return original context
            return Ok(HookResult::Continue(context));
        }

        let mut current_context = context;

        // Execute each plugin in priority order
        for (plugin_name, _) in plugin_order {
            match self
                .execute_plugin_hook(&plugin_name, hook_name, current_context.clone())
                .await
            {
                Ok(HookResult::Continue(ctx)) => {
                    current_context = ctx;
                }
                Ok(HookResult::Modified(ctx)) => {
                    tracing::debug!("Plugin {} modified context", plugin_name);
                    current_context = ctx;
                }
                Ok(HookResult::Abort(reason)) => {
                    tracing::warn!("Plugin {} aborted request: {}", plugin_name, reason);
                    return Ok(HookResult::Abort(reason));
                }
                Err(e) => {
                    tracing::error!("Plugin {} failed: {}", plugin_name, e);
                    // Continue with other plugins unless it's critical
                    // Could add config option to halt on plugin error
                }
            }
        }

        Ok(HookResult::Continue(current_context))
    }

    /// Execute a specific plugin hook
    async fn execute_plugin_hook(
        &self,
        plugin_name: &str,
        hook_name: &str,
        context: PluginContext,
    ) -> Result<HookResult> {
        // Get plugin config
        let plugin_config = {
            let plugins = self.plugins.read().await;
            plugins
                .get(plugin_name)
                .ok_or_else(|| anyhow::anyhow!("Plugin not found: {}", plugin_name))?
                .config
                .clone()
        };

        // Get compiled AST
        let ast = {
            let asts = self.asts.read().await;
            asts.get(plugin_name)
                .ok_or_else(|| anyhow::anyhow!("Plugin AST not found: {}", plugin_name))?
                .clone()
        };

        // Create execution scope with context
        let mut scope = Scope::new();

        // Convert context to Dynamic
        let context_map = serde_json::to_value(&context)?;
        let dynamic_context = rhai::serde::to_dynamic(context_map)?;
        scope.push("context", dynamic_context);
        scope.push("config", rhai::serde::to_dynamic(plugin_config)?);

        // Call the hook function
        let context_value = scope.get_value::<Dynamic>("context").unwrap();
        let result: Dynamic = self
            .engine
            .call_fn(&mut scope, &ast, hook_name, (context_value,))
            .with_context(|| {
                format!(
                    "Failed to execute hook {} in plugin {}",
                    hook_name, plugin_name
                )
            })?;

        // Parse result
        if result.is::<()>() {
            // Null/void return means continue with original context
            Ok(HookResult::Continue(context))
        } else if let Some(abort_msg) = result.clone().try_cast::<String>() {
            if abort_msg.starts_with("ABORT:") {
                Ok(HookResult::Abort(
                    abort_msg.trim_start_matches("ABORT:").to_string(),
                ))
            } else {
                // String return is treated as abort message
                Ok(HookResult::Abort(abort_msg))
            }
        } else {
            // Try to convert result back to PluginContext
            let json_value = rhai::serde::from_dynamic::<serde_json::Value>(&result)?;
            let modified_context = serde_json::from_value::<PluginContext>(json_value)?;
            Ok(HookResult::Modified(modified_context))
        }
    }

    /// Validate plugin has proper structure
    fn validate_plugin(&self, ast: &AST, plugin: &Plugin) -> Result<()> {
        // Check that declared hooks are actually implemented
        for hook_name in &plugin.metadata.hooks {
            if !ast.iter_functions().any(|f| f.name == hook_name) {
                anyhow::bail!(
                    "Plugin declares hook '{}' but doesn't implement it",
                    hook_name
                );
            }
        }

        Ok(())
    }

    /// Reload a specific plugin
    pub async fn reload_plugin(&self, plugin_name: &str) -> Result<()> {
        let config = {
            let plugins = self.plugins.read().await;
            let plugin = plugins
                .get(plugin_name)
                .ok_or_else(|| anyhow::anyhow!("Plugin not found: {}", plugin_name))?;

            // Reconstruct config from current plugin
            PluginConfig {
                path: std::path::PathBuf::from(format!("plugins/{}.rhai", plugin_name)),
                metadata: plugin.metadata.clone(),
                config: plugin.config.clone(),
            }
        };

        // Unload old version
        {
            let mut plugins = self.plugins.write().await;
            plugins.remove(plugin_name);
        }
        {
            let mut asts = self.asts.write().await;
            asts.remove(plugin_name);
        }

        // Load new version
        self.load_plugin(config).await
    }

    /// Get list of loaded plugins
    pub async fn list_plugins(&self) -> Vec<super::PluginMetadata> {
        let plugins = self.plugins.read().await;
        plugins.values().map(|p| p.metadata.clone()).collect()
    }

    /// Enable or disable a plugin
    pub async fn set_plugin_enabled(&self, plugin_name: &str, enabled: bool) -> Result<()> {
        let mut plugins = self.plugins.write().await;
        let plugin = plugins
            .get_mut(plugin_name)
            .ok_or_else(|| anyhow::anyhow!("Plugin not found: {}", plugin_name))?;

        plugin.metadata.enabled = enabled;
        tracing::info!(
            "Plugin {} {}",
            plugin_name,
            if enabled { "enabled" } else { "disabled" }
        );
        Ok(())
    }
}

impl Default for PluginManager {
    fn default() -> Self {
        Self::new()
    }
}
