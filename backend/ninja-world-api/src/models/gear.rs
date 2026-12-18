use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Canonical Cyber-Gear set identifiers for 2pc / 4pc set bonuses.
pub mod gear_sets {
    pub const GHOST_PROTOCOL: &str = "ghost_protocol";
    pub const CASCADE_MATRIX: &str = "cascade_matrix";
}

/// Six dedicated Cyber-Gear equipment slots per operative (GDD Slide 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GearSlot {
    PlasmaBlade,
    StealthRig,
    NeuralVisor,
    ThrusterBoots,
    CyberImplant,
    ProtocolCore,
}

impl GearSlot {
    pub const ALL: [Self; 6] = [
        Self::PlasmaBlade,
        Self::StealthRig,
        Self::NeuralVisor,
        Self::ThrusterBoots,
        Self::CyberImplant,
        Self::ProtocolCore,
    ];

    /// Deterministic index into `gear_ids: [Option<String>; 6]`.
    pub const fn as_index(self) -> usize {
        match self {
            Self::PlasmaBlade => 0,
            Self::StealthRig => 1,
            Self::NeuralVisor => 2,
            Self::ThrusterBoots => 3,
            Self::CyberImplant => 4,
            Self::ProtocolCore => 5,
        }
    }
}

/// Five progression tiers for Cyber-Gear and operative rarities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GearRarity {
    Standard,
    Prototype,
    Military,
    Syndicate,
    VoidTech,
}

/// Combat attributes rolled on Cyber-Gear main stats and procedural sub-stats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatType {
    Hp,
    HpPercent,
    Atk,
    AtkPercent,
    Def,
    DefPercent,
    Spd,
    CritRate,
    CritDamage,
    EnergyGain,
    Penetration,
    ChainTriggerDmg,
}

/// Single procedural sub-stat roll attached to a Cyber-Gear item (up to 4 rolls).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GearSubStat {
    pub stat_type: StatType,
    pub value: f32,
}

/// Player-owned Cyber-Gear instance stored in `cyber_gear_instances`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CyberGearInstance {
    pub gear_id: String,
    pub user_id: String,
    pub display_name: String,
    pub slot: GearSlot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_id: Option<String>,
    pub rarity: GearRarity,
    /// Enhancement level `+1` to `+15` with sub-stat milestones at `+3/+6/+9/+12/+15`.
    pub enhance_level: u8,
    pub main_stat_type: StatType,
    pub main_stat_value: f32,
    #[serde(default)]
    pub sub_stats: Vec<GearSubStat>,
    /// `None` when unequipped in inventory; `Some(operative_id)` when equipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_operative_id: Option<String>,
    pub is_locked: bool,
    pub is_favorite: bool,
    pub acquired_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Forging recipe for crafting high-tier Cyber-Gear using Blueprints and Trigger Chips.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GearForgeRecipe {
    pub recipe_id: String,
    pub display_name: String,
    pub slot: GearSlot,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_id: Option<String>,
    pub min_rarity: GearRarity,
    pub blueprint_cost: i64,
    pub trigger_chip_cost: i64,
    pub credit_cost: i64,
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashSet};

    use chrono::TimeZone;

    use super::*;

    #[test]
    fn gear_slots_serialize_as_gdd_snake_case_and_map_uniquely_to_indices() {
        let expected = [
            (GearSlot::PlasmaBlade, "\"plasma_blade\"", 0),
            (GearSlot::StealthRig, "\"stealth_rig\"", 1),
            (GearSlot::NeuralVisor, "\"neural_visor\"", 2),
            (GearSlot::ThrusterBoots, "\"thruster_boots\"", 3),
            (GearSlot::CyberImplant, "\"cyber_implant\"", 4),
            (GearSlot::ProtocolCore, "\"protocol_core\"", 5),
        ];

        let mut seen_indices = HashSet::new();
        for (slot, json_str, idx) in expected {
            assert_eq!(serde_json::to_string(&slot).unwrap(), json_str);
            assert_eq!(slot.as_index(), idx);
            assert!(seen_indices.insert(idx));
        }
        assert_eq!(GearSlot::ALL.len(), 6);
    }

    #[test]
    fn gear_instance_and_recipe_round_trip_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let mut gear = CyberGearInstance {
            gear_id: "gear_001".to_string(),
            user_id: "usr_001".to_string(),
            display_name: "Ghost Katana Mk.XV".to_string(),
            slot: GearSlot::PlasmaBlade,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            rarity: GearRarity::VoidTech,
            enhance_level: 15,
            main_stat_type: StatType::Atk,
            main_stat_value: 240.0,
            sub_stats: vec![
                GearSubStat {
                    stat_type: StatType::CritRate,
                    value: 0.12,
                },
                GearSubStat {
                    stat_type: StatType::Penetration,
                    value: 0.18,
                },
            ],
            owner_operative_id: None,
            is_locked: true,
            is_favorite: true,
            acquired_at: now,
            updated_at: now,
        };

        let unequipped_json = serde_json::to_value(&gear).unwrap();
        assert!(unequipped_json.get("owner_operative_id").is_none());
        assert_eq!(unequipped_json["slot"], "plasma_blade");
        assert_eq!(unequipped_json["rarity"], "void_tech");
        assert_eq!(unequipped_json["set_id"], "ghost_protocol");
        assert_eq!(unequipped_json["enhance_level"], 15);

        gear.owner_operative_id = Some("raiden".to_string());
        let bson_doc = mongodb::bson::to_document(&gear).unwrap();
        let decoded: CyberGearInstance = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(decoded.owner_operative_id.as_deref(), Some("raiden"));
        assert_eq!(decoded.sub_stats.len(), 2);

        let recipe = GearForgeRecipe {
            recipe_id: "recipe_cascade_core".to_string(),
            display_name: "Cascade Protocol Core".to_string(),
            slot: GearSlot::ProtocolCore,
            set_id: Some(gear_sets::CASCADE_MATRIX.to_string()),
            min_rarity: GearRarity::Syndicate,
            blueprint_cost: 3,
            trigger_chip_cost: 12,
            credit_cost: 15_000,
        };
        let recipe_json = serde_json::to_string(&recipe).unwrap();
        let decoded_recipe: GearForgeRecipe = serde_json::from_str(&recipe_json).unwrap();
        assert_eq!(decoded_recipe.slot, GearSlot::ProtocolCore);
        assert_eq!(decoded_recipe.min_rarity, GearRarity::Syndicate);
    }

    #[test]
    fn gear_slot_btreemap_orders_deterministically_as_snake_case() {
        let mut equipped = BTreeMap::new();
        equipped.insert(GearSlot::ProtocolCore, "g_core".to_string());
        equipped.insert(GearSlot::PlasmaBlade, "g_blade".to_string());
        equipped.insert(GearSlot::NeuralVisor, "g_visor".to_string());

        let json_val = serde_json::to_value(&equipped).unwrap();
        let obj = json_val.as_object().unwrap();
        assert_eq!(obj["plasma_blade"], "g_blade");
        assert_eq!(obj["neural_visor"], "g_visor");
        assert_eq!(obj["protocol_core"], "g_core");
    }
}
