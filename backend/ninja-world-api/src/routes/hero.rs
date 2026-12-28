use std::collections::HashSet;

use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use mongodb::bson::{doc, Document};
use mongodb::options::ReturnDocument;
use mongodb::Collection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::AuthUser;
use crate::models::{
    AccountStatus, CombatVerb, CustomHeroProfile, CustomSkillLoadout, CustomSkillSlot,
    CyberGearInstance, FormationPosition, OperativeInstance, PlayerAccount,
};
use crate::services::{
    compile_operative, compile_raiden, find_skill_module, find_skill_node, list_skill_modules,
    CompiledOperativeDetail, SkillModuleDef, SkillNodeDef, RAIDEN_SKILL_TREE,
};

/// Maximum number of interchangeable Ninjutsu trigger protocols equipped on Raiden.
pub const MAX_EQUIPPED_PROTOCOLS: usize = 2;
/// Maximum number of verbs in Raiden's starter combo architect sequence.
pub const MAX_STARTER_COMBO_LEN: usize = 3;
/// Maximum operative level cap for companions.
pub const MAX_OPERATIVE_LEVEL: u32 = 60;
/// Maximum levels granted in a single batch level-up request.
pub const MAX_LEVEL_UP_BATCH: u32 = 10;
/// Maximum star rank for companion promotion.
pub const MAX_OPERATIVE_RANK_STARS: u8 = 5;
/// Maximum skill level per companion skill.
pub const MAX_SKILL_LEVEL: u32 = 10;

/// Supported armor cosmetic shaders for KAGE-01 Raiden.
pub const VALID_COSMETIC_SHADERS: &[&str] = &[
    "neo_edo_obsidian",
    "neon_cyan_matte",
    "void_violet_chrome",
    "crimson_ronin_carbon",
    "ghost_titanium_white",
];
/// Supported visor HUD styles for KAGE-01 Raiden.
pub const VALID_VISOR_STYLES: &[&str] = &[
    "visor_cyan_mk1",
    "visor_hud_v2",
    "visor_tactical_hud_v3",
    "visor_oni_holo",
    "visor_stealth_slit",
];
/// Supported plasma blade variants for KAGE-01 Raiden.
pub const VALID_PLASMA_BLADE_VARIANTS: &[&str] = &[
    "blade_neon_katana",
    "blade_void_edge",
    "blade_monomolecular_cyan",
    "blade_plasma_wakizashi",
    "blade_kurogane_crimson",
];
/// Supported modular Ninjutsu trigger protocols for KAGE-01 Raiden.
pub const VALID_TRIGGER_PROTOCOLS: &[&str] = &[
    "proto_ignite_displace",
    "proto_stealth_opening",
    "proto_emp_breaker",
    "proto_cascade_amp",
    "proto_execute_mark",
];

/// Serializable skill node definition exposed in the Heroes roster response.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SkillNodeCatalogEntry {
    pub node_id: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prerequisite_id: Option<String>,
    pub credit_cost: i64,
    pub xp_cost: u64,
    pub hp_percent: f32,
    pub atk_percent: f32,
    pub def_percent: f32,
    pub flat_spd: f32,
    pub crit_rate: f32,
    pub crit_damage: f32,
    pub energy_gain: f32,
    pub penetration: f32,
    pub chain_trigger_dmg: f32,
    pub starting_energy: i32,
}

impl From<&SkillNodeDef> for SkillNodeCatalogEntry {
    fn from(def: &SkillNodeDef) -> Self {
        Self {
            node_id: def.node_id.to_string(),
            display_name: def.display_name.to_string(),
            prerequisite_id: def.prerequisite_id.map(str::to_string),
            credit_cost: def.credit_cost,
            xp_cost: def.xp_cost,
            hp_percent: def.hp_percent,
            atk_percent: def.atk_percent,
            def_percent: def.def_percent,
            flat_spd: def.flat_spd,
            crit_rate: def.crit_rate,
            crit_damage: def.crit_damage,
            energy_gain: def.energy_gain,
            penetration: def.penetration,
            chain_trigger_dmg: def.chain_trigger_dmg,
            starting_energy: def.starting_energy,
        }
    }
}

/// Serializable skill module definition exposed in the Heroes roster response.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SkillModuleCatalogEntry {
    pub module_id: String,
    pub slot: CustomSkillSlot,
    pub display_name: String,
    pub description: String,
    pub verb: CombatVerb,
    #[serde(default)]
    pub capture_tags: Vec<String>,
    pub resulting_tag: String,
    pub base_damage: f32,
    pub primary_param: f32,
    pub secondary_param: f32,
    pub anim_key: String,
    pub approach_style: String,
}

impl From<&SkillModuleDef> for SkillModuleCatalogEntry {
    fn from(def: &SkillModuleDef) -> Self {
        Self {
            module_id: def.module_id.to_string(),
            slot: def.slot,
            display_name: def.display_name.to_string(),
            description: def.description.to_string(),
            verb: def.verb,
            capture_tags: def.capture_tags.iter().map(|s| (*s).to_string()).collect(),
            resulting_tag: def.resulting_tag.to_string(),
            base_damage: def.base_damage,
            primary_param: def.primary_param,
            secondary_param: def.secondary_param,
            anim_key: def.anim_key.to_string(),
            approach_style: def.approach_style.to_string(),
        }
    }
}

/// Companion operative paired with its server-compiled stats and power score.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompanionWithCompiled {
    pub operative: OperativeInstance,
    pub compiled: CompiledOperativeDetail,
}

/// Response returned by `GET /v1/heroes`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HeroesRosterResponse {
    pub raiden: CustomHeroProfile,
    pub raiden_compiled: CompiledOperativeDetail,
    pub skill_tree_catalog: Vec<SkillNodeCatalogEntry>,
    #[serde(default)]
    pub skill_module_catalog: Vec<SkillModuleCatalogEntry>,
    pub companions: Vec<CompanionWithCompiled>,
}

