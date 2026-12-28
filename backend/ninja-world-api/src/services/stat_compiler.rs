use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::models::combat_contract::{CombatVerb, CompiledOperativePayload};
use crate::models::gear::{gear_sets, CyberGearInstance, GearSlot, StatType};
use crate::models::hero::{CustomHeroProfile, OperativeArchetype, OperativeInstance};
use crate::models::squad::{FormationPosition, SquadPreset};

/// Canonical set bonus identifier for Ghost Protocol 2-piece (+15% SPD).
pub const GHOST_PROTOCOL_2PC_ID: &str = "ghost_protocol_2pc";
/// Canonical set bonus identifier for Ghost Protocol 4-piece (+15% Crit Rate, +10% Penetration).
pub const GHOST_PROTOCOL_4PC_ID: &str = "ghost_protocol_4pc";
/// Canonical set bonus identifier for Cascade Matrix 2-piece (+20% Chain Trigger DMG).
pub const CASCADE_MATRIX_2PC_ID: &str = "cascade_matrix_2pc";
/// Canonical set bonus identifier for Cascade Matrix 4-piece (+20% Energy Gain, +15% Chain Trigger DMG).
pub const CASCADE_MATRIX_4PC_ID: &str = "cascade_matrix_4pc";

/// Static skill node definition in KAGE-01 Raiden's Skill Tree.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SkillNodeDef {
    pub node_id: &'static str,
    pub display_name: &'static str,
    pub prerequisite_id: Option<&'static str>,
    pub credit_cost: i64,
    pub xp_cost: u64,
    pub hp_percent: f32,
    pub atk_percent: f32,
    pub def_percent: f32,
    pub flat_spd: f32,
    pub crit_rate: f32,
    pub crit_damage: f32,
    pub energy_gain: f32,
    pub penetration: f32,
    pub chain_trigger_dmg: f32,
    pub starting_energy: i32,
}

/// Authoritative Skill Tree catalog for KAGE-01 // RAIDEN.
pub const RAIDEN_SKILL_TREE: [SkillNodeDef; 6] = [
    SkillNodeDef {
        node_id: "node_kage_protocol_01",
        display_name: "KAGE Protocol Alpha",
        prerequisite_id: None,
        credit_cost: 0,
        xp_cost: 0,
        hp_percent: 0.0,
        atk_percent: 0.05,
        def_percent: 0.0,
        flat_spd: 0.0,
        crit_rate: 0.0,
        crit_damage: 0.0,
        energy_gain: 0.0,
        penetration: 0.0,
        chain_trigger_dmg: 0.0,
        starting_energy: 10,
    },
    SkillNodeDef {
        node_id: "node_shadow_step_02",
        display_name: "Shadow Step Actuator",
        prerequisite_id: Some("node_kage_protocol_01"),
        credit_cost: 5_000,
        xp_cost: 1_000,
        hp_percent: 0.0,
        atk_percent: 0.0,
        def_percent: 0.0,
        flat_spd: 8.0,
        crit_rate: 0.05,
        crit_damage: 0.0,
        energy_gain: 0.0,
        penetration: 0.0,
        chain_trigger_dmg: 0.0,
        starting_energy: 0,
    },
    SkillNodeDef {
        node_id: "node_displace_mastery_03",
        display_name: "Displace Vector Mastery",
        prerequisite_id: Some("node_shadow_step_02"),
        credit_cost: 10_000,
        xp_cost: 2_500,
        hp_percent: 0.0,
        atk_percent: 0.0,
        def_percent: 0.0,
        flat_spd: 0.0,
        crit_rate: 0.0,
        crit_damage: 0.0,
        energy_gain: 0.0,
        penetration: 0.05,
        chain_trigger_dmg: 0.15,
        starting_energy: 0,
    },
    SkillNodeDef {
        node_id: "node_overclock_reflex_04",
        display_name: "Overclocked Reflex Synapses",
        prerequisite_id: Some("node_displace_mastery_03"),
        credit_cost: 18_000,
        xp_cost: 5_000,
        hp_percent: 0.0,
        atk_percent: 0.10,
        def_percent: 0.0,
        flat_spd: 0.0,
        crit_rate: 0.0,
        crit_damage: 0.20,
        energy_gain: 0.10,
        penetration: 0.0,
        chain_trigger_dmg: 0.0,
        starting_energy: 0,
    },
    SkillNodeDef {
        node_id: "node_aegis_chassis_05",
        display_name: "Sub-Dermal Aegis Lattice",
        prerequisite_id: Some("node_kage_protocol_01"),
        credit_cost: 6_000,
        xp_cost: 1_200,
        hp_percent: 0.12,
        atk_percent: 0.0,
        def_percent: 0.12,
        flat_spd: 0.0,
        crit_rate: 0.0,
        crit_damage: 0.0,
        energy_gain: 0.0,
        penetration: 0.0,
        chain_trigger_dmg: 0.0,
        starting_energy: 0,
    },
    SkillNodeDef {
        node_id: "node_void_edge_06",
        display_name: "Monomolecular Void Edge",
        prerequisite_id: Some("node_overclock_reflex_04"),
        credit_cost: 25_000,
        xp_cost: 8_000,
        hp_percent: 0.0,
        atk_percent: 0.12,
        def_percent: 0.0,
        flat_spd: 0.0,
        crit_rate: 0.08,
        crit_damage: 0.0,
        energy_gain: 0.0,
        penetration: 0.10,
        chain_trigger_dmg: 0.0,
        starting_energy: 0,
    },
];

/// Looks up a skill node definition in [`RAIDEN_SKILL_TREE`] by `node_id`.
pub fn find_skill_node(node_id: &str) -> Option<&'static SkillNodeDef> {
    RAIDEN_SKILL_TREE.iter().find(|node| node.node_id == node_id)
}

/// Active 2-piece or 4-piece Cyber-Gear set bonus applied to a compiled operative.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ActiveSetBonus {
    pub set_id: String,
    pub bonus_id: String,
    pub pieces_required: u8,
    pub equipped_pieces: u8,
    pub description: String,
}

/// Status of a single sequential follow-up link (`A -> B`, `B -> C`, or `C -> D`) in a 4-hero squad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ChainLinkStatus {
    pub from_slot: String,
    pub to_slot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_operative_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_operative_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_verb: Option<CombatVerb>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_verb: Option<CombatVerb>,
    pub active: bool,
    pub reason: String,
}

