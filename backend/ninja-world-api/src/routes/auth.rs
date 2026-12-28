use std::collections::BTreeMap;

use axum::body::Bytes;
use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use mongodb::bson::doc;
use mongodb::options::ReturnDocument;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::{issue_token_pair, verify_refresh_token, AuthUser, TokenPair};
use crate::models::{
    gear_sets, AccountStatus, AuthLink, AuthProvider, CampaignProgress, CombatVerb,
    CustomHeroProfile, CustomSkillLoadout, CyberGearInstance, FormationPosition, GearRarity,
    GearSlot, GearSubStat,
    OperativeArchetype, OperativeInstance, PlayerAccount, PlayerSettings, SquadPreset, StatBlock,
    StatType, UserRole,
};

const DEFAULT_OPERATIVE_NAME: &str = "SHADOW_LEAD";

/// Optional payload for creating a zero-friction Guest account.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
pub struct GuestAuthRequest {
    #[serde(default)]
    pub operative_name: Option<String>,
}

/// Social/platform OAuth sign-in request (`google_play`, `apple`, `steam`, `epic`).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OAuthLoginRequest {
    pub provider: AuthProvider,
    pub provider_token: String,
    #[serde(default)]
    pub operative_name: Option<String>,
}

/// Request to upgrade a Guest account or attach an additional social provider.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LinkProviderRequest {
    pub provider: AuthProvider,
    pub provider_token: String,
}

/// Request payload for `POST /v1/auth/google` accepting a Firebase or Google ID token.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GoogleLoginRequest {
    pub id_token: String,
    #[serde(default)]
    pub operative_name: Option<String>,
}

/// Public (non-secret) web authentication configuration consumed by the `/admin` UI.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WebAuthConfigResponse {
    pub google_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firebase_api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firebase_auth_domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firebase_project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firebase_app_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub google_client_id: Option<String>,
}

/// Refresh token rotation payload.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RefreshTokenRequest {
    pub refresh_token: String,
}

/// Response returned by `/v1/auth/guest` and `/v1/auth/oauth`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuthResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub token_type: String,
    pub expires_in: u64,
    pub is_new_account: bool,
    pub player_account: PlayerAccount,
}

/// Response returned by `/v1/auth/link`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LinkProviderResponse {
    pub player_account: PlayerAccount,
}

/// Response returned by `/v1/auth/logout`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LogoutResponse {
    pub status: String,
}

/// Normalized social identity produced by an [`OAuthTokenVerifier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedOAuthIdentity {
    pub provider: AuthProvider,
    pub provider_subject: String,
    pub provider_key: String,
    pub email: Option<String>,
}

/// Pluggable verifier interface for Google Play, Apple, Steam, and Epic OAuth tokens.
pub trait OAuthTokenVerifier: Send + Sync {
    fn verify(&self, provider: AuthProvider, provider_token: &str) -> AppResult<VerifiedOAuthIdentity>;
}

/// Development/Alpha verifier supporting `dev:<subject>[:<email>]`, `mock:<subject>`, or raw subject tokens.
#[derive(Debug, Default, Clone, Copy)]
pub struct DevOAuthVerifier;

impl OAuthTokenVerifier for DevOAuthVerifier {
    fn verify(&self, provider: AuthProvider, provider_token: &str) -> AppResult<VerifiedOAuthIdentity> {
        if provider == AuthProvider::Guest {
            return Err(AppError::Validation(
                "Guest provider cannot be used with social OAuth endpoints".to_string(),
            ));
        }

        let trimmed = provider_token.trim();
        if trimmed.is_empty() {
            return Err(AppError::Validation(
                "provider_token must not be empty".to_string(),
            ));
        }
        if trimmed.starts_with("invalid:") {
            return Err(AppError::Unauthorized(
                "Invalid social OAuth provider token".to_string(),
            ));
        }

        let (subject, email) = if let Some(rest) = trimmed.strip_prefix("dev:") {
            let mut parts = rest.splitn(2, ':');
            let subj = parts.next().unwrap_or_default().trim();
            let mail = parts
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            (subj, mail)
        } else if let Some(rest) = trimmed.strip_prefix("mock:") {
            (rest.trim(), None)
        } else {
            (trimmed, None)
        };

        if subject.is_empty() {
            return Err(AppError::Unauthorized(
                "Invalid social OAuth provider token".to_string(),
            ));
        }

        let slug = provider_slug(provider)?;
        Ok(VerifiedOAuthIdentity {
            provider,
            provider_subject: subject.to_string(),
            provider_key: format!("{slug}:{subject}"),
            email,
        })
    }
}

fn provider_slug(provider: AuthProvider) -> AppResult<&'static str> {
    match provider {
        AuthProvider::GooglePlay => Ok("google_play"),
        AuthProvider::Apple => Ok("apple"),
        AuthProvider::Steam => Ok("steam"),
        AuthProvider::Epic => Ok("epic"),
        AuthProvider::Guest => Err(AppError::Validation(
            "Guest provider has no external OAuth key".to_string(),
        )),
    }
}

