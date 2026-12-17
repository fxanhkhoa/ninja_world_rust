use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::gear::{GearRarity, GearSlot};

/// Tactical combat archetype for operatives and the custom hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperativeRole {
    Assassin,
    Vanguard,
    Netrunner,
    Marksman,
    Support,
    Saboteur,
}

/// Faction or syndicate allegiance in Ninja World.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClanAffiliation {
    Kurogane,
    NeonLotus,
    ZeroSignal,
    IronViper,
    Ronin,
}

/// Core combat attribute block shared by profiles, operatives, and combat snapshots.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatBlock {
    pub max_hp: i32,
    pub attack: i32,
    pub defense: i32,
    pub speed: i32,
    pub crit_rate: f32,
    pub crit_damage: f32,
    pub evasion: f32,
    pub accuracy: f32,
    pub stealth: i32,
    pub cyber_power: i32,
    pub max_energy: i32,
}

/// Visual customization parameters replicated to the UE 5.8 character assembly pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeroAppearance {
    pub body_preset_id: String,
    pub head_preset_id: String,
    pub hair_style_id: String,
    pub visor_id: String,
    pub cloak_id: String,
    pub primary_color_hex: String,
    pub accent_emissive_hex: String,
    pub voice_pack_id: String,
}

/// Player's customizable protagonist stored in `custom_hero_profiles`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomHeroProfile {
    pub user_id: String,
    pub hero_name: String,
    pub title: String,
    pub clan: ClanAffiliation,
    pub role: OperativeRole,
    pub appearance: HeroAppearance,
    pub level: u32,
    pub xp: u64,
    pub skill_points_available: u32,
    #[serde(default)]
    pub unlocked_talent_ids: Vec<String>,
    #[serde(default)]
    pub equipped_gear_ids: BTreeMap<GearSlot, String>,
    pub base_stats: StatBlock,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Recruited operative instance stored in `operative_instances`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperativeInstance {
    pub user_id: String,
    pub operative_id: String,
    pub template_id: String,
    pub codename: String,
    pub role: OperativeRole,
    pub clan: ClanAffiliation,
    pub rarity: GearRarity,
    pub star_rank: u8,
    pub level: u32,
    pub xp: u64,
    pub ascension_rank: u8,
    pub affinity_level: u32,
    pub is_custom_hero: bool,
    #[serde(default)]
    pub skill_levels: BTreeMap<String, u32>,
    #[serde(default)]
    pub equipped_gear_ids: BTreeMap<GearSlot, String>,
    pub base_stats: StatBlock,
    pub recruited_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn sample_stats() -> StatBlock {
        StatBlock {
            max_hp: 1500,
            attack: 260,
            defense: 120,
            speed: 140,
            crit_rate: 0.22,
            crit_damage: 1.8,
            evasion: 0.14,
            accuracy: 0.96,
            stealth: 55,
            cyber_power: 180,
            max_energy: 100,
        }
    }

    #[test]
    fn custom_hero_and_operative_round_trip_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let mut equipped = BTreeMap::new();
        equipped.insert(GearSlot::PrimaryWeapon, "gear_001".to_string());
        equipped.insert(GearSlot::Optics, "gear_002".to_string());

        let hero = CustomHeroProfile {
            user_id: "usr_001".to_string(),
            hero_name: "Raiden-09".to_string(),
            title: "Ghost of Shinjuku".to_string(),
            clan: ClanAffiliation::ZeroSignal,
            role: OperativeRole::Netrunner,
            appearance: HeroAppearance {
                body_preset_id: "body_slim_02".to_string(),
                head_preset_id: "head_04".to_string(),
                hair_style_id: "hair_cyber_07".to_string(),
                visor_id: "visor_neon_red".to_string(),
                cloak_id: "cloak_holo_01".to_string(),
                primary_color_hex: "#10141C".to_string(),
                accent_emissive_hex: "#00F5D4".to_string(),
                voice_pack_id: "voice_en_01".to_string(),
            },
            level: 15,
            xp: 64_000,
            skill_points_available: 3,
            unlocked_talent_ids: vec!["emp_overload".to_string()],
            equipped_gear_ids: equipped.clone(),
            base_stats: sample_stats(),
            created_at: now,
            updated_at: now,
        };

        let hero_json = serde_json::to_string(&hero).unwrap();
        let decoded_hero: CustomHeroProfile = serde_json::from_str(&hero_json).unwrap();
        assert_eq!(decoded_hero.clan, ClanAffiliation::ZeroSignal);
        assert_eq!(decoded_hero.role, OperativeRole::Netrunner);
        assert_eq!(
            decoded_hero.equipped_gear_ids.get(&GearSlot::Optics).map(String::as_str),
            Some("gear_002")
        );

        let hero_doc = mongodb::bson::to_document(&hero).unwrap();
        let decoded_hero_bson: CustomHeroProfile = mongodb::bson::from_document(hero_doc).unwrap();
        assert_eq!(decoded_hero_bson.hero_name, "Raiden-09");

        let mut skill_levels = BTreeMap::new();
        skill_levels.insert("neural_breach".to_string(), 4);
        let operative = OperativeInstance {
            user_id: "usr_001".to_string(),
            operative_id: "op_viper_01".to_string(),
            template_id: "tpl_iron_viper_sniper".to_string(),
            codename: "Vesper".to_string(),
            role: OperativeRole::Marksman,
            clan: ClanAffiliation::IronViper,
            rarity: GearRarity::Syndicate,
            star_rank: 5,
            level: 20,
            xp: 120_000,
            ascension_rank: 2,
            affinity_level: 7,
            is_custom_hero: false,
            skill_levels,
            equipped_gear_ids: equipped,
            base_stats: sample_stats(),
            recruited_at: now,
            updated_at: now,
        };

        let op_doc = mongodb::bson::to_document(&operative).unwrap();
        let decoded_op: OperativeInstance = mongodb::bson::from_document(op_doc).unwrap();
        assert_eq!(decoded_op.codename, "Vesper");
        assert_eq!(decoded_op.rarity, GearRarity::Syndicate);
        assert_eq!(decoded_op.skill_levels.get("neural_breach"), Some(&4));
    }
}
