use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::body::to_bytes;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use mongodb::bson::{doc, Document};
use mongodb::options::ClientOptions;
use mongodb::{Client, Database};
use serde_json::Value;
use tokio::net::TcpListener;
use uuid::Uuid;

use ninja_world_api::app::{build_router, HealthResponse};
use ninja_world_api::config::AppConfig;
use ninja_world_api::db::{
    collections, connect_mongo, ensure_indexes, rfc3339_timestamp, AppState,
};
use ninja_world_api::error::AppError;
use ninja_world_api::middleware::{issue_token_pair, verify_access_token, AuthUser, TokenPair};
use ninja_world_api::models::{
    gear_sets, AccountStatus, AuthLink, AuthProvider, BattlePrefs, BattleSession, BattleStatus,
    CampaignProgress, CombatInputContract, CombatOutputContract, CombatVerb, CustomHeroProfile,
    CyberGearInstance, FormationPosition, GearRarity, GearSlot, GearSubStat, OperativeArchetype,
    OperativeCombatAnalytics, OperativeInstance, OutcomeEvaluation, OutcomeStatus,
    PerformanceTelemetry, PlayerAccount, PlayerSettings, PromoRedemption, SquadPreset, StatBlock,
    StatType,
};
use ninja_world_api::routes::auth::{AuthResponse, LinkProviderResponse, LogoutResponse};
use ninja_world_api::routes::campaign::{CampaignStagesResponse, CampaignSweepResponse};
use ninja_world_api::routes::gear::{
    AutoEquipResponse, DismantleGearResponse, EnhanceGearResponse, EquipGearResponse,
    ForgeGearResponse, ListGearResponse, UpdateGearFlagsResponse,
};
use ninja_world_api::routes::hero::{
    HeroesRosterResponse, UnlockSkillNodeResponse, UpdateRaidenCosmeticsResponse,
    UpdateRaidenProtocolsResponse, UpgradeOperativeResponse,
};
use ninja_world_api::routes::patcher::PatchManifestResponse;
use ninja_world_api::routes::profile::{
    DeleteAccountResponse, ProfileResponse, RedeemPromoResponse, UpdateSettingsResponse,
};
use ninja_world_api::routes::squad::{ListSquadPresetsResponse, UpsertSquadPresetResponse};

fn e2e_mongo_uri() -> String {
    std::env::var("E2E_MONGO_URI")
        .or_else(|_| std::env::var("MONGO_URI"))
        .unwrap_or_else(|_| "mongodb://127.0.0.1:27017".to_string())
}

fn test_config(mongo_uri: String, db_name: String) -> AppConfig {
    AppConfig {
        mongo_uri,
        mongo_db_name: db_name,
        jwt_secret: "e2e-test-jwt-secret-at-least-16-chars".to_string(),
        jwt_access_ttl_secs: 900,
        jwt_refresh_ttl_secs: 2_592_000,
        bind_addr: "127.0.0.1:0".to_string(),
        cors_allowed_origins: vec![],
        admin_emails: vec![],
        admin_user_ids: vec![],
        firebase_api_key: None,
        firebase_auth_domain: None,
        firebase_project_id: None,
        firebase_app_id: None,
        google_client_id: None,
    }
}

async fn spawn_test_server(state: AppState) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let router = build_router(state);

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    (format!("http://{addr}"), handle)
}

async fn with_isolated_db<F, Fut>(test_fn: F)
where
    F: FnOnce(AppConfig, Database) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let db_name = format!("ninja_world_e2e_{}", Uuid::new_v4().simple());
    let config = test_config(e2e_mongo_uri(), db_name);
    let db = connect_mongo(&config)
        .await
        .expect("MongoDB must be reachable for ignored E2E tests");

    let run_result = tokio::spawn(test_fn(config, db.clone())).await;
    let _ = db.drop().await;

    if let Err(join_err) = run_result {
        std::panic::resume_unwind(join_err.into_panic());
    }
}

fn sample_stats() -> StatBlock {
    StatBlock {
        max_hp: 380,
        atk: 46,
        def: 70,
        spd: 89,
        crit_rate: 0.2,
        crit_damage: 1.75,
        energy_gain: 1.0,
        penetration: 0.12,
        starting_energy: 50,
    }
}

fn sample_account(user_id: &str, auth_links: Vec<AuthLink>) -> PlayerAccount {
    let now = Utc::now();
    PlayerAccount {
        user_id: user_id.to_string(),
        auth_links,
        operative_name: format!("Ninja_{user_id}"),
        level: 1,
        xp: 0,
        current_stamina: 120,
        max_stamina: 120,
        last_stamina_timestamp: now,
        credits: 1000,
        cyber_cores: 50,
        cyber_parts: 100,
        blueprints: 2,
        trigger_chips: 4,
        settings_json: PlayerSettings::default(),
        b_completed_ftue: false,
        role: ninja_world_api::models::UserRole::Player,
        status: AccountStatus::Active,
        refresh_token_version: 1,
        created_at: now,
        updated_at: now,
        last_login_at: None,
    }
}

fn sample_input_contract(stage_id: &str, issued_at: chrono::DateTime<Utc>) -> CombatInputContract {
    CombatInputContract {
        contract_version: "1.0.0".to_string(),
        stage_id: stage_id.to_string(),
        team_abcd: vec![],
        enemy_efgh: vec![],
        battle_prefs: BattlePrefs::default(),
        expected_seed_salt: "0xdeadbeef01".to_string(),
        issued_at,
    }
}

#[tokio::test]
async fn e2e_health_returns_503_envelope_when_mongo_unreachable() {
    // Bind and drop an ephemeral listener so the target port is guaranteed closed.
    let closed_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind temp port");
    let closed_addr = closed_listener.local_addr().expect("temp addr");
    drop(closed_listener);

    let unreachable_uri = format!("mongodb://{closed_addr}/?directConnection=true");
    let mut client_options = ClientOptions::parse(&unreachable_uri)
        .await
        .expect("valid uri");
    client_options.connect_timeout = Some(Duration::from_millis(200));
    client_options.server_selection_timeout = Some(Duration::from_millis(200));

    let client = Client::with_options(client_options).expect("client");
    let db = client.database("ninja_world_unreachable");
    let config = test_config(unreachable_uri, "ninja_world_unreachable".to_string());

    let state = AppState {
        db,
        config: Arc::new(config),
    };
    let (base_url, server_handle) = spawn_test_server(state).await;

    let res = reqwest::Client::new()
        .get(format!("{base_url}/health"))
        .send()
        .await
        .expect("HTTP request succeeds");

    assert_eq!(res.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);
    let body: Value = res.json().await.expect("valid JSON error envelope");
    assert_eq!(body["error"]["code"], "SERVICE_UNAVAILABLE");
    assert_eq!(body["error"]["message"], "Database unavailable");

    server_handle.abort();
}

