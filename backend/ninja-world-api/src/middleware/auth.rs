use axum::extract::{FromRef, FromRequestParts};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use chrono::Utc;
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::config::AppConfig;
use crate::db::AppState;
use crate::error::{AppError, AppResult};
use crate::models::{AccountStatus, PlayerAccount, UserRole};
use mongodb::bson::doc;

/// Discriminator embedded in JWT claims so refresh tokens cannot be used as access tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TokenType {
    Access,
    Refresh,
}

/// HS256 JWT payload issued for authenticated Ninja World sessions.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Claims {
    pub sub: String,
    pub exp: usize,
    pub iat: usize,
    pub token_type: TokenType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_version: Option<u32>,
}

/// Access + refresh token bundle returned by auth endpoints.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TokenPair {
    pub access_token: String,
    pub refresh_token: String,
    pub token_type: String,
    pub expires_in: u64,
}

/// Axum request-parts extractor authenticating `Authorization: Bearer <access_token>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthUser {
    pub user_id: String,
}

impl<S> FromRequestParts<S> for AuthUser
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let header_val = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| AppError::Unauthorized("Missing Authorization header".to_string()))?;

        let token = header_val
            .strip_prefix("Bearer ")
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| {
                AppError::Unauthorized("Invalid Authorization Bearer header".to_string())
            })?;

        let app_state = AppState::from_ref(state);
        let claims = verify_access_token(token, &app_state.config)?;
        Ok(Self {
            user_id: claims.sub,
        })
    }
}

/// Axum request-parts extractor authenticating a Bearer JWT and requiring `UserRole::Admin`.
#[derive(Debug, Clone)]
pub struct AdminUser {
    pub user_id: String,
    pub account: PlayerAccount,
}

impl<S> FromRequestParts<S> for AdminUser
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let auth = AuthUser::from_request_parts(parts, state).await?;
        let app_state = AppState::from_ref(state);

        let account = app_state
            .player_accounts()
            .find_one(doc! { "user_id": &auth.user_id })
            .await?
            .ok_or_else(|| AppError::Unauthorized("Account not found".to_string()))?;

        if account.status != AccountStatus::Active {
            return Err(AppError::Forbidden("Account is not active".to_string()));
        }

        let is_bootstrap = account
            .auth_links
            .iter()
            .any(|link| app_state.config.is_bootstrap_admin(&account.user_id, link.email.as_deref()))
            || app_state.config.is_bootstrap_admin(&account.user_id, None);

        if account.role != UserRole::Admin && !is_bootstrap {
            return Err(AppError::Forbidden("Admin role required".to_string()));
        }

        Ok(Self {
            user_id: auth.user_id,
            account,
        })
    }
}

/// Signs a short-lived HS256 access token for `user_id`.
pub fn sign_access_token(user_id: &str, config: &AppConfig) -> AppResult<String> {
    sign_token(
        user_id,
        TokenType::Access,
        None,
        config.jwt_access_ttl_secs,
        &config.jwt_secret,
    )
}

/// Signs a longer-lived HS256 refresh token carrying `token_version` for revocation checks.
pub fn sign_refresh_token(
    user_id: &str,
    token_version: u32,
    config: &AppConfig,
) -> AppResult<String> {
    sign_token(
        user_id,
        TokenType::Refresh,
        Some(token_version),
        config.jwt_refresh_ttl_secs,
        &config.jwt_secret,
    )
}

/// Signs both an access token and a refresh token for `user_id`.
pub fn issue_token_pair(
    user_id: &str,
    token_version: u32,
    config: &AppConfig,
) -> AppResult<TokenPair> {
    let access_token = sign_access_token(user_id, config)?;
    let refresh_token = sign_refresh_token(user_id, token_version, config)?;

    Ok(TokenPair {
        access_token,
        refresh_token,
        token_type: "Bearer".to_string(),
        expires_in: config.jwt_access_ttl_secs,
    })
}

/// Verifies an HS256 access token and enforces `TokenType::Access`.
pub fn verify_access_token(token: &str, config: &AppConfig) -> AppResult<Claims> {
    verify_token(token, TokenType::Access, &config.jwt_secret)
}

