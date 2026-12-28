use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::{
    BattlePrefs, BattleSession, CampaignProgress, CombatInputContract, CombatOutputContract,
    CombatVerb, CompiledOperativePayload, FormationPosition, OperativeArchetype, OutcomeStatus,
};
use crate::routes::campaign::{roll_stage_loot, RolledLootSummary, StageCatalogEntry};
use crate::services::CompiledSquad;

/// Canonical contract version exchanged with the UE 5.8 combat engine (`INPUT_CONTRACT.JSON` / `OUTPUT_CONTRACT.JSON`).
pub const COMBAT_CONTRACT_VERSION: &str = "1.0.0";
/// Maximum allowed turns reported in `OUTPUT_CONTRACT.JSON` before flagging as tampered.
pub const MAX_ALLOWED_TURNS: u32 = 200;
/// Maximum allowed combo chain reported in `OUTPUT_CONTRACT.JSON` before flagging as tampered.
pub const MAX_ALLOWED_COMBO_CHAIN: u32 = 500;
/// Maximum star rating achievable on a campaign encounter.
pub const MAX_STARS: u8 = 3;
/// Tutorial / First-Time User Experience stage ID whose victory sets `b_completed_ftue = true`.
pub const FTUE_STAGE_ID: &str = "sector_01_stage_1.1";

/// Generates a unique server-issued combat session identifier.
pub fn generate_session_id() -> String {
    format!("sess_{}", Uuid::new_v4().simple())
}

/// Generates a deterministic-format cryptographic hex salt embedded in `INPUT_CONTRACT.JSON`.
pub fn generate_seed_salt() -> String {
    let bytes = *Uuid::new_v4().as_bytes();
    let raw = u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]);
    format!("0x{:012x}", raw & 0x0000_ffff_ffff_ffff)
}

