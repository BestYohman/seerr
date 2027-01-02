//! Seerr's API under /api/v1, with the same addresses and answers, so apps made
//! for Seerr keep working.

use axum::Router;
use axum::routing::{delete, get, post};
use serde_json::Value;

use crate::state::AppRef;

pub mod auth;
mod blocklist;
mod books;
pub mod common;
mod discover;
mod extras;
mod issues;
mod media;
mod misc;
pub mod requests;
mod settings;
mod status;
mod titles;
pub mod users;
mod zod;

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
        .route("/auth/reset-password", post(auth::reset_password))
        .route(
            "/auth/reset-password/{guid}",
            post(auth::reset_password_confirm),
        )
        // Small lookups
        .route("/settings/discover", get(misc::discover_sliders))
        .route(
            "/settings/notifications/pushover/sounds",
            get(misc::pushover_sounds),
        )
        .route("/regions", get(misc::regions))
        .route("/languages", get(misc::languages))
        .route("/studio/{id}", get(misc::studio))
        .route("/network/{id}", get(misc::network))
        .route("/genres/movie", get(misc::movie_genres))
        .route("/genres/tv", get(misc::tv_genres))
        .route("/backdrops", get(misc::backdrops))
        .route("/keyword/{id}", get(misc::keyword))
        .route("/watchproviders/regions", get(misc::watch_provider_regions))
        .route("/watchproviders/movies", get(misc::movie_watch_providers))
        .route("/watchproviders/tv", get(misc::tv_watch_providers))
        .route("/certifications/movie", get(misc::movie_certifications))
        .route("/certifications/tv", get(misc::tv_certifications))
        // Discover
        .route("/discover/movies", get(discover::discover_movies))
        .route(
            "/discover/movies/language/{language}",
            get(discover::movies_by_language),
        )
        .route(
            "/discover/movies/genre/{id}",
            get(discover::movies_by_genre),
        )
        .route(
            "/discover/movies/studio/{id}",
            get(discover::movies_by_studio),
        )
        .route("/discover/movies/upcoming", get(discover::upcoming_movies))
        .route("/discover/tv", get(discover::discover_tv))
        .route(
            "/discover/tv/language/{language}",
            get(discover::tv_by_language),
        )
        .route("/discover/tv/genre/{id}", get(discover::tv_by_genre))
        .route("/discover/tv/network/{id}", get(discover::tv_by_network))
        .route("/discover/tv/upcoming", get(discover::upcoming_tv))
        .route("/discover/trending", get(discover::trending))
        .route(
            "/discover/keyword/{id}/movies",
            get(discover::movies_by_keyword),
        )
        .route(
            "/discover/genreslider/movie",
            get(discover::genre_slider_movie),
        )
        .route("/discover/genreslider/tv", get(discover::genre_slider_tv))
        .route("/discover/watchlist", get(discover::watchlist))
        // Titles
        .route("/movie/{id}", get(titles::movie))
        .route(
            "/movie/{id}/recommendations",
            get(titles::movie_recommendations),
        )
        .route("/movie/{id}/similar", get(titles::movie_similar))
        .route("/movie/{id}/ratings", get(titles::movie_ratings))
        .route(
            "/movie/{id}/ratingscombined",
            get(titles::movie_ratings_combined),
        )
        .route("/tv/{id}", get(titles::tv))
        .route("/tv/{id}/season/{season}", get(titles::tv_season))
        .route("/tv/{id}/recommendations", get(titles::tv_recommendations))
        .route("/tv/{id}/similar", get(titles::tv_similar))
        .route("/tv/{id}/ratings", get(titles::tv_ratings))
        .route("/person/{id}", get(titles::person))
        .route("/person/{id}/combined_credits", get(titles::person_credits))
        .route("/collection/{id}", get(titles::collection))
        .route("/search", get(titles::search))
        .route("/search/keyword", get(titles::search_keyword))
        .route("/search/company", get(titles::search_company))
        // Media
        .route("/media", get(media::list))
        .route("/media/{id}", delete(media::remove))
        .route("/media/{id}/file", delete(media::remove_file))
        .route("/media/{id}/watch_data", get(media::watch_data))
        .route("/media/{id}/{status}", post(media::set_status))
        // Requests
        .route("/request", get(requests::list).post(requests::create))
        .route("/request/count", get(requests::counts))
        .route(
            "/request/{id}",
            get(requests::get_one)
                .put(requests::update)
                .delete(requests::remove),
        )
        .route("/request/{id}/retry", post(requests::retry))
        .route("/request/{id}/{status}", post(requests::set_status))
        // Issues
        .route("/issue", get(issues::list).post(issues::create))
        .route("/issue/count", get(issues::counts))
        .route("/issue/{id}", get(issues::get_one).delete(issues::remove))
        .route("/issue/{id}/comment", post(issues::comment))
        .route("/issue/{id}/{status}", post(issues::set_status))
        .route(
            "/issueComment/{id}",
            get(issues::get_comment)
                .put(issues::edit_comment)
                .delete(issues::remove_comment),
        )
        // Blocklist, and its old name with deprecation headers
        .merge(blocklist_routes("/blocklist"))
        .merge(blocklist_routes("/blacklist").layer(axum::middleware::map_response(deprecated)))
        // Watchlist, override rules, services
        .route("/watchlist", post(extras::add_to_watchlist))
        .route("/watchlist/{id}", delete(extras::remove_from_watchlist))
        .route(
            "/overrideRule",
            get(extras::list_rules).post(extras::create_rule),
        )
        .route(
            "/overrideRule/advancedRequest",
            post(extras::advanced_request),
        )
        .route(
            "/overrideRule/{id}",
            axum::routing::put(extras::update_rule).delete(extras::delete_rule),
        )
        .route("/service/radarr", get(extras::radarr_servers))
        .route("/service/radarr/{id}", get(extras::radarr_server))
        .route("/service/sonarr", get(extras::sonarr_servers))
        .route("/service/sonarr/{id}", get(extras::sonarr_server))
        .route("/service/sonarr/lookup/{id}", get(extras::sonarr_lookup))
        // Settings
        .route(
            "/settings/main",
            get(settings::get_main).post(settings::post_main),
        )
        .route("/settings/main/regenerate", post(settings::regenerate))
        .route(
            "/settings/network",
            get(settings::get_network).post(settings::post_network),
        )
        .route(
            "/settings/plex",
            get(settings::get_plex).post(settings::post_plex),
        )
        .route(
            "/settings/plex/devices/servers",
            get(settings::plex_servers),
        )
        .route("/settings/plex/library", get(settings::plex_libraries))
        .route(
            "/settings/plex/library/sync",
            post(settings::sync_plex_libraries),
        )
        .route(
            "/settings/plex/library/{id}",
            axum::routing::put(settings::put_plex_library),
        )
        .route(
            "/settings/plex/sync",
            get(settings::get_plex_sync).post(settings::post_plex_sync),
        )
        .route("/settings/plex/users", get(settings::plex_users))
        .route(
            "/settings/jellyfin",
            get(settings::get_jellyfin).post(settings::post_jellyfin),
        )
        .route(
            "/settings/jellyfin/library",
            get(settings::jellyfin_libraries),
        )
        .route(
            "/settings/jellyfin/library/sync",
            post(settings::sync_jellyfin_libraries),
        )
        .route(
            "/settings/jellyfin/library/{id}",
            axum::routing::put(settings::put_jellyfin_library),
        )
        .route("/settings/jellyfin/users", get(settings::jellyfin_users))
        .route(
            "/settings/jellyfin/sync",
            get(settings::get_jellyfin_sync).post(settings::post_jellyfin_sync),
        )
        .route(
            "/settings/tautulli",
            get(settings::get_tautulli).post(settings::post_tautulli),
        )
        .route("/settings/logs", get(settings::logs))
        .route("/settings/jobs", get(settings::list_jobs))
        .route("/settings/jobs/{id}/run", post(settings::run_job))
        .route("/settings/jobs/{id}/cancel", post(settings::cancel_job))
        .route("/settings/jobs/{id}/schedule", post(settings::schedule_job))
        .route("/settings/cache", get(settings::caches))
        .route(
            "/settings/cache/dns/{entry}/flush",
            post(settings::flush_dns),
        )
        .route("/settings/cache/{id}/flush", post(settings::flush_cache))
        .route("/settings/initialize", post(settings::initialize))
        .route("/settings/about", get(settings::about))
        .route(
            "/settings/radarr",
            get(settings::list_radarr).post(settings::create_radarr),
        )
        .route("/settings/radarr/test", post(settings::test_radarr))
        .route(
            "/settings/radarr/{id}",
            axum::routing::put(settings::update_radarr).delete(settings::delete_radarr),
        )
        .route(
            "/settings/radarr/{id}/profiles",
            get(settings::radarr_profiles),
        )
        .route(
            "/settings/sonarr",
            get(settings::list_sonarr).post(settings::create_sonarr),
        )
        .route("/settings/sonarr/test", post(settings::test_sonarr))
        .route(
            "/settings/sonarr/{id}",
            axum::routing::put(settings::update_sonarr).delete(settings::delete_sonarr),
        )
        .route(
            "/settings/notifications/{agent}",
            get(settings::get_agent).post(settings::post_agent),
        )
        .route(
            "/settings/notifications/{agent}/test",
            post(settings::test_agent),
        )
        .route(
            "/settings/books",
            get(settings::get_books).post(settings::post_books),
        )
        .route(
            "/settings/books/listenarr/test",
            post(settings::test_listenarr),
        )
        .route(
            "/settings/books/audiobookshelf/test",
            post(settings::test_audiobookshelf),
        )
        .route("/settings/discover", post(settings::save_sliders))
        .route("/settings/discover/add", post(settings::add_slider))
        .route("/settings/discover/reset", get(settings::reset_sliders))
        .route(
            "/settings/discover/{id}",
            axum::routing::put(settings::update_slider).delete(settings::delete_slider),
        )
        .route(
            "/settings/metadatas",
            get(settings::get_metadata).put(settings::put_metadata),
        )
        .route("/settings/metadatas/test", post(settings::test_metadata))
        // Audiobooks
        .route("/book/search", get(books::search))
        .route("/book/series/{asin}", get(books::series))
        .route("/book/quota", get(books::quota))
        .route("/book/request", get(books::list).post(books::create))
        .route("/book/request/count", get(books::counts))
        .route("/book/request/{id}", delete(books::remove))
        .route("/book/request/{id}/approve", post(books::approve))
        .route("/book/request/{id}/decline", post(books::decline))
        .route("/book/{asin}", get(books::details))
        // Users
        .route(
            "/user",
            get(users::list)
                .post(users::create)
                .put(users::bulk_permissions),
        )
        .route("/user/registerPushSubscription", post(users::register_push))
        .route("/user/import-from-plex", post(users::import_from_plex))
        .route(
            "/user/import-from-jellyfin",
            post(users::import_from_jellyfin),
        )
        .route("/user/jellyfin/{id}", get(users::by_jellyfin_id))
        .route(
            "/user/{id}",
            get(users::get_user)
                .put(users::update_user)
                .delete(users::delete_user),
        )
        .route(
            "/user/{id}/pushSubscriptions",
            get(users::push_subscriptions),
        )
        .route(
            "/user/{id}/pushSubscription/{endpoint}",
            get(users::push_subscription).delete(users::delete_push_subscription),
        )
        .route("/user/{id}/requests", get(users::user_requests))
        .route("/user/{id}/quota", get(users::user_quota))
        .route("/user/{id}/watch_data", get(users::user_watch_data))
        .route("/user/{id}/watchlist", get(users::user_watchlist))
        .route(
            "/user/{id}/settings/main",
            get(users::get_main).post(users::post_main),
        )
        .route(
            "/user/{id}/settings/password",
            get(users::get_password).post(users::post_password),
        )
        .route(
            "/user/{id}/settings/linked-accounts/plex",
            post(users::link_plex).delete(users::unlink_plex),
        )
        .route(
            "/user/{id}/settings/linked-accounts/jellyfin",
            post(users::link_jellyfin).delete(users::unlink_jellyfin),
        )
        .route(
            "/user/{id}/settings/linked-accounts/jellyfin/quickconnect",
            post(users::link_quick_connect),
        )
        .route(
            "/user/{id}/settings/notifications",
            get(users::get_notifications).post(users::post_notifications),
        )
        .route(
            "/user/{id}/settings/notifications/pushover/sounds",
            get(users::user_pushover_sounds),
        )
        .route(
            "/user/{id}/settings/permissions",
            get(users::get_permissions).post(users::post_permissions),
        )
        .fallback(no_such_path)
        .method_not_allowed_fallback(wrong_method)
}

