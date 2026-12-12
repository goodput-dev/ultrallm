#![cfg(feature = "server")]
//! Configuration tests for UltraLLM
//!
//! These tests verify configuration loading, validation, and defaults.

use ultrallm::proxy::config::ProxyConfig;

/// `ProxyConfig::from_file` lets `DATABASE_URL` / `LITELLM_DATABASE_URL` / `DB_TYPE`
/// override the file's database settings (by design). CI exports `DATABASE_URL` for the
/// Postgres service, so tests asserting on file-provided database values must clear them.
/// No test in this binary relies on these variables being set.
fn clear_db_env_overrides() {
    for var in ["DATABASE_URL", "LITELLM_DATABASE_URL", "DB_TYPE"] {
        std::env::remove_var(var);
    }
}

// =============================================================================
// Default Configuration Tests
// =============================================================================

mod default_config {
    use super::*;

    #[tokio::test]
    async fn test_default_dev_config() {
        let config = ProxyConfig::default_dev();

        // Server defaults
        assert_eq!(config.server().host, "127.0.0.1");
        assert_eq!(config.server().port, 4000);

        // Database defaults
        assert_eq!(config.database().db_type, "sqlite");

        // Auth defaults
        assert_eq!(config.auth().enable_api_keys, Some(true));
    }

    #[tokio::test]
    async fn test_default_dev_has_model_list() {
        let config = ProxyConfig::default_dev();

        // Should have at least one model configured
        assert!(
            !config.model_list.is_empty(),
            "Model list should not be empty"
        );
    }

    #[tokio::test]
    async fn test_server_config_accessors() {
        let config = ProxyConfig::default_dev();
        let server = config.server();

        // These should return valid values
        assert!(!server.host.is_empty());
        assert!(server.port > 0);
    }

    #[tokio::test]
    async fn test_database_config_accessors() {
        let config = ProxyConfig::default_dev();
        let db = config.database();

        // Database URL should be set
        assert!(!db.url.is_empty());
        assert!(!db.db_type.is_empty());
    }

    #[tokio::test]
    async fn test_auth_config_accessors() {
        let config = ProxyConfig::default_dev();
        let auth = config.auth();

        // JWT secret should be set
        assert!(!auth.jwt_secret.is_empty());
    }
}

// =============================================================================
// Model Configuration Tests
// =============================================================================

mod model_config {
    use super::*;

    #[tokio::test]
    async fn test_model_list_structure() {
        let config = ProxyConfig::default_dev();

        for model in &config.model_list {
            // Each model should have a name
            assert!(
                !model.model_name.is_empty(),
                "Model name should not be empty"
            );

            // LiteLLM params should have a model
            assert!(
                !model.litellm_params.model.is_empty(),
                "LiteLLM model should not be empty"
            );
        }
    }

    #[tokio::test]
    async fn test_model_lookup() {
        let config = ProxyConfig::default_dev();

        // Should be able to find models by name
        if let Some(first_model) = config.model_list.first() {
            let found = config
                .model_list
                .iter()
                .find(|m| m.model_name == first_model.model_name);

            assert!(found.is_some(), "Should find model by name");
        }
    }
}

// =============================================================================
// YAML Loading Tests
// =============================================================================

mod yaml_loading {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[tokio::test]
    async fn test_load_minimal_config() {
        let yaml = r#"
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        assert_eq!(config.model_list.len(), 1);
        assert_eq!(config.model_list[0].model_name, "gpt-4");
    }

    #[tokio::test]
    async fn test_load_config_with_server_settings() {
        let yaml = r#"
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4

ultrallm_server:
  host: "0.0.0.0"
  port: 8080
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        assert_eq!(config.server().host, "0.0.0.0");
        assert_eq!(config.server().port, 8080);
    }

    #[tokio::test]
    async fn test_load_config_with_database_settings() {
        clear_db_env_overrides();
        let yaml = r#"
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4

database:
  db_type: postgresql
  url: "postgres://localhost/ultrallm"
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        assert_eq!(config.database().db_type, "postgresql");
    }

    #[tokio::test]
    async fn test_load_config_with_rate_limits() {
        let yaml = r#"
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      rpm: 100
      tpm: 50000
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        let model = &config.model_list[0];
        assert_eq!(model.litellm_params.rpm, Some(100));
        assert_eq!(model.litellm_params.tpm, Some(50000));
    }

    #[tokio::test]
    async fn test_invalid_yaml_fails() {
        let yaml = r#"
this is not: valid: yaml: syntax
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let result = ProxyConfig::from_file(file.path().to_str().unwrap()).await;

        assert!(result.is_err(), "Invalid YAML should fail to load");
    }

    #[tokio::test]
    async fn test_missing_file_fails() {
        let result = ProxyConfig::from_file("/nonexistent/path/config.yaml").await;

        assert!(result.is_err(), "Missing file should fail to load");
    }
}

// =============================================================================
// Environment Variable Substitution Tests
// =============================================================================

mod env_substitution {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[tokio::test]
    async fn test_env_var_in_api_key() {
        // Set environment variable
        std::env::set_var("TEST_OPENAI_KEY", "sk-test-12345");

        let yaml = r#"
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4
      api_key: "${TEST_OPENAI_KEY}"
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        // The API key should be substituted
        assert_eq!(
            config.model_list[0].litellm_params.api_key,
            Some("sk-test-12345".to_string())
        );

        // Clean up
        std::env::remove_var("TEST_OPENAI_KEY");
    }

    #[tokio::test]
    async fn test_env_var_in_database_url() {
        clear_db_env_overrides();
        // Set environment variable
        std::env::set_var("TEST_DATABASE_URL", "postgres://test:test@localhost/test");

        let yaml = r#"
model_list:
  - model_name: gpt-4
    litellm_params:
      model: openai/gpt-4

database:
  db_type: postgresql
  url: "${TEST_DATABASE_URL}"
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        assert_eq!(config.database().url, "postgres://test:test@localhost/test");

        // Clean up
        std::env::remove_var("TEST_DATABASE_URL");
    }
}

// =============================================================================
// LiteLLM Compatibility Tests
// =============================================================================

mod litellm_compatibility {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[tokio::test]
    async fn test_litellm_model_format() {
        let yaml = r#"
model_list:
  - model_name: my-gpt4
    litellm_params:
      model: openai/gpt-4
      api_key: sk-test
  - model_name: my-claude
    litellm_params:
      model: anthropic/claude-3-sonnet
      api_key: sk-ant-test
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        assert_eq!(config.model_list.len(), 2);

        // Check provider/model format
        assert!(config.model_list[0]
            .litellm_params
            .model
            .starts_with("openai/"));
        assert!(config.model_list[1]
            .litellm_params
            .model
            .starts_with("anthropic/"));
    }

    #[tokio::test]
    async fn test_litellm_api_base() {
        let yaml = r#"
model_list:
  - model_name: azure-gpt4
    litellm_params:
      model: azure/gpt-4
      api_base: "https://my-azure.openai.azure.com"
      api_key: my-azure-key
"#;

        let mut file = NamedTempFile::new().expect("Failed to create temp file");
        file.write_all(yaml.as_bytes())
            .expect("Failed to write config");

        let config = ProxyConfig::from_file(file.path().to_str().unwrap())
            .await
            .expect("Failed to load config");

        assert_eq!(
            config.model_list[0].litellm_params.api_base,
            Some("https://my-azure.openai.azure.com".to_string())
        );
    }
}