/// Full 4-hero Chain Synergy evaluation (`X/4 ACTIVE`) and per-link breakdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ChainSynergyReport {
    pub active_count: u8,
    pub max_slots: u8,
    pub status_label: String,
    pub is_full_chain: bool,
    pub links: Vec<ChainLinkStatus>,
}

/// Compiled stats for a single operative including Combat Contract payload and meta power score.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompiledOperativeDetail {
    pub payload: CompiledOperativePayload,
    pub energy_gain: f32,
    pub operative_power: u32,
    pub set_bonuses: Vec<ActiveSetBonus>,
}

/// Complete server-compiled 4-hero squad snapshot ready for Squad UI and Combat Bridge (`INPUT_CONTRACT.JSON`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CompiledSquad {
    pub team_abcd: Vec<CompiledOperativePayload>,
    pub operatives: Vec<CompiledOperativeDetail>,
    pub squad_power: u32,
    pub synergy: ChainSynergyReport,
}

/// Internal accumulator for additive flat and percentage combat stat modifiers.
#[derive(Debug, Clone, Default)]
pub struct StatModifiers {
    pub flat_hp: f64,
    pub pct_hp: f64,
    pub flat_atk: f64,
    pub pct_atk: f64,
    pub flat_def: f64,
    pub pct_def: f64,
    pub flat_spd: f64,
    pub pct_spd: f64,
    pub crit_rate: f64,
    pub crit_damage: f64,
    pub energy_gain: f64,
    pub penetration: f64,
    pub chain_trigger_dmg: f64,
    pub starting_energy: i32,
}

impl StatModifiers {
    fn apply_stat(&mut self, stat_type: StatType, value: f32) {
        let value = f64::from(value);
        match stat_type {
            StatType::Hp => self.flat_hp += value,
            StatType::HpPercent => self.pct_hp += value,
            StatType::Atk => self.flat_atk += value,
            StatType::AtkPercent => self.pct_atk += value,
            StatType::Def => self.flat_def += value,
            StatType::DefPercent => self.pct_def += value,
            StatType::Spd => self.flat_spd += value,
            StatType::CritRate => self.crit_rate += value,
            StatType::CritDamage => self.crit_damage += value,
            StatType::EnergyGain => self.energy_gain += value,
            StatType::Penetration => self.penetration += value,
            StatType::ChainTriggerDmg => self.chain_trigger_dmg += value,
        }
    }

    fn apply_skill_node(&mut self, node: &SkillNodeDef) {
        self.pct_hp += f64::from(node.hp_percent);
        self.pct_atk += f64::from(node.atk_percent);
        self.pct_def += f64::from(node.def_percent);
        self.flat_spd += f64::from(node.flat_spd);
        self.crit_rate += f64::from(node.crit_rate);
        self.crit_damage += f64::from(node.crit_damage);
        self.energy_gain += f64::from(node.energy_gain);
        self.penetration += f64::from(node.penetration);
        self.chain_trigger_dmg += f64::from(node.chain_trigger_dmg);
        self.starting_energy += node.starting_energy;
    }

    fn merge(&mut self, other: &Self) {
        self.flat_hp += other.flat_hp;
        self.pct_hp += other.pct_hp;
        self.flat_atk += other.flat_atk;
        self.pct_atk += other.pct_atk;
        self.flat_def += other.flat_def;
        self.pct_def += other.pct_def;
        self.flat_spd += other.flat_spd;
        self.pct_spd += other.pct_spd;
        self.crit_rate += other.crit_rate;
        self.crit_damage += other.crit_damage;
        self.energy_gain += other.energy_gain;
        self.penetration += other.penetration;
        self.chain_trigger_dmg += other.chain_trigger_dmg;
        self.starting_energy += other.starting_energy;
    }
}

/// Evaluates 2-piece and 4-piece Cyber-Gear set bonuses from per-set piece counts.
pub fn evaluate_set_bonuses(set_counts: &BTreeMap<&str, u8>) -> (Vec<ActiveSetBonus>, StatModifiers) {
    let mut bonuses = Vec::new();
    let mut mods = StatModifiers::default();

    for (&set_id, &count) in set_counts {
        match set_id {
            gear_sets::CASCADE_MATRIX => {
                if count >= 2 {
                    mods.chain_trigger_dmg += 0.20;
                    bonuses.push(ActiveSetBonus {
                        set_id: set_id.to_string(),
                        bonus_id: CASCADE_MATRIX_2PC_ID.to_string(),
                        pieces_required: 2,
                        equipped_pieces: count,
                        description: "+20% Chain Trigger DMG".to_string(),
                    });
                }
                if count >= 4 {
                    mods.energy_gain += 0.20;
                    mods.chain_trigger_dmg += 0.15;
                    bonuses.push(ActiveSetBonus {
                        set_id: set_id.to_string(),
                        bonus_id: CASCADE_MATRIX_4PC_ID.to_string(),
                        pieces_required: 4,
                        equipped_pieces: count,
                        description: "+20% Energy Gain and +15% additional Chain Trigger DMG"
                            .to_string(),
                    });
                }
            }
            gear_sets::GHOST_PROTOCOL => {
                if count >= 2 {
                    mods.pct_spd += 0.15;
                    bonuses.push(ActiveSetBonus {
                        set_id: set_id.to_string(),
                        bonus_id: GHOST_PROTOCOL_2PC_ID.to_string(),
                        pieces_required: 2,
                        equipped_pieces: count,
                        description: "+15% SPD".to_string(),
                    });
                }
                if count >= 4 {
                    mods.crit_rate += 0.15;
                    mods.penetration += 0.10;
                    bonuses.push(ActiveSetBonus {
                        set_id: set_id.to_string(),
                        bonus_id: GHOST_PROTOCOL_4PC_ID.to_string(),
                        pieces_required: 4,
                        equipped_pieces: count,
                        description: "+15% Crit Rate and +10% Penetration".to_string(),
                    });
                }
            }
            _ => {}
        }
    }

    (bonuses, mods)
}

/// Computes deterministic tactical power score for a compiled operative payload.
pub fn compute_operative_power(payload: &CompiledOperativePayload) -> u32 {
    let base_score = payload.final_hp as f32 * 0.8
        + payload.final_atk as f32 * 5.0
        + payload.final_def as f32 * 3.0
        + payload.final_spd as f32 * 4.0;
    let offense_mult = 1.0
        + payload.crit_rate * (payload.crit_damage - 1.0) * 0.5
        + payload.penetration * 0.4
        + payload.chain_trigger_dmg_bonus * 0.35;
    (base_score * offense_mult).round().max(0.0) as u32
}

