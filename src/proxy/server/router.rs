//! Axum router construction — route registration, middleware stack, CORS, OpenAPI

use axum::{
    extract::DefaultBodyLimit,
    http::{header, Method},
    middleware,
    routing::{get, post},
    Router,
};
use tower::ServiceBuilder;
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use utoipa::OpenApi;
use utoipa_redoc::{Redoc, Servable};
use utoipa_swagger_ui::SwaggerUi;

use super::super::middleware::{
    admin_guard_middleware, auth_middleware, authenticated_guard_middleware,
    correlation_id_middleware, metrics_guard_middleware, metrics_middleware, rate_limit_middleware,
    route_permission_middleware, security_headers_middleware,
};
use super::super::routes;
use super::{AppState, CoreServices, ExtensionServices, ProxyServer, RoutingServices};

impl ProxyServer {
    pub fn create_router(&self) -> Router {
        let core = CoreServices {
            database: self.database.clone(),
            auth_service: self.auth_service.clone(),
            metrics_service: self.metrics_service.clone(),
            cost_service: self.cost_service.clone(),
        };
        let routing = RoutingServices {
            router: self.router.clone(),
            rate_limiter: self.rate_limiter.clone(),
        };
        let extensions = ExtensionServices {
            #[cfg(feature = "plugins")]
            plugin_manager: self.plugin_manager.clone(),
            feedback_service: self.feedback_service.clone(),
            guardrail_manager: self.guardrail_manager.clone(),
            webhook_manager: self.webhook_manager.clone(),
            callback_manager: self.callback_manager.clone(),
            cache_manager: self.cache_manager.clone(),
        };
        // Tamper-evident audit lineage (ROADMAP W1): enterprise + valid license only.
        // `create_router` is called once at startup, so the single-writer actor is
        // started exactly once here.
        #[cfg(feature = "enterprise")]
        let audit_sink: Option<std::sync::Arc<dyn crate::proxy::audit::AuditSink>> = {
            if crate::enterprise::licensed_for("audit") {
                let key_path = std::env::var("ULTRALLM_AUDIT_SIGNING_KEY_FILE").ok();
                match crate::enterprise::audit::load_or_generate_key(key_path.as_deref()) {
                    Ok(key) => {
                        let sink = crate::enterprise::audit::SignedAuditSink::start(
                            self.database.clone(),
                            key,
                        );
                        tracing::info!(signing_key_id = %sink.key_id(), "Audit lineage enabled");
                        Some(std::sync::Arc::new(sink)
                            as std::sync::Arc<dyn crate::proxy::audit::AuditSink>)
                    }
                    Err(e) => {
                        tracing::error!("Audit lineage disabled — signing key error: {e}");
                        None
                    }
                }
            } else {
                tracing::warn!(
                    "Audit lineage requires a valid enterprise license (feature 'audit'); disabled."
                );
                None
            }
        };
        #[cfg(not(feature = "enterprise"))]
        let audit_sink: Option<std::sync::Arc<dyn crate::proxy::audit::AuditSink>> = None;

        let state = AppState {
            config: self.config.clone(),
            core,
            routing,
            extensions,
            audit_sink,
            // Direct accessors (backward compat)
            database: self.database.clone(),
            auth_service: self.auth_service.clone(),
            metrics_service: self.metrics_service.clone(),
            cost_service: self.cost_service.clone(),
            rate_limiter: self.rate_limiter.clone(),
            webhook_manager: self.webhook_manager.clone(),
            router: self.router.clone(),
            #[cfg(feature = "plugins")]
            plugin_manager: self.plugin_manager.clone(),
            feedback_service: self.feedback_service.clone(),
            guardrail_manager: self.guardrail_manager.clone(),
            callback_manager: self.callback_manager.clone(),
            cache_manager: self.cache_manager.clone(),
            observability: self.observability.clone(),
            governance: std::sync::Arc::new(crate::proxy::governance::GovernanceService::new(
                self.database.clone(),
            )),
        };

        // Get max request size from config (default: 100 MB)
        let max_request_size_bytes = self
            .config
            .general_settings
            .as_ref()
            .and_then(|s| s.max_request_size_mb)
            .unwrap_or(100) as usize
            * 1024
            * 1024;

        // Get resolved server config
        let server_config = self.config.server();

        // Create CORS layer with configurable origins
        // SECURITY: Never allow any origin by default - require explicit configuration
        let cors = if server_config.cors_allowed_origins.is_empty() {
            // No origins configured - use restrictive CORS (same-origin only)
            // This is secure by default; configure cors_allowed_origins to enable cross-origin requests
            tracing::warn!(
                "CORS enabled but no origins configured. Cross-origin requests will be blocked. \
                 Set server.cors_allowed_origins in config to allow specific origins."
            );
            // Empty origins list = no cross-origin requests allowed (restrictive default)
            CorsLayer::new()
                .allow_origin(Vec::<header::HeaderValue>::new())
                .allow_methods([
                    Method::GET,
                    Method::POST,
                    Method::PUT,
                    Method::DELETE,
                    Method::OPTIONS,
                ])
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
        } else {
            // Use configured allowed origins
            // SECURITY: Log warnings for invalid origins to help debug misconfigurations
            let origins: Vec<_> = server_config
                .cors_allowed_origins
                .iter()
                .filter_map(|origin| match origin.parse::<header::HeaderValue>() {
                    Ok(v) => Some(v),
                    Err(e) => {
                        tracing::warn!(
                            origin = %origin,
                            error = %e,
                            "Invalid CORS origin in configuration - skipping"
                        );
                        None
                    }
                })
                .collect();

            tracing::info!("CORS configured with {} allowed origin(s)", origins.len());

            CorsLayer::new()
                .allow_origin(origins)
                .allow_methods([
                    Method::GET,
                    Method::POST,
                    Method::PUT,
                    Method::DELETE,
                    Method::OPTIONS,
                ])
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
                .allow_credentials(true)
        };

        // Create middleware stack
        let middleware_stack = ServiceBuilder::new()
            .layer(TraceLayer::new_for_http())
            .layer(DefaultBodyLimit::max(max_request_size_bytes))
            // Correlation ID middleware - first in stack to ensure all requests have an ID
            .layer(middleware::from_fn(correlation_id_middleware))
            // Security headers middleware - applies to all responses
            .layer(middleware::from_fn(security_headers_middleware))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                auth_middleware,
            ))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                route_permission_middleware,
            ))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                metrics_middleware,
            ))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                rate_limit_middleware,
            ))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                crate::proxy::governance::governance_middleware,
            ));

        // Create base router
        let mut app = Router::new()
            // Health check endpoints
            .route("/health", get(routes::health::health_check))
            .route("/ready", get(routes::health::readiness_check))
            // Authentication endpoints
            .route("/auth/login", post(routes::auth::login))
            .route("/auth/register", post(routes::auth::register))
            .route("/auth/bootstrap", post(routes::auth::bootstrap_admin))
            .route(
                "/auth/me",
                get(routes::auth::get_current_user)
                    .put(routes::auth::update_current_user)
                    .delete(routes::auth::delete_current_user),
            )
            .route("/auth/change-password", post(routes::auth::change_password))
            // SSO endpoints
            .route("/auth/sso/authorize", get(routes::sso::sso_authorize))
            .route("/auth/sso/callback", get(routes::sso::sso_callback))
            .route("/auth/sso/config", get(routes::sso::get_sso_config))
            // SAML endpoints
            .route("/auth/saml/metadata", get(routes::sso::saml_metadata))
            .route("/auth/saml/acs", post(routes::sso::saml_acs))
            .route("/auth/saml/slo", post(routes::sso::saml_slo))
            // Public LLM API endpoints (OpenAI compatible)
            .route(
                "/v1/chat/completions",
                post(routes::llm_pipeline::chat_completions_pipeline),
            )
            .route("/v1/completions", post(routes::llm::completions))
            .route("/v1/embeddings", post(routes::llm::embeddings))
            .route("/v1/rerank", post(routes::llm::rerank))
            // LiteLLM serves rerank at /rerank, /v1/rerank and /v2/rerank.
            .route("/rerank", post(routes::llm::rerank))
            .route("/v2/rerank", post(routes::llm::rerank))
            .route("/v1/models", get(routes::llm::list_models))
            // OpenAI Responses API and Anthropic Messages API, translated to and from
            // chat completions for any deployment (see routes/llm/inbound.rs)
            .route("/v1/responses", post(routes::llm::inbound::responses))
            .route("/responses", post(routes::llm::inbound::responses))
            .route("/v1/messages", post(routes::llm::inbound::messages))
            .route("/v1/moderations", post(routes::llm::moderations))
            // Image generation endpoints (OpenAI compatible)
            .route(
                "/v1/images/generations",
                post(routes::images::image_generations),
            )
            // Audio endpoints (OpenAI compatible)
            .route(
                "/v1/audio/transcriptions",
                post(routes::audio::audio_transcriptions),
            )
            .route("/v1/audio/speech", post(routes::audio::text_to_speech))
            .route(
                "/v1/audio/translations",
                post(routes::audio::audio_translations),
            )
            // Files endpoints (OpenAI compatible - for batch API)
            .route(
                "/v1/files",
                post(routes::files::upload_file).get(routes::files::list_files),
            )
            .route(
                "/v1/files/{file_id}",
                get(routes::files::retrieve_file).delete(routes::files::delete_file),
            )
            .route(
                "/v1/files/{file_id}/content",
                get(routes::files::retrieve_file_content),
            )
            // Batch API endpoints (OpenAI compatible)
            .route(
                "/v1/batches",
                post(routes::batches::create_batch).get(routes::batches::list_batches),
            )
            .route(
                "/v1/batches/{batch_id}",
                get(routes::batches::retrieve_batch),
            )
            .route(
                "/v1/batches/{batch_id}/cancel",
                post(routes::batches::cancel_batch),
            )
            // Metrics endpoint
            .route("/metrics", get(routes::metrics::prometheus_metrics))
            .with_state(state.clone());

        let admin_router = Router::new()
            .route(
                "/admin/users",
                get(routes::admin::list_users).post(routes::admin::create_user),
            )
            .route(
                "/admin/users/{id}",
                get(routes::admin::get_user)
                    .put(routes::admin::update_user)
                    .delete(routes::admin::delete_user),
            )
            .route(
                "/admin/api-keys",
                get(routes::admin::list_api_keys).post(routes::admin::create_api_key),
            )
            .route(
                "/admin/api-keys/{id}",
                get(routes::admin::get_api_key).delete(routes::admin::delete_api_key),
            )
            .route("/admin/metrics", get(routes::admin::get_metrics))
            .route("/admin/logs", get(routes::admin::get_request_logs))
            .route(
                "/admin/audit/verify",
                get(routes::audit::verify_chain_handler),
            )
            .route(
                "/admin/webhooks",
                get(routes::webhooks::list_webhooks).post(routes::webhooks::create_webhook),
            )
            .route(
                "/admin/webhooks/{webhook_id}",
                get(routes::webhooks::get_webhook)
                    .put(routes::webhooks::update_webhook)
                    .delete(routes::webhooks::delete_webhook),
            )
            .route(
                "/admin/webhooks/{webhook_id}/deliveries",
                get(routes::webhooks::get_webhook_deliveries),
            )
            .route(
                "/admin/webhooks/{webhook_id}/test",
                post(routes::webhooks::test_webhook),
            )
            .route(
                "/admin/webhooks/deliveries",
                get(routes::webhooks::get_deliveries),
            )
            .route(
                "/admin/webhooks/stats",
                get(routes::webhooks::get_delivery_stats),
            )
            .route(
                "/admin/budgets",
                get(routes::budgets::list_budgets).post(routes::budgets::create_budget),
            )
            .route(
                "/admin/budgets/status",
                get(routes::budgets::get_budget_status),
            )
            .route(
                "/admin/budgets/{budget_id}",
                get(routes::budgets::get_budget)
                    .put(routes::budgets::update_budget)
                    .delete(routes::budgets::delete_budget),
            )
            .route_layer(middleware::from_fn(admin_guard_middleware))
            .with_state(state.clone());

        // =========================================
        // LiteLLM-Compatible Endpoint Aliases
        // These routes map LiteLLM paths to UltraLLM handlers
        // =========================================
        // Key, user and cache management are admin operations, exactly like their
        // /admin/* counterparts, so they sit behind the same admin guard.
        let litellm_compat_admin_router = Router::new()
            // LiteLLM management API (bodies as in LiteLLM; see routes/litellm_management.rs)
            .route(
                "/key/generate",
                post(routes::litellm_management::key_generate),
            )
            .route("/key/update", post(routes::litellm_management::key_update))
            .route("/key/delete", post(routes::litellm_management::key_delete))
            .route("/key/info", get(routes::litellm_management::key_info))
            .route("/key/list", get(routes::litellm_management::key_list))
            .route("/key/block", post(routes::litellm_management::key_block))
            .route(
                "/key/unblock",
                post(routes::litellm_management::key_unblock),
            )
            .route("/user/new", post(routes::litellm_management::user_new))
            .route(
                "/user/update",
                post(routes::litellm_management::user_update),
            )
            .route(
                "/user/delete",
                post(routes::litellm_management::user_delete),
            )
            .route("/user/info", get(routes::litellm_management::user_info))
            .route("/user/list", get(routes::litellm_management::user_list))
            .route("/team/new", post(routes::litellm_management::team_new))
            .route(
                "/team/update",
                post(routes::litellm_management::team_update),
            )
            .route(
                "/team/delete",
                post(routes::litellm_management::team_delete),
            )
            .route("/team/info", get(routes::litellm_management::team_info))
            .route("/team/list", get(routes::litellm_management::team_list))
            .route(
                "/team/member_add",
                post(routes::litellm_management::team_member_add),
            )
            .route(
                "/team/member_delete",
                post(routes::litellm_management::team_member_delete),
            )
            .route("/team/block", post(routes::litellm_management::team_block))
            .route(
                "/team/unblock",
                post(routes::litellm_management::team_unblock),
            )
            .route(
                "/organization/new",
                post(routes::litellm_management::organization_new),
            )
            .route(
                "/organization/update",
                post(routes::litellm_management::organization_update),
            )
            .route(
                "/organization/delete",
                post(routes::litellm_management::organization_delete),
            )
            .route(
                "/organization/info",
                get(routes::litellm_management::organization_info),
            )
            .route(
                "/organization/list",
                get(routes::litellm_management::organization_list),
            )
            .route("/spend/keys", get(routes::litellm_management::spend_keys))
            .route("/spend/users", get(routes::litellm_management::spend_users))
            .route(
                "/global/spend",
                get(routes::litellm_management::global_spend),
            )
            .route(
                "/global/spend/keys",
                get(routes::litellm_management::global_spend_keys),
            )
            .route(
                "/global/spend/teams",
                get(routes::litellm_management::global_spend_teams),
            )
            // Cache management (LiteLLM: /cache/delete)
            .route("/cache/delete", post(routes::cache::cache_delete))
            .route_layer(middleware::from_fn(admin_guard_middleware))
            .with_state(state.clone());

        // Probes stay public. The detailed health routes name deployments (whose ids
        // can include internal `api_base` hosts), backend errors and cache state, so
        // they need admin credentials, as LiteLLM's /health does.
        let litellm_compat_router = Router::new()
            // Health endpoints (LiteLLM: /health/*)
            .route("/health/readiness", get(routes::health::readiness_check))
            .route("/health/liveliness", get(routes::health::liveliness_check))
            .with_state(state.clone());

        let health_admin_router = Router::new()
            .route("/health/services", get(routes::health::services_check))
            .route(
                "/health/deployments",
                get(routes::health::deployments_health),
            )
            // Cache health (LiteLLM: /cache/ping)
            .route("/cache/ping", get(routes::cache::cache_ping))
            .route_layer(middleware::from_fn(admin_guard_middleware))
            .with_state(state.clone());

        // LiteLLM guardrail listing (any valid credential; no secrets returned).
        let guardrails_router = Router::new()
            .route("/guardrails/list", get(routes::guardrails::list_guardrails))
            .route_layer(middleware::from_fn(authenticated_guard_middleware))
            .with_state(state.clone());

        // LiteLLM model info (any valid credential may read it; no secrets returned).
        let model_info_router = Router::new()
            .route("/model/info", get(routes::model_info::model_info))
            .route("/v1/model/info", get(routes::model_info::model_info))
            .route(
                "/model_group/info",
                get(routes::model_info::model_group_info),
            )
            .route_layer(middleware::from_fn(authenticated_guard_middleware))
            .with_state(state.clone());

        let spend_router = Router::new()
            .route("/spend/analytics", get(routes::spend::get_spend_analytics))
            .route("/spend/trend", get(routes::spend::get_cost_trend))
            .route("/spend/top-spenders", get(routes::spend::get_top_spenders))
            .route("/spend/users/{id}", get(routes::spend::get_user_spend))
            .route("/budget/status/{id}", get(routes::spend::get_budget_status))
            .route("/pricing/model", get(routes::spend::get_model_pricing))
            .route("/cost/estimate", post(routes::spend::estimate_cost))
            .route_layer(middleware::from_fn(metrics_guard_middleware))
            .with_state(state.clone());

        // Feedback API routes. Writing feedback and managing your own episodes needs
        // valid credentials; reading feedback across all users is an admin operation.
        let feedback_router = Router::new()
            .route("/v1/feedback", post(routes::feedback::submit_feedback))
            .route("/v1/episodes", post(routes::feedback::create_episode))
            .route(
                "/v1/episodes/{id}/inferences",
                post(routes::feedback::add_to_episode),
            )
            .route("/v1/episodes/{id}/end", post(routes::feedback::end_episode))
            .route_layer(middleware::from_fn(authenticated_guard_middleware))
            .with_state(state.clone());

        // The Responses API is stateless: stored-response routes need valid credentials
        // and always answer 404 (nothing is stored).
        let responses_state_router = Router::new()
            .route(
                "/v1/responses/{response_id}",
                get(routes::llm::inbound::stored_response)
                    .delete(routes::llm::inbound::stored_response),
            )
            .route(
                "/v1/responses/{response_id}/input_items",
                get(routes::llm::inbound::stored_response),
            )
            .route(
                "/v1/responses/{response_id}/cancel",
                post(routes::llm::inbound::stored_response),
            )
            .route_layer(middleware::from_fn(authenticated_guard_middleware))
            .with_state(state.clone());

        let feedback_admin_router = Router::new()
            .route("/v1/feedback", get(routes::feedback::list_feedback))
            .route("/v1/feedback/{id}", get(routes::feedback::get_feedback))
            .route(
                "/v1/feedback/metrics/{metric_name}",
                get(routes::feedback::get_metric_stats),
            )
            .route_layer(middleware::from_fn(admin_guard_middleware))
            .with_state(state.clone());

        // Organization and Team management routes
        let org_team_router = Router::new()
            // Organization routes
            .route(
                "/v1/organizations",
                get(routes::organizations::list_organizations)
                    .post(routes::organizations::create_organization),
            )
            .route(
                "/v1/organizations/{org_id}",
                get(routes::organizations::get_organization)
                    .patch(routes::organizations::update_organization)
                    .delete(routes::organizations::delete_organization),
            )
            .route(
                "/v1/organizations/{org_id}/members",
                get(routes::organizations::list_organization_members)
                    .post(routes::organizations::add_organization_member),
            )
            .route(
                "/v1/organizations/{org_id}/members/{user_id}",
                axum::routing::patch(routes::organizations::update_organization_member_role)
                    .delete(routes::organizations::remove_organization_member),
            )
            // Team routes under organizations
            .route(
                "/v1/organizations/{org_id}/teams",
                get(routes::teams::list_organization_teams).post(routes::teams::create_team),
            )
            // Direct team routes
            .route(
                "/v1/teams/{team_id}",
                get(routes::teams::get_team)
                    .patch(routes::teams::update_team)
                    .delete(routes::teams::delete_team),
            )
            .route(
                "/v1/teams/{team_id}/members",
                get(routes::teams::list_team_members).post(routes::teams::add_team_member),
            )
            .route(
                "/v1/teams/{team_id}/members/{user_id}",
                axum::routing::patch(routes::teams::update_team_member_role)
                    .delete(routes::teams::remove_team_member),
            )
            .with_state(state.clone());

        app = app
            .merge(admin_router)
            .merge(spend_router)
            .merge(guardrails_router)
            .merge(model_info_router)
            .merge(feedback_router)
            .merge(responses_state_router)
            .merge(feedback_admin_router)
            .merge(org_team_router)
            .merge(litellm_compat_admin_router)
            .merge(health_admin_router)
            .merge(litellm_compat_router);

        // Provider pass-through routes (/openai/*, /anthropic/*, /gemini/*, ...). Custom
        // `general_settings.pass_through_endpoints` are served from the fallback at their
        // configured paths, so they can't collide with (or panic on) built-in routes.
        routes::passthrough::log_custom_endpoints(&self.config);
        app = app
            .merge(routes::passthrough::provider_passthrough_routes(&state))
            .merge(
                Router::new()
                    .fallback(routes::passthrough::fallback)
                    .with_state(state.clone()),
            );

        // Apply shared middleware stack once for all API routes.
        app = app.layer(middleware_stack);

        // Define API documentation structure
        #[derive(OpenApi)]
        #[openapi(
            paths(
                routes::health::health_check,
                routes::health::readiness_check,
                routes::auth::login,
                routes::auth::register,
                routes::auth::bootstrap_admin,
                routes::auth::get_current_user,
                routes::llm::chat_completions,
                routes::llm::embeddings,
                routes::llm::list_models,
            ),
            components(
                schemas(
                    routes::auth::LoginRequest,
                    routes::auth::LoginResponse,
                    routes::auth::RegisterRequest,
                    routes::auth::BootstrapAdminRequest,
                    routes::llm::ChatCompletionRequest,
                    routes::llm::ChatCompletionResponse,
                    routes::llm::EmbeddingRequest,
                    routes::llm::EmbeddingResponse,
                )
            ),
            tags(
                (name = "health", description = "Health check endpoints"),
                (name = "auth", description = "Authentication endpoints"),
                (name = "llm", description = "LLM API endpoints"),
                (name = "admin", description = "Admin endpoints"),
                (name = "metrics", description = "Metrics endpoints"),
            )
        )]
        struct ApiDoc;

        // Add Swagger UI if enabled
        if server_config.enable_swagger.unwrap_or(false) {
            app = app.merge(
                SwaggerUi::new("/swagger-ui").url("/api-docs/openapi.json", ApiDoc::openapi()),
            );
        }

        // Add Redoc if enabled
        if server_config.enable_redoc.unwrap_or(false) {
            app = app.merge(Redoc::with_url("/redoc", ApiDoc::openapi()));
        }

        if server_config.enable_cors.unwrap_or(false) {
            app.layer(cors)
        } else {
            app
        }
    }
}
