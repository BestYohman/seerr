//! Seerr's cards and rows: TitleCard, PersonCard, StatusBadgeMini, Slider,
//! MediaSlider and ListView, made on the server.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::Ctx;
use crate::icons::{self, mini, outline, solid};
use crate::permissions::Permission;
use crate::{t, tt};

/// MediaStatus
pub mod status {
    pub const UNKNOWN: i64 = 1;
    pub const PENDING: i64 = 2;
    pub const PROCESSING: i64 = 3;
    pub const PARTIALLY_AVAILABLE: i64 = 4;
    pub const AVAILABLE: i64 = 5;
    pub const BLOCKLISTED: i64 = 6;
    pub const DELETED: i64 = 7;
}

const SPINNER: &str = r#"<svg class="animate-spin" viewBox="0 0 24 24" fill="none" aria-hidden="true"><circle cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4" opacity="0.25"></circle><path fill="currentColor" d="M4 12a8 8 0 018-8v4a4 4 0 00-4 4H4z" opacity="0.75"></path></svg>"#;

/// The round badge in a card's corner
pub fn status_badge_mini(status: i64, is4k: bool, in_progress: bool, shrink: bool) -> Markup {
    let size = if shrink {
        "w-4 sm:w-5 border p-0"
    } else {
        "w-5 ring-1 p-0.5"
    };
    let (look, icon) = match status {
        status::PROCESSING => (
            "bg-indigo-500/80 border-indigo-400 ring-indigo-400 text-indigo-100",
            icons::solid(solid::CLOCK, ""),
        ),
        status::AVAILABLE => (
            "bg-green-500/80 border-green-400 ring-green-400 text-green-100",
            icons::mini(mini::CHECK_CIRCLE, ""),
        ),
        status::PENDING => (
            "bg-yellow-500/80 border-yellow-400 ring-yellow-400 text-yellow-100",
            icons::solid(solid::BELL, ""),
        ),
        status::BLOCKLISTED => (
            "bg-red-500/80 border-white ring-white text-white",
            icons::solid(solid::EYE_SLASH, ""),
        ),
        status::PARTIALLY_AVAILABLE => (
            "bg-green-500/80 border-green-400 ring-green-400 text-green-100",
            icons::solid(solid::MINUS_SMALL, ""),
        ),
        status::DELETED => (
            "bg-red-500/80 border-red-400 ring-red-400 text-red-100",
            icons::solid(solid::TRASH, ""),
        ),
        _ => ("", html! {}),
    };
    let icon = if in_progress {
        PreEscaped(SPINNER.to_string())
    } else {
        icon
    };
    html! {
        div class={ "relative inline-flex whitespace-nowrap rounded-full border-gray-700 text-xs font-semibold leading-5 ring-gray-700 " (if shrink { "" } else { "ring-1" }) } {
            div class={ "rounded-full shadow-md " (size) " " (look) } { (icon) }
            @if is4k { span class="pl-1 pr-2 text-gray-200" { "4K" } }
        }
    }
}

fn status_message(status: i64) -> Option<&'static str> {
    Some(match status {
        status::PENDING => "i18n.pending",
        status::PROCESSING => "i18n.requested",
        status::PARTIALLY_AVAILABLE => "i18n.partiallyavailable",
        status::AVAILABLE => "i18n.available",
        status::BLOCKLISTED => "i18n.blocklisted",
        status::DELETED => "i18n.deleted",
        _ => return None,
    })
}

/// What a card shows, taken from a search or discover result
pub struct Title {
    pub id: i64,
    pub media_type: String,
    pub title: String,
    pub year: Option<String>,
    pub summary: String,
    pub image: Option<String>,
    pub status: Option<i64>,
    pub in_progress: bool,
    pub on_watchlist: bool,
}

