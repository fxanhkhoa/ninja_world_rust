use axum::extract::rejection::QueryRejection;
use axum::extract::Query;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::db::AppState;
use crate::error::{AppError, AppResult, ErrorEnvelope};

const LATEST_CLIENT_VERSION: &str = "1.0.1";

/// Query parameters for `GET /v1/patch/manifest`.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
pub struct PatchManifestQuery {
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

/// Differential UE 5.8 `.pak` chunk entry returned by the patcher manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct PakPatchChunk {
    pub chunk_id: String,
    pub file_name: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub is_delta: bool,
}

/// Regional game server endpoint metadata for latency selection on Screen 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ServerRegion {
    pub region_id: String,
    pub display_name: String,
    pub endpoint_url: String,
    pub status: String,
    pub recommended: bool,
}

/// UE 5.8 differential pak manifest and regional server list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PatchManifestResponse {
    pub platform: String,
    pub client_version: String,
    pub latest_version: String,
    pub update_required: bool,
    pub total_download_bytes: u64,
    pub chunks: Vec<PakPatchChunk>,
    pub regions: Vec<ServerRegion>,
}

/// Mounts `/v1/patch/manifest`.
pub fn router() -> Router<AppState> {
    Router::new().route("/patch/manifest", get(get_patch_manifest))
}

/// Returns UE 5.8 differential `.pak` patch metadata and regional server endpoints.
#[utoipa::path(
    get,
    path = "/v1/patch/manifest",
    tag = "Patcher",
    summary = "Fetch UE 5.8 differential pak patch manifest and regional server list",
    params(PatchManifestQuery),
    responses(
        (status = 200, description = "Patch manifest and server regions", body = PatchManifestResponse),
        (status = 400, description = "Malformed query parameters", body = ErrorEnvelope),
        (status = 422, description = "Unsupported platform or invalid version", body = ErrorEnvelope),
    )
)]
pub(crate) async fn get_patch_manifest(
    query: Result<Query<PatchManifestQuery>, QueryRejection>,
) -> AppResult<Json<PatchManifestResponse>> {
    let Query(params) = query?;
    let manifest = build_patch_manifest(params.platform.as_deref(), params.version.as_deref())?;
    Ok(Json(manifest))
}

/// Builds a deterministic patch manifest for `platform` (`desktop` | `mobile`) and `version`.
pub fn build_patch_manifest(
    platform: Option<&str>,
    version: Option<&str>,
) -> AppResult<PatchManifestResponse> {
    let normalized_platform = platform
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("desktop")
        .to_ascii_lowercase();

    if !matches!(normalized_platform.as_str(), "desktop" | "mobile") {
        return Err(AppError::Validation(
            "platform must be 'desktop' or 'mobile'".to_string(),
        ));
    }

    let client_version = version
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("1.0.0")
        .to_string();

    if let Some(raw_v) = version {
        if raw_v.trim().is_empty() {
            return Err(AppError::Validation(
                "version must not be empty".to_string(),
            ));
        }
    }

    let update_required = client_version != LATEST_CLIENT_VERSION;
    let chunks = if update_required {
        chunks_for_platform(&normalized_platform)
    } else {
        vec![]
    };
    let total_download_bytes = chunks.iter().map(|c| c.size_bytes).sum();

    Ok(PatchManifestResponse {
        platform: normalized_platform,
        client_version,
        latest_version: LATEST_CLIENT_VERSION.to_string(),
        update_required,
        total_download_bytes,
        chunks,
        regions: default_server_regions(),
    })
}

