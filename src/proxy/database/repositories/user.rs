//! User repository implementations

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use sqlx::{Pool, Postgres, Row, Sqlite};
use uuid::Uuid;

use super::UserRepository;
use crate::proxy::database::models::{CreateUser, UpdateUser, User};

/// SQLite user repository
pub struct SqliteUserRepository {
    pool: Pool<Sqlite>,
}

impl SqliteUserRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UserRepository for SqliteUserRepository {
    async fn create(&self, user: CreateUser) -> Result<User> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let is_admin = user.is_admin.unwrap_or(false);

        sqlx::query(
            "INSERT INTO users (id, email, username, password_hash, is_active, is_admin, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)"
        )
        .bind(id.to_string())
        .bind(&user.email)
        .bind(&user.username)
        .bind(&user.password)
        .bind(true)
        .bind(is_admin)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(User {
            id,
            email: user.email,
            username: user.username,
            password_hash: user.password,
            is_active: true,
            is_admin,
            created_at: now,
            updated_at: now,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(User {
                id: Uuid::parse_str(r.get("id"))?,
                email: r.get("email"),
                username: r.get("username"),
                password_hash: r.get("password_hash"),
                is_active: r.get("is_active"),
                is_admin: r.get("is_admin"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users WHERE email = ?",
        )
        .bind(email)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(User {
                id: Uuid::parse_str(r.get("id"))?,
                email: r.get("email"),
                username: r.get("username"),
                password_hash: r.get("password_hash"),
                is_active: r.get("is_active"),
                is_admin: r.get("is_admin"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users WHERE username = ?",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(User {
                id: Uuid::parse_str(r.get("id"))?,
                email: r.get("email"),
                username: r.get("username"),
                password_hash: r.get("password_hash"),
                is_active: r.get("is_active"),
                is_admin: r.get("is_admin"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn update(&self, id: Uuid, user: UpdateUser) -> Result<User> {
        let now = Utc::now();

        sqlx::query(
            "UPDATE users SET email = COALESCE(?, email), username = COALESCE(?, username),
             is_active = COALESCE(?, is_active), is_admin = COALESCE(?, is_admin),
             updated_at = ? WHERE id = ?",
        )
        .bind(&user.email)
        .bind(&user.username)
        .bind(user.is_active)
        .bind(user.is_admin)
        .bind(now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("User not found after update"))
    }

    async fn update_password(&self, id: Uuid, password_hash: String) -> Result<()> {
        let now = Utc::now();
        sqlx::query("UPDATE users SET password_hash = ?, updated_at = ? WHERE id = ?")
            .bind(password_hash)
            .bind(now)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM users WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<User>> {
        let rows = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users ORDER BY created_at DESC LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(User {
                    id: Uuid::parse_str(r.get("id"))?,
                    email: r.get("email"),
                    username: r.get("username"),
                    password_hash: r.get("password_hash"),
                    is_active: r.get("is_active"),
                    is_admin: r.get("is_admin"),
                    created_at: r.get("created_at"),
                    updated_at: r.get("updated_at"),
                })
            })
            .collect()
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM users")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }
}

/// PostgreSQL user repository
pub struct PostgresUserRepository {
    pool: Pool<Postgres>,
}

impl PostgresUserRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UserRepository for PostgresUserRepository {
    async fn create(&self, user: CreateUser) -> Result<User> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let is_admin = user.is_admin.unwrap_or(false);

        sqlx::query(
            "INSERT INTO users (id, email, username, password_hash, is_active, is_admin, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"
        )
        .bind(id)
        .bind(&user.email)
        .bind(&user.username)
        .bind(&user.password)
        .bind(true)
        .bind(is_admin)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(User {
            id,
            email: user.email,
            username: user.username,
            password_hash: user.password,
            is_active: true,
            is_admin,
            created_at: now,
            updated_at: now,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(User {
                id: r.get("id"),
                email: r.get("email"),
                username: r.get("username"),
                password_hash: r.get("password_hash"),
                is_active: r.get("is_active"),
                is_admin: r.get("is_admin"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_email(&self, email: &str) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users WHERE email = $1",
        )
        .bind(email)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(User {
                id: r.get("id"),
                email: r.get("email"),
                username: r.get("username"),
                password_hash: r.get("password_hash"),
                is_active: r.get("is_active"),
                is_admin: r.get("is_admin"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users WHERE username = $1",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(User {
                id: r.get("id"),
                email: r.get("email"),
                username: r.get("username"),
                password_hash: r.get("password_hash"),
                is_active: r.get("is_active"),
                is_admin: r.get("is_admin"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn update(&self, id: Uuid, user: UpdateUser) -> Result<User> {
        let now = Utc::now();

        sqlx::query(
            "UPDATE users SET email = COALESCE($1, email), username = COALESCE($2, username),
             is_active = COALESCE($3, is_active), is_admin = COALESCE($4, is_admin),
             updated_at = $5 WHERE id = $6",
        )
        .bind(&user.email)
        .bind(&user.username)
        .bind(user.is_active)
        .bind(user.is_admin)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("User not found after update"))
    }

    async fn update_password(&self, id: Uuid, password_hash: String) -> Result<()> {
        let now = Utc::now();
        sqlx::query("UPDATE users SET password_hash = $1, updated_at = $2 WHERE id = $3")
            .bind(password_hash)
            .bind(now)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<User>> {
        let rows = sqlx::query(
            "SELECT id, email, username, password_hash, is_active, is_admin, created_at, updated_at
             FROM users ORDER BY created_at DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(User {
                    id: r.get("id"),
                    email: r.get("email"),
                    username: r.get("username"),
                    password_hash: r.get("password_hash"),
                    is_active: r.get("is_active"),
                    is_admin: r.get("is_admin"),
                    created_at: r.get("created_at"),
                    updated_at: r.get("updated_at"),
                })
            })
            .collect()
    }

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM users")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }
}
