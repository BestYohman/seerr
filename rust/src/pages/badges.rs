//! Badge, StatusBadge and DownloadBlock; and dates, which the browser writes
//! out in the page's language (as Seerr's pages do with Intl).

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::Ctx;
use super::cards::status;
use crate::permissions::Permission;
use crate::{t, tt};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BadgeKind {
    Default,
    Primary,
    Danger,
    Warning,
    Success,
    Dark,
    Light,
}

pub fn badge_class(kind: BadgeKind, link: bool, extra: &str) -> String {
    let mut c = String::from(
        "px-2 inline-flex text-xs leading-5 font-semibold rounded-full whitespace-nowrap ",
    );
    c.push_str(if link {
        "transition cursor-pointer !no-underline "
    } else {
        "cursor-default "
    });
    c.push_str(match (kind, link) {
        (BadgeKind::Danger, false) => "bg-red-800 border-red-500 border !text-red-50",
        (BadgeKind::Danger, true) => {
            "bg-red-800 border-red-500 border !text-red-50 hover:bg-red-700"
        }
        (BadgeKind::Warning, false) => "bg-yellow-800 border-yellow-600 border !text-yellow-50",
        (BadgeKind::Warning, true) => {
            "bg-yellow-800 border-yellow-600 border !text-yellow-50 hover:bg-yellow-700"
        }
        (BadgeKind::Success, false) => "bg-green-800 border border-green-600 !text-green-50",
        (BadgeKind::Success, true) => {
            "bg-green-800 border border-green-600 !text-green-50 hover:bg-green-700"
        }
        (BadgeKind::Dark, false) => "bg-gray-900 !text-gray-400",
        (BadgeKind::Dark, true) => "bg-gray-900 !text-gray-400 hover:bg-gray-800",
        (BadgeKind::Light, false) => "bg-gray-700 !text-gray-300",
        (BadgeKind::Light, true) => "bg-gray-700 !text-gray-300 hover:bg-gray-600",
        (_, false) => "bg-indigo-700 border border-indigo-500 !text-indigo-50",
        (_, true) => "bg-indigo-700 border border-indigo-500 !text-indigo-50 hover:bg-indigo-600",
    });
    if !extra.is_empty() {
        c.push(' ');
        c.push_str(extra);
    }
    c
}

/// Badge
pub fn badge(kind: BadgeKind, href: Option<&str>, extra: &str, content: Markup) -> Markup {
    match href {
        Some(h) if h.contains("://") => html! {
            a href=(h) target="_blank" rel="noopener noreferrer" class=(badge_class(kind, true, extra)) { (content) }
        },
        Some(h) => html! { a href=(h) class=(badge_class(kind, true, extra)) { (content) } },
        None => html! { span class=(badge_class(kind, false, extra)) { (content) } },
    }
}

/// A date or time, written out by the browser in the page's language.
/// style: "relative", "date", "datetime" or "time"
pub fn time(value: &str, style: &str) -> Markup {
    html! {
        // "contents", so the text runs on with the words around it in a flex row
        time class="contents" datetime=(value) data-fmt=(style) { (value.get(..10).unwrap_or(value)) }
    }
}

const SPINNER: &str = r#"<svg class="ml-1 h-3 w-3 animate-spin" viewBox="0 0 24 24" fill="none" aria-hidden="true"><circle cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4" opacity="0.25"></circle><path fill="currentColor" d="M4 12a8 8 0 018-8v4a4 4 0 00-4 4H4z" opacity="0.75"></path></svg>"#;

fn progress(item: &Value) -> i64 {
    let size = item["size"].as_f64().unwrap_or(0.0);
    let left = item["sizeLeft"].as_f64().unwrap_or(0.0);
    if size > 0.0 {
        (((size - left) / size) * 100.0).round() as i64
    } else {
        0
    }
}

