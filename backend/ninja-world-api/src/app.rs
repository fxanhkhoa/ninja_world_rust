use axum::extract::State;
use axum::http::{header, HeaderValue, Method};
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::trace::TraceLayer;
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::{Config as SwaggerConfig, SwaggerUi};

use crate::db::AppState;
use crate::error::{AppError, AppResult, ErrorEnvelope};
use crate::openapi::ApiDoc;

const FAVICON_ICO: &[u8] = include_bytes!("../assets/favicon.ico");
const FAVICON_SVG: &[u8] = include_bytes!("../assets/favicon.svg");
const ADMIN_HTML: &str = include_str!("../assets/admin.html");

/// JSON payload returned by `GET /health`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub database: String,
    pub timestamp: DateTime<Utc>,
}

/// Builds the Axum router with health endpoint, Swagger UI, tracing, CORS middleware, and shared state.
pub fn build_router(state: AppState) -> Router {
    let cors = build_cors_layer(&state.config.cors_allowed_origins);
    let swagger_ui = SwaggerUi::new("/docs")
        .url("/api-docs/openapi.json", ApiDoc::openapi())
        .config(
            SwaggerConfig::default()
                .try_it_out_enabled(true)
                .persist_authorization(true)
                .display_request_duration(true)
                .filter(true),
        );

    let v1_routes = Router::new()
        .nest("/auth", crate::routes::auth::router())
        .nest("/admin", crate::routes::admin::router())
        .merge(crate::routes::profile::router())
        .merge(crate::routes::patcher::router())
        .merge(crate::routes::squad::router())
        .merge(crate::routes::hero::router())
        .merge(crate::routes::gear::router())
        .merge(crate::routes::campaign::router())
        .merge(crate::routes::combat::router());

    Router::new()
        .route("/", get(index))
        .route("/admin", get(admin_ui))
        .route("/admin/", get(admin_ui))
        .route("/health", get(health_check))
        .nest("/v1", v1_routes)
        .route("/swagger-ui", get(|| async { Redirect::to("/docs/") }))
        .route("/favicon.ico", get(favicon_ico))
        .route("/favicon.svg", get(favicon_svg))
        .merge(swagger_ui)
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .with_state(state)
}