/// Complete starter snapshot seeded for every newly created player account.
#[derive(Debug, Clone)]
pub struct StarterSeedBundle {
    pub account: PlayerAccount,
    pub custom_hero: CustomHeroProfile,
    pub operatives: Vec<OperativeInstance>,
    pub gear: Vec<CyberGearInstance>,
    pub squad_preset: SquadPreset,
    pub campaign_progress: CampaignProgress,
}

/// Builds a deterministic, cross-referenced starter entity graph (Raiden + Reiko/Jinx/Xenon + Ghost Protocol & Cascade Matrix gear + Sector 1.1).
pub fn build_starter_seed(
    user_id: String,
    operative_name: String,
    auth_links: Vec<AuthLink>,
    now: DateTime<Utc>,
) -> StarterSeedBundle {
    let account = PlayerAccount {
        user_id: user_id.clone(),
        auth_links,
        operative_name,
        level: 1,
        xp: 0,
        current_stamina: 120,
        max_stamina: 120,
        last_stamina_timestamp: now,
        credits: 10_000,
        cyber_cores: 50,
        cyber_parts: 200,
        blueprints: 3,
        trigger_chips: 6,
        settings_json: PlayerSettings::default(),
        b_completed_ftue: false,
        role: UserRole::Player,
        status: AccountStatus::Active,
        refresh_token_version: 1,
        created_at: now,
        updated_at: now,
        last_login_at: Some(now),
    };

    let gear_blade_id = format!("gear_{}", Uuid::new_v4().simple());
    let gear_rig_id = format!("gear_{}", Uuid::new_v4().simple());
    let gear_boots_id = format!("gear_{}", Uuid::new_v4().simple());
    let gear_visor_id = format!("gear_{}", Uuid::new_v4().simple());
    let gear_core_id = format!("gear_{}", Uuid::new_v4().simple());
    let gear_implant_id = format!("gear_{}", Uuid::new_v4().simple());

    let gear = vec![
        CyberGearInstance {
            gear_id: gear_blade_id.clone(),
            user_id: user_id.clone(),
            display_name: "Ghost Plasma Blade".to_string(),
            slot: GearSlot::PlasmaBlade,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            rarity: GearRarity::Prototype,
            enhance_level: 1,
            main_stat_type: StatType::Atk,
            main_stat_value: 28.0,
            sub_stats: vec![GearSubStat {
                stat_type: StatType::Spd,
                value: 4.0,
            }],
            owner_operative_id: Some("raiden".to_string()),
            is_locked: false,
            is_favorite: true,
            acquired_at: now,
            updated_at: now,
        },
        CyberGearInstance {
            gear_id: gear_rig_id.clone(),
            user_id: user_id.clone(),
            display_name: "Ghost Stealth Rig".to_string(),
            slot: GearSlot::StealthRig,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            rarity: GearRarity::Prototype,
            enhance_level: 1,
            main_stat_type: StatType::Hp,
            main_stat_value: 95.0,
            sub_stats: vec![GearSubStat {
                stat_type: StatType::CritRate,
                value: 0.03,
            }],
            owner_operative_id: Some("raiden".to_string()),
            is_locked: false,
            is_favorite: false,
            acquired_at: now,
            updated_at: now,
        },
        CyberGearInstance {
            gear_id: gear_boots_id,
            user_id: user_id.clone(),
            display_name: "Ghost Thruster Boots".to_string(),
            slot: GearSlot::ThrusterBoots,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            rarity: GearRarity::Standard,
            enhance_level: 1,
            main_stat_type: StatType::Spd,
            main_stat_value: 10.0,
            sub_stats: vec![],
            owner_operative_id: None,
            is_locked: false,
            is_favorite: false,
            acquired_at: now,
            updated_at: now,
        },
        CyberGearInstance {
            gear_id: gear_visor_id.clone(),
            user_id: user_id.clone(),
            display_name: "Cascade Neural Visor".to_string(),
            slot: GearSlot::NeuralVisor,
            set_id: Some(gear_sets::CASCADE_MATRIX.to_string()),
            rarity: GearRarity::Prototype,
            enhance_level: 1,
            main_stat_type: StatType::CritRate,
            main_stat_value: 0.08,
            sub_stats: vec![GearSubStat {
                stat_type: StatType::ChainTriggerDmg,
                value: 0.06,
            }],
            owner_operative_id: Some("reiko".to_string()),
            is_locked: false,
            is_favorite: false,
            acquired_at: now,
            updated_at: now,
        },
        CyberGearInstance {
            gear_id: gear_core_id.clone(),
            user_id: user_id.clone(),
            display_name: "Cascade Protocol Core".to_string(),
            slot: GearSlot::ProtocolCore,
            set_id: Some(gear_sets::CASCADE_MATRIX.to_string()),
            rarity: GearRarity::Prototype,
            enhance_level: 1,
            main_stat_type: StatType::EnergyGain,
            main_stat_value: 0.12,
            sub_stats: vec![GearSubStat {
                stat_type: StatType::Penetration,
                value: 0.05,
            }],
            owner_operative_id: Some("jinx".to_string()),
            is_locked: false,
            is_favorite: false,
            acquired_at: now,
            updated_at: now,
        },
        CyberGearInstance {
            gear_id: gear_implant_id,
            user_id: user_id.clone(),
            display_name: "Cascade Cyber-Implant".to_string(),
            slot: GearSlot::CyberImplant,
            set_id: Some(gear_sets::CASCADE_MATRIX.to_string()),
            rarity: GearRarity::Standard,
            enhance_level: 1,
            main_stat_type: StatType::AtkPercent,
            main_stat_value: 0.08,
            sub_stats: vec![],
            owner_operative_id: None,
            is_locked: false,
            is_favorite: false,
            acquired_at: now,
            updated_at: now,
        },
    ];

    let mut custom_hero = CustomHeroProfile {
        user_id: user_id.clone(),
        operative_id: "raiden".to_string(),
        display_name: "KAGE-01 // RAIDEN".to_string(),
        level: 1,
        xp: 0,
        cosmetic_shader_id: "neo_edo_obsidian".to_string(),
        visor_style_id: "visor_cyan_mk1".to_string(),
        plasma_blade_variant_id: "blade_neon_katana".to_string(),
        unlocked_skill_nodes: vec!["node_kage_protocol_01".to_string()],
        equipped_trigger_protocols: vec!["proto_ignite_displace".to_string()],
        starter_combo_sequence: vec![CombatVerb::Strike, CombatVerb::Displace],
        custom_skill_loadout: CustomSkillLoadout::default(),
        gear_ids: Default::default(),
        base_stats: StatBlock {
            max_hp: 380,
            atk: 46,
            def: 70,
            spd: 89,
            crit_rate: 0.15,
            crit_damage: 1.50,
            energy_gain: 1.0,
            penetration: 0.10,
            starting_energy: 50,
        },
        created_at: now,
        updated_at: now,
    };
    custom_hero.set_equipped_gear(GearSlot::PlasmaBlade, Some(gear_blade_id));
    custom_hero.set_equipped_gear(GearSlot::StealthRig, Some(gear_rig_id));

    let mut reiko = OperativeInstance {
        user_id: user_id.clone(),
        operative_id: "reiko".to_string(),
        display_name: "REIKO".to_string(),
        archetype: OperativeArchetype::Infiltrator,
        rarity: GearRarity::Prototype,
        rank_stars: 3,
        level: 1,
        xp: 0,
        skill_levels: BTreeMap::from([
            ("shadow_kunai".to_string(), 1),
            ("phantom_sever".to_string(), 1),
        ]),
        gear_ids: Default::default(),
        base_hp: 340,
        base_atk: 54,
        base_def: 48,
        base_spd: 98,
        reactive_trigger_verb: CombatVerb::Chain,
        reactive_trigger_desc: "Chains a high-crit kunai volley when an enemy is Displaced.".to_string(),
        passive_synergy_desc: "+10% Squad SPD when paired with KAGE-01 Raiden.".to_string(),
        ultimate_name: "Phantom Sever".to_string(),
        recruited_at: now,
        updated_at: now,
    };
    reiko.set_equipped_gear(GearSlot::NeuralVisor, Some(gear_visor_id));

    let mut jinx = OperativeInstance {
        user_id: user_id.clone(),
        operative_id: "jinx".to_string(),
        display_name: "JINX".to_string(),
        archetype: OperativeArchetype::TechHacker,
        rarity: GearRarity::Prototype,
        rank_stars: 3,
        level: 1,
        xp: 0,
        skill_levels: BTreeMap::from([
            ("neural_breach".to_string(), 1),
            ("blackout_pulse".to_string(), 1),
        ]),
        gear_ids: Default::default(),
        base_hp: 310,
        base_atk: 48,
        base_def: 52,
        base_spd: 94,
        reactive_trigger_verb: CombatVerb::Trigger,
        reactive_trigger_desc: "Detonates EMP overload on enemies hit by a Chain follow-up.".to_string(),
        passive_synergy_desc: "+15% Squad Chain Trigger DMG and +10 Starting Energy.".to_string(),
        ultimate_name: "Zero-Day Blackout".to_string(),
        recruited_at: now,
        updated_at: now,
    };
    jinx.set_equipped_gear(GearSlot::ProtocolCore, Some(gear_core_id));

    let xenon = OperativeInstance {
        user_id: user_id.clone(),
        operative_id: "xenon".to_string(),
        display_name: "XENON".to_string(),
        archetype: OperativeArchetype::HeavySentinel,
        rarity: GearRarity::Prototype,
        rank_stars: 3,
        level: 1,
        xp: 0,
        skill_levels: BTreeMap::from([
            ("aegis_slam".to_string(), 1),
            ("orbital_bastion".to_string(), 1),
        ]),
        gear_ids: Default::default(),
        base_hp: 520,
        base_atk: 40,
        base_def: 92,
        base_spd: 72,
        reactive_trigger_verb: CombatVerb::Execute,
        reactive_trigger_desc: "Executes staggered targets below 30% HP after Trigger ignition.".to_string(),
        passive_synergy_desc: "Grants front-line barrier equal to 12% of Xenon Max HP.".to_string(),
        ultimate_name: "Orbital Bastion".to_string(),
        recruited_at: now,
        updated_at: now,
    };

    let squad_preset = SquadPreset {
        user_id: user_id.clone(),
        preset_id: "preset_01".to_string(),
        preset_name: "Campaign Alpha".to_string(),
        is_active: true,
        slot_a_raiden_id: "raiden".to_string(),
        slots_bcd: [
            Some("reiko".to_string()),
            Some("jinx".to_string()),
            Some("xenon".to_string()),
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
    };

    let campaign_progress = CampaignProgress {
        user_id,
        sector_id: "sector_01".to_string(),
        stage_id: "sector_01_stage_1.1".to_string(),
        unlocked: true,
        best_stars: 0,
        best_combo_chain: 0,
        clear_count: 0,
        first_cleared_at: None,
        last_attempted_at: None,
        updated_at: now,
    };

    StarterSeedBundle {
        account,
        custom_hero,
        operatives: vec![reiko, jinx, xenon],
        gear,
        squad_preset,
        campaign_progress,
    }
}

async fn seed_new_player(state: &AppState, bundle: &StarterSeedBundle) -> AppResult<()> {
    state.player_accounts().insert_one(&bundle.account).await?;
    state
        .custom_hero_profiles()
        .insert_one(&bundle.custom_hero)
        .await?;
    state
        .operative_instances()
        .insert_many(&bundle.operatives)
        .await?;
    state.cyber_gear_instances().insert_many(&bundle.gear).await?;
    state.squad_presets().insert_one(&bundle.squad_preset).await?;
    state
        .campaign_progress()
        .insert_one(&bundle.campaign_progress)
        .await?;

    Ok(())
}

/// Mounts all `/v1/auth/*` endpoints.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/web-config", get(web_auth_config))
        .route("/guest", post(guest_auth))
        .route("/google", post(google_login))
        .route("/oauth", post(oauth_login))
        .route("/link", post(link_provider))
        .route("/refresh", post(refresh_token))
        .route("/logout", post(logout))
}