/// Request payload for `PUT /v1/heroes/raiden/loadout`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateRaidenLoadoutRequest {
    pub custom_skill_loadout: CustomSkillLoadout,
    #[serde(default)]
    pub display_name: Option<String>,
}

/// Response returned by `PUT /v1/heroes/raiden/loadout`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateRaidenLoadoutResponse {
    pub raiden: CustomHeroProfile,
    pub compiled: CompiledOperativeDetail,
}

/// Request payload for `PUT /v1/heroes/raiden/cosmetics`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateRaidenCosmeticsRequest {
    pub cosmetic_shader_id: String,
    pub visor_style_id: String,
    pub plasma_blade_variant_id: String,
}

/// Response returned by `PUT /v1/heroes/raiden/cosmetics`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateRaidenCosmeticsResponse {
    pub raiden: CustomHeroProfile,
}

/// Request payload for `POST /v1/heroes/raiden/skill-tree/unlock`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UnlockSkillNodeRequest {
    pub node_id: String,
}

/// Response returned by `POST /v1/heroes/raiden/skill-tree/unlock`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UnlockSkillNodeResponse {
    pub unlocked_node_id: String,
    pub raiden: CustomHeroProfile,
    pub compiled: CompiledOperativeDetail,
    pub remaining_credits: i64,
    pub remaining_hero_xp: u64,
}

/// Request payload for `PUT /v1/heroes/raiden/protocols`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateRaidenProtocolsRequest {
    pub equipped_trigger_protocols: Vec<String>,
    pub starter_combo_sequence: Vec<CombatVerb>,
}

/// Response returned by `PUT /v1/heroes/raiden/protocols`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateRaidenProtocolsResponse {
    pub raiden: CustomHeroProfile,
    pub compiled: CompiledOperativeDetail,
}

/// Supported upgrade operations for recruited companion operatives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompanionUpgradeAction {
    LevelUp,
    PromoteRank,
    UpgradeSkill,
}

/// Request payload for `POST /v1/heroes/{operative_id}/upgrade`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpgradeOperativeRequest {
    pub action: CompanionUpgradeAction,
    #[serde(default)]
    pub levels: Option<u32>,
    #[serde(default)]
    pub skill_id: Option<String>,
}

/// Response returned by `POST /v1/heroes/{operative_id}/upgrade`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpgradeOperativeResponse {
    pub operative: OperativeInstance,
    pub compiled: CompiledOperativeDetail,
    pub credits_spent: i64,
    pub cyber_parts_spent: i64,
    pub trigger_chips_spent: i64,
    pub cyber_cores_spent: i64,
    pub remaining_credits: i64,
    pub remaining_cyber_parts: i64,
    pub remaining_trigger_chips: i64,
    pub remaining_cyber_cores: i64,
}

/// Mounts all `/v1/heroes*` routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/heroes", get(get_heroes))
        .route("/heroes/raiden/cosmetics", put(update_raiden_cosmetics))
        .route(
            "/heroes/raiden/skill-tree/unlock",
            post(unlock_raiden_skill_node),
        )
        .route("/heroes/raiden/protocols", put(update_raiden_protocols))
        .route("/heroes/raiden/loadout", put(update_raiden_loadout))
        .route("/heroes/{operative_id}/upgrade", post(upgrade_operative))
}

/// Validates cosmetic customization selections for KAGE-01 Raiden.
pub fn validate_cosmetics(req: &UpdateRaidenCosmeticsRequest) -> AppResult<(String, String, String)> {
    let shader = req.cosmetic_shader_id.trim();
    if !VALID_COSMETIC_SHADERS.contains(&shader) {
        return Err(AppError::BadRequest(format!(
            "Unknown cosmetic_shader_id '{shader}'"
        )));
    }

    let visor = req.visor_style_id.trim();
    if !VALID_VISOR_STYLES.contains(&visor) {
        return Err(AppError::BadRequest(format!(
            "Unknown visor_style_id '{visor}'"
        )));
    }

    let blade = req.plasma_blade_variant_id.trim();
    if !VALID_PLASMA_BLADE_VARIANTS.contains(&blade) {
        return Err(AppError::BadRequest(format!(
            "Unknown plasma_blade_variant_id '{blade}'"
        )));
    }

    Ok((shader.to_string(), visor.to_string(), blade.to_string()))
}

/// Validates modular Ninjutsu trigger protocols and starter combo architect sequence.
pub fn validate_protocols(
    req: &UpdateRaidenProtocolsRequest,
) -> AppResult<(Vec<String>, Vec<CombatVerb>)> {
    if req.equipped_trigger_protocols.len() > MAX_EQUIPPED_PROTOCOLS {
        return Err(AppError::BadRequest(format!(
            "At most {MAX_EQUIPPED_PROTOCOLS} trigger protocols may be equipped"
        )));
    }

    let mut seen = HashSet::with_capacity(req.equipped_trigger_protocols.len());
    let mut normalized_protocols = Vec::with_capacity(req.equipped_trigger_protocols.len());
    for raw_proto in &req.equipped_trigger_protocols {
        let proto = raw_proto.trim();
        if proto.is_empty() || !VALID_TRIGGER_PROTOCOLS.contains(&proto) {
            return Err(AppError::BadRequest(format!(
                "Unknown trigger protocol '{proto}'"
            )));
        }
        if !seen.insert(proto) {
            return Err(AppError::BadRequest(format!(
                "Duplicate trigger protocol '{proto}'"
            )));
        }
        normalized_protocols.push(proto.to_string());
    }

    if req.starter_combo_sequence.is_empty()
        || req.starter_combo_sequence.len() > MAX_STARTER_COMBO_LEN
    {
        return Err(AppError::BadRequest(format!(
            "starter_combo_sequence must contain between 1 and {MAX_STARTER_COMBO_LEN} combat verbs"
        )));
    }

    Ok((normalized_protocols, req.starter_combo_sequence.clone()))
}