impl Title {
    pub fn from_result(r: &Value) -> Option<Title> {
        let media_type = r["mediaType"].as_str()?.to_string();
        let info = &r["mediaInfo"];
        let (title, date) = match media_type.as_str() {
            "movie" => (r["title"].as_str(), r["releaseDate"].as_str()),
            "tv" => (r["name"].as_str(), r["firstAirDate"].as_str()),
            "collection" => (r["title"].as_str().or(r["name"].as_str()), None),
            _ => return None,
        };
        Some(Title {
            id: r["id"].as_i64()?,
            media_type,
            title: title.unwrap_or("").to_string(),
            year: date
                .filter(|d| !d.is_empty())
                .map(|d| d.chars().take(4).collect()),
            summary: r["overview"].as_str().unwrap_or("").to_string(),
            image: r["posterPath"]
                .as_str()
                .filter(|p| !p.is_empty())
                .map(str::to_string),
            status: info["status"].as_i64(),
            in_progress: info["downloadStatus"]
                .as_array()
                .is_some_and(|d| !d.is_empty()),
            on_watchlist: info["watchlists"].as_array().is_some_and(|w| !w.is_empty()),
        })
    }

    pub fn href(&self) -> String {
        match self.media_type.as_str() {
            "movie" => format!("/movie/{}", self.id),
            "collection" => format!("/collection/{}", self.id),
            _ => format!("/tv/{}", self.id),
        }
    }
}

/// A small form button that changes something and comes back here
fn action_button(
    ctx: &Ctx,
    action: &str,
    fields: &[(&str, String)],
    label: &str,
    look: &str,
    icon: Markup,
) -> Markup {
    html! {
        form method="post" action={ "/actions/" (action) } class="inline" data-async {
            (ctx.csrf_field())
            input type="hidden" name="back" value=(ctx.here());
            @for (k, v) in fields { input type="hidden" name=(k) value=(v); }
            button type="submit" class=(look) aria-label=(label) title=(label) { (icon) }
        }
    }
}

