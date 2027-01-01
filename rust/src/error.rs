//! Errors sent back to apps, in the same shapes Seerr uses.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

#[derive(Debug)]
pub enum ApiError {
    /// `{ "message": ... }`, from Seerr's error handler
    Message(StatusCode, String),
    /// `{ "error": ... }`, as some of Seerr's routes send directly
    Error(StatusCode, String),
    /// Anything else, as it should be sent
    Body(StatusCode, Value),
}

impl ApiError {
    pub fn message(status: u16, message: impl Into<String>) -> Self {
        ApiError::Message(code(status), message.into())
    }

    pub fn error(status: u16, message: impl Into<String>) -> Self {
        ApiError::Error(code(status), message.into())
    }

    /// Seerr's answer when someone may not do something
    pub fn forbidden() -> Self {
        ApiError::Body(
            StatusCode::FORBIDDEN,
            json!({ "status": 403, "error": "You do not have permission to access this endpoint" }),
        )
    }

    /// What Seerr's API check answers when neither a session nor an API key is sent
    pub fn no_session(path: &str) -> Self {
        ApiError::Body(
            StatusCode::UNAUTHORIZED,
            json!({
                "message": "cookie 'connect.sid' required",
                "errors": [{ "path": path, "message": "cookie 'connect.sid' required" }],
            }),
        )
    }

    /// A missing part of a request, as Seerr's API check words it
    pub fn required(location: &str, property: &str) -> Self {
        ApiError::Body(
            StatusCode::BAD_REQUEST,
            json!({
                "message": format!("request/{location} must have required property '{property}'"),
                "errors": [{
                    "path": format!("/{location}/{property}"),
                    "message": format!("must have required property '{property}'"),
                    "errorCode": "required.openapi.validation",
                }],
            }),
        )
    }
}

fn code(status: u16) -> StatusCode {
    StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::Message(s, m) => (s, Json(json!({ "message": m }))).into_response(),
            ApiError::Error(s, m) => (s, Json(json!({ "error": m }))).into_response(),
            ApiError::Body(s, b) => (s, Json(b)).into_response(),
        }
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!(error = %e, "Something went wrong");
        ApiError::message(500, "Something went wrong.")
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        anyhow::Error::from(e).into()
    }
}

pub type ApiResult<T = Response> = Result<T, ApiError>;
