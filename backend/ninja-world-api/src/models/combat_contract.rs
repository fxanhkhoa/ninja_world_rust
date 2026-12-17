use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::campaign::{StageDifficulty, StageStarObjectives};
use super::hero::{OperativeRole, StatBlock};

/// Seven canonical tactical combat verbs shared with UE 5.8 (`INPUT_CONTRACT.JSON` / `OUTPUT_CONTRACT.JSON`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatVerb {
    Strike,
    Shoot,
    Hack,
    Stealth,
    Dash,
    Guard,
    Ultimate,
}

/// Faction alignment inside a tactical battle instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatTeam {
    Player,
    Enemy,
    Neutral,
}

/// Authoritative lifecycle status of a battle session in `battle_sessions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BattleStatus {
    Pending,
    InProgress,
    Victory,
    Defeat,
    Retreated,
    Expired,
    Rejected,
}

/// Reported conclusion of a simulated tactical battle in `OUTPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BattleOutcome {
    Victory,
    Defeat,
    Retreat,
    Draw,
}

/// Discrete 2D tactical grid coordinate used by combat encounters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GridCoord {
    pub x: i32,
    pub y: i32,
}

/// Immutable combatant snapshot exported in `CombatInputContract`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatantSnapshot {
    pub unit_id: String,
    pub operative_id: String,
    pub codename: String,
    pub team: CombatTeam,
    pub role: OperativeRole,
    pub level: u32,
    pub spawn_coord: GridCoord,
    pub stats: StatBlock,
    #[serde(default)]
    pub available_verbs: Vec<CombatVerb>,
    #[serde(default)]
    pub equipped_gear_templates: Vec<String>,
    #[serde(default)]
    pub active_passive_ids: Vec<String>,
}

/// Environmental or stage rule modifier applied to a battle encounter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatModifier {
    pub modifier_id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, f32>,
}

/// Server-issued deterministic encounter contract sent to the UE 5.8 client (GDD Slide 10: `INPUT_CONTRACT.JSON`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatInputContract {
    pub contract_version: String,
    pub session_id: String,
    pub user_id: String,
    pub stage_id: String,
    pub difficulty: StageDifficulty,
    pub rng_seed: u64,
    pub turn_limit: u32,
    pub map_id: String,
    pub player_squad: Vec<CombatantSnapshot>,
    pub enemy_wave_units: Vec<CombatantSnapshot>,
    #[serde(default)]
    pub environment_modifiers: Vec<CombatModifier>,
    pub issued_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// Single action entry recorded during tactical combat for server verification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatActionRecord {
    pub turn_number: u32,
    pub action_index: u32,
    pub actor_unit_id: String,
    pub verb: CombatVerb,
    #[serde(default)]
    pub target_unit_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_coord: Option<GridCoord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<String>,
    pub damage_dealt: i32,
    pub healing_done: i32,
    pub energy_spent: i32,
    pub is_crit: bool,
    #[serde(default)]
    pub applied_status_ids: Vec<String>,
}

/// End-of-battle telemetry for a single combatant unit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitFinalState {
    pub unit_id: String,
    pub remaining_hp: i32,
    pub remaining_energy: i32,
    pub is_downed: bool,
    pub total_damage_dealt: i64,
    pub total_damage_taken: i64,
    pub kills: u32,
}

/// Client-submitted encounter result validated by the authoritative backend (GDD Slide 10: `OUTPUT_CONTRACT.JSON`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatOutputContract {
    pub contract_version: String,
    pub session_id: String,
    pub user_id: String,
    pub stage_id: String,
    pub outcome: BattleOutcome,
    pub turns_elapsed: u32,
    pub duration_secs: u32,
    pub rng_seed: u64,
    #[serde(default)]
    pub action_log: Vec<CombatActionRecord>,
    #[serde(default)]
    pub unit_final_states: Vec<UnitFinalState>,
    pub objectives: StageStarObjectives,
    pub client_checksum: String,
    pub submitted_at: DateTime<Utc>,
}

/// Authoritative rewards granted upon verified battle completion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleRewardGrant {
    pub credits: i64,
    pub cyber_cores: i64,
    pub account_xp: u64,
    pub operative_xp: u64,
    #[serde(default)]
    pub dropped_gear_instance_ids: Vec<String>,
    pub first_clear_bonus_applied: bool,
}

