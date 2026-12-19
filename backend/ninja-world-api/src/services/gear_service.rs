use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::{AppError, AppResult};
use crate::models::gear::{
    gear_sets, CyberGearInstance, GearForgeRecipe, GearRarity, GearSlot, GearSubStat, StatType,
};

/// Minimum enhancement level for Cyber-Gear instances.
pub const MIN_ENHANCE_LEVEL: u8 = 1;
/// Maximum enhancement level for Cyber-Gear instances.
pub const MAX_ENHANCE_LEVEL: u8 = 15;
/// Maximum procedural sub-stats allowed on a single Cyber-Gear item.
pub const MAX_SUB_STATS: usize = 4;
/// Maximum items accepted in a single bulk dismantle request.
pub const MAX_DISMANTLE_BATCH: usize = 100;
/// Enhancement levels that trigger sub-stat roll or boost milestones.
pub const ENHANCE_MILESTONES: [u8; 5] = [3, 6, 9, 12, 15];

const ALL_SUBSTAT_POOL: [StatType; 12] = [
    StatType::Hp,
    StatType::HpPercent,
    StatType::Atk,
    StatType::AtkPercent,
    StatType::Def,
    StatType::DefPercent,
    StatType::Spd,
    StatType::CritRate,
    StatType::CritDamage,
    StatType::EnergyGain,
    StatType::Penetration,
    StatType::ChainTriggerDmg,
];

/// Returns `true` when `level` is a sub-stat milestone (`+3, +6, +9, +12, +15`).
pub fn is_enhance_milestone(level: u8) -> bool {
    ENHANCE_MILESTONES.contains(&level)
}

/// Numeric tier rank (`1..=5`) for a [`GearRarity`].
pub const fn rarity_rank(rarity: GearRarity) -> u8 {
    match rarity {
        GearRarity::Standard => 1,
        GearRarity::Prototype => 2,
        GearRarity::Military => 3,
        GearRarity::Syndicate => 4,
        GearRarity::VoidTech => 5,
    }
}

/// Base stat multiplier scaled by [`GearRarity`].
pub const fn rarity_multiplier(rarity: GearRarity) -> f32 {
    match rarity {
        GearRarity::Standard => 1.0,
        GearRarity::Prototype => 1.25,
        GearRarity::Military => 1.55,
        GearRarity::Syndicate => 1.90,
        GearRarity::VoidTech => 2.35,
    }
}

/// Number of initial procedural sub-stats rolled when forging an item of `rarity`.
pub const fn initial_substat_count(rarity: GearRarity) -> usize {
    match rarity {
        GearRarity::Standard => 1,
        GearRarity::Prototype => 1,
        GearRarity::Military => 2,
        GearRarity::Syndicate => 3,
        GearRarity::VoidTech => 4,
    }
}

/// Result summary emitted by a single Cyber-Gear enhancement step.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EnhancementOutcome {
    pub previous_level: u8,
    pub new_level: u8,
    pub milestone_triggered: bool,
    pub main_stat_delta: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolled_substat: Option<GearSubStat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boosted_substat: Option<GearSubStat>,
}

/// Explanation for an item skipped during a bulk dismantle request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DismantleSkip {
    pub gear_id: String,
    pub reason: String,
}

/// Server-computed dismantle execution plan separating eligible items from protected/missing items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DismantlePlan {
    pub eligible_gear_ids: Vec<String>,
    pub skipped: Vec<DismantleSkip>,
    pub total_credits: i64,
    pub total_cyber_parts: i64,
}

/// Lightweight deterministic PRNG (`SplitMix64`) to avoid extra crate dependencies.
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_f32(&mut self) -> f32 {
        let bits = self.next_u64() >> 40;
        (bits as f32) / ((1_u32 << 24) as f32)
    }

    fn gen_range_usize(&mut self, len: usize) -> usize {
        if len <= 1 {
            0
        } else {
            (self.next_u64() as usize) % len
        }
    }
}

