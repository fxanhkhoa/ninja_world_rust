use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use mongodb::bson::{doc, Document};
use mongodb::options::{ClientOptions, IndexOptions};
use mongodb::{Client, Collection, Database, IndexModel};

use crate::config::AppConfig;
use crate::models::{
    BattleSession, CampaignProgress, CustomHeroProfile, CyberGearInstance, OperativeInstance,
    PlayerAccount, PromoRedemption, SquadPreset,
};

const DEFAULT_MAX_POOL_SIZE: u32 = 50;
const DEFAULT_MIN_POOL_SIZE: u32 = 5;
const DEFAULT_MAX_IDLE_TIME_SECS: u64 = 300;
const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 10;
const DEFAULT_SERVER_SELECTION_TIMEOUT_SECS: u64 = 10;

/// Canonical MongoDB collection names for Ninja World.
pub mod collections {
    pub const PLAYER_ACCOUNTS: &str = "player_accounts";
    pub const CUSTOM_HERO_PROFILES: &str = "custom_hero_profiles";
    pub const OPERATIVE_INSTANCES: &str = "operative_instances";
    pub const CYBER_GEAR_INSTANCES: &str = "cyber_gear_instances";
    pub const SQUAD_PRESETS: &str = "squad_presets";
    pub const CAMPAIGN_PROGRESS: &str = "campaign_progress";
    pub const BATTLE_SESSIONS: &str = "battle_sessions";
    pub const PROMO_REDEMPTIONS: &str = "promo_redemptions";
}

/// Formats a UTC timestamp as an RFC3339 string matching `chrono::DateTime<Utc>` serde encoding.
pub fn rfc3339_timestamp(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

/// Shared application state injected into Axum route handlers.
#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    pub config: Arc<AppConfig>,
}

impl AppState {
    /// Verifies that the backing MongoDB deployment is reachable.
    pub async fn ping(&self) -> Result<(), mongodb::error::Error> {
        self.db.run_command(doc! { "ping": 1 }).await?;
        Ok(())
    }

    /// Returns a typed handle to a named collection in the configured database.
    pub fn collection<T: Send + Sync>(&self, name: &str) -> Collection<T> {
        self.db.collection::<T>(name)
    }

    pub fn player_accounts(&self) -> Collection<PlayerAccount> {
        self.collection(collections::PLAYER_ACCOUNTS)
    }

    pub fn custom_hero_profiles(&self) -> Collection<CustomHeroProfile> {
        self.collection(collections::CUSTOM_HERO_PROFILES)
    }

    pub fn operative_instances(&self) -> Collection<OperativeInstance> {
        self.collection(collections::OPERATIVE_INSTANCES)
    }

    pub fn cyber_gear_instances(&self) -> Collection<CyberGearInstance> {
        self.collection(collections::CYBER_GEAR_INSTANCES)
    }

    pub fn squad_presets(&self) -> Collection<SquadPreset> {
        self.collection(collections::SQUAD_PRESETS)
    }

    pub fn campaign_progress(&self) -> Collection<CampaignProgress> {
        self.collection(collections::CAMPAIGN_PROGRESS)
    }

    pub fn battle_sessions(&self) -> Collection<BattleSession> {
        self.collection(collections::BATTLE_SESSIONS)
    }

    pub fn promo_redemptions(&self) -> Collection<PromoRedemption> {
        self.collection(collections::PROMO_REDEMPTIONS)
    }
}

/// Parses MongoDB URI and applies production connection pool and timeout defaults when unset.
pub async fn build_client_options(
    config: &AppConfig,
) -> Result<ClientOptions, mongodb::error::Error> {
    let mut client_options = ClientOptions::parse(&config.mongo_uri).await?;
    if client_options.app_name.is_none() {
        client_options.app_name = Some("ninja-world-api".to_string());
    }
    client_options
        .max_pool_size
        .get_or_insert(DEFAULT_MAX_POOL_SIZE);
    client_options
        .min_pool_size
        .get_or_insert(DEFAULT_MIN_POOL_SIZE);
    client_options
        .max_idle_time
        .get_or_insert(Duration::from_secs(DEFAULT_MAX_IDLE_TIME_SECS));
    client_options
        .connect_timeout
        .get_or_insert(Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS));
    client_options
        .server_selection_timeout
        .get_or_insert(Duration::from_secs(DEFAULT_SERVER_SELECTION_TIMEOUT_SECS));

    Ok(client_options)
}