/// DownloadBlock
pub fn download_block(ctx: &Ctx, item: &Value, title: &str, is4k: bool) -> Markup {
    let lang = ctx.lang();
    let admin = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(Permission::Admin));
    let name = if admin {
        item["title"].as_str().unwrap_or("").to_string()
    } else if item["episode"].is_object() {
        tt!(
            lang,
            "components.DownloadBlock.formattedTitle",
            title = title,
            seasonNumber = item["episode"]["seasonNumber"].as_i64().unwrap_or(0),
            episodeNumber = item["episode"]["episodeNumber"].as_i64().unwrap_or(0)
        )
    } else {
        title.to_string()
    };
    let pct = progress(item);
    html! {
        div class="p-4" {
            div class="mb-2 w-56 truncate text-sm sm:w-80 md:w-full" { (name) }
            div class="relative mb-2 h-6 min-w-0 overflow-hidden rounded-full bg-gray-700" role="progressbar"
                aria-valuemin="0" aria-valuemax="100" aria-valuenow=(pct) aria-label=(name) {
                div class="h-8 bg-indigo-600 transition-all duration-200 ease-in-out" style={ "width: " (pct) "%" } {}
                div class="absolute inset-0 flex h-6 w-full items-center justify-center text-xs" { span { (pct) "%" } }
            }
            div class="flex items-center justify-between text-xs" {
                span {
                    @if is4k { (badge(BadgeKind::Warning, None, "mr-2", html! { "4K" })) }
                    (badge(BadgeKind::Default, None, "capitalize", html! { (item["status"].as_str().unwrap_or("")) }))
                }
                span {
                    @if let Some(eta) = item["estimatedCompletionTime"].as_str() {
                        (t!(lang, "components.DownloadBlock.estimatedtime", time = ""))
                        (time(eta, "relative"))
                    }
                }
            }
        }
    }
}

/// The downloads that belong to a request (getRequestDownloadStatus)
pub fn request_downloads(downloads: &Value, seasons: &[i64]) -> Vec<Value> {
    let list = downloads.as_array().cloned().unwrap_or_default();
    if seasons.is_empty() {
        return list;
    }
    list.into_iter()
        .filter(|d| {
            d["episode"]["seasonNumber"]
                .as_i64()
                .is_none_or(|s| seasons.contains(&s))
        })
        .collect()
}

pub struct StatusBadge<'a> {
    pub status: i64,
    pub downloads: &'a [Value],
    pub title: &'a str,
    pub in_progress: bool,
    pub is4k: bool,
    pub tmdb_id: Option<i64>,
    pub media_type: Option<&'a str>,
    pub plex_url: Option<&'a str>,
    pub service_url: Option<&'a str>,
    /// One title for each download, for a collection
    pub titles: Option<&'a [String]>,
    /// "Partially Blocklisted" in place of "Blocklisted"
    pub label_override: Option<&'a str>,
}

