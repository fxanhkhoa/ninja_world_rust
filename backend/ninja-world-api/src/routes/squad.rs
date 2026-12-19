use std::collections::HashSet;

use axum::extract::{Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use chrono::Utc;
use mongodb::bson::doc;
use mongodb::Collection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::AuthUser;
use crate::models::{
    AccountStatus, CustomHeroProfile, CyberGearInstance, FormationPosition, OperativeInstance,
    PlayerAccount, SquadPreset,
};
use crate::services::{compile_squad, ChainLinkStatus, ChainSynergyReport};

/// Maximum number of saved tactical squad presets per player account.
pub const MAX_SQUAD_PRESETS: usize = 5;
/// Minimum inclusive tactical deployment X coordinate.
pub const FORMATION_GRID_MIN_X: i32 = 0;
/// Maximum inclusive tactical deployment X coordinate.
pub const FORMATION_GRID_MAX_X: i32 = 3;
/// Minimum inclusive tactical deployment Y coordinate.
pub const FORMATION_GRID_MIN_Y: i32 = 0;
/// Maximum inclusive tactical deployment Y coordinate.
pub const FORMATION_GRID_MAX_Y: i32 = 3;

/// Saved squad preset enriched with server-compiled tactical power and Chain Synergy telemetry.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SquadPresetWithSummary {
    pub preset: SquadPreset,
    pub squad_power: u32,
    pub synergy: ChainSynergyReport,
    pub active_chain_links: Vec<ChainLinkStatus>,
}

/// Response returned by `GET /v1/squad/presets`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ListSquadPresetsResponse {
    pub presets: Vec<SquadPresetWithSummary>,
    pub max_presets: usize,
}

/// Request payload for `PUT /v1/squad/presets/{preset_id}`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpsertSquadPresetRequest {
    pub preset_name: String,
    #[serde(default)]
    pub is_active: Option<bool>,
    pub slot_a_raiden_id: String,
    #[schema(value_type = Vec<Option<String>>, min_items = 3, max_items = 3)]
    pub slots_bcd: [Option<String>; 3],
    #[schema(value_type = Vec<FormationPosition>, min_items = 4, max_items = 4)]
    pub formation_positions: [FormationPosition; 4],
}

/// Response returned by `PUT /v1/squad/presets/{preset_id}`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpsertSquadPresetResponse {
    pub preset: SquadPreset,
    pub squad_power: u32,
    pub synergy: ChainSynergyReport,
    pub active_chain_links: Vec<ChainLinkStatus>,
}

/// Mounts `/v1/squad/presets` and `/v1/squad/presets/{preset_id}`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/squad/presets", get(list_presets))
        .route("/squad/presets/{preset_id}", put(upsert_preset))
}