async fn no_such_path(uri: axum::extract::OriginalUri) -> crate::error::ApiError {
    crate::error::ApiError::no_such_path(uri.path())
}

async fn wrong_method(
    method: axum::http::Method,
    uri: axum::extract::OriginalUri,
) -> crate::error::ApiError {
    crate::error::ApiError::wrong_method(method.as_str(), uri.path())
}

fn blocklist_routes(base: &str) -> Router<AppRef> {
    Router::new()
        .route(base, get(blocklist::list).post(blocklist::add))
        .route(
            &format!("{base}/collection/{{id}}"),
            post(blocklist::add_collection).delete(blocklist::remove_collection),
        )
        .route(
            &format!("{base}/{{id}}"),
            get(blocklist::get_one).delete(blocklist::remove),
        )
}

/// Seerr's headers for the old /blacklist addresses
async fn deprecated(mut response: axum::response::Response) -> axum::response::Response {
    tracing::warn!(
        label = "API Deprecation",
        "Deprecated API endpoint accessed: /api/v1/blacklist → use /api/v1/blocklist instead"
    );
    let h = response.headers_mut();
    h.insert("Deprecation", axum::http::HeaderValue::from_static("true"));
    h.insert(
        "Link",
        axum::http::HeaderValue::from_static("</api/v1/blocklist>; rel=\"successor-version\""),
    );
    h.insert(
        "Sunset",
        axum::http::HeaderValue::from_static("Mon, 01 Jun 2026 00:00:00 GMT"),
    );
    response
}

/// A JSON body that may be missing or not JSON at all, as Express accepts it
pub struct Body(pub Value);

impl<S: Send + Sync> axum::extract::FromRequest<S> for Body {
    type Rejection = std::convert::Infallible;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        // The body as Express's parsers read it, checked and with defaults
        if let Some(crate::gate::ParsedBody(value)) =
            req.extensions().get::<crate::gate::ParsedBody>()
        {
            return Ok(Body(value.clone().unwrap_or(Value::Null)));
        }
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
