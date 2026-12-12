//! Organization repository implementations

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;
use sqlx::{Pool, Postgres, Row, Sqlite};
use uuid::Uuid;

use super::OrganizationRepository;
use crate::proxy::database::models::{
    CreateOrganization, Organization, OrganizationMember, OrganizationMemberWithUser,
    OrganizationRole, PublicUser, UpdateOrganization,
};

/// Generate a slug from a name
fn generate_slug(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// SQLite organization repository
pub struct SqliteOrganizationRepository {
    pool: Pool<Sqlite>,
}

impl SqliteOrganizationRepository {
    pub fn new(pool: Pool<Sqlite>) -> Self {
        Self { pool }
    }

    fn role_to_string(role: OrganizationRole) -> &'static str {
        match role {
            OrganizationRole::OrgAdmin => "org_admin",
            OrganizationRole::OrgMember => "org_member",
            OrganizationRole::OrgBillingAdmin => "org_billing_admin",
        }
    }
}

#[async_trait]
impl OrganizationRepository for SqliteOrganizationRepository {
    async fn create(&self, org: CreateOrganization, created_by: Uuid) -> Result<Organization> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let slug = org.slug.unwrap_or_else(|| generate_slug(&org.name));
        let metadata_json = org.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "INSERT INTO organizations (id, name, slug, description, is_active, created_by, metadata, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(&org.name)
        .bind(&slug)
        .bind(&org.description)
        .bind(true)
        .bind(created_by.to_string())
        .bind(&metadata_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // Add creator as org_admin
        let member_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO organization_members (id, organization_id, user_id, role, is_active, joined_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(member_id.to_string())
        .bind(id.to_string())
        .bind(created_by.to_string())
        .bind("org_admin")
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(Organization {
            id,
            name: org.name,
            slug,
            description: org.description,
            is_active: true,
            created_by,
            metadata: metadata_json,
            created_at: now,
            updated_at: now,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Organization>> {
        let row = sqlx::query(
            "SELECT id, name, slug, description, is_active, created_by, metadata, created_at, updated_at
             FROM organizations WHERE id = ?",
        )
        .bind(id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(Organization {
                id: Uuid::parse_str(r.get("id"))?,
                name: r.get("name"),
                slug: r.get("slug"),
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

    async fn find_by_slug(&self, slug: &str) -> Result<Option<Organization>> {
        let row = sqlx::query(
            "SELECT id, name, slug, description, is_active, created_by, metadata, created_at, updated_at
             FROM organizations WHERE slug = ?",
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(Organization {
                id: Uuid::parse_str(r.get("id"))?,
                name: r.get("name"),
                slug: r.get("slug"),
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

    async fn update(&self, id: Uuid, org: UpdateOrganization) -> Result<Organization> {
        let now = Utc::now();
        let metadata_json = org.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "UPDATE organizations SET name = COALESCE(?, name), description = COALESCE(?, description),
             is_active = COALESCE(?, is_active), metadata = COALESCE(?, metadata),
             updated_at = ? WHERE id = ?",
        )
        .bind(&org.name)
        .bind(&org.description)
        .bind(org.is_active)
        .bind(&metadata_json)
        .bind(now)
        .bind(id.to_string())
        .execute(&self.pool)
        .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Organization not found after update"))
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM organizations WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<Organization>> {
        let rows = sqlx::query(
            "SELECT id, name, slug, description, is_active, created_by, metadata, created_at, updated_at
             FROM organizations WHERE is_active = 1 ORDER BY created_at DESC LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Organization {
                    id: Uuid::parse_str(r.get("id"))?,
                    name: r.get("name"),
                    slug: r.get("slug"),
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

    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<Organization>> {
        let rows = sqlx::query(
            "SELECT o.id, o.name, o.slug, o.description, o.is_active, o.created_by, o.metadata, o.created_at, o.updated_at
             FROM organizations o
             INNER JOIN organization_members om ON o.id = om.organization_id
             WHERE om.user_id = ? AND om.is_active = 1 AND o.is_active = 1
             ORDER BY o.name",
        )
        .bind(user_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Organization {
                    id: Uuid::parse_str(r.get("id"))?,
                    name: r.get("name"),
                    slug: r.get("slug"),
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

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM organizations WHERE is_active = 1")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }

    async fn add_member(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
        role: OrganizationRole,
    ) -> Result<OrganizationMember> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let role_str = Self::role_to_string(role);

        sqlx::query(
            "INSERT INTO organization_members (id, organization_id, user_id, role, is_active, joined_at, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(organization_id.to_string())
        .bind(user_id.to_string())
        .bind(role_str)
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(OrganizationMember {
            id,
            organization_id,
            user_id,
            role: role_str.to_string(),
            is_active: true,
            joined_at: now,
            created_at: now,
        })
    }

    async fn remove_member(&self, organization_id: Uuid, user_id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM organization_members WHERE organization_id = ? AND user_id = ?")
            .bind(organization_id.to_string())
            .bind(user_id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn update_member_role(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
        role: OrganizationRole,
    ) -> Result<OrganizationMember> {
        let role_str = Self::role_to_string(role);

        sqlx::query(
            "UPDATE organization_members SET role = ? WHERE organization_id = ? AND user_id = ?",
        )
        .bind(role_str)
        .bind(organization_id.to_string())
        .bind(user_id.to_string())
        .execute(&self.pool)
        .await?;

        let row = sqlx::query(
            "SELECT id, organization_id, user_id, role, is_active, joined_at, created_at
             FROM organization_members WHERE organization_id = ? AND user_id = ?",
        )
        .bind(organization_id.to_string())
        .bind(user_id.to_string())
        .fetch_one(&self.pool)
        .await?;

        Ok(OrganizationMember {
            id: Uuid::parse_str(row.get("id"))?,
            organization_id: Uuid::parse_str(row.get("organization_id"))?,
            user_id: Uuid::parse_str(row.get("user_id"))?,
            role: row.get("role"),
            is_active: row.get("is_active"),
            joined_at: row.get("joined_at"),
            created_at: row.get("created_at"),
        })
    }

    async fn list_members(&self, organization_id: Uuid) -> Result<Vec<OrganizationMemberWithUser>> {
        let rows = sqlx::query(
            "SELECT om.id, om.organization_id, om.user_id, om.role, om.is_active, om.joined_at,
                    u.id as u_id, u.email, u.username, u.is_active as u_is_active, u.is_admin, u.created_at as u_created_at, u.updated_at as u_updated_at
             FROM organization_members om
             INNER JOIN users u ON om.user_id = u.id
             WHERE om.organization_id = ? AND om.is_active = 1
             ORDER BY om.joined_at",
        )
        .bind(organization_id.to_string())
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(OrganizationMemberWithUser {
                    id: Uuid::parse_str(r.get("id"))?,
                    organization_id: Uuid::parse_str(r.get("organization_id"))?,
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

    async fn get_user_role(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
    ) -> Result<Option<OrganizationRole>> {
        let row = sqlx::query(
            "SELECT role FROM organization_members
             WHERE organization_id = ? AND user_id = ? AND is_active = 1",
        )
        .bind(organization_id.to_string())
        .bind(user_id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.and_then(|r| {
            let role_str: String = r.get("role");
            OrganizationRole::from_str(&role_str)
        }))
    }

    async fn is_member(&self, organization_id: Uuid, user_id: Uuid) -> Result<bool> {
        let row = sqlx::query(
            "SELECT 1 FROM organization_members
             WHERE organization_id = ? AND user_id = ? AND is_active = 1",
        )
        .bind(organization_id.to_string())
        .bind(user_id.to_string())
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.is_some())
    }
}

/// PostgreSQL organization repository
pub struct PostgresOrganizationRepository {
    pool: Pool<Postgres>,
}

impl PostgresOrganizationRepository {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }

    fn role_to_string(role: OrganizationRole) -> &'static str {
        match role {
            OrganizationRole::OrgAdmin => "org_admin",
            OrganizationRole::OrgMember => "org_member",
            OrganizationRole::OrgBillingAdmin => "org_billing_admin",
        }
    }
}

#[async_trait]
impl OrganizationRepository for PostgresOrganizationRepository {
    async fn create(&self, org: CreateOrganization, created_by: Uuid) -> Result<Organization> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let slug = org.slug.unwrap_or_else(|| generate_slug(&org.name));
        let metadata_json = org.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "INSERT INTO organizations (id, name, slug, description, is_active, created_by, metadata, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(id)
        .bind(&org.name)
        .bind(&slug)
        .bind(&org.description)
        .bind(true)
        .bind(created_by)
        .bind(&metadata_json)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // Add creator as org_admin
        let member_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO organization_members (id, organization_id, user_id, role, is_active, joined_at, created_at)
             VALUES ($1, $2, $3, $4::organization_role, $5, $6, $7)",
        )
        .bind(member_id)
        .bind(id)
        .bind(created_by)
        .bind("org_admin")
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(Organization {
            id,
            name: org.name,
            slug,
            description: org.description,
            is_active: true,
            created_by,
            metadata: metadata_json,
            created_at: now,
            updated_at: now,
        })
    }

    async fn find_by_id(&self, id: Uuid) -> Result<Option<Organization>> {
        let row = sqlx::query(
            "SELECT id, name, slug, description, is_active, created_by, metadata, created_at, updated_at
             FROM organizations WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(Organization {
                id: r.get("id"),
                name: r.get("name"),
                slug: r.get("slug"),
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

    async fn find_by_slug(&self, slug: &str) -> Result<Option<Organization>> {
        let row = sqlx::query(
            "SELECT id, name, slug, description, is_active, created_by, metadata, created_at, updated_at
             FROM organizations WHERE slug = $1",
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(Organization {
                id: r.get("id"),
                name: r.get("name"),
                slug: r.get("slug"),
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

    async fn update(&self, id: Uuid, org: UpdateOrganization) -> Result<Organization> {
        let now = Utc::now();
        let metadata_json = org.metadata.and_then(|m| serde_json::to_string(&m).ok());

        sqlx::query(
            "UPDATE organizations SET name = COALESCE($1, name), description = COALESCE($2, description),
             is_active = COALESCE($3, is_active), metadata = COALESCE($4, metadata),
             updated_at = $5 WHERE id = $6",
        )
        .bind(&org.name)
        .bind(&org.description)
        .bind(org.is_active)
        .bind(&metadata_json)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await?;

        self.find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Organization not found after update"))
    }

    async fn delete(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM organizations WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list(&self, offset: i64, limit: i64) -> Result<Vec<Organization>> {
        let rows = sqlx::query(
            "SELECT id, name, slug, description, is_active, created_by, metadata, created_at, updated_at
             FROM organizations WHERE is_active = TRUE ORDER BY created_at DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Organization {
                    id: r.get("id"),
                    name: r.get("name"),
                    slug: r.get("slug"),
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

    async fn list_for_user(&self, user_id: Uuid) -> Result<Vec<Organization>> {
        let rows = sqlx::query(
            "SELECT o.id, o.name, o.slug, o.description, o.is_active, o.created_by, o.metadata, o.created_at, o.updated_at
             FROM organizations o
             INNER JOIN organization_members om ON o.id = om.organization_id
             WHERE om.user_id = $1 AND om.is_active = TRUE AND o.is_active = TRUE
             ORDER BY o.name",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(Organization {
                    id: r.get("id"),
                    name: r.get("name"),
                    slug: r.get("slug"),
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

    async fn count(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as count FROM organizations WHERE is_active = TRUE")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get("count"))
    }

    async fn add_member(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
        role: OrganizationRole,
    ) -> Result<OrganizationMember> {
        let id = Uuid::new_v4();
        let now = Utc::now();
        let role_str = Self::role_to_string(role);

        sqlx::query(
            "INSERT INTO organization_members (id, organization_id, user_id, role, is_active, joined_at, created_at)
             VALUES ($1, $2, $3, $4::organization_role, $5, $6, $7)",
        )
        .bind(id)
        .bind(organization_id)
        .bind(user_id)
        .bind(role_str)
        .bind(true)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(OrganizationMember {
            id,
            organization_id,
            user_id,
            role: role_str.to_string(),
            is_active: true,
            joined_at: now,
            created_at: now,
        })
    }

    async fn remove_member(&self, organization_id: Uuid, user_id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM organization_members WHERE organization_id = $1 AND user_id = $2")
            .bind(organization_id)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn update_member_role(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
        role: OrganizationRole,
    ) -> Result<OrganizationMember> {
        let role_str = Self::role_to_string(role);

        sqlx::query(
            "UPDATE organization_members SET role = $1::organization_role WHERE organization_id = $2 AND user_id = $3",
        )
        .bind(role_str)
        .bind(organization_id)
        .bind(user_id)
        .execute(&self.pool)
        .await?;

        let row = sqlx::query(
            "SELECT id, organization_id, user_id, role::text, is_active, joined_at, created_at
             FROM organization_members WHERE organization_id = $1 AND user_id = $2",
        )
        .bind(organization_id)
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;

        Ok(OrganizationMember {
            id: row.get("id"),
            organization_id: row.get("organization_id"),
            user_id: row.get("user_id"),
            role: row.get("role"),
            is_active: row.get("is_active"),
            joined_at: row.get("joined_at"),
            created_at: row.get("created_at"),
        })
    }

    async fn list_members(&self, organization_id: Uuid) -> Result<Vec<OrganizationMemberWithUser>> {
        let rows = sqlx::query(
            "SELECT om.id, om.organization_id, om.user_id, om.role::text, om.is_active, om.joined_at,
                    u.id as u_id, u.email, u.username, u.is_active as u_is_active, u.is_admin, u.created_at as u_created_at, u.updated_at as u_updated_at
             FROM organization_members om
             INNER JOIN users u ON om.user_id = u.id
             WHERE om.organization_id = $1 AND om.is_active = TRUE
             ORDER BY om.joined_at",
        )
        .bind(organization_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter()
            .map(|r| {
                Ok(OrganizationMemberWithUser {
                    id: r.get("id"),
                    organization_id: r.get("organization_id"),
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

    async fn get_user_role(
        &self,
        organization_id: Uuid,
        user_id: Uuid,
    ) -> Result<Option<OrganizationRole>> {
        let row = sqlx::query(
            "SELECT role::text FROM organization_members
             WHERE organization_id = $1 AND user_id = $2 AND is_active = TRUE",
        )
        .bind(organization_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.and_then(|r| {
            let role_str: String = r.get("role");
            OrganizationRole::from_str(&role_str)
        }))
    }

    async fn is_member(&self, organization_id: Uuid, user_id: Uuid) -> Result<bool> {
        let row = sqlx::query(
            "SELECT 1 FROM organization_members
             WHERE organization_id = $1 AND user_id = $2 AND is_active = TRUE",
        )
        .bind(organization_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.is_some())
    }
}
