//! Who is asking: a signed-in person, an app with the API key, or nobody.

use std::convert::Infallible;
use std::net::SocketAddr;

use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::ApiError;
use crate::permissions::{self, Check, Permission};
use crate::session;
use crate::state::AppRef;
use crate::user::User;

#[derive(Clone, Default)]
pub struct Viewer {
    pub user: Option<User>,
    /// The session id, when signed in with a cookie
    pub session: Option<String>,
    /// Whether a session cookie or API key was sent at all
    pub sent_credentials: bool,
    pub locale: String,
    pub secure: bool,
    pub ip: String,
    /// The address asked for, for Seerr's "cookie required" answer
    pub path: String,
}

impl Viewer {
    /// The signed-in user, if they have the permissions; as Seerr's isAuthenticated
    pub fn require(
        &self,
        path: &str,
        list: &[Permission],
        check: Check,
    ) -> Result<&User, ApiError> {
        match &self.user {
            Some(user) if permissions::has(list, user.permissions, check) => Ok(user),
            None if !self.sent_credentials => Err(ApiError::no_session(path)),
            _ => Err(ApiError::forbidden()),
        }
    }

    pub fn signed_in(&self, path: &str) -> Result<&User, ApiError> {
        self.require(path, &[Permission::None], Check::And)
    }

    /// The signed-in user (Seerr's isAuthenticated())
    pub fn user(&self) -> Result<&User, ApiError> {
        self.require(&self.path, &[Permission::None], Check::And)
    }

    /// The signed-in user with this permission
    pub fn needs(&self, permission: Permission) -> Result<&User, ApiError> {
        self.require(&self.path, &[permission], Check::And)
    }

    /// The signed-in user with any of these permissions
    pub fn needs_any(&self, list: &[Permission]) -> Result<&User, ApiError> {
        self.require(&self.path, list, Check::Or)
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Viewer {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(parts
            .extensions
            .get::<Viewer>()
            .cloned()
            .unwrap_or_default())
    }
}

pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

/// Finds out who is asking before any route runs, and keeps their session going
pub async fn resolve(State(app): State<AppRef>, mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    let trust_proxy = app.settings.bool("/network/trustProxy");
    let strict = app.settings.bool("/network/csrfProtection");
    let secure = trust_proxy
        && headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(',').next().map(str::trim) == Some("https"));
    let direct_ip = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_string())
        .unwrap_or_default();
    let ip = if trust_proxy {
        headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .map(|v| v.trim().to_string())
            .unwrap_or(direct_ip)
    } else {
        direct_ip
    };

    let mut viewer = Viewer {
        secure,
        ip,
        path: request.uri().path().to_string(),
        ..Default::default()
    };
    let mut renewed = None;

    let api_key = app.settings.str("/main/apiKey");
    if let Some(key) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        viewer.sent_credentials = true;
        if !api_key.is_empty() && key == api_key {
            // Seerr acts as the first admin, or as the user named in X-API-User
            let id = headers
                .get("x-api-user")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok())
                .unwrap_or(1);
            viewer.user = User::find(&app.db, id).await.ok().flatten();
        }
    } else if let Some(value) = cookie(headers, session::COOKIE) {
        viewer.sent_credentials = true;
        let secret = app.settings.str("/sessionSecret");
        if let Some(id) = session::unsign(&secret, &value)
            && let Some(user_id) = session::user_id(&app.db, &id).await
        {
            viewer.user = User::find(&app.db, user_id).await.ok().flatten();
            if viewer.user.is_some() {
                if session::touch(&app.db, &id, user_id, secure, strict).await {
                    renewed = Some(session::set_cookie(&secret, &id, secure, strict));
                }
                viewer.session = Some(id);
            }
        }
    }

    viewer.locale = viewer
        .user
        .as_ref()
        .and_then(|u| u.locale().map(str::to_string))
        .or_else(|| cookie(request.headers(), "locale").filter(|l| crate::i18n::is_locale(l)))
        .unwrap_or_else(|| app.settings.locale());
    if !crate::i18n::is_locale(&viewer.locale) {
        viewer.locale = "en".into();
    }

    request.extensions_mut().insert(viewer);
    let mut response = next.run(request).await;
    if let Some(cookie) = renewed
        && !response.headers().contains_key(SET_COOKIE)
        && let Ok(value) = HeaderValue::from_str(&cookie)
    {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}
