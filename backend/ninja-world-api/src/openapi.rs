use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::app::HealthResponse;
use crate::error::{ErrorBody, ErrorEnvelope};
use crate::middleware::TokenPair;
use crate::models::{
    AccountStatus, AuthLink, AuthProvider, BattlePrefs, CampaignProgress, CombatInputContract,
    CombatOutputContract, CombatVerb, CompiledOperativePayload, CustomHeroProfile,
    CustomSkillLoadout, CustomSkillSlot, CyberGearInstance, FormationPosition, GearForgeRecipe, GearRarity, GearSlot, GearSubStat,
    LootReward, OperativeArchetype, OperativeCombatAnalytics, OperativeInstance, OutcomeEvaluation,
    OutcomeStatus, PerformanceTelemetry, PlayerAccount, PlayerSettings, PromoRedemption,
    SquadPreset, StageDefinition, StageMasteryCriteria, StatBlock, StatType, UserRole,
};
use crate::routes::admin::{
    AdminMeResponse, AdminPlayerSummary, AdminPlayersListResponse, GrantHeroRequest,
    GrantHeroResponse, HeroCatalogResponse, RevokeHeroResponse, UpdatePlayerRoleRequest,
    UpdatePlayerRoleResponse,
};
use crate::routes::auth::{
    AuthResponse, GoogleLoginRequest, GuestAuthRequest, LinkProviderRequest, LinkProviderResponse,
    LogoutResponse, OAuthLoginRequest, RefreshTokenRequest, WebAuthConfigResponse,
};
use crate::routes::campaign::{
    CampaignSectorView, CampaignStageView, CampaignStagesResponse, CampaignSweepRequest,
    CampaignSweepResponse, StageRewardTable,
};
use crate::routes::combat::{
    CompleteCombatRequest, CompleteCombatResponse, StartCombatRequest, StartCombatResponse,
};
use crate::routes::gear::{
    AutoEquipResponse, DismantleGearRequest, DismantleGearResponse, EnhanceGearResponse,
    EquipGearRequest, EquipGearResponse, ForgeGearRequest, ForgeGearResponse, ListGearResponse,
    UpdateGearFlagsRequest, UpdateGearFlagsResponse,
};
use crate::routes::hero::{
    CompanionUpgradeAction, CompanionWithCompiled, HeroesRosterResponse, SkillModuleCatalogEntry,
    SkillNodeCatalogEntry, UnlockSkillNodeRequest, UnlockSkillNodeResponse,
    UpdateRaidenCosmeticsRequest, UpdateRaidenCosmeticsResponse, UpdateRaidenLoadoutRequest,
    UpdateRaidenLoadoutResponse, UpdateRaidenProtocolsRequest, UpdateRaidenProtocolsResponse,
    UpgradeOperativeRequest, UpgradeOperativeResponse,
};
use crate::routes::patcher::{PakPatchChunk, PatchManifestResponse, ServerRegion};
use crate::routes::profile::{
    DeleteAccountResponse, ProfileResponse, RedeemPromoRequest, RedeemPromoResponse,
    UpdateSettingsRequest, UpdateSettingsResponse,
};
use crate::routes::squad::{
    ListSquadPresetsResponse, SquadPresetWithSummary, UpsertSquadPresetRequest,
    UpsertSquadPresetResponse,
};
use crate::services::{
    ActiveSetBonus, ChainLinkStatus, ChainSynergyReport, CompiledOperativeDetail, DismantleSkip,
    EnhancementOutcome, HeroCatalogEntry,
};

