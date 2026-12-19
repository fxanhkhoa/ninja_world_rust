use std::collections::HashMap;

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use mongodb::bson::doc;
use mongodb::options::ReturnDocument;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::AuthUser;
use crate::models::{
    AccountStatus, CampaignProgress, LootReward, PlayerAccount, StageDefinition,
    StageMasteryCriteria,
};
use crate::services::stamina::{
    deduct_stamina, recalculate_stamina, seconds_until_next_stamina,
};

/// Maximum number of instant sweeps allowed per `POST /v1/campaign/sweep` request.
pub const MAX_SWEEP_COUNT: u32 = 10;
/// Best star rating required to unlock Auto-Sweep on a stage.
pub const SWEEP_REQUIRED_STARS: u8 = 3;

const fn default_sweep_count() -> u32 {
    1
}

/// Drop table parameters attached to a static campaign stage.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
pub struct StageRewardTable {
    pub base_credits: i64,
    pub base_hero_xp: i64,
    pub base_cyber_parts: i64,
    pub base_trigger_chips: i64,
    pub blueprint_drop_chance: f32,
}

/// Full static catalog entry for a campaign stage (reused by Combat Bridge `NW-B12`).
#[derive(Debug, Clone)]
pub struct StageCatalogEntry {
    pub definition: StageDefinition,
    pub reward_table: StageRewardTable,
    pub enemy_wave_summary: Vec<String>,
}

/// Stage metadata merged with player-specific progression for `GET /v1/campaign/stages`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CampaignStageView {
    pub definition: StageDefinition,
    pub reward_preview: StageRewardTable,
    pub enemy_wave_summary: Vec<String>,
    pub unlocked: bool,
    pub best_stars: u8,
    pub best_combo_chain: u32,
    pub clear_count: u32,
    pub auto_sweep_unlocked: bool,
}

/// Sector container grouping ordered campaign stages and star totals.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CampaignSectorView {
    pub sector_id: String,
    pub sector_name: String,
    pub unlocked: bool,
    pub earned_stars: u32,
    pub max_stars: u32,
    pub stages: Vec<CampaignStageView>,
}

/// Response returned by `GET /v1/campaign/stages`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CampaignStagesResponse {
    pub sectors: Vec<CampaignSectorView>,
    pub current_stamina: u32,
    pub max_stamina: u32,
    pub seconds_until_next_stamina: u64,
}

/// Request payload for `POST /v1/campaign/sweep`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CampaignSweepRequest {
    pub stage_id: String,
    #[serde(default = "default_sweep_count")]
    pub count: u32,
}

/// Response returned by `POST /v1/campaign/sweep`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CampaignSweepResponse {
    pub stage_id: String,
    pub sweep_count: u32,
    pub stamina_spent: u32,
    pub remaining_stamina: u32,
    pub seconds_until_next_stamina: u64,
    pub rewards: Vec<LootReward>,
    pub updated_credits: i64,
    pub updated_cyber_parts: i64,
    pub updated_trigger_chips: i64,
    pub updated_blueprints: i64,
    pub updated_hero_xp: u64,
}

/// Aggregated loot output emitted by [`roll_stage_loot`].
#[derive(Debug, Clone)]
pub struct RolledLootSummary {
    pub rewards: Vec<LootReward>,
    pub credits: i64,
    pub hero_xp: i64,
    pub cyber_parts: i64,
    pub trigger_chips: i64,
    pub blueprints: i64,
}

struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        let bits = self.next_u64() >> 40;
        (bits as f32) / ((1_u32 << 24) as f32)
    }
}

