//! Organization API endpoints

use axum::{
    extract::{Extension, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::admin::PaginationQuery;
use super::{require_permissions, ErrorResponse, SuccessResponse};
use crate::proxy::auth::{AuthResult, Permission};
use crate::proxy::database::models::{
    CreateOrganization, OrganizationRole, PublicOrganization, UpdateOrganization,
};
use crate::proxy::server::AppState;

/// Organization response
#[derive(Serialize, ToSchema)]
pub struct OrganizationResponse {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub is_active: bool,
    pub member_count: i64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Organization member response
#[derive(Serialize, ToSchema)]
pub struct OrganizationMemberResponse {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub username: String,
    pub role: String,
    pub joined_at: chrono::DateTime<chrono::Utc>,
}

/// Create organization request
#[derive(Deserialize, ToSchema)]
pub struct CreateOrganizationRequest {
    pub name: String,
    pub slug: Option<String>,
    pub description: Option<String>,
}

/// Update organization request
#[derive(Deserialize, ToSchema)]
pub struct UpdateOrganizationRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub is_active: Option<bool>,
}

/// Add member request
#[derive(Deserialize, ToSchema)]
pub struct AddMemberRequest {
    pub user_id: Uuid,
    pub role: String,
}

/// Update member role request
#[derive(Deserialize, ToSchema)]
pub struct UpdateMemberRoleRequest {
    pub role: String,
}

/// List organizations for the current user
pub async fn list_organizations(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Query(query): Query<PaginationQuery>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Admin can list all organizations
    let orgs = if context.is_admin {
        let (offset, limit) = query.get_offset_limit();
        state.database.organizations().list(offset, limit).await
    } else {
        state.database.organizations().list_for_user(user_id).await
    };

    match orgs {
        Ok(organizations) => {
            let response: Vec<PublicOrganization> =
                organizations.into_iter().map(|o| o.to_public()).collect();
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "list_organizations_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Create a new organization
pub async fn create_organization(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Json(request): Json<CreateOrganizationRequest>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    let create_org = CreateOrganization {
        name: request.name,
        slug: request.slug,
        description: request.description,
        metadata: None,
    };

    match state
        .database
        .organizations()
        .create(create_org, user_id)
        .await
    {
        Ok(org) => (
            StatusCode::CREATED,
            Json(SuccessResponse::new(org.to_public())),
        )
            .into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "create_organization_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get organization by ID
pub async fn get_organization(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(org_id): Path<Uuid>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check if user is member of organization (or admin)
    if !context.is_admin {
        match state
            .database
            .organizations()
            .is_member(org_id, user_id)
            .await
        {
            Ok(true) => {}
            Ok(false) => {
                let error = ErrorResponse::new(
                    "not_a_member",
                    "FORBIDDEN",
                    "You are not a member of this organization",
                );
                return (StatusCode::FORBIDDEN, Json(error)).into_response();
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "check_membership_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
            }
        }
    }

    match state.database.organizations().find_by_id(org_id).await {
        Ok(Some(org)) => {
            (StatusCode::OK, Json(SuccessResponse::new(org.to_public()))).into_response()
        }
        Ok(None) => {
            let error = ErrorResponse::new(
                "organization_not_found",
                "NOT_FOUND",
                "Organization not found",
            );
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "get_organization_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Update organization
pub async fn update_organization(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(org_id): Path<Uuid>,
    Json(request): Json<UpdateOrganizationRequest>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check if user is org admin (or system admin)
    if !context.is_admin {
        match state
            .database
            .organizations()
            .get_user_role(org_id, user_id)
            .await
        {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_org_admin",
                    "FORBIDDEN",
                    "Only organization admins can update the organization",
                );
                return (StatusCode::FORBIDDEN, Json(error)).into_response();
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "check_role_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
            }
        }
    }

    let update_org = UpdateOrganization {
        name: request.name,
        description: request.description,
        is_active: request.is_active,
        metadata: None,
    };

    match state
        .database
        .organizations()
        .update(org_id, update_org)
        .await
    {
        Ok(org) => (StatusCode::OK, Json(SuccessResponse::new(org.to_public()))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "update_organization_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Delete organization
pub async fn delete_organization(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(org_id): Path<Uuid>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::Admin]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check if user is org admin (or system admin)
    if !context.is_admin {
        match state
            .database
            .organizations()
            .get_user_role(org_id, user_id)
            .await
        {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_org_admin",
                    "FORBIDDEN",
                    "Only organization admins can delete the organization",
                );
                return (StatusCode::FORBIDDEN, Json(error)).into_response();
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "check_role_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
            }
        }
    }

    match state.database.organizations().delete(org_id).await {
        Ok(()) => (
            StatusCode::OK,
            Json(SuccessResponse::new("Organization deleted")),
        )
            .into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "delete_organization_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// List organization members
pub async fn list_organization_members(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(org_id): Path<Uuid>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check if user is member of organization (or admin)
    if !context.is_admin {
        match state
            .database
            .organizations()
            .is_member(org_id, user_id)
            .await
        {
            Ok(true) => {}
            Ok(false) => {
                let error = ErrorResponse::new(
                    "not_a_member",
                    "FORBIDDEN",
                    "You are not a member of this organization",
                );
                return (StatusCode::FORBIDDEN, Json(error)).into_response();
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "check_membership_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
            }
        }
    }

    match state.database.organizations().list_members(org_id).await {
        Ok(members) => {
            let response: Vec<OrganizationMemberResponse> = members
                .into_iter()
                .map(|m| OrganizationMemberResponse {
                    id: m.id,
                    user_id: m.user_id,
                    email: m.user.email,
                    username: m.user.username,
                    role: m.role,
                    joined_at: m.joined_at,
                })
                .collect();
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "list_members_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Add member to organization
pub async fn add_organization_member(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(org_id): Path<Uuid>,
    Json(request): Json<AddMemberRequest>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check if user is org admin (or system admin)
    if !context.is_admin {
        match state
            .database
            .organizations()
            .get_user_role(org_id, user_id)
            .await
        {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_org_admin",
                    "FORBIDDEN",
                    "Only organization admins can add members",
                );
                return (StatusCode::FORBIDDEN, Json(error)).into_response();
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "check_role_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
            }
        }
    }

    let role = match OrganizationRole::from_str(&request.role) {
        Some(r) => r,
        None => {
            let error = ErrorResponse::new(
                "invalid_role",
                "BAD_REQUEST",
                "Invalid role. Must be 'org_admin', 'org_member', or 'org_billing_admin'",
            );
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    match state
        .database
        .organizations()
        .add_member(org_id, request.user_id, role)
        .await
    {
        Ok(member) => (StatusCode::CREATED, Json(SuccessResponse::new(member))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "add_member_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Update member role
pub async fn update_organization_member_role(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path((org_id, member_user_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<UpdateMemberRoleRequest>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check if user is org admin (or system admin)
    if !context.is_admin {
        match state
            .database
            .organizations()
            .get_user_role(org_id, user_id)
            .await
        {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_org_admin",
                    "FORBIDDEN",
                    "Only organization admins can update member roles",
                );
                return (StatusCode::FORBIDDEN, Json(error)).into_response();
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "check_role_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
            }
        }
    }

    let role = match OrganizationRole::from_str(&request.role) {
        Some(r) => r,
        None => {
            let error = ErrorResponse::new(
                "invalid_role",
                "BAD_REQUEST",
                "Invalid role. Must be 'org_admin', 'org_member', or 'org_billing_admin'",
            );
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    match state
        .database
        .organizations()
        .update_member_role(org_id, member_user_id, role)
        .await
    {
        Ok(member) => (StatusCode::OK, Json(SuccessResponse::new(member))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "update_member_role_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Remove member from organization
pub async fn remove_organization_member(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path((org_id, member_user_id)): Path<(Uuid, Uuid)>,
) -> impl IntoResponse {
    let context = match require_permissions(&auth_result, &[Permission::ReadModels]) {
        Ok(ctx) => ctx,
        Err(err) => return err.into_response(),
    };

    let user_id = match context.user_id {
        Some(id) => id,
        None => {
            let error = ErrorResponse::new(
                "authentication_required",
                "UNAUTHORIZED",
                "User authentication required",
            );
            return (StatusCode::UNAUTHORIZED, Json(error)).into_response();
        }
    };

    // Check if user is org admin (or system admin)
    if !context.is_admin {
        match state
            .database
            .organizations()
            .get_user_role(org_id, user_id)
            .await
        {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_org_admin",
                    "FORBIDDEN",
                    "Only organization admins can remove members",
                );
                return (StatusCode::FORBIDDEN, Json(error)).into_response();
            }
            Err(err) => {
                let error = ErrorResponse::new(
                    "check_role_failed",
                    "INTERNAL_SERVER_ERROR",
                    err.to_string(),
                );
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response();
            }
        }
    }

    match state
        .database
        .organizations()
        .remove_member(org_id, member_user_id)
        .await
    {
        Ok(()) => (StatusCode::OK, Json(SuccessResponse::new("Member removed"))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "remove_member_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}
