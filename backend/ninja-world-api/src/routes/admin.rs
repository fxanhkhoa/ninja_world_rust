use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use mongodb::bson::{doc, Document};
use mongodb::options::ReturnDocument;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::AdminUser;
use crate::models::{AccountStatus, OperativeInstance, PlayerAccount, SquadPreset, UserRole};
use crate::services::{
    build_operative_instance, find_hero_template, list_hero_catalog, HeroCatalogEntry,
};

const DEFAULT_PLAYER_LIMIT: u32 = 50;
const MAX_PLAYER_LIMIT: u32 = 200;

/// Response returned by `GET /v1/admin/me`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AdminMeResponse {
    pub player_account: PlayerAccount,
}

/// Response returned by `GET /v1/admin/heroes/catalog`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HeroCatalogResponse {
    pub heroes: Vec<HeroCatalogEntry>,
}

/// Query parameters for `GET /v1/admin/players`.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
pub struct ListPlayersQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Summary row representing a player inside the Admin Console.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AdminPlayerSummary {
    pub user_id: String,
    pub operative_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub role: UserRole,
    pub status: AccountStatus,
    pub level: u32,
    pub owned_operative_ids: Vec<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_login_at: Option<DateTime<Utc>>,
}

/// Response returned by `GET /v1/admin/players`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AdminPlayersListResponse {
    pub players: Vec<AdminPlayerSummary>,
}

/// Request payload for `POST /v1/admin/players/{user_id}/heroes`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GrantHeroRequest {
    pub operative_id: String,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub rank_stars: Option<u8>,
}

/// Response returned by `POST /v1/admin/players/{user_id}/heroes`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GrantHeroResponse {
    pub user_id: String,
    pub operative: OperativeInstance,
    pub owned_operative_ids: Vec<String>,
}

/// Response returned by `DELETE /v1/admin/players/{user_id}/heroes/{operative_id}`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RevokeHeroResponse {
    pub user_id: String,
    pub revoked_operative_id: String,
    pub owned_operative_ids: Vec<String>,
}

/// Request payload for `PUT /v1/admin/players/{user_id}/role`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdatePlayerRoleRequest {
    pub role: UserRole,
}

/// Response returned by `PUT /v1/admin/players/{user_id}/role`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdatePlayerRoleResponse {
    pub player_account: PlayerAccount,
}

/// Mounts all `/v1/admin/*` endpoints. Every route enforces `AdminUser`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/me", get(admin_me))
        .route("/heroes/catalog", get(get_hero_catalog))
        .route("/players", get(list_players))
        .route("/players/{user_id}/heroes", post(grant_hero_to_player))
        .route(
            "/players/{user_id}/heroes/{operative_id}",
            delete(revoke_hero_from_player),
        )
        .route("/players/{user_id}/role", put(update_player_role))
}

/// Returns the currently authenticated administrator account.
#[utoipa::path(
    get,
    path = "/v1/admin/me",
    tag = "Admin",
    summary = "Verify ADMIN role and return the current admin account",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Authenticated admin account", body = AdminMeResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "ADMIN role required", body = ErrorEnvelope),
    )
)]
pub(crate) async fn admin_me(admin: AdminUser) -> Json<AdminMeResponse> {
    Json(AdminMeResponse {
        player_account: admin.account,
    })
}

/// Returns the authoritative companion hero catalog available to grant to players.
#[utoipa::path(
    get,
    path = "/v1/admin/heroes/catalog",
    tag = "Admin",
    summary = "List all grantable companion hero templates",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Hero catalog list", body = HeroCatalogResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "ADMIN role required", body = ErrorEnvelope),
    )
)]
pub(crate) async fn get_hero_catalog(_admin: AdminUser) -> Json<HeroCatalogResponse> {
    Json(HeroCatalogResponse {
        heroes: list_hero_catalog(),
    })
}