/// StatusBadge
pub fn status_badge(ctx: &Ctx, b: StatusBadge<'_>) -> Markup {
    let lang = ctx.lang();
    let user = ctx.viewer.user.as_ref();
    let movie = b.media_type == Some("movie");
    let can_play = user.is_some_and(|u| {
        if b.is4k {
            u.has_any(&[
                Permission::Request4k,
                if movie {
                    Permission::Request4kMovie
                } else {
                    Permission::Request4kTv
                },
            ])
        } else {
            u.has_any(&[
                Permission::Request,
                if movie {
                    Permission::RequestMovie
                } else {
                    Permission::RequestTv
                },
            ])
        }
    });
    let four_k_on = !b.is4k || {
        let key = if movie { "radarr" } else { "sonarr" };
        ctx.app
            .settings
            .value(&format!("/{key}"))
            .as_array()
            .is_some_and(|l| {
                l.iter()
                    .any(|s| s["is4k"] == true && s["isDefault"] == true)
            })
    };
    let mut link: Option<String> = None;
    let mut link_text = String::new();
    if b.media_type.is_some() && b.plex_url.is_some() && can_play && four_k_on {
        link = b.plex_url.map(str::to_string);
        let server = match ctx.app.settings.media_server() {
            crate::settings::MediaServerType::Emby => "Emby",
            crate::settings::MediaServerType::Plex => "Plex",
            _ => "Jellyfin",
        };
        link_text = tt!(
            lang,
            "components.StatusBadge.playonplex",
            mediaServerName = server
        );
    } else if user.is_some_and(|u| u.has_permission(Permission::ManageRequests)) {
        if let (Some(mt), Some(id)) = (b.media_type, b.tmdb_id) {
            link = Some(format!("/{mt}/{id}?manage=1"));
            let kind = tt!(
                lang,
                if mt == "movie" {
                    "i18n.movie"
                } else {
                    "i18n.tvshow"
                }
            );
            link_text = tt!(lang, "components.StatusBadge.managemedia", mediaType = kind);
        } else if user.is_some_and(|u| u.has_permission(Permission::Admin))
            && let Some(url) = b.service_url
        {
            link = Some(url.to_string());
            link_text = tt!(
                lang,
                "components.StatusBadge.openinarr",
                arr = if movie { "Radarr" } else { "Sonarr" }
            );
        }
    }
    let worded = |key: &str| {
        let s = tt!(lang, key);
        if b.is4k {
            tt!(lang, "components.StatusBadge.status4k", status = s)
        } else {
            tt!(lang, "components.StatusBadge.status", status = s)
        }
    };
    let episode_note = || -> Option<String> {
        let first = b.downloads.first()?;
        if b.media_type != Some("tv") || !first["episode"].is_object() {
            return None;
        }
        let same = b.downloads.len() > 1
            && b.downloads.iter().all(|d| {
                d["downloadId"]
                    .as_str()
                    .is_some_and(|id| Some(id) == first["downloadId"].as_str())
            });
        let season = first["episode"]["seasonNumber"].as_i64().unwrap_or(0);
        Some(if same {
            tt!(
                lang,
                "components.StatusBadge.seasonnumber",
                seasonNumber = season
            )
        } else {
            tt!(
                lang,
                "components.StatusBadge.seasonepisodenumber",
                seasonNumber = season,
                episodeNumber = first["episode"]["episodeNumber"].as_i64().unwrap_or(0)
            )
        })
    };
    // A season pack is one download: Seerr shows it once
    let one_download = b.media_type == Some("tv")
        && b.downloads.len() > 1
        && b.downloads.iter().all(|d| {
            d["downloadId"].as_str().is_some_and(|id| {
                !id.is_empty() && Some(id) == b.downloads[0]["downloadId"].as_str()
            })
        });
    let title_at = |i: usize| match b.titles {
        Some(list) => list.get(i).map(String::as_str).unwrap_or(""),
        None => b.title,
    };
    let downloads_detail = || {
        html! {
            @if b.in_progress && !b.downloads.is_empty() {
                details class="relative inline-block" {
                    summary class="sr-only" { (link_text) }
                    div class="absolute z-50 mt-1 max-h-96 w-96 overflow-y-auto rounded-md bg-gray-800 ring-1 ring-gray-700" {
                        @if one_download {
                            (download_block(ctx, &b.downloads[0], title_at(0), b.is4k))
                        } @else {
                            ul { @for (i, d) in b.downloads.iter().enumerate() { li class="border-b border-gray-700 last:border-b-0" { (download_block(ctx, d, title_at(i), b.is4k)) } } }
                        }
                    }
                }
            }
        }
    };
    let progress_badge = |kind: BadgeKind, key_done: &str| {
        let text = worded(if b.in_progress {
            "i18n.processing"
        } else {
            key_done
        });
        let bar = match b.status {
            status::DELETED => "bg-red-600/80",
            status::PROCESSING => "bg-indigo-500/80",
            _ => "bg-green-500/80",
        };
        let extra = if b.in_progress {
            "relative !bg-gray-700/80 !px-0 hover:!bg-gray-700 overflow-hidden"
        } else {
            "overflow-hidden"
        };
        let pct = b.downloads.first().map(progress).unwrap_or(0);
        let inner = html! {
            @if b.in_progress {
                div class={ "absolute left-0 top-0 z-10 flex h-full " (bar) " transition-all duration-200 ease-in-out" } style={ "width: " (pct) "%" } {}
            }
            div class={ "relative z-20 flex items-center " (if b.in_progress { "px-2" } else { "" }) } {
                span { (text) }
                @if b.in_progress {
                    @if let Some(n) = episode_note() { span class="ml-1" { (n) } }
                    (PreEscaped(SPINNER))
                }
            }
        };
        html! {
            span class="inline-flex items-center" title=(link_text) {
                (badge(kind, link.as_deref(), extra, inner))
                (downloads_detail())
            }
        }
    };
    match b.status {
        status::AVAILABLE => progress_badge(BadgeKind::Success, "i18n.available"),
        status::PARTIALLY_AVAILABLE => {
            progress_badge(BadgeKind::Success, "i18n.partiallyavailable")
        }
        status::PROCESSING => progress_badge(BadgeKind::Primary, "i18n.requested"),
        status::DELETED => progress_badge(BadgeKind::Danger, "i18n.deleted"),
        status::PENDING => {
            html! { span title=(link_text) { (badge(BadgeKind::Warning, link.as_deref(), "", html! { (worded("i18n.pending")) })) } }
        }
        status::BLOCKLISTED => {
            html! { span title=(link_text) { (badge(BadgeKind::Danger, link.as_deref(), "", html! { (match b.label_override {
                Some(l) => if b.is4k { tt!(lang, "components.StatusBadge.status4k", status = l) } else { tt!(lang, "components.StatusBadge.status", status = l) },
                None => worded("i18n.blocklisted"),
            }) })) } }
        }
        _ => html! {},
    }
}