/// Validates whether Raiden can unlock `node_id` given unlocked nodes and available Credits/XP.
pub fn validate_skill_node_unlock(
    node_id: &str,
    raiden: &CustomHeroProfile,
    account: &PlayerAccount,
) -> AppResult<&'static SkillNodeDef> {
    let trimmed = node_id.trim();
    let node = find_skill_node(trimmed)
        .ok_or_else(|| AppError::NotFound(format!("Skill node '{trimmed}' not found")))?;

    if raiden
        .unlocked_skill_nodes
        .iter()
        .any(|id| id == node.node_id)
    {
        return Err(AppError::Conflict(format!(
            "Skill node '{}' is already unlocked",
            node.node_id
        )));
    }

    if let Some(prereq) = node.prerequisite_id {
        if !raiden.unlocked_skill_nodes.iter().any(|id| id == prereq) {
            return Err(AppError::BadRequest(format!(
                "Prerequisite skill node '{prereq}' must be unlocked first"
            )));
        }
    }

    if account.credits < node.credit_cost {
        return Err(AppError::BadRequest(format!(
            "Insufficient credits: requires {}, available {}",
            node.credit_cost, account.credits
        )));
    }

    if raiden.xp < node.xp_cost {
        return Err(AppError::BadRequest(format!(
            "Insufficient hero XP: requires {}, available {}",
            node.xp_cost, raiden.xp
        )));
    }

    Ok(node)
}

/// Computes `(credits, cyber_parts)` required to raise a companion by `levels` from `current_level`.
pub fn level_up_cost(current_level: u32, levels: u32) -> AppResult<(i64, i64)> {
    if levels == 0 || levels > MAX_LEVEL_UP_BATCH {
        return Err(AppError::BadRequest(format!(
            "levels must be between 1 and {MAX_LEVEL_UP_BATCH}"
        )));
    }
    let target_level = current_level
        .checked_add(levels)
        .ok_or_else(|| AppError::BadRequest("Invalid level increment".to_string()))?;
    if target_level > MAX_OPERATIVE_LEVEL {
        return Err(AppError::BadRequest(format!(
            "Cannot exceed max operative level {MAX_OPERATIVE_LEVEL} (current: {current_level}, requested: +{levels})"
        )));
    }

    let mut credits: i64 = 0;
    let mut cyber_parts: i64 = 0;
    for lvl in current_level..target_level {
        let lvl_i64 = i64::from(lvl);
        credits += 500 * lvl_i64;
        cyber_parts += 10 * lvl_i64;
    }
    Ok((credits, cyber_parts))
}

/// Computes `(credits, trigger_chips, cyber_cores)` required to promote a companion by 1 star rank.
pub fn rank_promotion_cost(current_rank: u8) -> AppResult<(i64, i64, i64)> {
    if current_rank >= MAX_OPERATIVE_RANK_STARS {
        return Err(AppError::BadRequest(format!(
            "Operative is already at maximum rank ({MAX_OPERATIVE_RANK_STARS} stars)"
        )));
    }
    let r = i64::from(current_rank);
    Ok((2_000 * r, r, 5 * r))
}

/// Computes `(credits, trigger_chips)` required to raise a companion skill by 1 level.
pub fn skill_upgrade_cost(current_skill_level: u32) -> AppResult<(i64, i64)> {
    if current_skill_level >= MAX_SKILL_LEVEL {
        return Err(AppError::BadRequest(format!(
            "Skill is already at maximum level ({MAX_SKILL_LEVEL})"
        )));
    }
    Ok((1_000 * i64::from(current_skill_level), 1))
}

#[derive(Debug, Clone, Copy, Default)]
struct CurrencyCosts {
    credits: i64,
    cyber_parts: i64,
    trigger_chips: i64,
    cyber_cores: i64,
}

/// Returns KAGE-01 Raiden, the skill tree catalog, and all companions with server-compiled stats.
#[utoipa::path(
    get,
    path = "/v1/heroes",
    tag = "Heroes",
    summary = "Fetch Raiden profile, skill tree catalog, and recruited companions with compiled stats",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Full hero roster with compiled stats", body = HeroesRosterResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or custom hero profile not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn get_heroes(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<HeroesRosterResponse>> {
    let (_account, raiden, mut companions, gear) = load_hero_context(&state, &auth.user_id).await?;
    companions.sort_by(|a, b| a.operative_id.cmp(&b.operative_id));

    let raiden_compiled = compile_raiden(&raiden, &gear, FormationPosition::default());
    let skill_tree_catalog = RAIDEN_SKILL_TREE
        .iter()
        .map(SkillNodeCatalogEntry::from)
        .collect();
    let skill_module_catalog = list_skill_modules()
        .iter()
        .map(SkillModuleCatalogEntry::from)
        .collect();
    let compiled_companions = companions
        .into_iter()
        .map(|operative| {
            let compiled = compile_operative("B", &operative, &gear, FormationPosition::default());
            CompanionWithCompiled {
                operative,
                compiled,
            }
        })
        .collect();

    Ok(Json(HeroesRosterResponse {
        raiden,
        raiden_compiled,
        skill_tree_catalog,
        skill_module_catalog,
        companions: compiled_companions,
    }))
}

