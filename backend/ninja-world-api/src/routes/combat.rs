use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use chrono::Utc;
use mongodb::bson::{doc, Bson};
use mongodb::options::ReturnDocument;
use mongodb::Collection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::AuthUser;
use crate::models::{
    AccountStatus, BattleSession, BattleStatus, CampaignProgress, CombatInputContract,
    CombatOutputContract, LootReward, OutcomeEvaluation, OutcomeStatus, PlayerAccount,
};
use crate::routes::campaign::{find_stage_spec, next_stage_id};
use crate::services::{
    build_combat_input_contract, compile_squad, compute_combat_rewards, deduct_stamina,
    generate_seed_salt, generate_session_id, is_stage_unlocked_for_combat, recalculate_stamina,
    validate_combat_output, FTUE_STAGE_ID,
};

/// Request payload for `POST /v1/combat/start`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StartCombatRequest {
    pub stage_id: String,
    #[serde(default)]
    pub preset_id: Option<String>,
}

/// Response returned by `POST /v1/combat/start` containing the authoritative `INPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StartCombatResponse {
    pub session_id: String,
    pub stage_id: String,
    pub preset_id: String,
    pub stamina_spent: u32,
    pub remaining_stamina: u32,
    pub squad_power: u32,
    pub input_contract: CombatInputContract,
}

/// Request payload for `POST /v1/combat/complete` submitting `OUTPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompleteCombatRequest {
    pub session_id: String,
    pub output_contract: CombatOutputContract,
}

/// Response returned by `POST /v1/combat/complete` with outcome summary, loot, and updated account state.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompleteCombatResponse {
    pub session_id: String,
    pub stage_id: String,
    pub outcome: OutcomeEvaluation,
    pub rewards: Vec<LootReward>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlocked_next_stage_id: Option<String>,
    pub ftue_completed: bool,
    pub updated_account: PlayerAccount,
}

/// Mounts `/v1/combat/start` and `/v1/combat/complete`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/combat/start", post(start_combat))
        .route("/combat/complete", post(complete_combat))
}

