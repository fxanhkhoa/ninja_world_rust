use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Six equipment slots available on each operative and custom hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GearSlot {
    PrimaryWeapon,
    SecondaryWeapon,
    Cyberware,
    ArmorRig,
    Optics,
    TacticalChip,
}

/// Five progression tiers for cyber-gear and operative rarities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GearRarity {
    Standard,
    Prototype,
    Military,
    Syndicate,
    VoidTech,
}

/// Tactical combat attributes rolled on gear primary stats and substats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatType {
    MaxHp,
    Attack,
    Defense,
    Speed,
    CritRate,
    CritDamage,
    Evasion,
    Accuracy,
    Stealth,
    CyberPower,
    ArmorPenetration,
    StatusResist,
}

/// Single stat roll attached to a piece of cyber-gear.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GearStatRoll {
    pub stat: StatType,
    pub flat_value: f32,
    pub percent_bonus: f32,
}

/// Player-owned equipment item stored in `cyber_gear_instances`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CyberGearInstance {
    pub gear_instance_id: String,
    pub user_id: String,
    pub template_id: String,
    pub display_name: String,
    pub slot: GearSlot,
    pub rarity: GearRarity,
    pub level: u32,
    pub max_level: u32,
    pub enhancement_xp: u64,
    pub primary_stat: GearStatRoll,
    #[serde(default)]
    pub sub_stats: Vec<GearStatRoll>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_bonus_id: Option<String>,
    /// `None` when the item is in inventory; `Some(operative_id)` when equipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_operative_id: Option<String>,
    pub locked: bool,
    pub acquired_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use chrono::TimeZone;

    use super::*;

    #[test]
    fn gear_instance_round_trip_and_optional_owner_omission() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let mut gear = CyberGearInstance {
            gear_instance_id: "gear_001".to_string(),
            user_id: "usr_001".to_string(),
            template_id: "monomolecular_katana".to_string(),
            display_name: "Kuro-Edge Mk.IV".to_string(),
            slot: GearSlot::PrimaryWeapon,
            rarity: GearRarity::VoidTech,
            level: 12,
            max_level: 20,
            enhancement_xp: 3400,
            primary_stat: GearStatRoll {
                stat: StatType::Attack,
                flat_value: 185.0,
                percent_bonus: 0.12,
            },
            sub_stats: vec![GearStatRoll {
                stat: StatType::CritRate,
                flat_value: 0.0,
                percent_bonus: 0.08,
            }],
            set_bonus_id: Some("void_assassin".to_string()),
            owner_operative_id: None,
            locked: true,
            acquired_at: now,
            updated_at: now,
        };

        let unequipped_json = serde_json::to_value(&gear).unwrap();
        assert!(unequipped_json.get("owner_operative_id").is_none());
        assert_eq!(unequipped_json["slot"], "primary_weapon");
        assert_eq!(unequipped_json["rarity"], "void_tech");

        gear.owner_operative_id = Some("op_hero".to_string());
        let bson_doc = mongodb::bson::to_document(&gear).unwrap();
        let decoded: CyberGearInstance = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(decoded.owner_operative_id.as_deref(), Some("op_hero"));
        assert_eq!(decoded.sub_stats.len(), 1);
    }

    #[test]
    fn gear_slot_btreemap_orders_deterministically_as_snake_case() {
        let mut equipped = BTreeMap::new();
        equipped.insert(GearSlot::TacticalChip, "g_chip".to_string());
        equipped.insert(GearSlot::PrimaryWeapon, "g_wep".to_string());
        equipped.insert(GearSlot::Cyberware, "g_cyber".to_string());

        let json_val = serde_json::to_value(&equipped).unwrap();
        let obj = json_val.as_object().unwrap();
        assert_eq!(obj["primary_weapon"], "g_wep");
        assert_eq!(obj["cyberware"], "g_cyber");
        assert_eq!(obj["tactical_chip"], "g_chip");
    }
}