/// Compiles authoritative final stats, Cyber-Gear modifiers, and set bonuses for KAGE-01 Raiden.
pub fn compile_raiden(
    hero: &CustomHeroProfile,
    gear_inventory: &[CyberGearInstance],
    spawn_position: FormationPosition,
) -> CompiledOperativeDetail {
    let lvl_delta = hero.level.saturating_sub(1) as f64;
    let scaled_hp = f64::from(hero.base_stats.max_hp) * (1.0 + lvl_delta * 0.06);
    let scaled_atk = f64::from(hero.base_stats.atk) * (1.0 + lvl_delta * 0.05);
    let scaled_def = f64::from(hero.base_stats.def) * (1.0 + lvl_delta * 0.05);
    let spd_level_bonus = (lvl_delta * 0.5).floor();

    let mut mods = StatModifiers::default();

    // Deduplicate skill nodes so duplicate entries cannot stack stats unfairly.
    let unique_nodes: BTreeSet<&str> = hero
        .unlocked_skill_nodes
        .iter()
        .map(String::as_str)
        .collect();
    let mut known_node_count = 0_usize;
    for node_id in unique_nodes {
        if let Some(node) = find_skill_node(node_id) {
            mods.apply_skill_node(node);
            known_node_count += 1;
        }
    }

    let derived_rank_stars = match known_node_count {
        0..=1 => 3,
        2..=3 => 4,
        _ => 5,
    };

    let (gear_mods, set_counts) = collect_gear_modifiers(&hero.gear_ids, gear_inventory);
    mods.merge(&gear_mods);

    let (set_bonuses, set_mods) = evaluate_set_bonuses(&set_counts);
    mods.merge(&set_mods);

    let final_hp = (scaled_hp * (1.0 + mods.pct_hp) + mods.flat_hp)
        .round()
        .max(1.0) as i32;
    let final_atk = (scaled_atk * (1.0 + mods.pct_atk) + mods.flat_atk)
        .round()
        .max(1.0) as i32;
    let final_def = (scaled_def * (1.0 + mods.pct_def) + mods.flat_def)
        .round()
        .max(0.0) as i32;
    let final_spd =
        ((f64::from(hero.base_stats.spd) + spd_level_bonus + mods.flat_spd) * (1.0 + mods.pct_spd))
            .round()
            .max(1.0) as i32;

    let crit_rate =
        round_rate((f64::from(hero.base_stats.crit_rate) + mods.crit_rate).clamp(0.0, 1.0));
    let crit_damage =
        round_rate((f64::from(hero.base_stats.crit_damage) + mods.crit_damage).max(1.0));
    let energy_gain =
        round_rate((f64::from(hero.base_stats.energy_gain) + mods.energy_gain).max(0.1));
    let penetration =
        round_rate((f64::from(hero.base_stats.penetration) + mods.penetration).clamp(0.0, 1.0));
    let chain_trigger_dmg_bonus = round_rate(mods.chain_trigger_dmg.max(0.0));
    let starting_energy = (hero.base_stats.starting_energy + mods.starting_energy).clamp(0, 100);

    let mut available_verbs = Vec::new();
    for &verb in &hero.starter_combo_sequence {
        if !available_verbs.contains(&verb) {
            available_verbs.push(verb);
        }
    }
    if available_verbs.is_empty() {
        available_verbs.push(CombatVerb::Strike);
    }
    if hero
        .equipped_trigger_protocols
        .iter()
        .any(|proto| proto == "proto_ignite_displace")
        && !available_verbs.contains(&CombatVerb::Trigger)
    {
        available_verbs.push(CombatVerb::Trigger);
    }
    if hero
        .equipped_trigger_protocols
        .iter()
        .any(|proto| proto == "proto_stealth_opening")
        && !available_verbs.contains(&CombatVerb::Stealth)
    {
        available_verbs.push(CombatVerb::Stealth);
    }

    let active_set_bonuses = set_bonuses.iter().map(|b| b.bonus_id.clone()).collect();

    let payload = CompiledOperativePayload {
        slot_label: "A".to_string(),
        operative_id: hero.operative_id.clone(),
        display_name: hero.display_name.clone(),
        archetype: OperativeArchetype::Starter,
        level: hero.level,
        rank_stars: derived_rank_stars,
        final_hp,
        final_atk,
        final_def,
        final_spd,
        crit_rate,
        crit_damage,
        penetration,
        chain_trigger_dmg_bonus,
        starting_energy,
        spawn_position,
        available_verbs,
        equipped_triggers: hero.equipped_trigger_protocols.clone(),
        active_set_bonuses,
        custom_skill_loadout: Some(hero.custom_skill_loadout.clone()),
    };

    let operative_power = compute_operative_power(&payload);
    CompiledOperativeDetail {
        payload,
        energy_gain,
        operative_power,
        set_bonuses,
    }
}

