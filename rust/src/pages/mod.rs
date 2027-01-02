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

mod actions;
pub mod badges;
mod blocklist;
mod books;
pub mod browse;
pub mod cards;
mod companies;
mod customize;
pub mod discover;
pub mod forms;
mod issues;
pub mod layout;
mod login;
mod manage;
mod person;
mod profile;
mod pwa;
mod request_dialog;
mod requests;
mod settings_media;
mod settings_notify;
mod settings_pages;
mod settings_services;
mod settings_system;
mod setup;
mod titles;
mod users;
pub mod widgets;

pub fn router() -> Router<AppRef> {
    Router::new()
        .route("/", get(discover::home))
        .route("/actions/{name}", post(actions::action))
        .route("/discover/movies", get(browse::movies))
        .route("/discover/tv", get(browse::tv))
        .route("/discover/trending", get(browse::trending))
        .route("/discover/movies/upcoming", get(browse::upcoming_movies))
        .route("/discover/tv/upcoming", get(browse::upcoming_tv))
        .route("/discover/movies/genre/{id}", get(browse::movie_genre))
        .route("/discover/tv/genre/{id}", get(browse::tv_genre))
        .route("/discover/movies/genres", get(browse::movie_genres))
        .route("/discover/tv/genres", get(browse::tv_genres))
        .route(
            "/discover/movies/language/{code}",
            get(browse::movie_language),
        )
        .route("/discover/tv/language/{code}", get(browse::tv_language))
        .route("/discover/movies/studio/{id}", get(browse::studio))
        .route("/discover/tv/network/{id}", get(browse::network))
        .route("/discover/movies/keyword", get(browse::movie_keyword))
        .route("/discover/tv/keyword", get(browse::tv_keyword))
        .route("/discover/watchlist", get(browse::my_watchlist))
        .route("/profile/watchlist", get(browse::profile_watchlist))
        .route("/users/{id}/watchlist", get(browse::user_watchlist))
        .route("/search", get(browse::search))
        .route("/movie/{id}", get(titles::movie))
        .route("/tv/{id}", get(titles::tv))
        .route("/tv/{id}/season/{number}", get(titles::season))
        .route("/person/{id}", get(person::person))
        .route("/blocklist", get(blocklist::page))
        .route("/requests", get(requests::all))
        .route("/users", get(users::list))
        .route(
            "/discover/customize",
            get(customize::page).post(customize::post),
        )
        .route("/books", get(books::search))
        .route("/book/{asin}", get(books::details))
        .route("/requests/books", get(books::requests))
        .route("/settings/logs", get(settings_system::logs))
        .route(
            "/settings/books",
            get(settings_pages::books).post(settings_pages::books_post),
        )
        .route(
            "/settings/services",
            get(settings_services::services).post(settings_services::services_post),
        )
        .route(
            "/settings/services/rule",
            get(settings_services::rule_new).post(settings_services::rule_new_post),
        )
        .route(
            "/settings/services/rule/{id}",
            get(settings_services::rule_edit).post(settings_services::rule_edit_post),
        )
        .route(
            "/settings/services/listenarr",
            get(settings_services::listenarr).post(settings_services::listenarr_post),
        )
        .route(
            "/settings/services/listenarr/delete",
            get(settings_services::listenarr_delete).post(settings_services::listenarr_delete_post),
        )
        .route(
            "/settings/services/{kind}",
            get(settings_services::arr_new).post(settings_services::arr_new_post),
        )
        .route(
            "/settings/services/{kind}/{id}",
            get(settings_services::arr_edit).post(settings_services::arr_edit_post),
        )
        .route(
            "/settings/services/{kind}/{id}/delete",
            get(settings_services::arr_delete).post(settings_services::arr_delete_post),
        )
        .route(
            "/settings/plex",
            get(settings_media::plex).post(settings_media::plex_form),
        )
        .route(
            "/settings/jellyfin",
            get(settings_media::jellyfin).post(settings_media::jellyfin_form),
        )
        .route(
            "/settings/jobs",
            get(settings_system::jobs).post(settings_system::jobs_post),
        )
        .route("/settings/about", get(settings_system::about))
        .route(
            "/settings",
            get(settings_pages::main).post(settings_pages::main_post),
        )
        .route(
            "/settings/main",
            get(settings_pages::main).post(settings_pages::main_post),
        )
        .route(
            "/settings/users",
            get(settings_pages::users).post(settings_pages::users_post),
        )
        .route(
            "/settings/network",
            get(settings_pages::network).post(settings_pages::network_post),
        )
        .route(
            "/settings/notifications/{agent}",
            get(settings_notify::agent).post(settings_notify::agent_post),
        )
        .route(
            "/settings/metadata",
            get(settings_pages::metadata).post(settings_pages::metadata_post),
        )
        .route("/profile", get(profile::my_profile))
        .route("/users/{id}", get(profile::user_profile))
        .route(
            "/profile/settings",
            get(profile::my_general).post(profile::my_general_post),
        )
        .route(
            "/profile/settings/main",
            get(profile::my_general).post(profile::my_general_post),
        )
        .route(
            "/users/{id}/settings",
            get(profile::user_general).post(profile::user_general_post),
        )
        .route(
            "/users/{id}/settings/main",
            get(profile::user_general).post(profile::user_general_post),
        )
        .route(
            "/profile/settings/password",
            get(profile::my_password).post(profile::my_password_post),
        )
        .route(
            "/users/{id}/settings/password",
            get(profile::user_password).post(profile::user_password_post),
        )
        .route(
            "/profile/settings/permissions",
            get(profile::my_permissions).post(profile::my_permissions_post),
        )
        .route(
            "/users/{id}/settings/permissions",
            get(profile::user_permissions).post(profile::user_permissions_post),
        )
        .route("/profile/settings/linked-accounts", get(profile::my_linked))
        .route(
            "/users/{id}/settings/linked-accounts",
            get(profile::user_linked),
        )
        .route(
            "/profile/settings/linked-accounts/jellyfin",
            get(profile::my_link_jellyfin).post(profile::my_link_jellyfin_post),
        )
        .route(
            "/profile/settings/linked-accounts/quickconnect",
            get(profile::my_quick_connect).post(profile::my_quick_connect_post),
        )
        .route(
            "/profile/settings/linked-accounts/plex",
            get(profile::my_link_plex),
        )
        .route(
            "/profile/settings/linked-accounts/plex/done",
            get(profile::my_link_plex_done),
        )
        .route(
            "/profile/settings/notifications/{agent}",
            get(profile::my_notifications).post(profile::my_notifications_post),
        )
        .route(
            "/users/{id}/settings/notifications/{agent}",
            get(profile::user_notifications).post(profile::user_notifications_post),
        )
        .route(
            "/users/create",
            get(users::create_get).post(users::create_post),
        )
        .route(
            "/users/import",
            get(users::import_get).post(users::import_post),
        )
        .route(
            "/users/bulk-edit",
            get(users::bulk_get).post(users::bulk_post),
        )
        .route(
            "/users/{id}/delete",
            get(users::delete_get).post(users::delete_post),
        )
        .route("/issues", get(issues::list))
        .route("/issues/{id}", get(issues::details))
        .route(
            "/issues/{id}/delete",
            get(issues::delete_issue).post(issues::delete_issue_post),
        )
        .route(
            "/issues/{id}/comment/{comment}/delete",
            get(issues::delete_comment).post(issues::delete_comment_post),
        )
        .route("/users/{id}/requests", get(requests::of_user))
        .route("/go", get(go))
        .route("/movie/{id}/blocklist", get(manage::movie_blocklist))
        .route("/tv/{id}/blocklist", get(manage::tv_blocklist))
        .route(
            "/collection/{id}/blocklist",
            get(manage::collection_blocklist),
        )
        .route(
            "/movie/{id}/issue",
            get(manage::movie_issue).post(manage::movie_issue_post),
        )
        .route(
            "/tv/{id}/issue",
            get(manage::tv_issue).post(manage::tv_issue_post),
        )
        .route("/movie/{id}/manage", get(manage::movie_manage))
        .route("/tv/{id}/manage", get(manage::tv_manage))
        .route(
            "/movie/{id}/request",
            get(request_dialog::movie_get).post(request_dialog::movie_post),
        )
        .route(
            "/tv/{id}/request",
            get(request_dialog::tv_get).post(request_dialog::tv_post),
        )
        .route(
            "/collection/{id}/request",
            get(request_dialog::collection_get).post(request_dialog::collection_post),
        )
        .route("/collection/{id}", get(person::collection))
        .route("/movie/{id}/cast", get(titles::movie_cast))
        .route("/movie/{id}/crew", get(titles::movie_crew))
        .route(
            "/movie/{id}/recommendations",
            get(titles::movie_recommendations),
        )
        .route("/movie/{id}/similar", get(titles::movie_similar))
        .route("/tv/{id}/cast", get(titles::tv_cast))
        .route("/tv/{id}/crew", get(titles::tv_crew))
        .route("/tv/{id}/recommendations", get(titles::tv_recommendations))
        .route("/tv/{id}/similar", get(titles::tv_similar))
        .route("/login", get(login::page))
        .route(
            "/add-email",
            get(login::add_email).post(login::add_email_post),
        )
        .route(
            "/resetpassword",
            get(login::reset_request).post(login::reset_request_post),
        )
        .route(
            "/resetpassword/{guid}",
            get(login::reset_password).post(login::reset_password_post),
        )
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
        .route("/setup", get(setup::page).post(setup::post))
        .route("/setup/media", post(setup::media))
        .route("/setup/audiobookshelf", post(setup::audiobookshelf))
}