/// Compile-time OpenAPI 3.1 specification for the Ninja World API.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Ninja World API",
        description = "Authoritative Rust backend for Ninja World (cyberpunk tactical RPG)"
    ),
    paths(
        crate::app::health_check,
        crate::routes::auth::web_auth_config,
        crate::routes::auth::guest_auth,
        crate::routes::auth::google_login,
        crate::routes::auth::oauth_login,
        crate::routes::auth::link_provider,
        crate::routes::auth::refresh_token,
        crate::routes::auth::logout,
        crate::routes::admin::admin_me,
        crate::routes::admin::get_hero_catalog,
        crate::routes::admin::list_players,
        crate::routes::admin::grant_hero_to_player,
        crate::routes::admin::revoke_hero_from_player,
        crate::routes::admin::update_player_role,
        crate::routes::profile::get_profile,
        crate::routes::profile::update_settings,
        crate::routes::profile::redeem_promo,
        crate::routes::profile::delete_account,
        crate::routes::patcher::get_patch_manifest,
        crate::routes::squad::list_presets,
        crate::routes::squad::upsert_preset,
        crate::routes::hero::get_heroes,
        crate::routes::hero::update_raiden_cosmetics,
        crate::routes::hero::unlock_raiden_skill_node,
        crate::routes::hero::update_raiden_protocols,
        crate::routes::hero::update_raiden_loadout,
        crate::routes::hero::upgrade_operative,
        crate::routes::gear::list_gear,
        crate::routes::gear::equip_gear,
        crate::routes::gear::auto_equip_gear,
        crate::routes::gear::enhance_gear,
        crate::routes::gear::forge_gear,
        crate::routes::gear::update_gear_flags,
        crate::routes::gear::dismantle_gear,
        crate::routes::campaign::get_campaign_stages,
        crate::routes::campaign::sweep_campaign_stage,
        crate::routes::combat::start_combat,
        crate::routes::combat::complete_combat,
    ),
    components(schemas(
        HealthResponse,
        ErrorEnvelope,
        ErrorBody,
        TokenPair,
        WebAuthConfigResponse,
        GoogleLoginRequest,
        GuestAuthRequest,
        OAuthLoginRequest,
        LinkProviderRequest,
        RefreshTokenRequest,
        AuthResponse,
        LinkProviderResponse,
        LogoutResponse,
        AdminMeResponse,
        HeroCatalogResponse,
        HeroCatalogEntry,
        AdminPlayerSummary,
        AdminPlayersListResponse,
        GrantHeroRequest,
        GrantHeroResponse,
        RevokeHeroResponse,
        UpdatePlayerRoleRequest,
        UpdatePlayerRoleResponse,
        ProfileResponse,
        UpdateSettingsRequest,
        UpdateSettingsResponse,
        RedeemPromoRequest,
        RedeemPromoResponse,
        DeleteAccountResponse,
        PatchManifestResponse,
        PakPatchChunk,
        ServerRegion,
        ListSquadPresetsResponse,
        SquadPresetWithSummary,
        UpsertSquadPresetRequest,
        UpsertSquadPresetResponse,
        ChainSynergyReport,
        ChainLinkStatus,
        ActiveSetBonus,
        HeroesRosterResponse,
        CompanionWithCompiled,
        SkillNodeCatalogEntry,
        SkillModuleCatalogEntry,
        UpdateRaidenCosmeticsRequest,
        UpdateRaidenCosmeticsResponse,
        UnlockSkillNodeRequest,
        UnlockSkillNodeResponse,
        UpdateRaidenLoadoutRequest,
        UpdateRaidenLoadoutResponse,
        UpdateRaidenProtocolsRequest,
        UpdateRaidenProtocolsResponse,
        CompanionUpgradeAction,
        UpgradeOperativeRequest,
        UpgradeOperativeResponse,
        CompiledOperativeDetail,
        CompiledOperativePayload,
        ListGearResponse,
        EquipGearRequest,
        EquipGearResponse,
        AutoEquipResponse,
        EnhanceGearResponse,
        ForgeGearRequest,
        ForgeGearResponse,
        UpdateGearFlagsRequest,
        UpdateGearFlagsResponse,
        DismantleGearRequest,
        DismantleGearResponse,
        GearForgeRecipe,
        EnhancementOutcome,
        DismantleSkip,
        CampaignStagesResponse,
        CampaignSectorView,
        CampaignStageView,
        StageRewardTable,
        CampaignSweepRequest,
        CampaignSweepResponse,
        StageDefinition,
        StageMasteryCriteria,
        LootReward,
        StartCombatRequest,
        StartCombatResponse,
        CompleteCombatRequest,
        CompleteCombatResponse,
        CombatInputContract,
        CombatOutputContract,
        OutcomeEvaluation,
        OutcomeStatus,
        PerformanceTelemetry,
        OperativeCombatAnalytics,
        PlayerAccount,
        UserRole,
        AuthLink,
        AuthProvider,
        AccountStatus,
        PlayerSettings,
        BattlePrefs,
        CustomHeroProfile,
        CustomSkillLoadout,
        CustomSkillSlot,
        OperativeInstance,
        OperativeArchetype,
        StatBlock,
        CombatVerb,
        CyberGearInstance,
        GearSlot,
        GearRarity,
        StatType,
        GearSubStat,
        SquadPreset,
        FormationPosition,
        CampaignProgress,
        PromoRedemption,
    )),
    modifiers(&SecurityAddon),
    tags(
        (name = "System", description = "Service health and diagnostics"),
        (name = "Auth", description = "Guest play, social OAuth, account linking, and JWT lifecycle"),
        (name = "Profile", description = "Player hydration, stamina regen, settings, promo redemption, and account deletion"),
        (name = "Patcher", description = "UE 5.8 differential pak manifest and regional server discovery"),
        (name = "Squad", description = "4-hero tactical squad presets, formation validation, and chain synergy compilation"),
        (name = "Heroes", description = "KAGE-01 Raiden cosmetics, skill tree unlocks, protocols, and companion upgrades"),
        (name = "Gear", description = "Cyber-Gear inventory, equip/auto-equip, +1..+15 enhancement milestones, forging, and bulk dismantle"),
        (name = "Campaign", description = "Project Void sector map, stage progress merge, and 3-star Auto-Sweep"),
        (name = "Combat", description = "Authoritative combat session issuance (INPUT_CONTRACT.JSON) and output validation (OUTPUT_CONTRACT.JSON)"),
        (name = "Admin", description = "ADMIN-only role management, player search, and hero granting endpoints")
    )
)]
pub struct ApiDoc;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            let mut http = Http::new(HttpAuthScheme::Bearer);
            http.bearer_format = Some("JWT".to_string());
            components.add_security_scheme("bearer_auth", SecurityScheme::Http(http));
        }
    }
}
