use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
use utoipa::{Modify, OpenApi};

use crate::app::HealthResponse;
use crate::error::{ErrorBody, ErrorEnvelope};

/// Compile-time OpenAPI 3.1 specification for the Ninja World API.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "Ninja World API",
        description = "Authoritative Rust backend for Ninja World (cyberpunk tactical RPG)"
    ),
    paths(crate::app::health_check),
    components(schemas(HealthResponse, ErrorEnvelope, ErrorBody)),
    modifiers(&SecurityAddon),
    tags((name = "System", description = "Service health and diagnostics"))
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
