use anyhow::Result;
use clap::{Parser, Subcommand};
use tokio::signal;

// Use mimalloc as the global allocator for better performance
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

// Use the library crate rather than re-declaring its modules: re-compiling the module
// tree inside the binary made every library re-export look "unused" to rustc/clippy.
use ultrallm::proxy;

#[derive(Parser)]
#[command(name = "ultrallm", version)]
#[command(about = "UltraLLM - A high-performance LLM proxy server")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the proxy server
    Server {
        /// Configuration file path
        #[arg(short, long)]
        config: Option<String>,

        /// Server port (overrides config)
        #[arg(short, long)]
        port: Option<u16>,

        /// Server host (overrides config)
        #[arg(long)]
        host: Option<String>,

        /// Use development configuration
        #[arg(long)]
        dev: bool,

        // =========================================
        // LiteLLM-compatible CLI flags
        // =========================================
        /// Enable debug logging (LiteLLM compatible)
        #[arg(long)]
        debug: bool,

        /// Enable verbose debug logging (LiteLLM compatible)
        #[arg(long)]
        detailed_debug: bool,

        /// Run health check on all models and exit (LiteLLM compatible)
        #[arg(long)]
        health: bool,

        /// Run test request and exit (LiteLLM compatible)
        #[arg(long)]
        test: bool,

        /// Number of worker threads (LiteLLM compatible)
        #[arg(long)]
        num_workers: Option<usize>,

        /// Air-gapped mode: assert zero outbound egress; fail closed if the config
        /// references external endpoints (callbacks, bucket logging, cloud secrets).
        #[arg(long, env = "ULTRALLM_OFFLINE")]
        offline: bool,

        /// Require the FIPS-validated crypto build; fail closed if the binary was not
        /// compiled with the `fips` feature.
        #[arg(long, env = "ULTRALLM_FIPS")]
        fips: bool,
    },

    /// Admin CLI commands
    Admin {
        #[command(subcommand)]
        command: AdminCommands,
    },

    /// Print supply-chain provenance for this build and how to verify it
    /// (cosign signature, SLSA attestation, Rekor transparency log).
    Verify,

    /// Run a secure-by-default hardening check against a config and exit non-zero on
    /// any FAIL (weak secrets, missing TLS, wildcard CORS, SSRF-prone api_base, ...).
    Doctor {
        /// Configuration file path
        #[arg(short, long)]
        config: Option<String>,
        /// Use development configuration
        #[arg(long)]
        dev: bool,
    },
}

#[derive(Subcommand)]
enum AdminCommands {
    /// Create a new user
    CreateUser {
        #[arg(short, long)]
        email: String,
        #[arg(short, long)]
        username: String,
        #[arg(short, long)]
        password: String,
        #[arg(long)]
        admin: bool,
    },

    /// Create an API key
    CreateApiKey {
        #[arg(short, long)]
        user_email: String,
        #[arg(short, long)]
        name: String,
        #[arg(long)]
        permissions: Vec<String>,
    },

    /// List users
    ListUsers,

    /// List API keys
    ListApiKeys {
        #[arg(short, long)]
        user_email: Option<String>,
    },