/// Searches player accounts and lists their owned companion hero IDs.
#[utoipa::path(
    get,
    path = "/v1/admin/players",
    tag = "Admin",
    summary = "Search players and inspect their roles and owned heroes",
    security(("bearer_auth" = [])),
    params(ListPlayersQuery),
    responses(
        (status = 200, description = "Matching player summaries", body = AdminPlayersListResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "ADMIN role required", body = ErrorEnvelope),
    )
)]
pub(crate) async fn list_players(
    State(state): State<AppState>,
    _admin: AdminUser,
    Query(query): Query<ListPlayersQuery>,
) -> AppResult<Json<AdminPlayersListResponse>> {
    let limit = query
        .limit
        .unwrap_or(DEFAULT_PLAYER_LIMIT)
        .clamp(1, MAX_PLAYER_LIMIT) as i64;

    let filter: Document = match query.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(term) => {
            let escaped = escape_regex(term);
            let regex = doc! { "$regex": escaped, "$options": "i" };
            doc! {
                "$or": [
                    { "user_id": &regex },
                    { "operative_name": &regex },
                    { "auth_links.email": &regex },
                ]
            }
        }
        None => doc! {},
    };

    let mut cursor = state
        .player_accounts()
        .find(filter)
        .sort(doc! { "created_at": -1 })
        .limit(limit)
        .await?;

    let mut accounts = Vec::new();
    while cursor.advance().await? {
        accounts.push(cursor.deserialize_current()?);
    }

    let user_ids: Vec<String> = accounts.iter().map(|a| a.user_id.clone()).collect();
    let mut owned_map: HashMap<String, Vec<String>> = HashMap::new();

    if !user_ids.is_empty() {
        let mut op_cursor = state
            .operative_instances()
            .find(doc! { "user_id": { "$in": &user_ids } })
            .await?;
        while op_cursor.advance().await? {
            let op = op_cursor.deserialize_current()?;
            owned_map
                .entry(op.user_id)
                .or_default()
                .push(op.operative_id);
        }
        for ids in owned_map.values_mut() {
            ids.sort();
        }
    }

    let players = accounts
        .into_iter()
        .map(|acc| {
            let email = acc
                .auth_links
                .iter()
                .find_map(|link| link.email.clone());
            let owned_operative_ids = owned_map.remove(&acc.user_id).unwrap_or_default();
            AdminPlayerSummary {
                user_id: acc.user_id,
                operative_name: acc.operative_name,
                email,
                role: acc.role,
                status: acc.status,
                level: acc.level,
                owned_operative_ids,
                created_at: acc.created_at,
                last_login_at: acc.last_login_at,
            }
        })
        .collect();

    Ok(Json(AdminPlayersListResponse { players }))
}

/// Grants a companion hero from the authoritative catalog to the specified player.
#[utoipa::path(
    post,
    path = "/v1/admin/players/{user_id}/heroes",
    tag = "Admin",
    summary = "Grant a hero from the catalog to a player account (ADMIN only)",
    security(("bearer_auth" = [])),
    params(("user_id" = String, Path, description = "Target player user_id")),
    request_body = GrantHeroRequest,
    responses(
        (status = 200, description = "Hero granted to player", body = GrantHeroResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "ADMIN role required", body = ErrorEnvelope),
        (status = 404, description = "Target player account not found", body = ErrorEnvelope),
        (status = 409, description = "Player already owns this hero", body = ErrorEnvelope),
        (status = 422, description = "Unknown operative_id", body = ErrorEnvelope),
    )
)]
pub(crate) async fn grant_hero_to_player(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path(user_id): Path<String>,
    AppJson(payload): AppJson<GrantHeroRequest>,
) -> AppResult<Json<GrantHeroResponse>> {
    let target_uid = user_id.trim();
    if target_uid.is_empty() {
        return Err(AppError::Validation("user_id must not be empty".to_string()));
    }

    if payload.operative_id.trim().eq_ignore_ascii_case("raiden") {
        return Err(AppError::Validation(
            "Protagonist 'raiden' is always owned and cannot be granted as a companion".to_string(),
        ));
    }

    let entry = find_hero_template(&payload.operative_id).ok_or_else(|| {
        AppError::Validation(format!(
            "Unknown operative_id '{}'",
            payload.operative_id.trim()
        ))
    })?;

    let account_exists = state
        .player_accounts()
        .find_one(doc! { "user_id": target_uid })
        .await?
        .is_some();
    if !account_exists {
        return Err(AppError::NotFound(format!(
            "Player account '{target_uid}' not found"
        )));
    }

    let already_owned = state
        .operative_instances()
        .find_one(doc! { "user_id": target_uid, "operative_id": &entry.operative_id })
        .await?
        .is_some();
    if already_owned {
        return Err(AppError::Conflict(format!(
            "Player already owns '{}'",
            entry.operative_id
        )));
    }

    let operative = build_operative_instance(
        &entry,
        target_uid,
        payload.level,
        payload.rank_stars,
        Utc::now(),
    );
    state.operative_instances().insert_one(&operative).await?;

    let owned_operative_ids = list_owned_operative_ids(&state, target_uid).await?;
    Ok(Json(GrantHeroResponse {
        user_id: target_uid.to_string(),
        operative,
        owned_operative_ids,
    }))
}