/// Returns the ordered static campaign catalog covering Sectors 1–3 and Orbital Spire (10 stages).
pub fn campaign_stage_catalog() -> Vec<StageCatalogEntry> {
    let s1 = ("sector_01", "SECTOR 01: NEO-EDO SHADOW DISTRICT");
    let s2 = ("sector_02", "SECTOR 02: NEON UNDERGRID");
    let s3 = ("sector_03", "SECTOR 03: KUROGANE CORE");
    let s4 = ("orbital_spire", "ORBITAL SPIRE");

    vec![
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s1.0.to_string(),
                sector_name: s1.1.to_string(),
                stage_id: "sector_01_stage_1.1".to_string(),
                stage_code: "1.1".to_string(),
                stage_name: "Rooftop Infiltration".to_string(),
                briefing: "Drop onto the rain-slicked skyline above Neo-Edo and breach Kurogane's outer perimeter.".to_string(),
                recommended_power: 4_000,
                stamina_cost: 6,
                is_boss_stage: false,
                unlock_prerequisite_stage_id: None,
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 4,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 1_200,
                base_hero_xp: 450,
                base_cyber_parts: 20,
                base_trigger_chips: 1,
                blueprint_drop_chance: 0.25,
            },
            enemy_wave_summary: vec![
                "Kurogane Scout x2".to_string(),
                "Riot Drone x1".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s1.0.to_string(),
                sector_name: s1.1.to_string(),
                stage_id: "sector_01_stage_1.2".to_string(),
                stage_code: "1.2".to_string(),
                stage_name: "Neon Alley Ambush".to_string(),
                briefing: "Intercept a syndicate courier convoy threading the lower market conduits.".to_string(),
                recommended_power: 8_000,
                stamina_cost: 8,
                is_boss_stage: false,
                unlock_prerequisite_stage_id: Some("sector_01_stage_1.1".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 6,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 1_800,
                base_hero_xp: 650,
                base_cyber_parts: 30,
                base_trigger_chips: 1,
                blueprint_drop_chance: 0.30,
            },
            enemy_wave_summary: vec![
                "Kurogane Enforcer x2".to_string(),
                "Arc Hacker x1".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s1.0.to_string(),
                sector_name: s1.1.to_string(),
                stage_id: "sector_01_stage_1.3".to_string(),
                stage_code: "1.3".to_string(),
                stage_name: "Blackout Conduit".to_string(),
                briefing: "Sabotage the Kurogane power relay before reinforcements lock down Sector 01.".to_string(),
                recommended_power: 14_500,
                stamina_cost: 12,
                is_boss_stage: false,
                unlock_prerequisite_stage_id: Some("sector_01_stage_1.2".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 8,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 2_600,
                base_hero_xp: 900,
                base_cyber_parts: 45,
                base_trigger_chips: 2,
                blueprint_drop_chance: 0.40,
            },
            enemy_wave_summary: vec![
                "Kurogane Operatives Team E-F-G-H".to_string(),
                "EMP Turret x1".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s1.0.to_string(),
                sector_name: s1.1.to_string(),
                stage_id: "sector_01_stage_1.4".to_string(),
                stage_code: "1.4".to_string(),
                stage_name: "Sub-Grid Relay".to_string(),
                briefing: "Neutralize the automated defense grid guarding the command lift.".to_string(),
                recommended_power: 16_500,
                stamina_cost: 12,
                is_boss_stage: false,
                unlock_prerequisite_stage_id: Some("sector_01_stage_1.3".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 9,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 3_100,
                base_hero_xp: 1_100,
                base_cyber_parts: 55,
                base_trigger_chips: 2,
                blueprint_drop_chance: 0.45,
            },
            enemy_wave_summary: vec![
                "Shield Vanguard x2".to_string(),
                "Ghost Sniper x2".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s1.0.to_string(),
                sector_name: s1.1.to_string(),
                stage_id: "sector_01_stage_1.5".to_string(),
                stage_code: "1.5".to_string(),
                stage_name: "Kurogane Enforcer Command".to_string(),
                briefing: "Defeat the Sector 01 Commander and decrypt the Neon Undergrid elevator key.".to_string(),
                recommended_power: 19_000,
                stamina_cost: 15,
                is_boss_stage: true,
                unlock_prerequisite_stage_id: Some("sector_01_stage_1.4".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 10,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 4_500,
                base_hero_xp: 1_600,
                base_cyber_parts: 80,
                base_trigger_chips: 3,
                blueprint_drop_chance: 1.0,
            },
            enemy_wave_summary: vec![
                "BOSS: Kurogane Commander".to_string(),
                "Aegis Escort x2".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s2.0.to_string(),
                sector_name: s2.1.to_string(),
                stage_id: "sector_02_stage_2.1".to_string(),
                stage_code: "2.1".to_string(),
                stage_name: "Cooling Duct Breach".to_string(),
                briefing: "Infiltrate the subterranean thermal shafts beneath Neo-Edo's reactor ring.".to_string(),
                recommended_power: 22_000,
                stamina_cost: 15,
                is_boss_stage: false,
                unlock_prerequisite_stage_id: Some("sector_01_stage_1.5".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 10,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 5_200,
                base_hero_xp: 1_900,
                base_cyber_parts: 95,
                base_trigger_chips: 3,
                blueprint_drop_chance: 0.55,
            },
            enemy_wave_summary: vec![
                "Undergrid Stalker x2".to_string(),
                "Thermal Mech x2".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s2.0.to_string(),
                sector_name: s2.1.to_string(),
                stage_id: "sector_02_stage_2.2".to_string(),
                stage_code: "2.2".to_string(),
                stage_name: "Undergrid Syndicate Vault".to_string(),
                briefing: "Breach the syndicate vault and seize Project Void logistics manifests.".to_string(),
                recommended_power: 26_000,
                stamina_cost: 18,
                is_boss_stage: true,
                unlock_prerequisite_stage_id: Some("sector_02_stage_2.1".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 12,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 6_800,
                base_hero_xp: 2_400,
                base_cyber_parts: 120,
                base_trigger_chips: 4,
                blueprint_drop_chance: 1.0,
            },
            enemy_wave_summary: vec![
                "BOSS: Vault Warden VEX".to_string(),
                "Netrunner Cell x2".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s3.0.to_string(),
                sector_name: s3.1.to_string(),
                stage_id: "sector_03_stage_3.1".to_string(),
                stage_code: "3.1".to_string(),
                stage_name: "Server Spine Incursion".to_string(),
                briefing: "Fight upward through Kurogane's neural mainframe spine before ice-wall lockdown.".to_string(),
                recommended_power: 31_000,
                stamina_cost: 18,
                is_boss_stage: false,
                unlock_prerequisite_stage_id: Some("sector_02_stage_2.2".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 12,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 7_500,
                base_hero_xp: 2_800,
                base_cyber_parts: 140,
                base_trigger_chips: 4,
                blueprint_drop_chance: 0.65,
            },
            enemy_wave_summary: vec![
                "Cyber Ronin x2".to_string(),
                "Daemon Node x2".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s3.0.to_string(),
                sector_name: s3.1.to_string(),
                stage_id: "sector_03_stage_3.2".to_string(),
                stage_code: "3.2".to_string(),
                stage_name: "Kurogane Core Overlord".to_string(),
                briefing: "Shatter the central AI directive and open the orbital elevator shaft.".to_string(),
                recommended_power: 36_000,
                stamina_cost: 20,
                is_boss_stage: true,
                unlock_prerequisite_stage_id: Some("sector_03_stage_3.1".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 14,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 9_500,
                base_hero_xp: 3_500,
                base_cyber_parts: 175,
                base_trigger_chips: 5,
                blueprint_drop_chance: 1.0,
            },
            enemy_wave_summary: vec![
                "BOSS: Kurogane Overlord".to_string(),
                "Core Sentinel x2".to_string(),
            ],
        },
        StageCatalogEntry {
            definition: StageDefinition {
                sector_id: s4.0.to_string(),
                sector_name: s4.1.to_string(),
                stage_id: "orbital_spire_stage_4.1".to_string(),
                stage_code: "4.1".to_string(),
                stage_name: "Project Void Apex".to_string(),
                briefing: "Confront the architect of Project Void atop the low-orbit spire.".to_string(),
                recommended_power: 42_000,
                stamina_cost: 24,
                is_boss_stage: true,
                unlock_prerequisite_stage_id: Some("sector_03_stage_3.2".to_string()),
                mastery_criteria: StageMasteryCriteria {
                    clear_all_enemies: true,
                    zero_operative_losses: true,
                    min_combo_chain: 16,
                },
            },
            reward_table: StageRewardTable {
                base_credits: 12_500,
                base_hero_xp: 4_800,
                base_cyber_parts: 220,
                base_trigger_chips: 6,
                blueprint_drop_chance: 1.0,
            },
            enemy_wave_summary: vec![
                "FINAL BOSS: Void Architect".to_string(),
                "Orbital Valkyrie x2".to_string(),
            ],
        },
    ]
}

/// Looks up a static stage catalog entry by canonical `stage_id`.
pub fn find_stage_spec(stage_id: &str) -> Option<StageCatalogEntry> {
    campaign_stage_catalog()
        .into_iter()
        .find(|entry| entry.definition.stage_id == stage_id)
}

/// Returns the next stage unlocked after clearing `stage_id`, if any.
pub fn next_stage_id(stage_id: &str) -> Option<String> {
    campaign_stage_catalog()
        .into_iter()
        .find(|entry| entry.definition.unlock_prerequisite_stage_id.as_deref() == Some(stage_id))
        .map(|entry| entry.definition.stage_id)
}

/// Merges the static 4-sector campaign catalog with player-specific [`CampaignProgress`] documents.
pub fn merge_campaign_sectors(progress_records: &[CampaignProgress]) -> Vec<CampaignSectorView> {
    let progress_by_stage: HashMap<&str, &CampaignProgress> = progress_records
        .iter()
        .map(|p| (p.stage_id.as_str(), p))
        .collect();

    let mut sectors: Vec<CampaignSectorView> = Vec::new();

    for entry in campaign_stage_catalog() {
        let stage_id = entry.definition.stage_id.as_str();
        let prog = progress_by_stage.get(stage_id).copied();

        let prereq_cleared = match entry.definition.unlock_prerequisite_stage_id.as_deref() {
            None => true,
            Some(prereq_id) => progress_by_stage
                .get(prereq_id)
                .is_some_and(|p| p.best_stars >= 1 || p.clear_count >= 1),
        };
        let unlocked = prereq_cleared || prog.is_some_and(|p| p.unlocked);
        let best_stars = prog.map_or(0, |p| p.best_stars);
        let best_combo_chain = prog.map_or(0, |p| p.best_combo_chain);
        let clear_count = prog.map_or(0, |p| p.clear_count);
        let auto_sweep_unlocked = best_stars >= SWEEP_REQUIRED_STARS;

        let stage_view = CampaignStageView {
            definition: entry.definition.clone(),
            reward_preview: entry.reward_table,
            enemy_wave_summary: entry.enemy_wave_summary,
            unlocked,
            best_stars,
            best_combo_chain,
            clear_count,
            auto_sweep_unlocked,
        };

        if let Some(sector) = sectors
            .iter_mut()
            .find(|s| s.sector_id == entry.definition.sector_id)
        {
            sector.unlocked |= unlocked;
            sector.earned_stars += u32::from(best_stars);
            sector.max_stars += 3;
            sector.stages.push(stage_view);
        } else {
            sectors.push(CampaignSectorView {
                sector_id: entry.definition.sector_id,
                sector_name: entry.definition.sector_name,
                unlocked,
                earned_stars: u32::from(best_stars),
                max_stars: 3,
                stages: vec![stage_view],
            });
        }
    }

    sectors
}

/// Validates that a stage has reached 3-star mastery before allowing instant Auto-Sweep (`403 FORBIDDEN` otherwise).
pub fn validate_sweep_eligibility(
    progress: Option<&CampaignProgress>,
    stage_id: &str,
) -> AppResult<()> {
    match progress {
        Some(p) if p.best_stars >= SWEEP_REQUIRED_STARS => Ok(()),
        Some(p) => Err(AppError::Forbidden(format!(
            "Stage '{stage_id}' requires {SWEEP_REQUIRED_STARS} stars for Auto-Sweep (best: {})",
            p.best_stars
        ))),
        None => Err(AppError::Forbidden(format!(
            "Stage '{stage_id}' requires {SWEEP_REQUIRED_STARS} stars for Auto-Sweep (not cleared)"
        ))),
    }
}

/// Deterministically rolls aggregated Credits, Hero XP, Cyber-Parts, Trigger Chips, and Blueprints.
pub fn roll_stage_loot(stage: &StageCatalogEntry, runs: u32, seed: u64) -> RolledLootSummary {
    let mut rng = SplitMix64::new(seed);
    let table = stage.reward_table;
    let mut credits: i64 = 0;
    let mut hero_xp: i64 = 0;
    let mut cyber_parts: i64 = 0;
    let mut trigger_chips: i64 = 0;
    let mut blueprints: i64 = 0;

    for _ in 0..runs {
        let bonus_pct = (rng.next_f32() * 0.20) as f64;
        credits += ((table.base_credits as f64) * (1.0 + bonus_pct)).round() as i64;
        hero_xp += table.base_hero_xp;
        cyber_parts += table.base_cyber_parts;
        trigger_chips += table.base_trigger_chips;
        if rng.next_f32() < table.blueprint_drop_chance {
            blueprints += 1;
        }
    }

    let mut rewards = vec![
        LootReward {
            reward_type: "credits".to_string(),
            item_id: None,
            display_name: "Credits".to_string(),
            quantity: credits,
        },
        LootReward {
            reward_type: "hero_xp".to_string(),
            item_id: None,
            display_name: "Operative EXP".to_string(),
            quantity: hero_xp,
        },
        LootReward {
            reward_type: "cyber_parts".to_string(),
            item_id: None,
            display_name: "Cyber-Parts".to_string(),
            quantity: cyber_parts,
        },
        LootReward {
            reward_type: "trigger_chips".to_string(),
            item_id: None,
            display_name: "Skill-Trigger Chips".to_string(),
            quantity: trigger_chips,
        },
    ];
    if blueprints > 0 {
        rewards.push(LootReward {
            reward_type: "blueprints".to_string(),
            item_id: None,
            display_name: "Cyber-Gear Blueprint".to_string(),
            quantity: blueprints,
        });
    }

    RolledLootSummary {
        rewards,
        credits,
        hero_xp,
        cyber_parts,
        trigger_chips,
        blueprints,
    }
}

/// Mounts `/v1/campaign/stages` and `/v1/campaign/sweep`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/campaign/stages", get(get_campaign_stages))
        .route("/campaign/sweep", post(sweep_campaign_stage))
}

/// Returns all 4 sectors (Sectors 1–3 + Orbital Spire) merged with the player's campaign progress.
#[utoipa::path(
    get,
    path = "/v1/campaign/stages",
    tag = "Campaign",
    summary = "List Project Void sectors and stages merged with player progression",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Campaign sectors and stages with mastery status", body = CampaignStagesResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn get_campaign_stages(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<CampaignStagesResponse>> {
    let mut account = state
        .player_accounts()
        .find_one(doc! { "user_id": &auth.user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&account)?;

    let now = Utc::now();
    if recalculate_stamina(&mut account, now) {
        state
            .player_accounts()
            .update_one(
                doc! { "user_id": &auth.user_id },
                doc! {
                    "$set": {
                        "current_stamina": i64::from(account.current_stamina),
                        "last_stamina_timestamp": rfc3339_timestamp(account.last_stamina_timestamp),
                        "updated_at": rfc3339_timestamp(account.updated_at),
                    }
                },
            )
            .await?;
    }

    let mut cursor = state
        .campaign_progress()
        .find(doc! { "user_id": &auth.user_id })
        .await?;
    let mut progress_records = Vec::new();
    while cursor.advance().await? {
        progress_records.push(cursor.deserialize_current()?);
    }

    let sectors = merge_campaign_sectors(&progress_records);
    let seconds_until_next = seconds_until_next_stamina(&account, now);

    Ok(Json(CampaignStagesResponse {
        sectors,
        current_stamina: account.current_stamina,
        max_stamina: account.max_stamina,
        seconds_until_next_stamina: seconds_until_next,
    }))
}

/// Validates 3-star mastery, deducts stamina, rolls loot, and grants Auto-Sweep rewards atomically.
#[utoipa::path(
    post,
    path = "/v1/campaign/sweep",
    tag = "Campaign",
    summary = "Auto-Sweep a 3-star mastered stage, deducting stamina and granting rolled rewards",
    security(("bearer_auth" = [])),
    request_body = CampaignSweepRequest,
    responses(
        (status = 200, description = "Auto-Sweep completed with granted rewards", body = CampaignSweepResponse),
        (status = 400, description = "Invalid sweep count", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account inactive or stage has fewer than 3 stars", body = ErrorEnvelope),
        (status = 404, description = "Player account or stage not found", body = ErrorEnvelope),
        (status = 422, description = "Insufficient stamina or malformed JSON payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn sweep_campaign_stage(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<CampaignSweepRequest>,
) -> AppResult<Json<CampaignSweepResponse>> {
    if req.count == 0 || req.count > MAX_SWEEP_COUNT {
        return Err(AppError::BadRequest(format!(
            "count must be between 1 and {MAX_SWEEP_COUNT}"
        )));
    }

    let stage_id = req.stage_id.trim();
    let stage = find_stage_spec(stage_id)
        .ok_or_else(|| AppError::NotFound(format!("Campaign stage '{stage_id}' not found")))?;

    let mut account = state
        .player_accounts()
        .find_one(doc! { "user_id": &auth.user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&account)?;

    let progress = state
        .campaign_progress()
        .find_one(doc! {
            "user_id": &auth.user_id,
            "stage_id": stage_id,
        })
        .await?;
    validate_sweep_eligibility(progress.as_ref(), stage_id)?;

    let now = Utc::now();
    let now_str = rfc3339_timestamp(now);
    if recalculate_stamina(&mut account, now) {
        state
            .player_accounts()
            .update_one(
                doc! { "user_id": &auth.user_id },
                doc! {
                    "$set": {
                        "current_stamina": i64::from(account.current_stamina),
                        "last_stamina_timestamp": rfc3339_timestamp(account.last_stamina_timestamp),
                        "updated_at": &now_str,
                    }
                },
            )
            .await?;
    }

    let total_stamina_cost = stage
        .definition
        .stamina_cost
        .checked_mul(req.count)
        .ok_or_else(|| AppError::BadRequest("Stamina cost overflow".to_string()))?;

    deduct_stamina(&mut account, total_stamina_cost, now)?;
    let last_ts_str = rfc3339_timestamp(account.last_stamina_timestamp);
    let loot = roll_stage_loot(&stage, req.count, random_seed());

    let updated_account = state
        .player_accounts()
        .find_one_and_update(
            doc! {
                "user_id": &auth.user_id,
                "status": "active",
                "current_stamina": { "$gte": i64::from(total_stamina_cost) },
            },
            doc! {
                "$inc": {
                    "current_stamina": -i64::from(total_stamina_cost),
                    "credits": loot.credits,
                    "cyber_parts": loot.cyber_parts,
                    "trigger_chips": loot.trigger_chips,
                    "blueprints": loot.blueprints,
                    "xp": loot.hero_xp,
                },
                "$set": {
                    "last_stamina_timestamp": last_ts_str,
                    "updated_at": &now_str,
                },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| {
            AppError::Validation(format!(
                "Insufficient stamina: required {total_stamina_cost}"
            ))
        })?;

    let updated_hero_xp = state
        .custom_hero_profiles()
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$inc": { "xp": loot.hero_xp },
                "$set": { "updated_at": &now_str },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .map_or(0, |hero| hero.xp);

    state
        .campaign_progress()
        .update_one(
            doc! {
                "user_id": &auth.user_id,
                "stage_id": stage_id,
            },
            doc! {
                "$inc": { "clear_count": i64::from(req.count) },
                "$set": {
                    "last_attempted_at": &now_str,
                    "updated_at": &now_str,
                },
            },
        )
        .await?;

    let seconds_until_next = seconds_until_next_stamina(&updated_account, now);

    Ok(Json(CampaignSweepResponse {
        stage_id: stage_id.to_string(),
        sweep_count: req.count,
        stamina_spent: total_stamina_cost,
        remaining_stamina: updated_account.current_stamina,
        seconds_until_next_stamina: seconds_until_next,
        rewards: loot.rewards,
        updated_credits: updated_account.credits,
        updated_cyber_parts: updated_account.cyber_parts,
        updated_trigger_chips: updated_account.trigger_chips,
        updated_blueprints: updated_account.blueprints,
        updated_hero_xp,
    }))
}

fn ensure_account_active(account: &PlayerAccount) -> AppResult<()> {
    match account.status {
        AccountStatus::Active => Ok(()),
        AccountStatus::Suspended | AccountStatus::Banned | AccountStatus::PendingDeletion => {
            Err(AppError::Forbidden("Account is not active".to_string()))
        }
    }
}

fn random_seed() -> u64 {
    let bytes = *Uuid::new_v4().as_bytes();
    u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use chrono::TimeZone;

    use super::*;

    fn sample_progress(stage_id: &str, sector_id: &str, best_stars: u8, clear_count: u32) -> CampaignProgress {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        CampaignProgress {
            user_id: "usr_test".to_string(),
            sector_id: sector_id.to_string(),
            stage_id: stage_id.to_string(),
            unlocked: true,
            best_stars,
            best_combo_chain: 8,
            clear_count,
            first_cleared_at: (clear_count > 0).then_some(now),
            last_attempted_at: (clear_count > 0).then_some(now),
            updated_at: now,
        }
    }

    #[test]
    fn stage_catalog_covers_all_four_sectors_with_valid_prerequisite_chain() {
        let catalog = campaign_stage_catalog();
        assert_eq!(catalog.len(), 10);

        let mut seen_ids = HashSet::new();
        let mut seen_sectors = Vec::new();
        for entry in &catalog {
            let sid = entry.definition.stage_id.as_str();
            assert!(seen_ids.insert(sid), "duplicate stage_id: {sid}");
            if let Some(prereq) = entry.definition.unlock_prerequisite_stage_id.as_deref() {
                assert!(
                    seen_ids.contains(prereq),
                    "stage {sid} prerequisite {prereq} must appear earlier in catalog"
                );
            }
            if !seen_sectors.contains(&entry.definition.sector_id) {
                seen_sectors.push(entry.definition.sector_id.clone());
            }
        }

        assert_eq!(
            seen_sectors,
            vec!["sector_01", "sector_02", "sector_03", "orbital_spire"]
        );
        assert_eq!(
            next_stage_id("sector_01_stage_1.1").as_deref(),
            Some("sector_01_stage_1.2")
        );
        assert_eq!(
            next_stage_id("sector_01_stage_1.5").as_deref(),
            Some("sector_02_stage_2.1")
        );
        assert!(next_stage_id("orbital_spire_stage_4.1").is_none());
    }

    #[test]
    fn merge_campaign_progress_unlocks_stage_1_1_and_computes_auto_sweep_eligibility() {
        let progress = vec![
            sample_progress("sector_01_stage_1.1", "sector_01", 3, 2),
            sample_progress("sector_01_stage_1.2", "sector_01", 2, 1),
        ];

        let sectors = merge_campaign_sectors(&progress);
        assert_eq!(sectors.len(), 4);
        assert!(sectors[0].unlocked);
        assert_eq!(sectors[0].earned_stars, 5);
        assert_eq!(sectors[0].max_stars, 15);
        assert!(!sectors[1].unlocked);

        let s11 = &sectors[0].stages[0];
        assert!(s11.unlocked);
        assert!(s11.auto_sweep_unlocked);
        assert_eq!(s11.clear_count, 2);

        let s12 = &sectors[0].stages[1];
        assert!(s12.unlocked);
        assert!(!s12.auto_sweep_unlocked);

        let s13 = &sectors[0].stages[2];
        assert!(s13.unlocked); // unlocked because 1.2 is cleared
        assert!(!s13.auto_sweep_unlocked);

        let s14 = &sectors[0].stages[3];
        assert!(!s14.unlocked);
    }

    #[test]
    fn validate_sweep_eligibility_rejects_below_three_stars_with_403() {
        assert!(matches!(
            validate_sweep_eligibility(None, "sector_01_stage_1.1"),
            Err(AppError::Forbidden(_))
        ));

        let two_stars = sample_progress("sector_01_stage_1.1", "sector_01", 2, 1);
        assert!(matches!(
            validate_sweep_eligibility(Some(&two_stars), "sector_01_stage_1.1"),
            Err(AppError::Forbidden(_))
        ));

        let three_stars = sample_progress("sector_01_stage_1.1", "sector_01", 3, 1);
        assert!(validate_sweep_eligibility(Some(&three_stars), "sector_01_stage_1.1").is_ok());
    }

    #[test]
    fn roll_stage_loot_is_deterministic_and_scales_with_sweep_count() {
        let boss = find_stage_spec("sector_01_stage_1.5").expect("boss stage");
        let run_a = roll_stage_loot(&boss, 3, 12345);
        let run_b = roll_stage_loot(&boss, 3, 12345);
        assert_eq!(run_a.credits, run_b.credits);
        assert_eq!(run_a.hero_xp, run_b.hero_xp);
        assert_eq!(run_a.cyber_parts, run_b.cyber_parts);
        assert_eq!(run_a.trigger_chips, run_b.trigger_chips);
        assert_eq!(run_a.blueprints, run_b.blueprints);
        assert_eq!(
            serde_json::to_string(&run_a.rewards).unwrap(),
            serde_json::to_string(&run_b.rewards).unwrap()
        );

        assert_eq!(run_a.hero_xp, boss.reward_table.base_hero_xp * 3);
        assert_eq!(run_a.cyber_parts, boss.reward_table.base_cyber_parts * 3);
        assert_eq!(run_a.trigger_chips, boss.reward_table.base_trigger_chips * 3);
        // Boss stage has 100% blueprint drop chance.
        assert_eq!(run_a.blueprints, 3);
        assert!(run_a.credits >= boss.reward_table.base_credits * 3);
        assert!(run_a.rewards.iter().any(|r| r.reward_type == "blueprints"));
    }
}