    /// Clear stored prompt and response content (`request_body`, `response_body`) from
    /// every request log. Token counts, cost and other metadata are kept.
    PurgeMessageContent {
        /// Only report how many request logs hold content; change nothing
        #[arg(long)]
        dry_run: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging
    tracing_subscriber::fmt::init();

    // FIPS: install the aws-lc-rs FIPS-140-3 validated module as the default rustls
    // crypto provider before any TLS context is constructed. See docs/FIPS.md.
    #[cfg(feature = "fips")]
    {
        if rustls::crypto::aws_lc_rs::default_provider()
            .install_default()
            .is_err()
        {
            tracing::warn!("A rustls crypto provider was already installed");
        }
        tracing::info!("FIPS mode active: aws-lc-rs FIPS-validated crypto provider installed");
    }

    let cli = Cli::parse();

    match cli.command {
        Commands::Server {
            config,
            port,
            host,
            dev,
            debug,
            detailed_debug,
            health,
            test,
            num_workers,
            offline,
            fips,
        } => {
            // Configure logging based on debug flags
            if detailed_debug {
                // Verbose debug logging
                std::env::set_var("RUST_LOG", "trace");
                tracing::info!("Enabled detailed debug logging (trace level)");
            } else if debug {
                // Debug logging
                std::env::set_var("RUST_LOG", "debug");
                tracing::info!("Enabled debug logging");
            }

            tracing::info!("Starting UltraLLM proxy server");

            let proxy_config = if dev {
                // Use development configuration
                proxy::ProxyConfig::default_dev()
            } else if let Some(config_path) = config {
                // Load from file
                proxy::ProxyConfig::from_file(&config_path).await?
            } else {
                return Err(anyhow::anyhow!(
                    "Either --config or --dev must be specified"
                ));
            };

            // Override server settings from CLI
            let mut proxy_config = proxy_config;
            if let Some(port) = port {
                if let Some(ref mut server) = proxy_config.ultrallm_server {
                    server.port = port;
                }
            }
            if let Some(host) = host {
                if let Some(ref mut server) = proxy_config.ultrallm_server {
                    server.host = host;
                }
            }

            // Apply --offline / --fips onto the security config (CLI overrides config).
            if offline || fips {
                let sec = proxy_config
                    .ultrallm_security
                    .get_or_insert_with(Default::default);
                sec.offline = sec.offline || offline;
                sec.fips = sec.fips || fips;
            }

            // FIPS mode requested → require the FIPS-validated build. Fail closed.
            if proxy_config.security().fips && !cfg!(feature = "fips") {
                return Err(anyhow::anyhow!(
                    "FIPS mode requested (--fips / security.fips) but this binary was not built \
                     with the `fips` feature. Rebuild with: cargo build --release --features \
                     \"full,enterprise,fips\"."
                ));
            }

            // Air-gapped mode → refuse startup if any egress-implying config is present.
            proxy_config.enforce_airgap()?;

            // Handle --health flag: check all models and exit
            if health {
                tracing::info!("Running health check on all models...");
                let proxy_server = proxy::ProxyServer::new(proxy_config.clone()).await?;
                let results = check_model_health(&proxy_server, &proxy_config).await;

                let all_healthy = results.iter().all(|(_, status)| *status);
                println!("\nHealth Check Results:");
                println!("======================");
                for (model, status) in &results {
                    let status_str = if *status {
                        "✓ healthy"
                    } else {
                        "✗ unhealthy"
                    };
                    println!("  {}: {}", model, status_str);
                }

                if all_healthy {
                    println!("\nAll models are healthy.");
                    std::process::exit(0);
                } else {
                    println!("\nSome models are unhealthy.");
                    std::process::exit(1);
                }
            }

            // Handle --test flag: run test request and exit
            if test {
                tracing::info!("Running test request...");
                let proxy_server = proxy::ProxyServer::new(proxy_config.clone()).await?;
                match run_test_request(&proxy_server, &proxy_config).await {
                    Ok(response) => {
                        println!("\nTest Request Successful!");
                        println!("========================");
                        println!("Response: {}", response);
                        std::process::exit(0);
                    }
                    Err(e) => {
                        eprintln!("\nTest Request Failed!");
                        eprintln!("====================");
                        eprintln!("Error: {}", e);
                        std::process::exit(1);
                    }
                }
            }

            // Set worker threads if specified
            if let Some(_workers) = num_workers {
                // Note: Tokio runtime is already initialized at this point
                // Worker threads should be configured at runtime startup
                tracing::warn!(
                    "--num_workers is currently not fully supported. \
                     Use TOKIO_WORKER_THREADS environment variable instead."
                );
            }

            // Create and start proxy server with graceful shutdown
            let proxy_server = proxy::ProxyServer::new(proxy_config).await?;

            // Start the server with graceful shutdown handling
            tokio::select! {
                result = proxy_server.start() => {
                    if let Err(e) = result {
                        tracing::error!("Server error: {}", e);
                        return Err(e);
                    }
                }
                _ = shutdown_signal() => {
                    tracing::info!("Initiating graceful shutdown...");
                    if let Err(e) = proxy_server.stop().await {
                        tracing::error!("Error during shutdown: {}", e);
                    }
                    tracing::info!("Server shutdown complete");
                }
            }
        }

        Commands::Admin { command } => {
            // Load configuration to get database URL
            let config_path =
                std::env::var("ULTRALLM_CONFIG").unwrap_or_else(|_| "config.yaml".to_string());

            let proxy_config = if std::path::Path::new(&config_path).exists() {
                proxy::ProxyConfig::from_file(&config_path).await?
            } else {
                tracing::warn!("Config file not found, using default dev config");
                proxy::ProxyConfig::default_dev()
            };

            // Initialize database with pool configuration
            let db_config = proxy_config.database();
            let database = proxy::database::DatabaseAdapterFactory::create(
                &db_config.url,
                db_config.pool.as_ref(),
            )
            .await?;
            database.initialize().await?;
            let database: std::sync::Arc<dyn proxy::database::DatabaseAdapter> =
                std::sync::Arc::from(database);

            // Initialize auth service
            // SECURITY: Master key and API key secret from environment variables only
            let master_key = std::env::var("ULTRALLM_MASTER_KEY").ok();
            let api_key_secret = std::env::var("ULTRALLM_API_KEY_SECRET").ok();

            let auth_config = proxy_config.auth();
            let auth_service = std::sync::Arc::new(proxy::auth::AuthService::new(
                auth_config.jwt_secret.clone(),
                api_key_secret,
                auth_config.token_expiry.unwrap_or(3600),
                master_key,
                database.clone(),
            )?);

            match command {
                AdminCommands::CreateUser {
                    email,
                    username,
                    password,
                    admin,
                } => {
                    tracing::info!("Creating user: {} ({})", username, email);

                    match auth_service
                        .register(email.clone(), username.clone(), password, admin)
                        .await
                    {
                        Ok(user) => {
                            println!("✓ User created successfully!");
                            println!("  ID: {}", user.id);
                            println!("  Email: {}", user.email);
                            println!("  Username: {}", user.username);
                            println!("  Admin: {}", user.is_admin);
                            println!("  Created: {}", user.created_at);
                        }
                        Err(err) => {
                            eprintln!("✗ Failed to create user: {}", err);
                            std::process::exit(1);
                        }
                    }
                }

                AdminCommands::CreateApiKey {
                    user_email,
                    name,
                    permissions: _,
                } => {
                    tracing::info!("Creating API key '{}' for user: {}", name, user_email);

                    // Find user by email
                    let user = match database.users().find_by_email(&user_email).await? {
                        Some(user) => user,
                        None => {
                            eprintln!("✗ User not found: {}", user_email);
                            std::process::exit(1);
                        }
                    };

                    // Create API key with default permissions
                    let permissions = vec![
                        "read_models".to_string(),
                        "chat_completions".to_string(),
                        "embeddings".to_string(),
                    ];

                    match auth_service
                        .create_api_key(
                            user.id,
                            name.clone(),
                            permissions,
                            None,         // No budget limit
                            Some(60),     // Default 60 RPM
                            Some(100000), // Default 100k TPM
                            None,         // No expiry
                        )
                        .await
                    {
                        Ok((api_key, key_record)) => {
                            println!("✓ API key created successfully!");
                            println!("  ID: {}", key_record.id);
                            println!("  Name: {}", key_record.key_name);
                            println!("  User: {} ({})", user.email, user.id);
                            println!(
                                "  Rate Limit: {} RPM, {} TPM",
                                key_record.rate_limit_rpm.unwrap_or(0),
                                key_record.rate_limit_tpm.unwrap_or(0)
                            );
                            println!("  Created: {}", key_record.created_at);
                            println!();
                            println!(
                                "  ⚠️  IMPORTANT: Save this API key - it won't be shown again!"
                            );
                            println!("  API Key: {}", api_key);
                        }
                        Err(err) => {
                            eprintln!("✗ Failed to create API key: {}", err);
                            std::process::exit(1);
                        }
                    }
                }

                AdminCommands::ListUsers => {
                    tracing::info!("Listing users...");

                    match database.users().list(0, 100).await {
                        Ok(users) => {
                            if users.is_empty() {
                                println!("No users found.");
                            } else {
                                println!("Found {} user(s):\n", users.len());
                                for user in users {
                                    println!("  • {} ({})", user.email, user.username);
                                    println!("    ID: {}", user.id);
                                    println!("    Admin: {}", user.is_admin);
                                    println!("    Active: {}", user.is_active);
                                    println!("    Created: {}", user.created_at);
                                    println!();
                                }
                            }
                        }
                        Err(err) => {
                            eprintln!("✗ Failed to list users: {}", err);
                            std::process::exit(1);
                        }
                    }
                }

                AdminCommands::PurgeMessageContent { dry_run } => {
                    let logs = database.request_logs();
                    if dry_run {
                        let count = logs.count_with_message_content().await?;
                        println!("{count} request log(s) hold prompt or response content");
                    } else {
                        let cleared = logs.purge_message_content().await?;
                        println!(
                            "Cleared prompt and response content from {cleared} request log(s)"
                        );
                    }
                }
                AdminCommands::ListApiKeys { user_email } => {
                    if let Some(email) = user_email {
                        tracing::info!("Listing API keys for user: {}", email);

                        // Find user by email
                        let user = match database.users().find_by_email(&email).await? {
                            Some(user) => user,
                            None => {
                                eprintln!("✗ User not found: {}", email);
                                std::process::exit(1);
                            }
                        };

                        match database.api_keys().find_by_user_id(user.id).await {
                            Ok(keys) => {
                                if keys.is_empty() {
                                    println!("No API keys found for user: {}", email);
                                } else {
                                    println!("Found {} API key(s) for {}:\n", keys.len(), email);
                                    for key in keys {
                                        println!("  • {}", key.key_name);
                                        println!("    ID: {}", key.id);
                                        println!("    Active: {}", key.is_active);
                                        println!(
                                            "    Rate Limit: {} RPM, {} TPM",
                                            key.rate_limit_rpm.unwrap_or(0),
                                            key.rate_limit_tpm.unwrap_or(0)
                                        );
                                        println!("    Created: {}", key.created_at);
                                        if let Some(last_used) = key.last_used_at {
                                            println!("    Last Used: {}", last_used);
                                        }
                                        if let Some(expires) = key.expires_at {
                                            println!("    Expires: {}", expires);
                                        }
                                        println!();
                                    }
                                }
                            }
                            Err(err) => {
                                eprintln!("✗ Failed to list API keys: {}", err);
                                std::process::exit(1);
                            }
                        }
                    } else {
                        tracing::info!("Listing all API keys...");

                        match database.api_keys().list(0, 100).await {
                            Ok(keys) => {
                                if keys.is_empty() {
                                    println!("No API keys found.");
                                } else {
                                    println!("Found {} API key(s):\n", keys.len());
                                    for key in keys {
                                        println!("  • {}", key.key_name);
                                        println!("    ID: {}", key.id);
                                        println!("    User ID: {}", key.user_id);
                                        println!("    Active: {}", key.is_active);
                                        println!(
                                            "    Rate Limit: {} RPM, {} TPM",
                                            key.rate_limit_rpm.unwrap_or(0),
                                            key.rate_limit_tpm.unwrap_or(0)
                                        );
                                        println!("    Created: {}", key.created_at);
                                        if let Some(last_used) = key.last_used_at {
                                            println!("    Last Used: {}", last_used);
                                        }
                                        println!();
                                    }
                                }
                            }
                            Err(err) => {
                                eprintln!("✗ Failed to list API keys: {}", err);
                                std::process::exit(1);
                            }
                        }
                    }
                }
            }
        }

        Commands::Verify => {
            print_verification_guide();
        }

        Commands::Doctor { config, dev } => {
            run_doctor(config, dev).await?;
        }
    }

    Ok(())
}

/// Flag an api_base URL that would let the proxy be used for SSRF — private/loopback/
/// link-local addresses or the cloud metadata endpoint. Returns a human reason if risky.
fn ssrf_host_risk(api_base: &str) -> Option<String> {
    let url = url::Url::parse(api_base).ok()?;
    let host = url.host_str()?.to_string();
    if host == "169.254.169.254" || host.ends_with("metadata.google.internal") {
        return Some(format!("{host} (cloud metadata endpoint)"));
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        let risky = match ip {
            std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => v6.is_loopback(),
        };
        if risky {
            return Some(format!("{host} (private/loopback address)"));
        }
    }
    None
}

/// Secure-by-default hardening check (ROADMAP W5 / docs/HARDENING.md). Surfaces the
/// classes of misconfiguration behind real LiteLLM CVEs (weak secrets, SSRF, exposed
/// metrics). Exits 1 if any FAIL is found.
async fn run_doctor(config: Option<String>, dev: bool) -> Result<()> {
    let cfg = if dev {
        proxy::ProxyConfig::default_dev()
    } else if let Some(path) = config {
        proxy::ProxyConfig::from_file(&path).await?
    } else {
        return Err(anyhow::anyhow!(
            "Either --config or --dev must be specified"
        ));
    };

    let mut fails = 0u32;
    let mut warns = 0u32;
    println!("UltraLLM hardening check");
    println!("========================");

    // 1. Secrets must not be weak/default.
    for key in ["JWT_SECRET", "MASTER_KEY"] {
        match std::env::var(key) {
            Ok(v)
                if v.is_empty()
                    || v.contains("dev-secret")
                    || v.contains("change")
                    || v == "sk-master-key-for-admin" =>
            {
                println!("FAIL  {key} is weak/default — set a strong random value");
                fails += 1;
            }
            Ok(_) => println!("PASS  {key} is set"),
            Err(_) => {
                println!("WARN  {key} not set in environment");
                warns += 1;
            }
        }
    }

    // 2. TLS at the edge.
    let server = cfg.server();
    if server.ssl.is_none() {
        println!("WARN  TLS not configured (server.ssl) — terminate TLS here or at a trusted LB");
        warns += 1;
    } else {
        println!("PASS  TLS configured");
    }

    // 3. CORS must not be wildcard.
    if server.cors_allowed_origins.iter().any(|o| o == "*") {
        println!("FAIL  CORS allows '*' — restrict server.cors_allowed_origins");
        fails += 1;
    } else {
        println!("PASS  CORS is not wildcard");
    }

    // 4. Verbose logging can leak sensitive data in production.
    if let Ok(level) = std::env::var("RUST_LOG") {
        if level.contains("debug") || level.contains("trace") {
            println!("WARN  verbose logging (RUST_LOG={level}) — avoid in production");
            warns += 1;
        }
    }

    // 5. SSRF surface on provider api_base.
    for m in &cfg.model_list {
        if let Some(ab) = &m.litellm_params.api_base {
            if let Some(risk) = ssrf_host_risk(ab) {
                println!(
                    "WARN  model '{}' api_base reaches {} — SSRF/metadata exposure risk",
                    m.model_name, risk
                );
                warns += 1;
            }
        }
    }

    // 6. Trust posture.
    let sec = cfg.security();
    if sec.audit.enabled {
        println!("PASS  tamper-evident audit lineage enabled");
    } else {
        println!("INFO  audit lineage disabled (enterprise; set security.audit.enabled)");
    }
    println!("INFO  offline={}  fips={}", sec.offline, sec.fips);

    println!();
    println!("{fails} fail(s), {warns} warning(s)");
    if fails > 0 {
        std::process::exit(1);
    }
    Ok(())
}

/// Print this build's identity and the exact commands to verify its supply-chain
/// provenance. UltraLLM releases are cosign-signed, ship a CycloneDX SBOM, carry a
/// SLSA build-provenance attestation, and are recorded in the Rekor transparency log
/// (see .github/workflows/release.yml and docs/PROVENANCE.md).
fn print_verification_guide() {
    let version = env!("CARGO_PKG_VERSION");
    let repo = option_env!("CARGO_PKG_REPOSITORY").unwrap_or("");
    println!("UltraLLM {version}");
    println!("target:   {}", std::env::consts::ARCH);
    println!(
        "edition:  {}",
        if cfg!(feature = "enterprise") {
            "enterprise (BSL components active)"
        } else {
            "community (MIT)"
        }
    );
    if cfg!(feature = "fips") {
        println!("fips:     enabled (aws-lc-rs FIPS module)");
    }
    println!();
    println!("Verify the release artifact you downloaded:");
    println!();
    println!("  # 1. Checksum");
    println!("  sha256sum --check SHA256SUMS.txt");
    println!();
    println!("  # 2. Cosign signature (keyless, OIDC) — proves who built it");
    println!("  cosign verify-blob \\");
    println!("    --certificate ultrallm-<tag>-<target>.tar.gz.pem \\");
    println!("    --signature   ultrallm-<tag>-<target>.tar.gz.sig \\");
    println!("    --certificate-identity-regexp 'https://github.com/.*/.github/workflows/release.yml@.*' \\");
    println!("    --certificate-oidc-issuer https://token.actions.githubusercontent.com \\");
    println!("    ultrallm-<tag>-<target>.tar.gz");
    println!();
    println!("  # 3. SLSA build provenance");
    println!("  gh attestation verify ultrallm-<tag>-<target>.tar.gz --owner <org>");
    println!();
    println!("  # 4. SBOM (CycloneDX): ultrallm-<tag>-<target>.cdx.json");
    println!("  # 5. Transparency log: the cosign step above records to Rekor automatically.");
    if !repo.is_empty() {
        println!();
        println!("Docs: {repo}/blob/main/docs/PROVENANCE.md");
    }
}

/// Wait for shutdown signal (SIGTERM or SIGINT/Ctrl+C)
async fn shutdown_signal() {
    let ctrl_c = async {
        signal::ctrl_c()
            .await
            .expect("Failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("Failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {
            tracing::info!("Received Ctrl+C (SIGINT)");
        }
        _ = terminate => {
            tracing::info!("Received SIGTERM");
        }
    }
}

/// Check health of all configured models (for --health flag)
async fn check_model_health(
    _proxy_server: &proxy::ProxyServer,
    config: &proxy::ProxyConfig,
) -> Vec<(String, bool)> {
    let mut results = Vec::new();

    for model in &config.model_list {
        let model_name = model.model_name.clone();

        // Try to ping the model by checking if we can reach the provider
        // This is a basic health check - more sophisticated checks can be added
        let healthy = check_single_model_health(&model.litellm_params).await;
        results.push((model_name, healthy));
    }

    results
}

/// Check health of a single model
async fn check_single_model_health(params: &proxy::config::LiteLLMParams) -> bool {
    // Parse provider from model string (e.g., "openai/gpt-4" -> "openai")
    let provider = params.model.split('/').next().unwrap_or("unknown");

    // Check if API key is available (basic check)
    let has_credentials = params.api_key.is_some()
        || std::env::var(format!("{}_API_KEY", provider.to_uppercase())).is_ok()
        || std::env::var("OPENAI_API_KEY").is_ok();

    if !has_credentials {
        tracing::warn!("No API key found for provider: {}", provider);
        return false;
    }

    // Check if we can reach the API base URL
    if let Some(ref api_base) = params.api_base {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_default();

        match client.get(api_base).send().await {
            Ok(response) => {
                // Even a 401 means the endpoint is reachable
                response.status().as_u16() < 500
            }
            Err(_) => false,
        }
    } else {
        // Assume default API endpoints are reachable
        true
    }
}

/// Run a test request (for --test flag)
async fn run_test_request(
    _proxy_server: &proxy::ProxyServer,
    config: &proxy::ProxyConfig,
) -> Result<String> {
    // Get the first available model
    let model = config
        .model_list
        .first()
        .ok_or_else(|| anyhow::anyhow!("No models configured"))?;

    tracing::info!("Testing model: {}", model.model_name);

    // Create a simple test request
    let client = reqwest::Client::new();
    let server_config = config.server();

    let url = format!(
        "http://{}:{}/v1/chat/completions",
        server_config.host, server_config.port
    );

    // Get auth token for the request
    let auth_config = config.auth();
    let auth_header = if let Some(ref master_key) = auth_config.master_key {
        format!("Bearer {}", master_key)
    } else {
        // Try to use JWT token or skip auth
        String::new()
    };

    let request_body = serde_json::json!({
        "model": model.model_name,
        "messages": [
            {"role": "user", "content": "Say 'test successful' in exactly 2 words."}
        ],
        "max_tokens": 10
    });

    let mut request_builder = client
        .post(&url)
        .header("Content-Type", "application/json")
        .json(&request_body);

    if !auth_header.is_empty() {
        request_builder = request_builder.header("Authorization", &auth_header);
    }

    match request_builder.send().await {
        Ok(response) => {
            let status = response.status();
            let body = response.text().await?;

            if status.is_success() {
                Ok(body)
            } else {
                Err(anyhow::anyhow!(
                    "Request failed with status {}: {}",
                    status,
                    body
                ))
            }
        }
        Err(e) => Err(anyhow::anyhow!(
            "Failed to connect to server. Is it running? Error: {}",
            e
        )),
    }
}
