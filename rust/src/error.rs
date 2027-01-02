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
    /// Express's own plain error page, for the few routes where Seerr passes
    /// an error Express cannot send (a status written as text, such as '404')
    ExpressPage,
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

    /// An address the API does not have, as Seerr's API check answers it
    pub fn no_such_path(path: &str) -> Self {
        ApiError::Body(
            StatusCode::NOT_FOUND,
            json!({ "message": "not found", "errors": [{ "path": path, "message": "not found" }] }),
        )
    }

    /// A method an address does not take, as Seerr's API check answers it
    pub fn wrong_method(method: &str, path: &str) -> Self {
        let message = format!("{method} method not allowed");
        ApiError::Body(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "message": message, "errors": [{ "path": path, "message": message }] }),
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
            ApiError::ExpressPage => (
                StatusCode::INTERNAL_SERVER_ERROR,
                [
                    ("content-security-policy", "default-src 'none'"),
                    ("x-content-type-options", "nosniff"),
                    ("content-type", "text/html; charset=utf-8"),
                ],
                "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>Internal Server Error</pre>\n</body>\n</html>\n",
            )
                .into_response(),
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
        anyhow::Error::from(crate::db::DbError(e)).into()
    }
}

impl From<crate::db::DbError> for ApiError {
    fn from(e: crate::db::DbError) -> Self {
        anyhow::Error::from(e).into()
    }
}

pub type ApiResult<T = Response> = Result<T, ApiError>;

/// TypeORM's EntityNotFoundError message: the criteria as JSON.stringify(c, null, 4)
pub fn entity_not_found(kind: &str, criteria: &Value) -> String {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
    let _ = serde::Serialize::serialize(criteria, &mut ser);
    format!(
        "Could not find any entity of type \"{kind}\" matching: {}",
        String::from_utf8_lossy(&out)
    )
}
