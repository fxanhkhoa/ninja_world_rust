use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::models::{
    CombatVerb, CustomSkillSlot, GearRarity, OperativeArchetype, OperativeInstance,
};

/// Static definition of a curated skill module selectable in the Starter Hero's Skill Builder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillModuleDef {
    pub module_id: &'static str,
    pub slot: CustomSkillSlot,
    pub display_name: &'static str,
    pub description: &'static str,
    pub verb: CombatVerb,
    pub capture_tags: &'static [&'static str],
    pub resulting_tag: &'static str,
    pub base_damage: f32,
    pub primary_param: f32,
    pub secondary_param: f32,
    pub anim_key: &'static str,
    pub approach_style: &'static str,
}

/// Curated 5-slot Skill Module Library for the customizable Starter Hero (`raiden`).
pub const RAIDEN_SKILL_MODULES: &[SkillModuleDef] = &[
    // --- Normal Starter (4 options, zero capture) ---
    SkillModuleDef {
        module_id: "kage_normal_plasma_slash",
        slot: CustomSkillSlot::NormalStarter,
        display_name: "Plasma Edge Slash",
        description: "Heavy opening slash that leaves the target Off-Balance for launcher intercepts.",
        verb: CombatVerb::Strike,
        capture_tags: &[],
        resulting_tag: "State.Combat.Stagger.OffBalance",
        base_damage: 58.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "punch_haymaker",
        approach_style: "ground_dash",
    },
    SkillModuleDef {
        module_id: "kage_normal_shadow_sweep",
        slot: CustomSkillSlot::NormalStarter,
        display_name: "Shadow Low Cut",
        description: "Blink step low sweep inflicting Hamstring Trip to set up Wall Kick or Velocity Cannon.",
        verb: CombatVerb::Strike,
        capture_tags: &[],
        resulting_tag: "State.Combat.Trip.Hamstring",
        base_damage: 54.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "kick_low_sweep",
        approach_style: "shadow_blink",
    },
    SkillModuleDef {
        module_id: "kage_normal_kinetic_flurry",
        slot: CustomSkillSlot::NormalStarter,
        display_name: "Cyber Flurry",
        description: "Rapid multi-hit combo causing Torque Spin stagger for agile chains.",
        verb: CombatVerb::Displace,
        capture_tags: &[],
        resulting_tag: "State.Combat.Stagger.TorqueSpin",
        base_damage: 62.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "punch_flurry",
        approach_style: "ground_dash",
    },
    SkillModuleDef {
        module_id: "kage_normal_wire_snare",
        slot: CustomSkillSlot::NormalStarter,
        display_name: "Nanowire Snare",
        description: "Disrupting wire lash that inflicts Tethered stumble for knee-crush or echo follow-ups.",
        verb: CombatVerb::Displace,
        capture_tags: &[],
        resulting_tag: "State.Combat.Stumble.Tethered",
        base_damage: 52.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "kick_low_sweep",
        approach_style: "shadow_blink",
    },
    // --- Skill 01 Capture (4 options) ---
    SkillModuleDef {
        module_id: "kage_s01_arc_launcher",
        slot: CustomSkillSlot::Skill01Capture,
        display_name: "Arc Pulse Launcher",
        description: "Captures staggered or tethered foes and launches them into High Float.",
        verb: CombatVerb::Displace,
        capture_tags: &[
            "State.Combat.Stagger.OffBalance",
            "State.Combat.Stagger.TorqueSpin",
            "State.Combat.Stumble.Tethered",
            "State.Combat.Stagger.TempoDaze",
        ],
        resulting_tag: "State.Combat.Airborne.HighFloat",
        base_damage: 88.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "uppercut_launch",
        approach_style: "ground_dash",
    },
    SkillModuleDef {
        module_id: "kage_s01_rail_kick",
        slot: CustomSkillSlot::Skill01Capture,
        display_name: "Kinetic Wall Kick",
        description: "Captures tripped or off-balance targets and drives them into Wall Splat.",
        verb: CombatVerb::Displace,
        capture_tags: &[
            "State.Combat.Trip.Hamstring",
            "State.Combat.Stagger.OffBalance",
        ],
        resulting_tag: "State.Combat.Knockback.WallSplat",
        base_damage: 92.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "aerial_jump_kick",
        approach_style: "aerial_leap",
    },
    SkillModuleDef {
        module_id: "kage_s01_phase_suspend",
        slot: CustomSkillSlot::Skill01Capture,
        display_name: "Phase Echo Lift",
        description: "Captures stagger, spin, or juggle states into slow-motion Echo Suspend float.",
        verb: CombatVerb::Chain,
        capture_tags: &[
            "State.Combat.Stagger.OffBalance",
            "State.Combat.Stagger.TempoDaze",
            "State.Combat.Spin.Centrifugal",
            "State.Combat.Airborne.HighJuggle",
        ],
        resulting_tag: "State.Combat.Airborne.EchoSuspend",
        base_damage: 82.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "uppercut_launch",
        approach_style: "shadow_blink",
    },
    SkillModuleDef {
        module_id: "kage_s01_whiplash_reel",
        slot: CustomSkillSlot::Skill01Capture,
        display_name: "Tether Whiplash",
        description: "Captures Wall Splat or Centrifugal Spin and whips the enemy into Whiplash Bounce.",
        verb: CombatVerb::Trigger,
        capture_tags: &[
            "State.Combat.Knockback.WallSplat",
            "State.Combat.Spin.Centrifugal",
        ],
        resulting_tag: "State.Combat.Bounce.Whiplash",
        base_damage: 84.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "punch_flurry",
        approach_style: "shadow_blink",
    },
    // --- Skill 02 Capture (4 options) ---
    SkillModuleDef {
        module_id: "kage_s02_vortex_spike",
        slot: CustomSkillSlot::Skill02Capture,
        display_name: "Vortex Axe Spike",
        description: "Aerial finisher capturing airborne or rebound targets into OTG Spike bounce.",
        verb: CombatVerb::Execute,
        capture_tags: &[
            "State.Combat.Airborne.HighFloat",
            "State.Combat.Airborne.HighJuggle",
            "State.Combat.Airborne.EchoSuspend",
            "State.Combat.Bounce.PhaseRebound",
        ],
        resulting_tag: "State.Combat.Spike.OTG",
        base_damage: 112.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "aerial_axe_slam",
        approach_style: "aerial_leap",
    },
    SkillModuleDef {
        module_id: "kage_s02_phantom_crush",
        slot: CustomSkillSlot::Skill02Capture,
        display_name: "Phantom Knee Crush",
        description: "Captures staggered targets with a blink roundhouse causing Knee Crush pin.",
        verb: CombatVerb::Chain,
        capture_tags: &[
            "State.Combat.Stagger.OffBalance",
            "State.Combat.Stagger.TorqueSpin",
            "State.Combat.Stumble.Tethered",
            "State.Combat.Stagger.TempoDaze",
        ],
        resulting_tag: "State.Combat.Pin.KneeCrush",
        base_damage: 104.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "kick_roundhouse",
        approach_style: "shadow_blink",
    },
    SkillModuleDef {
        module_id: "kage_s02_crescent_slam",
        slot: CustomSkillSlot::Skill02Capture,
        display_name: "Crescent Ground Slam",
        description: "Captures airborne, whiplash, or spike states and drives foes into Grounded Faceplant.",
        verb: CombatVerb::Execute,
        capture_tags: &[
            "State.Combat.Airborne.HighFloat",
            "State.Combat.Airborne.HighJuggle",
            "State.Combat.Bounce.Whiplash",
            "State.Combat.Spike.OTG",
        ],
        resulting_tag: "State.Combat.Grounded.Faceplant",
        base_damage: 96.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "aerial_jump_kick",
        approach_style: "aerial_leap",
    },
    SkillModuleDef {
        module_id: "kage_s02_rebound_flip",
        slot: CustomSkillSlot::Skill02Capture,
        display_name: "Phase Rebound Flip",
        description: "Flips airborne or bounced foes into Phase Rebound to reset combo windows.",
        verb: CombatVerb::Chain,
        capture_tags: &[
            "State.Combat.Airborne.HighFloat",
            "State.Combat.Airborne.HighJuggle",
            "State.Combat.Spike.OTG",
            "State.Combat.Bounce.Whiplash",
        ],
        resulting_tag: "State.Combat.Bounce.PhaseRebound",
        base_damage: 90.0,
        primary_param: 0.0,
        secondary_param: 0.0,
        anim_key: "flip_kick_launcher",
        approach_style: "aerial_leap",
    },
    // --- Skill 03 Support (4 options) ---
    SkillModuleDef {
        module_id: "kage_s03_tactical_overclock",
        slot: CustomSkillSlot::Skill03Support,
        display_name: "Tactical Overclock",
        description: "+35% Squad ATK and +25% Crit DMG for 10 seconds.",
        verb: CombatVerb::Trigger,
        capture_tags: &[],
        resulting_tag: "",
        base_damage: 0.0,
        primary_param: 0.35,
        secondary_param: 0.25,
        anim_key: "none",
        approach_style: "ground_dash",
    },
    SkillModuleDef {
        module_id: "kage_s03_aegis_protocol",
        slot: CustomSkillSlot::Skill03Support,
        display_name: "Aegis Barrier Protocol",
        description: "+40% DEF and team barrier scaled to active combo chain count.",
        verb: CombatVerb::Craft,
        capture_tags: &[],
        resulting_tag: "",
        base_damage: 0.0,
        primary_param: 0.40,
        secondary_param: 0.0,
        anim_key: "none",
        approach_style: "ground_dash",
    },
    SkillModuleDef {
        module_id: "kage_s03_nano_restore",
        slot: CustomSkillSlot::Skill03Support,
        display_name: "Nano-Mesh Restore",
        description: "Heals squad for 35% HP and links 25% incoming damage split.",
        verb: CombatVerb::Craft,
        capture_tags: &[],
        resulting_tag: "",
        base_damage: 0.0,
        primary_param: 0.35,
        secondary_param: 0.25,
        anim_key: "none",
        approach_style: "ground_dash",
    },
    SkillModuleDef {
        module_id: "kage_s03_stealth_battery",
        slot: CustomSkillSlot::Skill03Support,
        display_name: "Shadow Battery",
        description: "Cleanses squad debuffs and refunds 25% skill cooldowns.",
        verb: CombatVerb::Stealth,
        capture_tags: &[],
        resulting_tag: "",
        base_damage: 0.0,
        primary_param: 0.25,
        secondary_param: 0.0,
        anim_key: "none",
        approach_style: "ground_dash",
    },
    // --- Ultimate Finisher (4 options, zero capture) ---
    SkillModuleDef {
        module_id: "kage_ult_protocol_zero",
        slot: CustomSkillSlot::UltimateFinisher,
        display_name: "KAGE // Protocol Zero",
        description: "Arena shockwave slam inflicting Arena Stagger and -35% DEF.",
        verb: CombatVerb::Execute,
        capture_tags: &[],
        resulting_tag: "State.Combat.Ultimate.ArenaStagger",
        base_damage: 225.0,
        primary_param: -0.35,
        secondary_param: 0.0,
        anim_key: "ultimate_jump_slam",
        approach_style: "aerial_leap",
    },
    SkillModuleDef {
        module_id: "kage_ult_eclipse_sever",
        slot: CustomSkillSlot::UltimateFinisher,
        display_name: "Eclipse Execution",
        description: "Shadow dive inflicting Arena Root and 100% Crit Vulnerability.",
        verb: CombatVerb::Execute,
        capture_tags: &[],
        resulting_tag: "State.Combat.Ultimate.ArenaRoot",
        base_damage: 240.0,
        primary_param: 1.0,
        secondary_param: 0.0,
        anim_key: "ultimate_jump_slam",
        approach_style: "shadow_blink",
    },
    SkillModuleDef {
        module_id: "kage_ult_stasis_overdrive",
        slot: CustomSkillSlot::UltimateFinisher,
        display_name: "Stasis Overdrive",
        description: "Triggers a 3.5s Arena Kinetic Freeze stasis across all enemies.",
        verb: CombatVerb::Trigger,
        capture_tags: &[],
        resulting_tag: "State.Combat.Ultimate.KineticFreeze",
        base_damage: 210.0,
        primary_param: 3.5,
        secondary_param: 0.0,
        anim_key: "ultimate_jump_slam",
        approach_style: "aerial_leap",
    },
    SkillModuleDef {
        module_id: "kage_ult_stillness_echo",
        slot: CustomSkillSlot::UltimateFinisher,
        display_name: "Stillness Echo",
        description: "3.0s Arena Time-Echo repeating 50% of all strike damage dealt.",
        verb: CombatVerb::Chain,
        capture_tags: &[],
        resulting_tag: "State.Combat.Ultimate.StillnessSymphony",
        base_damage: 205.0,
        primary_param: 3.0,
        secondary_param: 0.50,
        anim_key: "ultimate_jump_slam",
        approach_style: "shadow_blink",
    },
];