/// Connects to MongoDB, verifies connectivity with a ping, and returns the target database handle.
pub async fn connect_mongo(config: &AppConfig) -> Result<Database, mongodb::error::Error> {
    let client_options = build_client_options(config).await?;
    let max_pool_size = client_options.max_pool_size;
    let min_pool_size = client_options.min_pool_size;

    let client = Client::with_options(client_options)?;
    let db = client.database(&config.mongo_db_name);

    db.run_command(doc! { "ping": 1 }).await?;
    tracing::info!(
        db = %config.mongo_db_name,
        ?max_pool_size,
        ?min_pool_size,
        "Connected to MongoDB"
    );

    Ok(db)
}

/// Declarative index specification for all 8 authoritative Ninja World collections.
pub fn index_definitions() -> Vec<(&'static str, Vec<IndexModel>)> {
    vec![
        (
            collections::PLAYER_ACCOUNTS,
            vec![
                IndexModel::builder()
                    .keys(doc! { "user_id": 1 })
                    .options(
                        IndexOptions::builder()
                            .name("uniq_player_accounts_user_id".to_string())
                            .unique(true)
                            .build(),
                    )
                    .build(),
                IndexModel::builder()
                    .keys(doc! { "auth_links.provider_key": 1 })
                    .options(
                        IndexOptions::builder()
                            .name("uniq_sparse_player_accounts_provider_key".to_string())
                            .unique(true)
                            .sparse(true)
                            .build(),
                    )
                    .build(),
            ],
        ),
        (
            collections::CUSTOM_HERO_PROFILES,
            vec![IndexModel::builder()
                .keys(doc! { "user_id": 1 })
                .options(
                    IndexOptions::builder()
                        .name("uniq_custom_hero_profiles_user_id".to_string())
                        .unique(true)
                        .build(),
                )
                .build()],
        ),
        (
            collections::OPERATIVE_INSTANCES,
            vec![IndexModel::builder()
                .keys(doc! { "user_id": 1, "operative_id": 1 })
                .options(
                    IndexOptions::builder()
                        .name("uniq_operative_instances_user_operative".to_string())
                        .unique(true)
                        .build(),
                )
                .build()],
        ),
        (
            collections::CYBER_GEAR_INSTANCES,
            vec![
                IndexModel::builder()
                    .keys(doc! { "user_id": 1, "slot": 1 })
                    .options(
                        IndexOptions::builder()
                            .name("idx_cyber_gear_user_slot".to_string())
                            .build(),
                    )
                    .build(),
                IndexModel::builder()
                    .keys(doc! { "user_id": 1, "owner_operative_id": 1 })
                    .options(
                        IndexOptions::builder()
                            .name("idx_cyber_gear_user_owner".to_string())
                            .build(),
                    )
                    .build(),
            ],
        ),
        (
            collections::SQUAD_PRESETS,
            vec![IndexModel::builder()
                .keys(doc! { "user_id": 1, "preset_id": 1 })
                .options(
                    IndexOptions::builder()
                        .name("uniq_squad_presets_user_preset".to_string())
                        .unique(true)
                        .build(),
                )
                .build()],
        ),
        (
            collections::CAMPAIGN_PROGRESS,
            vec![IndexModel::builder()
                .keys(doc! { "user_id": 1, "stage_id": 1 })
                .options(
                    IndexOptions::builder()
                        .name("uniq_campaign_progress_user_stage".to_string())
                        .unique(true)
                        .build(),
                )
                .build()],
        ),
        (
            collections::BATTLE_SESSIONS,
            vec![
                IndexModel::builder()
                    .keys(doc! { "session_id": 1 })
                    .options(
                        IndexOptions::builder()
                            .name("uniq_battle_sessions_session_id".to_string())
                            .unique(true)
                            .build(),
                    )
                    .build(),
                IndexModel::builder()
                    .keys(doc! { "user_id": 1, "status": 1 })
                    .options(
                        IndexOptions::builder()
                            .name("idx_battle_sessions_user_status".to_string())
                            .build(),
                    )
                    .build(),
            ],
        ),
        (
            collections::PROMO_REDEMPTIONS,
            vec![IndexModel::builder()
                .keys(doc! { "user_id": 1, "code": 1 })
                .options(
                    IndexOptions::builder()
                        .name("uniq_promo_redemptions_user_code".to_string())
                        .unique(true)
                        .build(),
                )
                .build()],
        ),
    ]
}

