//! Server initialization — database, auth, metrics, cost services, plugins, callbacks, cache

use anyhow::{Context, Result};
use std::sync::Arc;

use super::*;
impl ProxyServer {
    /// Create a new proxy server instance
    pub async fn new(config: ProxyConfig) -> Result<Self> {
        crate::proxy::routes::health::mark_started();
        let config = Arc::new(config);

        // Get resolved configs using accessor methods
        let db_config = config.database();
        let auth_config = config.auth();

        // Initialize database with pool configuration
        let database =
            DatabaseAdapterFactory::create(&db_config.url, db_config.pool.as_ref()).await?;
        database.initialize().await?;
        let database: Arc<dyn DatabaseAdapter> = Arc::from(database);

        // Initialize authentication service.
        // Master key comes from the resolved config (which already incorporates
        // general_settings.master_key for LiteLLM compatibility and the
        // MASTER_KEY / LITELLM_MASTER_KEY env vars, with weak-secret validation),
        // falling back to the legacy ULTRALLM_MASTER_KEY env var.
        let master_key = auth_config
            .master_key
            .clone()
            .or_else(|| std::env::var("ULTRALLM_MASTER_KEY").ok());
        let api_key_secret = std::env::var("ULTRALLM_API_KEY_SECRET").ok();

        let auth_service = Arc::new(AuthService::new(
            auth_config.jwt_secret.clone(),
            api_key_secret,
            auth_config.token_expiry.unwrap_or(3600),
            master_key,
            database.clone(),
        )?);

        // Initialize metrics service
        let metrics_service =
            Arc::new(MetricsService::new(config.metrics.clone(), database.clone()).await?);

        // Initialize cost service
        let cost_service = Arc::new(CostService::new(database.clone(), config.clone()).await?);

        // Initialize rate limiter
        let rate_limiter = RateLimiter::new();

        // Initialize webhook manager
        let webhook_manager = Arc::new(WebhookManager::new());

        // Initialize router with routing settings
        let router_settings = config
            .router_settings
            .clone()
            .unwrap_or_else(|| RouterSettings {
                routing_strategy: Some("simple-shuffle".to_string()),
                ..Default::default()
            });

        let router = Arc::new(ModelRouter::new(
            config.model_list.clone(),
            router_settings,
            Some(cost_service.clone()),
        ));

        // Semantic auto-routers embed through the router, with its retries and fallbacks.
        let auto_routers = {
            let router = router.clone();
            Arc::new(
                crate::proxy::router::AutoRouters::from_model_list(&config.model_list, |model| {
                    Arc::new(crate::proxy::cache::semantic_store::RouterEmbedder::new(
                        router.clone(),
                        model.to_string(),
                    ))
                })
                .context("invalid auto-router (`auto_router/...`) configuration")?,
            )
        };
        for alias in auto_routers.aliases() {
            let auto = auto_routers.get(alias).expect("listed");
            for model in auto.target_models() {
                if !router.has_model(&model) {
                    tracing::warn!(
                        "Auto-router '{alias}' sends to '{model}', which is not in model_list"
                    );
                }
            }
        }

        // Initialize plugin manager
        let plugin_manager = Arc::new(plugins::PluginManager::new());

        // Load plugins if enabled (using accessor method)
        if let Some(plugins_config) = config.plugins() {
            if plugins_config.enabled {
                tracing::info!("Plugin system enabled");

                // Load from directory if specified
                if let Some(dir) = &plugins_config.directory {
                    let plugin_dir = std::path::Path::new(dir);
                    if let Err(e) = plugin_manager.load_plugins_from_dir(plugin_dir).await {
                        tracing::warn!("Failed to load plugins from directory: {}", e);
                    }
                }

                // Load explicit plugins if specified
                if let Some(plugins) = &plugins_config.plugins {
                    for plugin_config in plugins {
                        if let Err(e) = plugin_manager.load_plugin(plugin_config.clone()).await {
                            tracing::error!(
                                "Failed to load plugin {:?}: {}",
                                plugin_config.path,
                                e
                            );
                        }
                    }
                }

                let loaded_plugins = plugin_manager.list_plugins().await;
                tracing::info!("Loaded {} plugin(s)", loaded_plugins.len());
                for plugin in loaded_plugins {
                    tracing::info!(
                        "  - {} v{} ({})",
                        plugin.name,
                        plugin.version,
                        if plugin.enabled {
                            "enabled"
                        } else {
                            "disabled"
                        }
                    );
                }
            }
        }

        // Initialize feedback service
        let feedback_repository = database.feedback_repository();
        let feedback_service = Arc::new(FeedbackService::new(feedback_repository));

        // Guardrails come only from the `guardrails:` config; none run by default.
        let guardrail_manager = Arc::new(
            GuardrailManager::from_configs(config.guardrails.as_deref().unwrap_or(&[]))
                .context("invalid `guardrails` configuration")?,
        );
        if !guardrail_manager.is_empty() {
            tracing::info!(
                "Guardrails configured: {}",
                guardrail_manager
                    .list()
                    .iter()
                    .map(|g| g.guardrail_name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }

        // Initialize callback manager from config
        let callback_manager = if let Some(callbacks) = &config.callbacks {
            let mut manager = CallbackManager::new();

            // Add Langfuse callback if configured
            if let Some(langfuse) = &callbacks.langfuse {
                if langfuse.enabled {
                    if let (Some(public_key), Some(secret_key)) =
                        (&langfuse.public_key, &langfuse.secret_key)
                    {
                        let callback = LangfuseCallback::new(
                            public_key.clone(),
                            secret_key.clone(),
                            langfuse.host.clone(),
                            langfuse.batch_size.unwrap_or(100),
                            langfuse.flush_interval_ms.unwrap_or(5000),
                        );
                        manager.add_provider(Arc::new(callback));
                        tracing::info!("Langfuse callback initialized");
                    } else {
                        tracing::warn!("Langfuse enabled but missing public_key or secret_key");
                    }
                }
            }

            // Add Datadog callback if configured
            if let Some(datadog) = &callbacks.datadog {
                if datadog.enabled {
                    if let Some(api_key) = &datadog.api_key {
                        let callback = DatadogCallback::new(
                            api_key.clone(),
                            datadog.site.clone(),
                            datadog.service_name.clone(),
                            datadog.env.clone(),
                            datadog.batch_size,
                        );
                        manager.add_provider(Arc::new(callback));
                        tracing::info!("Datadog callback initialized");
                    } else {
                        tracing::warn!("Datadog enabled but missing api_key");
                    }
                }
            }

            // Add Sentry callback if configured
            if let Some(sentry) = &callbacks.sentry {
                if sentry.enabled {
                    if let Some(dsn) = &sentry.dsn {
                        match SentryCallback::new(
                            dsn.clone(),
                            sentry.environment.clone(),
                            sentry.release.clone(),
                            sentry.sample_rate,
                        ) {
                            Ok(callback) => {
                                manager.add_provider(Arc::new(callback));
                                tracing::info!("Sentry callback initialized");
                            }
                            Err(e) => {
                                tracing::warn!("Failed to initialize Sentry: {}", e);
                            }
                        }
                    } else {
                        tracing::warn!("Sentry enabled but missing dsn");
                    }
                }
            }

            if manager.has_providers() {
                Some(Arc::new(manager))
            } else {
                None
            }
        } else {
            None
        };

        // Initialize the response cache (shared across all requests). Invalid cache
        // settings or an unreachable backend stop startup rather than leaving the
        // server silently uncached.
        let cache_manager = match crate::proxy::cache::settings::resolve(&config)? {
            Some(settings) => {
                let type_name = settings.type_name.clone();
                let manager = CacheManager::from_settings(settings, router.clone())
                    .await
                    .map_err(|e| anyhow::anyhow!("cache ({type_name}) failed to start: {e:#}"))?;
                tracing::info!("Response cache ready: {type_name}");
                Some(Arc::new(manager))
            }
            None => None,
        };

        // Request-completed observability: LLM Prometheus metrics plus the
        // litellm_settings success/failure callbacks (otel, lmstore, langfuse).
        let observability = Arc::new(crate::proxy::observability::ObservabilityHub::from_config(
            &config,
            metrics_service.registry(),
            Some(database.clone()),
        ));

        Ok(Self {
            config,
            database,
            auth_service,
            metrics_service,
            cost_service,
            rate_limiter,
            webhook_manager,
            router,
            auto_routers,
            plugin_manager,
            feedback_service,
            guardrail_manager,
            callback_manager,
            cache_manager,
            observability,
        })
    }
}
