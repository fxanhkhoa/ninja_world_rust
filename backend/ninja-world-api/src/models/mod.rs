pub mod account;
pub mod campaign;
pub mod combat_contract;
pub mod gear;
pub mod hero;
pub mod squad;

pub use account::{AccountStatus, AuthLink, AuthProvider, PlayerAccount, PlayerWallet, PromoRedemption};
pub use campaign::{CampaignProgress, StageDifficulty, StageStarObjectives};
pub use combat_contract::{
    BattleOutcome, BattleRewardGrant, BattleSession, BattleStatus, CombatActionRecord,
    CombatInputContract, CombatModifier, CombatOutputContract, CombatTeam, CombatVerb,
    CombatantSnapshot, GridCoord, UnitFinalState,
};
pub use gear::{CyberGearInstance, GearRarity, GearSlot, GearStatRoll, StatType};
pub use hero::{
    ClanAffiliation, CustomHeroProfile, HeroAppearance, OperativeInstance, OperativeRole, StatBlock,
};
pub use squad::{FormationPosition, SquadPreset, SquadSlotAssignment};