/// Compiles authoritative final stats, rank scaling, Cyber-Gear modifiers, and set bonuses for a companion operative.
pub fn compile_operative(
    slot_label: &str,
    operative: &OperativeInstance,
    gear_inventory: &[CyberGearInstance],
    spawn_position: FormationPosition,
) -> CompiledOperativeDetail {
    let lvl_delta = operative.level.saturating_sub(1) as f64;
    let rank_delta = f64::from(operative.rank_stars.saturating_sub(1));
    let rank_mult = 1.0 + rank_delta * 0.08;

    let scaled_hp = f64::from(operative.base_hp) * (1.0 + lvl_delta * 0.06) * rank_mult;
    let scaled_atk = f64::from(operative.base_atk) * (1.0 + lvl_delta * 0.05) * rank_mult;
    let scaled_def = f64::from(operative.base_def) * (1.0 + lvl_delta * 0.05) * rank_mult;
    let spd_level_bonus = (lvl_delta * 0.5).floor();
    let spd_rank_bonus = rank_delta * 2.0;

    let (base_crit_rate, base_crit_damage, base_energy_gain, base_penetration, base_starting_energy) =
        archetype_secondary_baselines(operative.archetype);

    let extra_skill_levels: u32 = operative
        .skill_levels
        .values()
        .map(|lvl| lvl.saturating_sub(1))
        .sum();
    let mut mods = StatModifiers {
        chain_trigger_dmg: 0.02 * f64::from(extra_skill_levels),
        ..StatModifiers::default()
    };

    let (gear_mods, set_counts) = collect_gear_modifiers(&operative.gear_ids, gear_inventory);
    mods.merge(&gear_mods);

    let (set_bonuses, set_mods) = evaluate_set_bonuses(&set_counts);
    mods.merge(&set_mods);

    let final_hp = (scaled_hp * (1.0 + mods.pct_hp) + mods.flat_hp)
        .round()
        .max(1.0) as i32;
    let final_atk = (scaled_atk * (1.0 + mods.pct_atk) + mods.flat_atk)
        .round()
        .max(1.0) as i32;
    let final_def = (scaled_def * (1.0 + mods.pct_def) + mods.flat_def)
        .round()
        .max(0.0) as i32;
    let final_spd =
        ((f64::from(operative.base_spd) + spd_level_bonus + spd_rank_bonus + mods.flat_spd)
            * (1.0 + mods.pct_spd))
            .round()
            .max(1.0) as i32;

    let crit_rate = round_rate((base_crit_rate + mods.crit_rate).clamp(0.0, 1.0));
    let crit_damage = round_rate((base_crit_damage + mods.crit_damage).max(1.0));
    let energy_gain = round_rate((base_energy_gain + mods.energy_gain).max(0.1));
    let penetration = round_rate((base_penetration + mods.penetration).clamp(0.0, 1.0));
    let chain_trigger_dmg_bonus = round_rate(mods.chain_trigger_dmg.max(0.0));
    let starting_energy = (base_starting_energy + mods.starting_energy).clamp(0, 100);

    let mut available_verbs = vec![CombatVerb::Strike];
    if operative.reactive_trigger_verb != CombatVerb::Strike {
        available_verbs.push(operative.reactive_trigger_verb);
    }

    let equipped_triggers = vec![format!(
        "reactive_{}_{}",
        operative.operative_id,
        verb_slug(operative.reactive_trigger_verb)
    )];
    let active_set_bonuses = set_bonuses.iter().map(|b| b.bonus_id.clone()).collect();

    let payload = CompiledOperativePayload {
        slot_label: slot_label.to_string(),
        operative_id: operative.operative_id.clone(),
        display_name: operative.display_name.clone(),
        archetype: operative.archetype,
        level: operative.level,
        rank_stars: operative.rank_stars,
        final_hp,
        final_atk,
        final_def,
        final_spd,
        crit_rate,
        crit_damage,
        penetration,
        chain_trigger_dmg_bonus,
        starting_energy,
        spawn_position,
        available_verbs,
        equipped_triggers,
        active_set_bonuses,
        custom_skill_loadout: None,
    };

    let operative_power = compute_operative_power(&payload);
    CompiledOperativeDetail {
        payload,
        energy_gain,
        operative_power,
        set_bonuses,
    }
}

/// Evaluates the sequential 4-hero Chain Synergy links (`A -> B -> C -> D`) and `X/4 ACTIVE` count.
pub fn evaluate_chain_synergy(
    raiden: &CustomHeroProfile,
    slots_bcd: &[Option<&OperativeInstance>; 3],
) -> ChainSynergyReport {
    let slot_a_active =
        !raiden.starter_combo_sequence.is_empty() || !raiden.equipped_trigger_protocols.is_empty();
    let slot_a_verb = raiden.starter_combo_sequence.last().copied().or_else(|| {
        (!raiden.equipped_trigger_protocols.is_empty()).then_some(CombatVerb::Strike)
    });

    let mut active_count: u8 = u8::from(slot_a_active);
    let mut prev_active = slot_a_active;
    let mut prev_operative_id = Some(raiden.operative_id.clone());
    let mut prev_verb = slot_a_verb;

    let slot_transitions = [
        ("A", "B", slots_bcd[0]),
        ("B", "C", slots_bcd[1]),
        ("C", "D", slots_bcd[2]),
    ];

    let mut links = Vec::with_capacity(3);
    for (from_slot, to_slot, target_op) in slot_transitions {
        match target_op {
            None => {
                links.push(ChainLinkStatus {
                    from_slot: from_slot.to_string(),
                    to_slot: to_slot.to_string(),
                    from_operative_id: prev_operative_id.clone(),
                    to_operative_id: None,
                    source_verb: prev_verb,
                    target_verb: None,
                    active: false,
                    reason: format!("Slot {to_slot} is empty"),
                });
                prev_active = false;
                prev_operative_id = None;
                prev_verb = None;
            }
            Some(op) => {
                let target_verb = op.reactive_trigger_verb;
                let (active, reason) = match (prev_active, prev_verb) {
                    (false, _) => (
                        false,
                        format!("Upstream chain inactive before Slot {from_slot} -> {to_slot}"),
                    ),
                    (true, Some(src)) if can_chain_verbs(src, target_verb) => (
                        true,
                        format!(
                            "{} ({}) cascades into {} ({})",
                            from_slot,
                            verb_slug(src),
                            to_slot,
                            verb_slug(target_verb)
                        ),
                    ),
                    (true, Some(CombatVerb::Execute)) => (
                        false,
                        format!(
                            "Slot {from_slot} finished with execute and cannot cascade into {}",
                            verb_slug(target_verb)
                        ),
                    ),
                    (true, Some(src)) => (
                        false,
                        format!(
                            "Incompatible cascade from {} ({}) to {} ({})",
                            from_slot,
                            verb_slug(src),
                            to_slot,
                            verb_slug(target_verb)
                        ),
                    ),
                    (true, None) => (
                        false,
                        format!("Slot {from_slot} has no opener verb configured"),
                    ),
                };

                if active {
                    active_count += 1;
                }

                links.push(ChainLinkStatus {
                    from_slot: from_slot.to_string(),
                    to_slot: to_slot.to_string(),
                    from_operative_id: prev_operative_id.clone(),
                    to_operative_id: Some(op.operative_id.clone()),
                    source_verb: prev_verb,
                    target_verb: Some(target_verb),
                    active,
                    reason,
                });

                prev_active = active;
                prev_operative_id = Some(op.operative_id.clone());
                prev_verb = Some(target_verb);
            }
        }
    }

    let max_slots = 4;
    ChainSynergyReport {
        active_count,
        max_slots,
        status_label: format!("{active_count}/{max_slots} ACTIVE"),
        is_full_chain: active_count == max_slots,
        links,
    }
}

