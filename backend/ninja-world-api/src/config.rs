use std::env;
use std::net::SocketAddr;
use std::str::FromStr;

use thiserror::Error;

const DEFAULT_MONGO_DB_NAME: &str = "ninja_world";
const DEFAULT_JWT_ACCESS_TTL_SECS: u64 = 900;
const DEFAULT_JWT_REFRESH_TTL_SECS: u64 = 2_592_000;
const DEFAULT_BIND_ADDR: &str = "0.0.0.0:8081";
const MIN_JWT_SECRET_LEN: usize = 16;

/// Errors raised while loading or validating runtime configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("missing required environment variable: {0}")]
    MissingEnv(&'static str),

    #[error("invalid value for environment variable {key}: {detail}")]
    InvalidValue { key: &'static str, detail: String },
}

/// Runtime application configuration loaded from environment variables.
#[derive(Debug, Clone)]
pub struct AppConfig {
    pub mongo_uri: String,
    pub mongo_db_name: String,
    pub jwt_secret: String,
    pub jwt_access_ttl_secs: u64,
    pub jwt_refresh_ttl_secs: u64,
    pub bind_addr: String,
    pub cors_allowed_origins: Vec<String>,
    pub admin_emails: Vec<String>,
    pub admin_user_ids: Vec<String>,
    pub firebase_api_key: Option<String>,
    pub firebase_auth_domain: Option<String>,
    pub firebase_project_id: Option<String>,
    pub firebase_app_id: Option<String>,
    pub google_client_id: Option<String>,
}

impl AppConfig {
    /// Returns true if the given user ID or email is listed as a bootstrap admin in env config.
    pub fn is_bootstrap_admin(&self, user_id: &str, email: Option<&str>) -> bool {
        if self.admin_user_ids.iter().any(|id| id == user_id) {
            return true;
        }
        if let Some(mail) = email.map(|m| m.trim().to_ascii_lowercase()) {
            if !mail.is_empty() && self.admin_emails.iter().any(|a| a == &mail) {
                return true;
            }
        }
        false
    }

    /// Loads `.env` if present, then reads and validates all configuration values.
    pub fn from_env() -> Result<Self, ConfigError> {
        let _ = dotenvy::dotenv();
        Self::from_lookup(|key| env::var(key).ok())
    }

    fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mongo_uri = required_non_empty(&lookup, "MONGO_URI")?;

        let mongo_db_name = optional_non_empty(&lookup, "MONGO_DB_NAME")
            .unwrap_or_else(|| DEFAULT_MONGO_DB_NAME.to_string());

        let jwt_secret = required_non_empty(&lookup, "JWT_SECRET")?;
        if jwt_secret.len() < MIN_JWT_SECRET_LEN {
            return Err(ConfigError::InvalidValue {
                key: "JWT_SECRET",
                detail: format!("must be at least {MIN_JWT_SECRET_LEN} characters long"),
            });
        }

        let jwt_access_ttl_secs =
            parse_positive_u64(&lookup, "JWT_ACCESS_TTL_SECS", DEFAULT_JWT_ACCESS_TTL_SECS)?;

        let jwt_refresh_ttl_secs =
            parse_positive_u64(&lookup, "JWT_REFRESH_TTL_SECS", DEFAULT_JWT_REFRESH_TTL_SECS)?;

        let bind_addr = optional_non_empty(&lookup, "BIND_ADDR")
            .unwrap_or_else(|| DEFAULT_BIND_ADDR.to_string());
        SocketAddr::from_str(&bind_addr).map_err(|err| ConfigError::InvalidValue {
            key: "BIND_ADDR",
            detail: format!("invalid socket address '{bind_addr}': {err}"),
        })?;

        let cors_allowed_origins = parse_csv_list(lookup("CORS_ALLOWED_ORIGINS"));
        let admin_emails = parse_csv_list(lookup("ADMIN_EMAILS"))
            .into_iter()
            .map(|e| e.to_ascii_lowercase())
            .collect();
        let admin_user_ids = parse_csv_list(lookup("ADMIN_USER_IDS"));
        let firebase_api_key = optional_non_empty(&lookup, "FIREBASE_API_KEY");
        let firebase_auth_domain = optional_non_empty(&lookup, "FIREBASE_AUTH_DOMAIN");
        let firebase_project_id = optional_non_empty(&lookup, "FIREBASE_PROJECT_ID");
        let firebase_app_id = optional_non_empty(&lookup, "FIREBASE_APP_ID");
        let google_client_id = optional_non_empty(&lookup, "GOOGLE_CLIENT_ID");

        Ok(Self {
            mongo_uri,
            mongo_db_name,
            jwt_secret,
            jwt_access_ttl_secs,
            jwt_refresh_ttl_secs,
            bind_addr,
            cors_allowed_origins,
            admin_emails,
            admin_user_ids,
            firebase_api_key,
            firebase_auth_domain,
            firebase_project_id,
            firebase_app_id,
            google_client_id,
        })
    }
}

