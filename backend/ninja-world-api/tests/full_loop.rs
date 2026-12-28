use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use mongodb::bson::doc;
use mongodb::options::ClientOptions;
use mongodb::{Client, Database};
use tokio::net::TcpListener;
use uuid::Uuid;

use ninja_world_api::app::build_router;
use ninja_world_api::config::AppConfig;
use ninja_world_api::db::{ensure_indexes, AppState};
use ninja_world_api::error::AppError;
use ninja_world_api::models::{
    BattlePrefs, BattleSession, BattleStatus, CombatOutputContract, CombatVerb, GearSlot,
    OperativeCombatAnalytics, OutcomeEvaluation, OutcomeStatus, PerformanceTelemetry,
};
use ninja_world_api::routes::auth::{build_starter_seed, AuthResponse};
use ninja_world_api::routes::campaign::{find_stage_spec, CampaignSweepResponse};
use ninja_world_api::routes::combat::{CompleteCombatResponse, StartCombatResponse};
use ninja_world_api::routes::gear::EnhanceGearResponse;
use ninja_world_api::routes::profile::ProfileResponse;
use ninja_world_api::routes::squad::UpsertSquadPresetResponse;
use ninja_world_api::services::{
    build_combat_input_contract, compile_squad, compute_combat_rewards, generate_seed_salt,
    generate_session_id, validate_combat_output, COMBAT_CONTRACT_VERSION,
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
        jwt_secret: "full-loop-test-jwt-secret-16-chars-min".to_string(),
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

async fn with_isolated_db<F, Fut>(f: F)
where
    F: FnOnce(AppConfig, Database) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let db_name = format!("ninja_world_full_loop_{}", Uuid::new_v4().simple());
    let config = test_config(e2e_mongo_uri(), db_name.clone());
    let mut options = ClientOptions::parse(&config.mongo_uri)
        .await
        .expect("valid test MONGO_URI");
    options.server_selection_timeout = Some(Duration::from_secs(5));
    let client = Client::with_options(options).expect("build Mongo client");
    let db = client.database(&db_name);

    let handle = tokio::spawn(f(config, db.clone()));
    let res = handle.await;
    let _ = db.drop().await;
    res.expect("full_loop test panicked");
}