/// Returns all curated skill modules for the customizable Starter Hero.
pub fn list_skill_modules() -> &'static [SkillModuleDef] {
    RAIDEN_SKILL_MODULES
}

/// Looks up a curated skill module by `module_id` (case-sensitive after trim).
pub fn find_skill_module(module_id: &str) -> Option<&'static SkillModuleDef> {
    let trimmed = module_id.trim();
    RAIDEN_SKILL_MODULES
        .iter()
        .find(|def| def.module_id == trimmed)
}

/// Static authoritative catalog definition for a grantable companion operative.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HeroCatalogEntry {
    pub operative_id: String,
    pub display_name: String,
    pub archetype: OperativeArchetype,
    pub rarity: GearRarity,
    pub default_rank_stars: u8,
    pub base_hp: i32,
    pub base_atk: i32,
    pub base_def: i32,
    pub base_spd: i32,
    pub reactive_trigger_verb: CombatVerb,
    pub reactive_trigger_desc: String,
    pub passive_synergy_desc: String,
    pub ultimate_name: String,
    pub starter_skills: Vec<String>,
    #[serde(default)]
    pub is_protagonist: bool,
}

struct HeroTemplateDef {
    operative_id: &'static str,
    display_name: &'static str,
    archetype: OperativeArchetype,
    rarity: GearRarity,
    default_rank_stars: u8,
    base_hp: i32,
    base_atk: i32,
    base_def: i32,
    base_spd: i32,
    reactive_trigger_verb: CombatVerb,
    reactive_trigger_desc: &'static str,
    passive_synergy_desc: &'static str,
    ultimate_name: &'static str,
    starter_skills: &'static [&'static str],
    is_protagonist: bool,
}

