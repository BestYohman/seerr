//! The Discover page and its rows, and the cards they use: RequestCard,
//! GenreCard, CompanyCard and TmdbTitleCard.

use futures::future::join_all;
use maud::{Markup, html};
use serde_json::Value;

use super::badges::{self, BadgeKind, StatusBadge};
use super::cards::{self, Title, status};
use super::{Ctx, companies, layout};
use crate::icons::{self, outline, solid};
use crate::permissions::Permission;
use crate::{t, tt};

/// MediaRequestStatus
pub mod request_status {
    pub const PENDING: i64 = 1;
    pub const APPROVED: i64 = 2;
    pub const DECLINED: i64 = 3;
    pub const FAILED: i64 = 4;
    pub const COMPLETED: i64 = 5;
}

/// genreColorMap
pub fn genre_colors(id: i64) -> &'static str {
    const BLACK: &str = "1F2937,D1D5DB";
    match id {
        28 | 10770 => "991B1B,FCA5A5",
        12 | 10759 => "480c8b,a96bef",
        16 | 10402 | 10762 => "032541,01b4e4",
        35..=37 => "92400E,FCD34D",
        80 => "1F2937,2864d2",
        99 | 10767 => "065F46,6EE7B7",
        18 | 10749 | 10766 => "9D174D,F9A8D4",
        10751 => "777e0d,e4ed55",
        14 | 878 | 10765 => "1F2937,60A5FA",
        9648 => "5B21B6,C4B5FD",
        10752 | 10768 => "1F2937,F87171",
        10764 => "552c01,d47c1d",
        _ => BLACK,
    }
}

/// GenreCard
pub fn genre_card(ctx: &Ctx, name: &str, image: &str, url: &str, can_expand: bool) -> Markup {
    let image = if ctx.app.settings.bool("/main/cacheImages") {
        image.replacen("https://image.tmdb.org/", "/imageproxy/tmdb/", 1)
    } else {
        image.to_string()
    };
    html! {
        a href=(url) class={ "group relative flex h-32 items-center justify-center sm:h-36 " (if can_expand { "w-full" } else { "w-56 sm:w-72" }) " transform-gpu cursor-pointer overflow-hidden rounded-xl bg-gray-800/80 bg-cover bg-center p-8 shadow ring-1 ring-gray-700 transition duration-300 ease-in-out hover:scale-105 hover:bg-gray-700 hover:ring-gray-500 focus:scale-105 focus:ring-gray-500" } {
            img src=(image) alt="" class="absolute inset-0 h-full w-full object-cover" loading="lazy";
            div class="absolute inset-0 z-10 h-full w-full bg-gray-800/30 transition duration-300 group-hover:bg-gray-800/10" {}
            div class="relative z-20 w-full truncate whitespace-normal text-center text-2xl font-bold text-white sm:text-3xl" { (name) }
        }
    }
}

/// CompanyCard
pub fn company_card(ctx: &Ctx, name: &str, image: &str, url: &str) -> Markup {
    let image = if ctx.app.settings.bool("/main/cacheImages") {
        image.replacen("https://image.tmdb.org/", "/imageproxy/tmdb/", 1)
    } else {
        image.to_string()
    };
    html! {
        a href=(url) class="group relative flex h-32 w-56 transform-gpu cursor-pointer items-center justify-center rounded-xl bg-gray-800 p-8 shadow ring-1 ring-gray-700 transition duration-300 ease-in-out hover:scale-105 hover:bg-gray-700 hover:ring-gray-500 focus:scale-105 focus:ring-gray-500 sm:h-36 sm:w-72" {
            div class="relative h-full w-full" {
                img src=(image) alt=(name) class="relative z-40 h-full w-full object-contain" loading="lazy";
            }
            div class="absolute bottom-0 left-0 right-0 z-0 h-12 rounded-b-xl bg-gradient-to-t from-gray-900 group-hover:from-gray-800" {}
        }
    }
}

/// TmdbTitleCard: a card for a title known only by its TMDB id
pub async fn tmdb_title_card(
    ctx: &Ctx,
    media_type: &str,
    tmdb_id: i64,
    on_watchlist: bool,
) -> Option<Markup> {
    let kind = if media_type == "movie" { "movie" } else { "tv" };
    let details = ctx.get(&format!("/{kind}/{tmdb_id}")).await?;
    let mut result = details.clone();
    result["mediaType"] = Value::from(kind);
    let mut title = Title::from_result(&result)?;
    if on_watchlist {
        title.on_watchlist = true;
    }
    if !cards::blocklist_visible(ctx) && title.status == Some(status::BLOCKLISTED) {
        return None;
    }
    Some(cards::title_card(ctx, &title, false))
}