/// Validates and normalizes an incoming squad preset update/creation request (`400 BAD_REQUEST` on any invalid field).
pub fn validate_squad_preset_request(
    preset_id: &str,
    req: &UpsertSquadPresetRequest,
    raiden_operative_id: &str,
    owned_companion_ids: &HashSet<&str>,
) -> AppResult<(String, String, [Option<String>; 3])> {
    let normalized_id = preset_id.trim();
    if normalized_id.is_empty()
        || normalized_id.len() > 64
        || !normalized_id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err(AppError::BadRequest(
            "preset_id must be 1..=64 ASCII alphanumeric, '_' or '-' characters".to_string(),
        ));
    }

    let normalized_name = req.preset_name.trim();
    if normalized_name.is_empty() || normalized_name.len() > 48 {
        return Err(AppError::BadRequest(
            "preset_name must be between 1 and 48 characters".to_string(),
        ));
    }

    if req.slot_a_raiden_id.trim() != raiden_operative_id {
        return Err(AppError::BadRequest(format!(
            "slot_a_raiden_id must be locked to '{raiden_operative_id}'"
        )));
    }

    let mut seen_companions = HashSet::new();
    let mut normalized_slots: [Option<String>; 3] = Default::default();
    let slot_names = ["B", "C", "D"];

    for (idx, raw_slot) in req.slots_bcd.iter().enumerate() {
        let Some(raw_op) = raw_slot else {
            continue;
        };
        let op_id = raw_op.trim();
        if op_id.is_empty() {
            return Err(AppError::BadRequest(format!(
                "Slot {} cannot contain an empty operative_id (use null for an empty slot)",
                slot_names[idx]
            )));
        }
        if op_id == raiden_operative_id {
            return Err(AppError::BadRequest(format!(
                "'{raiden_operative_id}' is locked to Slot A and cannot be placed in Slot {}",
                slot_names[idx]
            )));
        }
        if !seen_companions.insert(op_id) {
            return Err(AppError::BadRequest(format!(
                "Duplicate operative '{op_id}' in Slots B/C/D"
            )));
        }
        if !owned_companion_ids.contains(op_id) {
            return Err(AppError::BadRequest(format!(
                "Operative '{op_id}' in Slot {} is not owned by this player",
                slot_names[idx]
            )));
        }
        normalized_slots[idx] = Some(op_id.to_string());
    }

    let mut seen_coords = HashSet::with_capacity(4);
    let mut seen_priorities = HashSet::with_capacity(4);

    for (idx, pos) in req.formation_positions.iter().enumerate() {
        if !(FORMATION_GRID_MIN_X..=FORMATION_GRID_MAX_X).contains(&pos.x)
            || !(FORMATION_GRID_MIN_Y..=FORMATION_GRID_MAX_Y).contains(&pos.y)
        {
            return Err(AppError::BadRequest(format!(
                "formation_positions[{idx}] coordinate ({}, {}) is outside allowed grid ({}..={}, {}..={})",
                pos.x,
                pos.y,
                FORMATION_GRID_MIN_X,
                FORMATION_GRID_MAX_X,
                FORMATION_GRID_MIN_Y,
                FORMATION_GRID_MAX_Y
            )));
        }
        if !seen_coords.insert((pos.x, pos.y)) {
            return Err(AppError::BadRequest(format!(
                "Duplicate formation coordinate ({}, {}) across squad slots",
                pos.x, pos.y
            )));
        }
        if !(1..=4).contains(&pos.turn_priority) {
            return Err(AppError::BadRequest(format!(
                "formation_positions[{idx}].turn_priority must be between 1 and 4"
            )));
        }
        if !seen_priorities.insert(pos.turn_priority) {
            return Err(AppError::BadRequest(format!(
                "Duplicate turn_priority {} across formation_positions",
                pos.turn_priority
            )));
        }
    }

    Ok((
        normalized_id.to_string(),
        normalized_name.to_string(),
        normalized_slots,
    ))
}

/// Lists all saved 4-hero squad presets for the authenticated player with compiled power and synergy links.
#[utoipa::path(
    get,
    path = "/v1/squad/presets",
    tag = "Squad",
    summary = "List player squad presets with server-compiled Squad Power and active chain links",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Player squad presets with compiled stats and chain synergy", body = ListSquadPresetsResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or custom hero profile not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn list_presets(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<ListSquadPresetsResponse>> {
    let (raiden, operatives, gear, mut presets) = load_squad_context(&state, &auth.user_id).await?;

    presets.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.preset_id.cmp(&b.preset_id))
    });

    let summaries = presets
        .into_iter()
        .map(|preset| summarize_preset(preset, &raiden, &operatives, &gear))
        .collect();

    Ok(Json(ListSquadPresetsResponse {
        presets: summaries,
        max_presets: MAX_SQUAD_PRESETS,
    }))
}