/// Issues an authoritative `ACTIVE` battle session and `INPUT_CONTRACT.JSON` for UE 5.8 combat.
#[utoipa::path(
    post,
    path = "/v1/combat/start",
    tag = "Combat",
    summary = "Start an authoritative combat session and issue INPUT_CONTRACT.JSON",
    security(("bearer_auth" = [])),
    request_body = StartCombatRequest,
    responses(
        (status = 200, description = "Combat session created with authoritative INPUT_CONTRACT.JSON", body = StartCombatResponse),
        (status = 400, description = "Invalid request or missing squad preset", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account inactive or stage is locked", body = ErrorEnvelope),
        (status = 404, description = "Account, hero profile, stage, or preset not found", body = ErrorEnvelope),
        (status = 422, description = "Insufficient stamina or malformed JSON payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn start_combat(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<StartCombatRequest>,
) -> AppResult<Json<StartCombatResponse>> {
    let stage_id = req.stage_id.trim();
    let stage = find_stage_spec(stage_id)
        .ok_or_else(|| AppError::NotFound(format!("Campaign stage '{stage_id}' not found")))?;

    let accounts_col = state.player_accounts();
    let heroes_col = state.custom_hero_profiles();
    let ops_col = state.operative_instances();
    let gear_col = state.cyber_gear_instances();
    let presets_col = state.squad_presets();
    let campaign_col = state.campaign_progress();

    let (account_opt, raiden_opt, operatives, gear, presets, progress_records) = tokio::try_join!(
        async {
            accounts_col
                .find_one(doc! { "user_id": &auth.user_id })
                .await
                .map_err(AppError::from)
        },
        async {
            heroes_col
                .find_one(doc! { "user_id": &auth.user_id })
                .await
                .map_err(AppError::from)
        },
        find_all_by_user(&ops_col, &auth.user_id),
        find_all_by_user(&gear_col, &auth.user_id),
        find_all_by_user(&presets_col, &auth.user_id),
        find_all_by_user(&campaign_col, &auth.user_id),
    )?;

    let mut account =
        account_opt.ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&account)?;

    let raiden = raiden_opt
        .ok_or_else(|| AppError::NotFound("Custom hero profile not found".to_string()))?;

    if !is_stage_unlocked_for_combat(&stage, &progress_records) {
        return Err(AppError::Forbidden(format!(
            "Stage '{stage_id}' is locked"
        )));
    }

    let preset = match req.preset_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(pid) => presets
            .iter()
            .find(|p| p.preset_id == pid)
            .ok_or_else(|| AppError::NotFound(format!("Squad preset '{pid}' not found")))?,
        None => presets
            .iter()
            .find(|p| p.is_active)
            .or_else(|| presets.first())
            .ok_or_else(|| AppError::BadRequest("No squad preset configured".to_string()))?,
    };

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

    let stamina_cost = stage.definition.stamina_cost;
    deduct_stamina(&mut account, stamina_cost, now)?;
    let last_ts_str = rfc3339_timestamp(account.last_stamina_timestamp);

    let compiled_squad = compile_squad(preset, &raiden, &operatives, &gear);
    let session_id = generate_session_id();
    let expected_seed_salt = generate_seed_salt();
    let input_contract = build_combat_input_contract(
        &stage,
        &compiled_squad,
        account.settings_json.battle_prefs.clone(),
        expected_seed_salt.clone(),
        now,
    );

    let updated_account = state
        .player_accounts()
        .find_one_and_update(
            doc! {
                "user_id": &auth.user_id,
                "status": "active",
                "current_stamina": { "$gte": i64::from(stamina_cost) },
            },
            doc! {
                "$inc": { "current_stamina": -i64::from(stamina_cost) },
                "$set": {
                    "last_stamina_timestamp": &last_ts_str,
                    "updated_at": &now_str,
                },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| {
            AppError::Validation(format!("Insufficient stamina: required {stamina_cost}"))
        })?;

    let session = BattleSession {
        session_id: session_id.clone(),
        user_id: auth.user_id.clone(),
        stage_id: stage.definition.stage_id.clone(),
        preset_id: preset.preset_id.clone(),
        status: BattleStatus::Active,
        expected_seed_salt,
        input_contract: input_contract.clone(),
        output_contract: None,
        rewards_granted: None,
        created_at: now,
        updated_at: now,
        completed_at: None,
    };

    if let Err(err) = state.battle_sessions().insert_one(&session).await {
        // Refund stamina on session persistence failure.
        let _ = state
            .player_accounts()
            .update_one(
                doc! { "user_id": &auth.user_id },
                doc! {
                    "$inc": { "current_stamina": i64::from(stamina_cost) },
                    "$set": { "updated_at": rfc3339_timestamp(Utc::now()) },
                },
            )
            .await;
        return Err(err.into());
    }

    Ok(Json(StartCombatResponse {
        session_id,
        stage_id: stage.definition.stage_id,
        preset_id: preset.preset_id.clone(),
        stamina_spent: stamina_cost,
        remaining_stamina: updated_account.current_stamina,
        squad_power: compiled_squad.squad_power,
        input_contract,
    }))
}

/// Validates `OUTPUT_CONTRACT.JSON`, enforces single-claim completion (`409 Conflict`), unlocks next stage, and grants loot.
#[utoipa::path(
    post,
    path = "/v1/combat/complete",
    tag = "Combat",
    summary = "Complete an active combat session with OUTPUT_CONTRACT.JSON anti-cheat validation",
    security(("bearer_auth" = [])),
    request_body = CompleteCombatRequest,
    responses(
        (status = 200, description = "Combat completed, progression updated, and rewards granted", body = CompleteCombatResponse),
        (status = 400, description = "Tampered replay_seed, invalid telemetry, or malformed analytics", body = ErrorEnvelope),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Account, session, or stage not found", body = ErrorEnvelope),
        (status = 409, description = "Session is already completed or no longer active", body = ErrorEnvelope),
        (status = 422, description = "Malformed JSON request payload", body = ErrorEnvelope),
    )
)]
pub(crate) async fn complete_combat(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(req): AppJson<CompleteCombatRequest>,
) -> AppResult<Json<CompleteCombatResponse>> {
    let session_id = req.session_id.trim();
    if session_id.is_empty() {
        return Err(AppError::BadRequest(
            "session_id cannot be empty".to_string(),
        ));
    }

    let account = state
        .player_accounts()
        .find_one(doc! { "user_id": &auth.user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&account)?;

    let session = state
        .battle_sessions()
        .find_one(doc! {
            "session_id": session_id,
            "user_id": &auth.user_id,
        })
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Battle session '{session_id}' not found")))?;

    if session.status != BattleStatus::Active {
        return Err(AppError::Conflict(format!(
            "Battle session '{session_id}' is already {:?}",
            session.status
        )));
    }

    validate_combat_output(&session, &req.output_contract)?;

    let stage = find_stage_spec(&session.stage_id)
        .ok_or_else(|| AppError::NotFound(format!("Campaign stage '{}' not found", session.stage_id)))?;

    let loot = compute_combat_rewards(&stage, &req.output_contract, session_id);
    let now = Utc::now();
    let now_str = rfc3339_timestamp(now);
    let output_bson: Bson = mongodb::bson::to_bson(&req.output_contract)?;
    let rewards_bson: Bson = mongodb::bson::to_bson(&loot.rewards)?;

    // Atomic single-claim state transition: active -> completed.
    let claimed = state
        .battle_sessions()
        .find_one_and_update(
            doc! {
                "session_id": session_id,
                "user_id": &auth.user_id,
                "status": "active",
            },
            doc! {
                "$set": {
                    "status": "completed",
                    "output_contract": output_bson,
                    "rewards_granted": rewards_bson,
                    "completed_at": &now_str,
                    "updated_at": &now_str,
                }
            },
        )
        .return_document(ReturnDocument::After)
        .await?;

    if claimed.is_none() {
        return Err(AppError::Conflict(format!(
            "Battle session '{session_id}' has already been completed"
        )));
    }

    let is_victory = req.output_contract.outcome_evaluation.status == OutcomeStatus::Victory;
    let mut unlocked_next_stage_id = None;
    let mut mark_ftue = false;

    if is_victory {
        let existing_prog = state
            .campaign_progress()
            .find_one(doc! {
                "user_id": &auth.user_id,
                "stage_id": &session.stage_id,
            })
            .await?;

        let updated_prog = CampaignProgress {
            user_id: auth.user_id.clone(),
            sector_id: stage.definition.sector_id.clone(),
            stage_id: session.stage_id.clone(),
            unlocked: true,
            best_stars: existing_prog
                .as_ref()
                .map_or(0, |p| p.best_stars)
                .max(req.output_contract.outcome_evaluation.stars_earned),
            best_combo_chain: existing_prog
                .as_ref()
                .map_or(0, |p| p.best_combo_chain)
                .max(req.output_contract.performance_telemetry.max_combo_chain),
            clear_count: existing_prog
                .as_ref()
                .map_or(0, |p| p.clear_count)
                .saturating_add(1),
            first_cleared_at: existing_prog
                .as_ref()
                .and_then(|p| p.first_cleared_at)
                .or(Some(now)),
            last_attempted_at: Some(now),
            updated_at: now,
        };

        state
            .campaign_progress()
            .replace_one(
                doc! {
                    "user_id": &auth.user_id,
                    "stage_id": &session.stage_id,
                },
                &updated_prog,
            )
            .upsert(true)
            .await?;

        if let Some(next_id) = next_stage_id(&session.stage_id) {
            if let Some(next_spec) = find_stage_spec(&next_id) {
                let existing_next = state
                    .campaign_progress()
                    .find_one(doc! {
                        "user_id": &auth.user_id,
                        "stage_id": &next_id,
                    })
                    .await?;
                if existing_next.is_none() {
                    let next_prog = CampaignProgress {
                        user_id: auth.user_id.clone(),
                        sector_id: next_spec.definition.sector_id,
                        stage_id: next_id.clone(),
                        unlocked: true,
                        best_stars: 0,
                        best_combo_chain: 0,
                        clear_count: 0,
                        first_cleared_at: None,
                        last_attempted_at: None,
                        updated_at: now,
                    };
                    state
                        .campaign_progress()
                        .replace_one(
                            doc! {
                                "user_id": &auth.user_id,
                                "stage_id": &next_id,
                            },
                            &next_prog,
                        )
                        .upsert(true)
                        .await?;
                } else {
                    state
                        .campaign_progress()
                        .update_one(
                            doc! {
                                "user_id": &auth.user_id,
                                "stage_id": &next_id,
                            },
                            doc! {
                                "$set": {
                                    "unlocked": true,
                                    "updated_at": &now_str,
                                }
                            },
                        )
                        .await?;
                }
                unlocked_next_stage_id = Some(next_id);
            }
        }

        if session.stage_id == FTUE_STAGE_ID {
            mark_ftue = true;
        }
    } else {
        // Record last attempt timestamp on Defeat / Retreat without clearing or unlocking.
        let existing_prog = state
            .campaign_progress()
            .find_one(doc! {
                "user_id": &auth.user_id,
                "stage_id": &session.stage_id,
            })
            .await?;
        if existing_prog.is_some() {
            state
                .campaign_progress()
                .update_one(
                    doc! {
                        "user_id": &auth.user_id,
                        "stage_id": &session.stage_id,
                    },
                    doc! {
                        "$set": {
                            "last_attempted_at": &now_str,
                            "updated_at": &now_str,
                        }
                    },
                )
                .await?;
        }
    }

    let mut set_doc = doc! { "updated_at": &now_str };
    if mark_ftue {
        set_doc.insert("b_completed_ftue", true);
    }

    let account_update = if loot.credits > 0
        || loot.cyber_parts > 0
        || loot.trigger_chips > 0
        || loot.blueprints > 0
        || loot.hero_xp > 0
    {
        doc! {
            "$inc": {
                "credits": loot.credits,
                "cyber_parts": loot.cyber_parts,
                "trigger_chips": loot.trigger_chips,
                "blueprints": loot.blueprints,
                "xp": loot.hero_xp,
            },
            "$set": set_doc,
        }
    } else {
        doc! { "$set": set_doc }
    };

    let updated_account = state
        .player_accounts()
        .find_one_and_update(doc! { "user_id": &auth.user_id }, account_update)
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;

    if loot.hero_xp > 0 {
        state
            .custom_hero_profiles()
            .update_one(
                doc! { "user_id": &auth.user_id },
                doc! {
                    "$inc": { "xp": loot.hero_xp },
                    "$set": { "updated_at": &now_str },
                },
            )
            .await?;
    }

    Ok(Json(CompleteCombatResponse {
        session_id: session_id.to_string(),
        stage_id: session.stage_id,
        outcome: req.output_contract.outcome_evaluation,
        rewards: loot.rewards,
        unlocked_next_stage_id,
        ftue_completed: updated_account.b_completed_ftue,
        updated_account,
    }))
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
