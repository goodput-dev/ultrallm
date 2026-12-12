#![cfg(feature = "server")]
//! Integration tests for UltraLLM
//!
//! These tests verify that the core functionality works end-to-end.
//! Note: These tests require a running database and valid API keys in environment variables.

use std::sync::Arc;
use ultrallm::proxy::{
    auth::AuthService,
    config::ProxyConfig,
    database::{CreateUser, DatabaseAdapter, DatabaseAdapterFactory},
};

#[tokio::test]
async fn test_database_initialization() {
    // Create in-memory SQLite database for testing
    let db_url = "sqlite::memory:";

    let database = DatabaseAdapterFactory::create(db_url, None)
        .await
        .expect("Failed to create database");

    database
        .initialize()
        .await
        .expect("Failed to initialize database");

    // Verify database is accessible by creating a test query
    // If we can call users() without panic, the database is initialized
    let _users_repo = database.users();
}

#[tokio::test]
async fn test_user_creation_and_retrieval() {
    // Setup
    let db_url = "sqlite::memory:";
    let database = DatabaseAdapterFactory::create(db_url, None)
        .await
        .expect("Failed to create database");
    database
        .initialize()
        .await
        .expect("Failed to initialize database");

    // Create user
    let create_user = CreateUser {
        email: "test@example.com".to_string(),
        username: "testuser".to_string(),
        password: "hashed_password".to_string(),
        is_admin: Some(false),
    };

    let user = database
        .users()
        .create(create_user)
        .await
        .expect("Failed to create user");

    assert_eq!(user.email, "test@example.com");
    assert_eq!(user.username, "testuser");
    assert!(user.is_active);

    // Retrieve user
    let retrieved = database
        .users()
        .find_by_email("test@example.com")
        .await
        .expect("Failed to retrieve user")
        .expect("User not found");

    assert_eq!(retrieved.id, user.id);
    assert_eq!(retrieved.email, user.email);
}

#[tokio::test]
async fn test_auth_service_registration() {
    // Setup
    let db_url = "sqlite::memory:";
    let database: Arc<dyn DatabaseAdapter> = Arc::from(
        DatabaseAdapterFactory::create(db_url, None)
            .await
            .expect("Failed to create database"),
    );
    database
        .initialize()
        .await
        .expect("Failed to initialize database");

    let auth_service = AuthService::new(
        "test_secret_key_for_jwt".to_string(),
        None, // api_key_secret
        3600,
        None, // master_key
        database.clone(),
    )
    .unwrap();

    // Register user
    let user = auth_service
        .register(
            "newuser@example.com".to_string(),
            "newusername".to_string(),
            "password123".to_string(),
            false,
        )
        .await
        .expect("Failed to register user");

    assert_eq!(user.email, "newuser@example.com");
    assert_eq!(user.username, "newusername");
    assert!(!user.is_admin);
}

#[tokio::test]
async fn test_auth_service_login() {
    // Setup
    let db_url = "sqlite::memory:";
    let database: Arc<dyn DatabaseAdapter> = Arc::from(
        DatabaseAdapterFactory::create(db_url, None)
            .await
            .expect("Failed to create database"),
    );
    database
        .initialize()
        .await
        .expect("Failed to initialize database");

    let auth_service = AuthService::new(
        "test_secret_key_for_jwt".to_string(),
        None, // api_key_secret
        3600,
        None, // master_key
        database.clone(),
    )
    .unwrap();

    // Register user first
    auth_service
        .register(
            "logintest@example.com".to_string(),
            "loginuser".to_string(),
            "password123".to_string(),
            false,
        )
        .await
        .expect("Failed to register user");

    // Login
    let result = auth_service
        .login("logintest@example.com", "password123")
        .await;

    assert!(
        result.is_ok(),
        "Login should succeed with correct credentials"
    );
    let (token, user) = result.unwrap();

    assert!(!token.is_empty(), "JWT token should not be empty");
    assert_eq!(user.email, "logintest@example.com");
}

#[tokio::test]
async fn test_api_key_creation() {
    // Setup
    let db_url = "sqlite::memory:";
    let database: Arc<dyn DatabaseAdapter> = Arc::from(
        DatabaseAdapterFactory::create(db_url, None)
            .await
            .expect("Failed to create database"),
    );
    database
        .initialize()
        .await
        .expect("Failed to initialize database");

    let auth_service = AuthService::new(
        "test_secret_key_for_jwt".to_string(),
        None, // api_key_secret
        3600,
        None, // master_key
        database.clone(),
    )
    .unwrap();

    // Register user first
    let user = auth_service
        .register(
            "apikey@example.com".to_string(),
            "apikeyuser".to_string(),
            "password123".to_string(),
            false,
        )
        .await
        .expect("Failed to register user");

    // Create API key
    let (api_key, api_key_record) = auth_service
        .create_api_key(
            user.id,
            "Test API Key".to_string(),
            vec!["chat:read".to_string(), "chat:write".to_string()],
            None,
            Some(60),
            Some(100000),
            None,
        )
        .await
        .expect("Failed to create API key");

    assert!(
        api_key.starts_with("sk-"),
        "API key should start with 'sk-'"
    );
    assert_eq!(api_key_record.key_name, "Test API Key");
    assert_eq!(api_key_record.user_id, user.id);
    assert!(api_key_record.is_active);
}

#[tokio::test]
async fn test_api_key_verification() {
    // Setup
    let db_url = "sqlite::memory:";
    let database: Arc<dyn DatabaseAdapter> = Arc::from(
        DatabaseAdapterFactory::create(db_url, None)
            .await
            .expect("Failed to create database"),
    );
    database
        .initialize()
        .await
        .expect("Failed to initialize database");

    let auth_service = AuthService::new(
        "test_secret_key_for_jwt".to_string(),
        None, // api_key_secret
        3600,
        None, // master_key
        database.clone(),
    )
    .unwrap();

    // Register user and create API key
    let user = auth_service
        .register(
            "verify@example.com".to_string(),
            "verifyuser".to_string(),
            "password123".to_string(),
            false,
        )
        .await
        .expect("Failed to register user");

    let (api_key, _) = auth_service
        .create_api_key(
            user.id,
            "Verification Test Key".to_string(),
            vec!["chat_completions".to_string(), "read_models".to_string()],
            None,
            Some(60),
            Some(100000),
            None,
        )
        .await
        .expect("Failed to create API key");

    // Verify API key
    let context = auth_service
        .verify_api_key(&api_key)
        .await
        .expect("Failed to verify API key");

    assert_eq!(context.user_id, Some(user.id));
    // Verify permissions - the context should have the permissions from the API key
    assert!(!context.permissions.is_empty());
}

#[tokio::test]
async fn test_config_loading() {
    // Test development configuration
    let config = ProxyConfig::default_dev();

    assert_eq!(config.server().host, "127.0.0.1");
    assert_eq!(config.server().port, 4000);
    assert_eq!(config.database().db_type, "sqlite");
    assert_eq!(config.auth().enable_api_keys, Some(true));
}