/// Returns non-secret Firebase / Google Sign-In configuration for the embedded `/admin` UI.
#[utoipa::path(
    get,
    path = "/v1/auth/web-config",
    tag = "Auth",
    summary = "Get public Google/Firebase web authentication configuration",
    responses(
        (status = 200, description = "Public web auth configuration", body = WebAuthConfigResponse),
    )
)]
pub(crate) async fn web_auth_config(
    State(state): State<AppState>,
) -> Json<WebAuthConfigResponse> {
    let cfg = &state.config;
    let google_enabled = cfg.firebase_api_key.is_some() || cfg.google_client_id.is_some();
    Json(WebAuthConfigResponse {
        google_enabled,
        firebase_api_key: cfg.firebase_api_key.clone(),
        firebase_auth_domain: cfg.firebase_auth_domain.clone(),
        firebase_project_id: cfg.firebase_project_id.clone(),
        firebase_app_id: cfg.firebase_app_id.clone(),
        google_client_id: cfg.google_client_id.clone(),
    })
}

/// Authenticates via a Firebase Auth ID token or Google OAuth ID token.
#[utoipa::path(
    post,
    path = "/v1/auth/google",
    tag = "Auth",
    summary = "Authenticate or register using a verified Firebase or Google ID token",
    request_body = GoogleLoginRequest,
    responses(
        (status = 200, description = "Authenticated with JWT token pair", body = AuthResponse),
        (status = 401, description = "Invalid or expired ID token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 422, description = "Validation error", body = ErrorEnvelope),
        (status = 503, description = "Google authentication not configured on server", body = ErrorEnvelope),
    )
)]
pub(crate) async fn google_login(
    State(state): State<AppState>,
    AppJson(payload): AppJson<GoogleLoginRequest>,
) -> AppResult<Json<AuthResponse>> {
    let id_token = payload.id_token.trim();
    if id_token.is_empty() {
        return Err(AppError::Validation("id_token must not be empty".to_string()));
    }

    let (identity, display_name) = verify_google_id_token(&state.config, id_token).await?;
    let accounts = state.player_accounts();

    let mut existing = accounts
        .find_one(doc! { "auth_links.provider_key": &identity.provider_key })
        .await?;

    if existing.is_none() {
        if let Some(mail) = identity.email.as_deref() {
            let escaped = escape_regex(mail);
            existing = accounts
                .find_one(doc! {
                    "auth_links.email": { "$regex": format!("^{escaped}$"), "$options": "i" }
                })
                .await?;
        }
    }

    if let Some(existing_account) = existing {
        ensure_account_active(&existing_account)?;
        let should_promote = existing_account.role != UserRole::Admin
            && state
                .config
                .is_bootstrap_admin(&existing_account.user_id, identity.email.as_deref());

        let now_str = rfc3339_timestamp(Utc::now());
        let mut set_doc = doc! {
            "last_login_at": &now_str,
            "updated_at": &now_str,
        };
        if should_promote {
            set_doc.insert("role", "admin");
        }

        let updated = accounts
            .find_one_and_update(
                doc! { "user_id": &existing_account.user_id },
                doc! { "$set": set_doc },
            )
            .return_document(ReturnDocument::After)
            .await?
            .unwrap_or(existing_account);

        let tokens = issue_token_pair(
            &updated.user_id,
            updated.refresh_token_version,
            &state.config,
        )?;

        return Ok(Json(AuthResponse {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            token_type: tokens.token_type,
            expires_in: tokens.expires_in,
            is_new_account: false,
            player_account: updated,
        }));
    }

    let now = Utc::now();
    let user_id = format!("usr_{}", Uuid::new_v4().simple());
    let preferred_name = payload.operative_name.or(display_name);
    let operative_name = sanitize_operative_name(preferred_name);
    let role = if state
        .config
        .is_bootstrap_admin(&user_id, identity.email.as_deref())
    {
        UserRole::Admin
    } else {
        UserRole::Player
    };
    let auth_link = AuthLink {
        provider: identity.provider,
        provider_key: identity.provider_key,
        provider_subject: identity.provider_subject,
        email: identity.email,
        linked_at: now,
    };

    let mut bundle = build_starter_seed(user_id, operative_name, vec![auth_link], now);
    bundle.account.role = role;
    seed_new_player(&state, &bundle).await?;

    let tokens = issue_token_pair(
        &bundle.account.user_id,
        bundle.account.refresh_token_version,
        &state.config,
    )?;

    Ok(Json(AuthResponse {
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        token_type: tokens.token_type,
        expires_in: tokens.expires_in,
        is_new_account: true,
        player_account: bundle.account,
    }))
}