#[tokio::test]
async fn e2e_auth_user_extractor_over_live_http() {
    let config = test_config(
        "mongodb://127.0.0.1:27017".to_string(),
        "ninja_world_auth_e2e".to_string(),
    );
    let pair = issue_token_pair("usr_e2e_auth_01", 2, &config).expect("issue token pair");

    let client_options = ClientOptions::parse(&config.mongo_uri)
        .await
        .expect("valid uri");
    let client = Client::with_options(client_options).expect("lazy client");
    let state = AppState {
        db: client.database(&config.mongo_db_name),
        config: Arc::new(config),
    };

    let router = Router::new()
        .route(
            "/test/me",
            get(|auth: AuthUser| async move { Json(serde_json::json!({ "user_id": auth.user_id })) }),
        )
        .with_state(state);

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let server_handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let base_url = format!("http://{addr}");
    let http = reqwest::Client::new();

    // Valid Bearer access token -> 200 OK
    let ok_res = http
        .get(format!("{base_url}/test/me"))
        .bearer_auth(&pair.access_token)
        .send()
        .await
        .expect("request succeeds");
    assert_eq!(ok_res.status(), reqwest::StatusCode::OK);
    let ok_body: Value = ok_res.json().await.expect("valid JSON");
    assert_eq!(ok_body["user_id"], "usr_e2e_auth_01");

    // Missing Authorization -> 401 UNAUTHORIZED
    let missing_res = http
        .get(format!("{base_url}/test/me"))
        .send()
        .await
        .expect("request succeeds");
    assert_eq!(missing_res.status(), reqwest::StatusCode::UNAUTHORIZED);
    let missing_body: Value = missing_res.json().await.expect("error envelope");
    assert_eq!(missing_body["error"]["code"], "UNAUTHORIZED");

    // Malformed token -> 401 UNAUTHORIZED
    let bad_res = http
        .get(format!("{base_url}/test/me"))
        .bearer_auth("invalid.jwt.token")
        .send()
        .await
        .expect("request succeeds");
    assert_eq!(bad_res.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Refresh token used as Bearer -> 401 UNAUTHORIZED
    let refresh_res = http
        .get(format!("{base_url}/test/me"))
        .bearer_auth(&pair.refresh_token)
        .send()
        .await
        .expect("request succeeds");
    assert_eq!(refresh_res.status(), reqwest::StatusCode::UNAUTHORIZED);
    let refresh_body: Value = refresh_res.json().await.expect("error envelope");
    assert_eq!(refresh_body["error"]["code"], "UNAUTHORIZED");

    server_handle.abort();
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_health_endpoint_and_cors_live_mongo() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");

        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state).await;

        let res = reqwest::Client::new()
            .get(format!("{base_url}/health"))
            .header("Origin", "https://ue5-client.ninjaworld.gg")
            .send()
            .await
            .expect("GET /health");

        assert_eq!(res.status(), reqwest::StatusCode::OK);
        assert_eq!(
            res.headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );

        let payload: HealthResponse = res.json().await.expect("HealthResponse JSON");
        assert_eq!(payload.status, "ok");
        assert_eq!(payload.service, "ninja-world-api");
        assert_eq!(payload.database, "connected");

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_indexes_and_uniqueness_constraints_across_all_8_collections() {
    with_isolated_db(|_config, db| async move {
        // Idempotent index initialization check
        ensure_indexes(&db).await.expect("first ensure_indexes");
        ensure_indexes(&db).await.expect("second ensure_indexes");

        let expected_indexes = [
            (
                collections::PLAYER_ACCOUNTS,
                vec![
                    "uniq_player_accounts_user_id",
                    "uniq_sparse_player_accounts_provider_key",
                ],
            ),
            (
                collections::CUSTOM_HERO_PROFILES,
                vec!["uniq_custom_hero_profiles_user_id"],
            ),
            (
                collections::OPERATIVE_INSTANCES,
                vec!["uniq_operative_instances_user_operative"],
            ),
            (
                collections::CYBER_GEAR_INSTANCES,
                vec!["idx_cyber_gear_user_slot", "idx_cyber_gear_user_owner"],
            ),
            (
                collections::SQUAD_PRESETS,
                vec!["uniq_squad_presets_user_preset"],
            ),
            (
                collections::CAMPAIGN_PROGRESS,
                vec!["uniq_campaign_progress_user_stage"],
            ),
            (
                collections::BATTLE_SESSIONS,
                vec![
                    "uniq_battle_sessions_session_id",
                    "idx_battle_sessions_user_status",
                ],
            ),
            (
                collections::PROMO_REDEMPTIONS,
                vec!["uniq_promo_redemptions_user_code"],
            ),
        ];

        for (col_name, required_names) in expected_indexes {
            let names = db
                .collection::<Document>(col_name)
                .list_index_names()
                .await
                .expect("list_index_names");
            for required in required_names {
                assert!(
                    names.iter().any(|n| n == required),
                    "collection {col_name} missing index {required}; got {names:?}"
                );
            }
        }

        // Two guest accounts with empty auth_links must NOT collide on sparse unique index
        let accounts = db.collection::<PlayerAccount>(collections::PLAYER_ACCOUNTS);
        accounts
            .insert_one(sample_account("guest_1", vec![]))
            .await
            .expect("guest_1 insert");
        accounts
            .insert_one(sample_account("guest_2", vec![]))
            .await
            .expect("guest_2 insert");

        // Duplicate auth_links.provider_key must fail with 11000 -> AppError 409 CONFLICT
        let now = Utc::now();
        let link = AuthLink {
            provider: AuthProvider::Steam,
            provider_key: "steam:76561198000000999".to_string(),
            provider_subject: "76561198000000999".to_string(),
            email: None,
            linked_at: now,
        };
        accounts
            .insert_one(sample_account("steam_1", vec![link.clone()]))
            .await
            .expect("steam_1 insert");
        let dup_err = accounts
            .insert_one(sample_account("steam_2", vec![link]))
            .await
            .expect_err("duplicate provider_key must fail");
        let response = AppError::from(dup_err).into_response();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body_bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("conflict body");
        let body_json: Value = serde_json::from_slice(&body_bytes).expect("conflict JSON");
        assert_eq!(body_json["error"]["code"], "CONFLICT");
        assert_eq!(body_json["error"]["message"], "Resource already exists");

        // insert_many duplicate user_id must trigger InsertMany 11000 -> AppError 409 CONFLICT
        let bulk_err = accounts
            .insert_many(vec![
                sample_account("guest_bulk_ok", vec![]),
                sample_account("guest_1", vec![]),
            ])
            .await
            .expect_err("bulk duplicate user_id must fail");
        let bulk_response = AppError::from(bulk_err).into_response();
        assert_eq!(bulk_response.status(), StatusCode::CONFLICT);
        let bulk_bytes = to_bytes(bulk_response.into_body(), usize::MAX)
            .await
            .expect("bulk conflict body");
        let bulk_json: Value = serde_json::from_slice(&bulk_bytes).expect("bulk conflict JSON");
        assert_eq!(bulk_json["error"]["code"], "CONFLICT");

        // Duplicate (user_id, code) on promo_redemptions must fail
        let promos = db.collection::<PromoRedemption>(collections::PROMO_REDEMPTIONS);
        let promo = PromoRedemption {
            user_id: "guest_1".to_string(),
            code: "LAUNCH2026".to_string(),
            reward_bundle_id: "starter".to_string(),
            granted_credits: 500,
            granted_cyber_cores: 25,
            granted_item_ids: vec![],
            redeemed_at: now,
        };
        promos.insert_one(promo.clone()).await.expect("first promo");
        assert!(promos.insert_one(promo).await.is_err());

        // Duplicate session_id on battle_sessions must fail
        let battles = db.collection::<BattleSession>(collections::BATTLE_SESSIONS);
        let session = BattleSession {
            session_id: "sess_dup_1".to_string(),
            user_id: "guest_1".to_string(),
            stage_id: "sector_01_stage_1.1".to_string(),
            preset_id: "preset_1".to_string(),
            status: BattleStatus::Active,
            expected_seed_salt: "0xdeadbeef01".to_string(),
            input_contract: sample_input_contract("sector_01_stage_1.1", now),
            output_contract: None,
            rewards_granted: None,
            created_at: now,
            updated_at: now,
            completed_at: None,
        };
        battles
            .insert_one(session.clone())
            .await
            .expect("first battle session");
        assert!(battles.insert_one(session).await.is_err());
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_all_8_collections_typed_persistence_round_trip() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let now = Utc::now();
        let uid = "usr_e2e_roundtrip";

        // 1. player_accounts
        let accounts = state.player_accounts();
        accounts
            .insert_one(sample_account(uid, vec![]))
            .await
            .expect("insert account");
        let fetched_acc = accounts
            .find_one(doc! { "user_id": uid })
            .await
            .expect("find account")
            .expect("account exists");
        assert_eq!(fetched_acc.user_id, uid);

        // 2. custom_hero_profiles
        let heroes = state.custom_hero_profiles();
        let mut raiden = CustomHeroProfile {
            user_id: uid.to_string(),
            operative_id: "raiden".to_string(),
            display_name: "KAGE-01 // RAIDEN".to_string(),
            level: 24,
            xp: 1200,
            cosmetic_shader_id: "neon_cyan".to_string(),
            visor_style_id: "visor_01".to_string(),
            plasma_blade_variant_id: "blade_01".to_string(),
            unlocked_skill_nodes: vec!["node_shadow_step".to_string()],
            equipped_trigger_protocols: vec!["proto_ignite_displace".to_string()],
            starter_combo_sequence: vec![CombatVerb::Strike, CombatVerb::Displace],
            custom_skill_loadout: Default::default(),
            gear_ids: Default::default(),
            base_stats: sample_stats(),
            created_at: now,
            updated_at: now,
        };
        raiden.set_equipped_gear(GearSlot::PlasmaBlade, Some("gear_e2e_1".to_string()));
        heroes.insert_one(raiden).await.expect("insert hero");
        let fetched_hero = heroes
            .find_one(doc! { "user_id": uid })
            .await
            .expect("find hero")
            .expect("hero exists");
        assert_eq!(fetched_hero.display_name, "KAGE-01 // RAIDEN");
        assert_eq!(
            fetched_hero.equipped_gear(GearSlot::PlasmaBlade),
            Some("gear_e2e_1")
        );

        // 3. operative_instances
        let operatives = state.operative_instances();
        let operative = OperativeInstance {
            user_id: uid.to_string(),
            operative_id: "reiko".to_string(),
            display_name: "REIKO".to_string(),
            archetype: OperativeArchetype::Infiltrator,
            rarity: GearRarity::Military,
            rank_stars: 4,
            level: 24,
            xp: 3100,
            skill_levels: BTreeMap::from([("shuriken_burst".to_string(), 2)]),
            gear_ids: Default::default(),
            base_hp: 340,
            base_atk: 54,
            base_def: 48,
            base_spd: 98,
            reactive_trigger_verb: CombatVerb::Chain,
            reactive_trigger_desc: "Follows up on Displace".to_string(),
            passive_synergy_desc: "+12% Squad SPD".to_string(),
            ultimate_name: "Phantom Sever".to_string(),
            recruited_at: now,
            updated_at: now,
        };
        operatives
            .insert_one(operative)
            .await
            .expect("insert operative");
        assert!(operatives
            .find_one(doc! { "user_id": uid, "operative_id": "reiko" })
            .await
            .expect("find operative")
            .is_some());

        // 4. cyber_gear_instances
        let gear_col = state.cyber_gear_instances();
        let gear = CyberGearInstance {
            gear_id: "gear_e2e_1".to_string(),
            user_id: uid.to_string(),
            display_name: "Ghost Plasma Blade".to_string(),
            slot: GearSlot::PlasmaBlade,
            set_id: Some(gear_sets::GHOST_PROTOCOL.to_string()),
            rarity: GearRarity::Prototype,
            enhance_level: 6,
            main_stat_type: StatType::Atk,
            main_stat_value: 75.0,
            sub_stats: vec![GearSubStat {
                stat_type: StatType::Spd,
                value: 6.0,
            }],
            owner_operative_id: Some("raiden".to_string()),
            is_locked: false,
            is_favorite: true,
            acquired_at: now,
            updated_at: now,
        };
        gear_col.insert_one(gear).await.expect("insert gear");
        assert!(gear_col
            .find_one(doc! { "user_id": uid, "owner_operative_id": "raiden" })
            .await
            .expect("find gear")
            .is_some());

        // 5. squad_presets
        let squads = state.squad_presets();
        let squad = SquadPreset {
            user_id: uid.to_string(),
            preset_id: "preset_e2e_1".to_string(),
            preset_name: "Main Squad".to_string(),
            is_active: true,
            slot_a_raiden_id: "raiden".to_string(),
            slots_bcd: [Some("reiko".to_string()), None, None],
            formation_positions: [
                FormationPosition {
                    x: 1,
                    y: 2,
                    turn_priority: 1,
                },
                FormationPosition {
                    x: 2,
                    y: 1,
                    turn_priority: 2,
                },
                FormationPosition::default(),
                FormationPosition::default(),
            ],
            created_at: now,
            updated_at: now,
        };
        squads.insert_one(squad).await.expect("insert squad");
        assert!(squads
            .find_one(doc! { "user_id": uid, "preset_id": "preset_e2e_1" })
            .await
            .expect("find squad")
            .is_some());

        // 6. campaign_progress
        let campaign = state.campaign_progress();
        let progress = CampaignProgress {
            user_id: uid.to_string(),
            sector_id: "sector_01".to_string(),
            stage_id: "sector_01_stage_1.3".to_string(),
            unlocked: true,
            best_stars: 3,
            best_combo_chain: 12,
            clear_count: 1,
            first_cleared_at: Some(now),
            last_attempted_at: Some(now),
            updated_at: now,
        };
        campaign.insert_one(progress).await.expect("insert campaign");
        assert!(campaign
            .find_one(doc! { "user_id": uid, "stage_id": "sector_01_stage_1.3" })
            .await
            .expect("find campaign")
            .is_some());

        // 7. battle_sessions
        let battles = state.battle_sessions();
        let battle = BattleSession {
            session_id: "sess_e2e_rt".to_string(),
            user_id: uid.to_string(),
            stage_id: "sector_01_stage_1.3".to_string(),
            preset_id: "preset_e2e_1".to_string(),
            status: BattleStatus::Completed,
            expected_seed_salt: "0xdeadbeef01".to_string(),
            input_contract: sample_input_contract("sector_01_stage_1.3", now),
            output_contract: Some(CombatOutputContract {
                contract_version: "1.0.0".to_string(),
                outcome_evaluation: OutcomeEvaluation {
                    status: OutcomeStatus::Victory,
                    stars_earned: 3,
                },
                performance_telemetry: PerformanceTelemetry {
                    max_combo_chain: 12,
                    turns_taken: 4,
                    unbroken_rhythm_bonus: true,
                    surviving_operatives: 4,
                },
                combat_analytics: vec![OperativeCombatAnalytics {
                    operative_id: "raiden".to_string(),
                    display_name: "KAGE-01 // RAIDEN".to_string(),
                    damage_dealt: 1850,
                    triggers_ignited: 3,
                    synergy_chains: 2,
                    ultimates_cast: 1,
                    verbs_used: BTreeMap::from([(CombatVerb::Strike, 3)]),
                }],
                replay_seed: "0xdeadbeef01_e2e".to_string(),
            }),
            rewards_granted: None,
            created_at: now,
            updated_at: now,
            completed_at: Some(now),
        };
        battles.insert_one(battle).await.expect("insert battle");
        let fetched_battle = battles
            .find_one(doc! { "session_id": "sess_e2e_rt" })
            .await
            .expect("find battle")
            .expect("battle exists");
        assert_eq!(fetched_battle.status, BattleStatus::Completed);
        assert_eq!(
            fetched_battle.output_contract.unwrap().replay_seed,
            "0xdeadbeef01_e2e"
        );

        // 8. promo_redemptions
        let promos = state.promo_redemptions();
        let promo = PromoRedemption {
            user_id: uid.to_string(),
            code: "E2ECODE".to_string(),
            reward_bundle_id: "bundle_1".to_string(),
            granted_credits: 100,
            granted_cyber_cores: 10,
            granted_item_ids: vec!["gear_e2e_1".to_string()],
            redeemed_at: now,
        };
        promos.insert_one(promo).await.expect("insert promo");
        assert!(promos
            .find_one(doc! { "user_id": uid, "code": "E2ECODE" })
            .await
            .expect("find promo")
            .is_some());
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_auth_guest_seeds_all_collections_and_returns_valid_jwt_pair() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;

        let res = reqwest::Client::new()
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("POST /v1/auth/guest");
        assert_eq!(res.status(), reqwest::StatusCode::OK);

        let auth: AuthResponse = res.json().await.expect("AuthResponse JSON");
        assert!(auth.is_new_account);
        assert_eq!(auth.token_type, "Bearer");
        assert_eq!(auth.player_account.operative_name, "SHADOW_LEAD");
        assert!(!auth.player_account.b_completed_ftue);
        assert!(auth.player_account.auth_links.is_empty());

        let claims = verify_access_token(&auth.access_token, &state.config).expect("valid JWT");
        let uid = claims.sub;
        assert_eq!(uid, auth.player_account.user_id);

        assert!(state
            .player_accounts()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .is_some());
        let raiden = state
            .custom_hero_profiles()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .expect("Raiden seeded");
        assert_eq!(raiden.operative_id, "raiden");

        let ops_count = state
            .operative_instances()
            .count_documents(doc! { "user_id": &uid })
            .await
            .unwrap();
        assert_eq!(ops_count, 3);

        let gear_count = state
            .cyber_gear_instances()
            .count_documents(doc! { "user_id": &uid })
            .await
            .unwrap();
        assert_eq!(gear_count, 6);

        let preset = state
            .squad_presets()
            .find_one(doc! { "user_id": &uid, "is_active": true })
            .await
            .unwrap()
            .expect("active preset seeded");
        assert_eq!(preset.slot_a_raiden_id, "raiden");

        let stage = state
            .campaign_progress()
            .find_one(doc! { "user_id": &uid, "stage_id": "sector_01_stage_1.1" })
            .await
            .unwrap()
            .expect("Sector 1.1 seeded");
        assert!(stage.unlocked);

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_auth_link_upgrades_guest_without_losing_progress_and_allows_oauth_relogin() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Guest login
        let guest: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .json(&serde_json::json!({ "operative_name": "KAGE_GUEST" }))
            .send()
            .await
            .expect("guest")
            .json()
            .await
            .unwrap();
        let guest_uid = guest.player_account.user_id.clone();

        // 2. Link Steam provider to guest account
        let link_res = http
            .post(format!("{base_url}/v1/auth/link"))
            .bearer_auth(&guest.access_token)
            .json(&serde_json::json!({
                "provider": "steam",
                "provider_token": "dev:76561198000077777"
            }))
            .send()
            .await
            .expect("link");
        assert_eq!(link_res.status(), reqwest::StatusCode::OK);
        let linked: LinkProviderResponse = link_res.json().await.unwrap();
        assert_eq!(linked.player_account.user_id, guest_uid);
        assert_eq!(linked.player_account.auth_links.len(), 1);
        assert_eq!(
            linked.player_account.auth_links[0].provider_key,
            "steam:76561198000077777"
        );

        // 3. Re-login via OAuth resolves to the same user_id with starter data intact
        let relogin: AuthResponse = http
            .post(format!("{base_url}/v1/auth/oauth"))
            .json(&serde_json::json!({
                "provider": "steam",
                "provider_token": "dev:76561198000077777"
            }))
            .send()
            .await
            .expect("oauth relogin")
            .json()
            .await
            .unwrap();
        assert!(!relogin.is_new_account);
        assert_eq!(relogin.player_account.user_id, guest_uid);
        assert_eq!(
            state
                .operative_instances()
                .count_documents(doc! { "user_id": &guest_uid })
                .await
                .unwrap(),
            3
        );

        // 4. Another guest trying to link the same Steam identity is rejected with 409 CONFLICT
        let guest2: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("guest2")
            .json()
            .await
            .unwrap();
        let conflict_res = http
            .post(format!("{base_url}/v1/auth/link"))
            .bearer_auth(&guest2.access_token)
            .json(&serde_json::json!({
                "provider": "steam",
                "provider_token": "dev:76561198000077777"
            }))
            .send()
            .await
            .expect("conflict link");
        assert_eq!(conflict_res.status(), reqwest::StatusCode::CONFLICT);

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_auth_oauth_new_user_refresh_rotation_and_logout_revocation() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state).await;
        let http = reqwest::Client::new();

        // 1. First-time Apple OAuth login creates & seeds account
        let login_res = http
            .post(format!("{base_url}/v1/auth/oauth"))
            .json(&serde_json::json!({
                "provider": "apple",
                "provider_token": "dev:apple_sub_9001:ninja@icloud.com",
                "operative_name": "APPLE_RAIDEN"
            }))
            .send()
            .await
            .expect("oauth new");
        assert_eq!(login_res.status(), reqwest::StatusCode::OK);
        let auth: AuthResponse = login_res.json().await.unwrap();
        assert!(auth.is_new_account);
        assert_eq!(auth.player_account.operative_name, "APPLE_RAIDEN");
        assert_eq!(
            auth.player_account.auth_links[0].email.as_deref(),
            Some("ninja@icloud.com")
        );

        // 2. Refresh token rotates to a new pair
        let refresh_res = http
            .post(format!("{base_url}/v1/auth/refresh"))
            .json(&serde_json::json!({ "refresh_token": auth.refresh_token }))
            .send()
            .await
            .expect("refresh");
        assert_eq!(refresh_res.status(), reqwest::StatusCode::OK);
        let rotated: TokenPair = refresh_res.json().await.unwrap();

        // 3. Replaying old refresh token fails with 401 UNAUTHORIZED
        let replay_res = http
            .post(format!("{base_url}/v1/auth/refresh"))
            .json(&serde_json::json!({ "refresh_token": auth.refresh_token }))
            .send()
            .await
            .expect("replay refresh");
        assert_eq!(replay_res.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 4. Logout revokes the rotated refresh token too
        let logout_res = http
            .post(format!("{base_url}/v1/auth/logout"))
            .bearer_auth(&rotated.access_token)
            .send()
            .await
            .expect("logout");
        assert_eq!(logout_res.status(), reqwest::StatusCode::OK);
        let logout_body: LogoutResponse = logout_res.json().await.unwrap();
        assert_eq!(logout_body.status, "logged_out");

        let post_logout_refresh = http
            .post(format!("{base_url}/v1/auth/refresh"))
            .json(&serde_json::json!({ "refresh_token": rotated.refresh_token }))
            .send()
            .await
            .expect("post-logout refresh");
        assert_eq!(post_logout_refresh.status(), reqwest::StatusCode::UNAUTHORIZED);

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
async fn e2e_patch_manifest_endpoint_serves_pak_chunks_and_regions() {
    let config = test_config(
        "mongodb://127.0.0.1:27017".to_string(),
        "ninja_world_patcher_e2e".to_string(),
    );
    let client_options = ClientOptions::parse(&config.mongo_uri)
        .await
        .expect("valid uri");
    let client = Client::with_options(client_options).expect("lazy client");
    let state = AppState {
        db: client.database(&config.mongo_db_name),
        config: Arc::new(config),
    };
    let (base_url, server_handle) = spawn_test_server(state).await;
    let http = reqwest::Client::new();

    let desktop_res = http
        .get(format!("{base_url}/v1/patch/manifest?platform=desktop&version=1.0.0"))
        .send()
        .await
        .expect("desktop manifest");
    assert_eq!(desktop_res.status(), reqwest::StatusCode::OK);
    let desktop: PatchManifestResponse = desktop_res.json().await.unwrap();
    assert!(desktop.update_required);
    assert_eq!(desktop.platform, "desktop");
    assert_eq!(desktop.chunks.len(), 2);
    assert_eq!(desktop.regions.len(), 3);

    let mobile_latest = http
        .get(format!("{base_url}/v1/patch/manifest?platform=mobile&version=1.0.1"))
        .send()
        .await
        .expect("mobile latest");
    assert_eq!(mobile_latest.status(), reqwest::StatusCode::OK);
    let mobile: PatchManifestResponse = mobile_latest.json().await.unwrap();
    assert!(!mobile.update_required);
    assert_eq!(mobile.total_download_bytes, 0);
    assert!(mobile.chunks.is_empty());

    let bad_platform = http
        .get(format!("{base_url}/v1/patch/manifest?platform=switch"))
        .send()
        .await
        .expect("bad platform");
    assert_eq!(bad_platform.status(), reqwest::StatusCode::UNPROCESSABLE_ENTITY);
    let err_json: Value = bad_platform.json().await.unwrap();
    assert_eq!(err_json["error"]["code"], "VALIDATION_ERROR");

    server_handle.abort();
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_profile_stamina_regen_settings_promo_and_account_deletion() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Seed guest account
        let auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("guest")
            .json()
            .await
            .unwrap();
        let uid = auth.player_account.user_id.clone();

        // 2. Backdate stamina (80/120, 17m ago => +3 stamina -> 83) and verify GET /v1/profile
        let seventeen_mins_ago = rfc3339_timestamp(Utc::now() - chrono::Duration::minutes(17));
        state
            .player_accounts()
            .update_one(
                doc! { "user_id": &uid },
                doc! {
                    "$set": {
                        "current_stamina": 80,
                        "last_stamina_timestamp": &seventeen_mins_ago,
                    }
                },
            )
            .await
            .expect("backdate stamina");

        let profile_res = http
            .get(format!("{base_url}/v1/profile"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("GET /v1/profile");
        assert_eq!(profile_res.status(), reqwest::StatusCode::OK);
        let profile: ProfileResponse = profile_res.json().await.unwrap();
        assert_eq!(profile.account.current_stamina, 83);
        assert!(profile.seconds_until_next_stamina > 0);
        assert!(profile.raiden_profile.is_some());
        assert_eq!(profile.operatives.len(), 3);
        assert_eq!(profile.gear.len(), 6);
        assert_eq!(profile.presets.len(), 1);
        assert_eq!(profile.campaign_progress.len(), 1);

        let persisted = state
            .player_accounts()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(persisted.current_stamina, 83);

        // 3. PUT /v1/settings persists battle_prefs
        let new_settings = PlayerSettings {
            battle_prefs: BattlePrefs {
                speed: 3,
                auto_chain: true,
                ult_cam_anim: false,
            },
            ..PlayerSettings::default()
        };
        let settings_res = http
            .put(format!("{base_url}/v1/settings"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "settings": new_settings }))
            .send()
            .await
            .expect("PUT /v1/settings");
        assert_eq!(settings_res.status(), reqwest::StatusCode::OK);
        let updated_settings: UpdateSettingsResponse = settings_res.json().await.unwrap();
        assert_eq!(updated_settings.settings_json.battle_prefs.speed, 3);
        assert!(updated_settings.settings_json.battle_prefs.auto_chain);

        // 4. POST /v1/promo/redeem succeeds once, then rejects duplicate with 409 CONFLICT
        let promo_res = http
            .post(format!("{base_url}/v1/promo/redeem"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "code": "kage01" }))
            .send()
            .await
            .expect("POST /v1/promo/redeem");
        assert_eq!(promo_res.status(), reqwest::StatusCode::OK);
        let promo_body: RedeemPromoResponse = promo_res.json().await.unwrap();
        assert_eq!(promo_body.redemption.code, "KAGE01");
        assert_eq!(promo_body.updated_credits, 15_000);
        assert_eq!(promo_body.updated_cyber_cores, 80);

        let dup_promo = http
            .post(format!("{base_url}/v1/promo/redeem"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "code": "KAGE01" }))
            .send()
            .await
            .expect("duplicate promo");
        assert_eq!(dup_promo.status(), reqwest::StatusCode::CONFLICT);

        // 5. DELETE /v1/account deletes player data across all collections
        let del_res = http
            .delete(format!("{base_url}/v1/account"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("DELETE /v1/account");
        assert_eq!(del_res.status(), reqwest::StatusCode::OK);
        let del_body: DeleteAccountResponse = del_res.json().await.unwrap();
        assert_eq!(del_body.status, "deleted");
        assert_eq!(del_body.user_id, uid);

        assert_eq!(
            state
                .player_accounts()
                .count_documents(doc! { "user_id": &uid })
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            state
                .operative_instances()
                .count_documents(doc! { "user_id": &uid })
                .await
                .unwrap(),
            0
        );
        assert_eq!(
            state
                .promo_redemptions()
                .count_documents(doc! { "user_id": &uid })
                .await
                .unwrap(),
            0
        );

        let post_delete_profile = http
            .get(format!("{base_url}/v1/profile"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("post-delete profile");
        assert_eq!(post_delete_profile.status(), reqwest::StatusCode::NOT_FOUND);

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_squad_presets_list_validate_and_upsert_persists_with_compiled_power() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Seed guest account
        let auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("guest")
            .json()
            .await
            .unwrap();

        // 2. GET /v1/squad/presets returns seeded preset_01 with 4/4 chain and compiled power
        let list_res = http
            .get(format!("{base_url}/v1/squad/presets"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("GET /v1/squad/presets");
        assert_eq!(list_res.status(), reqwest::StatusCode::OK);
        let initial: ListSquadPresetsResponse = list_res.json().await.unwrap();
        assert_eq!(initial.max_presets, 5);
        assert_eq!(initial.presets.len(), 1);
        assert_eq!(initial.presets[0].preset.preset_id, "preset_01");
        assert_eq!(initial.presets[0].synergy.status_label, "4/4 ACTIVE");
        assert_eq!(initial.presets[0].active_chain_links.len(), 3);
        let campaign_power = initial.presets[0].squad_power;
        assert!(campaign_power > 0);

        let standard_positions = [
            serde_json::json!({ "x": 1, "y": 1, "turn_priority": 1 }),
            serde_json::json!({ "x": 2, "y": 1, "turn_priority": 2 }),
            serde_json::json!({ "x": 0, "y": 2, "turn_priority": 3 }),
            serde_json::json!({ "x": 2, "y": 2, "turn_priority": 4 }),
        ];

        // 3. Invalid or duplicate squad payloads must be rejected with 400 BAD_REQUEST
        let invalid_cases = [
            // Non-Raiden Slot A
            serde_json::json!({
                "preset_name": "Invalid Slot A",
                "slot_a_raiden_id": "reiko",
                "slots_bcd": ["reiko", "jinx", "xenon"],
                "formation_positions": standard_positions,
            }),
            // Duplicate companion across B/C/D
            serde_json::json!({
                "preset_name": "Duplicate Slot",
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "reiko", "xenon"],
                "formation_positions": standard_positions,
            }),
            // Unowned companion
            serde_json::json!({
                "preset_name": "Unowned Operative",
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "jinx", "kurogane_boss"],
                "formation_positions": standard_positions,
            }),
            // Duplicate formation coordinate
            serde_json::json!({
                "preset_name": "Overlapping Tiles",
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "jinx", "xenon"],
                "formation_positions": [
                    { "x": 1, "y": 1, "turn_priority": 1 },
                    { "x": 1, "y": 1, "turn_priority": 2 },
                    { "x": 0, "y": 2, "turn_priority": 3 },
                    { "x": 2, "y": 2, "turn_priority": 4 }
                ],
            }),
            // Invalid turn priority
            serde_json::json!({
                "preset_name": "Bad Turn Priority",
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "jinx", "xenon"],
                "formation_positions": [
                    { "x": 1, "y": 1, "turn_priority": 1 },
                    { "x": 2, "y": 1, "turn_priority": 2 },
                    { "x": 0, "y": 2, "turn_priority": 3 },
                    { "x": 2, "y": 2, "turn_priority": 9 }
                ],
            }),
        ];

        for bad_payload in invalid_cases {
            let bad_res = http
                .put(format!("{base_url}/v1/squad/presets/preset_01"))
                .bearer_auth(&auth.access_token)
                .json(&bad_payload)
                .send()
                .await
                .expect("invalid preset put");
            assert_eq!(bad_res.status(), reqwest::StatusCode::BAD_REQUEST);
            let err_json: Value = bad_res.json().await.unwrap();
            assert_eq!(err_json["error"]["code"], "BAD_REQUEST");
        }

        // 4. Upsert preset_boss_rush with broken chain order (xenon first) & is_active=true
        let boss_rush_res = http
            .put(format!("{base_url}/v1/squad/presets/preset_boss_rush"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "preset_name": "Kurogane Boss Rush",
                "is_active": true,
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["xenon", "reiko", "jinx"],
                "formation_positions": standard_positions,
            }))
            .send()
            .await
            .expect("upsert preset_boss_rush");
        assert_eq!(boss_rush_res.status(), reqwest::StatusCode::OK);
        let boss_rush: UpsertSquadPresetResponse = boss_rush_res.json().await.unwrap();
        assert_eq!(boss_rush.preset.preset_id, "preset_boss_rush");
        assert!(boss_rush.preset.is_active);
        assert_eq!(boss_rush.synergy.status_label, "2/4 ACTIVE");
        assert_eq!(boss_rush.active_chain_links.len(), 1);
        assert!(boss_rush.squad_power < campaign_power);

        // Verify persistence and exclusive is_active toggle via GET /v1/squad/presets
        let after_list: ListSquadPresetsResponse = http
            .get(format!("{base_url}/v1/squad/presets"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("GET /v1/squad/presets after upsert")
            .json()
            .await
            .unwrap();
        assert_eq!(after_list.presets.len(), 2);
        let p01 = after_list
            .presets
            .iter()
            .find(|p| p.preset.preset_id == "preset_01")
            .unwrap();
        let p_rush = after_list
            .presets
            .iter()
            .find(|p| p.preset.preset_id == "preset_boss_rush")
            .unwrap();
        assert!(!p01.preset.is_active);
        assert!(p_rush.preset.is_active);

        // 5. Fill up to 5 presets, then verify a 6th distinct preset is rejected with 400
        for extra_id in ["preset_03", "preset_04", "preset_05"] {
            let res = http
                .put(format!("{base_url}/v1/squad/presets/{extra_id}"))
                .bearer_auth(&auth.access_token)
                .json(&serde_json::json!({
                    "preset_name": format!("Squad {extra_id}"),
                    "is_active": false,
                    "slot_a_raiden_id": "raiden",
                    "slots_bcd": ["reiko", "jinx", null],
                    "formation_positions": standard_positions,
                }))
                .send()
                .await
                .expect("create extra preset");
            assert_eq!(res.status(), reqwest::StatusCode::OK);
        }

        let sixth_res = http
            .put(format!("{base_url}/v1/squad/presets/preset_06"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "preset_name": "Sixth Over Limit",
                "is_active": false,
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "jinx", "xenon"],
                "formation_positions": standard_positions,
            }))
            .send()
            .await
            .expect("6th preset over limit");
        assert_eq!(sixth_res.status(), reqwest::StatusCode::BAD_REQUEST);

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_hero_raiden_cosmetics_skill_tree_protocols_and_companion_upgrades() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Seed guest account (10,000 credits, 200 cyber_parts, 6 trigger_chips, 50 cyber_cores, Raiden xp=0)
        let auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("guest")
            .json()
            .await
            .unwrap();
        let uid = auth.player_account.user_id.clone();

        // 2. GET /v1/heroes returns Raiden + 3 companions + 6-node skill tree catalog
        let roster_res = http
            .get(format!("{base_url}/v1/heroes"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("GET /v1/heroes");
        assert_eq!(roster_res.status(), reqwest::StatusCode::OK);
        let roster: HeroesRosterResponse = roster_res.json().await.unwrap();
        assert_eq!(roster.raiden.operative_id, "raiden");
        assert_eq!(roster.companions.len(), 3);
        assert_eq!(roster.skill_tree_catalog.len(), 6);
        let base_spd = roster.raiden_compiled.payload.final_spd;
        let base_reiko_power = roster
            .companions
            .iter()
            .find(|c| c.operative.operative_id == "reiko")
            .unwrap()
            .compiled
            .operative_power;

        // 3. PUT /v1/heroes/raiden/cosmetics accepts valid IDs and rejects unknown with 400
        let bad_cosmetic = http
            .put(format!("{base_url}/v1/heroes/raiden/cosmetics"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "cosmetic_shader_id": "invalid_shader",
                "visor_style_id": "visor_hud_v2",
                "plasma_blade_variant_id": "blade_void_edge",
            }))
            .send()
            .await
            .expect("invalid cosmetics");
        assert_eq!(bad_cosmetic.status(), reqwest::StatusCode::BAD_REQUEST);

        let cosmetic_res = http
            .put(format!("{base_url}/v1/heroes/raiden/cosmetics"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "cosmetic_shader_id": "void_violet_chrome",
                "visor_style_id": "visor_tactical_hud_v3",
                "plasma_blade_variant_id": "blade_void_edge",
            }))
            .send()
            .await
            .expect("valid cosmetics");
        assert_eq!(cosmetic_res.status(), reqwest::StatusCode::OK);
        let cosmetic_body: UpdateRaidenCosmeticsResponse = cosmetic_res.json().await.unwrap();
        assert_eq!(cosmetic_body.raiden.cosmetic_shader_id, "void_violet_chrome");

        // 4. PUT /v1/heroes/raiden/protocols updates protocols + combo sequence and rejects unknown
        let bad_proto = http
            .put(format!("{base_url}/v1/heroes/raiden/protocols"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "equipped_trigger_protocols": ["proto_unknown"],
                "starter_combo_sequence": ["strike", "displace"],
            }))
            .send()
            .await
            .expect("invalid protocol");
        assert_eq!(bad_proto.status(), reqwest::StatusCode::BAD_REQUEST);

        let proto_res = http
            .put(format!("{base_url}/v1/heroes/raiden/protocols"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "equipped_trigger_protocols": ["proto_ignite_displace", "proto_stealth_opening"],
                "starter_combo_sequence": ["strike", "displace"],
            }))
            .send()
            .await
            .expect("valid protocols");
        assert_eq!(proto_res.status(), reqwest::StatusCode::OK);
        let proto_body: UpdateRaidenProtocolsResponse = proto_res.json().await.unwrap();
        assert_eq!(proto_body.raiden.equipped_trigger_protocols.len(), 2);

        // 5. POST /v1/heroes/raiden/skill-tree/unlock checks prerequisites, XP, credits, and duplicates
        let missing_prereq = http
            .post(format!("{base_url}/v1/heroes/raiden/skill-tree/unlock"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "node_id": "node_displace_mastery_03" }))
            .send()
            .await
            .expect("missing prerequisite");
        assert_eq!(missing_prereq.status(), reqwest::StatusCode::BAD_REQUEST);

        // Insufficient XP (Raiden starts at xp=0, node_shadow_step_02 requires 1,000 XP)
        let low_xp_res = http
            .post(format!("{base_url}/v1/heroes/raiden/skill-tree/unlock"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "node_id": "node_shadow_step_02" }))
            .send()
            .await
            .expect("insufficient xp");
        assert_eq!(low_xp_res.status(), reqwest::StatusCode::BAD_REQUEST);
        let acc_after_fail = state
            .player_accounts()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(acc_after_fail.credits, 10_000);

        // Seed Raiden XP = 5,000 and unlock node_shadow_step_02 (cost: 5,000 credits, 1,000 XP, +8 SPD)
        state
            .custom_hero_profiles()
            .update_one(
                doc! { "user_id": &uid },
                doc! { "$set": { "xp": 5_000_i64 } },
            )
            .await
            .expect("seed raiden xp");

        let unlock_res = http
            .post(format!("{base_url}/v1/heroes/raiden/skill-tree/unlock"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "node_id": "node_shadow_step_02" }))
            .send()
            .await
            .expect("unlock node_shadow_step_02");
        assert_eq!(unlock_res.status(), reqwest::StatusCode::OK);
        let unlocked: UnlockSkillNodeResponse = unlock_res.json().await.unwrap();
        assert_eq!(unlocked.unlocked_node_id, "node_shadow_step_02");
        assert_eq!(unlocked.remaining_credits, 5_000);
        assert_eq!(unlocked.remaining_hero_xp, 4_000);
        assert!(unlocked.compiled.payload.final_spd >= base_spd + 8);
        assert!(unlocked
            .raiden
            .unlocked_skill_nodes
            .contains(&"node_shadow_step_02".to_string()));

        // Duplicate unlock returns 409 CONFLICT without re-deducting
        let dup_unlock = http
            .post(format!("{base_url}/v1/heroes/raiden/skill-tree/unlock"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "node_id": "node_shadow_step_02" }))
            .send()
            .await
            .expect("duplicate unlock");
        assert_eq!(dup_unlock.status(), reqwest::StatusCode::CONFLICT);
        let acc_after_dup = state
            .player_accounts()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(acc_after_dup.credits, 5_000);

        // 6. POST /v1/heroes/raiden/upgrade is rejected with 400
        let raiden_upgrade = http
            .post(format!("{base_url}/v1/heroes/raiden/upgrade"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "action": "level_up", "levels": 1 }))
            .send()
            .await
            .expect("raiden upgrade rejected");
        assert_eq!(raiden_upgrade.status(), reqwest::StatusCode::BAD_REQUEST);

        // 7. Companion upgrades: level_up, upgrade_skill, promote_rank (insufficient then sufficient)
        let lvl_res = http
            .post(format!("{base_url}/v1/heroes/reiko/upgrade"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "action": "level_up", "levels": 2 }))
            .send()
            .await
            .expect("reiko level_up");
        assert_eq!(lvl_res.status(), reqwest::StatusCode::OK);
        let lvl_body: UpgradeOperativeResponse = lvl_res.json().await.unwrap();
        assert_eq!(lvl_body.operative.level, 3);
        assert_eq!(lvl_body.credits_spent, 1_500);
        assert_eq!(lvl_body.cyber_parts_spent, 30);
        assert_eq!(lvl_body.remaining_credits, 3_500);
        assert_eq!(lvl_body.remaining_cyber_parts, 170);
        assert!(lvl_body.compiled.operative_power > base_reiko_power);

        let skill_res = http
            .post(format!("{base_url}/v1/heroes/reiko/upgrade"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "action": "upgrade_skill",
                "skill_id": "shadow_kunai",
            }))
            .send()
            .await
            .expect("reiko upgrade_skill");
        assert_eq!(skill_res.status(), reqwest::StatusCode::OK);
        let skill_body: UpgradeOperativeResponse = skill_res.json().await.unwrap();
        assert_eq!(skill_body.operative.skill_levels.get("shadow_kunai"), Some(&2));
        assert_eq!(skill_body.remaining_credits, 2_500);
        assert_eq!(skill_body.remaining_trigger_chips, 5);

        // Promote rank 3 -> 4 costs 6,000 credits (currently 2,500) -> 400
        let poor_promote = http
            .post(format!("{base_url}/v1/heroes/reiko/upgrade"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "action": "promote_rank" }))
            .send()
            .await
            .expect("poor promote_rank");
        assert_eq!(poor_promote.status(), reqwest::StatusCode::BAD_REQUEST);

        // Top up credits and retry promote_rank -> 200
        state
            .player_accounts()
            .update_one(
                doc! { "user_id": &uid },
                doc! { "$inc": { "credits": 10_000_i64 } },
            )
            .await
            .expect("top up credits");

        let promote_res = http
            .post(format!("{base_url}/v1/heroes/reiko/upgrade"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "action": "promote_rank" }))
            .send()
            .await
            .expect("promote_rank");
        assert_eq!(promote_res.status(), reqwest::StatusCode::OK);
        let promote_body: UpgradeOperativeResponse = promote_res.json().await.unwrap();
        assert_eq!(promote_body.operative.rank_stars, 4);
        assert_eq!(promote_body.credits_spent, 6_000);
        assert_eq!(promote_body.trigger_chips_spent, 3);
        assert_eq!(promote_body.cyber_cores_spent, 15);
        assert_eq!(promote_body.remaining_credits, 6_500);
        assert_eq!(promote_body.remaining_trigger_chips, 2);
        assert_eq!(promote_body.remaining_cyber_cores, 35);

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_gear_equip_auto_equip_enhance_milestones_forge_flags_and_dismantle() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Seed guest account (10,000 credits, 200 cyber_parts, 3 blueprints, 6 trigger_chips)
        let auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("guest")
            .json()
            .await
            .unwrap();
        let uid = auth.player_account.user_id.clone();

        // Top up credits slightly so forging + enhancing +3 fits cleanly
        state
            .player_accounts()
            .update_one(
                doc! { "user_id": &uid },
                doc! { "$inc": { "credits": 20_000_i64, "cyber_parts": 300_i64 } },
            )
            .await
            .expect("top up resources");

        // 2. GET /v1/gear returns 6 starter items and 6 forge recipes
        let list_res = http
            .get(format!("{base_url}/v1/gear"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("GET /v1/gear");
        assert_eq!(list_res.status(), reqwest::StatusCode::OK);
        let initial_gear: ListGearResponse = list_res.json().await.unwrap();
        assert_eq!(initial_gear.gear.len(), 6);
        assert_eq!(initial_gear.forge_recipes.len(), 6);

        let old_raiden_blade_id = initial_gear
            .gear
            .iter()
            .find(|g| g.slot == GearSlot::PlasmaBlade && g.owner_operative_id.as_deref() == Some("raiden"))
            .expect("starter raiden blade")
            .gear_id
            .clone();

        // 3. POST /v1/gear/forge crafts a Ghost Protocol blade
        let forge_res = http
            .post(format!("{base_url}/v1/gear/forge"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "recipe_id": "recipe_ghost_blade" }))
            .send()
            .await
            .expect("POST /v1/gear/forge");
        assert_eq!(forge_res.status(), reqwest::StatusCode::OK);
        let forged: ForgeGearResponse = forge_res.json().await.unwrap();
        let forged_id = forged.gear.gear_id.clone();
        assert_eq!(forged.gear.slot, GearSlot::PlasmaBlade);
        assert_eq!(forged.gear.enhance_level, 1);
        assert_eq!(forged.remaining_blueprints, 2);
        assert_eq!(forged.remaining_trigger_chips, 4);
        let credits_after_forge = forged.remaining_credits;

        // 4. POST /v1/gear/{gear_id}/enhance twice (+1 -> +2 non-milestone, +2 -> +3 milestone)
        let enh2_res = http
            .post(format!("{base_url}/v1/gear/{forged_id}/enhance"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("enhance to +2");
        assert_eq!(enh2_res.status(), reqwest::StatusCode::OK);
        let enh2: EnhanceGearResponse = enh2_res.json().await.unwrap();
        assert_eq!(enh2.gear.enhance_level, 2);
        assert!(!enh2.outcome.milestone_triggered);
        assert!(enh2.remaining_credits < credits_after_forge);

        let enh3_res = http
            .post(format!("{base_url}/v1/gear/{forged_id}/enhance"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("enhance to +3");
        assert_eq!(enh3_res.status(), reqwest::StatusCode::OK);
        let enh3: EnhanceGearResponse = enh3_res.json().await.unwrap();
        assert_eq!(enh3.gear.enhance_level, 3);
        assert!(enh3.outcome.milestone_triggered);
        assert!(
            enh3.outcome.rolled_substat.is_some() || enh3.outcome.boosted_substat.is_some(),
            "milestone +3 must roll or boost a procedural substat"
        );
        assert!(enh3.remaining_credits < enh2.remaining_credits);

        // 5. POST /v1/gear/equip swaps forged blade onto raiden and detaches old blade
        let equip_res = http
            .post(format!("{base_url}/v1/gear/equip"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({
                "operative_id": "raiden",
                "gear_id": &forged_id,
            }))
            .send()
            .await
            .expect("POST /v1/gear/equip");
        assert_eq!(equip_res.status(), reqwest::StatusCode::OK);
        let equip_body: EquipGearResponse = equip_res.json().await.unwrap();
        assert_eq!(equip_body.equipped_gear_id.as_deref(), Some(forged_id.as_str()));
        assert_eq!(
            equip_body.unequipped_gear_id.as_deref(),
            Some(old_raiden_blade_id.as_str())
        );

        // 6. POST /v1/gear/auto-equip/raiden equips open unequipped starter gear without stealing teammates' gear
        let auto_res = http
            .post(format!("{base_url}/v1/gear/auto-equip/raiden"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("POST /v1/gear/auto-equip/raiden");
        assert_eq!(auto_res.status(), reqwest::StatusCode::OK);
        let auto_body: AutoEquipResponse = auto_res.json().await.unwrap();
        assert_eq!(auto_body.equipped_count, 4); // Blade + Rig + unequipped Boots + unequipped Implant
        // Confirm Reiko's visor and Jinx's core were NOT stolen.
        let reiko = state
            .operative_instances()
            .find_one(doc! { "user_id": &uid, "operative_id": "reiko" })
            .await
            .unwrap()
            .unwrap();
        let jinx = state
            .operative_instances()
            .find_one(doc! { "user_id": &uid, "operative_id": "jinx" })
            .await
            .unwrap()
            .unwrap();
        assert!(reiko.equipped_gear(GearSlot::NeuralVisor).is_some());
        assert!(jinx.equipped_gear(GearSlot::ProtocolCore).is_some());

        // 7. PATCH flags protect old blade from dismantle (locked, then favorite)
        let lock_res = http
            .patch(format!("{base_url}/v1/gear/{old_raiden_blade_id}/flags"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "is_locked": true }))
            .send()
            .await
            .expect("lock gear");
        assert_eq!(lock_res.status(), reqwest::StatusCode::OK);
        let locked_body: UpdateGearFlagsResponse = lock_res.json().await.unwrap();
        assert!(locked_body.gear.is_locked);

        let blocked_locked = http
            .post(format!("{base_url}/v1/gear/dismantle"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "gear_ids": [&old_raiden_blade_id] }))
            .send()
            .await
            .expect("dismantle locked");
        assert_eq!(blocked_locked.status(), reqwest::StatusCode::BAD_REQUEST);

        let fav_res = http
            .patch(format!("{base_url}/v1/gear/{old_raiden_blade_id}/flags"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "is_locked": false, "is_favorite": true }))
            .send()
            .await
            .expect("favorite gear");
        assert_eq!(fav_res.status(), reqwest::StatusCode::OK);

        let blocked_fav = http
            .post(format!("{base_url}/v1/gear/dismantle"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "gear_ids": [&old_raiden_blade_id] }))
            .send()
            .await
            .expect("dismantle favorite");
        assert_eq!(blocked_fav.status(), reqwest::StatusCode::BAD_REQUEST);

        // Unlock & unfavorite old blade, then bulk dismantle [old_blade, equipped_forged_blade]
        let clear_res = http
            .patch(format!("{base_url}/v1/gear/{old_raiden_blade_id}/flags"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "is_favorite": false }))
            .send()
            .await
            .expect("clear favorite");
        assert_eq!(clear_res.status(), reqwest::StatusCode::OK);

        let credits_before_dismantle = state
            .player_accounts()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .unwrap()
            .credits;

        let dismantle_res = http
            .post(format!("{base_url}/v1/gear/dismantle"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "gear_ids": [&old_raiden_blade_id, &forged_id] }))
            .send()
            .await
            .expect("bulk dismantle");
        assert_eq!(dismantle_res.status(), reqwest::StatusCode::OK);
        let dismantled: DismantleGearResponse = dismantle_res.json().await.unwrap();
        assert_eq!(dismantled.dismantled_gear_ids, vec![old_raiden_blade_id.clone()]);
        assert_eq!(dismantled.skipped.len(), 1);
        assert_eq!(dismantled.skipped[0].gear_id, forged_id);
        assert_eq!(dismantled.skipped[0].reason, "equipped");
        assert!(dismantled.credits_gained > 0);
        assert!(dismantled.cyber_parts_gained > 0);
        assert_eq!(
            dismantled.remaining_credits,
            credits_before_dismantle + dismantled.credits_gained
        );

        let still_there = state
            .cyber_gear_instances()
            .find_one(doc! { "user_id": &uid, "gear_id": &old_raiden_blade_id })
            .await
            .unwrap();
        assert!(still_there.is_none());

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_campaign_stages_merge_and_three_star_auto_sweep() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Seed guest account (120/120 stamina, stage 1.1 unlocked at 0 stars)
        let auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("guest")
            .json()
            .await
            .unwrap();
        let uid = auth.player_account.user_id.clone();

        // 2. GET /v1/campaign/stages returns 4 sectors / 10 stages; 1.1 unlocked, 1.2 locked
        let initial_res = http
            .get(format!("{base_url}/v1/campaign/stages"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("GET /v1/campaign/stages");
        assert_eq!(initial_res.status(), reqwest::StatusCode::OK);
        let initial: CampaignStagesResponse = initial_res.json().await.unwrap();
        assert_eq!(initial.sectors.len(), 4);
        assert_eq!(
            initial
                .sectors
                .iter()
                .map(|s| s.stages.len())
                .sum::<usize>(),
            10
        );
        assert!(initial.sectors[0].stages[0].unlocked);
        assert!(!initial.sectors[0].stages[0].auto_sweep_unlocked);
        assert!(!initial.sectors[0].stages[1].unlocked);

        // 3. Auto-Sweep fails with 403 when stage has 0 stars; stamina untouched
        let zero_sweep = http
            .post(format!("{base_url}/v1/campaign/sweep"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "stage_id": "sector_01_stage_1.1", "count": 1 }))
            .send()
            .await
            .expect("0-star sweep");
        assert_eq!(zero_sweep.status(), reqwest::StatusCode::FORBIDDEN);

        // 4. Auto-Sweep still fails with 403 at 2 stars
        state
            .campaign_progress()
            .update_one(
                doc! { "user_id": &uid, "stage_id": "sector_01_stage_1.1" },
                doc! { "$set": { "best_stars": 2_i64, "clear_count": 1_i64 } },
            )
            .await
            .expect("set 2 stars");

        let two_sweep = http
            .post(format!("{base_url}/v1/campaign/sweep"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "stage_id": "sector_01_stage_1.1", "count": 1 }))
            .send()
            .await
            .expect("2-star sweep");
        assert_eq!(two_sweep.status(), reqwest::StatusCode::FORBIDDEN);

        // Stamina must remain untouched after rejected sweeps
        let acc_untouched = state
            .player_accounts()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(acc_untouched.current_stamina, 120);

        // 5. Promote stage 1.1 to 3 stars -> unlocks Auto-Sweep on 1.1 and unlocks 1.2
        state
            .campaign_progress()
            .update_one(
                doc! { "user_id": &uid, "stage_id": "sector_01_stage_1.1" },
                doc! { "$set": { "best_stars": 3_i64, "clear_count": 1_i64 } },
            )
            .await
            .expect("set 3 stars");

        let unlocked_stages: CampaignStagesResponse = http
            .get(format!("{base_url}/v1/campaign/stages"))
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .expect("GET stages after 3 stars")
            .json()
            .await
            .unwrap();
        assert!(unlocked_stages.sectors[0].stages[0].auto_sweep_unlocked);
        assert!(unlocked_stages.sectors[0].stages[1].unlocked);

        // 6. Sweep 3x on stage 1.1 (cost: 6 * 3 = 18 stamina) -> 200 OK & persisted rewards
        let sweep_res = http
            .post(format!("{base_url}/v1/campaign/sweep"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "stage_id": "sector_01_stage_1.1", "count": 3 }))
            .send()
            .await
            .expect("3-star sweep");
        assert_eq!(sweep_res.status(), reqwest::StatusCode::OK);
        let swept: CampaignSweepResponse = sweep_res.json().await.unwrap();
        assert_eq!(swept.sweep_count, 3);
        assert_eq!(swept.stamina_spent, 18);
        assert_eq!(swept.remaining_stamina, 102);
        assert!(swept.updated_credits > acc_untouched.credits);
        assert!(swept.updated_cyber_parts > acc_untouched.cyber_parts);
        assert!(swept.updated_trigger_chips > acc_untouched.trigger_chips);
        assert_eq!(swept.updated_hero_xp, 1_350);

        let prog_after = state
            .campaign_progress()
            .find_one(doc! { "user_id": &uid, "stage_id": "sector_01_stage_1.1" })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(prog_after.clear_count, 4);

        // 7. Low stamina sweep returns 422 VALIDATION_ERROR; unknown stage returns 404 NOT_FOUND
        state
            .player_accounts()
            .update_one(
                doc! { "user_id": &uid },
                doc! {
                    "$set": {
                        "current_stamina": 5_i64,
                        "last_stamina_timestamp": rfc3339_timestamp(Utc::now()),
                    }
                },
            )
            .await
            .expect("lower stamina");

        let low_stamina_res = http
            .post(format!("{base_url}/v1/campaign/sweep"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "stage_id": "sector_01_stage_1.1", "count": 1 }))
            .send()
            .await
            .expect("low stamina sweep");
        assert_eq!(low_stamina_res.status(), reqwest::StatusCode::UNPROCESSABLE_ENTITY);

        let unknown_stage = http
            .post(format!("{base_url}/v1/campaign/sweep"))
            .bearer_auth(&auth.access_token)
            .json(&serde_json::json!({ "stage_id": "sector_99_stage_9.9", "count": 1 }))
            .send()
            .await
            .expect("unknown stage sweep");
        assert_eq!(unknown_stage.status(), reqwest::StatusCode::NOT_FOUND);

        server_handle.abort();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn e2e_admin_rbac_grant_vera_and_role_management() {
    with_isolated_db(|mut config, db| async move {
        config.admin_emails = vec!["boss@ninjaworld.gg".to_string()];
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Regular player signs in via OAuth -> role is player
        let player_auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/oauth"))
            .json(&serde_json::json!({
                "provider": "google_play",
                "provider_token": "dev:player_one:player@ninjaworld.gg",
                "operative_name": "PLAYER_ONE"
            }))
            .send()
            .await
            .expect("player oauth")
            .json()
            .await
            .unwrap();
        let player_uid = player_auth.player_account.user_id.clone();
        assert_eq!(
            player_auth.player_account.role,
            ninja_world_api::models::UserRole::Player
        );

        // 2. Non-admin receives 403 FORBIDDEN on all /v1/admin/* endpoints
        for (method, path, body) in [
            ("GET", format!("/v1/admin/players"), None),
            (
                "POST",
                format!("/v1/admin/players/{player_uid}/heroes"),
                Some(serde_json::json!({ "operative_id": "vera" })),
            ),
            (
                "PUT",
                format!("/v1/admin/players/{player_uid}/role"),
                Some(serde_json::json!({ "role": "admin" })),
            ),
        ] {
            let mut req = match method {
                "GET" => http.get(format!("{base_url}{path}")),
                "POST" => http.post(format!("{base_url}{path}")),
                _ => http.put(format!("{base_url}{path}")),
            }
            .bearer_auth(&player_auth.access_token);
            if let Some(b) = body {
                req = req.json(&b);
            }
            let res = req.send().await.expect("forbidden admin request");
            assert_eq!(res.status(), reqwest::StatusCode::FORBIDDEN);
        }

        // 3. Player cannot save squad with unowned vera yet (400)
        let squad_before = http
            .put(format!("{base_url}/v1/squad/presets/preset_01"))
            .bearer_auth(&player_auth.access_token)
            .json(&serde_json::json!({
                "preset_name": "Campaign Alpha",
                "is_active": true,
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "jinx", "vera"],
                "formation_positions": [
                    { "x": 1, "y": 1, "turn_priority": 1 },
                    { "x": 2, "y": 1, "turn_priority": 2 },
                    { "x": 0, "y": 2, "turn_priority": 3 },
                    { "x": 2, "y": 2, "turn_priority": 4 }
                ]
            }))
            .send()
            .await
            .expect("squad before vera");
        assert_eq!(squad_before.status(), reqwest::StatusCode::BAD_REQUEST);

        // 4. Bootstrap admin signs in -> auto-promoted to ADMIN
        let admin_auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/oauth"))
            .json(&serde_json::json!({
                "provider": "google_play",
                "provider_token": "dev:boss_uid:Boss@NinjaWorld.gg",
                "operative_name": "BOSS_ADMIN"
            }))
            .send()
            .await
            .expect("admin oauth")
            .json()
            .await
            .unwrap();
        let admin_uid = admin_auth.player_account.user_id.clone();
        assert_eq!(
            admin_auth.player_account.role,
            ninja_world_api::models::UserRole::Admin
        );

        // 5. Admin grants vera to player_one -> 200 OK; duplicate -> 409 CONFLICT
        let grant_res = http
            .post(format!("{base_url}/v1/admin/players/{player_uid}/heroes"))
            .bearer_auth(&admin_auth.access_token)
            .json(&serde_json::json!({ "operative_id": "vera", "level": 10 }))
            .send()
            .await
            .expect("grant vera");
        assert_eq!(grant_res.status(), reqwest::StatusCode::OK);
        let granted: ninja_world_api::routes::admin::GrantHeroResponse =
            grant_res.json().await.unwrap();
        assert_eq!(granted.operative.operative_id, "vera");
        assert_eq!(granted.operative.level, 10);
        assert!(granted.owned_operative_ids.contains(&"vera".to_string()));

        // 5b. Admin grants kaelen to player_one -> 200 OK
        let grant_kaelen = http
            .post(format!("{base_url}/v1/admin/players/{player_uid}/heroes"))
            .bearer_auth(&admin_auth.access_token)
            .json(&serde_json::json!({ "operative_id": "kaelen", "level": 12 }))
            .send()
            .await
            .expect("grant kaelen");
        assert_eq!(grant_kaelen.status(), reqwest::StatusCode::OK);
        let granted_k: ninja_world_api::routes::admin::GrantHeroResponse =
            grant_kaelen.json().await.unwrap();
        assert_eq!(granted_k.operative.operative_id, "kaelen");
        assert_eq!(granted_k.operative.level, 12);
        assert!(granted_k.owned_operative_ids.contains(&"kaelen".to_string()));

        // 5c. Player saves custom Raiden skill loadout -> 200 OK
        let loadout_res = http
            .put(format!("{base_url}/v1/heroes/raiden/loadout"))
            .bearer_auth(&player_auth.access_token)
            .json(&serde_json::json!({
                "display_name": "KAGE-01 // CUSTOM",
                "custom_skill_loadout": {
                    "normal_starter_id": "kage_normal_shadow_sweep",
                    "skill_01_id": "kage_s01_rail_kick",
                    "skill_02_id": "kage_s02_phantom_crush",
                    "skill_03_support_id": "kage_s03_nano_restore",
                    "ultimate_id": "kage_ult_eclipse_sever"
                }
            }))
            .send()
            .await
            .expect("update raiden loadout");
        assert_eq!(loadout_res.status(), reqwest::StatusCode::OK);
        let loadout_body: ninja_world_api::routes::hero::UpdateRaidenLoadoutResponse =
            loadout_res.json().await.unwrap();
        assert_eq!(loadout_body.raiden.display_name, "KAGE-01 // CUSTOM");
        assert_eq!(
            loadout_body
                .compiled
                .payload
                .custom_skill_loadout
                .unwrap()
                .normal_starter_id,
            "kage_normal_shadow_sweep"
        );

        let dup_grant = http
            .post(format!("{base_url}/v1/admin/players/{player_uid}/heroes"))
            .bearer_auth(&admin_auth.access_token)
            .json(&serde_json::json!({ "operative_id": "vera" }))
            .send()
            .await
            .expect("duplicate grant vera");
        assert_eq!(dup_grant.status(), reqwest::StatusCode::CONFLICT);

        // 6. Player can now save squad preset with vera -> 200 OK!
        let squad_after = http
            .put(format!("{base_url}/v1/squad/presets/preset_01"))
            .bearer_auth(&player_auth.access_token)
            .json(&serde_json::json!({
                "preset_name": "Campaign Alpha",
                "is_active": true,
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "jinx", "vera"],
                "formation_positions": [
                    { "x": 1, "y": 1, "turn_priority": 1 },
                    { "x": 2, "y": 1, "turn_priority": 2 },
                    { "x": 0, "y": 2, "turn_priority": 3 },
                    { "x": 2, "y": 2, "turn_priority": 4 }
                ]
            }))
            .send()
            .await
            .expect("squad after vera");
        assert_eq!(squad_after.status(), reqwest::StatusCode::OK);

        // 7. Admin cannot demote self (400)
        let self_demote = http
            .put(format!("{base_url}/v1/admin/players/{admin_uid}/role"))
            .bearer_auth(&admin_auth.access_token)
            .json(&serde_json::json!({ "role": "player" }))
            .send()
            .await
            .expect("self demote");
        assert_eq!(self_demote.status(), reqwest::StatusCode::BAD_REQUEST);

        // 8. Admin promotes player_one to ADMIN -> player_one can now grant vera to admin
        let promote_res = http
            .put(format!("{base_url}/v1/admin/players/{player_uid}/role"))
            .bearer_auth(&admin_auth.access_token)
            .json(&serde_json::json!({ "role": "admin" }))
            .send()
            .await
            .expect("promote player_one");
        assert_eq!(promote_res.status(), reqwest::StatusCode::OK);

        let grant_vera_to_admin = http
            .post(format!("{base_url}/v1/admin/players/{admin_uid}/heroes"))
            .bearer_auth(&player_auth.access_token)
            .json(&serde_json::json!({ "operative_id": "vera" }))
            .send()
            .await
            .expect("promoted admin grants vera");
        assert_eq!(grant_vera_to_admin.status(), reqwest::StatusCode::OK);

        // 9. Admin demotes player_one back to PLAYER -> player_one gets 403 again
        let demote_res = http
            .put(format!("{base_url}/v1/admin/players/{player_uid}/role"))
            .bearer_auth(&admin_auth.access_token)
            .json(&serde_json::json!({ "role": "player" }))
            .send()
            .await
            .expect("demote player_one");
        assert_eq!(demote_res.status(), reqwest::StatusCode::OK);

        let denied_again = http
            .get(format!("{base_url}/v1/admin/players"))
            .bearer_auth(&player_auth.access_token)
            .send()
            .await
            .expect("demoted player denied");
        assert_eq!(denied_again.status(), reqwest::StatusCode::FORBIDDEN);

        // 10. Revoking vera while equipped in squad_presets returns 409 CONFLICT
        let revoke_equipped = http
            .delete(format!("{base_url}/v1/admin/players/{player_uid}/heroes/vera"))
            .bearer_auth(&admin_auth.access_token)
            .send()
            .await
            .expect("revoke equipped vera");
        assert_eq!(revoke_equipped.status(), reqwest::StatusCode::CONFLICT);

        server_handle.abort();
    })
    .await;
}