const HERO_TEMPLATES: &[HeroTemplateDef] = &[
    HeroTemplateDef {
        operative_id: "raiden",
        display_name: "RAIDEN (Custom Starter)",
        archetype: OperativeArchetype::Starter,
        rarity: GearRarity::Prototype,
        default_rank_stars: 3,
        base_hp: 380,
        base_atk: 46,
        base_def: 70,
        base_spd: 89,
        reactive_trigger_verb: CombatVerb::Strike,
        reactive_trigger_desc:
            "Customizable starter protagonist with buildable skills, trigger protocols, and cosmetics.",
        passive_synergy_desc:
            "Always owned by every player account (stored in custom_hero_profiles).",
        ultimate_name: "KAGE // Protocol Zero",
        starter_skills: &["node_kage_protocol_01"],
        is_protagonist: true,
    },
    HeroTemplateDef {
        operative_id: "kaelen",
        display_name: "KAELEN",
        archetype: OperativeArchetype::HeavySentinel,
        rarity: GearRarity::Syndicate,
        default_rank_stars: 4,
        base_hp: 460,
        base_atk: 52,
        base_def: 78,
        base_spd: 86,
        reactive_trigger_verb: CombatVerb::Displace,
        reactive_trigger_desc:
            "Skyward Piston launches wall-splatted or whiplashed enemies into High Float; Meteor Axe spikes airborne targets.",
        passive_synergy_desc:
            "Ironclad Bulwark grants +40% DEF and a squad barrier scaled to active combo count.",
        ultimate_name: "Cataclysmic Impact",
        starter_skills: &["skyward_piston", "meteor_axe", "ironclad_bulwark"],
        is_protagonist: false,
    },
    HeroTemplateDef {
        operative_id: "vera",
        display_name: "VERA",
        archetype: OperativeArchetype::Support,
        rarity: GearRarity::Syndicate,
        default_rank_stars: 4,
        base_hp: 370,
        base_atk: 44,
        base_def: 62,
        base_spd: 96,
        reactive_trigger_verb: CombatVerb::Chain,
        reactive_trigger_desc:
            "Harmonic Lift suspends shocked, staggered, or juggled enemies into slow-motion Echo Suspend float.",
        passive_synergy_desc:
            "Echo Restore heals squad 35% HP and links 25% incoming damage split via Harmonic Ward.",
        ultimate_name: "Stillness Symphony",
        starter_skills: &["harmonic_lift", "phase_rebound", "echo_restore"],
        is_protagonist: false,
    },
    HeroTemplateDef {
        operative_id: "reiko",
        display_name: "REIKO (Lyra)",
        archetype: OperativeArchetype::Infiltrator,
        rarity: GearRarity::Prototype,
        default_rank_stars: 3,
        base_hp: 340,
        base_atk: 54,
        base_def: 48,
        base_spd: 98,
        reactive_trigger_verb: CombatVerb::Chain,
        reactive_trigger_desc: "Chains a high-crit kunai volley when an enemy is Displaced.",
        passive_synergy_desc: "+10% Squad SPD when paired with KAGE-01 Raiden.",
        ultimate_name: "Phantom Sever",
        starter_skills: &["shadow_kunai", "phantom_sever"],
        is_protagonist: false,
    },
    HeroTemplateDef {
        operative_id: "jinx",
        display_name: "JINX (Ren)",
        archetype: OperativeArchetype::TechHacker,
        rarity: GearRarity::Prototype,
        default_rank_stars: 3,
        base_hp: 310,
        base_atk: 48,
        base_def: 52,
        base_spd: 94,
        reactive_trigger_verb: CombatVerb::Trigger,
        reactive_trigger_desc: "Detonates EMP overload on enemies hit by a Chain follow-up.",
        passive_synergy_desc: "+15% Squad Chain Trigger DMG and +10 Starting Energy.",
        ultimate_name: "Zero-Day Blackout",
        starter_skills: &["neural_breach", "blackout_pulse"],
        is_protagonist: false,
    },
    HeroTemplateDef {
        operative_id: "xenon",
        display_name: "XENON (Vane)",
        archetype: OperativeArchetype::HeavySentinel,
        rarity: GearRarity::Prototype,
        default_rank_stars: 3,
        base_hp: 520,
        base_atk: 40,
        base_def: 92,
        base_spd: 72,
        reactive_trigger_verb: CombatVerb::Execute,
        reactive_trigger_desc: "Executes staggered targets below 30% HP after Trigger ignition.",
        passive_synergy_desc: "Grants front-line barrier equal to 12% of Xenon Max HP.",
        ultimate_name: "Orbital Bastion",
        starter_skills: &["aegis_slam", "orbital_bastion"],
        is_protagonist: false,
    },
];

