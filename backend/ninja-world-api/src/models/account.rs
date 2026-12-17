use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Supported identity providers for account authentication and cross-platform linking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthProvider {
    Guest,
    Email,
    GooglePlay,
    Apple,
    Steam,
    Epic,
}

/// Moderation and lifecycle status of a player account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Active,
    Suspended,
    Banned,
    PendingDeletion,
}

/// External or credential identity linked to a [`PlayerAccount`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthLink {
    pub provider: AuthProvider,
    /// Composite unique key in the form `<provider>:<subject>` (e.g. `steam:7656119...`).
    pub provider_key: String,
    pub provider_subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub linked_at: DateTime<Utc>,
}

/// Authoritative server-side currencies and stamina ledger.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerWallet {
    pub credits: i64,
    pub cyber_cores: i64,
    pub neural_shards: i64,
    pub stamina: u32,
    pub stamina_max: u32,
    pub stamina_updated_at: DateTime<Utc>,
}

/// Root player account document stored in `player_accounts`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerAccount {
    pub user_id: String,
    pub callsign: String,
    pub status: AccountStatus,
    pub account_level: u32,
    pub account_xp: u64,
    pub wallet: PlayerWallet,
    /// Omitted when empty so guest accounts do not collide on the sparse unique `auth_links.provider_key` index.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auth_links: Vec<AuthLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_hash: Option<String>,
    pub refresh_token_version: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_login_at: Option<DateTime<Utc>>,
}

/// Record of a redeemed promotional code stored in `promo_redemptions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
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

    fn sample_wallet(now: DateTime<Utc>) -> PlayerWallet {
        PlayerWallet {
            credits: 10_000,
            cyber_cores: 250,
            neural_shards: 40,
            stamina: 120,
            stamina_max: 120,
            stamina_updated_at: now,
        }
    }

    #[test]
    fn guest_account_omits_empty_auth_links_in_json_and_bson() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let guest = PlayerAccount {
            user_id: "usr_guest_001".to_string(),
            callsign: "Shadow001".to_string(),
            status: AccountStatus::Active,
            account_level: 1,
            account_xp: 0,
            wallet: sample_wallet(now),
            auth_links: vec![],
            password_hash: None,
            refresh_token_version: 1,
            created_at: now,
            updated_at: now,
            last_login_at: None,
        };

        let json_val = serde_json::to_value(&guest).unwrap();
        assert!(json_val.get("auth_links").is_none());
        assert!(json_val.get("password_hash").is_none());
        assert!(json_val.get("last_login_at").is_none());

        let bson_doc = mongodb::bson::to_document(&guest).unwrap();
        assert!(!bson_doc.contains_key("auth_links"));
        let decoded: PlayerAccount = mongodb::bson::from_document(bson_doc).unwrap();
        assert!(decoded.auth_links.is_empty());
        assert_eq!(decoded.user_id, "usr_guest_001");
    }

    #[test]
    fn linked_account_and_promo_redemption_round_trip() {
        let now = Utc.with_ymd_and_hms(2026, 12, 17, 9, 0, 0).unwrap();
        let account = PlayerAccount {
            user_id: "usr_steam_001".to_string(),
            callsign: "Kurogane".to_string(),
            status: AccountStatus::Active,
            account_level: 14,
            account_xp: 48_500,
            wallet: sample_wallet(now),
            auth_links: vec![AuthLink {
                provider: AuthProvider::Steam,
                provider_key: "steam:76561198000000001".to_string(),
                provider_subject: "76561198000000001".to_string(),
                email: None,
                linked_at: now,
            }],
            password_hash: None,
            refresh_token_version: 3,
            created_at: now,
            updated_at: now,
            last_login_at: Some(now),
        };

        let json_str = serde_json::to_string(&account).unwrap();
        let decoded_json: PlayerAccount = serde_json::from_str(&json_str).unwrap();
        assert_eq!(decoded_json.auth_links.len(), 1);
        assert_eq!(decoded_json.auth_links[0].provider, AuthProvider::Steam);

        let bson_doc = mongodb::bson::to_document(&account).unwrap();
        let decoded_bson: PlayerAccount = mongodb::bson::from_document(bson_doc).unwrap();
        assert_eq!(
            decoded_bson.auth_links[0].provider_key,
            "steam:76561198000000001"
        );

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