/// Compiles an entire 4-hero squad preset into authoritative `INPUT_CONTRACT.JSON` payloads, power, and synergy.
pub fn compile_squad(
    preset: &SquadPreset,
    raiden: &CustomHeroProfile,
    companions: &[OperativeInstance],
    gear_inventory: &[CyberGearInstance],
) -> CompiledSquad {
    let companion_by_id: HashMap<&str, &OperativeInstance> = companions
        .iter()
        .map(|op| (op.operative_id.as_str(), op))
        .collect();

    let resolved_bcd: [Option<&OperativeInstance>; 3] = [
        preset.slots_bcd[0]
            .as_deref()
            .and_then(|id| companion_by_id.get(id).copied()),
        preset.slots_bcd[1]
            .as_deref()
            .and_then(|id| companion_by_id.get(id).copied()),
        preset.slots_bcd[2]
            .as_deref()
            .and_then(|id| companion_by_id.get(id).copied()),
    ];

    let mut operatives = Vec::with_capacity(4);
    operatives.push(compile_raiden(
        raiden,
        gear_inventory,
        preset.formation_positions[0],
    ));

    let slot_labels = ["B", "C", "D"];
    for (idx, op_opt) in resolved_bcd.iter().enumerate() {
        if let Some(op) = op_opt {
            operatives.push(compile_operative(
                slot_labels[idx],
                op,
                gear_inventory,
                preset.formation_positions[idx + 1],
            ));
        }
    }

    let synergy = evaluate_chain_synergy(raiden, &resolved_bcd);
    let raw_power_sum: u64 = operatives
        .iter()
        .map(|detail| u64::from(detail.operative_power))
        .sum();
    let synergy_multiplier = 1.0 + 0.05 * f32::from(synergy.active_count.saturating_sub(1));
    let squad_power = (raw_power_sum as f32 * synergy_multiplier).round().max(0.0) as u32;
    let team_abcd = operatives
        .iter()
        .map(|detail| detail.payload.clone())
        .collect();

    CompiledSquad {
        team_abcd,
        operatives,
        squad_power,
        synergy,
    }
}

fn collect_gear_modifiers<'a>(
    gear_ids: &[Option<String>; 6],
    gear_inventory: &'a [CyberGearInstance],
) -> (StatModifiers, BTreeMap<&'a str, u8>) {
    let gear_by_id: HashMap<&str, &CyberGearInstance> = gear_inventory
        .iter()
        .map(|item| (item.gear_id.as_str(), item))
        .collect();

    let mut mods = StatModifiers::default();
    let mut set_counts: BTreeMap<&'a str, u8> = BTreeMap::new();
    let mut seen_gear_ids = HashSet::new();

    for slot in GearSlot::ALL {
        let Some(gear_id) = gear_ids[slot.as_index()].as_deref() else {
            continue;
        };
        if !seen_gear_ids.insert(gear_id) {
            continue;
        }
        let Some(item) = gear_by_id.get(gear_id).copied() else {
            continue;
        };
        if item.slot != slot {
            continue;
        }

        mods.apply_stat(item.main_stat_type, item.main_stat_value);
        for sub in &item.sub_stats {
            mods.apply_stat(sub.stat_type, sub.value);
        }
        if let Some(set_id) = item.set_id.as_deref() {
            *set_counts.entry(set_id).or_insert(0) += 1;
        }
    }

    (mods, set_counts)
}

const fn archetype_secondary_baselines(archetype: OperativeArchetype) -> (f64, f64, f64, f64, i32) {
    match archetype {
        OperativeArchetype::Infiltrator => (0.18, 1.60, 1.00, 0.12, 40),
        OperativeArchetype::TechHacker => (0.12, 1.50, 1.15, 0.10, 50),
        OperativeArchetype::HeavySentinel => (0.08, 1.45, 1.00, 0.05, 35),
        OperativeArchetype::Marksman => (0.20, 1.65, 1.00, 0.15, 40),
        OperativeArchetype::Support => (0.10, 1.45, 1.20, 0.05, 50),
        OperativeArchetype::Starter => (0.15, 1.50, 1.00, 0.10, 50),
    }
}

const fn can_chain_verbs(source: CombatVerb, target: CombatVerb) -> bool {
    matches!(
        (source, target),
        (
            CombatVerb::Strike,
            CombatVerb::Displace | CombatVerb::Chain | CombatVerb::Trigger | CombatVerb::Execute
        ) | (
            CombatVerb::Displace,
            CombatVerb::Chain | CombatVerb::Trigger | CombatVerb::Execute | CombatVerb::Stealth
        ) | (
            CombatVerb::Stealth,
            CombatVerb::Strike
                | CombatVerb::Displace
                | CombatVerb::Chain
                | CombatVerb::Trigger
                | CombatVerb::Execute
        ) | (
            CombatVerb::Craft,
            CombatVerb::Trigger | CombatVerb::Chain | CombatVerb::Displace | CombatVerb::Execute
        ) | (CombatVerb::Chain, CombatVerb::Trigger | CombatVerb::Execute)
            | (CombatVerb::Trigger, CombatVerb::Execute | CombatVerb::Chain)
    )
}

const fn verb_slug(verb: CombatVerb) -> &'static str {
    match verb {
        CombatVerb::Strike => "strike",
        CombatVerb::Displace => "displace",
        CombatVerb::Trigger => "trigger",
        CombatVerb::Chain => "chain",
        CombatVerb::Stealth => "stealth",
        CombatVerb::Craft => "craft",
        CombatVerb::Execute => "execute",
    }
}