async fn spawn_test_server(state: AppState) -> (String, tokio::task::JoinHandle<()>) {
    let router = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve router");
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn full_loop_contract_and_anti_cheat_pipeline_offline() {
    let now = Utc::now();
    let seed = build_starter_seed(
        "usr_full_loop_offline".to_string(),
        "SHADOW_LEAD".to_string(),
        vec![],
        now,
    );
    let compiled = compile_squad(
        &seed.squad_preset,
        &seed.custom_hero,
        &seed.operatives,
        &seed.gear,
    );
    assert_eq!(compiled.team_abcd.len(), 4);
    assert_eq!(compiled.synergy.status_label, "4/4 ACTIVE");

    let stage = find_stage_spec("sector_01_stage_1.1").expect("stage 1.1");
    let session_id = generate_session_id();
    let salt = generate_seed_salt();
    let input = build_combat_input_contract(
        &stage,
        &compiled,
        BattlePrefs {
            speed: 2,
            auto_chain: true,
            ult_cam_anim: false,
        },
        salt.clone(),
        now,
    );
    assert_eq!(input.contract_version, COMBAT_CONTRACT_VERSION);
    assert_eq!(input.team_abcd.len(), 4);
    assert_eq!(input.enemy_efgh.len(), 3);

    let session = BattleSession {
        session_id: session_id.clone(),
        user_id: seed.account.user_id,
        stage_id: stage.definition.stage_id.clone(),
        preset_id: seed.squad_preset.preset_id,
        status: BattleStatus::Active,
        expected_seed_salt: salt.clone(),
        input_contract: input,
        output_contract: None,
        rewards_granted: None,
        created_at: now,
        updated_at: now,
        completed_at: None,
    };

    let valid_output = CombatOutputContract {
        contract_version: COMBAT_CONTRACT_VERSION.to_string(),
        outcome_evaluation: OutcomeEvaluation {
            status: OutcomeStatus::Victory,
            stars_earned: 3,
        },
        performance_telemetry: PerformanceTelemetry {
            max_combo_chain: 10,
            turns_taken: 4,
            unbroken_rhythm_bonus: true,
            surviving_operatives: 4,
        },
        combat_analytics: vec![OperativeCombatAnalytics {
            operative_id: "raiden".to_string(),
            display_name: "KAGE-01 // RAIDEN".to_string(),
            damage_dealt: 2_200,
            triggers_ignited: 3,
            synergy_chains: 3,
            ultimates_cast: 1,
            verbs_used: BTreeMap::from([(CombatVerb::Strike, 3), (CombatVerb::Displace, 2)]),
        }],
        replay_seed: format!("{salt}_offline_run"),
    };
    validate_combat_output(&session, &valid_output).expect("valid output passes anti-cheat");

    let mut tampered_seed = valid_output.clone();
    tampered_seed.replay_seed = "0xbadseed".to_string();
    assert!(matches!(
        validate_combat_output(&session, &tampered_seed),
        Err(AppError::BadRequest(_))
    ));

    let mut tampered_stars = valid_output.clone();
    tampered_stars.outcome_evaluation.stars_earned = 5;
    assert!(matches!(
        validate_combat_output(&session, &tampered_stars),
        Err(AppError::BadRequest(_))
    ));

    let rewards = compute_combat_rewards(&stage, &valid_output, &session_id);
    assert!(rewards.credits > stage.reward_table.base_credits);
    assert_eq!(rewards.hero_xp, stage.reward_table.base_hero_xp);
    assert!(!rewards.rewards.is_empty());
}

#[tokio::test]
#[ignore = "requires running MongoDB instance (MONGO_URI / E2E_MONGO_URI)"]
async fn full_loop_guest_to_combat_and_auto_sweep_e2e() {
    with_isolated_db(|config, db| async move {
        ensure_indexes(&db).await.expect("ensure_indexes");
        let state = AppState {
            db,
            config: Arc::new(config),
        };
        let (base_url, server_handle) = spawn_test_server(state.clone()).await;
        let http = reqwest::Client::new();

        // 1. Guest Auth
        let auth: AuthResponse = http
            .post(format!("{base_url}/v1/auth/guest"))
            .send()
            .await
            .expect("POST /v1/auth/guest")
            .json()
            .await
            .unwrap();
        assert!(!auth.player_account.b_completed_ftue);
        let token = auth.access_token.clone();
        let uid = auth.player_account.user_id.clone();

        // 2. Profile Hydration
        let profile: ProfileResponse = http
            .get(format!("{base_url}/v1/profile"))
            .bearer_auth(&token)
            .send()
            .await
            .expect("GET /v1/profile")
            .json()
            .await
            .unwrap();
        assert_eq!(profile.account.current_stamina, 120);
        assert_eq!(profile.operatives.len(), 3);
        let blade_id = profile
            .gear
            .iter()
            .find(|g| g.slot == GearSlot::PlasmaBlade)
            .expect("starter blade")
            .gear_id
            .clone();

        // 3. Squad Preset Save (verify compiled power & 4/4 chain)
        let squad_res = http
            .put(format!("{base_url}/v1/squad/presets/preset_01"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "preset_name": "Campaign Alpha",
                "is_active": true,
                "slot_a_raiden_id": "raiden",
                "slots_bcd": ["reiko", "jinx", "xenon"],
                "formation_positions": [
                    { "x": 1, "y": 1, "turn_priority": 1 },
                    { "x": 2, "y": 1, "turn_priority": 2 },
                    { "x": 0, "y": 2, "turn_priority": 3 },
                    { "x": 2, "y": 2, "turn_priority": 4 }
                ]
            }))
            .send()
            .await
            .expect("PUT /v1/squad/presets/preset_01");
        assert_eq!(squad_res.status(), reqwest::StatusCode::OK);
        let squad_body: UpsertSquadPresetResponse = squad_res.json().await.unwrap();
        assert_eq!(squad_body.synergy.status_label, "4/4 ACTIVE");
        let base_power = squad_body.squad_power;

        // 4. Gear Enhance (+1 -> +2)
        let enh_res = http
            .post(format!("{base_url}/v1/gear/{blade_id}/enhance"))
            .bearer_auth(&token)
            .send()
            .await
            .expect("POST /v1/gear/{id}/enhance");
        assert_eq!(enh_res.status(), reqwest::StatusCode::OK);
        let enh_body: EnhanceGearResponse = enh_res.json().await.unwrap();
        assert_eq!(enh_body.gear.enhance_level, 2);
        let credits_before_combat = enh_body.remaining_credits;

        // Locked stage 1.2 must be rejected with 403 FORBIDDEN
        let locked_start = http
            .post(format!("{base_url}/v1/combat/start"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "stage_id": "sector_01_stage_1.2",
                "preset_id": "preset_01"
            }))
            .send()
            .await
            .expect("locked combat start");
        assert_eq!(locked_start.status(), reqwest::StatusCode::FORBIDDEN);

        // 5. Combat Start (INPUT_CONTRACT.JSON) on stage 1.1
        let start_res = http
            .post(format!("{base_url}/v1/combat/start"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "stage_id": "sector_01_stage_1.1",
                "preset_id": "preset_01"
            }))
            .send()
            .await
            .expect("POST /v1/combat/start");
        assert_eq!(start_res.status(), reqwest::StatusCode::OK);
        let started: StartCombatResponse = start_res.json().await.unwrap();
        assert_eq!(started.stamina_spent, 6);
        assert_eq!(started.remaining_stamina, 114);
        assert!(started.squad_power > base_power);
        assert_eq!(started.input_contract.team_abcd.len(), 4);
        assert_eq!(started.input_contract.enemy_efgh.len(), 3);

        // 6. Combat Complete (OUTPUT_CONTRACT.JSON — 3-star Victory)
        let output_contract = serde_json::json!({
            "contract_version": "1.0.0",
            "outcome_evaluation": {
                "status": "victory",
                "stars_earned": 3
            },
            "performance_telemetry": {
                "max_combo_chain": 12,
                "turns_taken": 4,
                "unbroken_rhythm_bonus": true,
                "surviving_operatives": 4
            },
            "combat_analytics": [
                {
                    "operative_id": "raiden",
                    "display_name": "KAGE-01 // RAIDEN",
                    "damage_dealt": 2400,
                    "triggers_ignited": 4,
                    "synergy_chains": 3,
                    "ultimates_cast": 1,
                    "verbs_used": { "strike": 3, "displace": 2 }
                }
            ],
            "replay_seed": format!("{}_full_loop_run", started.input_contract.expected_seed_salt)
        });

        let complete_res = http
            .post(format!("{base_url}/v1/combat/complete"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "session_id": &started.session_id,
                "output_contract": &output_contract
            }))
            .send()
            .await
            .expect("POST /v1/combat/complete");
        assert_eq!(complete_res.status(), reqwest::StatusCode::OK);
        let completed: CompleteCombatResponse = complete_res.json().await.unwrap();
        assert!(completed.ftue_completed);
        assert!(completed.updated_account.b_completed_ftue);
        assert_eq!(
            completed.unlocked_next_stage_id.as_deref(),
            Some("sector_01_stage_1.2")
        );
        assert!(completed.updated_account.credits > credits_before_combat);
        let credits_after_complete = completed.updated_account.credits;

        // Replay of COMPLETED session_id MUST return 409 CONFLICT without double-crediting
        let replay_res = http
            .post(format!("{base_url}/v1/combat/complete"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "session_id": &started.session_id,
                "output_contract": &output_contract
            }))
            .send()
            .await
            .expect("replay combat complete");
        assert_eq!(replay_res.status(), reqwest::StatusCode::CONFLICT);
        let acc_after_replay = state
            .player_accounts()
            .find_one(doc! { "user_id": &uid })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(acc_after_replay.credits, credits_after_complete);

        // 7. Auto-Sweep on newly 3-star cleared stage 1.1 succeeds (200 OK)
        let sweep_res = http
            .post(format!("{base_url}/v1/campaign/sweep"))
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "stage_id": "sector_01_stage_1.1",
                "count": 2
            }))
            .send()
            .await
            .expect("POST /v1/campaign/sweep");
        assert_eq!(sweep_res.status(), reqwest::StatusCode::OK);
        let swept: CampaignSweepResponse = sweep_res.json().await.unwrap();
        assert_eq!(swept.stamina_spent, 12);
        assert_eq!(swept.remaining_stamina, 102);
        assert!(swept.updated_credits > credits_after_complete);

        server_handle.abort();
    })
    .await;
}
