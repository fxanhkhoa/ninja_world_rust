use axum::extract::State;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use mongodb::bson::doc;
use mongodb::options::ReturnDocument;
use mongodb::Collection;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::db::{rfc3339_timestamp, AppState};
use crate::error::{AppError, AppJson, AppResult, ErrorEnvelope};
use crate::middleware::AuthUser;
use crate::models::{
    AccountStatus, CampaignProgress, CustomHeroProfile, CyberGearInstance, OperativeInstance,
    PlayerAccount, PlayerSettings, PromoRedemption, SquadPreset,
};
use crate::services::stamina::{recalculate_stamina, seconds_until_next_stamina};

/// Full hydrated player snapshot returned by `GET /v1/profile`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ProfileResponse {
    pub account: PlayerAccount,
    pub seconds_until_next_stamina: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raiden_profile: Option<CustomHeroProfile>,
    pub operatives: Vec<OperativeInstance>,
    pub gear: Vec<CyberGearInstance>,
    pub presets: Vec<SquadPreset>,
    pub campaign_progress: Vec<CampaignProgress>,
}

/// Request payload for `PUT /v1/settings`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateSettingsRequest {
    pub settings: PlayerSettings,
}

/// Response returned by `PUT /v1/settings`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdateSettingsResponse {
    pub settings_json: PlayerSettings,
    pub updated_at: String,
}

/// Request payload for `POST /v1/promo/redeem`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RedeemPromoRequest {
    pub code: String,
}

/// Response returned by `POST /v1/promo/redeem`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RedeemPromoResponse {
    pub redemption: PromoRedemption,
    pub updated_credits: i64,
    pub updated_cyber_cores: i64,
}

/// Response returned by `DELETE /v1/account`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeleteAccountResponse {
    pub status: String,
    pub user_id: String,
}

#[derive(Debug, Clone, Copy)]
struct PromoRewardDefinition {
    code: &'static str,
    reward_bundle_id: &'static str,
    credits: i64,
    cyber_cores: i64,
}

const PROMO_CATALOG: &[PromoRewardDefinition] = &[
    PromoRewardDefinition {
        code: "NEOEDO2099",
        reward_bundle_id: "launch_bundle_alpha",
        credits: 15_000,
        cyber_cores: 20,
    },
    PromoRewardDefinition {
        code: "KAGE01",
        reward_bundle_id: "kage_starter_boost",
        credits: 5_000,
        cyber_cores: 30,
    },
    PromoRewardDefinition {
        code: "SHADOWSYNC",
        reward_bundle_id: "cross_sync_reward",
        credits: 8_000,
        cyber_cores: 50,
    },
];

/// Mounts `/v1/profile`, `/v1/settings`, `/v1/promo/redeem`, and `/v1/account`.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/profile", get(get_profile))
        .route("/settings", put(update_settings))
        .route("/promo/redeem", post(redeem_promo))
        .route("/account", delete(delete_account))
}

/// Recalculates offline stamina regeneration and returns the full hydrated player snapshot.
#[utoipa::path(
    get,
    path = "/v1/profile",
    tag = "Profile",
    summary = "Hydrate full player profile with authoritative offline stamina regen",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Hydrated player profile snapshot", body = ProfileResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn get_profile(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<ProfileResponse>> {
    let mut account = state
        .player_accounts()
        .find_one(doc! { "user_id": &auth.user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&account)?;

    let now = Utc::now();
    if recalculate_stamina(&mut account, now) {
        let last_ts = rfc3339_timestamp(account.last_stamina_timestamp);
        let updated_ts = rfc3339_timestamp(account.updated_at);
        state
            .player_accounts()
            .update_one(
                doc! { "user_id": &auth.user_id },
                doc! {
                    "$set": {
                        "current_stamina": i64::from(account.current_stamina),
                        "last_stamina_timestamp": last_ts,
                        "updated_at": updated_ts,
                    }
                },
            )
            .await?;
    }

    let seconds_until_next = seconds_until_next_stamina(&account, now);

    let heroes_col = state.custom_hero_profiles();
    let ops_col = state.operative_instances();
    let gear_col = state.cyber_gear_instances();
    let presets_col = state.squad_presets();
    let campaign_col = state.campaign_progress();

    let (raiden_profile, operatives, gear, presets, campaign_progress) = tokio::try_join!(
        async {
            heroes_col
                .find_one(doc! { "user_id": &auth.user_id })
                .await
                .map_err(AppError::from)
        },
        find_all_by_user(&ops_col, &auth.user_id),
        find_all_by_user(&gear_col, &auth.user_id),
        find_all_by_user(&presets_col, &auth.user_id),
        find_all_by_user(&campaign_col, &auth.user_id),
    )?;

    Ok(Json(ProfileResponse {
        account,
        seconds_until_next_stamina: seconds_until_next,
        raiden_profile,
        operatives,
        gear,
        presets,
        campaign_progress,
    }))
}