async fn verify_google_id_token(
    config: &crate::config::AppConfig,
    id_token: &str,
) -> AppResult<(VerifiedOAuthIdentity, Option<String>)> {
    let client = reqwest::Client::new();

    if let Some(api_key) = config.firebase_api_key.as_deref() {
        let url = format!("https://identitytoolkit.googleapis.com/v1/accounts:lookup?key={api_key}");
        let res = client
            .post(url)
            .json(&serde_json::json!({ "idToken": id_token }))
            .send()
            .await
            .map_err(|err| {
                tracing::error!(error = %err, "Firebase accounts:lookup request failed");
                AppError::ServiceUnavailable("Failed to reach Firebase auth service".to_string())
            })?;

        if !res.status().is_success() {
            return Err(AppError::Unauthorized(
                "Invalid or expired Firebase ID token".to_string(),
            ));
        }

        let body: serde_json::Value = res.json().await.map_err(|err| {
            tracing::error!(error = %err, "Failed to parse Firebase accounts:lookup JSON");
            AppError::Unauthorized("Invalid Firebase auth response".to_string())
        })?;

        let user = body
            .get("users")
            .and_then(|u| u.as_array())
            .and_then(|arr| arr.first())
            .ok_or_else(|| AppError::Unauthorized("Invalid Firebase ID token".to_string()))?;

        let local_id = user
            .get("localId")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::Unauthorized("Firebase token missing localId".to_string()))?;

        let email = user
            .get("email")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let display_name = user
            .get("displayName")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        // Match UE5 UNWGoogleAuthSubsystem format: dev:firebase_<uid>:<email> -> google_play:firebase_<uid>
        let provider_subject = format!("firebase_{local_id}");
        let provider_key = format!("google_play:{provider_subject}");

        return Ok((
            VerifiedOAuthIdentity {
                provider: AuthProvider::GooglePlay,
                provider_subject,
                provider_key,
                email,
            },
            display_name,
        ));
    }

    if let Some(expected_client_id) = config.google_client_id.as_deref() {
        let res = client
            .get("https://oauth2.googleapis.com/tokeninfo")
            .query(&[("id_token", id_token)])
            .send()
            .await
            .map_err(|err| {
                tracing::error!(error = %err, "Google tokeninfo request failed");
                AppError::ServiceUnavailable("Failed to reach Google auth service".to_string())
            })?;

        if !res.status().is_success() {
            return Err(AppError::Unauthorized(
                "Invalid or expired Google ID token".to_string(),
            ));
        }

        let body: serde_json::Value = res.json().await.map_err(|err| {
            tracing::error!(error = %err, "Failed to parse Google tokeninfo JSON");
            AppError::Unauthorized("Invalid Google tokeninfo response".to_string())
        })?;

        let aud = body.get("aud").and_then(|v| v.as_str()).unwrap_or_default();
        if aud != expected_client_id {
            return Err(AppError::Unauthorized(
                "Google ID token audience mismatch".to_string(),
            ));
        }

        let sub = body
            .get("sub")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::Unauthorized("Google token missing sub".to_string()))?;

        let email = body
            .get("email")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        let name = body
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let provider_subject = format!("google_{sub}");
        let provider_key = format!("google_play:{provider_subject}");

        return Ok((
            VerifiedOAuthIdentity {
                provider: AuthProvider::GooglePlay,
                provider_subject,
                provider_key,
                email,
            },
            name,
        ));
    }

    Err(AppError::ServiceUnavailable(
        "Google authentication is not configured on the server".to_string(),
    ))
}