impl HeroTemplateDef {
    fn to_entry(&self) -> HeroCatalogEntry {
        HeroCatalogEntry {
            operative_id: self.operative_id.to_string(),
            display_name: self.display_name.to_string(),
            archetype: self.archetype,
            rarity: self.rarity,
            default_rank_stars: self.default_rank_stars,
            base_hp: self.base_hp,
            base_atk: self.base_atk,
            base_def: self.base_def,
            base_spd: self.base_spd,
            reactive_trigger_verb: self.reactive_trigger_verb,
            reactive_trigger_desc: self.reactive_trigger_desc.to_string(),
            passive_synergy_desc: self.passive_synergy_desc.to_string(),
            ultimate_name: self.ultimate_name.to_string(),
            starter_skills: self.starter_skills.iter().map(|s| (*s).to_string()).collect(),
            is_protagonist: self.is_protagonist,
        }
    }
}

/// Returns all hero catalog entries (protagonist + grantable companions) in catalog order.
pub fn list_hero_catalog() -> Vec<HeroCatalogEntry> {
    HERO_TEMPLATES.iter().map(HeroTemplateDef::to_entry).collect()
}

/// Looks up a grantable companion hero template by `operative_id` (case-insensitive, trimmed).
pub fn find_hero_template(operative_id: &str) -> Option<HeroCatalogEntry> {
    let normalized = operative_id.trim().to_ascii_lowercase();
    HERO_TEMPLATES
        .iter()
        .find(|def| !def.is_protagonist && def.operative_id == normalized)
        .map(HeroTemplateDef::to_entry)
}

