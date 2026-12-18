use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use mongodb::error::{ErrorKind, WriteFailure};
use serde::de::DeserializeOwned;
use serde::Serialize;
use thiserror::Error;
use utoipa::ToSchema;

const MONGO_DUPLICATE_KEY_CODE: i32 = 11000;

/// Convenient result alias using [`AppError`].
pub type AppResult<T> = Result<T, AppError>;

/// Top-level JSON error response envelope returned by every API failure.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorEnvelope {
    pub error: ErrorBody,
}

/// Inner error payload inside [`ErrorEnvelope`].
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub code: &'static str,
    pub message: String,
}

/// Unified application error mapped cleanly to HTTP status codes and JSON envelopes.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("bad request: {0}")]
    BadRequest(String),

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("forbidden: {0}")]
    Forbidden(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("service unavailable: {0}")]
    ServiceUnavailable(String),

    #[error("database error: {0}")]
    Database(#[from] mongodb::error::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] mongodb::bson::ser::Error),

    #[error("deserialization error: {0}")]
    Deserialization(#[from] mongodb::bson::de::Error),

    #[error("internal error: {0}")]
    Internal(String),
}

impl AppError {
    fn status_code_and_body(&self) -> (StatusCode, &'static str, String) {
        match self {
            Self::BadRequest(msg) => (StatusCode::BAD_REQUEST, "BAD_REQUEST", msg.clone()),
            Self::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, "UNAUTHORIZED", msg.clone()),
            Self::Forbidden(msg) => (StatusCode::FORBIDDEN, "FORBIDDEN", msg.clone()),
            Self::NotFound(msg) => (StatusCode::NOT_FOUND, "NOT_FOUND", msg.clone()),
            Self::Conflict(msg) => (StatusCode::CONFLICT, "CONFLICT", msg.clone()),
            Self::Validation(msg) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "VALIDATION_ERROR",
                msg.clone(),
            ),
            Self::ServiceUnavailable(msg) => (
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                msg.clone(),
            ),
            Self::Database(err) => {
                if is_duplicate_key_error(err) {
                    (
                        StatusCode::CONFLICT,
                        "CONFLICT",
                        "Resource already exists".to_string(),
                    )
                } else {
                    tracing::error!(error = %err, "MongoDB operation failed");
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        "An internal database error occurred".to_string(),
                    )
                }
            }
            Self::Serialization(err) => {
                tracing::error!(error = %err, "BSON serialization failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "SERIALIZATION_ERROR",
                    "Failed to serialize data".to_string(),
                )
            }
            Self::Deserialization(err) => {
                tracing::error!(error = %err, "BSON deserialization failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DESERIALIZATION_ERROR",
                    "Failed to deserialize data".to_string(),
                )
            }
            Self::Internal(msg) => {
                tracing::error!(detail = %msg, "Internal server error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INTERNAL_ERROR",
                    "An internal server error occurred".to_string(),
                )
            }
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code, message) = self.status_code_and_body();
        let envelope = ErrorEnvelope {
            error: ErrorBody { code, message },
        };
        (status, Json(envelope)).into_response()
    }
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        match rejection {
            JsonRejection::JsonDataError(err) => Self::Validation(err.body_text()),
            other => Self::BadRequest(other.body_text()),
        }
    }
}

impl From<PathRejection> for AppError {
    fn from(rejection: PathRejection) -> Self {
        Self::BadRequest(rejection.body_text())
    }
}

impl From<QueryRejection> for AppError {
    fn from(rejection: QueryRejection) -> Self {
        Self::BadRequest(rejection.body_text())
    }
}

/// JSON extractor/responder that maps Axum JSON rejections into [`AppError`]'s envelope.
#[derive(Debug, Clone, Copy, Default)]
pub struct AppJson<T>(pub T);

impl<S, T> FromRequest<S> for AppJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let Json(value) = Json::<T>::from_request(req, state).await?;
        Ok(Self(value))
    }
}

impl<T> IntoResponse for AppJson<T>
where
    T: Serialize,
{
    fn into_response(self) -> Response {
        Json(self.0).into_response()
    }
}

