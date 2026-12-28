use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::combat_contract::CombatVerb;
use super::gear::{GearRarity, GearSlot};

/// Tactical combat archetype for operatives and KAGE-01 Raiden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OperativeArchetype {
    Starter,
    Infiltrator,
    TechHacker,
    HeavySentinel,
    Marksman,
    Support,
}

/// Core combat attribute block shared by custom hero profiles and combat stat compilation.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct StatBlock {
    pub max_hp: i32,
    pub atk: i32,
    pub def: i32,
    pub spd: i32,
    pub crit_rate: f32,
    pub crit_damage: f32,
    pub energy_gain: f32,
    pub penetration: f32,
    pub starting_energy: i32,
}

/// Customizable skill slots on KAGE-01 Raiden matching UE5 `ECombatMoveCategory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CustomSkillSlot {
    NormalStarter,
    Skill01Capture,
    Skill02Capture,
    Skill03Support,
    UltimateFinisher,
}

pub fn default_normal_starter_id() -> String {
    "kage_normal_plasma_slash".to_string()
}

pub fn default_skill_01_id() -> String {
    "kage_s01_arc_launcher".to_string()
}

pub fn default_skill_02_id() -> String {
    "kage_s02_vortex_spike".to_string()
}

pub fn default_skill_03_support_id() -> String {
    "kage_s03_tactical_overclock".to_string()
}

pub fn default_ultimate_id() -> String {
    "kage_ult_protocol_zero".to_string()
}

/// Player-built 5-slot skill loadout for the customizable Starter Hero (`raiden`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CustomSkillLoadout {
    #[serde(default = "default_normal_starter_id")]
    pub normal_starter_id: String,
    #[serde(default = "default_skill_01_id")]
    pub skill_01_id: String,
    #[serde(default = "default_skill_02_id")]
    pub skill_02_id: String,
    #[serde(default = "default_skill_03_support_id")]
    pub skill_03_support_id: String,
    #[serde(default = "default_ultimate_id")]
    pub ultimate_id: String,
}

impl Default for CustomSkillLoadout {
    fn default() -> Self {
        Self {
            normal_starter_id: default_normal_starter_id(),
            skill_01_id: default_skill_01_id(),
            skill_02_id: default_skill_02_id(),
            skill_03_support_id: default_skill_03_support_id(),
            ultimate_id: default_ultimate_id(),
        }
    }
}

/// Player's customizable protagonist (KAGE-01 Raiden) stored in `custom_hero_profiles`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CustomHeroProfile {
    pub user_id: String,
    pub operative_id: String,
    pub display_name: String,
    pub level: u32,
    pub xp: u64,
    pub cosmetic_shader_id: String,
    pub visor_style_id: String,
    pub plasma_blade_variant_id: String,
    #[serde(default)]
    pub unlocked_skill_nodes: Vec<String>,
    #[serde(default)]
    pub equipped_trigger_protocols: Vec<String>,
    #[serde(default)]
    pub starter_combo_sequence: Vec<CombatVerb>,
    #[serde(default)]
    pub custom_skill_loadout: CustomSkillLoadout,
    /// 6 Cyber-Gear slots indexed by [`GearSlot::as_index`].
    #[schema(value_type = Vec<Option<String>>, min_items = 6, max_items = 6)]
    pub gear_ids: [Option<String>; 6],
    pub base_stats: StatBlock,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl CustomHeroProfile {
    /// Returns the `gear_id` equipped in `slot`, if any.
    pub fn equipped_gear(&self, slot: GearSlot) -> Option<&str> {
        self.gear_ids[slot.as_index()].as_deref()
    }

    /// Equips or clears `gear_id` in `slot`.
    pub fn set_equipped_gear(&mut self, slot: GearSlot, gear_id: Option<String>) {
        self.gear_ids[slot.as_index()] = gear_id;
    }
}

