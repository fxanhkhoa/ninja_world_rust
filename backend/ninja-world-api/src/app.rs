use axum::extract::State;
use axum::http::{HeaderValue, Method};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::trace::TraceLayer;

use crate::db::AppState;
use crate::error::{AppError, AppResult};

/// JSON payload returned by `GET /health`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub database: String,
    pub timestamp: DateTime<Utc>,
}

/// Builds the Axum router with health endpoint, tracing, CORS middleware, and shared state.
pub fn build_router(state: AppState) -> Router {
    let cors = build_cors_layer(&state.config.cors_allowed_origins);

    Router::new()
        .route("/health", get(health_check))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .with_state(state)
}

/// Builds the CORS middleware layer from configured origins (or permissive if empty).
pub fn build_cors_layer(allowed_origins: &[String]) -> CorsLayer {
    let base = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers(Any);

    if allowed_origins.is_empty() {
        return base.allow_origin(Any);
    }

    let parsed: Vec<HeaderValue> = allowed_origins
        .iter()
        .filter_map(|origin| match HeaderValue::from_str(origin) {
            Ok(val) => Some(val),
            Err(err) => {
                tracing::warn!(origin = %origin, error = %err, "Ignoring invalid CORS origin");
                None
            }
        })
        .collect();

    if parsed.is_empty() {
        base.allow_origin(Any)
    } else {
        base.allow_origin(AllowOrigin::list(parsed))
    }
}

async fn health_check(State(state): State<AppState>) -> AppResult<Json<HealthResponse>> {
    state.ping().await.map_err(|err| {
        tracing::error!(error = %err, "Health check MongoDB ping failed");
        AppError::ServiceUnavailable("Database unavailable".to_string())
    })?;

    Ok(Json(HealthResponse {
        status: "ok".to_string(),
        service: env!("CARGO_PKG_NAME").to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        database: "connected".to_string(),
        timestamp: Utc::now(),
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use mongodb::options::ClientOptions;
    use mongodb::Client;
    use tower::ServiceExt;

    use super::*;
    use crate::config::AppConfig;

    async fn lazy_state(cors_allowed_origins: Vec<String>) -> AppState {
        let options = ClientOptions::parse("mongodb://127.0.0.1:27017")
            .await
            .expect("valid test mongo uri");
        let client = Client::with_options(options).expect("client builds lazily");
        let db = client.database("ninja_world_unit_test");

        let config = AppConfig {
            mongo_uri: "mongodb://127.0.0.1:27017".to_string(),
            mongo_db_name: "ninja_world_unit_test".to_string(),
            jwt_secret: "unit-test-jwt-secret-minimum-16-chars".to_string(),
            jwt_access_ttl_secs: 900,
            jwt_refresh_ttl_secs: 2_592_000,
            bind_addr: "127.0.0.1:8080".to_string(),
            cors_allowed_origins,
        };

        AppState {
            db,
            config: Arc::new(config),
        }
    }

    #[tokio::test]
    async fn cors_allows_any_origin_when_configured_list_is_empty() {
        let router = build_router(lazy_state(vec![]).await);

        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/health")
            .header(header::ORIGIN, "https://any-client.example.com")
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
            .body(Body::empty())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
    }

    #[tokio::test]
    async fn cors_enforces_allowlisted_origins() {
        let router = build_router(lazy_state(vec!["https://client.ninjaworld.gg".to_string()]).await);

        let allowed_req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/health")
            .header(header::ORIGIN, "https://client.ninjaworld.gg")
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
            .body(Body::empty())
            .unwrap();

        let allowed_res = router.clone().oneshot(allowed_req).await.unwrap();
        assert_eq!(
            allowed_res
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .and_then(|v| v.to_str().ok()),
            Some("https://client.ninjaworld.gg")
        );

        let blocked_req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/health")
            .header(header::ORIGIN, "https://evil.example.com")
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
            .body(Body::empty())
            .unwrap();

        let blocked_res = router.oneshot(blocked_req).await.unwrap();
        assert!(blocked_res
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none());
    }

    #[tokio::test]
    async fn unknown_route_returns_404() {
        let router = build_router(lazy_state(vec![]).await);

        let req = Request::builder()
            .method(Method::GET)
            .uri("/unknown-route")
            .body(Body::empty())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }
}
