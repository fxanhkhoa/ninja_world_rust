use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Supported identity providers for guest play and social/platform OAuth linking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AuthProvider {
    Guest,
    GooglePlay,
    Apple,
    Steam,
    Epic,
}

/// Authorization role assigned to a player account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    #[default]
    Player,
    Admin,
}

/// Moderation and lifecycle status of a player account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Active,
    Suspended,
    Banned,
    PendingDeletion,
}

/// External social/platform identity linked to a [`PlayerAccount`].
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AuthLink {
    pub provider: AuthProvider,
    /// Composite unique key in the form `<provider>:<subject>` (e.g. `steam:7656119...`).
    pub provider_key: String,
    pub provider_subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub linked_at: DateTime<Utc>,
}

/// Battle automation preferences persisted in `settings_json` and forwarded into `INPUT_CONTRACT.JSON`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct BattlePrefs {
    pub speed: u8,
    pub auto_chain: bool,
    pub ult_cam_anim: bool,
}

impl Default for BattlePrefs {
    fn default() -> Self {
        Self {
            speed: 1,
            auto_chain: false,
            ult_cam_anim: true,
        }
    }
}

/// Cross-platform settings synced from UE 5.8 Screen 7 (`SNWSettingsScreen`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct PlayerSettings {
    pub master_volume: f32,
    pub bgm_volume: f32,
    pub sfx_volume: f32,
    pub va_volume: f32,
    pub adaptive_synthwave_bgm: bool,
    pub spatial_audio_3d: bool,
    pub target_fps: u32,
    pub graphics_quality: String,
    pub neon_bloom: bool,
    pub post_processing: bool,
    pub shadow_quality: String,
    pub battery_saver: bool,
    pub touch_ui_scale: f32,
    pub locale: String,
    pub battle_prefs: BattlePrefs,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            master_volume: 1.0,
            bgm_volume: 0.85,
            sfx_volume: 0.9,
            va_volume: 1.0,
            adaptive_synthwave_bgm: true,
            spatial_audio_3d: true,
            target_fps: 60,
            graphics_quality: "high".to_string(),
            neon_bloom: true,
            post_processing: true,
            shadow_quality: "high".to_string(),
            battery_saver: false,
            touch_ui_scale: 1.0,
            locale: "en".to_string(),
            battle_prefs: BattlePrefs::default(),
        }
    }
}

/// Root player account document stored in `player_accounts`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlayerAccount {
    pub user_id: String,
    /// Omitted when empty so guest accounts do not collide on the sparse unique `auth_links.provider_key` index.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auth_links: Vec<AuthLink>,
    pub operative_name: String,
    pub level: u32,
    pub xp: u64,
    pub current_stamina: u32,
    pub max_stamina: u32,
    pub last_stamina_timestamp: DateTime<Utc>,
    pub credits: i64,
    pub cyber_cores: i64,
    pub cyber_parts: i64,
    pub blueprints: i64,
    pub trigger_chips: i64,
    #[serde(default)]
    pub settings_json: PlayerSettings,
    pub b_completed_ftue: bool,
    #[serde(default)]
    pub role: UserRole,
    pub status: AccountStatus,
    pub refresh_token_version: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_login_at: Option<DateTime<Utc>>,
}