/// Computes `(credits, cyber_parts)` required to enhance a gear item from `current_level` to `current_level + 1`.
pub fn enhance_cost(current_level: u8, rarity: GearRarity) -> AppResult<(i64, i64)> {
    if current_level >= MAX_ENHANCE_LEVEL {
        return Err(AppError::BadRequest(format!(
            "Cyber-Gear is already at maximum enhancement level (+{MAX_ENHANCE_LEVEL})"
        )));
    }
    let next = i64::from(current_level) + 1;
    let tier = i64::from(rarity_rank(rarity));
    Ok((300 * next * tier, 5 * next * tier))
}

/// Applies one enhancement step (`+1`) and rolls/boosts a procedural sub-stat at milestone levels (`+3/+6/+9/+12/+15`).
pub fn apply_enhancement_step(
    gear: &mut CyberGearInstance,
    seed: u64,
    now: DateTime<Utc>,
) -> AppResult<EnhancementOutcome> {
    if gear.enhance_level >= MAX_ENHANCE_LEVEL {
        return Err(AppError::BadRequest(format!(
            "Cyber-Gear is already at maximum enhancement level (+{MAX_ENHANCE_LEVEL})"
        )));
    }

    let previous_level = gear.enhance_level;
    let new_level = previous_level + 1;
    let main_stat_delta = main_stat_step(gear.main_stat_type, gear.rarity);

    gear.enhance_level = new_level;
    gear.main_stat_value = round_stat_value(
        gear.main_stat_type,
        gear.main_stat_value + main_stat_delta,
    );
    gear.updated_at = now;

    let milestone_triggered = is_enhance_milestone(new_level);
    let mut rolled_substat = None;
    let mut boosted_substat = None;

    if milestone_triggered {
        let mut rng = SplitMix64::new(seed ^ u64::from(new_level).rotate_left(17));
        if gear.sub_stats.len() < MAX_SUB_STATS {
            let candidates: Vec<StatType> = ALL_SUBSTAT_POOL
                .iter()
                .copied()
                .filter(|st| {
                    *st != gear.main_stat_type
                        && !gear.sub_stats.iter().any(|sub| sub.stat_type == *st)
                })
                .collect();

            if !candidates.is_empty() {
                let picked = candidates[rng.gen_range_usize(candidates.len())];
                let value = roll_substat_value(picked, gear.rarity, &mut rng);
                let substat = GearSubStat {
                    stat_type: picked,
                    value,
                };
                gear.sub_stats.push(substat.clone());
                rolled_substat = Some(substat);
            }
        } else {
            let idx = rng.gen_range_usize(gear.sub_stats.len());
            let stat_type = gear.sub_stats[idx].stat_type;
            let boost = roll_substat_value(stat_type, gear.rarity, &mut rng);
            let new_val = round_stat_value(stat_type, gear.sub_stats[idx].value + boost);
            gear.sub_stats[idx].value = new_val;
            boosted_substat = Some(GearSubStat {
                stat_type,
                value: boost,
            });
        }
    }

    Ok(EnhancementOutcome {
        previous_level,
        new_level,
        milestone_triggered,
        main_stat_delta,
        rolled_substat,
        boosted_substat,
    })
}

