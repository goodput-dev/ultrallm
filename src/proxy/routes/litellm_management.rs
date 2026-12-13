//! LiteLLM's management API: `/key/*`, `/team/*`, `/organization/*`, `/user/*`,
//! `/spend/*` and `/global/spend*`, with LiteLLM's request and response bodies.
//!
//! All of these are admin operations (master key or an admin user), mounted behind the
//! admin guard. IDs are ultrallm UUIDs; a LiteLLM `user_id` that is not a UUID is
//! matched to a user by email or username, and a user is created for it if none exists
//! (as LiteLLM does on `/key/generate`).

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Extension, Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

use super::ErrorResponse;
use crate::proxy::auth::AuthResult;
use crate::proxy::database::{
    ApiKey, CreateOrganization, CreateTeam, EntityKind, EntityLimits, LimitsUpdate, TeamRole,
    UpdateUser,
};
use crate::proxy::governance::parse_duration;
use crate::proxy::server::AppState;

/// Username of the user that owns keys created without a `user_id` (LiteLLM's
/// `default_user_id`).
const DEFAULT_USER: &str = "default_user_id";
/// Slug of the organisation teams are created in when no `organization_id` is given.
const DEFAULT_ORG_SLUG: &str = "default";
/// Permissions of keys created here unless `permissions` lists others.
const DEFAULT_KEY_PERMISSIONS: &[&str] = &["read_models", "chat_completions", "embeddings"];

type ApiResult = Result<Response, Response>;

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    let body = ErrorResponse::new(code, status.as_str(), message.into());
    (status, Json(body)).into_response()
}

fn bad_request(message: impl Into<String>) -> Response {
    error(StatusCode::BAD_REQUEST, "bad_request", message)
}

fn not_found(what: &str, id: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        "not_found",
        format!("{what} '{id}' not found"),
    )
}

fn internal(e: impl std::fmt::Display) -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        e.to_string(),
    )
}

fn parse_uuid(what: &str, s: &str) -> Result<Uuid, Response> {
    Uuid::parse_str(s).map_err(|_| bad_request(format!("{what} '{s}' is not a valid id")))
}

/// Budget and limit fields shared by keys, teams, organisations and users.
#[derive(Debug, Default, Deserialize)]
pub struct LimitFields {
    pub max_budget: Option<f64>,
    pub budget_duration: Option<String>,
    pub tpm_limit: Option<i64>,
    pub rpm_limit: Option<i64>,
    pub max_parallel_requests: Option<i64>,
    pub models: Option<Vec<String>>,
    pub model_rpm_limit: Option<HashMap<String, i64>>,
    pub model_tpm_limit: Option<HashMap<String, i64>>,
    pub blocked: Option<bool>,
    pub spend: Option<f64>,
    pub metadata: Option<Value>,
}

impl LimitFields {
    fn validate(&self) -> Result<(), Response> {
        if let Some(d) = &self.budget_duration {
            if parse_duration(d).is_none() {
                return Err(bad_request(format!(
                    "budget_duration '{d}' is not a duration such as 30s, 10m, 24h, 30d or 1mo"
                )));
            }
        }
        Ok(())
    }

    fn update(&self, alias: Option<String>) -> LimitsUpdate {
        LimitsUpdate {
            max_budget: self.max_budget.map(Some),
            budget_duration: self.budget_duration.clone().map(Some),
            // A new budget period starts now.
            budget_reset_at: self
                .budget_duration
                .as_deref()
                .and_then(parse_duration)
                .map(|d| Some(Utc::now() + d)),
            tpm_limit: self.tpm_limit.map(Some),
            rpm_limit: self.rpm_limit.map(Some),
            max_parallel_requests: self.max_parallel_requests.map(Some),
            models: self.models.clone(),
            model_rpm_limit: self.model_rpm_limit.clone(),
            model_tpm_limit: self.model_tpm_limit.clone(),
            blocked: self.blocked,
            spend: self.spend,
            alias,
            metadata: self.metadata.clone(),
            user_role: None,
        }
    }
}

fn limits_json(l: &EntityLimits) -> serde_json::Map<String, Value> {
    let mut m = serde_json::Map::new();
    m.insert("max_budget".into(), json!(l.max_budget));
    m.insert("spend".into(), json!(l.spend));
    m.insert("budget_duration".into(), json!(l.budget_duration));
    m.insert("budget_reset_at".into(), json!(l.budget_reset_at));
    m.insert("tpm_limit".into(), json!(l.tpm_limit));
    m.insert("rpm_limit".into(), json!(l.rpm_limit));
    m.insert(
        "max_parallel_requests".into(),
        json!(l.max_parallel_requests),
    );
    m.insert("models".into(), json!(l.models));
    m.insert("model_rpm_limit".into(), json!(l.model_rpm_limit));
    m.insert("model_tpm_limit".into(), json!(l.model_tpm_limit));
    m.insert("blocked".into(), json!(l.blocked));
    m
}