fn small_button(kind: crate::ui::Kind, extra: &str) -> String {
    format!(
        "{} {extra}",
        crate::ui::button(kind, crate::ui::Size::Small)
    )
}

/// A form button that acts on a request and comes back here
pub fn request_action(
    ctx: &Ctx,
    action: &str,
    id: i64,
    kind: crate::ui::Kind,
    icon: &str,
    label: &str,
    tooltip: &str,
) -> Markup {
    html! {
        form method="post" action={ "/actions/request-" (action) } class="inline" data-async {
            (ctx.csrf_field())
            input type="hidden" name="back" value=(ctx.here());
            input type="hidden" name="id" value=(id);
            button type="submit" class=(small_button(kind, "")) title=(tooltip) aria-label=(tooltip) {
                (icons::line(icon, "h-4 w-4"))
                span class="ml-1 hidden sm:inline" { (label) }
            }
        }
    }
}

/// RequestCard
pub fn request_card(ctx: &Ctx, request: &Value, title: Option<&Value>) -> Markup {
    let lang = ctx.lang();
    let user = ctx.viewer.user.as_ref();
    let Some(title) = title else {
        return request_card_error(ctx, request);
    };
    let kind = request["type"].as_str().unwrap_or("movie");
    let media = &request["media"];
    let tmdb_id = media["tmdbId"].as_i64().unwrap_or(0);
    let id = request["id"].as_i64().unwrap_or(0);
    let is4k = request["is4k"] == true;
    let name = title["title"]
        .as_str()
        .or(title["name"].as_str())
        .unwrap_or("");
    let year: String = title["releaseDate"]
        .as_str()
        .or(title["firstAirDate"].as_str())
        .unwrap_or("")
        .chars()
        .take(4)
        .collect();
    let href = format!(
        "/{}/{tmdb_id}",
        if kind == "movie" { "movie" } else { "tv" }
    );
    let seasons: Vec<i64> = request["seasons"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|s| s["seasonNumber"].as_i64())
                .collect()
        })
        .unwrap_or_default();
    let downloads = badges::request_downloads(
        &media[if is4k {
            "downloadStatus4k"
        } else {
            "downloadStatus"
        }],
        if kind == "tv" { &seasons } else { &[] },
    );
    let req_status = request["status"].as_i64().unwrap_or(0);
    let media_status = media[if is4k { "status4k" } else { "status" }]
        .as_i64()
        .unwrap_or(0);
    let manage = user.is_some_and(|u| u.has_permission(Permission::ManageRequests));
    let mine = user.is_some_and(|u| Some(u.id) == request["requestedBy"]["id"].as_i64());
    let poster = match title["posterPath"].as_str() {
        Some(p) => ctx.tmdb_image("w600_and_h900_bestv2", p),
        None => "/images/seerr_poster_not_found.png".into(),
    };
    let status_badge = if req_status == request_status::DECLINED {
        badges::badge(
            BadgeKind::Danger,
            None,
            "",
            html! { (t!(lang, "i18n.declined")) },
        )
    } else if req_status == request_status::FAILED {
        badges::badge(
            BadgeKind::Danger,
            Some(&format!("{href}?manage=1")),
            "",
            html! { (t!(lang, "i18n.failed")) },
        )
    } else if req_status == request_status::PENDING && media_status == status::DELETED {
        badges::badge(
            BadgeKind::Warning,
            Some(&format!("{href}?manage=1")),
            "",
            html! { (t!(lang, "i18n.pending")) },
        )
    } else {
        badges::status_badge(
            ctx,
            StatusBadge {
                status: media_status,
                downloads: &downloads,
                title: name,
                in_progress: !downloads.is_empty(),
                is4k,
                tmdb_id: Some(tmdb_id),
                media_type: Some(kind),
                plex_url: media[if is4k { "mediaUrl4k" } else { "mediaUrl" }].as_str(),
                service_url: media[if is4k { "serviceUrl4k" } else { "serviceUrl" }].as_str(),
                titles: None,
                label_override: None,
            },
        )
    };
    html! {
        div class="relative flex w-72 overflow-hidden rounded-xl bg-gray-800 bg-cover bg-center p-4 text-gray-400 shadow ring-1 ring-gray-700 sm:w-96" data-testid="request-card" {
            @if let Some(backdrop) = title["backdropPath"].as_str() {
                div class="absolute inset-0 z-0" {
                    img src=(ctx.tmdb_image("w1920_and_h800_multi_faces/", backdrop.trim_start_matches('/'))) alt="" class="h-full w-full object-cover" loading="lazy";
                    div class="absolute inset-0" style="background-image: linear-gradient(135deg, rgba(17, 24, 39, 0.47) 0%, rgba(17, 24, 39, 1) 75%)" {}
                }
            }
            div class="relative z-10 flex min-w-0 flex-1 flex-col pr-4" data-testid="request-card-title" {
                div class="hidden text-xs font-medium text-white sm:flex" { (year) }
                a href=(href) class="overflow-hidden overflow-ellipsis whitespace-nowrap text-base font-bold text-white hover:underline sm:text-lg" { (name) }
                @if user.is_some_and(|u| u.has_any(&[Permission::ManageRequests, Permission::RequestView])) {
                    div class="card-field" {
                        a href={ "/users/" (request["requestedBy"]["id"]) } class="group flex items-center" {
                            span class="avatar-sm" {
                                img src=(request["requestedBy"]["avatar"].as_str().unwrap_or("")) alt="" class="avatar-sm object-cover" width="20" height="20";
                            }
                            span class="truncate font-semibold group-hover:text-white group-hover:underline" { (request["requestedBy"]["displayName"].as_str().unwrap_or("")) }
                        }
                    }
                }
                @if kind == "tv" && !seasons.is_empty() {
                    div class="my-0.5 hidden items-center text-sm sm:my-1 sm:flex" {
                        span class="mr-2 font-bold" { (t!(lang, "components.RequestCard.seasons", seasonCount = seasons.len() as i64)) }
                        div class="hide-scrollbar overflow-x-scroll" {
                            @for s in &seasons {
                                span class="mr-2" { (badges::badge(BadgeKind::Default, None, "", html! {
                                    @if *s == 0 { (t!(lang, "i18n.specials")) } @else { (s) }
                                })) }
                            }
                        }
                    }
                }
                div class="mt-2 flex items-center text-sm sm:mt-1" {
                    span class="mr-2 hidden font-bold sm:block" { (t!(lang, "i18n.status")) }
                    (status_badge)
                }
                div class="flex flex-1 items-end space-x-2" {
                    @if req_status == request_status::FAILED && manage {
                        (request_action(ctx, "retry", id, crate::ui::Kind::Primary, outline::ARROW_PATH, &tt!(lang, "i18n.retry"), &tt!(lang, "i18n.retry")))
                    }
                    @if req_status == request_status::PENDING && manage {
                        (request_action(ctx, "approve", id, crate::ui::Kind::Success, outline::CHECK, &tt!(lang, "i18n.approve"), &tt!(lang, "components.RequestCard.approverequest")))
                        (request_action(ctx, "decline", id, crate::ui::Kind::Danger, outline::X_MARK, &tt!(lang, "i18n.decline"), &tt!(lang, "components.RequestCard.declinerequest")))
                    }
                    @if req_status == request_status::PENDING && !manage && mine && (kind == "tv" || user.is_some_and(|u| u.has_permission(Permission::RequestAdvanced))) {
                        a href={ (href) "/request?edit=" (id) "&back=" (urlencoding::encode(&ctx.here())) } class=(small_button(crate::ui::Kind::Primary, "")) title=(tt!(lang, "components.RequestCard.editrequest")) {
                            (icons::solid(solid::PENCIL, "h-4 w-4"))
                            span class="ml-1 hidden sm:inline" { (t!(lang, "i18n.edit")) }
                        }
                    }
                    @if req_status == request_status::PENDING && !manage && mine {
                        (request_action(ctx, "delete", id, crate::ui::Kind::Danger, outline::X_MARK, &tt!(lang, "i18n.cancel"), &tt!(lang, "components.RequestCard.cancelrequest")))
                    }
                }
            }
            a href=(href) tabindex="-1" aria-hidden="true" class="w-20 flex-shrink-0 scale-100 transform-gpu cursor-pointer overflow-hidden rounded-md shadow-sm transition duration-300 hover:scale-105 hover:shadow-md sm:w-28" {
                img src=(poster) alt="" class="h-auto w-full" width="600" height="900" loading="lazy";
            }
        }
    }
}

