use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::account::BattlePrefs;
use super::hero::{CustomSkillLoadout, OperativeArchetype};
use super::squad::FormationPosition;

/// Seven canonical tactical combat verbs shared with UE 5.8 (`INPUT_CONTRACT.JSON` / `OUTPUT_CONTRACT.JSON`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CombatVerb {
    Strike,
    Displace,
    Trigger,
    Chain,
    Stealth,
    Craft,
    Execute,
}

/// Authoritative lifecycle status of a battle session in `battle_sessions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BattleStatus {
    Active,
    Completed,
    Abandoned,
    Expired,
    Rejected,
}

/// Reported conclusion of a tactical battle in `OUTPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    Victory,
    Defeat,
    Retreat,
}

/// Pre-compiled combatant payload exported in `INPUT_CONTRACT.JSON` (`team_abcd` / `enemy_efgh`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompiledOperativePayload {
    pub slot_label: String,
    pub operative_id: String,
    pub display_name: String,
    pub archetype: OperativeArchetype,
    pub level: u32,
    pub rank_stars: u8,
    pub final_hp: i32,
    pub final_atk: i32,
    pub final_def: i32,
    pub final_spd: i32,
    pub crit_rate: f32,
    pub crit_damage: f32,
    pub penetration: f32,
    pub chain_trigger_dmg_bonus: f32,
    pub starting_energy: i32,
    pub spawn_position: FormationPosition,
    #[serde(default)]
    pub available_verbs: Vec<CombatVerb>,
    #[serde(default)]
    pub equipped_triggers: Vec<String>,
    #[serde(default)]
    pub active_set_bonuses: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_skill_loadout: Option<CustomSkillLoadout>,
}

/// Server-issued deterministic encounter contract sent to the UE 5.8 client (GDD Slide 10: `INPUT_CONTRACT.JSON`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CombatInputContract {
    pub contract_version: String,
    pub stage_id: String,
    pub team_abcd: Vec<CompiledOperativePayload>,
    pub enemy_efgh: Vec<CompiledOperativePayload>,
    pub battle_prefs: BattlePrefs,
    pub expected_seed_salt: String,
    pub issued_at: DateTime<Utc>,
}

/// Outcome summary reported in `OUTPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OutcomeEvaluation {
    pub status: OutcomeStatus,
    pub stars_earned: u8,
}

/// Match-wide performance telemetry reported in `OUTPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PerformanceTelemetry {
    pub max_combo_chain: u32,
    pub turns_taken: u32,
    pub unbroken_rhythm_bonus: bool,
    pub surviving_operatives: u8,
}

/// Per-operative combat analytics reported in `OUTPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OperativeCombatAnalytics {
    pub operative_id: String,
    pub display_name: String,
    pub damage_dealt: i64,
    pub triggers_ignited: u32,
    pub synergy_chains: u32,
    pub ultimates_cast: u32,
    #[serde(default)]
    #[schema(value_type = BTreeMap<String, u32>)]
    pub verbs_used: BTreeMap<CombatVerb, u32>,
}

/// Client-submitted encounter result validated by the authoritative backend (GDD Slide 10: `OUTPUT_CONTRACT.JSON`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CombatOutputContract {
    pub contract_version: String,
    pub outcome_evaluation: OutcomeEvaluation,
    pub performance_telemetry: PerformanceTelemetry,
    #[serde(default)]
    pub combat_analytics: Vec<OperativeCombatAnalytics>,
    pub replay_seed: String,
}

/// Server-granted loot entry awarded upon verified battle completion.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LootReward {
    pub reward_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    pub display_name: String,
    pub quantity: i64,
}