fn round_rate(val: f64) -> f32 {
    ((val * 10_000.0).round() / 10_000.0) as f32
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use chrono::Utc;

    use super::*;
    use crate::models::gear::{GearRarity, GearSubStat};
    use crate::models::hero::StatBlock;

    fn sample_raiden() -> CustomHeroProfile {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        CustomHeroProfile {
            user_id: "usr_test".to_string(),
            operative_id: "raiden".to_string(),
            display_name: "KAGE-01 // RAIDEN".to_string(),
            level: 1,
            xp: 0,
            cosmetic_shader_id: "neo_edo_obsidian".to_string(),
            visor_style_id: "visor_cyan_mk1".to_string(),
            plasma_blade_variant_id: "blade_neon_katana".to_string(),
            unlocked_skill_nodes: vec![],
            equipped_trigger_protocols: vec!["proto_ignite_displace".to_string()],
            starter_combo_sequence: vec![CombatVerb::Strike, CombatVerb::Displace],
            custom_skill_loadout: Default::default(),
            gear_ids: Default::default(),
            base_stats: StatBlock {
                max_hp: 400,
                atk: 50,
                def: 60,
                spd: 100,
                crit_rate: 0.15,
                crit_damage: 1.50,
                energy_gain: 1.00,
                penetration: 0.10,
                starting_energy: 50,
            },
            created_at: now,
            updated_at: now,
        }
    }

    fn sample_companion(
        operative_id: &str,
        archetype: OperativeArchetype,
        verb: CombatVerb,
        level: u32,
        rank_stars: u8,
    ) -> OperativeInstance {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        OperativeInstance {
            user_id: "usr_test".to_string(),
            operative_id: operative_id.to_string(),
            display_name: operative_id.to_uppercase(),
            archetype,
            rarity: GearRarity::Prototype,
            rank_stars,
            level,
            xp: 0,
            skill_levels: BTreeMap::new(),
            gear_ids: Default::default(),
            base_hp: 340,
            base_atk: 50,
            base_def: 50,
            base_spd: 90,
            reactive_trigger_verb: verb,
            reactive_trigger_desc: "Reactive trigger".to_string(),
            passive_synergy_desc: "Passive synergy".to_string(),
            ultimate_name: "Ultimate".to_string(),
            recruited_at: now,
            updated_at: now,
        }
    }

    fn make_gear(
        gear_id: &str,
        slot: GearSlot,
        set_id: Option<&str>,
        main_stat_type: StatType,
        main_stat_value: f32,
        sub_stats: Vec<GearSubStat>,
    ) -> CyberGearInstance {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        CyberGearInstance {
            gear_id: gear_id.to_string(),
            user_id: "usr_test".to_string(),
            display_name: gear_id.to_string(),
            slot,
            set_id: set_id.map(str::to_string),
            rarity: GearRarity::Military,
            enhance_level: 9,
            main_stat_type,
            main_stat_value,
            sub_stats,
            owner_operative_id: Some("raiden".to_string()),
            is_locked: false,
            is_favorite: false,
            acquired_at: now,
            updated_at: now,
        }
    }

    fn default_preset(slots_bcd: [Option<&str>; 3]) -> SquadPreset {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        SquadPreset {
            user_id: "usr_test".to_string(),
            preset_id: "preset_test".to_string(),
            preset_name: "Test Preset".to_string(),
            is_active: true,
            slot_a_raiden_id: "raiden".to_string(),
            slots_bcd: [
                slots_bcd[0].map(str::to_string),
                slots_bcd[1].map(str::to_string),
                slots_bcd[2].map(str::to_string),
            ],
            formation_positions: [
                FormationPosition {
                    x: 1,
                    y: 1,
                    turn_priority: 1,
                },
                FormationPosition {
                    x: 2,
                    y: 1,
                    turn_priority: 2,
                },
                FormationPosition {
                    x: 0,
                    y: 2,
                    turn_priority: 3,
                },
                FormationPosition {
                    x: 2,
                    y: 2,
                    turn_priority: 4,
                },
            ],
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn stat_compilation_is_fully_deterministic_regardless_of_gear_slice_order() {
        let mut raiden = sample_raiden();
        raiden.level = 15;
        raiden.unlocked_skill_nodes = vec![
            "node_kage_protocol_01".to_string(),
            "node_shadow_step_02".to_string(),
        ];
        raiden.set_equipped_gear(GearSlot::PlasmaBlade, Some("g1".to_string()));
        raiden.set_equipped_gear(GearSlot::StealthRig, Some("g2".to_string()));
        raiden.set_equipped_gear(GearSlot::NeuralVisor, Some("g3".to_string()));
        raiden.set_equipped_gear(GearSlot::ProtocolCore, Some("g4".to_string()));

        let g1 = make_gear(
            "g1",
            GearSlot::PlasmaBlade,
            Some(gear_sets::GHOST_PROTOCOL),
            StatType::Atk,
            80.0,
            vec![],
        );
        let g2 = make_gear(
            "g2",
            GearSlot::StealthRig,
            Some(gear_sets::GHOST_PROTOCOL),
            StatType::Hp,
            120.0,
            vec![],
        );
        let g3 = make_gear(
            "g3",
            GearSlot::NeuralVisor,
            Some(gear_sets::CASCADE_MATRIX),
            StatType::CritRate,
            0.10,
            vec![],
        );
        let g4 = make_gear(
            "g4",
            GearSlot::ProtocolCore,
            Some(gear_sets::CASCADE_MATRIX),
            StatType::ChainTriggerDmg,
            0.12,
            vec![],
        );

        let companions = vec![
            sample_companion("reiko", OperativeArchetype::Infiltrator, CombatVerb::Chain, 15, 4),
            sample_companion("jinx", OperativeArchetype::TechHacker, CombatVerb::Trigger, 15, 4),
            sample_companion("xenon", OperativeArchetype::HeavySentinel, CombatVerb::Execute, 15, 4),
        ];
        let preset = default_preset([Some("reiko"), Some("jinx"), Some("xenon")]);

        let compiled_a = compile_squad(&preset, &raiden, &companions, &[g1.clone(), g2.clone(), g3.clone(), g4.clone()]);
        let compiled_b = compile_squad(&preset, &raiden, &companions, &[g4, g3, g2, g1]);

        assert_eq!(compiled_a.squad_power, compiled_b.squad_power);
        assert_eq!(compiled_a.synergy, compiled_b.synergy);
        assert_eq!(
            serde_json::to_string(&compiled_a).unwrap(),
            serde_json::to_string(&compiled_b).unwrap()
        );
    }

    #[test]
    fn level_and_rank_scaling_increase_stats_and_power_monotonically() {
        let low_op = sample_companion("reiko", OperativeArchetype::Infiltrator, CombatVerb::Chain, 1, 1);
        let higher_lvl_op =
            sample_companion("reiko", OperativeArchetype::Infiltrator, CombatVerb::Chain, 20, 1);
        let higher_rank_op =
            sample_companion("reiko", OperativeArchetype::Infiltrator, CombatVerb::Chain, 20, 5);

        let pos = FormationPosition::default();
        let c_low = compile_operative("B", &low_op, &[], pos);
        let c_lvl = compile_operative("B", &higher_lvl_op, &[], pos);
        let c_rank = compile_operative("B", &higher_rank_op, &[], pos);

        assert!(c_lvl.payload.final_hp > c_low.payload.final_hp);
        assert!(c_lvl.payload.final_atk > c_low.payload.final_atk);
        assert!(c_lvl.payload.final_def > c_low.payload.final_def);
        assert!(c_lvl.payload.final_spd > c_low.payload.final_spd);
        assert!(c_lvl.operative_power > c_low.operative_power);

        assert!(c_rank.payload.final_hp > c_lvl.payload.final_hp);
        assert!(c_rank.payload.final_atk > c_lvl.payload.final_atk);
        assert!(c_rank.payload.final_def > c_lvl.payload.final_def);
        assert!(c_rank.payload.final_spd > c_lvl.payload.final_spd);
        assert!(c_rank.operative_power > c_lvl.operative_power);
    }

    #[test]
    fn raiden_skill_tree_nodes_apply_bonuses_deduplicate_and_ignore_unknown_nodes() {
        let base_raiden = sample_raiden();
        let mut unlocked_raiden = sample_raiden();
        unlocked_raiden.unlocked_skill_nodes = vec![
            "node_kage_protocol_01".to_string(),
            "node_kage_protocol_01".to_string(), // duplicate should apply once
            "node_shadow_step_02".to_string(),
            "node_displace_mastery_03".to_string(),
            "node_unknown_future_99".to_string(), // unknown should be ignored
        ];

        let pos = FormationPosition::default();
        let base_compiled = compile_raiden(&base_raiden, &[], pos);
        let unlocked_compiled = compile_raiden(&unlocked_raiden, &[], pos);

        // ATK: 50 * (1 + 0.05) = 52.5 -> 53
        assert_eq!(base_compiled.payload.final_atk, 50);
        assert_eq!(unlocked_compiled.payload.final_atk, 53);
        // SPD: 100 + 8 = 108
        assert_eq!(unlocked_compiled.payload.final_spd, 108);
        // Crit rate: 0.15 + 0.05 = 0.20
        assert!((unlocked_compiled.payload.crit_rate - 0.20).abs() < 1e-4);
        // Penetration: 0.10 + 0.05 = 0.15
        assert!((unlocked_compiled.payload.penetration - 0.15).abs() < 1e-4);
        // Chain Trigger DMG: 0.15
        assert!((unlocked_compiled.payload.chain_trigger_dmg_bonus - 0.15).abs() < 1e-4);
        // Starting energy: 50 + 10 = 60
        assert_eq!(unlocked_compiled.payload.starting_energy, 60);
        assert_eq!(unlocked_compiled.payload.rank_stars, 4);
    }

    #[test]
    fn six_cyber_gear_slots_aggregate_all_stat_types_and_reject_mismatched_or_duplicate_slots() {
        let mut raiden = sample_raiden();
        raiden.gear_ids = [
            Some("blade".to_string()),
            Some("rig".to_string()),
            Some("visor".to_string()),
            Some("boots".to_string()),
            Some("implant".to_string()),
            Some("core".to_string()),
        ];

        // Put a mismatched-slot item on CyberImplant and a duplicate ID on ThrusterBoots to verify guards.
        let mut raiden_with_bad_slots = raiden.clone();
        raiden_with_bad_slots.set_equipped_gear(GearSlot::ThrusterBoots, Some("blade".to_string()));
        raiden_with_bad_slots
            .set_equipped_gear(GearSlot::CyberImplant, Some("wrong_slot".to_string()));

        let gear = vec![
            make_gear(
                "blade",
                GearSlot::PlasmaBlade,
                None,
                StatType::Atk,
                50.0,
                vec![GearSubStat {
                    stat_type: StatType::AtkPercent,
                    value: 0.20,
                }],
            ),
            make_gear(
                "rig",
                GearSlot::StealthRig,
                None,
                StatType::Hp,
                100.0,
                vec![GearSubStat {
                    stat_type: StatType::HpPercent,
                    value: 0.25,
                }],
            ),
            make_gear(
                "visor",
                GearSlot::NeuralVisor,
                None,
                StatType::CritRate,
                0.15,
                vec![GearSubStat {
                    stat_type: StatType::CritDamage,
                    value: 0.30,
                }],
            ),
            make_gear(
                "boots",
                GearSlot::ThrusterBoots,
                None,
                StatType::Spd,
                20.0,
                vec![GearSubStat {
                    stat_type: StatType::Def,
                    value: 15.0,
                }],
            ),
            make_gear(
                "implant",
                GearSlot::CyberImplant,
                None,
                StatType::DefPercent,
                0.20,
                vec![GearSubStat {
                    stat_type: StatType::Penetration,
                    value: 0.12,
                }],
            ),
            make_gear(
                "core",
                GearSlot::ProtocolCore,
                None,
                StatType::EnergyGain,
                0.18,
                vec![GearSubStat {
                    stat_type: StatType::ChainTriggerDmg,
                    value: 0.22,
                }],
            ),
            // This gear's slot is PlasmaBlade, even if referenced from CyberImplant index.
            make_gear(
                "wrong_slot",
                GearSlot::PlasmaBlade,
                Some(gear_sets::GHOST_PROTOCOL),
                StatType::Atk,
                999.0,
                vec![],
            ),
        ];

        let full = compile_raiden(&raiden, &gear, FormationPosition::default());
        // HP: 400 * (1 + 0.25) + 100 = 600
        assert_eq!(full.payload.final_hp, 600);
        // ATK: 50 * (1 + 0.20) + 50 = 110
        assert_eq!(full.payload.final_atk, 110);
        // DEF: 60 * (1 + 0.20) + 15 = 87
        assert_eq!(full.payload.final_def, 87);
        // SPD: 100 + 20 = 120
        assert_eq!(full.payload.final_spd, 120);
        assert!((full.payload.crit_rate - 0.30).abs() < 1e-4);
        assert!((full.payload.crit_damage - 1.80).abs() < 1e-4);
        assert!((full.energy_gain - 1.18).abs() < 1e-4);
        assert!((full.payload.penetration - 0.22).abs() < 1e-4);
        assert!((full.payload.chain_trigger_dmg_bonus - 0.22).abs() < 1e-4);

        let guarded = compile_raiden(&raiden_with_bad_slots, &gear, FormationPosition::default());
        // Neither duplicate `blade` in ThrusterBoots nor mismatched `wrong_slot` in CyberImplant applies.
        assert_eq!(guarded.payload.final_atk, 110);
        assert_eq!(guarded.payload.final_spd, 100);
        assert_eq!(guarded.payload.final_def, 60);
        assert!(guarded.set_bonuses.is_empty());
    }

    #[test]
    fn set_bonus_thresholds_trigger_at_2pc_and_4pc_for_ghost_protocol_and_cascade_matrix() {
        // 1pc Ghost Protocol -> no set bonus
        let one_pc = BTreeMap::from([(gear_sets::GHOST_PROTOCOL, 1)]);
        let (b1, _) = evaluate_set_bonuses(&one_pc);
        assert!(b1.is_empty());

        // 2pc / 3pc Ghost Protocol -> 2pc +15% SPD only
        let three_pc = BTreeMap::from([(gear_sets::GHOST_PROTOCOL, 3)]);
        let (b3, m3) = evaluate_set_bonuses(&three_pc);
        assert_eq!(b3.len(), 1);
        assert_eq!(b3[0].bonus_id, GHOST_PROTOCOL_2PC_ID);
        assert!((m3.pct_spd - 0.15).abs() < 1e-5);
        assert!((m3.crit_rate - 0.0).abs() < 1e-5);

        // 4pc Ghost Protocol + 2pc Cascade Matrix -> both 2pc + 4pc Ghost and 2pc Cascade
        let mixed = BTreeMap::from([
            (gear_sets::GHOST_PROTOCOL, 4),
            (gear_sets::CASCADE_MATRIX, 2),
        ]);
        let (b_mix, m_mix) = evaluate_set_bonuses(&mixed);
        let ids: Vec<&str> = b_mix.iter().map(|b| b.bonus_id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                CASCADE_MATRIX_2PC_ID,
                GHOST_PROTOCOL_2PC_ID,
                GHOST_PROTOCOL_4PC_ID
            ]
        );
        assert!((m_mix.pct_spd - 0.15).abs() < 1e-5);
        assert!((m_mix.crit_rate - 0.15).abs() < 1e-5);
        assert!((m_mix.penetration - 0.10).abs() < 1e-5);
        assert!((m_mix.chain_trigger_dmg - 0.20).abs() < 1e-5);

        // 4pc Cascade Matrix -> +35% Chain Trigger DMG total (20% + 15%) and +20% Energy Gain
        let four_cascade = BTreeMap::from([(gear_sets::CASCADE_MATRIX, 4)]);
        let (b_casc, m_casc) = evaluate_set_bonuses(&four_cascade);
        let casc_ids: Vec<&str> = b_casc.iter().map(|b| b.bonus_id.as_str()).collect();
        assert_eq!(casc_ids, vec![CASCADE_MATRIX_2PC_ID, CASCADE_MATRIX_4PC_ID]);
        assert!((m_casc.chain_trigger_dmg - 0.35).abs() < 1e-5);
        assert!((m_casc.energy_gain - 0.20).abs() < 1e-5);
    }

    #[test]
    fn chain_synergy_detects_full_4_of_4_and_partial_or_broken_chains() {
        let mut raiden = sample_raiden();
        let reiko = sample_companion("reiko", OperativeArchetype::Infiltrator, CombatVerb::Chain, 10, 3);
        let jinx = sample_companion("jinx", OperativeArchetype::TechHacker, CombatVerb::Trigger, 10, 3);
        let xenon = sample_companion("xenon", OperativeArchetype::HeavySentinel, CombatVerb::Execute, 10, 3);

        // 4/4 full chain: Raiden (Displace) -> Reiko (Chain) -> Jinx (Trigger) -> Xenon (Execute)
        let full = evaluate_chain_synergy(&raiden, &[Some(&reiko), Some(&jinx), Some(&xenon)]);
        assert_eq!(full.active_count, 4);
        assert_eq!(full.status_label, "4/4 ACTIVE");
        assert!(full.is_full_chain);
        assert!(full.links.iter().all(|link| link.active));

        // 3/4 partial squad (Slot D empty)
        let partial_3 = evaluate_chain_synergy(&raiden, &[Some(&reiko), Some(&jinx), None]);
        assert_eq!(partial_3.active_count, 3);
        assert_eq!(partial_3.status_label, "3/4 ACTIVE");
        assert!(!partial_3.is_full_chain);
        assert!(!partial_3.links[2].active);

        // 2/4 broken chain (Xenon in Slot B uses Execute, terminating C and D)
        let broken = evaluate_chain_synergy(&raiden, &[Some(&xenon), Some(&reiko), Some(&jinx)]);
        assert_eq!(broken.active_count, 2);
        assert_eq!(broken.status_label, "2/4 ACTIVE");
        assert!(!broken.is_full_chain);
        assert!(broken.links[0].active);
        assert!(!broken.links[1].active);
        assert!(!broken.links[2].active);

        // 1/4 empty B/C/D
        let solo = evaluate_chain_synergy(&raiden, &[None, None, None]);
        assert_eq!(solo.active_count, 1);
        assert_eq!(solo.status_label, "1/4 ACTIVE");

        // 0/4 if Raiden has neither opener sequence nor protocols
        raiden.starter_combo_sequence.clear();
        raiden.equipped_trigger_protocols.clear();
        let zero = evaluate_chain_synergy(&raiden, &[Some(&reiko), Some(&jinx), Some(&xenon)]);
        assert_eq!(zero.active_count, 0);
        assert_eq!(zero.status_label, "0/4 ACTIVE");
        assert!(zero.links.iter().all(|link| !link.active));
    }

    #[test]
    fn squad_power_rewards_full_chain_synergy_over_broken_order() {
        let raiden = sample_raiden();
        let companions = vec![
            sample_companion("reiko", OperativeArchetype::Infiltrator, CombatVerb::Chain, 10, 3),
            sample_companion("jinx", OperativeArchetype::TechHacker, CombatVerb::Trigger, 10, 3),
            sample_companion("xenon", OperativeArchetype::HeavySentinel, CombatVerb::Execute, 10, 3),
        ];

        let synced_preset = default_preset([Some("reiko"), Some("jinx"), Some("xenon")]);
        let broken_preset = default_preset([Some("xenon"), Some("reiko"), Some("jinx")]);

        let synced = compile_squad(&synced_preset, &raiden, &companions, &[]);
        let broken = compile_squad(&broken_preset, &raiden, &companions, &[]);

        assert_eq!(synced.synergy.active_count, 4);
        assert_eq!(broken.synergy.active_count, 2);
        assert!(synced.squad_power > broken.squad_power);
    }
}