/// Validates and creates or updates a 4-hero squad preset, returning server-compiled Squad Power and active chain links.
#[utoipa::path(
    put,
    path = "/v1/squad/presets/{preset_id}",
    tag = "Squad",
    summary = "Validate and upsert a tactical 4-hero squad preset",
    security(("bearer_auth" = [])),
    params(
        ("preset_id" = String, Path, description = "Unique preset identifier within player's presets (e.g. preset_01, preset_boss_rush)")
    ),
    request_body = UpsertSquadPresetRequest,
    responses(
        (status = 200, description = "Squad preset saved with compiled Squad Power and chain synergy", body = UpsertSquadPresetResponse),
        (status = 400, description = "Invalid squad slot assignment, duplicate companion, invalid coordinates, or preset limit exceeded", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or custom hero profile not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn upsert_preset(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(preset_id): Path<String>,
    AppJson(req): AppJson<UpsertSquadPresetRequest>,
) -> AppResult<Json<UpsertSquadPresetResponse>> {
    let (raiden, operatives, gear, existing_presets) =
        load_squad_context(&state, &auth.user_id).await?;

    let owned_companion_ids: HashSet<&str> = operatives
        .iter()
        .map(|op| op.operative_id.as_str())
        .collect();
    let (normalized_preset_id, normalized_name, normalized_slots) =
        validate_squad_preset_request(&preset_id, &req, &raiden.operative_id, &owned_companion_ids)?;

    let existing = existing_presets
        .iter()
        .find(|p| p.preset_id == normalized_preset_id);

    if existing.is_none() && existing_presets.len() >= MAX_SQUAD_PRESETS {
        return Err(AppError::BadRequest(format!(
            "Maximum of {MAX_SQUAD_PRESETS} squad presets reached"
        )));
    }

    let now = Utc::now();
    let is_active = match req.is_active {
        Some(flag) => flag,
        None => existing
            .map(|p| p.is_active)
            .unwrap_or_else(|| existing_presets.is_empty()),
    };
    let created_at = existing.map(|p| p.created_at).unwrap_or(now);

    let preset = SquadPreset {
        user_id: auth.user_id.clone(),
        preset_id: normalized_preset_id.clone(),
        preset_name: normalized_name,
        is_active,
        slot_a_raiden_id: raiden.operative_id.clone(),
        slots_bcd: normalized_slots,
        formation_positions: req.formation_positions,
        created_at,
        updated_at: now,
    };

    if is_active {
        let now_str = rfc3339_timestamp(now);
        state
            .squad_presets()
            .update_many(
                doc! {
                    "user_id": &auth.user_id,
                    "preset_id": { "$ne": &normalized_preset_id },
                    "is_active": true,
                },
                doc! {
                    "$set": {
                        "is_active": false,
                        "updated_at": now_str,
                    }
                },
            )
            .await?;
    }

    state
        .squad_presets()
        .replace_one(
            doc! {
                "user_id": &auth.user_id,
                "preset_id": &normalized_preset_id,
            },
            &preset,
        )
        .upsert(true)
        .await?;

    let summary = summarize_preset(preset, &raiden, &operatives, &gear);
    Ok(Json(UpsertSquadPresetResponse {
        preset: summary.preset,
        squad_power: summary.squad_power,
        synergy: summary.synergy,
        active_chain_links: summary.active_chain_links,
    }))
}

fn summarize_preset(
    preset: SquadPreset,
    raiden: &CustomHeroProfile,
    operatives: &[OperativeInstance],
    gear: &[CyberGearInstance],
) -> SquadPresetWithSummary {
    let compiled = compile_squad(&preset, raiden, operatives, gear);
    let active_chain_links = compiled
        .synergy
        .links
        .iter()
        .filter(|link| link.active)
        .cloned()
        .collect();

    SquadPresetWithSummary {
        preset,
        squad_power: compiled.squad_power,
        synergy: compiled.synergy,
        active_chain_links,
    }
}

async fn load_squad_context(
    state: &AppState,
    user_id: &str,
) -> AppResult<(
    CustomHeroProfile,
    Vec<OperativeInstance>,
    Vec<CyberGearInstance>,
    Vec<SquadPreset>,
)> {
    let accounts_col = state.player_accounts();
    let heroes_col = state.custom_hero_profiles();
    let ops_col = state.operative_instances();
    let gear_col = state.cyber_gear_instances();
    let presets_col = state.squad_presets();

    let (account_opt, raiden_opt, operatives, gear, presets) = tokio::try_join!(
        async {
            accounts_col
                .find_one(doc! { "user_id": user_id })
                .await
                .map_err(AppError::from)
        },
        async {
            heroes_col
                .find_one(doc! { "user_id": user_id })
                .await
                .map_err(AppError::from)
        },
        find_all_by_user(&ops_col, user_id),
        find_all_by_user(&gear_col, user_id),
        find_all_by_user(&presets_col, user_id),
    )?;

    let account =
        account_opt.ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&account)?;

    let raiden = raiden_opt
        .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;

    Ok((raiden, operatives, gear, presets))
}

async fn find_all_by_user<T>(collection: &Collection<T>, user_id: &str) -> AppResult<Vec<T>>
where
    T: DeserializeOwned + Unpin + Send + Sync,
{
    let mut cursor = collection.find(doc! { "user_id": user_id }).await?;
    let mut items = Vec::new();
    while cursor.advance().await? {
        items.push(cursor.deserialize_current()?);
    }
    Ok(items)
}

fn ensure_account_active(account: &PlayerAccount) -> AppResult<()> {
    match account.status {
        AccountStatus::Active => Ok(()),
        AccountStatus::Suspended | AccountStatus::Banned | AccountStatus::PendingDeletion => {
            Err(AppError::Forbidden("Account is not active".to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_request() -> UpsertSquadPresetRequest {
        UpsertSquadPresetRequest {
            preset_name: "Campaign Alpha".to_string(),
            is_active: Some(true),
            slot_a_raiden_id: "raiden".to_string(),
            slots_bcd: [
                Some("reiko".to_string()),
                Some("jinx".to_string()),
                Some("xenon".to_string()),
            ],
            formation_positions: [
                FormationPosition {
                    x: 1,
                    y: 1,
                    turn_priority: 1,
                },
                FormationPosition {
                    x: 2,
                    y: 1,
                    turn_priority: 2,
                },
                FormationPosition {
                    x: 0,
                    y: 2,
                    turn_priority: 3,
                },
                FormationPosition {
                    x: 2,
                    y: 2,
                    turn_priority: 4,
                },
            ],
        }
    }

    fn owned_set() -> HashSet<&'static str> {
        HashSet::from(["reiko", "jinx", "xenon"])
    }

    fn assert_bad_request<T: std::fmt::Debug>(res: AppResult<T>) {
        match res {
            Err(AppError::BadRequest(_)) => {}
            other => panic!("expected AppError::BadRequest, got {other:?}"),
        }
    }

    #[test]
    fn valid_full_and_partial_squad_requests_pass_validation() {
        let owned = owned_set();
        let req = valid_request();
        let (id, name, slots) =
            validate_squad_preset_request(" preset_01 ", &req, "raiden", &owned).unwrap();
        assert_eq!(id, "preset_01");
        assert_eq!(name, "Campaign Alpha");
        assert_eq!(
            slots,
            [
                Some("reiko".to_string()),
                Some("jinx".to_string()),
                Some("xenon".to_string())
            ]
        );

        let mut partial = valid_request();
        partial.slots_bcd = [Some("reiko".to_string()), None, None];
        let (_, _, partial_slots) =
            validate_squad_preset_request("preset-duo_1", &partial, "raiden", &owned).unwrap();
        assert_eq!(partial_slots, [Some("reiko".to_string()), None, None]);
    }

    #[test]
    fn rejects_invalid_preset_id_and_preset_name_with_400() {
        let owned = owned_set();
        let req = valid_request();

        assert_bad_request(validate_squad_preset_request("", &req, "raiden", &owned));
        assert_bad_request(validate_squad_preset_request(
            "bad/preset",
            &req,
            "raiden",
            &owned,
        ));
        assert_bad_request(validate_squad_preset_request(
            &"a".repeat(65),
            &req,
            "raiden",
            &owned,
        ));

        let mut bad_name = valid_request();
        bad_name.preset_name = "   ".to_string();
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &bad_name,
            "raiden",
            &owned,
        ));

        bad_name.preset_name = "n".repeat(49);
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &bad_name,
            "raiden",
            &owned,
        ));
    }

    #[test]
    fn rejects_non_raiden_slot_a_and_raiden_in_companion_slots_with_400() {
        let owned = owned_set();

        let mut bad_slot_a = valid_request();
        bad_slot_a.slot_a_raiden_id = "reiko".to_string();
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &bad_slot_a,
            "raiden",
            &owned,
        ));

        let mut raiden_in_b = valid_request();
        raiden_in_b.slots_bcd[0] = Some("raiden".to_string());
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &raiden_in_b,
            "raiden",
            &owned,
        ));
    }

    #[test]
    fn rejects_duplicate_or_unowned_companion_slots_with_400() {
        let owned = owned_set();

        let mut dup = valid_request();
        dup.slots_bcd = [
            Some("reiko".to_string()),
            Some("reiko".to_string()),
            Some("xenon".to_string()),
        ];
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &dup,
            "raiden",
            &owned,
        ));

        let mut unowned = valid_request();
        unowned.slots_bcd[2] = Some("kurogane_boss".to_string());
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &unowned,
            "raiden",
            &owned,
        ));

        let mut blank_slot = valid_request();
        blank_slot.slots_bcd[1] = Some("   ".to_string());
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &blank_slot,
            "raiden",
            &owned,
        ));
    }

    #[test]
    fn rejects_invalid_or_duplicate_formation_positions_and_turn_priorities_with_400() {
        let owned = owned_set();

        let mut out_of_bounds = valid_request();
        out_of_bounds.formation_positions[2].x = 4;
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &out_of_bounds,
            "raiden",
            &owned,
        ));

        let mut neg_y = valid_request();
        neg_y.formation_positions[1].y = -1;
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &neg_y,
            "raiden",
            &owned,
        ));

        let mut dup_coord = valid_request();
        dup_coord.formation_positions[1].x = dup_coord.formation_positions[0].x;
        dup_coord.formation_positions[1].y = dup_coord.formation_positions[0].y;
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &dup_coord,
            "raiden",
            &owned,
        ));

        let mut bad_priority = valid_request();
        bad_priority.formation_positions[0].turn_priority = 0;
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &bad_priority,
            "raiden",
            &owned,
        ));

        let mut dup_priority = valid_request();
        dup_priority.formation_positions[3].turn_priority = 2;
        assert_bad_request(validate_squad_preset_request(
            "preset_01",
            &dup_priority,
            "raiden",
            &owned,
        ));
    }
}