/// Returns the static catalog of Cyber-Gear forge recipes covering all 6 slots and both core sets.
pub fn forge_recipes_catalog() -> Vec<GearForgeRecipe> {
    vec![
        GearForgeRecipe {
            recipe_id: "recipe_ghost_blade".to_string(),
            display_name: "Ghost Protocol Plasma Blade".to_string(),
            slot: GearSlot::PlasmaBlade,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            min_rarity: GearRarity::Military,
            blueprint_cost: 1,
            trigger_chip_cost: 2,
            credit_cost: 3_000,
        },
        GearForgeRecipe {
            recipe_id: "recipe_ghost_rig".to_string(),
            display_name: "Ghost Protocol Stealth Rig".to_string(),
            slot: GearSlot::StealthRig,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            min_rarity: GearRarity::Military,
            blueprint_cost: 1,
            trigger_chip_cost: 2,
            credit_cost: 3_000,
        },
        GearForgeRecipe {
            recipe_id: "recipe_ghost_boots".to_string(),
            display_name: "Ghost Protocol Thruster Boots".to_string(),
            slot: GearSlot::ThrusterBoots,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            min_rarity: GearRarity::Syndicate,
            blueprint_cost: 2,
            trigger_chip_cost: 3,
            credit_cost: 5_000,
        },
        GearForgeRecipe {
            recipe_id: "recipe_ghost_implant".to_string(),
            display_name: "Ghost Protocol Cyber-Implant".to_string(),
            slot: GearSlot::CyberImplant,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            min_rarity: GearRarity::Military,
            blueprint_cost: 1,
            trigger_chip_cost: 2,
            credit_cost: 3_000,
        },
        GearForgeRecipe {
            recipe_id: "recipe_cascade_visor".to_string(),
            display_name: "Cascade Matrix Neural Visor".to_string(),
            slot: GearSlot::NeuralVisor,
            set_id: Some(gear_sets::CASCADE_MATRIX.to_string()),
            min_rarity: GearRarity::Syndicate,
            blueprint_cost: 2,
            trigger_chip_cost: 3,
            credit_cost: 5_000,
        },
        GearForgeRecipe {
            recipe_id: "recipe_cascade_core".to_string(),
            display_name: "Cascade Matrix Protocol Core".to_string(),
            slot: GearSlot::ProtocolCore,
            set_id: Some(gear_sets::CASCADE_MATRIX.to_string()),
            min_rarity: GearRarity::Syndicate,
            blueprint_cost: 2,
            trigger_chip_cost: 3,
            credit_cost: 5_000,
        },
    ]
}

/// Finds a forge recipe by `recipe_id` (case-sensitive canonical ID).
pub fn find_forge_recipe(recipe_id: &str) -> Option<GearForgeRecipe> {
    forge_recipes_catalog()
        .into_iter()
        .find(|recipe| recipe.recipe_id == recipe_id)
}

/// Crafts a new [`CyberGearInstance`] from a recipe with rarity-scaled main stat and distinct procedural sub-stats.
pub fn craft_gear_from_recipe(
    recipe: &GearForgeRecipe,
    user_id: &str,
    gear_id: String,
    seed: u64,
    now: DateTime<Utc>,
) -> CyberGearInstance {
    let mut rng = SplitMix64::new(seed);
    let rarity = if rng.next_f32() < 0.15 {
        upgrade_rarity_one_tier(recipe.min_rarity)
    } else {
        recipe.min_rarity
    };

    let main_stat_type = canonical_main_stat_for_slot(recipe.slot);
    let main_stat_value = base_main_stat_value(main_stat_type, rarity);

    let sub_count = initial_substat_count(rarity);
    let mut pool: Vec<StatType> = ALL_SUBSTAT_POOL
        .iter()
        .copied()
        .filter(|st| *st != main_stat_type)
        .collect();
    let mut sub_stats = Vec::with_capacity(sub_count);
    for _ in 0..sub_count {
        if pool.is_empty() {
            break;
        }
        let idx = rng.gen_range_usize(pool.len());
        let stat_type = pool.remove(idx);
        let value = roll_substat_value(stat_type, rarity, &mut rng);
        sub_stats.push(GearSubStat { stat_type, value });
    }

    let prefix = match rarity {
        GearRarity::Standard => "Standard",
        GearRarity::Prototype => "Prototype",
        GearRarity::Military => "Military",
        GearRarity::Syndicate => "Syndicate",
        GearRarity::VoidTech => "Void-Tech",
    };

    CyberGearInstance {
        gear_id,
        user_id: user_id.to_string(),
        display_name: format!("{prefix} {}", recipe.display_name),
        slot: recipe.slot,
        set_id: recipe.set_id.clone(),
        rarity,
        enhance_level: MIN_ENHANCE_LEVEL,
        main_stat_type,
        main_stat_value,
        sub_stats,
        owner_operative_id: None,
        is_locked: false,
        is_favorite: false,
        acquired_at: now,
        updated_at: now,
    }
}

