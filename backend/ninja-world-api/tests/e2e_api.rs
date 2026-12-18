use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::body::to_bytes;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::Utc;
use mongodb::bson::{doc, Document};
use mongodb::options::ClientOptions;
use mongodb::{Client, Database};
use serde_json::Value;
use tokio::net::TcpListener;
use uuid::Uuid;

use ninja_world_api::app::{build_router, HealthResponse};
use ninja_world_api::config::AppConfig;
use ninja_world_api::db::{collections, connect_mongo, ensure_indexes, AppState};
use ninja_world_api::error::AppError;
use ninja_world_api::models::{
    AccountStatus, AuthLink, AuthProvider, BattleSession, BattleStatus, CampaignProgress,
    ClanAffiliation, CombatInputContract, CombatVerb, CustomHeroProfile, CyberGearInstance,
    FormationPosition, GearRarity, GearSlot, GearStatRoll, HeroAppearance, OperativeInstance,
    OperativeRole, PlayerAccount, PlayerWallet, PromoRedemption, SquadPreset, SquadSlotAssignment,
    StageDifficulty, StageStarObjectives, StatBlock, StatType,
};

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
        max_hp: 1200,
        attack: 220,
        defense: 110,
        speed: 130,
        crit_rate: 0.2,
        crit_damage: 1.75,
        evasion: 0.12,
        accuracy: 0.95,
        stealth: 45,
        cyber_power: 150,
        max_energy: 100,
    }
}