fn chunks_for_platform(platform: &str) -> Vec<PakPatchChunk> {
    match platform {
        "mobile" => vec![
            PakPatchChunk {
                chunk_id: "pakchunk0-mobile-core".to_string(),
                file_name: "pakchunk0-Android_ASTC_1.0.1.pak".to_string(),
                url: "https://cdn.ninjaworld.gg/patches/1.0.1/mobile/pakchunk0-Android_ASTC_1.0.1.pak".to_string(),
                sha256: "3f2a9c4d18e7b5a109c44b2f6e1a8890d5c7712e9b0a12c34f567890abcdef01".to_string(),
                size_bytes: 18_450_432,
                is_delta: true,
            },
            PakPatchChunk {
                chunk_id: "pakchunk1-mobile-ui".to_string(),
                file_name: "pakchunk1-MobileUI_1.0.1.pak".to_string(),
                url: "https://cdn.ninjaworld.gg/patches/1.0.1/mobile/pakchunk1-MobileUI_1.0.1.pak".to_string(),
                sha256: "7b91e04c2a115f8801d23e4a98bc7612a0f98e77d65c43b21a098765fedcba02".to_string(),
                size_bytes: 6_291_456,
                is_delta: true,
            },
        ],
        _ => vec![
            PakPatchChunk {
                chunk_id: "pakchunk0-desktop-core".to_string(),
                file_name: "pakchunk0-Windows_1.0.1.pak".to_string(),
                url: "https://cdn.ninjaworld.gg/patches/1.0.1/desktop/pakchunk0-Windows_1.0.1.pak".to_string(),
                sha256: "a19d4e8c72b5031f6e8d4c2a9b10e7f3456789abcdef0123456789abcdef0103".to_string(),
                size_bytes: 42_991_616,
                is_delta: true,
            },
            PakPatchChunk {
                chunk_id: "pakchunk1-desktop-lumen".to_string(),
                file_name: "pakchunk1-NeoEdoLumen_1.0.1.pak".to_string(),
                url: "https://cdn.ninjaworld.gg/patches/1.0.1/desktop/pakchunk1-NeoEdoLumen_1.0.1.pak".to_string(),
                sha256: "c88b7a6d5e4f30219876fedcba0987654321abcd11223344556677889900aabb".to_string(),
                size_bytes: 15_728_640,
                is_delta: true,
            },
        ],
    }
}

fn default_server_regions() -> Vec<ServerRegion> {
    vec![
        ServerRegion {
            region_id: "asia-east-neo-edo".to_string(),
            display_name: "Asia-East (Neo-Edo)".to_string(),
            endpoint_url: "https://ap-east.api.ninjaworld.gg".to_string(),
            status: "online".to_string(),
            recommended: true,
        },
        ServerRegion {
            region_id: "na-west".to_string(),
            display_name: "NA-West (Neo-Angeles)".to_string(),
            endpoint_url: "https://na-west.api.ninjaworld.gg".to_string(),
            status: "online".to_string(),
            recommended: false,
        },
        ServerRegion {
            region_id: "eu-central".to_string(),
            display_name: "EU-Central (Frankfurt)".to_string(),
            endpoint_url: "https://eu-central.api.ninjaworld.gg".to_string(),
            status: "online".to_string(),
            recommended: false,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_delta_manifest_for_desktop_and_mobile() {
        let desktop = build_patch_manifest(Some("desktop"), Some("1.0.0")).expect("desktop");
        assert_eq!(desktop.platform, "desktop");
        assert!(desktop.update_required);
        assert_eq!(desktop.chunks.len(), 2);
        assert_eq!(
            desktop.total_download_bytes,
            desktop.chunks.iter().map(|c| c.size_bytes).sum::<u64>()
        );
        assert_eq!(desktop.regions.len(), 3);

        let mobile = build_patch_manifest(Some("MOBILE"), Some("1.0.0")).expect("mobile");
        assert_eq!(mobile.platform, "mobile");
        assert!(mobile.update_required);
        assert_eq!(mobile.chunks.len(), 2);
        assert_ne!(mobile.chunks[0].file_name, desktop.chunks[0].file_name);
    }

    #[test]
    fn up_to_date_version_returns_zero_chunks_and_rejects_bad_platform() {
        let current = build_patch_manifest(Some("desktop"), Some("1.0.1")).expect("up to date");
        assert!(!current.update_required);
        assert_eq!(current.total_download_bytes, 0);
        assert!(current.chunks.is_empty());
        assert_eq!(current.regions.len(), 3);

        assert!(matches!(
            build_patch_manifest(Some("console"), Some("1.0.0")),
            Err(AppError::Validation(_))
        ));
        assert!(matches!(
            build_patch_manifest(Some("desktop"), Some("  ")),
            Err(AppError::Validation(_))
        ));
    }
}
