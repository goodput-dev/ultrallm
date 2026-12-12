#![cfg(feature = "server")]
//! Database repository tests for UltraLLM
//!
//! These tests cover CRUD operations for all database repositories.

use std::sync::Arc;
use ultrallm::proxy::cost::{BudgetEntityType, BudgetLimit, BudgetLimitType};
use ultrallm::proxy::database::{
    CreateApiKey, CreateUser, DatabaseAdapter, DatabaseAdapterFactory, UpdateUser,
};
use uuid::Uuid;

/// Helper to create an in-memory test database
async fn setup_test_db() -> Arc<dyn DatabaseAdapter> {
    let db_url = "sqlite::memory:";
    let database = DatabaseAdapterFactory::create(db_url, None)
        .await
        .expect("Failed to create database");
    database
        .initialize()
        .await
        .expect("Failed to initialize database");
    Arc::from(database)
}

// =============================================================================
// User Repository Tests
// =============================================================================

mod user_repository {
    use super::*;

    #[tokio::test]
    async fn test_create_user() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "create@test.com".to_string(),
            username: "createuser".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        let user = db
            .users()
            .create(create_user)
            .await
            .expect("Failed to create user");

        assert_eq!(user.email, "create@test.com");
        assert_eq!(user.username, "createuser");
        assert!(!user.is_admin);
        assert!(user.is_active);
    }

    #[tokio::test]
    async fn test_create_admin_user() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "admin@test.com".to_string(),
            username: "adminuser".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(true),
        };

        let user = db
            .users()
            .create(create_user)
            .await
            .expect("Failed to create user");

        assert!(user.is_admin);
    }

    #[tokio::test]
    async fn test_find_user_by_email() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "find@test.com".to_string(),
            username: "finduser".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        let created = db
            .users()
            .create(create_user)
            .await
            .expect("Failed to create user");

        let found = db
            .users()
            .find_by_email("find@test.com")
            .await
            .expect("Failed to find user")
            .expect("User not found");

        assert_eq!(found.id, created.id);
        assert_eq!(found.email, created.email);
    }

    #[tokio::test]
    async fn test_find_user_by_email_not_found() {
        let db = setup_test_db().await;

        let result = db
            .users()
            .find_by_email("nonexistent@test.com")
            .await
            .expect("Query should succeed");

        assert!(result.is_none());
    }

    #[tokio::test]
    async fn test_find_user_by_id() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "findid@test.com".to_string(),
            username: "findiduser".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        let created = db
            .users()
            .create(create_user)
            .await
            .expect("Failed to create user");

        let found = db
            .users()
            .find_by_id(created.id)
            .await
            .expect("Failed to find user")
            .expect("User not found");

        assert_eq!(found.id, created.id);
    }

    #[tokio::test]
    async fn test_list_users() {
        let db = setup_test_db().await;

        // Create multiple users
        for i in 0..5 {
            let create_user = CreateUser {
                email: format!("list{}@test.com", i),
                username: format!("listuser{}", i),
                password: "hashed_password".to_string(),
                is_admin: Some(false),
            };
            db.users()
                .create(create_user)
                .await
                .expect("Failed to create user");
        }

        let users = db.users().list(0, 10).await.expect("Failed to list users");

        assert_eq!(users.len(), 5);
    }

    #[tokio::test]
    async fn test_list_users_pagination() {
        let db = setup_test_db().await;

        // Create 10 users
        for i in 0..10 {
            let create_user = CreateUser {
                email: format!("page{}@test.com", i),
                username: format!("pageuser{}", i),
                password: "hashed_password".to_string(),
                is_admin: Some(false),
            };
            db.users()
                .create(create_user)
                .await
                .expect("Failed to create user");
        }

        // Get first page
        let page1 = db.users().list(0, 5).await.expect("Failed to list users");
        assert_eq!(page1.len(), 5);

        // Get second page
        let page2 = db.users().list(5, 5).await.expect("Failed to list users");
        assert_eq!(page2.len(), 5);

        // Ensure different users
        assert_ne!(page1[0].id, page2[0].id);
    }

    #[tokio::test]
    async fn test_update_user() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "update@test.com".to_string(),
            username: "updateuser".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        let user = db
            .users()
            .create(create_user)
            .await
            .expect("Failed to create user");

        // Update user
        let updated = db
            .users()
            .update(
                user.id,
                UpdateUser {
                    email: Some("newemail@test.com".to_string()),
                    username: Some("newusername".to_string()),
                    is_active: None,
                    is_admin: None,
                },
            )
            .await
            .expect("Failed to update user");

        assert_eq!(updated.email, "newemail@test.com");
        assert_eq!(updated.username, "newusername");
    }

    #[tokio::test]
    async fn test_deactivate_user() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "deactivate@test.com".to_string(),
            username: "deactivateuser".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        let user = db
            .users()
            .create(create_user)
            .await
            .expect("Failed to create user");
        assert!(user.is_active);

        // Deactivate
        db.users()
            .update(
                user.id,
                UpdateUser {
                    email: None,
                    username: None,
                    is_active: Some(false),
                    is_admin: None,
                },
            )
            .await
            .expect("Failed to deactivate user");

        let found = db
            .users()
            .find_by_id(user.id)
            .await
            .expect("Failed to find user")
            .expect("User not found");

        assert!(!found.is_active);
    }

    #[tokio::test]
    async fn test_delete_user() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "delete@test.com".to_string(),
            username: "deleteuser".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        let user = db
            .users()
            .create(create_user)
            .await
            .expect("Failed to create user");

        db.users()
            .delete(user.id)
            .await
            .expect("Failed to delete user");

        let found = db
            .users()
            .find_by_id(user.id)
            .await
            .expect("Query should succeed");

        assert!(found.is_none());
    }

    #[tokio::test]
    async fn test_duplicate_email_fails() {
        let db = setup_test_db().await;

        let create_user = CreateUser {
            email: "duplicate@test.com".to_string(),
            username: "user1".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        db.users()
            .create(create_user)
            .await
            .expect("Failed to create user");

        let create_duplicate = CreateUser {
            email: "duplicate@test.com".to_string(),
            username: "user2".to_string(),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        let result = db.users().create(create_duplicate).await;
        assert!(result.is_err(), "Duplicate email should fail");
    }
}

// =============================================================================
// API Key Repository Tests
// =============================================================================

mod api_key_repository {
    use super::*;

    async fn create_test_user(db: &Arc<dyn DatabaseAdapter>) -> Uuid {
        let create_user = CreateUser {
            email: format!("apikey_{}@test.com", Uuid::new_v4()),
            username: format!("apikeyuser_{}", Uuid::new_v4()),
            password: "hashed_password".to_string(),
            is_admin: Some(false),
        };

        db.users()
            .create(create_user)
            .await
            .expect("Failed to create user")
            .id
    }

    #[tokio::test]
    async fn test_create_api_key() {
        let db = setup_test_db().await;
        let user_id = create_test_user(&db).await;

        let create_key = CreateApiKey {
            user_id,
            key_name: "Test Key".to_string(),
            permissions: vec!["read".to_string(), "write".to_string()],
            budget_limit: Some(100.0),
            rate_limit_rpm: Some(60),
            rate_limit_tpm: Some(100000),
            expires_at: None,
            allowed_models: None,
            budget_period: None,
        };

        let key = db
            .api_keys()
            .create(create_key, "test_hash_123".to_string())
            .await
            .expect("Failed to create API key");

        assert_eq!(key.key_name, "Test Key");
        assert_eq!(key.user_id, user_id);
        assert!(key.is_active);
        assert_eq!(key.rate_limit_rpm, Some(60));
    }

    #[tokio::test]
    async fn test_find_api_key_by_hash() {
        let db = setup_test_db().await;
        let user_id = create_test_user(&db).await;

        let key_hash = format!("hash_{}", Uuid::new_v4());
        let create_key = CreateApiKey {
            user_id,
            key_name: "Find by Hash Key".to_string(),
            permissions: vec!["read".to_string()],
            budget_limit: None,
            rate_limit_rpm: Some(60),
            rate_limit_tpm: Some(100000),
            expires_at: None,
            allowed_models: None,
            budget_period: None,
        };

        let created = db
            .api_keys()
            .create(create_key, key_hash.clone())
            .await
            .expect("Failed to create API key");

        let found = db
            .api_keys()
            .find_by_hash(&key_hash)
            .await
            .expect("Failed to find API key")
            .expect("API key not found");

        assert_eq!(found.id, created.id);
    }

    #[tokio::test]
    async fn test_find_api_keys_by_user() {
        let db = setup_test_db().await;
        let user_id = create_test_user(&db).await;

        // Create multiple keys for the user
        for i in 0..3 {
            let create_key = CreateApiKey {
                user_id,
                key_name: format!("User Key {}", i),
                permissions: vec!["read".to_string()],
                budget_limit: None,
                rate_limit_rpm: Some(60),
                rate_limit_tpm: Some(100000),
                expires_at: None,
                allowed_models: None,
                budget_period: None,
            };
            db.api_keys()
                .create(create_key, format!("user_hash_{}", i))
                .await
                .expect("Failed to create API key");
        }

        let keys = db
            .api_keys()
            .find_by_user_id(user_id)
            .await
            .expect("Failed to find API keys");

        assert_eq!(keys.len(), 3);
    }

    #[tokio::test]
    async fn test_deactivate_api_key() {
        let db = setup_test_db().await;
        let user_id = create_test_user(&db).await;

        let create_key = CreateApiKey {
            user_id,
            key_name: "Deactivate Key".to_string(),
            permissions: vec!["read".to_string()],
            budget_limit: None,
            rate_limit_rpm: Some(60),
            rate_limit_tpm: Some(100000),
            expires_at: None,
            allowed_models: None,
            budget_period: None,
        };

        let key = db
            .api_keys()
            .create(create_key, "deactivate_hash".to_string())
            .await
            .expect("Failed to create API key");

        assert!(key.is_active);

        db.api_keys()
            .update(key.id, false)
            .await
            .expect("Failed to deactivate API key");

        let found = db
            .api_keys()
            .find_by_id(key.id)
            .await
            .expect("Failed to find API key")
            .expect("API key not found");

        assert!(!found.is_active);
    }

    #[tokio::test]
    async fn test_update_api_key_last_used() {
        let db = setup_test_db().await;
        let user_id = create_test_user(&db).await;

        let create_key = CreateApiKey {
            user_id,
            key_name: "Last Used Key".to_string(),
            permissions: vec!["read".to_string()],
            budget_limit: None,
            rate_limit_rpm: Some(60),
            rate_limit_tpm: Some(100000),
            expires_at: None,
            allowed_models: None,
            budget_period: None,
        };

        let key = db
            .api_keys()
            .create(create_key, "last_used_hash".to_string())
            .await
            .expect("Failed to create API key");

        assert!(key.last_used_at.is_none());

        db.api_keys()
            .update_last_used(key.id)
            .await
            .expect("Failed to update last used");

        let found = db
            .api_keys()
            .find_by_id(key.id)
            .await
            .expect("Failed to find API key")
            .expect("API key not found");

        assert!(found.last_used_at.is_some());
    }

    #[tokio::test]
    async fn test_list_api_keys() {
        let db = setup_test_db().await;
        let user_id = create_test_user(&db).await;

        // Create multiple keys
        for i in 0..5 {
            let create_key = CreateApiKey {
                user_id,
                key_name: format!("List Key {}", i),
                permissions: vec!["read".to_string()],
                budget_limit: None,
                rate_limit_rpm: Some(60),
                rate_limit_tpm: Some(100000),
                expires_at: None,
                allowed_models: None,
                budget_period: None,
            };
            db.api_keys()
                .create(create_key, format!("list_hash_{}", i))
                .await
                .expect("Failed to create API key");
        }

        let keys = db
            .api_keys()
            .list(0, 10)
            .await
            .expect("Failed to list API keys");

        assert_eq!(keys.len(), 5);
    }
}

// =============================================================================
// Budget Repository Tests
// =============================================================================

mod budget_repository {
    use super::*;

    fn user_budget(user_id: &str, limit_value: f64) -> BudgetLimit {
        BudgetLimit {
            id: Uuid::new_v4(),
            entity_type: BudgetEntityType::User,
            entity_id: user_id.to_string(),
            limit_type: BudgetLimitType::Monthly,
            limit_value,
            current_usage: 0.0,
            reset_at: None,
            created_at: chrono::Utc::now(),
        }
    }

    async fn find_user_budget(db: &Arc<dyn DatabaseAdapter>, id: Uuid) -> BudgetLimit {
        db.budgets()
            .find_by_id(id)
            .await
            .expect("Failed to find budget")
            .expect("Budget not found")
    }

    #[tokio::test]
    async fn test_create_and_find_budget() {
        let db = setup_test_db().await;
        let user_id = Uuid::new_v4().to_string();

        let created = db
            .budgets()
            .create(user_budget(&user_id, 100.0))
            .await
            .expect("Failed to create budget");

        let found = find_user_budget(&db, created.id).await;
        assert!((found.limit_value - 100.0).abs() < f64::EPSILON);
        assert!(found.current_usage.abs() < f64::EPSILON);
        assert!(matches!(found.entity_type, BudgetEntityType::User));
        assert!(matches!(found.limit_type, BudgetLimitType::Monthly));

        let by_entity = db
            .budgets()
            .find_by_entity("User", &user_id)
            .await
            .expect("Failed to find budgets by entity");
        assert_eq!(by_entity.len(), 1);
        assert_eq!(by_entity[0].id, created.id);
    }

    #[tokio::test]
    async fn test_update_usage() {
        let db = setup_test_db().await;
        let user_id = Uuid::new_v4().to_string();

        let budget = db
            .budgets()
            .create(user_budget(&user_id, 100.0))
            .await
            .expect("Failed to create budget");

        db.budgets()
            .update_usage(budget.id, 15.0, chrono::Utc::now())
            .await
            .expect("Failed to update usage");

        let found = find_user_budget(&db, budget.id).await;
        assert!((found.current_usage - 15.0).abs() < f64::EPSILON);
    }

    #[tokio::test]
    async fn test_reset_usage() {
        let db = setup_test_db().await;
        let user_id = Uuid::new_v4().to_string();

        let budget = db
            .budgets()
            .create(user_budget(&user_id, 100.0))
            .await
            .expect("Failed to create budget");

        db.budgets()
            .update_usage(budget.id, 50.0, chrono::Utc::now())
            .await
            .expect("Failed to update usage");

        let next_reset = chrono::Utc::now() + chrono::Duration::days(30);
        db.budgets()
            .reset_usage(budget.id, next_reset)
            .await
            .expect("Failed to reset usage");

        let found = find_user_budget(&db, budget.id).await;
        assert!(found.current_usage.abs() < f64::EPSILON);
        assert!(found.reset_at.is_some());
    }

    #[tokio::test]
    async fn test_delete_budget() {
        let db = setup_test_db().await;
        let user_id = Uuid::new_v4().to_string();

        let budget = db
            .budgets()
            .create(user_budget(&user_id, 10.0))
            .await
            .expect("Failed to create budget");

        db.budgets()
            .delete(budget.id)
            .await
            .expect("Failed to delete budget");

        let found = db
            .budgets()
            .find_by_id(budget.id)
            .await
            .expect("Query should succeed");
        assert!(found.is_none());
    }
}
