//! Admin CLI tools

use anyhow::Result;

use super::auth::AuthService;
use super::database::DatabaseAdapter;

/// Admin operations for CLI
pub struct AdminService {
    database: std::sync::Arc<dyn DatabaseAdapter>,
    auth_service: std::sync::Arc<AuthService>,
}

impl AdminService {
    pub fn new(
        database: std::sync::Arc<dyn DatabaseAdapter>,
        auth_service: std::sync::Arc<AuthService>,
    ) -> Self {
        Self {
            database,
            auth_service,
        }
    }

    /// Create a new user via CLI
    pub async fn create_user(
        &self,
        email: String,
        username: String,
        password: String,
        is_admin: bool,
    ) -> Result<()> {
        let user = self
            .auth_service
            .register(email, username, password, is_admin)
            .await?;
        println!(
            "User created successfully: {} ({})",
            user.username, user.email
        );
        Ok(())
    }

    /// Create an API key via CLI
    pub async fn create_api_key(
        &self,
        user_email: String,
        name: String,
        permissions: Vec<String>,
    ) -> Result<()> {
        // Find user by email
        let user = self
            .database
            .users()
            .find_by_email(&user_email)
            .await?
            .ok_or_else(|| anyhow::anyhow!("User not found: {}", user_email))?;

        let (key, _) = self
            .auth_service
            .create_api_key(
                user.id,
                name,
                permissions,
                None, // No budget
                None, // No rate limit
                None, // No rate limit
                None, // No expiry
            )
            .await?;

        println!("API key created: {}", key);
        Ok(())
    }

    /// List all users
    pub async fn list_users(&self) -> Result<()> {
        let users = self.database.users().list(0, 100).await?;
        println!("Users:");
        for user in users {
            println!("  {} - {} ({})", user.id, user.username, user.email);
        }
        Ok(())
    }

    /// List API keys
    pub async fn list_api_keys(&self, user_email: Option<String>) -> Result<()> {
        if let Some(email) = user_email {
            let user = self
                .database
                .users()
                .find_by_email(&email)
                .await?
                .ok_or_else(|| anyhow::anyhow!("User not found: {}", email))?;

            let api_keys = self.database.api_keys().find_by_user_id(user.id).await?;
            println!("API keys for {}:", email);
            for key in api_keys {
                println!("  {} - {}", key.id, key.key_name);
            }
        } else {
            let api_keys = self.database.api_keys().list(0, 100).await?;
            println!("All API keys:");
            for key in api_keys {
                println!("  {} - {}", key.id, key.key_name);
            }
        }
        Ok(())
    }
}