/// Validates and persists cross-platform settings (including `battle_prefs`).
#[utoipa::path(
    put,
    path = "/v1/settings",
    tag = "Profile",
    summary = "Persist audio, graphics, controls, and battle_prefs settings",
    security(("bearer_auth" = [])),
    request_body = UpdateSettingsRequest,
    responses(
        (status = 200, description = "Settings updated", body = UpdateSettingsResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
        (status = 422, description = "Invalid settings value", body = ErrorEnvelope),
    )
)]
pub(crate) async fn update_settings(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(payload): AppJson<UpdateSettingsRequest>,
) -> AppResult<Json<UpdateSettingsResponse>> {
    validate_settings(&payload.settings)?;

    let accounts = state.player_accounts();
    let existing = accounts
        .find_one(doc! { "user_id": &auth.user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&existing)?;

    let settings_doc = mongodb::bson::to_document(&payload.settings)?;
    let now_str = rfc3339_timestamp(Utc::now());

    let updated = accounts
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$set": {
                    "settings_json": settings_doc,
                    "updated_at": &now_str,
                }
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;

    Ok(Json(UpdateSettingsResponse {
        settings_json: updated.settings_json,
        updated_at: now_str,
    }))
}

/// Atomically redeems a promotional code using the unique `(user_id, code)` index.
#[utoipa::path(
    post,
    path = "/v1/promo/redeem",
    tag = "Profile",
    summary = "Redeem a promo code atomically for Credits and Cyber-Cores",
    security(("bearer_auth" = [])),
    request_body = RedeemPromoRequest,
    responses(
        (status = 200, description = "Promo rewards granted", body = RedeemPromoResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 403, description = "Account is suspended or banned", body = ErrorEnvelope),
        (status = 404, description = "Promo code or player account not found", body = ErrorEnvelope),
        (status = 409, description = "Promo code already redeemed by this player", body = ErrorEnvelope),
        (status = 422, description = "Validation error", body = ErrorEnvelope),
    )
)]
pub(crate) async fn redeem_promo(
    State(state): State<AppState>,
    auth: AuthUser,
    AppJson(payload): AppJson<RedeemPromoRequest>,
) -> AppResult<Json<RedeemPromoResponse>> {
    let normalized_code = normalize_promo_code(&payload.code)?;
    let reward = lookup_promo_reward(&normalized_code)
        .ok_or_else(|| AppError::NotFound("Promo code not found".to_string()))?;

    let accounts = state.player_accounts();
    let existing = accounts
        .find_one(doc! { "user_id": &auth.user_id })
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;
    ensure_account_active(&existing)?;

    let now = Utc::now();
    let now_str = rfc3339_timestamp(now);
    let redemption = PromoRedemption {
        user_id: auth.user_id.clone(),
        code: reward.code.to_string(),
        reward_bundle_id: reward.reward_bundle_id.to_string(),
        granted_credits: reward.credits,
        granted_cyber_cores: reward.cyber_cores,
        granted_item_ids: vec![],
        redeemed_at: now,
    };

    // Unique index `(user_id, code)` rejects duplicates atomically with 11000 -> 409 CONFLICT.
    state.promo_redemptions().insert_one(&redemption).await?;

    let updated = accounts
        .find_one_and_update(
            doc! { "user_id": &auth.user_id },
            doc! {
                "$inc": {
                    "credits": reward.credits,
                    "cyber_cores": reward.cyber_cores,
                },
                "$set": { "updated_at": &now_str },
            },
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or_else(|| AppError::NotFound("Player account not found".to_string()))?;

    Ok(Json(RedeemPromoResponse {
        redemption,
        updated_credits: updated.credits,
        updated_cyber_cores: updated.cyber_cores,
    }))
}

/// Permanently deletes all player-owned documents across all 8 MongoDB collections.
#[utoipa::path(
    delete,
    path = "/v1/account",
    tag = "Profile",
    summary = "Delete authenticated player account and all associated progression data",
    security(("bearer_auth" = [])),
    responses(
        (status = 200, description = "Account and all associated documents deleted", body = DeleteAccountResponse),
        (status = 401, description = "Missing or invalid Bearer token", body = ErrorEnvelope),
        (status = 404, description = "Player account not found", body = ErrorEnvelope),
    )
)]
pub(crate) async fn delete_account(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<DeleteAccountResponse>> {
    let delete_result = state
        .player_accounts()
        .delete_one(doc! { "user_id": &auth.user_id })
        .await?;
    if delete_result.deleted_count == 0 {
        return Err(AppError::NotFound("Player account not found".to_string()));
    }

    let filter = doc! { "user_id": &auth.user_id };
    let heroes_col = state.custom_hero_profiles();
    let ops_col = state.operative_instances();
    let gear_col = state.cyber_gear_instances();
    let presets_col = state.squad_presets();
    let campaign_col = state.campaign_progress();
    let battles_col = state.battle_sessions();
    let promos_col = state.promo_redemptions();

    tokio::try_join!(
        async {
            heroes_col
                .delete_many(filter.clone())
                .await
                .map_err(AppError::from)
        },
        async {
            ops_col
                .delete_many(filter.clone())
                .await
                .map_err(AppError::from)
        },
        async {
            gear_col
                .delete_many(filter.clone())
                .await
                .map_err(AppError::from)
        },
        async {
            presets_col
                .delete_many(filter.clone())
                .await
                .map_err(AppError::from)
        },
        async {
            campaign_col
                .delete_many(filter.clone())
                .await
                .map_err(AppError::from)
        },
        async {
            battles_col
                .delete_many(filter.clone())
                .await
                .map_err(AppError::from)
        },
        async {
            promos_col
                .delete_many(filter.clone())
                .await
                .map_err(AppError::from)
        },
    )?;

    Ok(Json(DeleteAccountResponse {
        status: "deleted".to_string(),
        user_id: auth.user_id,
    }))
}

async fn find_all_by_user<T>(collection: &Collection<T>, user_id: &str) -> AppResult<Vec<T>>
where
    T: DeserializeOwned + Unpin + Send + Sync,
{
    let mut cursor = collection.find(doc! { "user_id": user_id }).await?;
    let mut items = Vec::new();
    while cursor.advance().await? {
        items.push(cursor.deserialize_current()?);
    }
    Ok(items)
}

fn ensure_account_active(account: &PlayerAccount) -> AppResult<()> {
    match account.status {
        AccountStatus::Active => Ok(()),
        AccountStatus::Suspended | AccountStatus::Banned | AccountStatus::PendingDeletion => {
            Err(AppError::Forbidden("Account is not active".to_string()))
        }
    }
}

fn validate_settings(settings: &PlayerSettings) -> AppResult<()> {
    for (name, vol) in [
        ("master_volume", settings.master_volume),
        ("bgm_volume", settings.bgm_volume),
        ("sfx_volume", settings.sfx_volume),
        ("va_volume", settings.va_volume),
    ] {
        if !(0.0..=1.0).contains(&vol) || !vol.is_finite() {
            return Err(AppError::Validation(format!(
                "{name} must be between 0.0 and 1.0"
            )));
        }
    }

    if !matches!(settings.target_fps, 30 | 60 | 120) {
        return Err(AppError::Validation(
            "target_fps must be 30, 60, or 120".to_string(),
        ));
    }

    if !(0.5..=2.0).contains(&settings.touch_ui_scale) || !settings.touch_ui_scale.is_finite() {
        return Err(AppError::Validation(
            "touch_ui_scale must be between 0.5 and 2.0".to_string(),
        ));
    }

    if settings.locale.trim().is_empty() {
        return Err(AppError::Validation(
            "locale must not be empty".to_string(),
        ));
    }

    if !(1..=3).contains(&settings.battle_prefs.speed) {
        return Err(AppError::Validation(
            "battle_prefs.speed must be 1, 2, or 3".to_string(),
        ));
    }

    Ok(())
}

fn normalize_promo_code(raw: &str) -> AppResult<String> {
    let normalized = raw.trim().to_ascii_uppercase();
    if normalized.is_empty() {
        return Err(AppError::Validation(
            "Promo code must not be empty".to_string(),
        ));
    }
    Ok(normalized)
}

fn lookup_promo_reward(normalized_code: &str) -> Option<&'static PromoRewardDefinition> {
    PROMO_CATALOG
        .iter()
        .find(|entry| entry.code == normalized_code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_validation_accepts_defaults_and_rejects_invalid_bounds() {
        let defaults = PlayerSettings::default();
        assert!(validate_settings(&defaults).is_ok());

        let mut bad_speed = defaults.clone();
        bad_speed.battle_prefs.speed = 4;
        assert!(matches!(
            validate_settings(&bad_speed),
            Err(AppError::Validation(_))
        ));

        let mut bad_fps = defaults.clone();
        bad_fps.target_fps = 144;
        assert!(matches!(
            validate_settings(&bad_fps),
            Err(AppError::Validation(_))
        ));

        let mut bad_volume = defaults.clone();
        bad_volume.bgm_volume = 1.5;
        assert!(matches!(
            validate_settings(&bad_volume),
            Err(AppError::Validation(_))
        ));

        let mut bad_locale = defaults;
        bad_locale.locale = "   ".to_string();
        assert!(matches!(
            validate_settings(&bad_locale),
            Err(AppError::Validation(_))
        ));
    }

    #[test]
    fn promo_catalog_normalizes_case_and_rejects_blank_or_unknown() {
        let code = normalize_promo_code("  kage01 ").expect("valid code");
        let reward = lookup_promo_reward(&code).expect("known promo");
        assert_eq!(reward.code, "KAGE01");
        assert_eq!(reward.credits, 5_000);
        assert_eq!(reward.cyber_cores, 30);

        assert!(lookup_promo_reward("UNKNOWN_CODE").is_none());
        assert!(matches!(
            normalize_promo_code("   "),
            Err(AppError::Validation(_))
        ));
    }
}
