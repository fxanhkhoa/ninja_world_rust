use axum::extract::{Path, State};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::Utc;
use mongodb::bson::{doc, Bson, Document};
use mongodb::options::ReturnDocument;
use mongodb::Collection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::AuthUser;
use crate::models::{
    AccountStatus, CyberGearInstance, FormationPosition, GearForgeRecipe, GearSlot, PlayerAccount,
};
use crate::services::{
    apply_enhancement_step, compile_operative, compile_raiden, craft_gear_from_recipe,
    dismantle_yield, enhance_cost, evaluate_dismantle, find_forge_recipe, forge_recipes_catalog,
    select_best_auto_equip_loadout, CompiledOperativeDetail, DismantleSkip, EnhancementOutcome,
};

/// Response returned by `GET /v1/gear`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ListGearResponse {
    pub gear: Vec<CyberGearInstance>,
    pub forge_recipes: Vec<GearForgeRecipe>,
}

/// Request payload for `POST /v1/gear/equip` (equip, swap, or unequip when `gear_id` is `null`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EquipGearRequest {
    pub operative_id: String,
    #[serde(default)]
    pub gear_id: Option<String>,
    #[serde(default)]
    pub slot: Option<GearSlot>,
}

/// Response returned by `POST /v1/gear/equip`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EquipGearResponse {
    pub operative_id: String,
    pub slot: GearSlot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equipped_gear_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unequipped_gear_id: Option<String>,
    pub compiled: CompiledOperativeDetail,
}

/// Response returned by `POST /v1/gear/auto-equip/{operative_id}`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AutoEquipResponse {
    pub operative_id: String,
    #[schema(value_type = Vec<Option<String>>, min_items = 6, max_items = 6)]
    pub gear_ids: [Option<String>; 6],
    pub equipped_count: usize,
    pub compiled: CompiledOperativeDetail,
}

/// Response returned by `POST /v1/gear/{gear_id}/enhance`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EnhanceGearResponse {
    pub gear: CyberGearInstance,
    pub outcome: EnhancementOutcome,
    pub credits_spent: i64,
    pub cyber_parts_spent: i64,
    pub remaining_credits: i64,
    pub remaining_cyber_parts: i64,
}

/// Request payload for `POST /v1/gear/forge`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ForgeGearRequest {
    pub recipe_id: String,
}

/// Response returned by `POST /v1/gear/forge`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ForgeGearResponse {
    pub gear: CyberGearInstance,
    pub recipe_id: String,
    pub credits_spent: i64,
    pub blueprints_spent: i64,
    pub trigger_chips_spent: i64,
    pub remaining_credits: i64,
    pub remaining_blueprints: i64,
    pub remaining_trigger_chips: i64,
}

/// Request payload for `PATCH /v1/gear/{gear_id}/flags`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateGearFlagsRequest {
    #[serde(default)]
    pub is_locked: Option<bool>,
    #[serde(default)]
    pub is_favorite: Option<bool>,
}

/// Response returned by `PATCH /v1/gear/{gear_id}/flags`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateGearFlagsResponse {
    pub gear: CyberGearInstance,
}

/// Request payload for `POST /v1/gear/dismantle`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DismantleGearRequest {
    pub gear_ids: Vec<String>,
}

/// Response returned by `POST /v1/gear/dismantle`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DismantleGearResponse {
    pub dismantled_gear_ids: Vec<String>,
    pub skipped: Vec<DismantleSkip>,
    pub credits_gained: i64,
    pub cyber_parts_gained: i64,
    pub remaining_credits: i64,
    pub remaining_cyber_parts: i64,
}

#[derive(Debug, Clone, Copy, Default)]
struct GearCurrencyCosts {
    credits: i64,
    cyber_parts: i64,
    blueprints: i64,
    trigger_chips: i64,
}

/// Mounts all `/v1/gear*` routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/gear", get(list_gear))
        .route("/gear/equip", post(equip_gear))
        .route("/gear/auto-equip/{operative_id}", post(auto_equip_gear))
        .route("/gear/{gear_id}/enhance", post(enhance_gear))
        .route("/gear/forge", post(forge_gear))
        .route("/gear/{gear_id}/flags", patch(update_gear_flags))
        .route("/gear/dismantle", post(dismantle_gear))
}