/// Computes a deterministic tactical quality score for ranking Cyber-Gear pieces during auto-equip.
pub fn score_gear_item(gear: &CyberGearInstance) -> f32 {
    let base = rarity_multiplier(gear.rarity) * 40.0 + f32::from(gear.enhance_level) * 6.0;
    let main_score = stat_weight(gear.main_stat_type, gear.main_stat_value);
    let sub_score: f32 = gear
        .sub_stats
        .iter()
        .map(|s| stat_weight(s.stat_type, s.value))
        .sum();
    base + main_score + sub_score
}

/// Selects the optimal 6-slot loadout for `target_operative_id` using only unequipped items or items already owned by `target_operative_id`.
pub fn select_best_auto_equip_loadout(
    target_operative_id: &str,
    current_gear_ids: &[Option<String>; 6],
    inventory: &[CyberGearInstance],
) -> [Option<String>; 6] {
    let mut selected: [Option<String>; 6] = Default::default();
    let mut set_counts: BTreeMap<&str, u8> = BTreeMap::new();

    for slot in GearSlot::ALL {
        let mut candidates: Vec<&CyberGearInstance> = inventory
            .iter()
            .filter(|item| {
                item.slot == slot
                    && match item.owner_operative_id.as_deref() {
                        None => true,
                        Some(owner) => owner == target_operative_id,
                    }
            })
            .collect();

        if candidates.is_empty() {
            // Preserve valid existing reference only if it isn't stolen from another operative.
            if let Some(existing_id) = current_gear_ids[slot.as_index()].as_deref() {
                if let Some(item) = inventory.iter().find(|g| g.gear_id == existing_id) {
                    if item.slot == slot
                        && item
                            .owner_operative_id
                            .as_deref()
                            .is_none_or(|o| o == target_operative_id)
                    {
                        selected[slot.as_index()] = Some(item.gear_id.clone());
                        if let Some(set_id) = item.set_id.as_deref() {
                            *set_counts.entry(set_id).or_insert(0) += 1;
                        }
                    }
                }
            }
            continue;
        }

        candidates.sort_by(|a, b| {
            let score_a = score_gear_item(a) + set_synergy_bonus(a.set_id.as_deref(), &set_counts);
            let score_b = score_gear_item(b) + set_synergy_bonus(b.set_id.as_deref(), &set_counts);
            score_b
                .total_cmp(&score_a)
                .then_with(|| a.gear_id.cmp(&b.gear_id))
        });

        let best = candidates[0];
        selected[slot.as_index()] = Some(best.gear_id.clone());
        if let Some(set_id) = best.set_id.as_deref() {
            *set_counts.entry(set_id).or_insert(0) += 1;
        }
    }

    selected
}

/// Computes `(credits, cyber_parts)` salvage yield for dismantling a single Cyber-Gear item.
pub fn dismantle_yield(gear: &CyberGearInstance) -> (i64, i64) {
    let tier = i64::from(rarity_rank(gear.rarity));
    let enh = i64::from(gear.enhance_level.saturating_sub(1));
    let credits = 250 * tier + 100 * enh * tier;
    let cyber_parts = 10 * tier + 4 * enh * tier;
    (credits, cyber_parts)
}