/// Instantiates a fresh [`OperativeInstance`] for `user_id` from a [`HeroCatalogEntry`].
pub fn build_operative_instance(
    entry: &HeroCatalogEntry,
    user_id: &str,
    level_override: Option<u32>,
    rank_stars_override: Option<u8>,
    now: DateTime<Utc>,
) -> OperativeInstance {
    let level = level_override.unwrap_or(1).clamp(1, 60);
    let rank_stars = rank_stars_override
        .unwrap_or(entry.default_rank_stars)
        .clamp(1, 5);
    let skill_levels: BTreeMap<String, u32> = entry
        .starter_skills
        .iter()
        .map(|s| (s.clone(), 1))
        .collect();

    OperativeInstance {
        user_id: user_id.to_string(),
        operative_id: entry.operative_id.clone(),
        display_name: entry.display_name.clone(),
        archetype: entry.archetype,
        rarity: entry.rarity,
        rank_stars,
        level,
        xp: 0,
        skill_levels,
        gear_ids: Default::default(),
        base_hp: entry.base_hp,
        base_atk: entry.base_atk,
        base_def: entry.base_def,
        base_spd: entry.base_spd,
        reactive_trigger_verb: entry.reactive_trigger_verb,
        reactive_trigger_desc: entry.reactive_trigger_desc.clone(),
        passive_synergy_desc: entry.passive_synergy_desc.clone(),
        ultimate_name: entry.ultimate_name.clone(),
        recruited_at: now,
        updated_at: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_kaelen_and_vera_and_skill_modules() {
        let catalog = list_hero_catalog();
        assert_eq!(catalog.len(), 6);
        let raiden = catalog
            .iter()
            .find(|h| h.operative_id == "raiden")
            .expect("raiden listed in catalog");
        assert!(raiden.is_protagonist);
        assert!(find_hero_template("raiden").is_none());
        assert!(find_hero_template("lyra").is_none());

        let kaelen = find_hero_template(" KaeLen ").expect("kaelen exists as companion");
        assert_eq!(kaelen.operative_id, "kaelen");
        assert_eq!(kaelen.display_name, "KAELEN");
        assert_eq!(kaelen.archetype, OperativeArchetype::HeavySentinel);
        assert_eq!(kaelen.rarity, GearRarity::Syndicate);
        assert_eq!(kaelen.default_rank_stars, 4);
        assert_eq!(kaelen.base_hp, 460);
        assert_eq!(kaelen.base_atk, 52);
        assert_eq!(kaelen.base_def, 78);
        assert_eq!(kaelen.base_spd, 86);
        assert_eq!(kaelen.reactive_trigger_verb, CombatVerb::Displace);
        assert_eq!(kaelen.ultimate_name, "Cataclysmic Impact");

        let vera = find_hero_template("  VeRa ").expect("vera exists");
        assert_eq!(vera.operative_id, "vera");
        assert_eq!(vera.display_name, "VERA");
        assert_eq!(vera.archetype, OperativeArchetype::Support);
        assert_eq!(vera.rarity, GearRarity::Syndicate);
        assert_eq!(vera.default_rank_stars, 4);
        assert_eq!(vera.base_hp, 370);
        assert_eq!(vera.base_atk, 44);
        assert_eq!(vera.base_def, 62);
        assert_eq!(vera.base_spd, 96);
        assert_eq!(vera.reactive_trigger_verb, CombatVerb::Chain);
        assert_eq!(vera.ultimate_name, "Stillness Symphony");
        assert!(find_hero_template("nonexistent").is_none());

        assert_eq!(list_skill_modules().len(), 20);
        let default_normal = find_skill_module("kage_normal_plasma_slash").expect("default normal");
        assert_eq!(default_normal.slot, CustomSkillSlot::NormalStarter);
        assert_eq!(default_normal.resulting_tag, "State.Combat.Stagger.OffBalance");
    }

    #[test]
    fn build_operative_instance_clamps_level_and_rank_stars() {
        let vera = find_hero_template("vera").unwrap();
        let now = Utc::now();
        let op = build_operative_instance(&vera, "usr_123", Some(99), Some(9), now);
        assert_eq!(op.user_id, "usr_123");
        assert_eq!(op.operative_id, "vera");
        assert_eq!(op.level, 60);
        assert_eq!(op.rank_stars, 5);
        assert_eq!(op.skill_levels.get("harmonic_lift"), Some(&1));
        assert_eq!(op.skill_levels.get("phase_rebound"), Some(&1));
        assert_eq!(op.skill_levels.get("echo_restore"), Some(&1));
    }
}