fn is_duplicate_key_error(err: &mongodb::error::Error) -> bool {
    match err.kind.as_ref() {
        ErrorKind::Write(WriteFailure::WriteError(write_err)) => {
            write_err.code == MONGO_DUPLICATE_KEY_CODE
        }
        ErrorKind::InsertMany(insert_many_err) => insert_many_err
            .write_errors
            .as_ref()
            .is_some_and(|errs| errs.iter().any(|we| we.code == MONGO_DUPLICATE_KEY_CODE)),
        ErrorKind::BulkWrite(bulk_err) => bulk_err
            .write_errors
            .values()
            .any(|write_err| write_err.code == MONGO_DUPLICATE_KEY_CODE),
        ErrorKind::Command(cmd_err) => cmd_err.code == MONGO_DUPLICATE_KEY_CODE,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Method, Request};
    use axum::routing::post;
    use axum::Router;
    use serde::Deserialize;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;

    async fn extract_error_response(err: AppError) -> (StatusCode, Value) {
        let response = err.into_response();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body bytes");
        let json: Value = serde_json::from_slice(&bytes).expect("valid error JSON");
        (status, json)
    }

    #[tokio::test]
    async fn client_errors_map_to_expected_status_and_envelope() {
        let cases = [
            (
                AppError::BadRequest("invalid payload".to_string()),
                StatusCode::BAD_REQUEST,
                "BAD_REQUEST",
                "invalid payload",
            ),
            (
                AppError::Unauthorized("missing bearer token".to_string()),
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "missing bearer token",
            ),
            (
                AppError::Forbidden("insufficient clearance".to_string()),
                StatusCode::FORBIDDEN,
                "FORBIDDEN",
                "insufficient clearance",
            ),
            (
                AppError::NotFound("operative not found".to_string()),
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                "operative not found",
            ),
            (
                AppError::Conflict("duplicate callsign".to_string()),
                StatusCode::CONFLICT,
                "CONFLICT",
                "duplicate callsign",
            ),
            (
                AppError::Validation("turn_limit must be positive".to_string()),
                StatusCode::UNPROCESSABLE_ENTITY,
                "VALIDATION_ERROR",
                "turn_limit must be positive",
            ),
            (
                AppError::ServiceUnavailable("Database unavailable".to_string()),
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "Database unavailable",
            ),
        ];

        for (err, expected_status, expected_code, expected_msg) in cases {
            let (status, json) = extract_error_response(err).await;
            assert_eq!(status, expected_status);
            assert_eq!(json["error"]["code"], expected_code);
            assert_eq!(json["error"]["message"], expected_msg);
        }
    }

    #[tokio::test]
    async fn internal_error_redacts_internal_details() {
        let (status, json) =
            extract_error_response(AppError::Internal("secret stack trace".to_string())).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json["error"]["code"], "INTERNAL_ERROR");
        assert_eq!(json["error"]["message"], "An internal server error occurred");
        assert!(!json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("secret stack trace"));
    }

    #[tokio::test]
    async fn database_and_bson_errors_redact_details_and_return_structured_envelope() {
        let db_err = mongodb::error::Error::custom("internal mongo socket detail");
        let (status, json) = extract_error_response(AppError::from(db_err)).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json["error"]["code"], "DATABASE_ERROR");
        assert_eq!(
            json["error"]["message"],
            "An internal database error occurred"
        );

        let ser_err = mongodb::bson::ser::Error::InvalidCString("bad\0key".to_string());
        let (status, json) = extract_error_response(AppError::from(ser_err)).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json["error"]["code"], "SERIALIZATION_ERROR");
        assert_eq!(json["error"]["message"], "Failed to serialize data");

        let de_err: mongodb::bson::de::Error =
            mongodb::bson::from_document::<i32>(mongodb::bson::doc! { "not_an_int": true })
                .unwrap_err();
        let (status, json) = extract_error_response(AppError::from(de_err)).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json["error"]["code"], "DESERIALIZATION_ERROR");
        assert_eq!(json["error"]["message"], "Failed to deserialize data");
    }

    #[derive(Debug, Deserialize, Serialize)]
    struct TestPayload {
        operative_id: String,
        level: u32,
    }

    fn json_test_router() -> Router {
        Router::new().route(
            "/echo",
            post(|AppJson(payload): AppJson<TestPayload>| async move { AppJson(payload) }),
        )
    }

    #[tokio::test]
    async fn app_json_extracts_valid_payload_and_maps_rejections_to_envelope() {
        let valid_req = Request::builder()
            .method(Method::POST)
            .uri("/echo")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"operative_id":"op_1","level":10}"#))
            .unwrap();
        let valid_res = json_test_router().oneshot(valid_req).await.unwrap();
        assert_eq!(valid_res.status(), StatusCode::OK);

        // Missing Content-Type -> 400 BAD_REQUEST
        let no_ct_req = Request::builder()
            .method(Method::POST)
            .uri("/echo")
            .body(Body::from(r#"{"operative_id":"op_1","level":10}"#))
            .unwrap();
        let no_ct_res = json_test_router().oneshot(no_ct_req).await.unwrap();
        assert_eq!(no_ct_res.status(), StatusCode::BAD_REQUEST);
        let no_ct_json: Value =
            serde_json::from_slice(&to_bytes(no_ct_res.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(no_ct_json["error"]["code"], "BAD_REQUEST");

        // Malformed JSON syntax -> 400 BAD_REQUEST
        let syntax_req = Request::builder()
            .method(Method::POST)
            .uri("/echo")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"operative_id": "#))
            .unwrap();
        let syntax_res = json_test_router().oneshot(syntax_req).await.unwrap();
        assert_eq!(syntax_res.status(), StatusCode::BAD_REQUEST);
        let syntax_json: Value =
            serde_json::from_slice(&to_bytes(syntax_res.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(syntax_json["error"]["code"], "BAD_REQUEST");

        // Schema/type mismatch -> 422 VALIDATION_ERROR
        let schema_req = Request::builder()
            .method(Method::POST)
            .uri("/echo")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"operative_id":"op_1","level":"bad"}"#))
            .unwrap();
        let schema_res = json_test_router().oneshot(schema_req).await.unwrap();
        assert_eq!(schema_res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let schema_json: Value =
            serde_json::from_slice(&to_bytes(schema_res.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(schema_json["error"]["code"], "VALIDATION_ERROR");
    }
}