/// Validates and plans a bulk dismantle request, skipping locked, favorite, equipped, and missing items.
pub fn evaluate_dismantle(
    requested_ids: &[String],
    inventory: &[CyberGearInstance],
) -> AppResult<DismantlePlan> {
    if requested_ids.is_empty() {
        return Err(AppError::BadRequest(
            "gear_ids cannot be empty for dismantle".to_string(),
        ));
    }
    if requested_ids.len() > MAX_DISMANTLE_BATCH {
        return Err(AppError::BadRequest(format!(
            "Cannot dismantle more than {MAX_DISMANTLE_BATCH} items per request"
        )));
    }

    let gear_by_id: HashMap<&str, &CyberGearInstance> = inventory
        .iter()
        .map(|g| (g.gear_id.as_str(), g))
        .collect();

    let mut seen = HashSet::with_capacity(requested_ids.len());
    let mut eligible_gear_ids = Vec::new();
    let mut skipped = Vec::new();
    let mut total_credits: i64 = 0;
    let mut total_cyber_parts: i64 = 0;

    for raw_id in requested_ids {
        let gear_id = raw_id.trim();
        if gear_id.is_empty() {
            return Err(AppError::BadRequest(
                "gear_ids cannot contain empty strings".to_string(),
            ));
        }
        if !seen.insert(gear_id) {
            continue;
        }

        let Some(item) = gear_by_id.get(gear_id).copied() else {
            skipped.push(DismantleSkip {
                gear_id: gear_id.to_string(),
                reason: "not_found".to_string(),
            });
            continue;
        };
        if item.owner_operative_id.is_some() {
            skipped.push(DismantleSkip {
                gear_id: gear_id.to_string(),
                reason: "equipped".to_string(),
            });
            continue;
        }
        if item.is_locked {
            skipped.push(DismantleSkip {
                gear_id: gear_id.to_string(),
                reason: "locked".to_string(),
            });
            continue;
        }
        if item.is_favorite {
            skipped.push(DismantleSkip {
                gear_id: gear_id.to_string(),
                reason: "favorite".to_string(),
            });
            continue;
        }

        let (credits, parts) = dismantle_yield(item);
        total_credits += credits;
        total_cyber_parts += parts;
        eligible_gear_ids.push(gear_id.to_string());
    }

    Ok(DismantlePlan {
        eligible_gear_ids,
        skipped,
        total_credits,
        total_cyber_parts,
    })
}

const fn upgrade_rarity_one_tier(rarity: GearRarity) -> GearRarity {
    match rarity {
        GearRarity::Standard => GearRarity::Prototype,
        GearRarity::Prototype => GearRarity::Military,
        GearRarity::Military => GearRarity::Syndicate,
        GearRarity::Syndicate | GearRarity::VoidTech => GearRarity::VoidTech,
    }
}

const fn canonical_main_stat_for_slot(slot: GearSlot) -> StatType {
    match slot {
        GearSlot::PlasmaBlade => StatType::Atk,
        GearSlot::StealthRig => StatType::Hp,
        GearSlot::NeuralVisor => StatType::CritRate,
        GearSlot::ThrusterBoots => StatType::Spd,
        GearSlot::CyberImplant => StatType::AtkPercent,
        GearSlot::ProtocolCore => StatType::ChainTriggerDmg,
    }
}

fn base_main_stat_value(stat_type: StatType, rarity: GearRarity) -> f32 {
    let mult = rarity_multiplier(rarity);
    let raw = match stat_type {
        StatType::Hp => 80.0 * mult,
        StatType::HpPercent => 0.06 * mult,
        StatType::Atk => 22.0 * mult,
        StatType::AtkPercent => 0.06 * mult,
        StatType::Def => 18.0 * mult,
        StatType::DefPercent => 0.06 * mult,
        StatType::Spd => 6.0 * mult,
        StatType::CritRate => 0.05 * mult,
        StatType::CritDamage => 0.10 * mult,
        StatType::EnergyGain => 0.07 * mult,
        StatType::Penetration => 0.05 * mult,
        StatType::ChainTriggerDmg => 0.08 * mult,
    };
    round_stat_value(stat_type, raw)
}