fn escape_regex(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        if matches!(
            ch,
            '\\' | '.' | '^' | '$' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Creates a new Guest account, seeds starter MongoDB documents, and issues a JWT token pair.
#[utoipa::path(
    post,
    path = "/v1/auth/guest",
    tag = "Auth",
    summary = "Start zero-friction Guest Play session with starter seeding",
    request_body(content = Option<GuestAuthRequest>, description = "Optional operative callsign"),
    responses(
        (status = 200, description = "Guest account created and starter state seeded", body = AuthResponse),
        (status = 400, description = "Malformed JSON request", body = ErrorEnvelope),
        (status = 422, description = "Validation error", body = ErrorEnvelope),
    )
)]
pub(crate) async fn guest_auth(
    State(state): State<AppState>,
    body: Bytes,
) -> AppResult<Json<AuthResponse>> {
    let payload = parse_optional_guest_body(&body)?;
    let operative_name = sanitize_operative_name(payload.operative_name);
    let user_id = format!("usr_{}", Uuid::new_v4().simple());
    let now = Utc::now();

    let bundle = build_starter_seed(user_id.clone(), operative_name, vec![], now);
    seed_new_player(&state, &bundle).await?;

    let tokens = issue_token_pair(
        &bundle.account.user_id,
        bundle.account.refresh_token_version,
        &state.config,
    )?;

    Ok(Json(AuthResponse {
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        token_type: tokens.token_type,
        expires_in: tokens.expires_in,
        is_new_account: true,
        player_account: bundle.account,
    }))
}

