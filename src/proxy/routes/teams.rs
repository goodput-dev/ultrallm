//! Team API endpoints

use axum::{
    extract::{Extension, Path, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{require_permissions, ErrorResponse, SuccessResponse};
use crate::proxy::auth::{AuthResult, Permission};
use crate::proxy::database::models::{CreateTeam, PublicTeam, TeamRole, UpdateTeam};
use crate::proxy::server::AppState;

/// Team member response
#[derive(Serialize, ToSchema)]
pub struct TeamMemberResponse {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub username: String,
    pub role: String,
    pub joined_at: chrono::DateTime<chrono::Utc>,
}

/// Create team request
#[derive(Deserialize, ToSchema)]
pub struct CreateTeamRequest {
    pub name: String,
    pub description: Option<String>,
}

/// Update team request
#[derive(Deserialize, ToSchema)]
pub struct UpdateTeamRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub is_active: Option<bool>,
}

/// Add team member request
#[derive(Deserialize, ToSchema)]
pub struct AddTeamMemberRequest {
    pub user_id: Uuid,
    pub role: String,
}

/// Update team member role request
#[derive(Deserialize, ToSchema)]
pub struct UpdateTeamMemberRoleRequest {
    pub role: String,
}

/// List teams in organization
pub async fn list_organization_teams(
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

    match state.database.teams().list_by_organization(org_id).await {
        Ok(teams) => {
            let response: Vec<PublicTeam> = teams.into_iter().map(|t| t.to_public()).collect();
            (StatusCode::OK, Json(SuccessResponse::new(response))).into_response()
        }
        Err(err) => {
            let error = ErrorResponse::new(
                "list_teams_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Create a new team in organization
pub async fn create_team(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(org_id): Path<Uuid>,
    Json(request): Json<CreateTeamRequest>,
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
                    "Only organization admins can create teams",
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

    let create_team = CreateTeam {
        name: request.name,
        description: request.description,
        metadata: None,
    };

    match state
        .database
        .teams()
        .create(create_team, org_id, user_id)
        .await
    {
        Ok(team) => (
            StatusCode::CREATED,
            Json(SuccessResponse::new(team.to_public())),
        )
            .into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "create_team_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Get team by ID
pub async fn get_team(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(team_id): Path<Uuid>,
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

    // Check if user is member of team (or admin)
    if !context.is_admin {
        match state.database.teams().is_member(team_id, user_id).await {
            Ok(true) => {}
            Ok(false) => {
                let error = ErrorResponse::new(
                    "not_a_member",
                    "FORBIDDEN",
                    "You are not a member of this team",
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

    match state.database.teams().find_by_id(team_id).await {
        Ok(Some(team)) => {
            (StatusCode::OK, Json(SuccessResponse::new(team.to_public()))).into_response()
        }
        Ok(None) => {
            let error = ErrorResponse::new("team_not_found", "NOT_FOUND", "Team not found");
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
        Err(err) => {
            let error =
                ErrorResponse::new("get_team_failed", "INTERNAL_SERVER_ERROR", err.to_string());
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Update team
pub async fn update_team(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(team_id): Path<Uuid>,
    Json(request): Json<UpdateTeamRequest>,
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

    // Check if user is team admin (or system admin)
    if !context.is_admin {
        match state.database.teams().get_user_role(team_id, user_id).await {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_team_admin",
                    "FORBIDDEN",
                    "Only team admins can update the team",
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

    let update_team = UpdateTeam {
        name: request.name,
        description: request.description,
        is_active: request.is_active,
        metadata: None,
    };

    match state.database.teams().update(team_id, update_team).await {
        Ok(team) => (StatusCode::OK, Json(SuccessResponse::new(team.to_public()))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "update_team_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// Delete team
pub async fn delete_team(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(team_id): Path<Uuid>,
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

    // Check if user is team admin (or system admin)
    if !context.is_admin {
        match state.database.teams().get_user_role(team_id, user_id).await {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_team_admin",
                    "FORBIDDEN",
                    "Only team admins can delete the team",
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

    match state.database.teams().delete(team_id).await {
        Ok(()) => (StatusCode::OK, Json(SuccessResponse::new("Team deleted"))).into_response(),
        Err(err) => {
            let error = ErrorResponse::new(
                "delete_team_failed",
                "INTERNAL_SERVER_ERROR",
                err.to_string(),
            );
            (StatusCode::INTERNAL_SERVER_ERROR, Json(error)).into_response()
        }
    }
}

/// List team members
pub async fn list_team_members(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(team_id): Path<Uuid>,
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

    // Check if user is member of team (or admin)
    if !context.is_admin {
        match state.database.teams().is_member(team_id, user_id).await {
            Ok(true) => {}
            Ok(false) => {
                let error = ErrorResponse::new(
                    "not_a_member",
                    "FORBIDDEN",
                    "You are not a member of this team",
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

    match state.database.teams().list_members(team_id).await {
        Ok(members) => {
            let response: Vec<TeamMemberResponse> = members
                .into_iter()
                .map(|m| TeamMemberResponse {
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

/// Add member to team
pub async fn add_team_member(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path(team_id): Path<Uuid>,
    Json(request): Json<AddTeamMemberRequest>,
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

    // Check if user is team admin (or system admin)
    if !context.is_admin {
        match state.database.teams().get_user_role(team_id, user_id).await {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_team_admin",
                    "FORBIDDEN",
                    "Only team admins can add members",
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

    let role = match TeamRole::from_str(&request.role) {
        Some(r) => r,
        None => {
            let error = ErrorResponse::new(
                "invalid_role",
                "BAD_REQUEST",
                "Invalid role. Must be 'team_admin' or 'team_user'",
            );
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    match state
        .database
        .teams()
        .add_member(team_id, request.user_id, role)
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

/// Update team member role
pub async fn update_team_member_role(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path((team_id, member_user_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<UpdateTeamMemberRoleRequest>,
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

    // Check if user is team admin (or system admin)
    if !context.is_admin {
        match state.database.teams().get_user_role(team_id, user_id).await {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_team_admin",
                    "FORBIDDEN",
                    "Only team admins can update member roles",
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

    let role = match TeamRole::from_str(&request.role) {
        Some(r) => r,
        None => {
            let error = ErrorResponse::new(
                "invalid_role",
                "BAD_REQUEST",
                "Invalid role. Must be 'team_admin' or 'team_user'",
            );
            return (StatusCode::BAD_REQUEST, Json(error)).into_response();
        }
    };

    match state
        .database
        .teams()
        .update_member_role(team_id, member_user_id, role)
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

/// Remove member from team
pub async fn remove_team_member(
    State(state): State<AppState>,
    Extension(auth_result): Extension<AuthResult>,
    Path((team_id, member_user_id)): Path<(Uuid, Uuid)>,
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

    // Check if user is team admin (or system admin)
    if !context.is_admin {
        match state.database.teams().get_user_role(team_id, user_id).await {
            Ok(Some(role)) if role.is_admin() => {}
            Ok(_) => {
                let error = ErrorResponse::new(
                    "not_team_admin",
                    "FORBIDDEN",
                    "Only team admins can remove members",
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
        .teams()
        .remove_member(team_id, member_user_id)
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
