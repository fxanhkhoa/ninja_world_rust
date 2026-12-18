use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::app::HealthResponse;
use crate::error::{ErrorBody, ErrorEnvelope};
use crate::middleware::TokenPair;
use crate::models::{
    AccountStatus, AuthLink, AuthProvider, BattlePrefs, PlayerAccount, PlayerSettings,
};
use crate::routes::auth::{
    AuthResponse, GuestAuthRequest, LinkProviderRequest, LinkProviderResponse, LogoutResponse,
    OAuthLoginRequest, RefreshTokenRequest,
};

/// Compile-time OpenAPI 3.1 specification for the Ninja World API.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Ninja World API",
        description = "Authoritative Rust backend for Ninja World (cyberpunk tactical RPG)"
    ),
    paths(
        crate::app::health_check,
        crate::routes::auth::guest_auth,
        crate::routes::auth::oauth_login,
        crate::routes::auth::link_provider,
        crate::routes::auth::refresh_token,
        crate::routes::auth::logout,
    ),
    components(schemas(
        HealthResponse,
        ErrorEnvelope,
        ErrorBody,
        TokenPair,
        GuestAuthRequest,
        OAuthLoginRequest,
        LinkProviderRequest,
        RefreshTokenRequest,
        AuthResponse,
        LinkProviderResponse,
        LogoutResponse,
        PlayerAccount,
        AuthLink,
        AuthProvider,
        AccountStatus,
        PlayerSettings,
        BattlePrefs,
    )),
    modifiers(&SecurityAddon),
    tags(
        (name = "System", description = "Service health and diagnostics"),
        (name = "Auth", description = "Guest play, social OAuth, account linking, and JWT lifecycle")
    )
)]
pub struct ApiDoc;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            let mut http = Http::new(HttpAuthScheme::Bearer);
            http.bearer_format = Some("JWT".to_string());
            components.add_security_scheme("bearer_auth", SecurityScheme::Http(http));
        }
    }
}