/// Builds the CORS middleware layer from configured origins (or permissive if empty or `*`).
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

    if allowed_origins.is_empty() || allowed_origins.iter().any(|origin| origin.trim() == "*") {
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

#[utoipa::path(
    get,
    path = "/health",
    tag = "System",
    summary = "Check API and MongoDB health",
    responses(
        (status = 200, description = "Service and MongoDB are healthy", body = HealthResponse),
        (status = 503, description = "MongoDB is unavailable", body = ErrorEnvelope),
    )
)]
pub(crate) async fn health_check(State(state): State<AppState>) -> AppResult<Json<HealthResponse>> {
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

async fn index() -> Html<String> {
    let service = env!("CARGO_PKG_NAME");
    let version = env!("CARGO_PKG_VERSION");

    Html(format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Ninja World API</title>
  <link rel="icon" type="image/svg+xml" href="/favicon.svg">
  <link rel="icon" type="image/x-icon" sizes="16x16 32x32 48x48" href="/favicon.ico">
  <style>
    body {{
      margin: 0;
      min-height: 100vh;
      display: grid;
      place-items: center;
      background: #070b14;
      color: #e2e8f0;
      font-family: ui-sans-serif, system-ui, -apple-system, sans-serif;
    }}
    main {{
      text-align: center;
      padding: 2rem 2.5rem;
      border-radius: 16px;
      background: #0f172a;
      border: 1px solid rgba(0, 240, 255, 0.35);
      box-shadow: 0 20px 50px rgba(0, 0, 0, 0.5);
    }}
    h1 {{ margin: 0.75rem 0 0.25rem; font-size: 1.25rem; }}
    p {{ margin: 0 0 1rem; color: #94a3b8; font-size: 0.9rem; }}
    nav {{ display: flex; gap: 1rem; justify-content: center; flex-wrap: wrap; }}
    a {{ color: #00f0ff; text-decoration: none; font-weight: 600; }}
    a:hover {{ text-decoration: underline; }}
  </style>
</head>
<body>
  <main>
    <img src="/favicon.svg" width="64" height="64" alt="Ninja World">
    <h1>{service}</h1>
    <p>v{version}</p>
    <nav>
      <a href="/admin">Admin Console</a>
      <a href="/docs">Swagger UI</a>
      <a href="/api-docs/openapi.json">OpenAPI JSON</a>
      <a href="/health">/health</a>
    </nav>
  </main>
</body>
</html>"#
    ))
}

async fn admin_ui() -> Html<&'static str> {
    Html(ADMIN_HTML)
}

async fn favicon_ico() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/x-icon"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_ICO,
    )
}

async fn favicon_svg() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_SVG,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::body::{to_bytes, Body};
    use axum::http::{Method, Request, StatusCode};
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
            bind_addr: "127.0.0.1:8081".to_string(),
            cors_allowed_origins,
            admin_emails: vec![],
            admin_user_ids: vec![],
            firebase_api_key: None,
            firebase_auth_domain: None,
            firebase_project_id: None,
            firebase_app_id: None,
            google_client_id: None,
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

    #[tokio::test]
    async fn cors_allows_any_origin_when_wildcard_is_configured() {
        for origins in [
            vec!["*".to_string()],
            vec!["https://client.ninjaworld.gg".to_string(), "*".to_string()],
        ] {
            let router = build_router(lazy_state(origins).await);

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
    }

    #[tokio::test]
    async fn favicon_ico_returns_valid_icon() {
        let router = build_router(lazy_state(vec![]).await);

        let req = Request::builder()
            .method(Method::GET)
            .uri("/favicon.ico")
            .body(Body::empty())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/x-icon")
        );
        assert!(res.headers().get(header::CACHE_CONTROL).is_some());

        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        assert!(body.starts_with(&[0x00, 0x00, 0x01, 0x00]));
    }

    #[tokio::test]
    async fn favicon_svg_returns_svg_icon() {
        let router = build_router(lazy_state(vec![]).await);

        let req = Request::builder()
            .method(Method::GET)
            .uri("/favicon.svg")
            .body(Body::empty())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("image/svg+xml")
        );
        assert!(res.headers().get(header::CACHE_CONTROL).is_some());

        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let svg = std::str::from_utf8(&body).expect("valid utf-8 svg");
        assert!(svg.contains("<svg"));
    }

    #[tokio::test]
    async fn index_returns_html_with_favicon_links() {
        let router = build_router(lazy_state(vec![]).await);

        let req = Request::builder()
            .method(Method::GET)
            .uri("/")
            .body(Body::empty())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let content_type = res
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(content_type.starts_with("text/html"));

        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let html = std::str::from_utf8(&body).expect("valid utf-8 html");
        assert!(html.contains(r#"href="/favicon.svg""#));
        assert!(html.contains(r#"href="/favicon.ico""#));
        assert!(html.contains(r#"href="/docs""#));
    }

    #[tokio::test]
    async fn openapi_json_serves_valid_spec() {
        let router = build_router(lazy_state(vec![]).await);

        let req = Request::builder()
            .method(Method::GET)
            .uri("/api-docs/openapi.json")
            .body(Body::empty())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&body).expect("valid OpenAPI JSON");
        assert_eq!(json["info"]["title"], "Ninja World API");
        assert!(json["paths"]["/health"]["get"].is_object());
        assert!(json["paths"]["/v1/auth/guest"]["post"].is_object());
        assert!(json["paths"]["/v1/auth/oauth"]["post"].is_object());
        assert!(json["paths"]["/v1/auth/link"]["post"].is_object());
        assert!(json["paths"]["/v1/auth/refresh"]["post"].is_object());
        assert!(json["paths"]["/v1/auth/logout"]["post"].is_object());
        assert!(json["paths"]["/v1/profile"]["get"].is_object());
        assert!(json["paths"]["/v1/settings"]["put"].is_object());
        assert!(json["paths"]["/v1/promo/redeem"]["post"].is_object());
        assert!(json["paths"]["/v1/account"]["delete"].is_object());
        assert!(json["paths"]["/v1/patch/manifest"]["get"].is_object());
        assert!(json["paths"]["/v1/squad/presets"]["get"].is_object());
        assert!(json["paths"]["/v1/squad/presets/{preset_id}"]["put"].is_object());
        assert!(json["paths"]["/v1/heroes"]["get"].is_object());
        assert!(json["paths"]["/v1/heroes/raiden/cosmetics"]["put"].is_object());
        assert!(json["paths"]["/v1/heroes/raiden/skill-tree/unlock"]["post"].is_object());
        assert!(json["paths"]["/v1/heroes/raiden/protocols"]["put"].is_object());
        assert!(json["paths"]["/v1/heroes/{operative_id}/upgrade"]["post"].is_object());
        assert!(json["paths"]["/v1/gear"]["get"].is_object());
        assert!(json["paths"]["/v1/gear/equip"]["post"].is_object());
        assert!(json["paths"]["/v1/gear/auto-equip/{operative_id}"]["post"].is_object());
        assert!(json["paths"]["/v1/gear/{gear_id}/enhance"]["post"].is_object());
        assert!(json["paths"]["/v1/gear/forge"]["post"].is_object());
        assert!(json["paths"]["/v1/gear/{gear_id}/flags"]["patch"].is_object());
        assert!(json["paths"]["/v1/gear/dismantle"]["post"].is_object());
        assert!(json["paths"]["/v1/campaign/stages"]["get"].is_object());
        assert!(json["paths"]["/v1/campaign/sweep"]["post"].is_object());
        assert!(json["paths"]["/v1/combat/start"]["post"].is_object());
        assert!(json["paths"]["/v1/combat/complete"]["post"].is_object());
        assert!(json["components"]["securitySchemes"]["bearer_auth"].is_object());
    }

    #[tokio::test]
    async fn swagger_ui_routes_are_accessible() {
        let router = build_router(lazy_state(vec![]).await);

        let docs_req = Request::builder()
            .method(Method::GET)
            .uri("/docs/")
            .body(Body::empty())
            .unwrap();
        let docs_res = router.clone().oneshot(docs_req).await.unwrap();
        assert_eq!(docs_res.status(), StatusCode::OK);
        let docs_body = to_bytes(docs_res.into_body(), usize::MAX).await.unwrap();
        let docs_html = std::str::from_utf8(&docs_body).expect("valid utf-8 swagger html");
        assert!(docs_html.contains("swagger-ui"));

        let redirect_req = Request::builder()
            .method(Method::GET)
            .uri("/swagger-ui")
            .body(Body::empty())
            .unwrap();
        let redirect_res = router.oneshot(redirect_req).await.unwrap();
        assert_eq!(redirect_res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            redirect_res
                .headers()
                .get(header::LOCATION)
                .and_then(|v| v.to_str().ok()),
            Some("/docs/")
        );
    }

    #[tokio::test]
    async fn admin_ui_route_serves_html() {
        let router = build_router(lazy_state(vec![]).await);
        let req = Request::builder()
            .method(Method::GET)
            .uri("/admin")
            .body(Body::empty())
            .unwrap();
        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let html = std::str::from_utf8(&body).expect("valid utf-8 admin html");
        assert!(html.contains("Sign in with Google"));
        assert!(html.contains("/v1/admin/players"));
        assert!(html.contains("Hero Grant Console"));
    }
}