/// Recruited companion operative stored in `operative_instances` (Reiko, Jinx, Xenon, etc.).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OperativeInstance {
    pub user_id: String,
    pub operative_id: String,
    pub display_name: String,
    pub archetype: OperativeArchetype,
    pub rarity: GearRarity,
    pub rank_stars: u8,
    pub level: u32,
    pub xp: u64,
    #[serde(default)]
    pub skill_levels: BTreeMap<String, u32>,
    /// 6 Cyber-Gear slots indexed by [`GearSlot::as_index`].
    #[schema(value_type = Vec<Option<String>>, min_items = 6, max_items = 6)]
    pub gear_ids: [Option<String>; 6],
    pub base_hp: i32,
    pub base_atk: i32,
    pub base_def: i32,
    pub base_spd: i32,
    pub reactive_trigger_verb: CombatVerb,
    pub reactive_trigger_desc: String,
    pub passive_synergy_desc: String,
    pub ultimate_name: String,
    pub recruited_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl OperativeInstance {
    /// Returns the `gear_id` equipped in `slot`, if any.
    pub fn equipped_gear(&self, slot: GearSlot) -> Option<&str> {
        self.gear_ids[slot.as_index()].as_deref()
    }

    /// Equips or clears `gear_id` in `slot`.
    pub fn set_equipped_gear(&mut self, slot: GearSlot, gear_id: Option<String>) {
        self.gear_ids[slot.as_index()] = gear_id;
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn sample_stats() -> StatBlock {
        StatBlock {
            max_hp: 380,
            atk: 46,
            def: 70,
            spd: 89,
            crit_rate: 0.15,
            crit_damage: 1.5,
            energy_gain: 1.0,
            penetration: 0.1,
            starting_energy: 50,
        }
    }

    #[test]
    fn custom_hero_and_operative_round_trip_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();

        let mut raiden = CustomHeroProfile {
            user_id: "usr_001".to_string(),
            operative_id: "raiden".to_string(),
            display_name: "KAGE-01 // RAIDEN".to_string(),
            level: 24,
            xp: 64_000,
            cosmetic_shader_id: "neon_cyan_matte".to_string(),
            visor_style_id: "visor_hud_v2".to_string(),
            plasma_blade_variant_id: "blade_void_edge".to_string(),
            unlocked_skill_nodes: vec!["node_shadow_step".to_string()],
            equipped_trigger_protocols: vec!["proto_ignite_displace".to_string()],
            starter_combo_sequence: vec![CombatVerb::Strike, CombatVerb::Displace],
            custom_skill_loadout: CustomSkillLoadout::default(),
            gear_ids: Default::default(),
            base_stats: sample_stats(),
            created_at: now,
            updated_at: now,
        };
        raiden.set_equipped_gear(GearSlot::PlasmaBlade, Some("gear_001".to_string()));
        raiden.set_equipped_gear(GearSlot::NeuralVisor, Some("gear_002".to_string()));
        assert_eq!(raiden.equipped_gear(GearSlot::PlasmaBlade), Some("gear_001"));
        assert_eq!(raiden.equipped_gear(GearSlot::NeuralVisor), Some("gear_002"));
        assert_eq!(raiden.equipped_gear(GearSlot::ProtocolCore), None);

        let hero_json = serde_json::to_string(&raiden).unwrap();
        let decoded_hero: CustomHeroProfile = serde_json::from_str(&hero_json).unwrap();
        assert_eq!(decoded_hero.operative_id, "raiden");
        assert_eq!(
            decoded_hero.starter_combo_sequence,
            vec![CombatVerb::Strike, CombatVerb::Displace]
        );
        assert_eq!(decoded_hero.equipped_gear(GearSlot::PlasmaBlade), Some("gear_001"));

        let hero_doc = mongodb::bson::to_document(&raiden).unwrap();
        let decoded_hero_bson: CustomHeroProfile = mongodb::bson::from_document(hero_doc).unwrap();
        assert_eq!(decoded_hero_bson.display_name, "KAGE-01 // RAIDEN");
        assert_eq!(
            decoded_hero_bson.custom_skill_loadout,
            CustomSkillLoadout::default()
        );

        // Verify backward compatibility when legacy doc omits `custom_skill_loadout`
        let mut legacy_json: serde_json::Value = serde_json::from_str(&hero_json).unwrap();
        legacy_json
            .as_object_mut()
            .unwrap()
            .remove("custom_skill_loadout");
        let legacy_decoded: CustomHeroProfile = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(
            legacy_decoded.custom_skill_loadout,
            CustomSkillLoadout::default()
        );

        let mut skill_levels = BTreeMap::new();
        skill_levels.insert("shuriken_burst".to_string(), 4);
        let mut reiko = OperativeInstance {
            user_id: "usr_001".to_string(),
            operative_id: "reiko".to_string(),
            display_name: "REIKO".to_string(),
            archetype: OperativeArchetype::Infiltrator,
            rarity: GearRarity::Syndicate,
            rank_stars: 5,
            level: 24,
            xp: 55_000,
            skill_levels,
            gear_ids: Default::default(),
            base_hp: 340,
            base_atk: 54,
            base_def: 48,
            base_spd: 98,
            reactive_trigger_verb: CombatVerb::Chain,
            reactive_trigger_desc: "Follows up when Raiden applies Displace".to_string(),
            passive_synergy_desc: "+12% Squad SPD when paired with Infiltrator or Starter".to_string(),
            ultimate_name: "Phantom Sever".to_string(),
            recruited_at: now,
            updated_at: now,
        };
        reiko.set_equipped_gear(GearSlot::StealthRig, Some("gear_003".to_string()));
        assert_eq!(reiko.equipped_gear(GearSlot::StealthRig), Some("gear_003"));

        let op_json = serde_json::to_value(&reiko).unwrap();
        assert_eq!(op_json["archetype"], "infiltrator");
        assert_eq!(op_json["reactive_trigger_verb"], "chain");

        let op_doc = mongodb::bson::to_document(&reiko).unwrap();
        let decoded_op: OperativeInstance = mongodb::bson::from_document(op_doc).unwrap();
        assert_eq!(decoded_op.display_name, "REIKO");
        assert_eq!(decoded_op.rarity, GearRarity::Syndicate);
        assert_eq!(decoded_op.skill_levels.get("shuriken_burst"), Some(&4));
    }
}