fn required_non_empty<F>(lookup: &F, key: &'static str) -> Result<String, ConfigError>
where
    F: Fn(&str) -> Option<String>,
{
    match lookup(key) {
        Some(val) if !val.trim().is_empty() => Ok(val.trim().to_string()),
        _ => Err(ConfigError::MissingEnv(key)),
    }
}

fn optional_non_empty<F>(lookup: &F, key: &'static str) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    lookup(key).and_then(|val| {
        let trimmed = val.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn parse_positive_u64<F>(
    lookup: &F,
    key: &'static str,
    default_val: u64,
) -> Result<u64, ConfigError>
where
    F: Fn(&str) -> Option<String>,
{
    let Some(raw) = optional_non_empty(lookup, key) else {
        return Ok(default_val);
    };

    let parsed = raw.parse::<u64>().map_err(|err| ConfigError::InvalidValue {
        key,
        detail: format!("failed to parse '{raw}' as positive integer: {err}"),
    })?;

    if parsed == 0 {
        return Err(ConfigError::InvalidValue {
            key,
            detail: "must be greater than 0".to_string(),
        });
    }

    Ok(parsed)
}

fn parse_csv_list(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(ToString::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn map_lookup<'a>(
        entries: &'a HashMap<&'static str, &'static str>,
    ) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| entries.get(key).map(|v| (*v).to_string())
    }

    #[test]
    fn loads_defaults_and_required_values() {
        let vars = HashMap::from([
            ("MONGO_URI", "mongodb://localhost:27017"),
            ("JWT_SECRET", "super-secret-key-at-least-16-chars"),
        ]);

        let cfg = AppConfig::from_lookup(map_lookup(&vars)).expect("valid config");
        assert_eq!(cfg.mongo_uri, "mongodb://localhost:27017");
        assert_eq!(cfg.mongo_db_name, "ninja_world");
        assert_eq!(cfg.jwt_access_ttl_secs, 900);
        assert_eq!(cfg.jwt_refresh_ttl_secs, 2_592_000);
        assert_eq!(cfg.bind_addr, "0.0.0.0:8081");
        assert!(cfg.cors_allowed_origins.is_empty());
        assert!(cfg.admin_emails.is_empty());
        assert!(cfg.admin_user_ids.is_empty());
        assert!(cfg.firebase_api_key.is_none());
        assert!(cfg.google_client_id.is_none());
    }

    #[test]
    fn parses_admin_and_google_auth_settings() {
        let vars = HashMap::from([
            ("MONGO_URI", "mongodb://localhost:27017"),
            ("JWT_SECRET", "super-secret-key-at-least-16-chars"),
            ("ADMIN_EMAILS", "Admin@Example.com, ops@ninjaworld.gg "),
            ("ADMIN_USER_IDS", "usr_owner_1"),
            ("FIREBASE_API_KEY", "AIzaTestKey"),
            ("FIREBASE_AUTH_DOMAIN", "test.firebaseapp.com"),
            ("FIREBASE_PROJECT_ID", "test-project"),
            ("FIREBASE_APP_ID", "1:123:web:abc"),
            ("GOOGLE_CLIENT_ID", "123.apps.googleusercontent.com"),
        ]);

        let cfg = AppConfig::from_lookup(map_lookup(&vars)).expect("valid config");
        assert!(cfg.is_bootstrap_admin("usr_other", Some("admin@example.com")));
        assert!(cfg.is_bootstrap_admin("usr_owner_1", None));
        assert!(!cfg.is_bootstrap_admin("usr_other", Some("player@example.com")));
        assert_eq!(cfg.firebase_api_key.as_deref(), Some("AIzaTestKey"));
        assert_eq!(
            cfg.google_client_id.as_deref(),
            Some("123.apps.googleusercontent.com")
        );
    }

    #[test]
    fn rejects_short_jwt_secret() {
        let vars = HashMap::from([
            ("MONGO_URI", "mongodb://localhost:27017"),
            ("JWT_SECRET", "too-short"),
        ]);

        let err = AppConfig::from_lookup(map_lookup(&vars)).expect_err("should fail");
        assert!(matches!(
            err,
            ConfigError::InvalidValue {
                key: "JWT_SECRET",
                ..
            }
        ));
    }

    #[test]
    fn rejects_zero_ttl_and_invalid_bind_addr() {
        let zero_ttl = HashMap::from([
            ("MONGO_URI", "mongodb://localhost:27017"),
            ("JWT_SECRET", "super-secret-key-at-least-16-chars"),
            ("JWT_ACCESS_TTL_SECS", "0"),
        ]);
        assert!(matches!(
            AppConfig::from_lookup(map_lookup(&zero_ttl)),
            Err(ConfigError::InvalidValue {
                key: "JWT_ACCESS_TTL_SECS",
                ..
            })
        ));

        let bad_addr = HashMap::from([
            ("MONGO_URI", "mongodb://localhost:27017"),
            ("JWT_SECRET", "super-secret-key-at-least-16-chars"),
            ("BIND_ADDR", "not-an-addr"),
        ]);
        assert!(matches!(
            AppConfig::from_lookup(map_lookup(&bad_addr)),
            Err(ConfigError::InvalidValue {
                key: "BIND_ADDR",
                ..
            })
        ));
    }

    #[test]
    fn parses_csv_cors_origins() {
        let vars = HashMap::from([
            ("MONGO_URI", "mongodb://localhost:27017"),
            ("JWT_SECRET", "super-secret-key-at-least-16-chars"),
            (
                "CORS_ALLOWED_ORIGINS",
                "https://game.example.com, http://localhost:3000 , ",
            ),
        ]);

        let cfg = AppConfig::from_lookup(map_lookup(&vars)).expect("valid config");
        assert_eq!(
            cfg.cors_allowed_origins,
            vec![
                "https://game.example.com".to_string(),
                "http://localhost:3000".to_string()
            ]
        );
    }

    #[test]
    fn rejects_missing_required_vars() {
        let missing_uri = HashMap::from([("JWT_SECRET", "super-secret-key-at-least-16-chars")]);
        assert!(matches!(
            AppConfig::from_lookup(map_lookup(&missing_uri)),
            Err(ConfigError::MissingEnv("MONGO_URI"))
        ));

        let missing_secret = HashMap::from([("MONGO_URI", "mongodb://localhost:27017")]);
        assert!(matches!(
            AppConfig::from_lookup(map_lookup(&missing_secret)),
            Err(ConfigError::MissingEnv("JWT_SECRET"))
        ));
    }

    #[test]
    fn overrides_defaults_from_env() {
        let vars = HashMap::from([
            ("MONGO_URI", "mongodb://db.internal:27017"),
            ("MONGO_DB_NAME", "ninja_world_staging"),
            ("JWT_SECRET", "super-secret-key-at-least-16-chars"),
            ("JWT_ACCESS_TTL_SECS", "300"),
            ("JWT_REFRESH_TTL_SECS", "86400"),
            ("BIND_ADDR", "127.0.0.1:9090"),
        ]);

        let cfg = AppConfig::from_lookup(map_lookup(&vars)).expect("valid overrides");
        assert_eq!(cfg.mongo_db_name, "ninja_world_staging");
        assert_eq!(cfg.jwt_access_ttl_secs, 300);
        assert_eq!(cfg.jwt_refresh_ttl_secs, 86_400);
        assert_eq!(cfg.bind_addr, "127.0.0.1:9090");
    }

    #[test]
    fn rejects_non_numeric_refresh_ttl() {
        let vars = HashMap::from([
            ("MONGO_URI", "mongodb://localhost:27017"),
            ("JWT_SECRET", "super-secret-key-at-least-16-chars"),
            ("JWT_REFRESH_TTL_SECS", "not-a-number"),
        ]);

        assert!(matches!(
            AppConfig::from_lookup(map_lookup(&vars)),
            Err(ConfigError::InvalidValue {
                key: "JWT_REFRESH_TTL_SECS",
                ..
            })
        ));
    }
}