/// TitleCard
pub fn title_card(ctx: &Ctx, item: &Title, can_expand: bool) -> Markup {
    let lang = ctx.lang();
    let user = ctx.viewer.user.as_ref();
    let type_name = match item.media_type.as_str() {
        "movie" => tt!(lang, "i18n.movie"),
        "collection" => tt!(lang, "i18n.collection"),
        _ => tt!(lang, "i18n.tvshow"),
    };
    let status = item.status.unwrap_or(0);
    let status_text = if item.in_progress {
        Some(tt!(lang, "components.TitleCard.downloading"))
    } else {
        status_message(status).map(|m| tt!(lang, m))
    };
    let named = match &item.year {
        Some(y) => tt!(
            lang,
            "components.TitleCard.withYear",
            title = item.title.as_str(),
            year = y.as_str()
        ),
        None => item.title.clone(),
    };
    let label = [Some(named), Some(type_name.clone()), status_text]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    let label_for = |action: &str| {
        tt!(
            lang,
            "components.TitleCard.named",
            action = tt!(lang, action),
            title = item.title.as_str()
        )
    };
    let movieish = item.media_type == "movie" || item.media_type == "collection";
    let can_request = user.is_some_and(|u| {
        u.has_any(&[
            Permission::Request,
            if movieish {
                Permission::RequestMovie
            } else {
                Permission::RequestTv
            },
        ])
    });
    let can_hide = user.is_some_and(|u| u.has_any(&[Permission::ManageBlocklist]));
    let requestable = status == 0 || status == status::UNKNOWN || status == status::DELETED;
    let show_request = can_request && requestable;
    let image = match &item.image {
        Some(p) => ctx.tmdb_image("w300_and_h450_face", p),
        None => "/images/seerr_poster_not_found_logo_top.png".to_string(),
    };
    let small = "inline-flex items-center justify-center rounded-md border px-2.5 py-1.5 text-xs leading-5 font-medium transition duration-150 ease-in-out focus:outline-none";
    let ghost = format!("{small} border-gray-600 bg-transparent text-white hover:border-gray-200");
    let plain = format!(
        "{small} border-gray-600 bg-gray-800/80 text-gray-200 hover:bg-gray-700 hover:text-white"
    );
    let fields = vec![
        ("tmdbId", item.id.to_string()),
        ("mediaType", item.media_type.clone()),
        ("title", item.title.clone()),
    ];
    let overlay = if item.image.is_none() {
        "opacity-100"
    } else {
        "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
    };
    html! {
        div class=(if can_expand { "w-full" } else { "w-36 sm:w-36 md:w-44" }) data-testid="title-card" {
            div class="group relative transform-gpu cursor-default overflow-hidden rounded-xl bg-gray-800 bg-cover shadow outline-none ring-1 ring-gray-700 transition duration-300 hover:scale-105 hover:shadow-lg hover:ring-gray-500 focus-within:scale-105 focus-within:ring-gray-500"
                style="padding-bottom: 150%" {
                div class="absolute inset-0 h-full w-full overflow-hidden" {
                    img class="absolute inset-0 h-full w-full object-cover" src=(image) alt="" loading="lazy";
                    a href=(item.href()) aria-label=(label) data-testid="title-card-link"
                        class="absolute inset-0 z-20 h-full w-full cursor-pointer overflow-hidden rounded-xl text-left" {
                        div class={ "flex h-full w-full items-end transition-opacity " (overlay) }
                            style="background: linear-gradient(180deg, rgba(45, 55, 72, 0.4) 0%, rgba(45, 55, 72, 0.9) 100%)" {
                            div class={ "px-2 text-white " (if show_request { "pb-11" } else { "pb-2" }) } {
                                @if let Some(y) = &item.year { div class="text-sm font-medium" { (y) } }
                                div class="whitespace-normal text-xl font-bold leading-tight line-clamp-3 break-words" data-testid="title-card-title" { (item.title) }
                                div class={ "whitespace-normal text-xs " (if show_request { "line-clamp-3" } else { "line-clamp-5" }) } { (item.summary) }
                            }
                        }
                    }
                    div class="pointer-events-none absolute left-0 right-0 flex items-center justify-between p-2" {
                        div class={ "pointer-events-none z-40 self-start rounded-full border shadow-md " (if movieish { "border-blue-500 bg-blue-600/80" } else { "border-purple-600 bg-purple-600/80" }) } {
                            div aria-hidden="true" class="flex h-4 items-center px-2 py-2 text-center text-xs font-medium uppercase tracking-wider text-white sm:h-5" { (type_name) }
                        }
                        @if status != status::BLOCKLISTED && user.is_some() {
                            div class={ "pointer-events-auto z-40 flex flex-col gap-1 " (overlay) } {
                                @if user.is_some_and(|u| u.user_type != crate::user::UserType::Plex as i64) {
                                    @if item.on_watchlist {
                                        (action_button(ctx, "watchlist-remove", &fields, &label_for("components.TitleCard.removeFromWatchlist"), &plain, icons::solid(solid::MINUS_CIRCLE, "h-3")))
                                    } @else {
                                        (action_button(ctx, "watchlist-add", &fields, &label_for("components.TitleCard.addToWatchList"), &ghost, icons::solid(solid::STAR, "h-3 text-amber-300")))
                                    }
                                }
                                @if can_hide && ![status::PROCESSING, status::AVAILABLE, status::PARTIALLY_AVAILABLE, status::PENDING].contains(&status) {
                                    a href={ (item.href()) "/blocklist?back=" (urlencoding::encode(&ctx.here())) } class=(ghost) aria-label=(label_for("i18n.addToBlocklist")) title=(label_for("i18n.addToBlocklist")) {
                                        (icons::solid(solid::EYE_SLASH, "h-3"))
                                    }
                                }
                            }
                        }
                        @if can_hide && status == status::BLOCKLISTED {
                            div class={ "pointer-events-auto z-40 " (overlay) } {
                                (action_button(ctx, "blocklist-remove", &fields, &label_for("i18n.removefromBlocklist"), &ghost, icons::solid(solid::EYE, "h-3")))
                            }
                        }
                        @if status != 0 && status != status::UNKNOWN {
                            div class="flex flex-col items-center gap-1" {
                                div class="pointer-events-none z-40 flex" { (status_badge_mini(status, false, item.in_progress, true)) }
                            }
                        }
                    }
                    @if show_request {
                        div class={ "pointer-events-none absolute inset-0 z-30 overflow-hidden rounded-xl transition-opacity " (overlay) } {
                            div class="absolute bottom-0 left-0 right-0 flex justify-between px-2 py-2" {
                                a href={ (item.href()) "/request?back=" (urlencoding::encode(&ctx.here())) }
                                    class="pointer-events-auto inline-flex h-7 w-full items-center justify-center rounded-md border border-indigo-500 bg-indigo-600/80 px-2.5 py-1.5 text-xs font-medium leading-5 text-white transition duration-150 ease-in-out hover:border-indigo-500 hover:bg-indigo-600 focus:outline-none"
                                    aria-label=(label_for("i18n.request")) {
                                    (icons::line(outline::ARROW_DOWN_TRAY, "mr-1 h-4 w-4"))
                                    span { (t!(lang, "i18n.request")) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// PersonCard
pub fn person_card(
    ctx: &Ctx,
    id: i64,
    name: &str,
    profile: Option<&str>,
    sub: Option<&str>,
    can_expand: bool,
) -> Markup {
    let width = if can_expand {
        "w-full"
    } else {
        "w-36 sm:w-36 md:w-44"
    };
    html! {
        a href={ "/person/" (id) } class={ "group block " (width) } {
            div class={ "relative " (width) " transform-gpu cursor-pointer rounded-xl bg-gray-800 text-white shadow ring-1 ring-gray-700 transition duration-150 ease-in-out group-hover:scale-105 group-hover:bg-gray-700 group-hover:ring-gray-500 group-focus:scale-105 group-focus:ring-gray-500" } {
                div style="padding-bottom: 150%" {
                    div class="absolute inset-0 flex h-full w-full flex-col items-center p-2" {
                        div class="relative mb-4 mt-2 flex h-1/2 w-full justify-center" {
                            @if let Some(p) = profile.filter(|p| !p.is_empty()) {
                                div class="relative h-full w-3/4 overflow-hidden rounded-full ring-1 ring-gray-700" {
                                    img src=(ctx.tmdb_image("w600_and_h900_bestv2", p)) alt="" class="h-full w-full object-cover" loading="lazy";
                                }
                            } @else {
                                (icons::solid(solid::USER_CIRCLE, "h-full"))
                            }
                        }
                        div class="w-full truncate text-center font-bold" { (name) }
                        @if let Some(s) = sub.filter(|s| !s.is_empty()) {
                            div class="overflow-hidden whitespace-normal text-center text-sm text-gray-300 line-clamp-2" { (s) }
                        }
                        div class="absolute bottom-0 left-0 right-0 h-12 rounded-b-xl bg-gradient-to-t from-gray-900 group-hover:from-gray-800" {}
                    }
                }
            }
        }
    }
}

/// A card for any search or discover result
pub fn result_card(ctx: &Ctx, r: &Value, can_expand: bool) -> Option<Markup> {
    if r["mediaType"] == "person" {
        return Some(person_card(
            ctx,
            r["id"].as_i64()?,
            r["name"].as_str().unwrap_or(""),
            r["profilePath"].as_str(),
            None,
            can_expand,
        ));
    }
    Title::from_result(r).map(|t| title_card(ctx, &t, can_expand))
}

/// The settings that hide titles from rows and lists (hideAvailable and the rest)
pub fn visible(ctx: &Ctx, results: Vec<Value>, blocklist_visible: bool) -> Vec<Value> {
    let hide_available = ctx.app.settings.bool("/main/hideAvailable");
    let hide_blocklisted = ctx.app.settings.bool("/main/hideBlocklisted");
    let hide_requested = ctx.app.settings.bool("/main/hideRequested");
    results
        .into_iter()
        .filter(|r| {
            let media = matches!(r["mediaType"].as_str(), Some("movie") | Some("tv"));
            let s = r["mediaInfo"]["status"].as_i64();
            if !media {
                return true;
            }
            if hide_available
                && matches!(
                    s,
                    Some(status::AVAILABLE) | Some(status::PARTIALLY_AVAILABLE)
                )
            {
                return false;
            }
            if hide_blocklisted && s == Some(status::BLOCKLISTED) {
                return false;
            }
            if hide_requested && r["mediaInfo"]["hasActiveRequest"] == Value::Bool(true) {
                return false;
            }
            if !blocklist_visible && s == Some(status::BLOCKLISTED) {
                return false;
            }
            true
        })
        .collect()
}

pub fn blocklist_visible(ctx: &Ctx) -> bool {
    ctx.viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_any(&[Permission::ManageBlocklist, Permission::ViewBlocklist]))
}

/// Slider: a row that scrolls sideways, with buttons to move along
pub fn slider(ctx: &Ctx, key: &str, items: &[Markup], empty: Option<Markup>) -> Markup {
    let lang = ctx.lang();
    html! {
        div class="relative" data-testid="media-slider" data-slider=(key) {
            div class="absolute right-0 -mt-10 flex text-gray-400" {
                button type="button" class="hover:text-white disabled:text-gray-800" aria-label=(tt!(lang, "i18n.previous")) data-slide="-1" {
                    (icons::solid(solid::CHEVRON_LEFT, "h-6 w-6"))
                }
                button type="button" class="hover:text-white disabled:text-gray-800" aria-label=(tt!(lang, "i18n.next")) data-slide="1" {
                    (icons::solid(solid::CHEVRON_RIGHT, "h-6 w-6"))
                }
            }
            ul role="list" class="hide-scrollbar relative -my-2 -ml-4 -mr-4 overflow-y-auto overflow-x-scroll overscroll-x-contain whitespace-nowrap px-2 py-2" {
                @for item in items { li class="inline-block px-2 align-top" { (item) } }
                @if items.is_empty() {
                    li class="mb-16 mt-16 text-center font-medium text-gray-400" {
                        @if let Some(e) = &empty { (e) } @else { (t!(lang, "i18n.noresults")) }
                    }
                }
            }
        }
    }
}

/// The title of a row, with a link to see all of it
pub fn slider_header(title: &str, link: Option<&str>) -> Markup {
    html! {
        div class="slider-header" {
            @if let Some(href) = link {
                h2 class="flex min-w-0" {
                    a href=(href) class="slider-title min-w-0 pr-16" {
                        span class="truncate" { (title) }
                        (icons::line(outline::ARROW_RIGHT_CIRCLE, ""))
                    }
                }
            } @else {
                h2 class="slider-title" { span { (title) } }
            }
        }
    }
}

/// ShowMoreCard: the last card of a row, leading to the whole list
fn show_more_card(ctx: &Ctx, url: &str, posters: &[Option<String>]) -> Markup {
    let lang = ctx.lang();
    html! {
        a href=(url) class="group block w-36 sm:w-36 md:w-44" {
            div class="relative w-36 transform-gpu cursor-pointer rounded-xl bg-gray-800 text-white shadow ring-1 ring-gray-700 transition duration-150 ease-in-out group-hover:scale-105 group-hover:bg-gray-700 group-hover:ring-gray-500 sm:w-36 md:w-44" {
                div style="padding-bottom: 150%" {
                    div class="absolute inset-0 flex h-full w-full flex-col items-center p-2" {
                        div class="relative z-10 grid h-full w-full grid-cols-2 items-center justify-center gap-2 opacity-30" {
                            @for p in posters.iter().take(4) {
                                div class="relative aspect-[2/3] w-full overflow-hidden rounded-md" {
                                    @if let Some(p) = p {
                                        img src=(ctx.tmdb_image("w300_and_h450_face", p)) alt="" class="h-full w-full object-cover" loading="lazy";
                                    } @else {
                                        img src="/images/seerr_poster_not_found_logo_top.png" alt="" class="h-full w-full object-cover";
                                    }
                                }
                            }
                        }
                        div class="absolute inset-0 z-20 flex h-full w-full flex-col items-center justify-center text-white" {
                            (icons::line(outline::ARROW_RIGHT_CIRCLE, "w-14"))
                            div class="mt-2 font-extrabold" { (t!(lang, "components.MediaSlider.ShowMoreCard.seemore")) }
                        }
                    }
                }
            }
        }
    }
}

/// MediaSlider: a row of titles from one of the discover lists
pub async fn media_slider(
    ctx: &Ctx,
    key: &str,
    title: &str,
    url: &str,
    link: Option<&str>,
    extra: Option<&str>,
    hide_when_empty: bool,
) -> Markup {
    let blocklist = blocklist_visible(ctx);
    let mut titles: Vec<Value> = Vec::new();
    let mut total_results = 0;
    let mut total_pages = 1;
    let mut first_page_empty = true;
    let mut page = 1;
    // Two pages to start with, then more until there are 24 to show
    loop {
        let path = match extra {
            Some(e) => format!("{url}?page={page}&{e}"),
            None => format!("{url}?page={page}"),
        };
        let Some(data) = ctx.get(&path).await else {
            break;
        };
        let results = data["results"].as_array().cloned().unwrap_or_default();
        if page == 1 {
            first_page_empty = results.is_empty();
            total_results = data["totalResults"].as_i64().unwrap_or(0);
            total_pages = data["totalPages"].as_i64().unwrap_or(1);
        }
        titles.extend(results);
        let shown = visible(ctx, titles.clone(), true).len();
        page += 1;
        if page > total_pages {
            break;
        }
        let size = page - 1;
        if size >= 2 && !(shown < 24 && size < 5 && total_results > size * 20) {
            break;
        }
    }
    if hide_when_empty && first_page_empty {
        return html! {};
    }
    let shown = visible(ctx, titles, true);
    let mut cards: Vec<Markup> = shown
        .iter()
        .filter(|r| blocklist || r["mediaInfo"]["status"].as_i64() != Some(status::BLOCKLISTED))
        .filter_map(|r| result_card(ctx, r, false))
        .collect();
    if let Some(href) = link
        && shown.len() > 20
    {
        let posters: Vec<Option<String>> = shown[20..shown.len().min(24)]
            .iter()
            .map(|r| r["posterPath"].as_str().map(str::to_string))
            .collect();
        cards.push(show_more_card(ctx, href, &posters));
    }
    html! {
        (slider_header(title, link))
        (slider(ctx, key, &cards, None))
    }
}

/// ListView: the grid of cards on the browse and search pages, with a way to see more
pub fn list_view(ctx: &Ctx, results: &[Value], next_page: Option<String>) -> Markup {
    let lang = ctx.lang();
    let blocklist = blocklist_visible(ctx);
    let cards: Vec<Markup> = results
        .iter()
        .filter(|r| blocklist || r["mediaInfo"]["status"].as_i64() != Some(status::BLOCKLISTED))
        .filter_map(|r| result_card(ctx, r, true))
        .collect();
    html! {
        @if cards.is_empty() {
            div class="mt-64 w-full text-center text-2xl text-gray-400" { (t!(lang, "i18n.noresults")) }
        }
        ul role="list" class="cards-vertical" {
            @for c in &cards { li { (c) } }
        }
        @if let Some(href) = next_page.filter(|_| !cards.is_empty()) {
            div class="mt-6 flex justify-center" {
                a href=(href) class=(crate::ui::button(crate::ui::Kind::Default, crate::ui::Size::Medium)) data-load-more {
                    span { (t!(lang, "i18n.loadmore")) }
                }
            }
        }
    }
}