/// Ensures all required indexes exist across all 8 authoritative collections.
pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    for (collection_name, models) in index_definitions() {
        ensure_collection_indexes(db, collection_name, models).await?;
    }

    tracing::info!("Verified MongoDB indexes across all 8 collections");
    Ok(())
}

async fn ensure_collection_indexes(
    db: &Database,
    collection_name: &str,
    models: Vec<IndexModel>,
) -> Result<(), mongodb::error::Error> {
    let collection = db.collection::<Document>(collection_name);
    let created = collection.create_indexes(models).await?;
    tracing::debug!(
        collection = collection_name,
        indexes = ?created.index_names,
        "Ensured collection indexes"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn test_config(uri: &str) -> AppConfig {
        AppConfig {
            mongo_uri: uri.to_string(),
            mongo_db_name: "ninja_world_test".to_string(),
            jwt_secret: "unit-test-jwt-secret-minimum-16-chars".to_string(),
            jwt_access_ttl_secs: 900,
            jwt_refresh_ttl_secs: 2_592_000,
            bind_addr: "127.0.0.1:8081".to_string(),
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

    #[tokio::test]
    async fn client_options_applies_default_pool_settings() {
        let cfg = test_config("mongodb://127.0.0.1:27017");
        let opts = build_client_options(&cfg).await.expect("valid options");

        assert_eq!(opts.app_name.as_deref(), Some("ninja-world-api"));
        assert_eq!(opts.max_pool_size, Some(DEFAULT_MAX_POOL_SIZE));
        assert_eq!(opts.min_pool_size, Some(DEFAULT_MIN_POOL_SIZE));
        assert_eq!(
            opts.max_idle_time,
            Some(Duration::from_secs(DEFAULT_MAX_IDLE_TIME_SECS))
        );
        assert_eq!(
            opts.connect_timeout,
            Some(Duration::from_secs(DEFAULT_CONNECT_TIMEOUT_SECS))
        );
        assert_eq!(
            opts.server_selection_timeout,
            Some(Duration::from_secs(DEFAULT_SERVER_SELECTION_TIMEOUT_SECS))
        );
    }

    #[tokio::test]
    async fn client_options_preserves_uri_pool_overrides() {
        let cfg = test_config(
            "mongodb://127.0.0.1:27017/?appName=custom-api&maxPoolSize=25&minPoolSize=2&connectTimeoutMS=3000",
        );
        let opts = build_client_options(&cfg).await.expect("valid options");

        assert_eq!(opts.app_name.as_deref(), Some("custom-api"));
        assert_eq!(opts.max_pool_size, Some(25));
        assert_eq!(opts.min_pool_size, Some(2));
        assert_eq!(opts.connect_timeout, Some(Duration::from_millis(3000)));
        assert_eq!(
            opts.server_selection_timeout,
            Some(Duration::from_secs(DEFAULT_SERVER_SELECTION_TIMEOUT_SECS))
        );
    }

    #[test]
    fn index_definitions_cover_all_8_collections_with_exact_keys_and_options() {
        let defs = index_definitions();
        assert_eq!(defs.len(), 8);

        let by_col: HashMap<&'static str, Vec<IndexModel>> = defs.into_iter().collect();

        let accounts = &by_col[collections::PLAYER_ACCOUNTS];
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].keys, doc! { "user_id": 1 });
        assert_eq!(accounts[0].options.as_ref().unwrap().unique, Some(true));
        assert_eq!(accounts[1].keys, doc! { "auth_links.provider_key": 1 });
        assert_eq!(accounts[1].options.as_ref().unwrap().unique, Some(true));
        assert_eq!(accounts[1].options.as_ref().unwrap().sparse, Some(true));

        let heroes = &by_col[collections::CUSTOM_HERO_PROFILES];
        assert_eq!(heroes.len(), 1);
        assert_eq!(heroes[0].keys, doc! { "user_id": 1 });
        assert_eq!(heroes[0].options.as_ref().unwrap().unique, Some(true));

        let operatives = &by_col[collections::OPERATIVE_INSTANCES];
        assert_eq!(operatives.len(), 1);
        assert_eq!(operatives[0].keys, doc! { "user_id": 1, "operative_id": 1 });
        assert_eq!(operatives[0].options.as_ref().unwrap().unique, Some(true));

        let gear = &by_col[collections::CYBER_GEAR_INSTANCES];
        assert_eq!(gear.len(), 2);
        assert_eq!(gear[0].keys, doc! { "user_id": 1, "slot": 1 });
        assert_eq!(gear[0].options.as_ref().unwrap().unique, None);
        assert_eq!(
            gear[1].keys,
            doc! { "user_id": 1, "owner_operative_id": 1 }
        );
        assert_eq!(gear[1].options.as_ref().unwrap().unique, None);

        let squads = &by_col[collections::SQUAD_PRESETS];
        assert_eq!(squads.len(), 1);
        assert_eq!(squads[0].keys, doc! { "user_id": 1, "preset_id": 1 });
        assert_eq!(squads[0].options.as_ref().unwrap().unique, Some(true));

        let campaign = &by_col[collections::CAMPAIGN_PROGRESS];
        assert_eq!(campaign.len(), 1);
        assert_eq!(campaign[0].keys, doc! { "user_id": 1, "stage_id": 1 });
        assert_eq!(campaign[0].options.as_ref().unwrap().unique, Some(true));

        let battles = &by_col[collections::BATTLE_SESSIONS];
        assert_eq!(battles.len(), 2);
        assert_eq!(battles[0].keys, doc! { "session_id": 1 });
        assert_eq!(battles[0].options.as_ref().unwrap().unique, Some(true));
        assert_eq!(battles[1].keys, doc! { "user_id": 1, "status": 1 });
        assert_eq!(battles[1].options.as_ref().unwrap().unique, None);

        let promos = &by_col[collections::PROMO_REDEMPTIONS];
        assert_eq!(promos.len(), 1);
        assert_eq!(promos[0].keys, doc! { "user_id": 1, "code": 1 });
        assert_eq!(promos[0].options.as_ref().unwrap().unique, Some(true));
    }

    #[tokio::test]
    async fn app_state_typed_collection_accessors_match_canonical_names() {
        let cfg = test_config("mongodb://127.0.0.1:27017");
        let opts = build_client_options(&cfg).await.expect("valid options");
        let client = Client::with_options(opts).expect("lazy client");
        let state = AppState {
            db: client.database(&cfg.mongo_db_name),
            config: Arc::new(cfg),
        };

        assert_eq!(state.player_accounts().name(), collections::PLAYER_ACCOUNTS);
        assert_eq!(
            state.custom_hero_profiles().name(),
            collections::CUSTOM_HERO_PROFILES
        );
        assert_eq!(
            state.operative_instances().name(),
            collections::OPERATIVE_INSTANCES
        );
        assert_eq!(
            state.cyber_gear_instances().name(),
            collections::CYBER_GEAR_INSTANCES
        );
        assert_eq!(state.squad_presets().name(), collections::SQUAD_PRESETS);
        assert_eq!(
            state.campaign_progress().name(),
            collections::CAMPAIGN_PROGRESS
        );
        assert_eq!(state.battle_sessions().name(), collections::BATTLE_SESSIONS);
        assert_eq!(
            state.promo_redemptions().name(),
            collections::PROMO_REDEMPTIONS
        );
    }
}