/// Verifies an HS256 refresh token and enforces `TokenType::Refresh`.
pub fn verify_refresh_token(token: &str, config: &AppConfig) -> AppResult<Claims> {
    verify_token(token, TokenType::Refresh, &config.jwt_secret)
}

fn sign_token(
    user_id: &str,
    token_type: TokenType,
    token_version: Option<u32>,
    ttl_secs: u64,
    secret: &str,
) -> AppResult<String> {
    if user_id.trim().is_empty() {
        return Err(AppError::Internal(
            "Cannot sign JWT with empty subject".to_string(),
        ));
    }

    let now = Utc::now().timestamp();
    let iat = usize::try_from(now)
        .map_err(|err| AppError::Internal(format!("Invalid system clock for JWT iat: {err}")))?;
    let ttl = usize::try_from(ttl_secs)
        .map_err(|err| AppError::Internal(format!("JWT TTL overflows usize: {err}")))?;
    let exp = iat
        .checked_add(ttl)
        .ok_or_else(|| AppError::Internal("JWT exp overflow".to_string()))?;

    let claims = Claims {
        sub: user_id.to_string(),
        exp,
        iat,
        token_type,
        token_version,
    };

    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|err| AppError::Internal(format!("JWT signing failed: {err}")))
}

fn verify_token(token: &str, expected_type: TokenType, secret: &str) -> AppResult<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.leeway = 0;
    validation.validate_exp = true;

    let token_data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map_err(|err| match err.kind() {
        ErrorKind::ExpiredSignature => AppError::Unauthorized("Token has expired".to_string()),
        _ => AppError::Unauthorized("Invalid authentication token".to_string()),
    })?;

    let claims = token_data.claims;
    if claims.sub.trim().is_empty() {
        return Err(AppError::Unauthorized(
            "Invalid authentication token".to_string(),
        ));
    }
    if claims.token_type != expected_type {
        return Err(AppError::Unauthorized(
            "Invalid authentication token type".to_string(),
        ));
    }

    Ok(claims)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use axum::{Json, Router};
    use mongodb::options::ClientOptions;
    use mongodb::Client;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;

    fn test_config() -> AppConfig {
        AppConfig {
            mongo_uri: "mongodb://127.0.0.1:27017".to_string(),
            mongo_db_name: "ninja_world_auth_unit".to_string(),
            jwt_secret: "unit-test-jwt-secret-at-least-32-chars".to_string(),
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

    async fn test_app_state(cfg: AppConfig) -> AppState {
        let options = ClientOptions::parse(&cfg.mongo_uri)
            .await
            .expect("valid uri");
        let client = Client::with_options(options).expect("lazy client");
        AppState {
            db: client.database(&cfg.mongo_db_name),
            config: Arc::new(cfg),
        }
    }

    #[test]
    fn access_and_refresh_tokens_sign_and_verify_round_trip() {
        let cfg = test_config();
        let pair = issue_token_pair("usr_raiden_01", 7, &cfg).expect("issue pair");

        assert_eq!(pair.token_type, "Bearer");
        assert_eq!(pair.expires_in, 900);

        let access_claims = verify_access_token(&pair.access_token, &cfg).expect("verify access");
        assert_eq!(access_claims.sub, "usr_raiden_01");
        assert_eq!(access_claims.token_type, TokenType::Access);
        assert_eq!(access_claims.token_version, None);

        let refresh_claims =
            verify_refresh_token(&pair.refresh_token, &cfg).expect("verify refresh");
        assert_eq!(refresh_claims.sub, "usr_raiden_01");
        assert_eq!(refresh_claims.token_type, TokenType::Refresh);
        assert_eq!(refresh_claims.token_version, Some(7));
    }

    #[test]
    fn rejects_expired_token_with_401() {
        let cfg = test_config();
        let now = usize::try_from(Utc::now().timestamp()).unwrap();
        let expired_claims = Claims {
            sub: "usr_raiden_01".to_string(),
            iat: now - 120,
            exp: now - 60,
            token_type: TokenType::Access,
            token_version: None,
        };
        let expired = encode(
            &Header::new(Algorithm::HS256),
            &expired_claims,
            &EncodingKey::from_secret(cfg.jwt_secret.as_bytes()),
        )
        .unwrap();

        let err = verify_access_token(&expired, &cfg).expect_err("expired must fail");
        assert!(matches!(err, AppError::Unauthorized(msg) if msg == "Token has expired"));
    }

    #[test]
    fn rejects_wrong_secret_wrong_algorithm_and_malformed_tokens() {
        let cfg = test_config();
        let token = sign_access_token("usr_raiden_01", &cfg).unwrap();

        let mut other_cfg = cfg.clone();
        other_cfg.jwt_secret = "completely-different-secret-key-32-chars".to_string();
        assert!(matches!(
            verify_access_token(&token, &other_cfg),
            Err(AppError::Unauthorized(_))
        ));

        let hs512_claims = Claims {
            sub: "usr_raiden_01".to_string(),
            iat: usize::try_from(Utc::now().timestamp()).unwrap(),
            exp: usize::try_from(Utc::now().timestamp()).unwrap() + 300,
            token_type: TokenType::Access,
            token_version: None,
        };
        let hs512_token = encode(
            &Header::new(Algorithm::HS512),
            &hs512_claims,
            &EncodingKey::from_secret(cfg.jwt_secret.as_bytes()),
        )
        .unwrap();
        assert!(matches!(
            verify_access_token(&hs512_token, &cfg),
            Err(AppError::Unauthorized(_))
        ));

        assert!(matches!(
            verify_access_token("not.a.jwt", &cfg),
            Err(AppError::Unauthorized(_))
        ));
    }

    #[test]
    fn rejects_refresh_token_for_access_and_access_token_for_refresh() {
        let cfg = test_config();
        let pair = issue_token_pair("usr_raiden_01", 1, &cfg).unwrap();

        assert!(matches!(
            verify_access_token(&pair.refresh_token, &cfg),
            Err(AppError::Unauthorized(_))
        ));
        assert!(matches!(
            verify_refresh_token(&pair.access_token, &cfg),
            Err(AppError::Unauthorized(_))
        ));
    }

    #[tokio::test]
    async fn auth_user_extractor_accepts_valid_bearer_and_rejects_invalid_with_401() {
        let cfg = test_config();
        let pair = issue_token_pair("usr_kage_01", 1, &cfg).unwrap();
        let state = test_app_state(cfg).await;

        let router = Router::new()
            .route(
                "/protected",
                get(|auth: AuthUser| async move { Json(serde_json::json!({ "user_id": auth.user_id })) }),
            )
            .with_state(state);

        // Valid access token -> 200 OK
        let valid_req = Request::builder()
            .uri("/protected")
            .header(AUTHORIZATION, format!("Bearer {}", pair.access_token))
            .body(Body::empty())
            .unwrap();
        let valid_res = router.clone().oneshot(valid_req).await.unwrap();
        assert_eq!(valid_res.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(valid_res.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(body["user_id"], "usr_kage_01");

        // Missing header, wrong scheme, malformed token, refresh token -> 401 UNAUTHORIZED
        let invalid_headers = [
            None,
            Some("Basic dXNlcjpwYXNz".to_string()),
            Some("Bearer ".to_string()),
            Some("Bearer malformed.jwt.value".to_string()),
            Some(format!("Bearer {}", pair.refresh_token)),
        ];

        for auth_header in invalid_headers {
            let mut builder = Request::builder().uri("/protected");
            if let Some(val) = auth_header {
                builder = builder.header(AUTHORIZATION, val);
            }
            let res = router
                .clone()
                .oneshot(builder.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
            let err_json: Value =
                serde_json::from_slice(&to_bytes(res.into_body(), usize::MAX).await.unwrap())
                    .unwrap();
            assert_eq!(err_json["error"]["code"], "UNAUTHORIZED");
        }
    }

    #[tokio::test]
    async fn admin_user_extractor_rejects_missing_or_invalid_bearer_with_401() {
        let cfg = test_config();
        let state = test_app_state(cfg).await;

        let router = Router::new()
            .route(
                "/admin-only",
                get(|admin: AdminUser| async move { Json(serde_json::json!({ "user_id": admin.user_id })) }),
            )
            .with_state(state);

        for auth_header in [None, Some("Bearer malformed.jwt.value")] {
            let mut builder = Request::builder().uri("/admin-only");
            if let Some(val) = auth_header {
                builder = builder.header(AUTHORIZATION, val);
            }
            let res = router
                .clone()
                .oneshot(builder.body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        }
    }
}