async fn apply(
    state: &AppState,
    kind: EntityKind,
    id: Uuid,
    update: LimitsUpdate,
) -> Result<EntityLimits, Response> {
    let gov = state.database.governance();
    gov.update_limits(kind, id, update)
        .await
        .map_err(internal)?;
    state.governance.invalidate(kind, id);
    gov.get_limits(kind, id)
        .await
        .map_err(internal)?
        .ok_or_else(|| not_found(kind.label(), &id.to_string()))
}

async fn get_limits(
    state: &AppState,
    kind: EntityKind,
    id: Uuid,
) -> Result<EntityLimits, Response> {
    state
        .database
        .governance()
        .get_limits(kind, id)
        .await
        .map_err(internal)?
        .ok_or_else(|| not_found(kind.label(), &id.to_string()))
}

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

fn random_password() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// The user a LiteLLM `user_id` refers to: a UUID, an email or a username. With
/// `create`, a user is created when none matches.
async fn resolve_user(state: &AppState, user_id: &str, create: bool) -> Result<Uuid, Response> {
    let users = state.database.users();
    if let Ok(id) = Uuid::parse_str(user_id) {
        return match users.find_by_id(id).await.map_err(internal)? {
            Some(u) => Ok(u.id),
            None => Err(not_found("user", user_id)),
        };
    }
    if let Some(u) = users.find_by_email(user_id).await.map_err(internal)? {
        return Ok(u.id);
    }
    if let Some(u) = users.find_by_username(user_id).await.map_err(internal)? {
        return Ok(u.id);
    }
    if !create {
        return Err(not_found("user", user_id));
    }
    let email = if user_id.contains('@') {
        user_id.to_string()
    } else {
        format!("{user_id}@users.ultrallm.invalid")
    };
    let user = state
        .auth_service
        .register(email, user_id.to_string(), random_password(), false)
        .await
        .map_err(|e| bad_request(e.to_string()))?;
    Ok(user.id)
}

/// The caller's user id, or the default user for the master key.
async fn owner_for(state: &AppState, auth: &AuthResult) -> Result<Uuid, Response> {
    match auth {
        AuthResult::User(user) => Ok(user.id),
        AuthResult::ApiKey(key, _) => Ok(key.user_id),
        _ => resolve_user(state, DEFAULT_USER, true).await,
    }
}

async fn user_json(state: &AppState, id: Uuid) -> Result<Value, Response> {
    let user = state
        .database
        .users()
        .find_by_id(id)
        .await
        .map_err(internal)?
        .ok_or_else(|| not_found("user", &id.to_string()))?;
    let limits = get_limits(state, EntityKind::User, id).await?;
    let mut m = limits_json(&limits);
    m.insert("user_id".into(), json!(user.id));
    m.insert("user_email".into(), json!(user.email));
    m.insert("user_alias".into(), json!(user.username));
    m.insert(
        "user_role".into(),
        json!(if user.is_admin {
            "proxy_admin"
        } else {
            "internal_user"
        }),
    );
    m.insert("created_at".into(), json!(user.created_at));
    Ok(Value::Object(m))
}