/// Authoritative battle session record stored in `battle_sessions`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct BattleSession {
    pub session_id: String,
    pub user_id: String,
    pub stage_id: String,
    pub preset_id: String,
    pub status: BattleStatus,
    pub expected_seed_salt: String,
    pub input_contract: CombatInputContract,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_contract: Option<CombatOutputContract>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewards_granted: Option<Vec<LootReward>>,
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
            (CombatVerb::Displace, "\"displace\""),
            (CombatVerb::Trigger, "\"trigger\""),
            (CombatVerb::Chain, "\"chain\""),
            (CombatVerb::Stealth, "\"stealth\""),
            (CombatVerb::Craft, "\"craft\""),
            (CombatVerb::Execute, "\"execute\""),
        ];
        for (variant, expected) in verbs {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }

        let slots = [
            (GearSlot::PlasmaBlade, "\"plasma_blade\""),
            (GearSlot::StealthRig, "\"stealth_rig\""),
            (GearSlot::NeuralVisor, "\"neural_visor\""),
            (GearSlot::ThrusterBoots, "\"thruster_boots\""),
            (GearSlot::CyberImplant, "\"cyber_implant\""),
            (GearSlot::ProtocolCore, "\"protocol_core\""),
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
            (AuthProvider::GooglePlay, "\"google_play\""),
            (AuthProvider::Apple, "\"apple\""),
            (AuthProvider::Steam, "\"steam\""),
            (AuthProvider::Epic, "\"epic\""),
        ];
        for (variant, expected) in providers {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected);
        }
    }

    fn sample_input_contract(now: DateTime<Utc>) -> CombatInputContract {
        CombatInputContract {
            contract_version: "1.0.0".to_string(),
            stage_id: "sector_01_stage_1.3".to_string(),
            team_abcd: vec![CompiledOperativePayload {
                slot_label: "A".to_string(),
                operative_id: "raiden".to_string(),
                display_name: "KAGE-01 // RAIDEN".to_string(),
                archetype: OperativeArchetype::Starter,
                level: 24,
                rank_stars: 5,
                final_hp: 380,
                final_atk: 92,
                final_def: 70,
                final_spd: 102,
                crit_rate: 0.28,
                crit_damage: 1.85,
                penetration: 0.15,
                chain_trigger_dmg_bonus: 0.20,
                starting_energy: 50,
                spawn_position: FormationPosition {
                    x: 1,
                    y: 2,
                    turn_priority: 1,
                },
                available_verbs: vec![
                    CombatVerb::Strike,
                    CombatVerb::Displace,
                    CombatVerb::Trigger,
                    CombatVerb::Chain,
                    CombatVerb::Stealth,
                    CombatVerb::Craft,
                    CombatVerb::Execute,
                ],
                equipped_triggers: vec!["proto_ignite_displace".to_string()],
                active_set_bonuses: vec!["ghost_protocol_2pc".to_string()],
                custom_skill_loadout: None,
            }],
            enemy_efgh: vec![CompiledOperativePayload {
                slot_label: "E".to_string(),
                operative_id: "kurogane_enforcer".to_string(),
                display_name: "Kurogane Enforcer".to_string(),
                archetype: OperativeArchetype::HeavySentinel,
                level: 22,
                rank_stars: 3,
                final_hp: 450,
                final_atk: 65,
                final_def: 85,
                final_spd: 74,
                crit_rate: 0.10,
                crit_damage: 1.50,
                penetration: 0.05,
                chain_trigger_dmg_bonus: 0.0,
                starting_energy: 25,
                spawn_position: FormationPosition {
                    x: 5,
                    y: 2,
                    turn_priority: 2,
                },
                available_verbs: vec![CombatVerb::Strike, CombatVerb::Execute],
                equipped_triggers: vec![],
                active_set_bonuses: vec![],
                custom_skill_loadout: None,
            }],
            battle_prefs: BattlePrefs {
                speed: 2,
                auto_chain: true,
                ult_cam_anim: false,
            },
            expected_seed_salt: "0xdeadbeef01".to_string(),
            issued_at: now,
        }
    }

    #[test]
    fn combat_contracts_round_trip_json() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let input = sample_input_contract(now);

        let input_val = serde_json::to_value(&input).unwrap();
        assert_eq!(input_val["stage_id"], "sector_01_stage_1.3");
        assert_eq!(input_val["team_abcd"][0]["slot_label"], "A");
        assert_eq!(input_val["enemy_efgh"][0]["slot_label"], "E");
        assert_eq!(input_val["battle_prefs"]["speed"], 2);

        let decoded_input: CombatInputContract = serde_json::from_value(input_val).unwrap();
        assert_eq!(decoded_input.team_abcd.len(), 1);
        assert_eq!(decoded_input.enemy_efgh.len(), 1);

        let output = CombatOutputContract {
            contract_version: "1.0.0".to_string(),
            outcome_evaluation: OutcomeEvaluation {
                status: OutcomeStatus::Victory,
                stars_earned: 3,
            },
            performance_telemetry: PerformanceTelemetry {
                max_combo_chain: 12,
                turns_taken: 5,
                unbroken_rhythm_bonus: true,
                surviving_operatives: 4,
            },
            combat_analytics: vec![OperativeCombatAnalytics {
                operative_id: "raiden".to_string(),
                display_name: "KAGE-01 // RAIDEN".to_string(),
                damage_dealt: 2450,
                triggers_ignited: 4,
                synergy_chains: 3,
                ultimates_cast: 1,
                verbs_used: BTreeMap::from([(CombatVerb::Strike, 4), (CombatVerb::Execute, 1)]),
            }],
            replay_seed: "0xdeadbeef01_run".to_string(),
        };

        let output_val = serde_json::to_value(&output).unwrap();
        assert_eq!(output_val["outcome_evaluation"]["status"], "victory");
        assert_eq!(output_val["outcome_evaluation"]["stars_earned"], 3);
        assert_eq!(output_val["performance_telemetry"]["max_combo_chain"], 12);
        assert_eq!(output_val["replay_seed"], "0xdeadbeef01_run");

        let decoded_output: CombatOutputContract = serde_json::from_value(output_val).unwrap();
        assert_eq!(decoded_output.combat_analytics.len(), 1);
        assert_eq!(
            decoded_output.combat_analytics[0]
                .verbs_used
                .get(&CombatVerb::Execute),
            Some(&1)
        );
    }

    #[test]
    fn battle_session_round_trip_active_and_completed() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let completed = Utc.with_ymd_and_hms(2026, 12, 18, 9, 4, 0).unwrap();

        let mut session = BattleSession {
            session_id: "sess-999".to_string(),
            user_id: "usr-001".to_string(),
            stage_id: "sector_01_stage_1.3".to_string(),
            preset_id: "preset_campaign".to_string(),
            status: BattleStatus::Active,
            expected_seed_salt: "0xdeadbeef01".to_string(),
            input_contract: sample_input_contract(now),
            output_contract: None,
            rewards_granted: None,
            created_at: now,
            updated_at: now,
            completed_at: None,
        };

        let active_doc = mongodb::bson::to_document(&session).unwrap();
        assert!(!active_doc.contains_key("output_contract"));
        assert!(!active_doc.contains_key("rewards_granted"));

        session.status = BattleStatus::Completed;
        session.output_contract = Some(CombatOutputContract {
            contract_version: "1.0.0".to_string(),
            outcome_evaluation: OutcomeEvaluation {
                status: OutcomeStatus::Victory,
                stars_earned: 3,
            },
            performance_telemetry: PerformanceTelemetry {
                max_combo_chain: 9,
                turns_taken: 4,
                unbroken_rhythm_bonus: true,
                surviving_operatives: 4,
            },
            combat_analytics: vec![],
            replay_seed: "0xdeadbeef01_run".to_string(),
        });
        session.rewards_granted = Some(vec![LootReward {
            reward_type: "credits".to_string(),
            item_id: None,
            display_name: "Credits".to_string(),
            quantity: 2500,
        }]);
        session.completed_at = Some(completed);

        let completed_doc = mongodb::bson::to_document(&session).unwrap();
        let decoded: BattleSession = mongodb::bson::from_document(completed_doc).unwrap();
        assert_eq!(decoded.status, BattleStatus::Completed);
        assert_eq!(decoded.rewards_granted.unwrap()[0].quantity, 2500);
    }
}