fn main_stat_step(stat_type: StatType, rarity: GearRarity) -> f32 {
    let mult = rarity_multiplier(rarity);
    let raw = match stat_type {
        StatType::Hp => 16.0 * mult,
        StatType::HpPercent => 0.015 * mult,
        StatType::Atk => 5.0 * mult,
        StatType::AtkPercent => 0.015 * mult,
        StatType::Def => 4.0 * mult,
        StatType::DefPercent => 0.015 * mult,
        StatType::Spd => 1.2 * mult,
        StatType::CritRate => 0.01 * mult,
        StatType::CritDamage => 0.02 * mult,
        StatType::EnergyGain => 0.015 * mult,
        StatType::Penetration => 0.01 * mult,
        StatType::ChainTriggerDmg => 0.018 * mult,
    };
    round_stat_value(stat_type, raw)
}

fn roll_substat_value(stat_type: StatType, rarity: GearRarity, rng: &mut SplitMix64) -> f32 {
    let mult = rarity_multiplier(rarity);
    let variance = 0.8 + rng.next_f32() * 0.4;
    let raw = match stat_type {
        StatType::Hp => 24.0 * mult * variance,
        StatType::HpPercent => 0.03 * mult * variance,
        StatType::Atk => 6.0 * mult * variance,
        StatType::AtkPercent => 0.03 * mult * variance,
        StatType::Def => 6.0 * mult * variance,
        StatType::DefPercent => 0.03 * mult * variance,
        StatType::Spd => 2.5 * mult * variance,
        StatType::CritRate => 0.025 * mult * variance,
        StatType::CritDamage => 0.05 * mult * variance,
        StatType::EnergyGain => 0.03 * mult * variance,
        StatType::Penetration => 0.025 * mult * variance,
        StatType::ChainTriggerDmg => 0.04 * mult * variance,
    };
    round_stat_value(stat_type, raw)
}

fn round_stat_value(stat_type: StatType, value: f32) -> f32 {
    match stat_type {
        StatType::Hp | StatType::Atk | StatType::Def | StatType::Spd => value.round(),
        _ => (value * 1_000.0).round() / 1_000.0,
    }
}

fn stat_weight(stat_type: StatType, value: f32) -> f32 {
    match stat_type {
        StatType::Hp => value * 0.25,
        StatType::HpPercent => value * 240.0,
        StatType::Atk => value * 1.4,
        StatType::AtkPercent => value * 320.0,
        StatType::Def => value * 0.9,
        StatType::DefPercent => value * 200.0,
        StatType::Spd => value * 3.2,
        StatType::CritRate => value * 450.0,
        StatType::CritDamage => value * 240.0,
        StatType::EnergyGain => value * 260.0,
        StatType::Penetration => value * 360.0,
        StatType::ChainTriggerDmg => value * 380.0,
    }
}