#[derive(Debug, Deserialize)]
pub struct UserNewRequest {
    pub user_id: Option<String>,
    pub user_email: Option<String>,
    pub user_alias: Option<String>,
    pub user_role: Option<String>,
    pub password: Option<String>,
    pub auto_create_key: Option<bool>,
    pub teams: Option<Vec<String>>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn user_new(State(state): State<AppState>, Json(req): Json<UserNewRequest>) -> ApiResult {
    req.limits.validate()?;
    let email = req
        .user_email
        .clone()
        .or_else(|| req.user_id.clone().filter(|u| u.contains('@')))
        .unwrap_or_else(|| format!("{}@users.ultrallm.invalid", Uuid::new_v4().simple()));
    let username = req
        .user_alias
        .clone()
        .or_else(|| req.user_id.clone())
        .unwrap_or_else(|| email.clone());
    let is_admin = req.user_role.as_deref() == Some("proxy_admin");
    let user = state
        .auth_service
        .register(
            email,
            username,
            req.password.clone().unwrap_or_else(random_password),
            is_admin,
        )
        .await
        .map_err(|e| bad_request(e.to_string()))?;
    let mut update = req.limits.update(None);
    update.user_role = req.user_role.clone();
    // A user's `models` list is not stored; keys and teams restrict models.
    update.models = None;
    apply(&state, EntityKind::User, user.id, update).await?;

    for team in req.teams.iter().flatten() {
        let team_id = parse_uuid("team_id", team)?;
        state
            .database
            .teams()
            .add_member(team_id, user.id, TeamRole::TeamUser)
            .await
            .map_err(internal)?;
    }

    let mut body = user_json(&state, user.id).await?;
    if req.auto_create_key.unwrap_or(true) {
        let (key, record) = state
            .auth_service
            .create_api_key(
                user.id,
                format!("{}-key", user.username),
                DEFAULT_KEY_PERMISSIONS
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                None,
                None,
                None,
                None,
            )
            .await
            .map_err(|e| bad_request(e.to_string()))?;
        if let Some(models) = &req.limits.models {
            apply(
                &state,
                EntityKind::Key,
                record.id,
                LimitsUpdate {
                    models: Some(models.clone()),
                    ..Default::default()
                },
            )
            .await?;
        }
        body["key"] = json!(key);
        body["token"] = json!(record.id);
    }
    Ok((StatusCode::OK, Json(body)).into_response())
}

#[derive(Debug, Deserialize)]
pub struct UserUpdateRequest {
    pub user_id: Option<String>,
    pub user_email: Option<String>,
    pub user_alias: Option<String>,
    pub user_role: Option<String>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn user_update(
    State(state): State<AppState>,
    Json(req): Json<UserUpdateRequest>,
) -> ApiResult {
    req.limits.validate()?;
    let target = req
        .user_id
        .clone()
        .or_else(|| req.user_email.clone())
        .ok_or_else(|| bad_request("user_id or user_email is required"))?;
    let id = resolve_user(&state, &target, false).await?;
    if req.user_alias.is_some()
        || req.user_role.is_some()
        || (req.user_email.is_some() && req.user_id.is_some())
    {
        state
            .database
            .users()
            .update(
                id,
                UpdateUser {
                    email: req.user_email.clone().filter(|_| req.user_id.is_some()),
                    username: req.user_alias.clone(),
                    is_active: None,
                    is_admin: req.user_role.as_deref().map(|r| r == "proxy_admin"),
                },
            )
            .await
            .map_err(|e| bad_request(e.to_string()))?;
    }
    let mut update = req.limits.update(None);
    update.user_role = req.user_role.clone();
    update.models = None;
    apply(&state, EntityKind::User, id, update).await?;
    Ok(Json(user_json(&state, id).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct UserDeleteRequest {
    pub user_ids: Vec<String>,
}

pub async fn user_delete(
    State(state): State<AppState>,
    Json(req): Json<UserDeleteRequest>,
) -> ApiResult {
    let mut deleted = Vec::new();
    for user in &req.user_ids {
        let id = resolve_user(&state, user, false).await?;
        state.database.users().delete(id).await.map_err(internal)?;
        deleted.push(id);
    }
    Ok(Json(json!({"deleted_users": deleted})).into_response())
}

#[derive(Debug, Deserialize)]
pub struct UserInfoQuery {
    pub user_id: Option<String>,
}

pub async fn user_info(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthResult>,
    Query(q): Query<UserInfoQuery>,
) -> ApiResult {
    let id = match &q.user_id {
        Some(u) => resolve_user(&state, u, false).await?,
        None => owner_for(&state, &auth).await?,
    };
    let keys = state
        .database
        .api_keys()
        .find_by_user_id(id)
        .await
        .map_err(internal)?;
    let mut key_infos = Vec::new();
    for k in &keys {
        key_infos.push(key_json(&state, k, None).await?);
    }
    let teams = state
        .database
        .teams()
        .list_for_user(id)
        .await
        .map_err(internal)?;
    let mut team_infos = Vec::new();
    for t in &teams {
        team_infos.push(team_json(&state, t.id).await?);
    }
    Ok(Json(json!({
        "user_id": id,
        "user_info": user_json(&state, id).await?,
        "keys": key_infos,
        "teams": team_infos,
    }))
    .into_response())
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    pub page: Option<i64>,
    pub page_size: Option<i64>,
    pub size: Option<i64>,
    pub return_full_object: Option<bool>,
}

impl PageQuery {
    fn bounds(&self) -> (i64, i64, i64) {
        let page = self.page.unwrap_or(1).max(1);
        let size = self.page_size.or(self.size).unwrap_or(25).clamp(1, 1000);
        (page, size, (page - 1) * size)
    }
}

pub async fn user_list(State(state): State<AppState>, Query(q): Query<PageQuery>) -> ApiResult {
    let (page, size, offset) = q.bounds();
    let users = state
        .database
        .users()
        .list(offset, size)
        .await
        .map_err(internal)?;
    let total = state.database.users().count().await.map_err(internal)?;
    let mut out = Vec::new();
    for u in users {
        out.push(user_json(&state, u.id).await?);
    }
    Ok(Json(json!({
        "users": out,
        "total": total,
        "page": page,
        "page_size": size,
        "total_pages": (total + size - 1) / size,
    }))
    .into_response())
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

async fn key_json(state: &AppState, key: &ApiKey, secret: Option<&str>) -> Result<Value, Response> {
    let limits = get_limits(state, EntityKind::Key, key.id).await?;
    let mut m = limits_json(&limits);
    if let Some(secret) = secret {
        m.insert("key".into(), json!(secret));
    }
    m.insert("token".into(), json!(key.id));
    m.insert("token_id".into(), json!(key.id));
    m.insert("key_name".into(), json!(key.key_name));
    m.insert("key_alias".into(), json!(key.key_name));
    m.insert("user_id".into(), json!(key.user_id));
    m.insert("team_id".into(), json!(limits.team_id));
    m.insert("organization_id".into(), json!(limits.organization_id));
    m.insert("expires".into(), json!(key.expires_at));
    m.insert("created_at".into(), json!(key.created_at));
    m.insert("permissions".into(), json!(key.get_permissions().ok()));
    m.insert("is_active".into(), json!(key.is_active));
    Ok(Value::Object(m))
}

/// A key named by its secret (`sk-...`) or its token id.
async fn resolve_key(state: &AppState, key: &str) -> Result<ApiKey, Response> {
    let found = if let Ok(id) = Uuid::parse_str(key) {
        state
            .database
            .api_keys()
            .find_by_id(id)
            .await
            .map_err(internal)?
    } else {
        state
            .auth_service
            .find_api_key_by_value(key)
            .await
            .map_err(internal)?
    };
    found.ok_or_else(|| not_found("key", "<redacted>"))
}

#[derive(Debug, Deserialize)]
pub struct KeyGenerateRequest {
    pub key_alias: Option<String>,
    pub user_id: Option<String>,
    pub team_id: Option<String>,
    pub organization_id: Option<String>,
    pub duration: Option<String>,
    pub permissions: Option<Value>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn key_generate(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthResult>,
    Json(req): Json<KeyGenerateRequest>,
) -> ApiResult {
    req.limits.validate()?;
    let user_id = match &req.user_id {
        Some(u) => resolve_user(&state, u, true).await?,
        None => owner_for(&state, &auth).await?,
    };
    let team_id = req
        .team_id
        .as_deref()
        .map(|t| parse_uuid("team_id", t))
        .transpose()?;
    let org_id = req
        .organization_id
        .as_deref()
        .map(|o| parse_uuid("organization_id", o))
        .transpose()?;
    if let Some(team) = team_id {
        if state
            .database
            .teams()
            .find_by_id(team)
            .await
            .map_err(internal)?
            .is_none()
        {
            return Err(not_found("team", &team.to_string()));
        }
    }
    let expires_at = match &req.duration {
        Some(d) => Some(
            Utc::now()
                + parse_duration(d)
                    .ok_or_else(|| bad_request(format!("duration '{d}' is not a duration")))?,
        ),
        None => None,
    };
    // ultrallm permissions as a list; LiteLLM's permissions object is not used.
    let permissions: Vec<String> = match &req.permissions {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => DEFAULT_KEY_PERMISSIONS
            .iter()
            .map(|s| s.to_string())
            .collect(),
    };
    let alias = req
        .key_alias
        .clone()
        .unwrap_or_else(|| format!("key-{}", &Uuid::new_v4().simple().to_string()[..8]));
    let (secret, record) = state
        .auth_service
        .create_api_key(
            user_id,
            alias.clone(),
            permissions,
            req.limits.max_budget,
            None,
            None,
            expires_at,
        )
        .await
        .map_err(|e| bad_request(e.to_string()))?;
    apply(
        &state,
        EntityKind::Key,
        record.id,
        req.limits.update(Some(alias)),
    )
    .await?;
    if team_id.is_some() || org_id.is_some() {
        state
            .database
            .governance()
            .assign_key(record.id, team_id, org_id)
            .await
            .map_err(internal)?;
    }
    Ok(Json(key_json(&state, &record, Some(&secret)).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct KeyUpdateRequest {
    pub key: String,
    pub key_alias: Option<String>,
    pub team_id: Option<String>,
    pub organization_id: Option<String>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn key_update(
    State(state): State<AppState>,
    Json(req): Json<KeyUpdateRequest>,
) -> ApiResult {
    req.limits.validate()?;
    let key = resolve_key(&state, &req.key).await?;
    apply(
        &state,
        EntityKind::Key,
        key.id,
        req.limits.update(req.key_alias.clone()),
    )
    .await?;
    let team_id = req
        .team_id
        .as_deref()
        .map(|t| parse_uuid("team_id", t))
        .transpose()?;
    let org_id = req
        .organization_id
        .as_deref()
        .map(|o| parse_uuid("organization_id", o))
        .transpose()?;
    if team_id.is_some() || org_id.is_some() {
        state
            .database
            .governance()
            .assign_key(key.id, team_id, org_id)
            .await
            .map_err(internal)?;
        state.governance.invalidate(EntityKind::Key, key.id);
    }
    let key = resolve_key(&state, &key.id.to_string()).await?;
    Ok(Json(key_json(&state, &key, None).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct KeyDeleteRequest {
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(default)]
    pub key_aliases: Vec<String>,
}

pub async fn key_delete(
    State(state): State<AppState>,
    Json(req): Json<KeyDeleteRequest>,
) -> ApiResult {
    if req.keys.is_empty() && req.key_aliases.is_empty() {
        return Err(bad_request("keys or key_aliases is required"));
    }
    let mut ids = Vec::new();
    for k in &req.keys {
        ids.push(resolve_key(&state, k).await?.id);
    }
    if !req.key_aliases.is_empty() {
        let all = state
            .database
            .api_keys()
            .list(0, i64::MAX)
            .await
            .map_err(internal)?;
        for alias in &req.key_aliases {
            let matched: Vec<Uuid> = all
                .iter()
                .filter(|k| &k.key_name == alias)
                .map(|k| k.id)
                .collect();
            if matched.is_empty() {
                return Err(not_found("key alias", alias));
            }
            ids.extend(matched);
        }
    }
    for id in &ids {
        state
            .database
            .api_keys()
            .delete(*id)
            .await
            .map_err(internal)?;
        state.governance.invalidate(EntityKind::Key, *id);
    }
    Ok(Json(json!({"deleted_keys": ids})).into_response())
}

#[derive(Debug, Deserialize)]
pub struct KeyQuery {
    pub key: Option<String>,
}

pub async fn key_info(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthResult>,
    Query(q): Query<KeyQuery>,
) -> ApiResult {
    let key = match (&q.key, &auth) {
        (Some(k), _) => resolve_key(&state, k).await?,
        (None, AuthResult::ApiKey(k, _)) => k.clone(),
        (None, _) => return Err(bad_request("key is required")),
    };
    Ok(Json(json!({
        "key": key.id,
        "info": key_json(&state, &key, None).await?,
    }))
    .into_response())
}

#[derive(Debug, Deserialize)]
pub struct KeyListQuery {
    pub user_id: Option<String>,
    pub team_id: Option<String>,
    #[serde(flatten)]
    pub page: PageQuery,
}

pub async fn key_list(State(state): State<AppState>, Query(q): Query<KeyListQuery>) -> ApiResult {
    let (page, size, offset) = q.page.bounds();
    let mut keys = match &q.user_id {
        Some(u) => {
            let id = resolve_user(&state, u, false).await?;
            state
                .database
                .api_keys()
                .find_by_user_id(id)
                .await
                .map_err(internal)?
        }
        None => state
            .database
            .api_keys()
            .list(0, i64::MAX)
            .await
            .map_err(internal)?,
    };
    if let Some(team) = &q.team_id {
        let team = parse_uuid("team_id", team)?;
        let mut filtered = Vec::new();
        for k in keys {
            if get_limits(&state, EntityKind::Key, k.id).await?.team_id == Some(team) {
                filtered.push(k);
            }
        }
        keys = filtered;
    }
    let total = keys.len() as i64;
    let page_keys: Vec<&ApiKey> = keys
        .iter()
        .skip(offset as usize)
        .take(size as usize)
        .collect();
    let items: Vec<Value> = if q.page.return_full_object.unwrap_or(false) {
        let mut v = Vec::new();
        for k in page_keys {
            v.push(key_json(&state, k, None).await?);
        }
        v
    } else {
        page_keys.iter().map(|k| json!(k.id)).collect()
    };
    Ok(Json(json!({
        "keys": items,
        "total_count": total,
        "current_page": page,
        "total_pages": (total + size - 1) / size,
    }))
    .into_response())
}

#[derive(Debug, Deserialize)]
pub struct KeyBlockRequest {
    pub key: String,
}

async fn set_key_blocked(state: AppState, key: &str, blocked: bool) -> ApiResult {
    let key = resolve_key(&state, key).await?;
    apply(
        &state,
        EntityKind::Key,
        key.id,
        LimitsUpdate {
            blocked: Some(blocked),
            ..Default::default()
        },
    )
    .await?;
    Ok(Json(key_json(&state, &key, None).await?).into_response())
}

pub async fn key_block(
    State(state): State<AppState>,
    Json(req): Json<KeyBlockRequest>,
) -> ApiResult {
    set_key_blocked(state, &req.key, true).await
}

pub async fn key_unblock(
    State(state): State<AppState>,
    Json(req): Json<KeyBlockRequest>,
) -> ApiResult {
    set_key_blocked(state, &req.key, false).await
}

// ---------------------------------------------------------------------------
// Organisations
// ---------------------------------------------------------------------------

fn slug_for(name: &str) -> String {
    let base: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!(
        "{}-{}",
        base.trim_matches('-'),
        &Uuid::new_v4().simple().to_string()[..8]
    )
}

async fn org_json(state: &AppState, id: Uuid) -> Result<Value, Response> {
    let org = state
        .database
        .organizations()
        .find_by_id(id)
        .await
        .map_err(internal)?
        .ok_or_else(|| not_found("organization", &id.to_string()))?;
    let limits = get_limits(state, EntityKind::Organization, id).await?;
    let mut m = limits_json(&limits);
    m.insert("organization_id".into(), json!(org.id));
    m.insert("organization_alias".into(), json!(org.name));
    m.insert("metadata".into(), json!(org.get_metadata()));
    m.insert("created_at".into(), json!(org.created_at));
    let teams = state
        .database
        .teams()
        .list_by_organization(id)
        .await
        .map_err(internal)?;
    m.insert(
        "teams".into(),
        json!(teams
            .iter()
            .map(|t| json!({"team_id": t.id, "team_alias": t.name}))
            .collect::<Vec<_>>()),
    );
    Ok(Value::Object(m))
}

#[derive(Debug, Deserialize)]
pub struct OrgNewRequest {
    pub organization_alias: Option<String>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn organization_new(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthResult>,
    Json(req): Json<OrgNewRequest>,
) -> ApiResult {
    req.limits.validate()?;
    let name = req
        .organization_alias
        .clone()
        .ok_or_else(|| bad_request("organization_alias is required"))?;
    let owner = owner_for(&state, &auth).await?;
    let org = state
        .database
        .organizations()
        .create(
            CreateOrganization {
                name: name.clone(),
                slug: Some(slug_for(&name)),
                description: None,
                metadata: None,
            },
            owner,
        )
        .await
        .map_err(|e| bad_request(e.to_string()))?;
    apply(
        &state,
        EntityKind::Organization,
        org.id,
        req.limits.update(None),
    )
    .await?;
    Ok(Json(org_json(&state, org.id).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct OrgUpdateRequest {
    pub organization_id: String,
    pub organization_alias: Option<String>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn organization_update(
    State(state): State<AppState>,
    Json(req): Json<OrgUpdateRequest>,
) -> ApiResult {
    req.limits.validate()?;
    let id = parse_uuid("organization_id", &req.organization_id)?;
    get_limits(&state, EntityKind::Organization, id).await?;
    apply(
        &state,
        EntityKind::Organization,
        id,
        req.limits.update(req.organization_alias.clone()),
    )
    .await?;
    Ok(Json(org_json(&state, id).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct OrgDeleteRequest {
    pub organization_ids: Vec<String>,
}

pub async fn organization_delete(
    State(state): State<AppState>,
    Json(req): Json<OrgDeleteRequest>,
) -> ApiResult {
    let mut deleted = Vec::new();
    for id in &req.organization_ids {
        let id = parse_uuid("organization_id", id)?;
        state
            .database
            .organizations()
            .delete(id)
            .await
            .map_err(internal)?;
        state.governance.invalidate(EntityKind::Organization, id);
        deleted.push(id);
    }
    Ok(Json(json!({"deleted_organizations": deleted})).into_response())
}

#[derive(Debug, Deserialize)]
pub struct OrgQuery {
    pub organization_id: String,
}

pub async fn organization_info(
    State(state): State<AppState>,
    Query(q): Query<OrgQuery>,
) -> ApiResult {
    let id = parse_uuid("organization_id", &q.organization_id)?;
    Ok(Json(org_json(&state, id).await?).into_response())
}

pub async fn organization_list(State(state): State<AppState>) -> ApiResult {
    let orgs = state
        .database
        .organizations()
        .list(0, i64::MAX)
        .await
        .map_err(internal)?;
    let mut out = Vec::new();
    for o in orgs {
        out.push(org_json(&state, o.id).await?);
    }
    Ok(Json(out).into_response())
}

// ---------------------------------------------------------------------------
// Teams
// ---------------------------------------------------------------------------

async fn default_org(state: &AppState, owner: Uuid) -> Result<Uuid, Response> {
    let orgs = state.database.organizations();
    if let Some(org) = orgs
        .find_by_slug(DEFAULT_ORG_SLUG)
        .await
        .map_err(internal)?
    {
        return Ok(org.id);
    }
    let org = orgs
        .create(
            CreateOrganization {
                name: "Default".into(),
                slug: Some(DEFAULT_ORG_SLUG.into()),
                description: Some("Teams created without an organization".into()),
                metadata: None,
            },
            owner,
        )
        .await
        .map_err(internal)?;
    Ok(org.id)
}

async fn team_json(state: &AppState, id: Uuid) -> Result<Value, Response> {
    let team = state
        .database
        .teams()
        .find_by_id(id)
        .await
        .map_err(internal)?
        .ok_or_else(|| not_found("team", &id.to_string()))?;
    let limits = get_limits(state, EntityKind::Team, id).await?;
    let members = state
        .database
        .teams()
        .list_members(id)
        .await
        .map_err(internal)?;
    let mut m = limits_json(&limits);
    m.insert("team_id".into(), json!(team.id));
    m.insert("team_alias".into(), json!(team.name));
    m.insert("organization_id".into(), json!(team.organization_id));
    m.insert("metadata".into(), json!(team.get_metadata()));
    m.insert("created_at".into(), json!(team.created_at));
    m.insert(
        "members_with_roles".into(),
        json!(members
            .iter()
            .map(|mem| {
                json!({
                    "user_id": mem.user_id,
                    "user_email": mem.user.email,
                    "role": if mem.role == "team_admin" { "admin" } else { "user" },
                })
            })
            .collect::<Vec<_>>()),
    );
    Ok(Value::Object(m))
}

#[derive(Debug, Deserialize)]
pub struct TeamMember {
    pub user_id: Option<String>,
    pub user_email: Option<String>,
    pub role: Option<String>,
}

fn team_role(role: Option<&str>) -> TeamRole {
    if role == Some("admin") {
        TeamRole::TeamAdmin
    } else {
        TeamRole::TeamUser
    }
}

async fn add_members(state: &AppState, team: Uuid, members: &[TeamMember]) -> Result<(), Response> {
    for m in members {
        let who = m
            .user_id
            .clone()
            .or_else(|| m.user_email.clone())
            .ok_or_else(|| bad_request("each member needs user_id or user_email"))?;
        let user = resolve_user(state, &who, true).await?;
        state
            .database
            .teams()
            .add_member(team, user, team_role(m.role.as_deref()))
            .await
            .map_err(|e| bad_request(e.to_string()))?;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct TeamNewRequest {
    pub team_alias: Option<String>,
    pub organization_id: Option<String>,
    #[serde(default)]
    pub members_with_roles: Vec<TeamMember>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn team_new(
    State(state): State<AppState>,
    Extension(auth): Extension<AuthResult>,
    Json(req): Json<TeamNewRequest>,
) -> ApiResult {
    req.limits.validate()?;
    let owner = owner_for(&state, &auth).await?;
    let org = match &req.organization_id {
        Some(o) => parse_uuid("organization_id", o)?,
        None => default_org(&state, owner).await?,
    };
    let name = req
        .team_alias
        .clone()
        .unwrap_or_else(|| format!("team-{}", &Uuid::new_v4().simple().to_string()[..8]));
    let team = state
        .database
        .teams()
        .create(
            CreateTeam {
                name,
                description: None,
                metadata: None,
            },
            org,
            owner,
        )
        .await
        .map_err(|e| bad_request(e.to_string()))?;
    apply(&state, EntityKind::Team, team.id, req.limits.update(None)).await?;
    add_members(&state, team.id, &req.members_with_roles).await?;
    Ok(Json(team_json(&state, team.id).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct TeamUpdateRequest {
    pub team_id: String,
    pub team_alias: Option<String>,
    #[serde(flatten)]
    pub limits: LimitFields,
}

pub async fn team_update(
    State(state): State<AppState>,
    Json(req): Json<TeamUpdateRequest>,
) -> ApiResult {
    req.limits.validate()?;
    let id = parse_uuid("team_id", &req.team_id)?;
    get_limits(&state, EntityKind::Team, id).await?;
    apply(
        &state,
        EntityKind::Team,
        id,
        req.limits.update(req.team_alias.clone()),
    )
    .await?;
    Ok(Json(team_json(&state, id).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct TeamDeleteRequest {
    pub team_ids: Vec<String>,
}

pub async fn team_delete(
    State(state): State<AppState>,
    Json(req): Json<TeamDeleteRequest>,
) -> ApiResult {
    let mut deleted = Vec::new();
    for id in &req.team_ids {
        let id = parse_uuid("team_id", id)?;
        state.database.teams().delete(id).await.map_err(internal)?;
        state.governance.invalidate(EntityKind::Team, id);
        deleted.push(id);
    }
    Ok(Json(json!({"deleted_teams": deleted})).into_response())
}

#[derive(Debug, Deserialize)]
pub struct TeamQuery {
    pub team_id: String,
}

pub async fn team_info(State(state): State<AppState>, Query(q): Query<TeamQuery>) -> ApiResult {
    let id = parse_uuid("team_id", &q.team_id)?;
    Ok(Json(json!({
        "team_id": id,
        "team_info": team_json(&state, id).await?,
    }))
    .into_response())
}

pub async fn team_list(State(state): State<AppState>) -> ApiResult {
    let orgs = state
        .database
        .organizations()
        .list(0, i64::MAX)
        .await
        .map_err(internal)?;
    let mut out = Vec::new();
    for org in orgs {
        for team in state
            .database
            .teams()
            .list_by_organization(org.id)
            .await
            .map_err(internal)?
        {
            out.push(team_json(&state, team.id).await?);
        }
    }
    Ok(Json(out).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany {
    One(TeamMember),
    Many(Vec<TeamMember>),
}

#[derive(Debug, Deserialize)]
pub struct TeamMemberAddRequest {
    pub team_id: String,
    pub member: OneOrMany,
}

pub async fn team_member_add(
    State(state): State<AppState>,
    Json(req): Json<TeamMemberAddRequest>,
) -> ApiResult {
    let id = parse_uuid("team_id", &req.team_id)?;
    let members = match req.member {
        OneOrMany::One(m) => vec![m],
        OneOrMany::Many(v) => v,
    };
    add_members(&state, id, &members).await?;
    Ok(Json(team_json(&state, id).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct TeamMemberDeleteRequest {
    pub team_id: String,
    pub user_id: Option<String>,
    pub user_email: Option<String>,
}

pub async fn team_member_delete(
    State(state): State<AppState>,
    Json(req): Json<TeamMemberDeleteRequest>,
) -> ApiResult {
    let id = parse_uuid("team_id", &req.team_id)?;
    let who = req
        .user_id
        .clone()
        .or_else(|| req.user_email.clone())
        .ok_or_else(|| bad_request("user_id or user_email is required"))?;
    let user = resolve_user(&state, &who, false).await?;
    state
        .database
        .teams()
        .remove_member(id, user)
        .await
        .map_err(internal)?;
    Ok(Json(team_json(&state, id).await?).into_response())
}

#[derive(Debug, Deserialize)]
pub struct TeamBlockRequest {
    pub team_id: String,
}

async fn set_team_blocked(state: AppState, team: &str, blocked: bool) -> ApiResult {
    let id = parse_uuid("team_id", team)?;
    apply(
        &state,
        EntityKind::Team,
        id,
        LimitsUpdate {
            blocked: Some(blocked),
            ..Default::default()
        },
    )
    .await?;
    Ok(Json(team_json(&state, id).await?).into_response())
}

pub async fn team_block(
    State(state): State<AppState>,
    Json(req): Json<TeamBlockRequest>,
) -> ApiResult {
    set_team_blocked(state, &req.team_id, true).await
}

pub async fn team_unblock(
    State(state): State<AppState>,
    Json(req): Json<TeamBlockRequest>,
) -> ApiResult {
    set_team_blocked(state, &req.team_id, false).await
}

// ---------------------------------------------------------------------------
// Spend
// ---------------------------------------------------------------------------

async fn spend_by(
    state: &AppState,
    kind: EntityKind,
) -> Result<Vec<(Uuid, String, f64)>, Response> {
    state
        .database
        .governance()
        .spend_by(kind, 1000)
        .await
        .map_err(internal)
}

pub async fn spend_keys(State(state): State<AppState>) -> ApiResult {
    let rows = spend_by(&state, EntityKind::Key).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, alias, spend)| json!({"token": id, "key_alias": alias, "spend": spend}))
            .collect::<Vec<_>>(),
    )
    .into_response())
}

pub async fn spend_users(State(state): State<AppState>) -> ApiResult {
    let rows = spend_by(&state, EntityKind::User).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, email, spend)| json!({"user_id": id, "user_email": email, "spend": spend}))
            .collect::<Vec<_>>(),
    )
    .into_response())
}

pub async fn global_spend_teams(State(state): State<AppState>) -> ApiResult {
    let rows = spend_by(&state, EntityKind::Team).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, alias, spend)| json!({"team_id": id, "team_alias": alias, "total_spend": spend}))
            .collect::<Vec<_>>(),
    )
    .into_response())
}

pub async fn global_spend_keys(State(state): State<AppState>) -> ApiResult {
    let rows = spend_by(&state, EntityKind::Key).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, alias, spend)| json!({"api_key": id, "key_alias": alias, "total_spend": spend}))
            .collect::<Vec<_>>(),
    )
    .into_response())
}

pub async fn global_spend(State(state): State<AppState>) -> ApiResult {
    let total = state
        .database
        .governance()
        .total_spend()
        .await
        .map_err(internal)?;
    Ok(Json(json!({"spend": total, "max_budget": Value::Null})).into_response())
}