/// RequestCardError: the title could not be found
fn request_card_error(ctx: &Ctx, request: &Value) -> Markup {
    let lang = ctx.lang();
    let manage = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(Permission::ManageRequests));
    let kind = request["type"].as_str().unwrap_or("movie");
    let media = &request["media"];
    html! {
        div class="relative flex w-72 overflow-hidden rounded-xl bg-gray-800 p-4 ring-1 ring-red-500 sm:w-96" data-testid="request-card" {
            div class="w-20 sm:w-28" {
                div class="w-full" style="padding-bottom: 150%" {
                    div class="absolute inset-0 z-10 flex min-w-0 flex-1 flex-col p-4" {
                        div class="whitespace-normal text-base font-bold text-white sm:text-lg" {
                            (t!(lang, "components.RequestCard.mediaerror", mediaType = tt!(lang, if kind == "movie" { "i18n.movie" } else { "i18n.tvshow" })))
                        }
                        @if manage {
                            div class="card-field !hidden sm:!block" {
                                span class="card-field-name" { (t!(lang, "components.RequestCard.tmdbid")) }
                                span class="flex truncate text-sm text-gray-300" { (media["tmdbId"]) }
                            }
                            @if let Some(tvdb) = media["tvdbId"].as_i64() {
                                div class="card-field" {
                                    span class="card-field-name" { (t!(lang, "components.RequestCard.tvdbid")) }
                                    span class="flex truncate text-sm text-gray-300" { (tvdb) }
                                }
                            }
                            div class="mt-2 flex items-center sm:mt-1" {
                                (request_action(ctx, "remove-media", media["id"].as_i64().unwrap_or(0), crate::ui::Kind::Danger, outline::TRASH, &tt!(lang, "i18n.delete"), &tt!(lang, "components.RequestCard.deleterequest")))
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The Discover page
pub async fn home(ctx: Ctx) -> axum::response::Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let sliders = ctx
        .get("/settings/discover")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let upcoming = chrono::Local::now().format("%Y-%m-%d").to_string();
    let rows = join_all(
        sliders
            .iter()
            .filter(|s| s["enabled"] == true)
            .map(|s| slider_row(&ctx, s, &upcoming)),
    )
    .await;
    let admin = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(Permission::Admin));
    let title = tt!(lang, "components.Discover.discover");
    ctx.render(layout::page(
        &ctx,
        &title,
        html! {
            h1 class="sr-only" { (title) }
            @if admin {
                div class="absolute-bottom-shift fixed right-6 z-50 flex items-center sm:bottom-8" {
                    a href="/discover/customize" aria-label=(tt!(lang, "components.Discover.customizediscover")) title=(tt!(lang, "components.Discover.customizediscover"))
                        data-testid="discover-start-editing"
                        class="h-12 w-12 rounded-full border-2 border-gray-600 bg-gray-700/90 p-3 text-gray-400 shadow transition-all hover:bg-gray-700" {
                        (icons::solid(solid::PENCIL, "h-full w-full"))
                    }
                }
            }
            @for row in rows { (row) }
        },
    ))
}

pub(crate) async fn slider_row(ctx: &Ctx, s: &Value, upcoming: &str) -> Markup {
    let lang = ctx.lang();
    let id = s["id"].as_i64().unwrap_or(0);
    let data = s["data"].as_str().unwrap_or("");
    let title = s["title"].as_str().unwrap_or("");
    let custom = format!("custom-slider-{id}");
    let enc = |d: &str| crate::gate::js::encode_uri_component(d);
    let row = match s["type"].as_i64().unwrap_or(0) {
        1 => recently_added(ctx).await,
        2 => recent_requests(ctx).await,
        3 => watchlist_row(ctx).await,
        4 => {
            cards::media_slider(
                ctx,
                "trending",
                &tt!(lang, "components.Discover.trending"),
                "/discover/trending",
                Some("/discover/trending"),
                None,
                false,
            )
            .await
        }
        5 => {
            cards::media_slider(
                ctx,
                "popular-movies",
                &tt!(lang, "components.Discover.popularmovies"),
                "/discover/movies",
                Some("/discover/movies"),
                None,
                false,
            )
            .await
        }
        6 => genre_row(ctx, "movie").await,
        7 => {
            let extra = format!("primaryReleaseDateGte={upcoming}");
            cards::media_slider(
                ctx,
                "upcoming",
                &tt!(lang, "components.Discover.upcoming"),
                "/discover/movies",
                Some(&format!("/discover/movies?{extra}")),
                Some(&extra),
                false,
            )
            .await
        }
        8 => company_row(
            ctx,
            &tt!(lang, "components.Discover.StudioSlider.studios"),
            "studios",
            companies::STUDIOS,
        ),
        9 => {
            cards::media_slider(
                ctx,
                "popular-tv",
                &tt!(lang, "components.Discover.populartv"),
                "/discover/tv",
                Some("/discover/tv"),
                None,
                false,
            )
            .await
        }
        10 => genre_row(ctx, "tv").await,
        11 => {
            let extra = format!("firstAirDateGte={upcoming}");
            cards::media_slider(
                ctx,
                "upcoming-tv",
                &tt!(lang, "components.Discover.upcomingtv"),
                "/discover/tv",
                Some(&format!("/discover/tv?{extra}")),
                Some(&extra),
                false,
            )
            .await
        }
        12 => company_row(
            ctx,
            &tt!(lang, "components.Discover.NetworkSlider.networks"),
            "networks",
            companies::NETWORKS,
        ),
        13 => {
            let extra = (!data.is_empty()).then(|| format!("keywords={}", enc(data)));
            cards::media_slider(
                ctx,
                &custom,
                title,
                "/discover/movies",
                Some(&format!("/discover/movies?keywords={data}")),
                extra.as_deref(),
                false,
            )
            .await
        }
        15 => {
            let extra = (!data.is_empty()).then(|| format!("keywords={}", enc(data)));
            cards::media_slider(
                ctx,
                &custom,
                title,
                "/discover/tv",
                Some(&format!("/discover/tv?keywords={data}")),
                extra.as_deref(),
                false,
            )
            .await
        }
        14 => {
            cards::media_slider(
                ctx,
                &custom,
                title,
                "/discover/movies",
                Some(&format!("/discover/movies?genre={data}")),
                Some(&format!("genre={data}")),
                false,
            )
            .await
        }
        16 => {
            cards::media_slider(
                ctx,
                &custom,
                title,
                "/discover/tv",
                Some(&format!("/discover/tv?genre={data}")),
                Some(&format!("genre={data}")),
                false,
            )
            .await
        }
        18 => {
            cards::media_slider(
                ctx,
                &custom,
                title,
                &format!("/discover/movies/studio/{data}"),
                Some(&format!("/discover/movies/studio/{data}")),
                None,
                false,
            )
            .await
        }
        19 => {
            cards::media_slider(
                ctx,
                &custom,
                title,
                &format!("/discover/tv/network/{data}"),
                Some(&format!("/discover/tv/network/{data}")),
                None,
                false,
            )
            .await
        }
        17 => {
            cards::media_slider(
                ctx,
                &custom,
                title,
                "/search",
                Some(&format!("/search?query={data}")),
                Some(&format!("query={data}")),
                false,
            )
            .await
        }
        20 | 21 => {
            let mut parts = data.split(',');
            let region = parts.next().unwrap_or("");
            let providers = parts.next().unwrap_or("");
            let extra = format!("watchRegion={region}&watchProviders={providers}");
            let base = if s["type"] == 20 {
                "/discover/movies"
            } else {
                "/discover/tv"
            };
            cards::media_slider(
                ctx,
                &custom,
                title,
                base,
                Some(&format!("{base}?{extra}")),
                Some(&extra),
                false,
            )
            .await
        }
        _ => html! {},
    };
    html! { div data-slider-id=(id) { (row) } }
}

async fn recently_added(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    if !ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_any(&[Permission::ManageRequests, Permission::RecentView]))
    {
        return html! {};
    }
    let Some(media) = ctx
        .get("/media?filter=allavailable&take=20&sort=mediaAdded")
        .await
    else {
        return html! {};
    };
    let items = media["results"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        return html! {};
    }
    let cards: Vec<Markup> = join_all(items.iter().map(|m| async move {
        tmdb_title_card(
            ctx,
            m["mediaType"].as_str().unwrap_or("movie"),
            m["tmdbId"].as_i64().unwrap_or(0),
            false,
        )
        .await
    }))
    .await
    .into_iter()
    .flatten()
    .collect();
    html! {
        (cards::slider_header(&tt!(lang, "components.Discover.RecentlyAddedSlider.recentlyAdded"), None))
        (cards::slider(ctx, "media", &cards, None))
    }
}

async fn recent_requests(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let Some(data) = ctx
        .get("/request?filter=all&take=10&sort=added&skip=0")
        .await
    else {
        return html! {};
    };
    let requests = data["results"].as_array().cloned().unwrap_or_default();
    if requests.is_empty() {
        return html! {};
    }
    let user = ctx.viewer.user.as_ref();
    let errors: Vec<String> = ["radarr", "sonarr"]
        .iter()
        .flat_map(|k| {
            data["serviceErrors"][k]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|s| s["name"].as_str().map(str::to_string))
        .collect();
    let cards: Vec<Markup> = join_all(requests.iter().map(|r| async move {
        let kind = if r["type"] == "movie" { "movie" } else { "tv" };
        let details = ctx.get(&format!("/{kind}/{}", r["media"]["tmdbId"])).await;
        request_card(ctx, r, details.as_ref())
    }))
    .await;
    html! {
        (cards::slider_header(&tt!(lang, "components.Discover.recentrequests"), Some("/requests?filter=all")))
        @if !errors.is_empty() && user.is_some_and(|u| u.has_permission(Permission::ManageRequests) || u.has_permission(Permission::RequestAdvanced)) {
            div class="service-error-banner" {
                (icons::line(outline::EXCLAMATION_TRIANGLE, "h-5 w-5 flex-shrink-0"))
                span { (t!(lang, "components.Discover.RecentRequestsSlider.unableToConnect", services = errors.join(", "))) }
            }
        }
        (cards::slider(ctx, "requests", &cards, None))
    }
}

async fn watchlist_row(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let Some(data) = ctx.get("/discover/watchlist").await else {
        return html! {};
    };
    let items = data["results"].as_array().cloned().unwrap_or_default();
    let settings = ctx.viewer.user.as_ref().and_then(|u| u.settings.as_ref());
    let syncing = settings.is_some_and(|s| {
        s.watchlist_sync_movies.unwrap_or(false) || s.watchlist_sync_tv.unwrap_or(false)
    });
    if items.is_empty() && !syncing {
        return html! {};
    }
    let cards: Vec<Markup> = join_all(items.iter().map(|i| async move {
        tmdb_title_card(
            ctx,
            i["mediaType"].as_str().unwrap_or("movie"),
            i["tmdbId"].as_i64().unwrap_or(0),
            true,
        )
        .await
    }))
    .await
    .into_iter()
    .flatten()
    .collect();
    let empty = html! {
        (t!(lang, "components.Discover.PlexWatchlistSlider.emptywatchlist"))
    };
    html! {
        (cards::slider_header(&tt!(lang, "components.Discover.PlexWatchlistSlider.plexwatchlist"), Some("/discover/watchlist")))
        (cards::slider(ctx, "watchlist", &cards, Some(empty)))
    }
}

async fn genre_row(ctx: &Ctx, kind: &str) -> Markup {
    let lang = ctx.lang();
    let genres = ctx
        .get(&format!("/discover/genreslider/{kind}"))
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let (title, link, base) = if kind == "movie" {
        (
            tt!(lang, "components.Discover.MovieGenreSlider.moviegenres"),
            "/discover/movies/genres",
            "/discover/movies",
        )
    } else {
        (
            tt!(lang, "components.Discover.TvGenreSlider.tvgenres"),
            "/discover/tv/genres",
            "/discover/tv",
        )
    };
    let cards: Vec<Markup> = genres
        .iter()
        .map(|g| {
            let id = g["id"].as_i64().unwrap_or(0);
            let image = format!(
                "https://image.tmdb.org/t/p/w1280_filter(duotone,{}){}",
                genre_colors(id),
                g["backdrops"][4].as_str().unwrap_or("")
            );
            genre_card(
                ctx,
                g["name"].as_str().unwrap_or(""),
                &image,
                &format!("{base}?genre={id}"),
                false,
            )
        })
        .collect();
    html! {
        (cards::slider_header(&title, Some(link)))
        (cards::slider(ctx, &format!("{kind}-genres"), &cards, Some(html! {})))
    }
}

fn company_row(ctx: &Ctx, title: &str, key: &str, list: &[(&str, &str, &str)]) -> Markup {
    let cards: Vec<Markup> = list
        .iter()
        .map(|(n, i, u)| company_card(ctx, n, i, u))
        .collect();
    html! {
        (cards::slider_header(title, None))
        (cards::slider(ctx, key, &cards, None))
    }
}