/// Lists all player-owned Cyber-Gear items and the static forge recipe catalog.
#[utoipa::path(
    get,
    path = "/v1/gear",
    tag = "Gear",
    summary = "List player Cyber-Gear inventory and forge recipes",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Cyber-Gear inventory and forge recipes", body = ListGearResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn list_gear(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<ListGearResponse>> {
    ensure_active_account(&state, &auth.user_id).await?;
    let mut gear = find_all_by_user(&state.cyber_gear_instances(), &auth.user_id).await?;
    gear.sort_by(|a, b| a.gear_id.cmp(&b.gear_id));

    Ok(Json(ListGearResponse {
        gear,
        forge_recipes: forge_recipes_catalog(),
    }))
}

/// Equips, swaps, or unequips a Cyber-Gear item into an operative's matching slot.
#[utoipa::path(
    post,
    path = "/v1/gear/equip",
    tag = "Gear",
    summary = "Equip, swap, or unequip a Cyber-Gear item on Raiden or a companion",
    security(("bearer_auth" = [])),
    request_body = EquipGearRequest,
    responses(
        (status = 200, description = "Gear slot updated with recompiled operative stats", body = EquipGearResponse),
        (status = 400, description = "Invalid operative/slot mismatch or missing slot when unequipping", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Account, operative, or gear item not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn equip_gear(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<EquipGearRequest>,
) -> AppResult<Json<EquipGearResponse>> {
    let op_id = req.operative_id.trim();
    if op_id.is_empty() {
        return Err(AppError::BadRequest(
            "operative_id cannot be empty".to_string(),
        ));
    }

    ensure_active_account(&state, &auth.user_id).await?;
    let current_gear_ids = load_operative_gear_ids(&state, &auth.user_id, op_id).await?;
    let now_str = rfc3339_timestamp(Utc::now());

    let (slot, equipped_gear_id, unequipped_gear_id) = match req.gear_id.as_deref().map(str::trim) {
        Some(gid) if !gid.is_empty() => {
            let gear_item = state
                .cyber_gear_instances()
                .find_one(doc! {
                    "user_id": &auth.user_id,
                    "gear_id": gid,
                })
                .await?
                .ok_or_else(|| AppError::NotFound(format!("Cyber-Gear '{gid}' not found")))?;

            if let Some(req_slot) = req.slot {
                if req_slot != gear_item.slot {
                    return Err(AppError::BadRequest(format!(
                        "Gear '{gid}' belongs to slot {:?}, not {:?}",
                        gear_item.slot, req_slot
                    )));
                }
            }

            let slot = gear_item.slot;
            let slot_idx = slot.as_index();
            let old_gid = current_gear_ids[slot_idx].clone();

            // Clear previous occupant on target operative if different.
            if let Some(prev_gid) = old_gid.as_deref() {
                if prev_gid != gid {
                    unset_gear_owner(&state, &auth.user_id, prev_gid, &now_str).await?;
                }
            }

            // Detach gear from previous operative if moving across heroes.
            if let Some(prev_owner) = gear_item.owner_operative_id.as_deref() {
                if prev_owner != op_id {
                    set_operative_slot(&state, &auth.user_id, prev_owner, slot_idx, None, &now_str)
                        .await?;
                }
            }

            // Assign gear ownership and target operative slot.
            set_gear_owner(&state, &auth.user_id, gid, op_id, &now_str).await?;
            set_operative_slot(&state, &auth.user_id, op_id, slot_idx, Some(gid), &now_str)
                .await?;

            let unequipped = old_gid.filter(|prev| prev != gid);
            (slot, Some(gid.to_string()), unequipped)
        }
        _ => {
            let slot = req.slot.ok_or_else(|| {
                AppError::BadRequest("slot is required when unequipping (gear_id is null)".to_string())
            })?;
            let slot_idx = slot.as_index();
            let old_gid = current_gear_ids[slot_idx].clone();
            if let Some(prev_gid) = old_gid.as_deref() {
                unset_gear_owner(&state, &auth.user_id, prev_gid, &now_str).await?;
            }
            set_operative_slot(&state, &auth.user_id, op_id, slot_idx, None, &now_str).await?;
            (slot, None, old_gid)
        }
    };

    let compiled = compile_target_operative(&state, &auth.user_id, op_id).await?;
    Ok(Json(EquipGearResponse {
        operative_id: op_id.to_string(),
        slot,
        equipped_gear_id,
        unequipped_gear_id,
        compiled,
    }))
}

/// Scores unequipped inventory and equips the best available loadout onto an operative without stealing from teammates.
#[utoipa::path(
    post,
    path = "/v1/gear/auto-equip/{operative_id}",
    tag = "Gear",
    summary = "Auto-equip the highest-scoring unequipped Cyber-Gear loadout for an operative",
    security(("bearer_auth" = [])),
    params(
        ("operative_id" = String, Path, description = "Target operative identifier (raiden, reiko, jinx, xenon, etc.)")
    ),
    responses(
        (status = 200, description = "Optimal loadout equipped and stats recompiled", body = AutoEquipResponse),
        (status = 400, description = "Invalid operative_id", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or operative not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn auto_equip_gear(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(operative_id): Path<String>,
) -> AppResult<Json<AutoEquipResponse>> {
    let op_id = operative_id.trim();
    if op_id.is_empty() {
        return Err(AppError::BadRequest(
            "operative_id cannot be empty".to_string(),
        ));
    }

    ensure_active_account(&state, &auth.user_id).await?;
    let current_gear_ids = load_operative_gear_ids(&state, &auth.user_id, op_id).await?;
    let inventory = find_all_by_user(&state.cyber_gear_instances(), &auth.user_id).await?;

    let selected = select_best_auto_equip_loadout(op_id, &current_gear_ids, &inventory);
    let now_str = rfc3339_timestamp(Utc::now());

    for slot in GearSlot::ALL {
        let idx = slot.as_index();
        let prev = current_gear_ids[idx].as_deref();
        let next = selected[idx].as_deref();
        if prev != next {
            if let Some(prev_gid) = prev {
                unset_gear_owner(&state, &auth.user_id, prev_gid, &now_str).await?;
            }
            if let Some(next_gid) = next {
                set_gear_owner(&state, &auth.user_id, next_gid, op_id, &now_str).await?;
            }
        }
    }

    let gear_ids_bson = mongodb::bson::to_bson(&selected)?;
    set_operative_all_slots(&state, &auth.user_id, op_id, gear_ids_bson, &now_str).await?;

    let equipped_count = selected.iter().filter(|slot| slot.is_some()).count();
    let compiled = compile_target_operative(&state, &auth.user_id, op_id).await?;

    Ok(Json(AutoEquipResponse {
        operative_id: op_id.to_string(),
        gear_ids: selected,
        equipped_count,
        compiled,
    }))
}

/// Enhances a Cyber-Gear item by `+1` (up to `+15`), rolling/boosting procedural sub-stats at `+3/+6/+9/+12/+15`.
#[utoipa::path(
    post,
    path = "/v1/gear/{gear_id}/enhance",
    tag = "Gear",
    summary = "Enhance Cyber-Gear (+1 to +15) with milestone sub-stat rolls/boosts",
    security(("bearer_auth" = [])),
    params(
        ("gear_id" = String, Path, description = "Player-owned Cyber-Gear identifier")
    ),
    responses(
        (status = 200, description = "Cyber-Gear enhanced and currencies deducted atomically", body = EnhanceGearResponse),
        (status = 400, description = "Already maxed at +15 or insufficient Credits/Cyber-Parts", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Account or Cyber-Gear item not found", body = ErrorEnvelope),
        (status = 409, description = "Concurrent enhancement conflict detected", body = ErrorEnvelope),
    )
)]
pub(crate) async fn enhance_gear(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(gear_id): Path<String>,
) -> AppResult<Json<EnhanceGearResponse>> {
    let gid = gear_id.trim();
    if gid.is_empty() {
        return Err(AppError::BadRequest("gear_id cannot be empty".to_string()));
    }

    ensure_active_account(&state, &auth.user_id).await?;
    let mut gear = state
        .cyber_gear_instances()
        .find_one(doc! {
            "user_id": &auth.user_id,
            "gear_id": gid,
        })
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Cyber-Gear '{gid}' not found")))?;

    let (credits_cost, cyber_parts_cost) = enhance_cost(gear.enhance_level, gear.rarity)?;
    let prev_level = gear.enhance_level;
    let costs = GearCurrencyCosts {
        credits: credits_cost,
        cyber_parts: cyber_parts_cost,
        ..GearCurrencyCosts::default()
    };

    let now = Utc::now();
    let now_str = rfc3339_timestamp(now);
    let updated_account = deduct_currencies_atomic(&state, &auth.user_id, costs, &now_str).await?;

    let outcome = match apply_enhancement_step(&mut gear, random_seed(), now) {
        Ok(outcome) => outcome,
        Err(err) => {
            refund_currencies(&state, &auth.user_id, costs).await;
            return Err(err);
        }
    };

    let sub_stats_bson = mongodb::bson::to_bson(&gear.sub_stats)?;
    let gear_update = state
        .cyber_gear_instances()
        .find_one_and_update(
            doc! {
                "user_id": &auth.user_id,
                "gear_id": gid,
                "enhance_level": i64::from(prev_level),
            },
            doc! {
                "$set": {
                    "enhance_level": i64::from(gear.enhance_level),
                    "main_stat_value": f64::from(gear.main_stat_value),
                    "sub_stats": sub_stats_bson,
                    "updated_at": &now_str,
                }
            },
        )
        .return_document(ReturnDocument::After)
        .await;

    let updated_gear = match gear_update {
        Ok(Some(item)) => item,
        Ok(None) => {
            refund_currencies(&state, &auth.user_id, costs).await;
            return Err(AppError::Conflict(
                "Cyber-Gear changed concurrently; please retry enhance".to_string(),
            ));
        }
        Err(err) => {
            refund_currencies(&state, &auth.user_id, costs).await;
            return Err(err.into());
        }
    };

    Ok(Json(EnhanceGearResponse {
        gear: updated_gear,
        outcome,
        credits_spent: credits_cost,
        cyber_parts_spent: cyber_parts_cost,
        remaining_credits: updated_account.credits,
        remaining_cyber_parts: updated_account.cyber_parts,
    }))
}

/// Crafts a new Cyber-Gear piece from a forge recipe, deducting Blueprints, Trigger Chips, and Credits atomically.
#[utoipa::path(
    post,
    path = "/v1/gear/forge",
    tag = "Gear",
    summary = "Forge a new Cyber-Gear item using Blueprints, Trigger Chips, and Credits",
    security(("bearer_auth" = [])),
    request_body = ForgeGearRequest,
    responses(
        (status = 200, description = "New Cyber-Gear crafted and persisted", body = ForgeGearResponse),
        (status = 400, description = "Insufficient Credits, Blueprints, or Trigger Chips", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Account or forge recipe not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn forge_gear(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<ForgeGearRequest>,
) -> AppResult<Json<ForgeGearResponse>> {
    let recipe_id = req.recipe_id.trim();
    let recipe = find_forge_recipe(recipe_id)
        .ok_or_else(|| AppError::NotFound(format!("Forge recipe '{recipe_id}' not found")))?;

    ensure_active_account(&state, &auth.user_id).await?;

    let costs = GearCurrencyCosts {
        credits: recipe.credit_cost,
        blueprints: recipe.blueprint_cost,
        trigger_chips: recipe.trigger_chip_cost,
        ..GearCurrencyCosts::default()
    };
    let now = Utc::now();
    let now_str = rfc3339_timestamp(now);
    let updated_account = deduct_currencies_atomic(&state, &auth.user_id, costs, &now_str).await?;

    let gear_id = format!("gear_{}", Uuid::new_v4().simple());
    let crafted = craft_gear_from_recipe(&recipe, &auth.user_id, gear_id, random_seed(), now);

    if let Err(err) = state.cyber_gear_instances().insert_one(&crafted).await {
        refund_currencies(&state, &auth.user_id, costs).await;
        return Err(err.into());
    }

    Ok(Json(ForgeGearResponse {
        gear: crafted,
        recipe_id: recipe.recipe_id,
        credits_spent: costs.credits,
        blueprints_spent: costs.blueprints,
        trigger_chips_spent: costs.trigger_chips,
        remaining_credits: updated_account.credits,
        remaining_blueprints: updated_account.blueprints,
        remaining_trigger_chips: updated_account.trigger_chips,
    }))
}

/// Toggles `is_locked` and/or `is_favorite` protection flags on a player-owned Cyber-Gear item.
#[utoipa::path(
    patch,
    path = "/v1/gear/{gear_id}/flags",
    tag = "Gear",
    summary = "Toggle lock and favorite protection flags on a Cyber-Gear item",
    security(("bearer_auth" = [])),
    params(
        ("gear_id" = String, Path, description = "Player-owned Cyber-Gear identifier")
    ),
    request_body = UpdateGearFlagsRequest,
    responses(
        (status = 200, description = "Protection flags updated", body = UpdateGearFlagsResponse),
        (status = 400, description = "No flag fields provided", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Account or Cyber-Gear item not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn update_gear_flags(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(gear_id): Path<String>,
    AppJson(req): AppJson<UpdateGearFlagsRequest>,
) -> AppResult<Json<UpdateGearFlagsResponse>> {
    if req.is_locked.is_none() && req.is_favorite.is_none() {
        return Err(AppError::BadRequest(
            "Provide at least one of is_locked or is_favorite".to_string(),
        ));
    }

    ensure_active_account(&state, &auth.user_id).await?;
    let mut set_doc = doc! {
        "updated_at": rfc3339_timestamp(Utc::now()),
    };
    if let Some(is_locked) = req.is_locked {
        set_doc.insert("is_locked", is_locked);
    }
    if let Some(is_favorite) = req.is_favorite {
        set_doc.insert("is_favorite", is_favorite);
    }

    let updated = state
        .cyber_gear_instances()
        .find_one_and_update(
            doc! {
                "user_id": &auth.user_id,
                "gear_id": gear_id.trim(),
            },
            doc! { "$set": set_doc },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Cyber-Gear '{}' not found", gear_id.trim())))?;

    Ok(Json(UpdateGearFlagsResponse { gear: updated }))
}

/// Bulk-dismantles unequipped, unlocked, non-favorite Cyber-Gear items and credits Credits & Cyber-Parts atomically.
#[utoipa::path(
    post,
    path = "/v1/gear/dismantle",
    tag = "Gear",
    summary = "Bulk dismantle eligible Cyber-Gear (skips locked, favorite, equipped, and missing items)",
    security(("bearer_auth" = [])),
    request_body = DismantleGearRequest,
    responses(
        (status = 200, description = "Eligible Cyber-Gear dismantled and currencies credited", body = DismantleGearResponse),
        (status = 400, description = "Invalid request or zero eligible items to dismantle", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn dismantle_gear(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<DismantleGearRequest>,
) -> AppResult<Json<DismantleGearResponse>> {
    ensure_active_account(&state, &auth.user_id).await?;
    let inventory = find_all_by_user(&state.cyber_gear_instances(), &auth.user_id).await?;
    let plan = evaluate_dismantle(&req.gear_ids, &inventory)?;

    if plan.eligible_gear_ids.is_empty() {
        return Err(AppError::BadRequest(
            "No eligible unequipped, unlocked, non-favorite gear items to dismantle".to_string(),
        ));
    }

    let mut dismantled_gear_ids = Vec::with_capacity(plan.eligible_gear_ids.len());
    let mut skipped = plan.skipped;
    let mut credits_gained: i64 = 0;
    let mut cyber_parts_gained: i64 = 0;

    for gid in plan.eligible_gear_ids {
        let deleted = state
            .cyber_gear_instances()
            .find_one_and_delete(doc! {
                "user_id": &auth.user_id,
                "gear_id": &gid,
                "is_locked": false,
                "is_favorite": false,
                "$or": [
                    { "owner_operative_id": { "$exists": false } },
                    { "owner_operative_id": Bson::Null },
                ],
            })
            .await?;

        if let Some(item) = deleted {
            let (credits, parts) = dismantle_yield(&item);
            credits_gained += credits;
            cyber_parts_gained += parts;
            dismantled_gear_ids.push(gid);
        } else {
            skipped.push(DismantleSkip {
                gear_id: gid,
                reason: "protected_or_removed".to_string(),
            });
        }
    }

    if dismantled_gear_ids.is_empty() {
        return Err(AppError::BadRequest(
            "No eligible unequipped, unlocked, non-favorite gear items to dismantle".to_string(),
        ));
    }

    let now_str = rfc3339_timestamp(Utc::now());
    let updated_account = state
        .player_accounts()
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$inc": {
                    "credits": credits_gained,
                    "cyber_parts": cyber_parts_gained,
                },
                "$set": { "updated_at": now_str },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;

    Ok(Json(DismantleGearResponse {
        dismantled_gear_ids,
        skipped,
        credits_gained,
        cyber_parts_gained,
        remaining_credits: updated_account.credits,
        remaining_cyber_parts: updated_account.cyber_parts,
    }))
}

async fn load_operative_gear_ids(
    state: &AppState,
    user_id: &str,
    operative_id: &str,
) -> AppResult<[Option<String>; 6]> {
    if operative_id == "raiden" {
        let hero = state
            .custom_hero_profiles()
            .find_one(doc! { "user_id": user_id })
            .await?
            .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;
        return Ok(hero.gear_ids);
    }

    let op = state
        .operative_instances()
        .find_one(doc! {
            "user_id": user_id,
            "operative_id": operative_id,
        })
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Operative '{operative_id}' not found")))?;
    Ok(op.gear_ids)
}

async fn set_gear_owner(
    state: &AppState,
    user_id: &str,
    gear_id: &str,
    operative_id: &str,
    now_str: &str,
) -> AppResult<()> {
    state
        .cyber_gear_instances()
        .update_one(
            doc! { "user_id": user_id, "gear_id": gear_id },
            doc! {
                "$set": {
                    "owner_operative_id": operative_id,
                    "updated_at": now_str,
                }
            },
        )
        .await?;
    Ok(())
}

async fn unset_gear_owner(
    state: &AppState,
    user_id: &str,
    gear_id: &str,
    now_str: &str,
) -> AppResult<()> {
    state
        .cyber_gear_instances()
        .update_one(
            doc! { "user_id": user_id, "gear_id": gear_id },
            doc! {
                "$unset": { "owner_operative_id": "" },
                "$set": { "updated_at": now_str },
            },
        )
        .await?;
    Ok(())
}

async fn set_operative_slot(
    state: &AppState,
    user_id: &str,
    operative_id: &str,
    slot_idx: usize,
    gear_id: Option<&str>,
    now_str: &str,
) -> AppResult<()> {
    let field = format!("gear_ids.{slot_idx}");
    let val = match gear_id {
        Some(id) => Bson::String(id.to_string()),
        None => Bson::Null,
    };
    let update = doc! {
        "$set": {
            field: val,
            "updated_at": now_str,
        }
    };

    if operative_id == "raiden" {
        state
            .custom_hero_profiles()
            .update_one(doc! { "user_id": user_id }, update)
            .await?;
    } else {
        state
            .operative_instances()
            .update_one(
                doc! { "user_id": user_id, "operative_id": operative_id },
                update,
            )
            .await?;
    }
    Ok(())
}

async fn set_operative_all_slots(
    state: &AppState,
    user_id: &str,
    operative_id: &str,
    gear_ids_bson: Bson,
    now_str: &str,
) -> AppResult<()> {
    let update = doc! {
        "$set": {
            "gear_ids": gear_ids_bson,
            "updated_at": now_str,
        }
    };

    if operative_id == "raiden" {
        state
            .custom_hero_profiles()
            .update_one(doc! { "user_id": user_id }, update)
            .await?;
    } else {
        state
            .operative_instances()
            .update_one(
                doc! { "user_id": user_id, "operative_id": operative_id },
                update,
            )
            .await?;
    }
    Ok(())
}

async fn compile_target_operative(
    state: &AppState,
    user_id: &str,
    operative_id: &str,
) -> AppResult<CompiledOperativeDetail> {
    let inventory = find_all_by_user(&state.cyber_gear_instances(), user_id).await?;
    if operative_id == "raiden" {
        let hero = state
            .custom_hero_profiles()
            .find_one(doc! { "user_id": user_id })
            .await?
            .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;
        return Ok(compile_raiden(&hero, &inventory, FormationPosition::default()));
    }

    let op = state
        .operative_instances()
        .find_one(doc! {
            "user_id": user_id,
            "operative_id": operative_id,
        })
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Operative '{operative_id}' not found")))?;
    Ok(compile_operative(
        "B",
        &op,
        &inventory,
        FormationPosition::default(),
    ))
}

async fn deduct_currencies_atomic(
    state: &AppState,
    user_id: &str,
    costs: GearCurrencyCosts,
    now_str: &str,
) -> AppResult<PlayerAccount> {
    let mut filter = doc! {
        "user_id": user_id,
        "status": "active",
    };
    let mut inc_doc = Document::new();

    if costs.credits > 0 {
        filter.insert("credits", doc! { "$gte": costs.credits });
        inc_doc.insert("credits", -costs.credits);
    }
    if costs.cyber_parts > 0 {
        filter.insert("cyber_parts", doc! { "$gte": costs.cyber_parts });
        inc_doc.insert("cyber_parts", -costs.cyber_parts);
    }
    if costs.blueprints > 0 {
        filter.insert("blueprints", doc! { "$gte": costs.blueprints });
        inc_doc.insert("blueprints", -costs.blueprints);
    }
    if costs.trigger_chips > 0 {
        filter.insert("trigger_chips", doc! { "$gte": costs.trigger_chips });
        inc_doc.insert("trigger_chips", -costs.trigger_chips);
    }

    let update = if inc_doc.is_empty() {
        doc! { "$set": { "updated_at": now_str } }
    } else {
        doc! {
            "$inc": inc_doc,
            "$set": { "updated_at": now_str },
        }
    };

    state
        .player_accounts()
        .find_one_and_update(filter, update)
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::BadRequest("Insufficient resources".to_string()))
}

async fn refund_currencies(state: &AppState, user_id: &str, costs: GearCurrencyCosts) {
    let mut inc_doc = Document::new();
    if costs.credits > 0 {
        inc_doc.insert("credits", costs.credits);
    }
    if costs.cyber_parts > 0 {
        inc_doc.insert("cyber_parts", costs.cyber_parts);
    }
    if costs.blueprints > 0 {
        inc_doc.insert("blueprints", costs.blueprints);
    }
    if costs.trigger_chips > 0 {
        inc_doc.insert("trigger_chips", costs.trigger_chips);
    }
    if inc_doc.is_empty() {
        return;
    }

    if let Err(err) = state
        .player_accounts()
        .update_one(
            doc! { "user_id": user_id },
            doc! {
                "$inc": inc_doc,
                "$set": { "updated_at": rfc3339_timestamp(Utc::now()) },
            },
        )
        .await
    {
        tracing::error!(user_id = %user_id, error = %err, "Failed to refund currencies after gear operation failure");
    }
}

async fn ensure_active_account(state: &AppState, user_id: &str) -> AppResult<PlayerAccount> {
    let account = state
        .player_accounts()
        .find_one(doc! { "user_id": user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    match account.status {
        AccountStatus::Active => Ok(account),
        AccountStatus::Suspended | AccountStatus::Banned | AccountStatus::PendingDeletion => {
            Err(AppError::Forbidden("Account is not active".to_string()))
        }
    }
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

fn random_seed() -> u64 {
    let bytes = *Uuid::new_v4().as_bytes();
    u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}