/// Revokes a companion hero from a player if not currently assigned to any squad preset.
#[utoipa::path(
    delete,
    path = "/v1/admin/players/{user_id}/heroes/{operative_id}",
    tag = "Admin",
    summary = "Revoke a companion hero from a player account (ADMIN only)",
    security(("bearer_auth" = [])),
    params(
        ("user_id" = String, Path, description = "Target player user_id"),
        ("operative_id" = String, Path, description = "Companion operative_id to revoke"),
    ),
    responses(
        (status = 200, description = "Hero revoked from player", body = RevokeHeroResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "ADMIN role required", body = ErrorEnvelope),
        (status = 404, description = "Player does not own this hero", body = ErrorEnvelope),
        (status = 409, description = "Hero is currently equipped in a squad preset", body = ErrorEnvelope),
    )
)]
pub(crate) async fn revoke_hero_from_player(
    State(state): State<AppState>,
    _admin: AdminUser,
    Path((user_id, operative_id)): Path<(String, String)>,
) -> AppResult<Json<RevokeHeroResponse>> {
    let target_uid = user_id.trim();
    let op_id = operative_id.trim().to_ascii_lowercase();

    let mut presets_cursor = state
        .squad_presets()
        .find(doc! { "user_id": target_uid })
        .await?;
    while presets_cursor.advance().await? {
        let preset: SquadPreset = presets_cursor.deserialize_current()?;
        let in_squad = preset
            .slots_bcd
            .iter()
            .flatten()
            .any(|id| id.eq_ignore_ascii_case(&op_id));
        if in_squad {
            return Err(AppError::Conflict(format!(
                "Cannot revoke '{op_id}' while assigned to squad preset '{}'",
                preset.preset_id
            )));
        }
    }

    let delete_res = state
        .operative_instances()
        .delete_one(doc! { "user_id": target_uid, "operative_id": &op_id })
        .await?;
    if delete_res.deleted_count == 0 {
        return Err(AppError::NotFound(format!(
            "Player '{target_uid}' does not own '{op_id}'"
        )));
    }

    let owned_operative_ids = list_owned_operative_ids(&state, target_uid).await?;
    Ok(Json(RevokeHeroResponse {
        user_id: target_uid.to_string(),
        revoked_operative_id: op_id,
        owned_operative_ids,
    }))
}

/// Promotes or demotes a player's authorization role (`player` <-> `admin`).
#[utoipa::path(
    put,
    path = "/v1/admin/players/{user_id}/role",
    tag = "Admin",
    summary = "Update a player account role (ADMIN only)",
    security(("bearer_auth" = [])),
    params(("user_id" = String, Path, description = "Target player user_id")),
    request_body = UpdatePlayerRoleRequest,
    responses(
        (status = 200, description = "Role updated", body = UpdatePlayerRoleResponse),
        (status = 400, description = "Cannot demote yourself", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "ADMIN role required", body = ErrorEnvelope),
        (status = 404, description = "Target player account not found", body = ErrorEnvelope),
        (status = 409, description = "Cannot demote the last remaining ADMIN", body = ErrorEnvelope),
    )
)]
pub(crate) async fn update_player_role(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(user_id): Path<String>,
    AppJson(payload): AppJson<UpdatePlayerRoleRequest>,
) -> AppResult<Json<UpdatePlayerRoleResponse>> {
    let target_uid = user_id.trim();
    if target_uid.is_empty() {
        return Err(AppError::Validation("user_id must not be empty".to_string()));
    }

    let target = state
        .player_accounts()
        .find_one(doc! { "user_id": target_uid })
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Player account '{target_uid}' not found")))?;

    if payload.role == UserRole::Player && target.user_id == admin.user_id {
        return Err(AppError::BadRequest(
            "Admins cannot demote themselves".to_string(),
        ));
    }

    if payload.role == UserRole::Player && target.role == UserRole::Admin {
        let admin_count = state
            .player_accounts()
            .count_documents(doc! { "role": "admin" })
            .await?;
        if admin_count <= 1 {
            return Err(AppError::Conflict(
                "Cannot demote the last remaining ADMIN account".to_string(),
            ));
        }
    }

    let role_str = match payload.role {
        UserRole::Admin => "admin",
        UserRole::Player => "player",
    };
    let now_str = rfc3339_timestamp(Utc::now());

    let updated = state
        .player_accounts()
        .find_one_and_update(
            doc! { "user_id": target_uid },
            doc! { "$set": { "role": role_str, "updated_at": &now_str } },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Player account '{target_uid}' not found")))?;

    Ok(Json(UpdatePlayerRoleResponse {
        player_account: updated,
    }))
}

async fn list_owned_operative_ids(state: &AppState, user_id: &str) -> AppResult<Vec<String>> {
    let mut cursor = state
        .operative_instances()
        .find(doc! { "user_id": user_id })
        .await?;
    let mut ids = Vec::new();
    while cursor.advance().await? {
        ids.push(cursor.deserialize_current()?.operative_id);
    }
    ids.sort();
    Ok(ids)
}

fn escape_regex(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        if matches!(
            ch,
            '\\' | '.' | '^' | '$' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_regex_escapes_special_characters() {
        assert_eq!(escape_regex("foo.bar+1@gm(ail).com"), r"foo\.bar\+1@gm\(ail\)\.com");
        assert_eq!(escape_regex("SHADOW_LEAD"), "SHADOW_LEAD");
    }

    #[test]
    fn role_update_request_deserializes_admin_and_player() {
        let admin_req: UpdatePlayerRoleRequest =
            serde_json::from_str(r#"{"role":"admin"}"#).unwrap();
        assert_eq!(admin_req.role, UserRole::Admin);

        let player_req: UpdatePlayerRoleRequest =
            serde_json::from_str(r#"{"role":"player"}"#).unwrap();
        assert_eq!(player_req.role, UserRole::Player);
    }
}
