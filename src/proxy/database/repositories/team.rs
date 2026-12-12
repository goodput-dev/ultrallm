//! Team repository implementations

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use sqlx::{Pool, Postgres, Row, Sqlite};
use uuid::Uuid;

use super::TeamRepository;
use crate::proxy::database::models::{
    CreateTeam, PublicUser, Team, TeamMember, TeamMemberWithUser, TeamRole, UpdateTeam,
};

/// SQLite team repository
pub struct SqliteTeamRepository {
    pool: Pool<Sqlite>,
}

impl SqliteTeamRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }

    fn role_to_string(role: TeamRole) -> &'static str {
        match role {
            TeamRole::TeamAdmin => "team_admin",
            TeamRole::TeamUser => "team_user",
        }
    }
}

#[async_trait]
impl TeamRepository for SqliteTeamRepository {
    async fn create(
        &self,
        team: CreateTeam,
        organization_id: Uuid,
        created_by: Uuid,
    ) -> Result<Team> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let metadata_json = team.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "INSERT INTO teams (id, organization_id, name, description, is_active, created_by, metadata, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(organization_id.to_string())
        .bind(&team.name)
        .bind(&team.description)
        .bind(true)
        .bind(created_by.to_string())
        .bind(&metadata_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // Add creator as team_admin
        let member_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO team_members (id, team_id, user_id, role, is_active, joined_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(member_id.to_string())
        .bind(id.to_string())
        .bind(created_by.to_string())
        .bind("team_admin")
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(Team {
            id,
            organization_id,
            name: team.name,
            description: team.description,
            is_active: true,
            created_by,
            metadata: metadata_json,
            created_at: now,
            updated_at: now,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Team>> {
        let row = sqlx::query(
            "SELECT id, organization_id, name, description, is_active, created_by, metadata, created_at, updated_at
             FROM teams WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(Team {
                id: Uuid::parse_str(r.get("id"))?,
                organization_id: Uuid::parse_str(r.get("organization_id"))?,
                name: r.get("name"),
                description: r.get("description"),
                is_active: r.get("is_active"),
                created_by: Uuid::parse_str(r.get("created_by"))?,
                metadata: r.get("metadata"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn update(&self, id: Uuid, team: UpdateTeam) -> Result<Team> {
        let now = Utc::now();
        let metadata_json = team.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "UPDATE teams SET name = COALESCE(?, name), description = COALESCE(?, description),
             is_active = COALESCE(?, is_active), metadata = COALESCE(?, metadata),
             updated_at = ? WHERE id = ?",
        )
        .bind(&team.name)
        .bind(&team.description)
        .bind(team.is_active)
        .bind(&metadata_json)
        .bind(now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Team not found after update"))
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM teams WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list_by_organization(&self, organization_id: Uuid) -> Result<Vec<Team>> {
        let rows = sqlx::query(
            "SELECT id, organization_id, name, description, is_active, created_by, metadata, created_at, updated_at
             FROM teams WHERE organization_id = ? AND is_active = 1 ORDER BY name",
        )
        .bind(organization_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Team {
                    id: Uuid::parse_str(r.get("id"))?,
                    organization_id: Uuid::parse_str(r.get("organization_id"))?,
                    name: r.get("name"),
                    description: r.get("description"),
                    is_active: r.get("is_active"),
                    created_by: Uuid::parse_str(r.get("created_by"))?,
                    metadata: r.get("metadata"),
                    created_at: r.get("created_at"),
                    updated_at: r.get("updated_at"),
                })
            })
            .collect()
    }

    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<Team>> {
        let rows = sqlx::query(
            "SELECT t.id, t.organization_id, t.name, t.description, t.is_active, t.created_by, t.metadata, t.created_at, t.updated_at
             FROM teams t
             INNER JOIN team_members tm ON t.id = tm.team_id
             WHERE tm.user_id = ? AND tm.is_active = 1 AND t.is_active = 1
             ORDER BY t.name",
        )
        .bind(user_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Team {
                    id: Uuid::parse_str(r.get("id"))?,
                    organization_id: Uuid::parse_str(r.get("organization_id"))?,
                    name: r.get("name"),
                    description: r.get("description"),
                    is_active: r.get("is_active"),
                    created_by: Uuid::parse_str(r.get("created_by"))?,
                    metadata: r.get("metadata"),
                    created_at: r.get("created_at"),
                    updated_at: r.get("updated_at"),
                })
            })
            .collect()
    }

    async fn count_by_organization(&self, organization_id: Uuid) -> Result<i64> {
        let row = sqlx::query(
            "SELECT COUNT(*) as count FROM teams WHERE organization_id = ? AND is_active = 1",
        )
        .bind(organization_id.to_string())
        .fetch_one(&self.pool)
        .await?;
        Ok(row.get("count"))
    }

    async fn add_member(&self, team_id: Uuid, user_id: Uuid, role: TeamRole) -> Result<TeamMember> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let role_str = Self::role_to_string(role);

        sqlx::query(
            "INSERT INTO team_members (id, team_id, user_id, role, is_active, joined_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(team_id.to_string())
        .bind(user_id.to_string())
        .bind(role_str)
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(TeamMember {
            id,
            team_id,
            user_id,
            role: role_str.to_string(),
            is_active: true,
            joined_at: now,
            created_at: now,
        })
    }

    async fn remove_member(&self, team_id: Uuid, user_id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM team_members WHERE team_id = ? AND user_id = ?")
            .bind(team_id.to_string())
            .bind(user_id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn update_member_role(
        &self,
        team_id: Uuid,
        user_id: Uuid,
        role: TeamRole,
    ) -> Result<TeamMember> {
        let role_str = Self::role_to_string(role);

        sqlx::query("UPDATE team_members SET role = ? WHERE team_id = ? AND user_id = ?")
            .bind(role_str)
            .bind(team_id.to_string())
            .bind(user_id.to_string())
            .execute(&self.pool)
            .await?;

        let row = sqlx::query(
            "SELECT id, team_id, user_id, role, is_active, joined_at, created_at
             FROM team_members WHERE team_id = ? AND user_id = ?",
        )
        .bind(team_id.to_string())
        .bind(user_id.to_string())
        .fetch_one(&self.pool)
        .await?;

        Ok(TeamMember {
            id: Uuid::parse_str(row.get("id"))?,
            team_id: Uuid::parse_str(row.get("team_id"))?,
            user_id: Uuid::parse_str(row.get("user_id"))?,
            role: row.get("role"),
            is_active: row.get("is_active"),
            joined_at: row.get("joined_at"),
            created_at: row.get("created_at"),
        })
    }

    async fn list_members(&self, team_id: Uuid) -> Result<Vec<TeamMemberWithUser>> {
        let rows = sqlx::query(
            "SELECT tm.id, tm.team_id, tm.user_id, tm.role, tm.is_active, tm.joined_at,
                    u.id as u_id, u.email, u.username, u.is_active as u_is_active, u.is_admin, u.created_at as u_created_at, u.updated_at as u_updated_at
             FROM team_members tm
             INNER JOIN users u ON tm.user_id = u.id
             WHERE tm.team_id = ? AND tm.is_active = 1
             ORDER BY tm.joined_at",
        )
        .bind(team_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(TeamMemberWithUser {
                    id: Uuid::parse_str(r.get("id"))?,
                    team_id: Uuid::parse_str(r.get("team_id"))?,
                    user_id: Uuid::parse_str(r.get("user_id"))?,
                    role: r.get("role"),
                    is_active: r.get("is_active"),
                    joined_at: r.get("joined_at"),
                    user: PublicUser {
                        id: Uuid::parse_str(r.get("u_id"))?,
                        email: r.get("email"),
                        username: r.get("username"),
                        is_active: r.get("u_is_active"),
                        is_admin: r.get("is_admin"),
                        created_at: r.get("u_created_at"),
                        updated_at: r.get("u_updated_at"),
                        last_login: None,
                        total_spend: None,
                    },
                })
            })
            .collect()
    }

    async fn get_user_role(&self, team_id: Uuid, user_id: Uuid) -> Result<Option<TeamRole>> {
        let row = sqlx::query(
            "SELECT role FROM team_members
             WHERE team_id = ? AND user_id = ? AND is_active = 1",
        )
        .bind(team_id.to_string())
        .bind(user_id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.and_then(|r| {
            let role_str: String = r.get("role");
            TeamRole::from_str(&role_str)
        }))
    }

    async fn is_member(&self, team_id: Uuid, user_id: Uuid) -> Result<bool> {
        let row = sqlx::query(
            "SELECT 1 FROM team_members
             WHERE team_id = ? AND user_id = ? AND is_active = 1",
        )
        .bind(team_id.to_string())
        .bind(user_id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.is_some())
    }
}

/// PostgreSQL team repository
pub struct PostgresTeamRepository {
    pool: Pool<Postgres>,
}

impl PostgresTeamRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }

    fn role_to_string(role: TeamRole) -> &'static str {
        match role {
            TeamRole::TeamAdmin => "team_admin",
            TeamRole::TeamUser => "team_user",
        }
    }
}

#[async_trait]
impl TeamRepository for PostgresTeamRepository {
    async fn create(
        &self,
        team: CreateTeam,
        organization_id: Uuid,
        created_by: Uuid,
    ) -> Result<Team> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let metadata_json = team.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "INSERT INTO teams (id, organization_id, name, description, is_active, created_by, metadata, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(id)
        .bind(organization_id)
        .bind(&team.name)
        .bind(&team.description)
        .bind(true)
        .bind(created_by)
        .bind(&metadata_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // Add creator as team_admin
        let member_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO team_members (id, team_id, user_id, role, is_active, joined_at, created_at)
             VALUES ($1, $2, $3, $4::team_role, $5, $6, $7)",
        )
        .bind(member_id)
        .bind(id)
        .bind(created_by)
        .bind("team_admin")
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(Team {
            id,
            organization_id,
            name: team.name,
            description: team.description,
            is_active: true,
            created_by,
            metadata: metadata_json,
            created_at: now,
            updated_at: now,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Team>> {
        let row = sqlx::query(
            "SELECT id, organization_id, name, description, is_active, created_by, metadata, created_at, updated_at
             FROM teams WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(Team {
                id: r.get("id"),
                organization_id: r.get("organization_id"),
                name: r.get("name"),
                description: r.get("description"),
                is_active: r.get("is_active"),
                created_by: r.get("created_by"),
                metadata: r.get("metadata"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })),
            None => Ok(None),
        }
    }

    async fn update(&self, id: Uuid, team: UpdateTeam) -> Result<Team> {
        let now = Utc::now();
        let metadata_json = team.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "UPDATE teams SET name = COALESCE($1, name), description = COALESCE($2, description),
             is_active = COALESCE($3, is_active), metadata = COALESCE($4, metadata),
             updated_at = $5 WHERE id = $6",
        )
        .bind(&team.name)
        .bind(&team.description)
        .bind(team.is_active)
        .bind(&metadata_json)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Team not found after update"))
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM teams WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list_by_organization(&self, organization_id: Uuid) -> Result<Vec<Team>> {
        let rows = sqlx::query(
            "SELECT id, organization_id, name, description, is_active, created_by, metadata, created_at, updated_at
             FROM teams WHERE organization_id = $1 AND is_active = TRUE ORDER BY name",
        )
        .bind(organization_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Team {
                    id: r.get("id"),
                    organization_id: r.get("organization_id"),
                    name: r.get("name"),
                    description: r.get("description"),
                    is_active: r.get("is_active"),
                    created_by: r.get("created_by"),
                    metadata: r.get("metadata"),
                    created_at: r.get("created_at"),
                    updated_at: r.get("updated_at"),
                })
            })
            .collect()
    }

    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<Team>> {
        let rows = sqlx::query(
            "SELECT t.id, t.organization_id, t.name, t.description, t.is_active, t.created_by, t.metadata, t.created_at, t.updated_at
             FROM teams t
             INNER JOIN team_members tm ON t.id = tm.team_id
             WHERE tm.user_id = $1 AND tm.is_active = TRUE AND t.is_active = TRUE
             ORDER BY t.name",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Team {
                    id: r.get("id"),
                    organization_id: r.get("organization_id"),
                    name: r.get("name"),
                    description: r.get("description"),
                    is_active: r.get("is_active"),
                    created_by: r.get("created_by"),
                    metadata: r.get("metadata"),
                    created_at: r.get("created_at"),
                    updated_at: r.get("updated_at"),
                })
            })
            .collect()
    }

    async fn count_by_organization(&self, organization_id: Uuid) -> Result<i64> {
        let row = sqlx::query(
            "SELECT COUNT(*) as count FROM teams WHERE organization_id = $1 AND is_active = TRUE",
        )
        .bind(organization_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(row.get("count"))
    }

    async fn add_member(&self, team_id: Uuid, user_id: Uuid, role: TeamRole) -> Result<TeamMember> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let role_str = Self::role_to_string(role);

        sqlx::query(
            "INSERT INTO team_members (id, team_id, user_id, role, is_active, joined_at, created_at)
             VALUES ($1, $2, $3, $4::team_role, $5, $6, $7)",
        )
        .bind(id)
        .bind(team_id)
        .bind(user_id)
        .bind(role_str)
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(TeamMember {
            id,
            team_id,
            user_id,
            role: role_str.to_string(),
            is_active: true,
            joined_at: now,
            created_at: now,
        })
    }

    async fn remove_member(&self, team_id: Uuid, user_id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM team_members WHERE team_id = $1 AND user_id = $2")
            .bind(team_id)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn update_member_role(
        &self,
        team_id: Uuid,
        user_id: Uuid,
        role: TeamRole,
    ) -> Result<TeamMember> {
        let role_str = Self::role_to_string(role);

        sqlx::query(
            "UPDATE team_members SET role = $1::team_role WHERE team_id = $2 AND user_id = $3",
        )
        .bind(role_str)
        .bind(team_id)
        .bind(user_id)
        .execute(&self.pool)
        .await?;

        let row = sqlx::query(
            "SELECT id, team_id, user_id, role::text, is_active, joined_at, created_at
             FROM team_members WHERE team_id = $1 AND user_id = $2",
        )
        .bind(team_id)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;

        Ok(TeamMember {
            id: row.get("id"),
            team_id: row.get("team_id"),
            user_id: row.get("user_id"),
            role: row.get("role"),
            is_active: row.get("is_active"),
            joined_at: row.get("joined_at"),
            created_at: row.get("created_at"),
        })
    }

    async fn list_members(&self, team_id: Uuid) -> Result<Vec<TeamMemberWithUser>> {
        let rows = sqlx::query(
            "SELECT tm.id, tm.team_id, tm.user_id, tm.role::text, tm.is_active, tm.joined_at,
                    u.id as u_id, u.email, u.username, u.is_active as u_is_active, u.is_admin, u.created_at as u_created_at, u.updated_at as u_updated_at
             FROM team_members tm
             INNER JOIN users u ON tm.user_id = u.id
             WHERE tm.team_id = $1 AND tm.is_active = TRUE
             ORDER BY tm.joined_at",
        )
        .bind(team_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(TeamMemberWithUser {
                    id: r.get("id"),
                    team_id: r.get("team_id"),
                    user_id: r.get("user_id"),
                    role: r.get("role"),
                    is_active: r.get("is_active"),
                    joined_at: r.get("joined_at"),
                    user: PublicUser {
                        id: r.get("u_id"),
                        email: r.get("email"),
                        username: r.get("username"),
                        is_active: r.get("u_is_active"),
                        is_admin: r.get("is_admin"),
                        created_at: r.get("u_created_at"),
                        updated_at: r.get("u_updated_at"),
                        last_login: None,
                        total_spend: None,
                    },
                })
            })
            .collect()
    }

    async fn get_user_role(&self, team_id: Uuid, user_id: Uuid) -> Result<Option<TeamRole>> {
        let row = sqlx::query(
            "SELECT role::text FROM team_members
             WHERE team_id = $1 AND user_id = $2 AND is_active = TRUE",
        )
        .bind(team_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.and_then(|r| {
            let role_str: String = r.get("role");
            TeamRole::from_str(&role_str)
        }))
    }

    async fn is_member(&self, team_id: Uuid, user_id: Uuid) -> Result<bool> {
        let row = sqlx::query(
            "SELECT 1 FROM team_members
             WHERE team_id = $1 AND user_id = $2 AND is_active = TRUE",
        )
        .bind(team_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.is_some())
    }
}
