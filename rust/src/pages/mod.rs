//! The pages, made on the server as plain HTML. They work without JavaScript;
//! assets/seerr.js only adds conveniences.

use axum::Router;
use axum::extract::FromRequestParts;
use axum::http::header::{HOST, LOCATION, ORIGIN, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use maud::Markup;

use crate::auth::Viewer;
use crate::state::AppRef;
use crate::user::User;

pub mod layout;
mod login;
mod pwa;

pub fn router() -> Router<AppRef> {
    let mut router = Router::new()
        .route("/", get(home))
        .route("/login", get(login::page))
        .route("/login/local", post(login::local))
        .route("/login/jellyfin", post(login::jellyfin))
        .route("/login/plex", get(login::plex_start))
        .route("/login/plex/loading", get(login::plex_done))
        .route(
            "/login/quickconnect",
            get(login::quick_connect_page).post(login::quick_connect),
        )
        .route("/logout", post(login::logout))
        .route("/locale", post(login::set_locale))
        .route("/setup", get(setup));
    // Seerr's other pages, until each is moved over
    for path in NOT_YET {
        router = router.route(path, get(not_yet));
    }
    router
}

const NOT_YET: &[&str] = &[
    "/blocklist",
    "/book/{asin}",
    "/books",
    "/collection/{collectionId}",
    "/discover/movies",
    "/discover/movies/genre/{genreId}",
    "/discover/movies/genres",
    "/discover/movies/keyword",
    "/discover/movies/language/{language}",
    "/discover/movies/studio/{studioId}",
    "/discover/movies/upcoming",
    "/discover/trending",
    "/discover/tv",
    "/discover/tv/genre/{genreId}",
    "/discover/tv/genres",
    "/discover/tv/keyword",
    "/discover/tv/language/{language}",
    "/discover/tv/network/{networkId}",
    "/discover/tv/upcoming",
    "/discover/watchlist",
    "/issues",
    "/issues/{issueId}",
    "/movie/{movieId}",
    "/movie/{movieId}/cast",
    "/movie/{movieId}/crew",
    "/movie/{movieId}/recommendations",
    "/movie/{movieId}/similar",
    "/person/{personId}",
    "/profile",
    "/profile/settings",
    "/profile/settings/linked-accounts",
    "/profile/settings/main",
    "/profile/settings/notifications/discord",
    "/profile/settings/notifications/email",
    "/profile/settings/notifications/pushbullet",
    "/profile/settings/notifications/pushover",
    "/profile/settings/notifications/telegram",
    "/profile/settings/notifications/webpush",
    "/profile/settings/password",
    "/profile/settings/permissions",
    "/profile/watchlist",
    "/requests",
    "/requests/books",
    "/resetpassword",
    "/resetpassword/{guid}",
    "/search",
    "/settings",
    "/settings/about",
    "/settings/books",
    "/settings/jellyfin",
    "/settings/jobs",
    "/settings/logs",
    "/settings/main",
    "/settings/metadata",
    "/settings/network",
    "/settings/notifications/discord",
    "/settings/notifications/email",
    "/settings/notifications/gotify",
    "/settings/notifications/ntfy",
    "/settings/notifications/pushbullet",
    "/settings/notifications/pushover",
    "/settings/notifications/slack",
    "/settings/notifications/telegram",
    "/settings/notifications/webhook",
    "/settings/notifications/webpush",
    "/settings/plex",
    "/settings/services",
    "/settings/users",
    "/tv/{tvId}",
    "/tv/{tvId}/cast",
    "/tv/{tvId}/crew",
    "/tv/{tvId}/recommendations",
    "/tv/{tvId}/similar",
    "/users",
    "/users/{userId}",
    "/users/{userId}/requests",
    "/users/{userId}/settings",
    "/users/{userId}/settings/linked-accounts",
    "/users/{userId}/settings/main",
    "/users/{userId}/settings/notifications/discord",
    "/users/{userId}/settings/notifications/email",
    "/users/{userId}/settings/notifications/pushbullet",
    "/users/{userId}/settings/notifications/pushover",
    "/users/{userId}/settings/notifications/telegram",
    "/users/{userId}/settings/notifications/webpush",
    "/users/{userId}/settings/password",
    "/users/{userId}/settings/permissions",
    "/users/{userId}/watchlist",
];

/// What every page needs: the app, who is looking, and where
pub struct Ctx {
    pub app: AppRef,
    pub viewer: Viewer,
    pub path: String,
    pub query: String,
    pub headers: HeaderMap,
    /// The CSRF token for forms, when that protection is on
    pub csrf: Option<String>,
}

impl FromRequestParts<AppRef> for Ctx {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, app: &AppRef) -> Result<Self, Self::Rejection> {
        let viewer = Viewer::from_request_parts(parts, app).await?;
        Ok(Ctx {
            app: app.clone(),
            viewer,
            path: parts.uri.path().to_string(),
            query: parts.uri.query().unwrap_or("").to_string(),
            headers: parts.headers.clone(),
            csrf: parts
                .extensions
                .get::<crate::gate::CsrfToken>()
                .map(|t| t.0.clone()),
        })
    }
}