/// Record of a redeemed promotional code stored in `promo_redemptions`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PromoRedemption {
    pub user_id: String,
    pub code: String,
    pub reward_bundle_id: String,
    pub granted_credits: i64,
    pub granted_cyber_cores: i64,
    #[serde(default)]
    pub granted_item_ids: Vec<String>,
    pub redeemed_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn guest_account_omits_empty_auth_links_in_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let guest = PlayerAccount {
            user_id: "usr_guest_001".to_string(),
            auth_links: vec![],
            operative_name: "SHADOW_LEAD".to_string(),
            level: 1,
            xp: 0,
            current_stamina: 120,
            max_stamina: 120,
            last_stamina_timestamp: now,
            credits: 10_000,
            cyber_cores: 42,
            cyber_parts: 150,
            blueprints: 5,
            trigger_chips: 8,
            settings_json: PlayerSettings::default(),
            b_completed_ftue: false,
            role: UserRole::Player,
            status: AccountStatus::Active,
            refresh_token_version: 1,
            created_at: now,
            updated_at: now,
            last_login_at: None,
        };

        let json_val = serde_json::to_value(&guest).unwrap();
        assert!(json_val.get("auth_links").is_none());
        assert!(json_val.get("last_login_at").is_none());
        assert_eq!(json_val["b_completed_ftue"], false);
        assert_eq!(json_val["settings_json"]["battle_prefs"]["speed"], 1);
        assert_eq!(
            json_val["settings_json"]["battle_prefs"]["ult_cam_anim"],
            true
        );

        let bson_doc = mongodb::bson::to_document(&guest).unwrap();
        assert!(!bson_doc.contains_key("auth_links"));
        let decoded: PlayerAccount = mongodb::bson::from_document(bson_doc).unwrap();
        assert!(decoded.auth_links.is_empty());
        assert_eq!(decoded.user_id, "usr_guest_001");
        assert!(!decoded.b_completed_ftue);
        assert_eq!(decoded.role, UserRole::Player);

        // Missing role field in legacy MongoDB documents defaults to UserRole::Player
        let mut legacy_json = serde_json::to_value(&guest).unwrap();
        legacy_json.as_object_mut().unwrap().remove("role");
        let legacy_decoded: PlayerAccount = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(legacy_decoded.role, UserRole::Player);
    }

    #[test]
    fn linked_account_settings_and_promo_redemption_round_trip() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap();
        let settings = PlayerSettings {
            battle_prefs: BattlePrefs {
                speed: 3,
                auto_chain: true,
                ult_cam_anim: false,
            },
            ..PlayerSettings::default()
        };

        let account = PlayerAccount {
            user_id: "usr_steam_001".to_string(),
            auth_links: vec![AuthLink {
                provider: AuthProvider::Steam,
                provider_key: "steam:76561198000000001".to_string(),
                provider_subject: "76561198000000001".to_string(),
                email: None,
                linked_at: now,
            }],
            operative_name: "Kurogane".to_string(),
            level: 24,
            xp: 48_500,
            current_stamina: 85,
            max_stamina: 120,
            last_stamina_timestamp: now,
            credits: 145_200,
            cyber_cores: 42,
            cyber_parts: 890,
            blueprints: 12,
            trigger_chips: 16,
            settings_json: settings,
            b_completed_ftue: true,
            role: UserRole::Admin,
            status: AccountStatus::Active,
            refresh_token_version: 3,
            created_at: now,
            updated_at: now,
            last_login_at: Some(now),
        };

        let json_str = serde_json::to_string(&account).unwrap();
        let decoded_json: PlayerAccount = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded_json.auth_links.len(), 1);
        assert_eq!(decoded_json.auth_links[0].provider, AuthProvider::Steam);
        assert_eq!(decoded_json.settings_json.battle_prefs.speed, 3);
        assert!(decoded_json.settings_json.battle_prefs.auto_chain);
        assert!(decoded_json.b_completed_ftue);
        assert_eq!(decoded_json.role, UserRole::Admin);
        assert_eq!(serde_json::to_value(&account).unwrap()["role"], "admin");

        let bson_doc = mongodb::bson::to_document(&account).unwrap();
        let decoded_bson: PlayerAccount = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(
            decoded_bson.auth_links[0].provider_key,
            "steam:76561198000000001"
        );
        assert_eq!(decoded_bson.credits, 145_200);

        let promo = PromoRedemption {
            user_id: "usr_steam_001".to_string(),
            code: "CYBER2026".to_string(),
            reward_bundle_id: "launch_pack".to_string(),
            granted_credits: 5000,
            granted_cyber_cores: 100,
            granted_item_ids: vec!["katana_proto_01".to_string()],
            redeemed_at: now,
        };
        let promo_doc = mongodb::bson::to_document(&promo).unwrap();
        let decoded_promo: PromoRedemption = mongodb::bson::from_document(promo_doc).unwrap();
        assert_eq!(decoded_promo.code, "CYBER2026");
        assert_eq!(decoded_promo.granted_item_ids, vec!["katana_proto_01"]);
    }
}