/// Authoritative battle session record stored in `battle_sessions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BattleSession {
    pub session_id: String,
    pub user_id: String,
    pub stage_id: String,
    pub preset_id: String,
    pub status: BattleStatus,
    pub input_contract: CombatInputContract,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_contract: Option<CombatOutputContract>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewards_granted: Option<BattleRewardGrant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation_notes: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::models::account::AuthProvider;
    use crate::models::gear::{GearRarity, GearSlot};

    #[test]
    fn required_enums_serialize_as_snake_case() {
        let verbs = [
            (CombatVerb::Strike, "\"strike\""),
            (CombatVerb::Shoot, "\"shoot\""),
            (CombatVerb::Hack, "\"hack\""),
            (CombatVerb::Stealth, "\"stealth\""),
            (CombatVerb::Dash, "\"dash\""),
            (CombatVerb::Guard, "\"guard\""),
            (CombatVerb::Ultimate, "\"ultimate\""),
        ];
        for (variant, expected) in verbs {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }

        let slots = [
            (GearSlot::PrimaryWeapon, "\"primary_weapon\""),
            (GearSlot::SecondaryWeapon, "\"secondary_weapon\""),
            (GearSlot::Cyberware, "\"cyberware\""),
            (GearSlot::ArmorRig, "\"armor_rig\""),
            (GearSlot::Optics, "\"optics\""),
            (GearSlot::TacticalChip, "\"tactical_chip\""),
        ];
        for (variant, expected) in slots {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }

        let rarities = [
            (GearRarity::Standard, "\"standard\""),
            (GearRarity::Prototype, "\"prototype\""),
            (GearRarity::Military, "\"military\""),
            (GearRarity::Syndicate, "\"syndicate\""),
            (GearRarity::VoidTech, "\"void_tech\""),
        ];
        for (variant, expected) in rarities {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }

        let providers = [
            (AuthProvider::Guest, "\"guest\""),
            (AuthProvider::Email, "\"email\""),
            (AuthProvider::GooglePlay, "\"google_play\""),
            (AuthProvider::Apple, "\"apple\""),
            (AuthProvider::Steam, "\"steam\""),
            (AuthProvider::Epic, "\"epic\""),
        ];
        for (variant, expected) in providers {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    #[test]
    fn combat_contracts_round_trip_json() {
        let issued_at = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let expires_at = Utc.with_ymd_and_hms(2026, 12, 17, 9, 30, 0).unwrap();

        let input = CombatInputContract {
            contract_version: "1.0.0".to_string(),
            session_id: "sess-001".to_string(),
            user_id: "usr-001".to_string(),
            stage_id: "ch1_s01".to_string(),
            difficulty: StageDifficulty::Tactical,
            rng_seed: 424242,
            turn_limit: 12,
            map_id: "neo_shinjuku_alley".to_string(),
            player_squad: vec![CombatantSnapshot {
                unit_id: "p1".to_string(),
                operative_id: "op_hero".to_string(),
                codename: "Kuro".to_string(),
                team: CombatTeam::Player,
                role: OperativeRole::Assassin,
                level: 10,
                spawn_coord: GridCoord { x: 1, y: 2 },
                stats: StatBlock {
                    max_hp: 1200,
                    attack: 240,
                    defense: 110,
                    speed: 135,
                    crit_rate: 0.25,
                    crit_damage: 1.75,
                    evasion: 0.15,
                    accuracy: 0.95,
                    stealth: 40,
                    cyber_power: 160,
                    max_energy: 100,
                },
                available_verbs: vec![
                    CombatVerb::Strike,
                    CombatVerb::Dash,
                    CombatVerb::Stealth,
                    CombatVerb::Ultimate,
                ],
                equipped_gear_templates: vec!["katana_mk2".to_string()],
                active_passive_ids: vec!["shadow_protocol".to_string()],
            }],
            enemy_wave_units: vec![],
            environment_modifiers: vec![],
            issued_at,
            expires_at,
        };

        let input_json = serde_json::to_string(&input).unwrap();
        let decoded_input: CombatInputContract = serde_json::from_str(&input_json).unwrap();
        assert_eq!(decoded_input.session_id, "sess-001");
        assert_eq!(decoded_input.rng_seed, 424242);

        let output = CombatOutputContract {
            contract_version: "1.0.0".to_string(),
            session_id: "sess-001".to_string(),
            user_id: "usr-001".to_string(),
            stage_id: "ch1_s01".to_string(),
            outcome: BattleOutcome::Victory,
            turns_elapsed: 5,
            duration_secs: 184,
            rng_seed: 424242,
            action_log: vec![CombatActionRecord {
                turn_number: 1,
                action_index: 0,
                actor_unit_id: "p1".to_string(),
                verb: CombatVerb::Strike,
                target_unit_ids: vec!["e1".to_string()],
                target_coord: Some(GridCoord { x: 2, y: 2 }),
                skill_id: None,
                damage_dealt: 320,
                healing_done: 0,
                energy_spent: 20,
                is_crit: true,
                applied_status_ids: vec!["bleed".to_string()],
            }],
            unit_final_states: vec![UnitFinalState {
                unit_id: "p1".to_string(),
                remaining_hp: 980,
                remaining_energy: 60,
                is_downed: false,
                total_damage_dealt: 1450,
                total_damage_taken: 220,
                kills: 2,
            }],
            objectives: StageStarObjectives {
                cleared: true,
                no_operative_downed: true,
                within_turn_limit: true,
            },
            client_checksum: "sha256:abcdef".to_string(),
            submitted_at: expires_at,
        };

        let output_json = serde_json::to_string(&output).unwrap();
        let decoded_output: CombatOutputContract = serde_json::from_str(&output_json).unwrap();
        assert_eq!(decoded_output.outcome, BattleOutcome::Victory);
        assert_eq!(decoded_output.action_log.len(), 1);
    }

    #[test]
    fn battle_session_round_trip_pending_and_completed() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let expires = Utc.with_ymd_and_hms(2026, 12, 17, 9, 30, 0).unwrap();

        let input = CombatInputContract {
            contract_version: "1.0.0".to_string(),
            session_id: "sess-999".to_string(),
            user_id: "usr-001".to_string(),
            stage_id: "ch1_s01".to_string(),
            difficulty: StageDifficulty::Nightmare,
            rng_seed: 777,
            turn_limit: 10,
            map_id: "kurogane_roof".to_string(),
            player_squad: vec![],
            enemy_wave_units: vec![],
            environment_modifiers: vec![CombatModifier {
                modifier_id: "acid_rain".to_string(),
                name: "Acid Rain".to_string(),
                description: "Reduces accuracy by 10%".to_string(),
                parameters: BTreeMap::from([("accuracy_delta".to_string(), -0.10)]),
            }],
            issued_at: now,
            expires_at: expires,
        };

        let mut session = BattleSession {
            session_id: "sess-999".to_string(),
            user_id: "usr-001".to_string(),
            stage_id: "ch1_s01".to_string(),
            preset_id: "preset_alpha".to_string(),
            status: BattleStatus::Pending,
            input_contract: input,
            output_contract: None,
            rewards_granted: None,
            validation_notes: None,
            created_at: now,
            updated_at: now,
            completed_at: None,
        };

        let pending_doc = mongodb::bson::to_document(&session).unwrap();
        assert!(!pending_doc.contains_key("output_contract"));
        assert!(!pending_doc.contains_key("rewards_granted"));

        session.status = BattleStatus::Victory;
        session.rewards_granted = Some(BattleRewardGrant {
            credits: 2500,
            cyber_cores: 30,
            account_xp: 450,
            operative_xp: 600,
            dropped_gear_instance_ids: vec!["gear_drop_1".to_string()],
            first_clear_bonus_applied: true,
        });
        session.completed_at = Some(expires);

        let completed_doc = mongodb::bson::to_document(&session).unwrap();
        let decoded: BattleSession = mongodb::bson::from_document(completed_doc).unwrap();
        assert_eq!(decoded.status, BattleStatus::Victory);
        assert_eq!(decoded.rewards_granted.unwrap().credits, 2500);
    }
}