impl Ctx {
    /// The hidden field every form sends, so CSRF protection lets it through
    pub fn csrf_field(&self) -> maud::Markup {
        maud::html! {
            @if let Some(token) = &self.csrf {
                input type="hidden" name="_csrf" value=(token);
            }
        }
    }

    pub fn lang(&self) -> &str {
        &self.viewer.locale
    }

    pub fn initialized(&self) -> bool {
        self.app.settings.bool("/public/initialized")
    }

    pub fn query_param(&self, name: &str) -> Option<String> {
        form_urlencoded_pairs(&self.query)
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
    }

    /// The signed-in user, or the way to setup or sign-in first
    pub fn guard(&self) -> Result<&User, Response> {
        if !self.initialized() {
            return Err(Redirect::temporary("/setup").into_response());
        }
        match &self.viewer.user {
            Some(user) => Ok(user),
            None => {
                let here = if self.query.is_empty() {
                    self.path.clone()
                } else {
                    format!("{}?{}", self.path, self.query)
                };
                let target = if here == "/" {
                    "/login".to_string()
                } else {
                    format!("/login?next={}", urlencoding::encode(&here))
                };
                Err(Redirect::temporary(&target).into_response())
            }
        }
    }

    /// This server's own address, for links that come back here
    pub fn origin(&self) -> String {
        let configured = self.app.settings.str("/main/applicationUrl");
        if !configured.is_empty() {
            return configured.trim_end_matches('/').to_string();
        }
        let host = self
            .headers
            .get("x-forwarded-host")
            .filter(|_| crate::state::trust_proxy(&self.app))
            .or_else(|| self.headers.get(HOST))
            .and_then(|v| v.to_str().ok())
            .unwrap_or("localhost:5055");
        format!(
            "{}://{host}",
            if self.viewer.secure { "https" } else { "http" }
        )
    }

    /// Whether a form was sent from these pages, not from another site
    pub fn same_origin(&self) -> bool {
        match self.headers.get(ORIGIN).and_then(|v| v.to_str().ok()) {
            None | Some("null") => true,
            Some(origin) => {
                let host = self
                    .headers
                    .get(HOST)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                origin.split("://").nth(1) == Some(host)
                    || self
                        .headers
                        .get("x-forwarded-host")
                        .and_then(|v| v.to_str().ok())
                        .is_some_and(|h| origin.split("://").nth(1) == Some(h))
            }
        }
    }
}

pub fn form_urlencoded_pairs(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let decode = |s: &str| {
                urlencoding::decode(&s.replace('+', " "))
                    .map(|c| c.into_owned())
                    .unwrap_or_default()
            };
            (decode(k), decode(v))
        })
        .collect()
}

/// Only addresses on this server, so a link cannot send people elsewhere
pub fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(n) if n.starts_with('/') && !n.starts_with("//") && !n.starts_with("/\\") => {
            n.to_string()
        }
        _ => "/".to_string(),
    }
}

pub fn html(markup: Markup) -> Response {
    Html(markup.into_string()).into_response()
}

/// A redirect after a form, with cookies to set
pub fn see_other(to: &str, cookies: &[String]) -> Response {
    let mut response = (StatusCode::SEE_OTHER, [(LOCATION, to.to_string())]).into_response();
    for cookie in cookies {
        if let Ok(v) = HeaderValue::from_str(cookie) {
            response.headers_mut().append(SET_COOKIE, v);
        }
    }
    response
}

async fn home(ctx: Ctx) -> Response {
    not_yet(ctx).await
}

async fn not_yet(ctx: Ctx) -> Response {
    if let Err(redirect) = ctx.guard() {
        return redirect;
    }
    html(layout::not_yet(&ctx))
}

async fn setup(ctx: Ctx) -> Response {
    if ctx.initialized() {
        return Redirect::temporary("/").into_response();
    }
    html(layout::not_yet(&ctx))
}