/// Where the lists of sections send their choice when there is no script
async fn go(ctx: Ctx) -> Response {
    let to = safe_next(ctx.query_param("to").as_deref());
    see_other(&to, &[])
}

/// The whole app, for pages that ask the API as Seerr's own pages do
pub static APP_ROUTER: std::sync::OnceLock<Router> = std::sync::OnceLock::new();

/// Marks a request a page makes to the API from inside the program
#[derive(Clone, Copy, Debug)]
pub struct Internal;

/// A message shown once on the next page, as Seerr's toasts
#[derive(Clone, Debug)]
pub struct Flash {
    /// success, error, info or warning
    pub appearance: String,
    pub message: String,
    /// More toasts shown with it, as Seerr shows two after an import
    pub more: Vec<(String, String)>,
}

const FLASH_COOKIE: &str = "seerr-flash";

/// The cookie that carries a message to the next page
pub fn flash_cookie(appearance: &str, message: &str) -> String {
    use base64::Engine;
    let value = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(serde_json::json!({ "a": appearance, "m": message }).to_string());
    format!("{FLASH_COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age=60")
}

/// Several toasts at once
pub fn flash_cookies(list: &[(&str, &str)]) -> String {
    use base64::Engine;
    let Some((a, m)) = list.first() else {
        return String::new();
    };
    let more: Vec<serde_json::Value> = list[1..]
        .iter()
        .map(|(a, m)| serde_json::json!([a, m]))
        .collect();
    let value = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(serde_json::json!({ "a": a, "m": m, "more": more }).to_string());
    format!("{FLASH_COOKIE}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age=60")
}

