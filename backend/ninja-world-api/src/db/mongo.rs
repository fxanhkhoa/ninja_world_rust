use std::sync::Arc;

use mongodb::bson::{doc, Document};
use mongodb::options::{ClientOptions, IndexOptions};
use mongodb::{Client, Database, IndexModel};

use crate::config::AppConfig;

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
}

/// Connects to MongoDB, verifies connectivity with a ping, and returns the target database handle.
pub async fn connect_mongo(config: &AppConfig) -> Result<Database, mongodb::error::Error> {
    let mut client_options = ClientOptions::parse(&config.mongo_uri).await?;
    client_options.app_name = Some("ninja-world-api".to_string());

    let client = Client::with_options(client_options)?;
    let db = client.database(&config.mongo_db_name);

    db.run_command(doc! { "ping": 1 }).await?;
    tracing::info!(db = %config.mongo_db_name, "Connected to MongoDB");

    Ok(db)
}

/// Ensures all required indexes exist across all 8 authoritative collections.
pub async fn ensure_indexes(db: &Database) -> Result<(), mongodb::error::Error> {
    ensure_collection_indexes(
        db,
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
    )
    .await?;

    ensure_collection_indexes(
        db,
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
    )
    .await?;

    ensure_collection_indexes(
        db,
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
    )
    .await?;

    ensure_collection_indexes(
        db,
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
    )
    .await?;

    ensure_collection_indexes(
        db,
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
    )
    .await?;

    ensure_collection_indexes(
        db,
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
    )
    .await?;

    ensure_collection_indexes(
        db,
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
    )
    .await?;

    ensure_collection_indexes(
        db,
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
    )
    .await?;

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