fn sample_account(user_id: &str, auth_links: Vec<AuthLink>) -> PlayerAccount {
    let now = Utc::now();
    PlayerAccount {
        user_id: user_id.to_string(),
        callsign: format!("Ninja_{user_id}"),
        status: AccountStatus::Active,
        account_level: 1,
        account_xp: 0,
        wallet: PlayerWallet {
            credits: 1000,
            cyber_cores: 50,
            neural_shards: 10,
            stamina: 120,
            stamina_max: 120,
            stamina_updated_at: now,
        },
        auth_links,
        password_hash: None,
        refresh_token_version: 1,
        created_at: now,
        updated_at: now,
        last_login_at: None,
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
            stage_id: "ch1_s01".to_string(),
            preset_id: "preset_1".to_string(),
            status: BattleStatus::Pending,
            input_contract: CombatInputContract {
                contract_version: "1.0.0".to_string(),
                session_id: "sess_dup_1".to_string(),
                user_id: "guest_1".to_string(),
                stage_id: "ch1_s01".to_string(),
                difficulty: StageDifficulty::Story,
                rng_seed: 12345,
                turn_limit: 10,
                map_id: "alley_01".to_string(),
                player_squad: vec![],
                enemy_wave_units: vec![],
                environment_modifiers: vec![],
                issued_at: now,
                expires_at: now,
            },
            output_contract: None,
            rewards_granted: None,
            validation_notes: None,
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
        let hero = CustomHeroProfile {
            user_id: uid.to_string(),
            hero_name: "Zero".to_string(),
            title: "Cyber Ronin".to_string(),
            clan: ClanAffiliation::Kurogane,
            role: OperativeRole::Assassin,
            appearance: HeroAppearance {
                body_preset_id: "body_01".to_string(),
                head_preset_id: "head_01".to_string(),
                hair_style_id: "hair_01".to_string(),
                visor_id: "visor_01".to_string(),
                cloak_id: "cloak_01".to_string(),
                primary_color_hex: "#111111".to_string(),
                accent_emissive_hex: "#00FFAA".to_string(),
                voice_pack_id: "voice_01".to_string(),
            },
            level: 5,
            xp: 1200,
            skill_points_available: 2,
            unlocked_talent_ids: vec!["dash_mastery".to_string()],
            equipped_gear_ids: BTreeMap::from([(GearSlot::PrimaryWeapon, "gear_e2e_1".to_string())]),
            base_stats: sample_stats(),
            created_at: now,
            updated_at: now,
        };
        heroes.insert_one(hero).await.expect("insert hero");
        let fetched_hero = heroes
            .find_one(doc! { "user_id": uid })
            .await
            .expect("find hero")
            .expect("hero exists");
        assert_eq!(fetched_hero.hero_name, "Zero");

        // 3. operative_instances
        let operatives = state.operative_instances();
        let operative = OperativeInstance {
            user_id: uid.to_string(),
            operative_id: "op_e2e_1".to_string(),
            template_id: "tpl_ninja".to_string(),
            codename: "Kitsune".to_string(),
            role: OperativeRole::Saboteur,
            clan: ClanAffiliation::NeonLotus,
            rarity: GearRarity::Military,
            star_rank: 4,
            level: 8,
            xp: 3100,
            ascension_rank: 1,
            affinity_level: 3,
            is_custom_hero: false,
            skill_levels: BTreeMap::from([("smoke_bomb".to_string(), 2)]),
            equipped_gear_ids: BTreeMap::new(),
            base_stats: sample_stats(),
            recruited_at: now,
            updated_at: now,
        };
        operatives
            .insert_one(operative)
            .await
            .expect("insert operative");
        assert!(operatives
            .find_one(doc! { "user_id": uid, "operative_id": "op_e2e_1" })
            .await
            .expect("find operative")
            .is_some());

        // 4. cyber_gear_instances
        let gear_col = state.cyber_gear_instances();
        let gear = CyberGearInstance {
            gear_instance_id: "gear_e2e_1".to_string(),
            user_id: uid.to_string(),
            template_id: "tpl_katana".to_string(),
            display_name: "Neon Edge".to_string(),
            slot: GearSlot::PrimaryWeapon,
            rarity: GearRarity::Prototype,
            level: 3,
            max_level: 15,
            enhancement_xp: 250,
            primary_stat: GearStatRoll {
                stat: StatType::Attack,
                flat_value: 75.0,
                percent_bonus: 0.05,
            },
            sub_stats: vec![],
            set_bonus_id: None,
            owner_operative_id: Some("op_e2e_1".to_string()),
            locked: false,
            acquired_at: now,
            updated_at: now,
        };
        gear_col.insert_one(gear).await.expect("insert gear");
        assert!(gear_col
            .find_one(doc! { "user_id": uid, "owner_operative_id": "op_e2e_1" })
            .await
            .expect("find gear")
            .is_some());

        // 5. squad_presets
        let squads = state.squad_presets();
        let squad = SquadPreset {
            user_id: uid.to_string(),
            preset_id: "preset_e2e_1".to_string(),
            name: "Main Squad".to_string(),
            is_active: true,
            members: vec![SquadSlotAssignment {
                slot_index: 0,
                operative_id: "op_e2e_1".to_string(),
                is_leader: true,
                position: FormationPosition { row: 0, col: 0 },
            }],
            tactical_protocol_id: None,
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
            stage_id: "ch1_s01".to_string(),
            chapter_id: "ch1".to_string(),
            difficulty: StageDifficulty::Tactical,
            unlocked: true,
            cleared: true,
            stars_earned: 3,
            objectives: StageStarObjectives {
                cleared: true,
                no_operative_downed: true,
                within_turn_limit: true,
            },
            best_turn_count: Some(4),
            clear_count: 1,
            first_cleared_at: Some(now),
            last_attempted_at: Some(now),
            updated_at: now,
        };
        campaign.insert_one(progress).await.expect("insert campaign");
        assert!(campaign
            .find_one(doc! { "user_id": uid, "stage_id": "ch1_s01" })
            .await
            .expect("find campaign")
            .is_some());

        // 7. battle_sessions
        let battles = state.battle_sessions();
        let battle = BattleSession {
            session_id: "sess_e2e_rt".to_string(),
            user_id: uid.to_string(),
            stage_id: "ch1_s01".to_string(),
            preset_id: "preset_e2e_1".to_string(),
            status: BattleStatus::InProgress,
            input_contract: CombatInputContract {
                contract_version: "1.0.0".to_string(),
                session_id: "sess_e2e_rt".to_string(),
                user_id: uid.to_string(),
                stage_id: "ch1_s01".to_string(),
                difficulty: StageDifficulty::Tactical,
                rng_seed: 98765,
                turn_limit: 12,
                map_id: "shinjuku_sector_7".to_string(),
                player_squad: vec![],
                enemy_wave_units: vec![],
                environment_modifiers: vec![],
                issued_at: now,
                expires_at: now,
            },
            output_contract: None,
            rewards_granted: None,
            validation_notes: None,
            created_at: now,
            updated_at: now,
            completed_at: None,
        };
        battles.insert_one(battle).await.expect("insert battle");
        let fetched_battle = battles
            .find_one(doc! { "session_id": "sess_e2e_rt" })
            .await
            .expect("find battle")
            .expect("battle exists");
        assert_eq!(fetched_battle.input_contract.rng_seed, 98765);
        assert!(CombatVerb::Strike != CombatVerb::Hack);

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
