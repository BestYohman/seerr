//! Seerr's API under /api/v1, with the same addresses and answers, so apps made
//! for Seerr keep working.

use axum::Router;
use axum::routing::{get, post};
use serde_json::Value;

use crate::state::AppRef;

pub mod auth;
mod status;

pub use status::root;

pub fn router() -> Router<AppRef> {
    Router::new()
        .route("/", get(status::root))
        .route("/status", get(status::status))
        .route("/status/appdata", get(status::appdata))
        .route("/settings/public", get(status::public_settings))
        .route("/auth/me", get(auth::me))
        .route("/auth/local", post(auth::local))
        .route("/auth/jellyfin", post(auth::jellyfin))
        .route(
            "/auth/jellyfin/quickconnect/initiate",
            post(auth::quick_connect_initiate),
        )
        .route(
            "/auth/jellyfin/quickconnect/check",
            get(auth::quick_connect_check),
        )
        .route(
            "/auth/jellyfin/quickconnect/authenticate",
            post(auth::quick_connect_authenticate),
        )
        .route("/auth/plex", post(auth::plex))
        .route("/auth/logout", post(auth::logout))
}

/// A JSON body that may be missing or not JSON at all, as Express accepts it
pub struct Body(pub Value);

impl<S: Send + Sync> axum::extract::FromRequest<S> for Body {
    type Rejection = std::convert::Infallible;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = axum::body::Bytes::from_request(req, state)
            .await
            .unwrap_or_default();
        Ok(Body(serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }
}

impl Body {
    pub fn str(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(Value::as_str).map(str::to_string)
    }
}