/// Signs in via a social/platform OAuth provider, seeding a new account on first login.
#[utoipa::path(
    post,
    path = "/v1/auth/oauth",
    tag = "Auth",
    summary = "Authenticate or register via Google Play, Apple, Steam, or Epic OAuth",
    request_body = OAuthLoginRequest,
    responses(
        (status = 200, description = "Authenticated with JWT token pair", body = AuthResponse),
        (status = 401, description = "Invalid OAuth provider token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 422, description = "Validation error", body = ErrorEnvelope),
    )
)]
pub(crate) async fn oauth_login(
    State(state): State<AppState>,
    AppJson(payload): AppJson<OAuthLoginRequest>,
) -> AppResult<Json<AuthResponse>> {
    let identity = DevOAuthVerifier.verify(payload.provider, &payload.provider_token)?;
    let accounts = state.player_accounts();

    if let Some(existing) = accounts
        .find_one(doc! { "auth_links.provider_key": &identity.provider_key })
        .await?
    {
        ensure_account_active(&existing)?;
        let should_promote = existing.role != UserRole::Admin
            && state
                .config
                .is_bootstrap_admin(&existing.user_id, identity.email.as_deref());

        let now_str = rfc3339_timestamp(Utc::now());
        let mut set_doc = doc! { "last_login_at": &now_str, "updated_at": &now_str };
        if should_promote {
            set_doc.insert("role", "admin");
        }
        let updated = accounts
            .find_one_and_update(
                doc! { "user_id": &existing.user_id },
                doc! { "$set": set_doc },
            )
            .return_document(ReturnDocument::After)
            .await?
            .unwrap_or(existing);

        let tokens = issue_token_pair(
            &updated.user_id,
            updated.refresh_token_version,
            &state.config,
        )?;

        return Ok(Json(AuthResponse {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            token_type: tokens.token_type,
            expires_in: tokens.expires_in,
            is_new_account: false,
            player_account: updated,
        }));
    }

    let now = Utc::now();
    let user_id = format!("usr_{}", Uuid::new_v4().simple());
    let operative_name = sanitize_operative_name(payload.operative_name);
    let role = if state
        .config
        .is_bootstrap_admin(&user_id, identity.email.as_deref())
    {
        UserRole::Admin
    } else {
        UserRole::Player
    };
    let auth_link = AuthLink {
        provider: identity.provider,
        provider_key: identity.provider_key,
        provider_subject: identity.provider_subject,
        email: identity.email,
        linked_at: now,
    };

    let mut bundle = build_starter_seed(user_id, operative_name, vec![auth_link], now);
    bundle.account.role = role;
    seed_new_player(&state, &bundle).await?;

    let tokens = issue_token_pair(
        &bundle.account.user_id,
        bundle.account.refresh_token_version,
        &state.config,
    )?;

    Ok(Json(AuthResponse {
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        token_type: tokens.token_type,
        expires_in: tokens.expires_in,
        is_new_account: true,
        player_account: bundle.account,
    }))
}