fn set_synergy_bonus(set_id: Option<&str>, set_counts: &BTreeMap<&str, u8>) -> f32 {
    let Some(set_id) = set_id else {
        return 0.0;
    };
    let current = *set_counts.get(set_id).unwrap_or(&0);
    match current {
        1 | 3 => 35.0, // rewards completing 2pc or 4pc set bonus
        0 | 2 => 10.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn sample_gear(
        gear_id: &str,
        slot: GearSlot,
        set_id: Option<&str>,
        rarity: GearRarity,
        enhance_level: u8,
        owner: Option<&str>,
    ) -> CyberGearInstance {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        CyberGearInstance {
            gear_id: gear_id.to_string(),
            user_id: "usr_test".to_string(),
            display_name: gear_id.to_string(),
            slot,
            set_id: set_id.map(str::to_string),
            rarity,
            enhance_level,
            main_stat_type: canonical_main_stat_for_slot(slot),
            main_stat_value: base_main_stat_value(canonical_main_stat_for_slot(slot), rarity),
            sub_stats: vec![GearSubStat {
                stat_type: StatType::Spd,
                value: 4.0,
            }],
            owner_operative_id: owner.map(str::to_string),
            is_locked: false,
            is_favorite: false,
            acquired_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn enhance_milestones_at_3_6_9_12_15_roll_new_substats_then_boost_existing() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 10, 0, 0).unwrap();
        let mut gear = sample_gear(
            "g_blade",
            GearSlot::PlasmaBlade,
            Some(gear_sets::GHOST_PROTOCOL),
            GearRarity::Prototype,
            1,
            None,
        );
        let initial_main = gear.main_stat_value;
        let mut milestone_levels = Vec::new();
        let mut rolled_count = 0_usize;
        let mut boosted_count = 0_usize;

        for step in 0..14_u64 {
            let outcome = apply_enhancement_step(&mut gear, 42 + step, now).unwrap();
            assert_eq!(outcome.new_level, outcome.previous_level + 1);
            if outcome.milestone_triggered {
                milestone_levels.push(outcome.new_level);
                if outcome.rolled_substat.is_some() {
                    rolled_count += 1;
                }
                if outcome.boosted_substat.is_some() {
                    boosted_count += 1;
                }
            } else {
                assert!(outcome.rolled_substat.is_none());
                assert!(outcome.boosted_substat.is_none());
            }
        }

        assert_eq!(gear.enhance_level, 15);
        assert!(gear.main_stat_value > initial_main);
        assert_eq!(milestone_levels, vec![3, 6, 9, 12, 15]);
        assert_eq!(gear.sub_stats.len(), MAX_SUB_STATS);
        // Started with 1 substat -> +3/+6/+9 roll 3 new substats, +12/+15 boost existing ones.
        assert_eq!(rolled_count, 3);
        assert_eq!(boosted_count, 2);

        // Verify all substat types stay distinct and exclude main_stat_type.
        let mut seen = HashSet::new();
        for sub in &gear.sub_stats {
            assert_ne!(sub.stat_type, gear.main_stat_type);
            assert!(seen.insert(sub.stat_type));
        }
    }

    #[test]
    fn enhance_cost_and_cap_validation_rejects_above_15() {
        assert_eq!(enhance_cost(1, GearRarity::Standard).unwrap(), (600, 10));
        assert_eq!(enhance_cost(14, GearRarity::VoidTech).unwrap(), (22_500, 375));
        assert!(matches!(
            enhance_cost(15, GearRarity::Standard),
            Err(AppError::BadRequest(_))
        ));

        let now = Utc::now();
        let mut maxed = sample_gear(
            "g_max",
            GearSlot::StealthRig,
            None,
            GearRarity::VoidTech,
            15,
            None,
        );
        assert!(matches!(
            apply_enhancement_step(&mut maxed, 7, now),
            Err(AppError::BadRequest(_))
        ));
    }

    #[test]
    fn forge_recipe_crafts_valid_gear_with_rarity_scaled_stats_and_distinct_substats() {
        let recipes = forge_recipes_catalog();
        assert_eq!(recipes.len(), 6);

        let core_recipe = find_forge_recipe("recipe_cascade_core").expect("cascade core recipe");
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 11, 0, 0).unwrap();
        let crafted = craft_gear_from_recipe(&core_recipe, "usr_test", "g_forged_1".to_string(), 99, now);

        assert_eq!(crafted.slot, GearSlot::ProtocolCore);
        assert_eq!(crafted.set_id.as_deref(), Some(gear_sets::CASCADE_MATRIX));
        assert_eq!(crafted.enhance_level, 1);
        assert!(rarity_rank(crafted.rarity) >= rarity_rank(core_recipe.min_rarity));
        assert_eq!(crafted.sub_stats.len(), initial_substat_count(crafted.rarity));
        assert!(crafted.owner_operative_id.is_none());
        assert!(!crafted.is_locked);
        assert!(!crafted.is_favorite);

        let mut seen = HashSet::new();
        for sub in &crafted.sub_stats {
            assert_ne!(sub.stat_type, crafted.main_stat_type);
            assert!(seen.insert(sub.stat_type));
        }
    }

    #[test]
    fn auto_equip_selects_highest_scoring_unequipped_gear_without_stealing_other_operatives_gear() {
        let weak_blade = sample_gear(
            "blade_weak",
            GearSlot::PlasmaBlade,
            Some(gear_sets::GHOST_PROTOCOL),
            GearRarity::Standard,
            1,
            Some("raiden"),
        );
        let strong_free_blade = sample_gear(
            "blade_strong_free",
            GearSlot::PlasmaBlade,
            Some(gear_sets::GHOST_PROTOCOL),
            GearRarity::Syndicate,
            9,
            None,
        );
        let mut reiko_void_blade = sample_gear(
            "blade_reiko_void",
            GearSlot::PlasmaBlade,
            Some(gear_sets::GHOST_PROTOCOL),
            GearRarity::VoidTech,
            15,
            Some("reiko"),
        );
        reiko_void_blade.is_locked = true;
        reiko_void_blade.is_favorite = true;
        let free_rig = sample_gear(
            "rig_free",
            GearSlot::StealthRig,
            Some(gear_sets::GHOST_PROTOCOL),
            GearRarity::Military,
            3,
            None,
        );

        let mut current: [Option<String>; 6] = Default::default();
        current[GearSlot::PlasmaBlade.as_index()] = Some("blade_weak".to_string());

        let selected = select_best_auto_equip_loadout(
            "raiden",
            &current,
            &[weak_blade, strong_free_blade, reiko_void_blade, free_rig],
        );

        assert_eq!(
            selected[GearSlot::PlasmaBlade.as_index()].as_deref(),
            Some("blade_strong_free")
        );
        assert_eq!(
            selected[GearSlot::StealthRig.as_index()].as_deref(),
            Some("rig_free")
        );
        assert!(selected[GearSlot::NeuralVisor.as_index()].is_none());
    }

    #[test]
    fn dismantle_plan_skips_locked_favorite_and_equipped_items_and_computes_exact_yield() {
        let eligible = sample_gear(
            "g_scrap",
            GearSlot::PlasmaBlade,
            None,
            GearRarity::Military,
            4,
            None,
        );
        let mut locked = sample_gear(
            "g_locked",
            GearSlot::StealthRig,
            None,
            GearRarity::VoidTech,
            15,
            None,
        );
        locked.is_locked = true;
        let mut favorite = sample_gear(
            "g_fav",
            GearSlot::NeuralVisor,
            None,
            GearRarity::Syndicate,
            9,
            None,
        );
        favorite.is_favorite = true;
        let equipped = sample_gear(
            "g_eq",
            GearSlot::ThrusterBoots,
            None,
            GearRarity::Prototype,
            6,
            Some("raiden"),
        );

        let (expected_credits, expected_parts) = dismantle_yield(&eligible);
        let plan = evaluate_dismantle(
            &[
                "g_scrap".to_string(),
                "g_scrap".to_string(), // duplicate ignored
                "g_locked".to_string(),
                "g_fav".to_string(),
                "g_eq".to_string(),
                "g_missing".to_string(),
            ],
            &[eligible, locked, favorite, equipped],
        )
        .unwrap();

        assert_eq!(plan.eligible_gear_ids, vec!["g_scrap".to_string()]);
        assert_eq!(plan.total_credits, expected_credits);
        assert_eq!(plan.total_cyber_parts, expected_parts);
        assert_eq!(
            plan.skipped,
            vec![
                DismantleSkip {
                    gear_id: "g_locked".to_string(),
                    reason: "locked".to_string(),
                },
                DismantleSkip {
                    gear_id: "g_fav".to_string(),
                    reason: "favorite".to_string(),
                },
                DismantleSkip {
                    gear_id: "g_eq".to_string(),
                    reason: "equipped".to_string(),
                },
                DismantleSkip {
                    gear_id: "g_missing".to_string(),
                    reason: "not_found".to_string(),
                },
            ]
        );

        assert!(matches!(
            evaluate_dismantle(&[], &[]),
            Err(AppError::BadRequest(_))
        ));
    }
}