/// Derives a deterministic 64-bit RNG seed from `replay_seed` and `session_id` using FNV-1a.
pub fn seed_from_replay_seed(replay_seed: &str, session_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in replay_seed
        .as_bytes()
        .iter()
        .chain(std::iter::once(&b':'))
        .chain(session_id.as_bytes().iter())
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Returns `true` when `stage` is unlocked for combat start (FTUE `1.1`, explicitly unlocked, or prerequisite cleared).
pub fn is_stage_unlocked_for_combat(
    stage: &StageCatalogEntry,
    progress_records: &[CampaignProgress],
) -> bool {
    let Some(prereq_id) = stage.definition.unlock_prerequisite_stage_id.as_deref() else {
        return true;
    };

    let explicit_unlock = progress_records
        .iter()
        .any(|p| p.stage_id == stage.definition.stage_id && p.unlocked);
    if explicit_unlock {
        return true;
    }

    progress_records
        .iter()
        .any(|p| p.stage_id == prereq_id && (p.best_stars >= 1 || p.clear_count >= 1))
}

/// Builds deterministic enemy Team E-F-G-H combatants scaled to `stage.definition.recommended_power`.
pub fn build_enemy_wave(stage: &StageCatalogEntry) -> Vec<CompiledOperativePayload> {
    let power = stage.definition.recommended_power as f64;
    let is_boss = stage.definition.is_boss_stage;
    let base_level = ((power / 1_400.0).round() as u32).clamp(1, 60);
    let base_hp = (power * 0.045).round().max(180.0) as i32;
    let base_atk = (power * 0.0055).round().max(24.0) as i32;
    let base_def = (power * 0.0045).round().max(20.0) as i32;
    let base_spd = (72 + (base_level / 2)).min(118) as i32;

    let slots = ["E", "F", "G", "H"];
    let coords = [(5, 1), (6, 1), (5, 2), (6, 2)];

    let mut wave = Vec::with_capacity(if is_boss { 4 } else { 3 });
    let unit_count = if is_boss { 4 } else { 3 };

    for idx in 0..unit_count {
        let is_leader_boss = is_boss && idx == 0;
        let hp_mult = if is_leader_boss { 1.85 } else { 0.90 + (idx as f64 * 0.06) };
        let atk_mult = if is_leader_boss { 1.35 } else { 0.88 + (idx as f64 * 0.05) };
        let archetype = match idx {
            0 => OperativeArchetype::HeavySentinel,
            1 => OperativeArchetype::Infiltrator,
            2 => OperativeArchetype::TechHacker,
            _ => OperativeArchetype::Marksman,
        };
        let display_name = if is_leader_boss {
            format!("BOSS // {}", stage.definition.stage_name)
        } else {
            format!("Kurogane Unit {}", slots[idx])
        };

        wave.push(CompiledOperativePayload {
            slot_label: slots[idx].to_string(),
            operative_id: format!("{}_enemy_{}", stage.definition.stage_id, slots[idx].to_ascii_lowercase()),
            display_name,
            archetype,
            level: if is_leader_boss { base_level + 2 } else { base_level },
            rank_stars: if is_leader_boss { 5 } else { 3 },
            final_hp: ((base_hp as f64) * hp_mult).round() as i32,
            final_atk: ((base_atk as f64) * atk_mult).round() as i32,
            final_def: if is_leader_boss { (base_def as f64 * 1.25).round() as i32 } else { base_def },
            final_spd: if is_leader_boss { base_spd + 6 } else { base_spd + (idx as i32 * 2) },
            crit_rate: if is_leader_boss { 0.22 } else { 0.10 },
            crit_damage: if is_leader_boss { 1.75 } else { 1.50 },
            penetration: if is_leader_boss { 0.15 } else { 0.05 },
            chain_trigger_dmg_bonus: 0.0,
            starting_energy: if is_leader_boss { 50 } else { 25 },
            spawn_position: FormationPosition {
                x: coords[idx].0,
                y: coords[idx].1,
                turn_priority: (idx + 1) as u8,
            },
            available_verbs: if is_leader_boss {
                vec![CombatVerb::Strike, CombatVerb::Displace, CombatVerb::Execute]
            } else {
                vec![CombatVerb::Strike, CombatVerb::Trigger]
            },
            equipped_triggers: vec![],
            active_set_bonuses: vec![],
            custom_skill_loadout: None,
        });
    }

    wave
}

/// Assembles the authoritative `INPUT_CONTRACT.JSON` issued to the UE 5.8 combat engine.
pub fn build_combat_input_contract(
    stage: &StageCatalogEntry,
    compiled_squad: &CompiledSquad,
    battle_prefs: BattlePrefs,
    expected_seed_salt: String,
    issued_at: DateTime<Utc>,
) -> CombatInputContract {
    CombatInputContract {
        contract_version: COMBAT_CONTRACT_VERSION.to_string(),
        stage_id: stage.definition.stage_id.clone(),
        team_abcd: compiled_squad.team_abcd.clone(),
        enemy_efgh: build_enemy_wave(stage),
        battle_prefs,
        expected_seed_salt,
        issued_at,
    }
}

/// Validates client-submitted `OUTPUT_CONTRACT.JSON` against anti-cheat invariants and session metadata.
pub fn validate_combat_output(
    session: &BattleSession,
    output: &CombatOutputContract,
) -> AppResult<()> {
    if output.contract_version.trim() != COMBAT_CONTRACT_VERSION {
        return Err(AppError::BadRequest(format!(
            "Unsupported contract_version '{}' (expected '{COMBAT_CONTRACT_VERSION}')",
            output.contract_version
        )));
    }

    let replay_seed = output.replay_seed.trim();
    if replay_seed.is_empty() || replay_seed.len() > 128 {
        return Err(AppError::BadRequest(
            "replay_seed must be non-empty and at most 128 characters".to_string(),
        ));
    }
    if !replay_seed.contains(&session.expected_seed_salt) {
        return Err(AppError::BadRequest(
            "replay_seed does not match session expected_seed_salt".to_string(),
        ));
    }

    let stars = output.outcome_evaluation.stars_earned;
    if stars > MAX_STARS {
        return Err(AppError::BadRequest(format!(
            "stars_earned must be between 0 and {MAX_STARS}"
        )));
    }
    match output.outcome_evaluation.status {
        OutcomeStatus::Victory if stars == 0 => {
            return Err(AppError::BadRequest(
                "Victory outcome must report at least 1 star earned".to_string(),
            ));
        }
        OutcomeStatus::Defeat | OutcomeStatus::Retreat if stars != 0 => {
            return Err(AppError::BadRequest(
                "Defeat or Retreat outcome must report 0 stars earned".to_string(),
            ));
        }
        _ => {}
    }

    let telemetry = &output.performance_telemetry;
    if telemetry.turns_taken == 0 || telemetry.turns_taken > MAX_ALLOWED_TURNS {
        return Err(AppError::BadRequest(format!(
            "turns_taken must be between 1 and {MAX_ALLOWED_TURNS}"
        )));
    }
    if telemetry.max_combo_chain > MAX_ALLOWED_COMBO_CHAIN {
        return Err(AppError::BadRequest(format!(
            "max_combo_chain exceeds sanity bound ({MAX_ALLOWED_COMBO_CHAIN})"
        )));
    }

    let team_size = session.input_contract.team_abcd.len();
    if usize::from(telemetry.surviving_operatives) > team_size {
        return Err(AppError::BadRequest(format!(
            "surviving_operatives ({}) exceeds squad size ({team_size})",
            telemetry.surviving_operatives
        )));
    }
    if output.outcome_evaluation.status == OutcomeStatus::Victory
        && telemetry.surviving_operatives == 0
    {
        return Err(AppError::BadRequest(
            "Victory outcome requires at least 1 surviving operative".to_string(),
        ));
    }

    for entry in &output.combat_analytics {
        if entry.damage_dealt < 0 {
            return Err(AppError::BadRequest(format!(
                "Negative damage_dealt reported for operative '{}'",
                entry.operative_id
            )));
        }
        let in_team = session
            .input_contract
            .team_abcd
            .iter()
            .any(|unit| unit.operative_id == entry.operative_id);
        if !in_team {
            return Err(AppError::BadRequest(format!(
                "combat_analytics operative '{}' is not part of session team_abcd",
                entry.operative_id
            )));
        }
    }

    Ok(())
}

/// Computes deterministic loot rewards for a verified battle completion (`Defeat`/`Retreat` yield zero).
pub fn compute_combat_rewards(
    stage: &StageCatalogEntry,
    output: &CombatOutputContract,
    session_id: &str,
) -> RolledLootSummary {
    if output.outcome_evaluation.status != OutcomeStatus::Victory {
        return RolledLootSummary {
            rewards: vec![],
            credits: 0,
            hero_xp: 0,
            cyber_parts: 0,
            trigger_chips: 0,
            blueprints: 0,
        };
    }

    let seed = seed_from_replay_seed(&output.replay_seed, session_id);
    let mut loot = roll_stage_loot(stage, 1, seed);

    let mastery_bonus = output.outcome_evaluation.stars_earned == MAX_STARS
        || output.performance_telemetry.unbroken_rhythm_bonus;
    if mastery_bonus {
        let bonus_credits = ((loot.credits as f64) * 0.10).round() as i64;
        loot.credits += bonus_credits;
        if let Some(entry) = loot
            .rewards
            .iter_mut()
            .find(|r| r.reward_type == "credits")
        {
            entry.quantity = loot.credits;
        }
    }

    loot
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use std::collections::BTreeMap;

    use super::*;
    use crate::models::{
        BattleStatus, OperativeCombatAnalytics, OutcomeEvaluation, PerformanceTelemetry,
    };
    use crate::routes::campaign::find_stage_spec;

    fn sample_session(stage: &StageCatalogEntry) -> BattleSession {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        let salt = "0xabcdef123456".to_string();
        let team = vec![CompiledOperativePayload {
            slot_label: "A".to_string(),
            operative_id: "raiden".to_string(),
            display_name: "KAGE-01 // RAIDEN".to_string(),
            archetype: OperativeArchetype::Starter,
            level: 1,
            rank_stars: 3,
            final_hp: 380,
            final_atk: 74,
            final_def: 70,
            final_spd: 93,
            crit_rate: 0.15,
            crit_damage: 1.5,
            penetration: 0.1,
            chain_trigger_dmg_bonus: 0.0,
            starting_energy: 60,
            spawn_position: FormationPosition {
                x: 1,
                y: 1,
                turn_priority: 1,
            },
            available_verbs: vec![CombatVerb::Strike, CombatVerb::Displace],
            equipped_triggers: vec!["proto_ignite_displace".to_string()],
            active_set_bonuses: vec![],
            custom_skill_loadout: None,
        }];
        let input_contract = CombatInputContract {
            contract_version: COMBAT_CONTRACT_VERSION.to_string(),
            stage_id: stage.definition.stage_id.clone(),
            team_abcd: team,
            enemy_efgh: build_enemy_wave(stage),
            battle_prefs: BattlePrefs::default(),
            expected_seed_salt: salt.clone(),
            issued_at: now,
        };
        BattleSession {
            session_id: "sess_unit_01".to_string(),
            user_id: "usr_test".to_string(),
            stage_id: stage.definition.stage_id.clone(),
            preset_id: "preset_01".to_string(),
            status: BattleStatus::Active,
            expected_seed_salt: salt,
            input_contract,
            output_contract: None,
            rewards_granted: None,
            created_at: now,
            updated_at: now,
            completed_at: None,
        }
    }

    fn valid_victory(salt: &str) -> CombatOutputContract {
        CombatOutputContract {
            contract_version: COMBAT_CONTRACT_VERSION.to_string(),
            outcome_evaluation: OutcomeEvaluation {
                status: OutcomeStatus::Victory,
                stars_earned: 3,
            },
            performance_telemetry: PerformanceTelemetry {
                max_combo_chain: 8,
                turns_taken: 5,
                unbroken_rhythm_bonus: true,
                surviving_operatives: 1,
            },
            combat_analytics: vec![OperativeCombatAnalytics {
                operative_id: "raiden".to_string(),
                display_name: "KAGE-01 // RAIDEN".to_string(),
                damage_dealt: 1_240,
                triggers_ignited: 3,
                synergy_chains: 2,
                ultimates_cast: 1,
                verbs_used: BTreeMap::from([(CombatVerb::Strike, 4)]),
            }],
            replay_seed: format!("{salt}_run_01"),
        }
    }

    #[test]
    fn enemy_wave_scales_with_stage_power_and_marks_boss_stages() {
        let s11 = find_stage_spec("sector_01_stage_1.1").unwrap();
        let boss = find_stage_spec("sector_01_stage_1.5").unwrap();

        let w1 = build_enemy_wave(&s11);
        let wb = build_enemy_wave(&boss);
        assert_eq!(w1.len(), 3);
        assert_eq!(wb.len(), 4);
        assert!(wb[0].final_hp > w1[0].final_hp);
        assert!(wb[0].display_name.starts_with("BOSS //"));
    }

    #[test]
    fn stage_unlock_check_allows_ftue_1_1_and_requires_prereq_clear_for_later_stages() {
        let s11 = find_stage_spec("sector_01_stage_1.1").unwrap();
        let s12 = find_stage_spec("sector_01_stage_1.2").unwrap();
        assert!(is_stage_unlocked_for_combat(&s11, &[]));
        assert!(!is_stage_unlocked_for_combat(&s12, &[]));

        let now = Utc::now();
        let cleared_11 = vec![CampaignProgress {
            user_id: "usr_test".to_string(),
            sector_id: "sector_01".to_string(),
            stage_id: "sector_01_stage_1.1".to_string(),
            unlocked: true,
            best_stars: 2,
            best_combo_chain: 6,
            clear_count: 1,
            first_cleared_at: Some(now),
            last_attempted_at: Some(now),
            updated_at: now,
        }];
        assert!(is_stage_unlocked_for_combat(&s12, &cleared_11));
    }

    #[test]
    fn validate_combat_output_accepts_valid_victory_and_rejects_tampered_telemetry_or_seed() {
        let stage = find_stage_spec("sector_01_stage_1.1").unwrap();
        let session = sample_session(&stage);
        let ok = valid_victory(&session.expected_seed_salt);
        assert!(validate_combat_output(&session, &ok).is_ok());

        // Tampered replay_seed
        let mut bad_seed = ok.clone();
        bad_seed.replay_seed = "0xforged_seed".to_string();
        assert!(matches!(
            validate_combat_output(&session, &bad_seed),
            Err(AppError::BadRequest(_))
        ));

        // Invalid stars on Victory
        let mut bad_stars = ok.clone();
        bad_stars.outcome_evaluation.stars_earned = 4;
        assert!(matches!(
            validate_combat_output(&session, &bad_stars),
            Err(AppError::BadRequest(_))
        ));

        // Non-zero stars on Defeat
        let mut bad_defeat = ok.clone();
        bad_defeat.outcome_evaluation.status = OutcomeStatus::Defeat;
        bad_defeat.outcome_evaluation.stars_earned = 1;
        assert!(matches!(
            validate_combat_output(&session, &bad_defeat),
            Err(AppError::BadRequest(_))
        ));

        // Turns out of bounds
        let mut bad_turns = ok.clone();
        bad_turns.performance_telemetry.turns_taken = 0;
        assert!(matches!(
            validate_combat_output(&session, &bad_turns),
            Err(AppError::BadRequest(_))
        ));

        // Surviving operatives > squad size
        let mut bad_surv = ok.clone();
        bad_surv.performance_telemetry.surviving_operatives = 4;
        assert!(matches!(
            validate_combat_output(&session, &bad_surv),
            Err(AppError::BadRequest(_))
        ));

        // Unknown operative in combat_analytics
        let mut bad_op = ok;
        bad_op.combat_analytics[0].operative_id = "hacker_ghost".to_string();
        assert!(matches!(
            validate_combat_output(&session, &bad_op),
            Err(AppError::BadRequest(_))
        ));
    }

    #[test]
    fn compute_combat_rewards_grants_deterministic_victory_loot_and_zero_on_defeat_or_retreat() {
        let stage = find_stage_spec("sector_01_stage_1.1").unwrap();
        let victory = valid_victory("0xabcdef123456");

        let r1 = compute_combat_rewards(&stage, &victory, "sess_01");
        let r2 = compute_combat_rewards(&stage, &victory, "sess_01");
        assert_eq!(r1.credits, r2.credits);
        assert_eq!(r1.hero_xp, r2.hero_xp);
        assert!(r1.credits > stage.reward_table.base_credits); // mastery +10% bonus applied

        let mut defeat = victory;
        defeat.outcome_evaluation.status = OutcomeStatus::Defeat;
        defeat.outcome_evaluation.stars_earned = 0;
        let rd = compute_combat_rewards(&stage, &defeat, "sess_01");
        assert!(rd.rewards.is_empty());
        assert_eq!(rd.credits, 0);
        assert_eq!(rd.hero_xp, 0);
    }
}
