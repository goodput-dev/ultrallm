#![cfg(feature = "server")]
//! A LiteLLM proxy `config.yaml`, unchanged, must load into ultrallm with the same meaning.
//! The fixture is `tests/fixtures/litellm/proxy_config.yaml`.

use ultrallm::proxy::config::ProxyConfig;

fn fixture() -> String {
    format!(
        "{}/tests/fixtures/litellm/proxy_config.yaml",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn random_secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

#[tokio::test]
async fn litellm_proxy_config_loads_unchanged() {
    for var in ["DATABASE_URL", "LITELLM_DATABASE_URL", "DB_TYPE"] {
        std::env::remove_var(var);
    }
    let master = format!("sk-{}", random_secret());
    std::env::set_var("LITELLM_MASTER_KEY", &master);
    // Leave the provider keys unset: LiteLLM treats an unset `os.environ/` reference as None.
    for var in [
        "OPENAI_API_KEY",
        "AZURE_API_BASE",
        "AZURE_API_KEY",
        "ANTHROPIC_API_KEY",
        "GEMINI_API_KEY",
    ] {
        std::env::remove_var(var);
    }
    std::env::set_var("AWS_REGION_NAME", "eu-west-1");

    let config = ProxyConfig::from_file(&fixture())
        .await
        .expect("LiteLLM config should load unchanged");

    // model_list
    assert_eq!(config.model_list.len(), 8);
    let azure = &config.model_list[1];
    assert_eq!(azure.model_name, "gpt-4o");
    assert_eq!(azure.litellm_params.model, "azure/gpt-4o-eu");
    assert_eq!(
        azure.litellm_params.api_version.as_deref(),
        Some("2024-10-21")
    );
    assert_eq!(azure.litellm_params.weight, Some(2.0));
    assert_eq!(
        azure.litellm_params.api_key, None,
        "unset os.environ/ is None"
    );
    let openai = &config.model_list[0];
    assert_eq!(openai.litellm_params.rpm, Some(480));
    assert_eq!(openai.litellm_params.tpm, Some(800_000));
    let claude = &config.model_list[2];
    assert_eq!(claude.tags.as_deref(), Some(&["paid".to_string()][..]));
    assert!(config.model_list.iter().any(|m| m.model_name == "openai/*"));

    // general_settings.master_key via os.environ/
    let general = config.general_settings.as_ref().expect("general_settings");
    assert_eq!(general.master_key.as_deref(), Some(master.as_str()));

    // fallbacks from litellm_settings land in the router
    let router = config.router_settings.as_ref().expect("router_settings");
    assert_eq!(router.routing_strategy.as_deref(), Some("simple-shuffle"));
    assert_eq!(
        router.fallbacks.as_ref().unwrap()["gpt-4o"],
        vec!["claude-sonnet".to_string()]
    );
    assert_eq!(
        router.context_window_fallbacks.as_ref().unwrap()["gpt-4o"],
        vec!["gemini-flash".to_string()]
    );
    assert_eq!(
        router.content_policy_fallbacks.as_ref().unwrap()["claude-sonnet"],
        vec!["gpt-4o".to_string()]
    );
    assert_eq!(router.default_fallbacks, Some(vec!["gpt-4o".to_string()]));
    assert_eq!(router.num_retries, Some(2));
    assert_eq!(router.timeout, Some(600));
    assert_eq!(router.allowed_fails, Some(3));
    assert_eq!(router.cooldown_time, Some(30));

    // per-exception retry policy and allowed-fails policy
    let retry = router.retry_policy.as_ref().expect("retry_policy");
    assert_eq!(retry.rate_limit_error_retries, Some(3));
    assert_eq!(retry.authentication_error_retries, Some(0));
    assert_eq!(retry.content_policy_violation_error_retries, Some(1));
    let fails = router
        .allowed_fails_policy
        .as_ref()
        .expect("allowed_fails_policy");
    assert_eq!(fails.rate_limit_error, Some(100));
    assert_eq!(fails.content_policy_error, Some(1000));

    // model_group_alias, including the hidden form
    let aliases = router.model_group_alias.as_ref().expect("aliases");
    assert_eq!(aliases["gpt-4"], "gpt-4o");
    assert_eq!(aliases["legacy-claude"], "claude-sonnet");
    assert_eq!(
        router.hidden_model_group_aliases,
        Some(vec!["legacy-claude".to_string()])
    );

    // environment_variables are exported before references resolve
    assert_eq!(
        std::env::var("ULTRALLM_CONFORMANCE_MARKER").as_deref(),
        Ok("set-by-config")
    );
}