/// Upgrades a Guest account (or adds a new social provider) without losing any progression.
#[utoipa::path(
    post,
    path = "/v1/auth/link",
    tag = "Auth",
    summary = "Link a social OAuth provider to the authenticated player account",
    security(("bearer_auth" = [])),
    request_body = LinkProviderRequest,
    responses(
        (status = 200, description = "Social provider linked to player account", body = LinkProviderResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
        (status = 409, description = "Provider already linked to this or another account", body = ErrorEnvelope),
        (status = 422, description = "Validation error", body = ErrorEnvelope),
    )
)]
pub(crate) async fn link_provider(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(payload): AppJson<LinkProviderRequest>,
) -> AppResult<Json<LinkProviderResponse>> {
    let identity = DevOAuthVerifier.verify(payload.provider, &payload.provider_token)?;
    let accounts = state.player_accounts();

    let account = accounts
        .find_one(doc! { "user_id": &auth.user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&account)?;

    if account
        .auth_links
        .iter()
        .any(|link| link.provider == identity.provider || link.provider_key == identity.provider_key)
    {
        return Err(AppError::Conflict(
            "Provider is already linked to this account".to_string(),
        ));
    }

    let now = Utc::now();
    let now_str = rfc3339_timestamp(now);
    let new_link = AuthLink {
        provider: identity.provider,
        provider_key: identity.provider_key,
        provider_subject: identity.provider_subject,
        email: identity.email,
        linked_at: now,
    };
    let link_doc = mongodb::bson::to_document(&new_link)?;

    let updated = accounts
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$push": { "auth_links": link_doc },
                "$set": { "updated_at": &now_str },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;

    Ok(Json(LinkProviderResponse {
        player_account: updated,
    }))
}

/// Rotates a valid refresh token, invalidating the prior refresh token via `refresh_token_version`.
#[utoipa::path(
    post,
    path = "/v1/auth/refresh",
    tag = "Auth",
    summary = "Rotate refresh token and issue a new JWT pair",
    request_body = RefreshTokenRequest,
    responses(
        (status = 200, description = "New JWT access and refresh token pair", body = TokenPair),
        (status = 401, description = "Invalid, expired, or revoked refresh token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 422, description = "Validation error", body = ErrorEnvelope),
    )
)]
pub(crate) async fn refresh_token(
    State(state): State<AppState>,
    AppJson(payload): AppJson<RefreshTokenRequest>,
) -> AppResult<Json<TokenPair>> {
    let claims = verify_refresh_token(&payload.refresh_token, &state.config)?;
    let token_version = claims.token_version.ok_or_else(|| {
        AppError::Unauthorized("Refresh token is missing token_version".to_string())
    })?;

    let accounts = state.player_accounts();
    let existing = accounts
        .find_one(doc! { "user_id": &claims.sub })
        .await?
        .ok_or_else(|| AppError::Unauthorized("Invalid authentication token".to_string()))?;
    ensure_account_active(&existing)?;

    let now_str = rfc3339_timestamp(Utc::now());
    let updated = accounts
        .find_one_and_update(
            doc! {
                "user_id": &claims.sub,
                "status": "active",
                "refresh_token_version": i64::from(token_version),
            },
            doc! {
                "$inc": { "refresh_token_version": 1 },
                "$set": { "updated_at": &now_str },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| {
            AppError::Unauthorized("Refresh token has been revoked or rotated".to_string())
        })?;

    let pair = issue_token_pair(
        &updated.user_id,
        updated.refresh_token_version,
        &state.config,
    )?;

    Ok(Json(pair))
}

/// Revokes all active refresh tokens for the authenticated user by incrementing `refresh_token_version`.
#[utoipa::path(
    post,
    path = "/v1/auth/logout",
    tag = "Auth",
    summary = "Revoke active refresh tokens for the authenticated player",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Session refresh tokens revoked", body = LogoutResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn logout(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<LogoutResponse>> {
    let now_str = rfc3339_timestamp(Utc::now());
    let updated = state
        .player_accounts()
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$inc": { "refresh_token_version": 1 },
                "$set": { "updated_at": &now_str },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;

    let _ = updated.user_id;
    Ok(Json(LogoutResponse {
        status: "logged_out".to_string(),
    }))
}

fn ensure_account_active(account: &PlayerAccount) -> AppResult<()> {
    match account.status {
        AccountStatus::Active => Ok(()),
        AccountStatus::Suspended | AccountStatus::Banned | AccountStatus::PendingDeletion => {
            Err(AppError::Forbidden(
                "Account is not active".to_string(),
            ))
        }
    }
}

fn sanitize_operative_name(input: Option<String>) -> String {
    input
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_OPERATIVE_NAME.to_string())
}