fn read_flash(headers: &HeaderMap) -> Option<Flash> {
    use base64::Engine;
    let raw = crate::auth::cookie(headers, FLASH_COOKIE)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(raw)
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(Flash {
        appearance: v["a"].as_str()?.to_string(),
        message: v["m"].as_str()?.to_string(),
        more: v["more"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string())))
            .collect(),
    })
}

/// What every page needs: the app, who is looking, and where
pub struct Ctx {
    pub app: AppRef,
    pub viewer: Viewer,
    pub path: String,
    pub query: String,
    pub headers: HeaderMap,
    /// The CSRF token for forms, when that protection is on
    pub csrf: Option<String>,
    /// A message from the last action, shown once
    pub flash: Option<Flash>,
    peer: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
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
            flash: read_flash(&parts.headers),
            peer: parts
                .extensions
                .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
                .cloned(),
        })
    }
}

impl Ctx {
    /// Asks the API, signed in as the person looking at the page
    pub async fn api(
        &self,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> (u16, serde_json::Value) {
        use tower::ServiceExt;
        let router = APP_ROUTER
            .get()
            .cloned()
            .unwrap_or_else(|| crate::router(self.app.clone()));
        let mut request = axum::http::Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        for name in [
            axum::http::header::COOKIE.as_str(),
            "x-api-key",
            "x-api-user",
            "accept-language",
            "x-forwarded-for",
            "x-forwarded-proto",
            "x-forwarded-host",
            "host",
        ] {
            if let Some(v) = self.headers.get(name) {
                request = request.header(name, v);
            }
        }
        let body = match body {
            Some(b) => {
                let text = b.to_string();
                request = request
                    .header("content-type", "application/json")
                    .header("content-length", text.len());
                axum::body::Body::from(text)
            }
            None => axum::body::Body::empty(),
        };
        let mut request = match request.body(body) {
            Ok(r) => r,
            Err(_) => return (500, serde_json::Value::Null),
        };
        request.extensions_mut().insert(Internal);
        if let Some(peer) = self.peer {
            request.extensions_mut().insert(peer);
        }
        let Ok(response) = router.oneshot(request).await;
        let status = response.status().as_u16();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap_or_default();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    /// GET from the API: the answer when it worked
    pub async fn get(&self, path: &str) -> Option<serde_json::Value> {
        match self.api("GET", path, None).await {
            (200..=299, v) => Some(v),
            _ => None,
        }
    }

    /// A TMDB picture, through the image cache when that is on (CachedImage)
    /// Like get, with an address it keeps, for asking several at once
    pub async fn fetch(&self, path: String) -> Option<serde_json::Value> {
        self.get(&path).await
    }

    pub fn tmdb_image(&self, size: &str, path: &str) -> String {
        let url = format!("https://image.tmdb.org/t/p/{size}{path}");
        if self.app.settings.bool("/main/cacheImages") {
            url.replacen("https://image.tmdb.org/", "/imageproxy/tmdb/", 1)
        } else {
            url
        }
    }

    /// This page's address, to come back to after an action
    pub fn here(&self) -> String {
        if self.query.is_empty() {
            self.path.clone()
        } else {
            format!("{}?{}", self.path, self.query)
        }
    }

    /// The page, with its Set-Cookie to forget a message once it is shown
    pub fn render(&self, markup: Markup) -> Response {
        let mut response = html(markup);
        if self.flash.is_some()
            && let Ok(v) = HeaderValue::from_str(&format!(
                "{FLASH_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"
            ))
        {
            response.headers_mut().append(SET_COOKIE, v);
        }
        response
    }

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

    /// useRouteGuard: signed in, and with one of these permissions, or off to
    /// the Discover page
    pub fn guard_any(&self, list: &[crate::permissions::Permission]) -> Result<&User, Response> {
        let user = self.guard()?;
        if user.has_any(list) {
            Ok(user)
        } else {
            Err(Redirect::temporary("/").into_response())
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