/// Updates KAGE-01 Raiden's armor shader, visor HUD style, and plasma blade variant.
#[utoipa::path(
    put,
    path = "/v1/heroes/raiden/cosmetics",
    tag = "Heroes",
    summary = "Update KAGE-01 Raiden armor shader, visor HUD, and plasma blade cosmetics",
    security(("bearer_auth" = [])),
    request_body = UpdateRaidenCosmeticsRequest,
    responses(
        (status = 200, description = "Raiden cosmetics updated", body = UpdateRaidenCosmeticsResponse),
        (status = 400, description = "Unknown cosmetic identifier", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or custom hero profile not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn update_raiden_cosmetics(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<UpdateRaidenCosmeticsRequest>,
) -> AppResult<Json<UpdateRaidenCosmeticsResponse>> {
    let (shader, visor, blade) = validate_cosmetics(&req)?;
    ensure_active_account(&state, &auth.user_id).await?;

    let now_str = rfc3339_timestamp(Utc::now());
    let updated = state
        .custom_hero_profiles()
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$set": {
                    "cosmetic_shader_id": shader,
                    "visor_style_id": visor,
                    "plasma_blade_variant_id": blade,
                    "updated_at": now_str,
                }
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;

    Ok(Json(UpdateRaidenCosmeticsResponse { raiden: updated }))
}

/// Validates prerequisites and atomically deducts Credits/XP to unlock a node in Raiden's Skill Tree.
#[utoipa::path(
    post,
    path = "/v1/heroes/raiden/skill-tree/unlock",
    tag = "Heroes",
    summary = "Unlock a Raiden skill tree node atomically after verifying prerequisites and Credits/XP",
    security(("bearer_auth" = [])),
    request_body = UnlockSkillNodeRequest,
    responses(
        (status = 200, description = "Skill node unlocked and stats recompiled", body = UnlockSkillNodeResponse),
        (status = 400, description = "Missing prerequisite or insufficient Credits/XP", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Account, hero profile, or skill node not found", body = ErrorEnvelope),
        (status = 409, description = "Skill node already unlocked", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn unlock_raiden_skill_node(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<UnlockSkillNodeRequest>,
) -> AppResult<Json<UnlockSkillNodeResponse>> {
    let (account, raiden, _companions, gear) = load_hero_context(&state, &auth.user_id).await?;
    let node = validate_skill_node_unlock(&req.node_id, &raiden, &account)?;

    let xp_cost_i64 = i64::try_from(node.xp_cost)
        .map_err(|_| AppError::Internal("Skill node XP cost overflow".to_string()))?;
    let now_str = rfc3339_timestamp(Utc::now());

    // 1. Atomically deduct Credits when required.
    let remaining_credits = if node.credit_cost > 0 {
        let updated_account = state
            .player_accounts()
            .find_one_and_update(
                doc! {
                    "user_id": &auth.user_id,
                    "status": "active",
                    "credits": { "$gte": node.credit_cost },
                },
                doc! {
                    "$inc": { "credits": -node.credit_cost },
                    "$set": { "updated_at": &now_str },
                },
            )
            .return_document(ReturnDocument::After)
            .await?
            .ok_or_else(|| {
                AppError::BadRequest(format!(
                    "Insufficient credits: requires {}",
                    node.credit_cost
                ))
            })?;
        updated_account.credits
    } else {
        account.credits
    };

    // 2. Atomically verify prerequisite, not-yet-unlocked, and XP, then deduct XP and add node.
    let unlocked_filter = match node.prerequisite_id {
        Some(prereq) => doc! { "$all": [prereq], "$nin": [node.node_id] },
        None => doc! { "$nin": [node.node_id] },
    };

    let hero_update_result = state
        .custom_hero_profiles()
        .find_one_and_update(
            doc! {
                "user_id": &auth.user_id,
                "xp": { "$gte": xp_cost_i64 },
                "unlocked_skill_nodes": unlocked_filter,
            },
            doc! {
                "$inc": { "xp": -xp_cost_i64 },
                "$addToSet": { "unlocked_skill_nodes": node.node_id },
                "$set": { "updated_at": &now_str },
            },
        )
        .return_document(ReturnDocument::After)
        .await;

    let updated_raiden = match hero_update_result {
        Ok(Some(hero)) => hero,
        Ok(None) => {
            if node.credit_cost > 0 {
                refund_currencies(
                    &state,
                    &auth.user_id,
                    CurrencyCosts {
                        credits: node.credit_cost,
                        ..CurrencyCosts::default()
                    },
                )
                .await;
            }
            // Disambiguate race conflict vs insufficient XP/prerequisite.
            if let Ok(Some(latest)) = state
                .custom_hero_profiles()
                .find_one(doc! { "user_id": &auth.user_id })
                .await
            {
                if latest
                    .unlocked_skill_nodes
                    .iter()
                    .any(|id| id == node.node_id)
                {
                    return Err(AppError::Conflict(format!(
                        "Skill node '{}' is already unlocked",
                        node.node_id
                    )));
                }
            }
            return Err(AppError::BadRequest(
                "Skill node unlock failed prerequisite or XP check".to_string(),
            ));
        }
        Err(err) => {
            if node.credit_cost > 0 {
                refund_currencies(
                    &state,
                    &auth.user_id,
                    CurrencyCosts {
                        credits: node.credit_cost,
                        ..CurrencyCosts::default()
                    },
                )
                .await;
            }
            return Err(err.into());
        }
    };

    let compiled = compile_raiden(&updated_raiden, &gear, FormationPosition::default());
    let remaining_hero_xp = updated_raiden.xp;

    Ok(Json(UnlockSkillNodeResponse {
        unlocked_node_id: node.node_id.to_string(),
        raiden: updated_raiden,
        compiled,
        remaining_credits,
        remaining_hero_xp,
    }))
}

/// Validates a 5-slot custom skill loadout and optional display name for the Starter Hero.
pub fn validate_raiden_loadout(
    req: &UpdateRaidenLoadoutRequest,
) -> AppResult<(CustomSkillLoadout, Option<String>)> {
    let check_slot = |raw_id: &str, expected_slot: CustomSkillSlot, field: &str| -> AppResult<String> {
        let id = raw_id.trim();
        let def = find_skill_module(id).ok_or_else(|| {
            AppError::BadRequest(format!("Unknown skill module '{id}' for {field}"))
        })?;
        if def.slot != expected_slot {
            return Err(AppError::BadRequest(format!(
                "Skill module '{id}' cannot be equipped in {field} (expected slot {:?}, got {:?})",
                expected_slot, def.slot
            )));
        }
        Ok(def.module_id.to_string())
    };

    let loadout = CustomSkillLoadout {
        normal_starter_id: check_slot(
            &req.custom_skill_loadout.normal_starter_id,
            CustomSkillSlot::NormalStarter,
            "normal_starter_id",
        )?,
        skill_01_id: check_slot(
            &req.custom_skill_loadout.skill_01_id,
            CustomSkillSlot::Skill01Capture,
            "skill_01_id",
        )?,
        skill_02_id: check_slot(
            &req.custom_skill_loadout.skill_02_id,
            CustomSkillSlot::Skill02Capture,
            "skill_02_id",
        )?,
        skill_03_support_id: check_slot(
            &req.custom_skill_loadout.skill_03_support_id,
            CustomSkillSlot::Skill03Support,
            "skill_03_support_id",
        )?,
        ultimate_id: check_slot(
            &req.custom_skill_loadout.ultimate_id,
            CustomSkillSlot::UltimateFinisher,
            "ultimate_id",
        )?,
    };

    let display_name = match &req.display_name {
        Some(raw) => {
            let trimmed = raw.trim();
            let len = trimmed.chars().count();
            if !(2..=32).contains(&len) {
                return Err(AppError::BadRequest(
                    "display_name must be between 2 and 32 characters".to_string(),
                ));
            }
            Some(trimmed.to_string())
        }
        None => None,
    };

    Ok((loadout, display_name))
}

/// Updates the customizable Starter Hero's 5-slot skill build and optional callsign.
#[utoipa::path(
    put,
    path = "/v1/heroes/raiden/loadout",
    tag = "Heroes",
    summary = "Save KAGE-01 Raiden's 5-slot custom skill loadout and optional display name",
    security(("bearer_auth" = [])),
    request_body = UpdateRaidenLoadoutRequest,
    responses(
        (status = 200, description = "Custom skill loadout updated", body = UpdateRaidenLoadoutResponse),
        (status = 400, description = "Invalid skill module, slot mismatch, or display name", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or custom hero profile not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn update_raiden_loadout(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<UpdateRaidenLoadoutRequest>,
) -> AppResult<Json<UpdateRaidenLoadoutResponse>> {
    let (loadout, display_name) = validate_raiden_loadout(&req)?;
    ensure_active_account(&state, &auth.user_id).await?;

    let gear = find_all_by_user(&state.cyber_gear_instances(), &auth.user_id).await?;
    let loadout_bson = mongodb::bson::to_bson(&loadout)?;
    let now_str = rfc3339_timestamp(Utc::now());

    let mut set_doc = doc! {
        "custom_skill_loadout": loadout_bson,
        "updated_at": now_str,
    };
    if let Some(name) = display_name {
        set_doc.insert("display_name", name);
    }

    let updated = state
        .custom_hero_profiles()
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! { "$set": set_doc },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;

    let compiled = compile_raiden(&updated, &gear, FormationPosition::default());
    Ok(Json(UpdateRaidenLoadoutResponse {
        raiden: updated,
        compiled,
    }))
}

/// Updates Raiden's modular Ninjutsu trigger protocols and opening starter combo sequence.
#[utoipa::path(
    put,
    path = "/v1/heroes/raiden/protocols",
    tag = "Heroes",
    summary = "Equip modular Ninjutsu trigger protocols and starter combo sequence for Raiden",
    security(("bearer_auth" = [])),
    request_body = UpdateRaidenProtocolsRequest,
    responses(
        (status = 200, description = "Raiden protocols and combo sequence updated", body = UpdateRaidenProtocolsResponse),
        (status = 400, description = "Invalid protocol selection or starter combo sequence", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or custom hero profile not found", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn update_raiden_protocols(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<UpdateRaidenProtocolsRequest>,
) -> AppResult<Json<UpdateRaidenProtocolsResponse>> {
    let (protocols, combo_sequence) = validate_protocols(&req)?;
    ensure_active_account(&state, &auth.user_id).await?;

    let gear = find_all_by_user(&state.cyber_gear_instances(), &auth.user_id).await?;
    let combo_bson = mongodb::bson::to_bson(&combo_sequence)?;
    let now_str = rfc3339_timestamp(Utc::now());

    let updated = state
        .custom_hero_profiles()
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$set": {
                    "equipped_trigger_protocols": protocols,
                    "starter_combo_sequence": combo_bson,
                    "updated_at": now_str,
                }
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;

    let compiled = compile_raiden(&updated, &gear, FormationPosition::default());
    Ok(Json(UpdateRaidenProtocolsResponse {
        raiden: updated,
        compiled,
    }))
}

/// Upgrades a companion operative's level, star rank, or skill level atomically.
#[utoipa::path(
    post,
    path = "/v1/heroes/{operative_id}/upgrade",
    tag = "Heroes",
    summary = "Level up, promote star rank, or upgrade a skill on a recruited companion",
    security(("bearer_auth" = [])),
    params(
        ("operative_id" = String, Path, description = "Recruited companion operative identifier (e.g. reiko, jinx, xenon)")
    ),
    request_body = UpgradeOperativeRequest,
    responses(
        (status = 200, description = "Companion upgraded with recompiled stats and updated balances", body = UpgradeOperativeResponse),
        (status = 400, description = "Invalid upgrade action, max cap reached, or insufficient resources", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account or companion operative not found", body = ErrorEnvelope),
        (status = 409, description = "Concurrent upgrade conflict detected", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn upgrade_operative(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(operative_id): Path<String>,
    AppJson(req): AppJson<UpgradeOperativeRequest>,
) -> AppResult<Json<UpgradeOperativeResponse>> {
    let op_id = operative_id.trim();
    if op_id.is_empty() {
        return Err(AppError::BadRequest(
            "operative_id cannot be empty".to_string(),
        ));
    }
    if op_id == "raiden" {
        return Err(AppError::BadRequest(
            "Use /v1/heroes/raiden/skill-tree/unlock to upgrade KAGE-01 Raiden".to_string(),
        ));
    }

    ensure_active_account(&state, &auth.user_id).await?;

    let operative = state
        .operative_instances()
        .find_one(doc! {
            "user_id": &auth.user_id,
            "operative_id": op_id,
        })
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Operative '{op_id}' not found")))?;

    let now_str = rfc3339_timestamp(Utc::now());
    let (costs, op_filter, op_update) = match req.action {
        CompanionUpgradeAction::LevelUp => {
            let levels = req.levels.unwrap_or(1);
            let (credits, cyber_parts) = level_up_cost(operative.level, levels)?;
            (
                CurrencyCosts {
                    credits,
                    cyber_parts,
                    ..CurrencyCosts::default()
                },
                doc! {
                    "user_id": &auth.user_id,
                    "operative_id": op_id,
                    "level": i64::from(operative.level),
                },
                doc! {
                    "$inc": { "level": i64::from(levels) },
                    "$set": { "updated_at": &now_str },
                },
            )
        }
        CompanionUpgradeAction::PromoteRank => {
            let (credits, trigger_chips, cyber_cores) = rank_promotion_cost(operative.rank_stars)?;
            (
                CurrencyCosts {
                    credits,
                    trigger_chips,
                    cyber_cores,
                    ..CurrencyCosts::default()
                },
                doc! {
                    "user_id": &auth.user_id,
                    "operative_id": op_id,
                    "rank_stars": i64::from(operative.rank_stars),
                },
                doc! {
                    "$inc": { "rank_stars": 1_i64 },
                    "$set": { "updated_at": &now_str },
                },
            )
        }
        CompanionUpgradeAction::UpgradeSkill => {
            let skill_id = req
                .skill_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::BadRequest("skill_id is required for upgrade_skill".to_string())
                })?;
            let current_skill_level = *operative.skill_levels.get(skill_id).ok_or_else(|| {
                AppError::BadRequest(format!(
                    "Unknown skill_id '{skill_id}' for operative '{op_id}'"
                ))
            })?;
            let (credits, trigger_chips) = skill_upgrade_cost(current_skill_level)?;
            let field_path = format!("skill_levels.{skill_id}");
            (
                CurrencyCosts {
                    credits,
                    trigger_chips,
                    ..CurrencyCosts::default()
                },
                doc! {
                    "user_id": &auth.user_id,
                    "operative_id": op_id,
                    &field_path: i64::from(current_skill_level),
                },
                doc! {
                    "$inc": { &field_path: 1_i64 },
                    "$set": { "updated_at": &now_str },
                },
            )
        }
    };

    let updated_account = deduct_currencies_atomic(&state, &auth.user_id, costs, &now_str).await?;

    let updated_op = match state
        .operative_instances()
        .find_one_and_update(op_filter, op_update)
        .return_document(ReturnDocument::After)
        .await
    {
        Ok(Some(op)) => op,
        Ok(None) => {
            refund_currencies(&state, &auth.user_id, costs).await;
            return Err(AppError::Conflict(
                "Operative changed concurrently; please retry upgrade".to_string(),
            ));
        }
        Err(err) => {
            refund_currencies(&state, &auth.user_id, costs).await;
            return Err(err.into());
        }
    };

    let gear = find_all_by_user(&state.cyber_gear_instances(), &auth.user_id).await?;
    let compiled = compile_operative("B", &updated_op, &gear, FormationPosition::default());

    Ok(Json(UpgradeOperativeResponse {
        operative: updated_op,
        compiled,
        credits_spent: costs.credits,
        cyber_parts_spent: costs.cyber_parts,
        trigger_chips_spent: costs.trigger_chips,
        cyber_cores_spent: costs.cyber_cores,
        remaining_credits: updated_account.credits,
        remaining_cyber_parts: updated_account.cyber_parts,
        remaining_trigger_chips: updated_account.trigger_chips,
        remaining_cyber_cores: updated_account.cyber_cores,
    }))
}

async fn deduct_currencies_atomic(
    state: &AppState,
    user_id: &str,
    costs: CurrencyCosts,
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
    if costs.trigger_chips > 0 {
        filter.insert("trigger_chips", doc! { "$gte": costs.trigger_chips });
        inc_doc.insert("trigger_chips", -costs.trigger_chips);
    }
    if costs.cyber_cores > 0 {
        filter.insert("cyber_cores", doc! { "$gte": costs.cyber_cores });
        inc_doc.insert("cyber_cores", -costs.cyber_cores);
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
        .ok_or_else(|| AppError::BadRequest("Insufficient resources for upgrade".to_string()))
}

async fn refund_currencies(state: &AppState, user_id: &str, costs: CurrencyCosts) {
    let mut inc_doc = Document::new();
    if costs.credits > 0 {
        inc_doc.insert("credits", costs.credits);
    }
    if costs.cyber_parts > 0 {
        inc_doc.insert("cyber_parts", costs.cyber_parts);
    }
    if costs.trigger_chips > 0 {
        inc_doc.insert("trigger_chips", costs.trigger_chips);
    }
    if costs.cyber_cores > 0 {
        inc_doc.insert("cyber_cores", costs.cyber_cores);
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
        tracing::error!(user_id = %user_id, error = %err, "Failed to refund currencies after hero upgrade failure");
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

async fn load_hero_context(
    state: &AppState,
    user_id: &str,
) -> AppResult<(
    PlayerAccount,
    CustomHeroProfile,
    Vec<OperativeInstance>,
    Vec<CyberGearInstance>,
)> {
    let accounts_col = state.player_accounts();
    let heroes_col = state.custom_hero_profiles();
    let ops_col = state.operative_instances();
    let gear_col = state.cyber_gear_instances();

    let (account_opt, raiden_opt, companions, gear) = tokio::try_join!(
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
    )?;

    let account =
        account_opt.ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    match account.status {
        AccountStatus::Active => {}
        AccountStatus::Suspended | AccountStatus::Banned | AccountStatus::PendingDeletion => {
            return Err(AppError::Forbidden("Account is not active".to_string()));
        }
    }

    let raiden = raiden_opt
        .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;

    Ok((account, raiden, companions, gear))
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

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::models::{PlayerSettings, StatBlock};

    fn sample_account(credits: i64) -> PlayerAccount {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        PlayerAccount {
            user_id: "usr_test".to_string(),
            auth_links: vec![],
            operative_name: "SHADOW_LEAD".to_string(),
            level: 10,
            xp: 0,
            current_stamina: 120,
            max_stamina: 120,
            last_stamina_timestamp: now,
            credits,
            cyber_cores: 50,
            cyber_parts: 200,
            blueprints: 3,
            trigger_chips: 10,
            settings_json: PlayerSettings::default(),
            b_completed_ftue: true,
            role: crate::models::UserRole::Player,
            status: AccountStatus::Active,
            refresh_token_version: 1,
            created_at: now,
            updated_at: now,
            last_login_at: Some(now),
        }
    }

    fn sample_raiden(xp: u64, unlocked: Vec<&str>) -> CustomHeroProfile {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        CustomHeroProfile {
            user_id: "usr_test".to_string(),
            operative_id: "raiden".to_string(),
            display_name: "KAGE-01 // RAIDEN".to_string(),
            level: 10,
            xp,
            cosmetic_shader_id: "neo_edo_obsidian".to_string(),
            visor_style_id: "visor_cyan_mk1".to_string(),
            plasma_blade_variant_id: "blade_neon_katana".to_string(),
            unlocked_skill_nodes: unlocked.into_iter().map(str::to_string).collect(),
            equipped_trigger_protocols: vec!["proto_ignite_displace".to_string()],
            starter_combo_sequence: vec![CombatVerb::Strike, CombatVerb::Displace],
            custom_skill_loadout: Default::default(),
            gear_ids: Default::default(),
            base_stats: StatBlock {
                max_hp: 380,
                atk: 46,
                def: 70,
                spd: 89,
                crit_rate: 0.15,
                crit_damage: 1.5,
                energy_gain: 1.0,
                penetration: 0.1,
                starting_energy: 50,
            },
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn cosmetics_validation_accepts_known_ids_and_rejects_unknown() {
        let valid = UpdateRaidenCosmeticsRequest {
            cosmetic_shader_id: " void_violet_chrome ".to_string(),
            visor_style_id: "visor_oni_holo".to_string(),
            plasma_blade_variant_id: "blade_void_edge".to_string(),
        };
        let (s, v, b) = validate_cosmetics(&valid).unwrap();
        assert_eq!(s, "void_violet_chrome");
        assert_eq!(v, "visor_oni_holo");
        assert_eq!(b, "blade_void_edge");

        let bad_shader = UpdateRaidenCosmeticsRequest {
            cosmetic_shader_id: "rainbow_disco".to_string(),
            ..valid.clone()
        };
        assert!(matches!(
            validate_cosmetics(&bad_shader),
            Err(AppError::BadRequest(_))
        ));

        let bad_visor = UpdateRaidenCosmeticsRequest {
            visor_style_id: "visor_missing".to_string(),
            ..valid.clone()
        };
        assert!(matches!(
            validate_cosmetics(&bad_visor),
            Err(AppError::BadRequest(_))
        ));

        let bad_blade = UpdateRaidenCosmeticsRequest {
            plasma_blade_variant_id: "blade_wood".to_string(),
            ..valid
        };
        assert!(matches!(
            validate_cosmetics(&bad_blade),
            Err(AppError::BadRequest(_))
        ));
    }

    #[test]
    fn protocols_and_combo_validation_enforces_catalog_limits_and_uniqueness() {
        let ok = UpdateRaidenProtocolsRequest {
            equipped_trigger_protocols: vec![
                "proto_ignite_displace".to_string(),
                " proto_stealth_opening ".to_string(),
            ],
            starter_combo_sequence: vec![CombatVerb::Strike, CombatVerb::Displace],
        };
        let (protos, combo) = validate_protocols(&ok).unwrap();
        assert_eq!(protos.len(), 2);
        assert_eq!(protos[1], "proto_stealth_opening");
        assert_eq!(combo, vec![CombatVerb::Strike, CombatVerb::Displace]);

        let too_many = UpdateRaidenProtocolsRequest {
            equipped_trigger_protocols: vec![
                "proto_ignite_displace".to_string(),
                "proto_stealth_opening".to_string(),
                "proto_emp_breaker".to_string(),
            ],
            starter_combo_sequence: vec![CombatVerb::Strike],
        };
        assert!(matches!(
            validate_protocols(&too_many),
            Err(AppError::BadRequest(_))
        ));

        let duplicate = UpdateRaidenProtocolsRequest {
            equipped_trigger_protocols: vec![
                "proto_emp_breaker".to_string(),
                "proto_emp_breaker".to_string(),
            ],
            starter_combo_sequence: vec![CombatVerb::Strike],
        };
        assert!(matches!(
            validate_protocols(&duplicate),
            Err(AppError::BadRequest(_))
        ));

        let unknown = UpdateRaidenProtocolsRequest {
            equipped_trigger_protocols: vec!["proto_invalid".to_string()],
            starter_combo_sequence: vec![CombatVerb::Strike],
        };
        assert!(matches!(
            validate_protocols(&unknown),
            Err(AppError::BadRequest(_))
        ));

        let empty_combo = UpdateRaidenProtocolsRequest {
            equipped_trigger_protocols: vec![],
            starter_combo_sequence: vec![],
        };
        assert!(matches!(
            validate_protocols(&empty_combo),
            Err(AppError::BadRequest(_))
        ));

        let long_combo = UpdateRaidenProtocolsRequest {
            equipped_trigger_protocols: vec![],
            starter_combo_sequence: vec![
                CombatVerb::Strike,
                CombatVerb::Displace,
                CombatVerb::Chain,
                CombatVerb::Execute,
            ],
        };
        assert!(matches!(
            validate_protocols(&long_combo),
            Err(AppError::BadRequest(_))
        ));
    }

    #[test]
    fn skill_tree_prerequisite_and_cost_validation_enforces_graph_and_resources() {
        let raiden_starter = sample_raiden(2_000, vec!["node_kage_protocol_01"]);
        let rich = sample_account(20_000);
        let broke = sample_account(1_000);

        // Unknown node -> 404
        assert!(matches!(
            validate_skill_node_unlock("node_nope", &raiden_starter, &rich),
            Err(AppError::NotFound(_))
        ));

        // Already unlocked -> 409
        assert!(matches!(
            validate_skill_node_unlock("node_kage_protocol_01", &raiden_starter, &rich),
            Err(AppError::Conflict(_))
        ));

        // Missing prerequisite -> 400
        assert!(matches!(
            validate_skill_node_unlock("node_displace_mastery_03", &raiden_starter, &rich),
            Err(AppError::BadRequest(_))
        ));

        // Insufficient credits -> 400
        assert!(matches!(
            validate_skill_node_unlock("node_shadow_step_02", &raiden_starter, &broke),
            Err(AppError::BadRequest(_))
        ));

        // Insufficient hero XP -> 400
        let low_xp = sample_raiden(500, vec!["node_kage_protocol_01"]);
        assert!(matches!(
            validate_skill_node_unlock("node_shadow_step_02", &low_xp, &rich),
            Err(AppError::BadRequest(_))
        ));

        // Valid unlock -> Ok
        let node = validate_skill_node_unlock("node_shadow_step_02", &raiden_starter, &rich)
            .expect("valid unlock");
        assert_eq!(node.credit_cost, 5_000);
        assert_eq!(node.xp_cost, 1_000);
    }

    #[test]
    fn companion_upgrade_cost_calculators_and_bounds_validation() {
        // Level 1 -> 3 costs (500 + 1000) credits and (10 + 20) cyber parts
        assert_eq!(level_up_cost(1, 2).unwrap(), (1_500, 30));
        assert!(matches!(level_up_cost(1, 0), Err(AppError::BadRequest(_))));
        assert!(matches!(
            level_up_cost(1, 11),
            Err(AppError::BadRequest(_))
        ));
        assert!(matches!(
            level_up_cost(58, 3),
            Err(AppError::BadRequest(_))
        ));

        // Rank 3 -> 4 costs (6000 credits, 3 trigger_chips, 15 cyber_cores)
        assert_eq!(rank_promotion_cost(3).unwrap(), (6_000, 3, 15));
        assert!(matches!(
            rank_promotion_cost(5),
            Err(AppError::BadRequest(_))
        ));

        // Skill 1 -> 2 costs (1000 credits, 1 trigger_chip)
        assert_eq!(skill_upgrade_cost(1).unwrap(), (1_000, 1));
        assert_eq!(skill_upgrade_cost(4).unwrap(), (4_000, 1));
        assert!(matches!(
            skill_upgrade_cost(10),
            Err(AppError::BadRequest(_))
        ));
    }

    #[test]
    fn raiden_loadout_validation_enforces_slots_and_display_name() {
        let valid = UpdateRaidenLoadoutRequest {
            custom_skill_loadout: CustomSkillLoadout {
                normal_starter_id: " kage_normal_shadow_sweep ".to_string(),
                skill_01_id: "kage_s01_rail_kick".to_string(),
                skill_02_id: "kage_s02_phantom_crush".to_string(),
                skill_03_support_id: "kage_s03_nano_restore".to_string(),
                ultimate_id: "kage_ult_eclipse_sever".to_string(),
            },
            display_name: Some("  VIPER-09  ".to_string()),
        };
        let (loadout, name) = validate_raiden_loadout(&valid).expect("valid loadout");
        assert_eq!(loadout.normal_starter_id, "kage_normal_shadow_sweep");
        assert_eq!(name.as_deref(), Some("VIPER-09"));

        let wrong_slot = UpdateRaidenLoadoutRequest {
            custom_skill_loadout: CustomSkillLoadout {
                normal_starter_id: "kage_s01_rail_kick".to_string(),
                ..CustomSkillLoadout::default()
            },
            display_name: None,
        };
        assert!(matches!(
            validate_raiden_loadout(&wrong_slot),
            Err(AppError::BadRequest(_))
        ));

        let unknown_module = UpdateRaidenLoadoutRequest {
            custom_skill_loadout: CustomSkillLoadout {
                ultimate_id: "kage_ult_nonexistent".to_string(),
                ..CustomSkillLoadout::default()
            },
            display_name: None,
        };
        assert!(matches!(
            validate_raiden_loadout(&unknown_module),
            Err(AppError::BadRequest(_))
        ));

        let bad_name = UpdateRaidenLoadoutRequest {
            custom_skill_loadout: CustomSkillLoadout::default(),
            display_name: Some("X".to_string()),
        };
        assert!(matches!(
            validate_raiden_loadout(&bad_name),
            Err(AppError::BadRequest(_))
        ));
    }
}