fn parse_optional_guest_body(body: &[u8]) -> AppResult<GuestAuthRequest> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(GuestAuthRequest::default());
    }

    serde_json::from_slice::<GuestAuthRequest>(body).map_err(|err| {
        if err.is_data() {
            AppError::Validation(err.to_string())
        } else {
            AppError::BadRequest(err.to_string())
        }
    })
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn dev_oauth_verifier_handles_social_providers_and_rejects_guest_or_invalid() {
        let verifier = DevOAuthVerifier;

        let steam = verifier
            .verify(AuthProvider::Steam, "dev:76561198000000123")
            .expect("valid steam dev token");
        assert_eq!(steam.provider, AuthProvider::Steam);
        assert_eq!(steam.provider_subject, "76561198000000123");
        assert_eq!(steam.provider_key, "steam:76561198000000123");
        assert_eq!(steam.email, None);

        let apple = verifier
            .verify(AuthProvider::Apple, "dev:sub_apple_1:player@icloud.com")
            .expect("valid apple dev token with email");
        assert_eq!(apple.provider_key, "apple:sub_apple_1");
        assert_eq!(apple.email.as_deref(), Some("player@icloud.com"));

        let gplay = verifier
            .verify(AuthProvider::GooglePlay, "mock:gp_user_42")
            .expect("valid google play mock token");
        assert_eq!(gplay.provider_key, "google_play:gp_user_42");

        let epic = verifier
            .verify(AuthProvider::Epic, "epic_raw_id_9")
            .expect("valid epic raw token");
        assert_eq!(epic.provider_key, "epic:epic_raw_id_9");

        assert!(matches!(
            verifier.verify(AuthProvider::Guest, "dev:123"),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            verifier.verify(AuthProvider::Steam, "   "),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            verifier.verify(AuthProvider::Steam, "invalid:bad_sig"),
            Err(AppError::Unauthorized(_))
        ));
    }

    #[test]
    fn starter_seed_bundle_builds_consistent_cross_referenced_entities() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        let bundle = build_starter_seed("usr_seed_1".to_string(), "KAGE_TEST".to_string(), vec![], now);

        assert_eq!(bundle.account.user_id, "usr_seed_1");
        assert_eq!(bundle.account.operative_name, "KAGE_TEST");
        assert_eq!(bundle.account.current_stamina, 120);
        assert_eq!(bundle.account.max_stamina, 120);
        assert!(!bundle.account.b_completed_ftue);

        assert_eq!(bundle.custom_hero.operative_id, "raiden");
        assert!(bundle.custom_hero.equipped_gear(GearSlot::PlasmaBlade).is_some());
        assert!(bundle.custom_hero.equipped_gear(GearSlot::StealthRig).is_some());

        assert_eq!(bundle.operatives.len(), 3);
        let op_ids: Vec<&str> = bundle
            .operatives
            .iter()
            .map(|o| o.operative_id.as_str())
            .collect();
        assert_eq!(op_ids, vec!["reiko", "jinx", "xenon"]);

        assert_eq!(bundle.gear.len(), 6);
        assert!(bundle
            .gear
            .iter()
            .any(|g| g.set_id.as_deref() == Some(gear_sets::GHOST_PROTOCOL)));
        assert!(bundle
            .gear
            .iter()
            .any(|g| g.set_id.as_deref() == Some(gear_sets::CASCADE_MATRIX)));

        assert_eq!(bundle.squad_preset.slot_a_raiden_id, "raiden");
        assert!(bundle.squad_preset.is_active);
        assert_eq!(bundle.campaign_progress.stage_id, "sector_01_stage_1.1");
        assert!(bundle.campaign_progress.unlocked);
    }

    #[test]
    fn guest_body_parser_accepts_empty_and_json_payloads() {
        let empty = parse_optional_guest_body(b"").expect("empty ok");
        assert_eq!(empty.operative_name, None);

        let whitespace = parse_optional_guest_body(b"   \n\t ").expect("whitespace ok");
        assert_eq!(whitespace.operative_name, None);

        let with_name =
            parse_optional_guest_body(br#"{"operative_name":"NEO_RAIDEN"}"#).expect("json ok");
        assert_eq!(with_name.operative_name.as_deref(), Some("NEO_RAIDEN"));

        assert!(matches!(
            parse_optional_guest_body(b"{bad json"),
            Err(AppError::BadRequest(_))
        ));
        assert!(matches!(
            parse_optional_guest_body(br#"{"operative_name":123}"#),
            Err(AppError::Validation(_))
        ));
    }

    #[test]
    fn bson_set_timestamp_matches_player_account_deserialization() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        let later = Utc.with_ymd_and_hms(2026, 12, 18, 13, 30, 15).unwrap();
        let bundle = build_starter_seed("usr_ts_1".to_string(), "SHADOW".to_string(), vec![], now);

        let mut account_doc = mongodb::bson::to_document(&bundle.account).unwrap();
        let later_str = rfc3339_timestamp(later);
        account_doc.insert("updated_at", later_str.clone());
        account_doc.insert("last_login_at", later_str);

        let link = AuthLink {
            provider: AuthProvider::Steam,
            provider_key: "steam:76561198000012345".to_string(),
            provider_subject: "76561198000012345".to_string(),
            email: None,
            linked_at: later,
        };
        let link_doc = mongodb::bson::to_document(&link).unwrap();
        account_doc.insert("auth_links", vec![link_doc]);

        let decoded: PlayerAccount =
            mongodb::bson::from_document(account_doc).expect("PlayerAccount deserializes cleanly");
        assert_eq!(decoded.updated_at, later);
        assert_eq!(decoded.last_login_at, Some(later));
        assert_eq!(decoded.auth_links.len(), 1);
    }
}
