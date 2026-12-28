pub mod combat_service;
pub mod gear_service;
pub mod hero_catalog;
pub mod stamina;
pub mod stat_compiler;

pub use combat_service::{
    build_combat_input_contract, build_enemy_wave, compute_combat_rewards, generate_seed_salt,
    generate_session_id, is_stage_unlocked_for_combat, seed_from_replay_seed,
    validate_combat_output, COMBAT_CONTRACT_VERSION, FTUE_STAGE_ID, MAX_ALLOWED_COMBO_CHAIN,
    MAX_ALLOWED_TURNS, MAX_STARS,
};
pub use gear_service::{
    apply_enhancement_step, craft_gear_from_recipe, dismantle_yield, enhance_cost,
    evaluate_dismantle, find_forge_recipe, forge_recipes_catalog, initial_substat_count,
    is_enhance_milestone, rarity_multiplier, rarity_rank, score_gear_item,
    select_best_auto_equip_loadout, DismantlePlan, DismantleSkip, EnhancementOutcome,
    ENHANCE_MILESTONES, MAX_DISMANTLE_BATCH, MAX_ENHANCE_LEVEL, MAX_SUB_STATS, MIN_ENHANCE_LEVEL,
};
pub use hero_catalog::{
    build_operative_instance, find_hero_template, find_skill_module, list_hero_catalog,
    list_skill_modules, HeroCatalogEntry, SkillModuleDef, RAIDEN_SKILL_MODULES,
};
pub use stamina::{
    deduct_stamina, recalculate_stamina, seconds_until_next_stamina, STAMINA_REGEN_INTERVAL_SECS,
};
pub use stat_compiler::{
    compile_operative, compile_raiden, compile_squad, compute_operative_power,
    evaluate_chain_synergy, evaluate_set_bonuses, find_skill_node, ActiveSetBonus,
    ChainLinkStatus, ChainSynergyReport, CompiledOperativeDetail, CompiledSquad, SkillNodeDef,
    CASCADE_MATRIX_2PC_ID, CASCADE_MATRIX_4PC_ID, GHOST_PROTOCOL_2PC_ID, GHOST_PROTOCOL_4PC_ID,
    RAIDEN_SKILL_TREE,
};
