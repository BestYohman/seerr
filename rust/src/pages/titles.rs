//! The movie and series pages (MovieDetails, TvDetails) and what is on
//! them: the status badges, the buttons to play, request, report and manage,
//! the facts, the seasons, the cast and the rows of similar titles.

use axum::extract::Path;
use axum::response::{IntoResponse, Redirect, Response};
use maud::{Markup, html};
use serde_json::Value;

use super::badges::{self, BadgeKind, StatusBadge};
use super::cards::{self, status};
use super::discover::request_status;
use super::widgets::{self, ExternalLinks, Look, MainButton, MenuItem, Size};
use super::{Ctx, layout};
use crate::icons::{self, outline, solid};
use crate::permissions::Permission;
use crate::{t, tt};

const FLAGS_CSS: &str = include_str!("../../assets/flags.css");
const ANIME_KEYWORD_ID: i64 = 210024;

fn has_flag(code: &str) -> bool {
    code.len() == 2 && FLAGS_CSS.contains(&format!(".flag\\:{code}{{"))
}

fn user_has(ctx: &Ctx, list: &[Permission]) -> bool {
    ctx.viewer.user.as_ref().is_some_and(|u| u.has_any(list))
}

/// movie4kEnabled / series4kEnabled: a default 4K server is set up
pub fn four_k_enabled(ctx: &Ctx, media_type: &str) -> bool {
    let key = if media_type == "movie" {
        "/radarr"
    } else {
        "/sonarr"
    };
    ctx.app.settings.value(key).as_array().is_some_and(|l| {
        l.iter()
            .any(|s| s["is4k"] == true && s["isDefault"] == true)
    })
}

/// The region of the user, else of the settings, else US
fn region(ctx: &Ctx, streaming: bool) -> String {
    let own = ctx
        .viewer
        .user
        .as_ref()
        .and_then(|u| u.settings.as_ref())
        .and_then(|s| {
            if streaming {
                s.streaming_region.clone()
            } else {
                s.discover_region.clone()
            }
        });
    own.filter(|r| !r.is_empty())
        .or_else(|| {
            let r = ctx.app.settings.str(if streaming {
                "/main/streamingRegion"
            } else {
                "/main/discoverRegion"
            });
            (!r.is_empty()).then_some(r)
        })
        .unwrap_or_else(|| "US".into())
}

/// useDeepLinks: Plex's own app links on iPhones and iPads
fn deep_links(ctx: &Ctx, media: &Value) -> (Option<String>, Option<String>) {
    let ua = ctx
        .headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ios = ["iPad", "iPhone", "iPod"].iter().any(|d| ua.contains(d));
    let pick = |k: &str| {
        media[k]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    if ctx.app.settings.i64("/main/mediaServerType") == 1 && ios {
        (pick("iOSPlexUrl"), pick("iOSPlexUrl4k"))
    } else {
        (pick("mediaUrl"), pick("mediaUrl4k"))
    }
}

/// globalMessages.delimitedlist, folded over the items
fn delimited(lang: &str, items: Vec<Markup>) -> Markup {
    let mut iter = items.into_iter();
    let Some(mut out) = iter.next() else {
        return html! {};
    };
    for next in iter {
        out = t!(lang, "i18n.delimitedlist", a = out, b = next);
    }
    out
}

fn backdrop(ctx: &Ctx, path: Option<&str>) -> Markup {
    html! {
        @if let Some(p) = path {
            div class="media-page-bg-image" {
                img src=(ctx.tmdb_image("w1920_and_h800_multi_faces", p)) alt="" class="absolute inset-0 h-full w-full object-cover";
                div class="absolute inset-0" style="background-image: linear-gradient(180deg, rgba(17, 24, 39, 0.47) 0%, rgba(17, 24, 39, 1) 100%)" {}
            }
        }
    }
}

fn poster(ctx: &Ctx, path: Option<&str>) -> Markup {
    let src = match path {
        Some(p) => ctx.tmdb_image("w600_and_h900_bestv2", p),
        None => "/images/seerr_poster_not_found.png".to_string(),
    };
    html! {
        div class="media-poster" {
            img src=(src) alt="" width="600" height="900" style="width: 100%; height: auto";
        }
    }
}

fn attributes(items: Vec<Markup>) -> Markup {
    html! {
        span class="media-attributes" {
            @for (i, item) in items.iter().enumerate() {
                @if i > 0 { span { "|" } }
                span { (item) }
            }
        }
    }
}

fn downloads(media: &Value, key: &str) -> Vec<Value> {
    media[key].as_array().cloned().unwrap_or_default()
}

fn status_badges(
    ctx: &Ctx,
    media: &Value,
    title: &str,
    media_type: &str,
    urls: &(Option<String>, Option<String>),
) -> Markup {
    let dl = downloads(media, "downloadStatus");
    let dl4k = downloads(media, "downloadStatus4k");
    let tmdb_id = media["tmdbId"].as_i64();
    let show4k = four_k_enabled(ctx, media_type)
        && user_has(
            ctx,
            &[
                Permission::ManageRequests,
                Permission::Request4k,
                if media_type == "movie" {
                    Permission::Request4kMovie
                } else {
                    Permission::Request4kTv
                },
            ],
        );
    html! {
        div class="media-status" {
            (badges::status_badge(ctx, StatusBadge {
                status: media["status"].as_i64().unwrap_or(0),
                downloads: &dl,
                title,
                in_progress: !dl.is_empty(),
                is4k: false,
                tmdb_id,
                media_type: Some(media_type),
                plex_url: urls.0.as_deref(),
                service_url: media["serviceUrl"].as_str(),
                titles: None,
                label_override: None,
            }))
            @if show4k {
                (badges::status_badge(ctx, StatusBadge {
                    status: media["status4k"].as_i64().unwrap_or(0),
                    downloads: &dl4k,
                    title,
                    in_progress: !dl4k.is_empty(),
                    is4k: true,
                    tmdb_id,
                    media_type: Some(media_type),
                    plex_url: urls.1.as_deref(),
                    service_url: media["serviceUrl4k"].as_str(),
                    titles: None,
                    label_override: None,
                }))
            }
        }
    }
}

/// The links of the play button: the media server and the trailer
fn media_links(
    ctx: &Ctx,
    data: &Value,
    media_type: &str,
    urls: &(Option<String>, Option<String>),
) -> Vec<(String, String, Markup)> {
    let lang = ctx.lang();
    let scope = if media_type == "movie" {
        "components.MovieDetails"
    } else {
        "components.TvDetails"
    };
    let server = widgets::media_server_name(ctx);
    let mut links = Vec::new();
    let movie = media_type == "movie";
    if let Some(u) = &urls.0
        && user_has(
            ctx,
            &[
                Permission::Request,
                if movie {
                    Permission::RequestMovie
                } else {
                    Permission::RequestTv
                },
            ],
        )
    {
        links.push((
            tt!(lang, &format!("{scope}.play"), mediaServerName = server),
            u.clone(),
            icons::solid(solid::PLAY, ""),
        ));
    }
    if let Some(u) = &urls.1
        && four_k_enabled(ctx, media_type)
        && user_has(
            ctx,
            &[
                Permission::Request4k,
                if movie {
                    Permission::Request4kMovie
                } else {
                    Permission::Request4kTv
                },
            ],
        )
    {
        links.push((
            tt!(lang, &format!("{scope}.play4k"), mediaServerName = server),
            u.clone(),
            icons::solid(solid::PLAY, ""),
        ));
    }
    // The largest trailer; the last one when sizes are equal
    let mut trailer: Option<&Value> = None;
    for v in data["relatedVideos"].as_array().into_iter().flatten() {
        if v["type"] == "Trailer"
            && trailer.is_none_or(|t| {
                v["size"].as_f64().unwrap_or(0.0) >= t["size"].as_f64().unwrap_or(0.0)
            })
        {
            trailer = Some(v);
        }
    }
    if let Some(v) = trailer {
        let youtube = ctx.app.settings.str("/main/youtubeUrl");
        let url = if v["site"] == "YouTube" && !youtube.is_empty() {
            Some(format!("{youtube}{}", v["key"].as_str().unwrap_or("")))
        } else {
            v["url"].as_str().map(str::to_string)
        };
        if let Some(url) = url.filter(|u| !u.is_empty()) {
            links.push((
                tt!(lang, &format!("{scope}.watchtrailer")),
                url,
                icons::solid(solid::FILM, ""),
            ));
        }
    }
    links
}

/// PlayButton
fn play_button(ctx: &Ctx, links: Vec<(String, String, Markup)>) -> Markup {
    let mut iter = links.into_iter();
    let Some((text, url, icon)) = iter.next() else {
        return html! {};
    };
    let items = iter
        .map(|(text, href, icon)| MenuItem::Link {
            href,
            new_tab: true,
            content: html! { (icon) span { (text) } },
        })
        .collect();
    widgets::button_with_dropdown(
        ctx,
        true,
        MainButton::Link {
            href: url,
            new_tab: true,
        },
        html! { (icon) span { (text) } },
        items,
        "",
    )
}

/// The requests still waiting for approval
fn pending(media: &Value, is4k: bool) -> Vec<Value> {
    media["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["status"] == request_status::PENDING && r["is4k"].as_bool() == Some(is4k))
        .cloned()
        .collect()
}

/// RequestButton
pub fn request_button(
    ctx: &Ctx,
    media_type: &str,
    tmdb_id: i64,
    media: &Value,
    show_complete: bool,
    show_complete_4k: bool,
) -> Markup {
    let lang = ctx.lang();
    let Some(user) = ctx.viewer.user.as_ref() else {
        return html! {};
    };
    let movie = media_type == "movie";
    let manage = user.has_permission(Permission::ManageRequests);
    let back = urlencoding::encode(&ctx.here()).into_owned();
    let request_page = format!("/{media_type}/{tmdb_id}/request");
    let active = pending(media, false);
    let active4k = pending(media, true);
    let mine = |list: &[Value]| {
        list.iter()
            .find(|r| r["requestedBy"]["id"].as_i64() == Some(user.id))
            .or_else(|| list.first())
            .cloned()
    };
    let active_request = mine(&active);
    let active_request4k = mine(&active4k);
    let has_media = media.is_object();
    let media_status = media["status"].as_i64().unwrap_or(0);
    let media_status4k = media["status4k"].as_i64().unwrap_or(0);

    enum Act {
        Link(String),
        Post(&'static str, String),
    }
    let mut buttons: Vec<(Act, String, Markup)> = Vec::new();
    let check = icons::solid(solid::CHECK, "");
    let cross = icons::solid(solid::X_MARK, "");
    let info = icons::solid(solid::INFORMATION_CIRCLE, "");
    let tray = icons::solid(solid::ARROW_DOWN_TRAY, "");
    let ids = |list: &[Value]| {
        list.iter()
            .filter_map(|r| r["id"].as_i64())
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    for (four, req, list) in [
        (false, &active_request, &active),
        (true, &active_request4k, &active4k),
    ] {
        let Some(req) = req else { continue };
        let id = req["id"].as_i64().unwrap_or(0);
        let sfx = if four { "4k" } else { "" };
        if req["requestedBy"]["id"].as_i64() == Some(user.id) || (list.len() == 1 && manage) {
            buttons.push((
                Act::Link(format!(
                    "{request_page}?edit={id}{}&back={back}",
                    if four { "&is4k=1" } else { "" }
                )),
                tt!(lang, &format!("components.RequestButton.viewrequest{sfx}")),
                info.clone(),
            ));
        }
        if manage && movie {
            buttons.push((
                Act::Post("request-approve", id.to_string()),
                tt!(
                    lang,
                    &format!("components.RequestButton.approverequest{sfx}")
                ),
                check.clone(),
            ));
            buttons.push((
                Act::Post("request-decline", id.to_string()),
                tt!(
                    lang,
                    &format!("components.RequestButton.declinerequest{sfx}")
                ),
                cross.clone(),
            ));
        } else if manage && !movie && !list.is_empty() {
            let n = list.len() as i64;
            let (a, d) = if four {
                ("approve4krequests", "decline4krequests")
            } else {
                ("approverequests", "declinerequests")
            };
            buttons.push((
                Act::Post("requests-approve", ids(list)),
                tt!(
                    lang,
                    &format!("components.RequestButton.{a}"),
                    requestCount = n
                ),
                check.clone(),
            ));
            buttons.push((
                Act::Post("requests-decline", ids(list)),
                tt!(
                    lang,
                    &format!("components.RequestButton.{d}"),
                    requestCount = n
                ),
                cross.clone(),
            ));
        }
    }
    let can = |list: &[Permission]| user.has_any(list);
    if (!has_media
        || media_status == status::UNKNOWN
        || (media_status == status::DELETED && active_request.is_none()))
        && can(&[
            Permission::Request,
            if movie {
                Permission::RequestMovie
            } else {
                Permission::RequestTv
            },
        ])
    {
        buttons.push((
            Act::Link(format!("{request_page}?back={back}")),
            tt!(lang, "i18n.request"),
            tray.clone(),
        ));
    } else if !movie
        && active_request
            .as_ref()
            .is_none_or(|r| r["requestedBy"]["id"].as_i64() != Some(user.id))
        && can(&[Permission::Request, Permission::RequestTv])
        && has_media
        && media_status != status::BLOCKLISTED
        && !show_complete
    {
        buttons.push((
            Act::Link(format!("{request_page}?back={back}")),
            tt!(lang, "components.RequestButton.requestmore"),
            tray.clone(),
        ));
    }
    let four_on = four_k_enabled(ctx, media_type);
    if (!has_media
        || media_status4k == status::UNKNOWN
        || (media_status4k == status::DELETED && active_request4k.is_none()))
        && can(&[
            Permission::Request4k,
            if movie {
                Permission::Request4kMovie
            } else {
                Permission::Request4kTv
            },
        ])
        && four_on
    {
        buttons.push((
            Act::Link(format!("{request_page}?is4k=1&back={back}")),
            tt!(lang, "i18n.request4k"),
            tray.clone(),
        ));
    } else if !movie
        && active_request4k
            .as_ref()
            .is_none_or(|r| r["requestedBy"]["id"].as_i64() != Some(user.id))
        && can(&[Permission::Request4k, Permission::Request4kTv])
        && has_media
        && media_status4k != status::BLOCKLISTED
        && !show_complete_4k
        && four_on
    {
        buttons.push((
            Act::Link(format!("{request_page}?is4k=1&back={back}")),
            tt!(lang, "components.RequestButton.requestmore4k"),
            tray,
        ));
    }
    let mut iter = buttons.into_iter();
    let Some((act, text, icon)) = iter.next() else {
        return html! {};
    };
    let to_main = |act: Act| match act {
        Act::Link(href) => MainButton::Link {
            href,
            new_tab: false,
        },
        Act::Post(action, id) => MainButton::Action {
            action: action.to_string(),
            fields: vec![(
                if action.starts_with("requests-") {
                    "ids"
                } else {
                    "id"
                }
                .to_string(),
                id,
            )],
        },
    };
    let items = iter
        .map(|(act, text, icon)| {
            let content = html! { (icon) span { (text) } };
            match act {
                Act::Link(href) => MenuItem::Link {
                    href,
                    new_tab: false,
                    content,
                },
                Act::Post(action, id) => MenuItem::Action {
                    action: action.to_string(),
                    fields: vec![(
                        if action.starts_with("requests-") {
                            "ids"
                        } else {
                            "id"
                        }
                        .to_string(),
                        id,
                    )],
                    content,
                },
            }
        })
        .collect();
    widgets::button_with_dropdown(
        ctx,
        false,
        to_main(act),
        html! { (icon) span { (text) } },
        items,
        "ml-2",
    )
}

struct ActionsFor<'a> {
    media_type: &'a str,
    id: i64,
    title: &'a str,
    media: &'a Value,
    on_watchlist: bool,
    links: Vec<(String, String, Markup)>,
    show_complete: bool,
    show_complete_4k: bool,
}

fn actions(ctx: &Ctx, a: ActionsFor<'_>) -> Markup {
    let lang = ctx.lang();
    let movie = a.media_type == "movie";
    let scope = if movie {
        "components.MovieDetails"
    } else {
        "components.TvDetails"
    };
    let user = ctx.viewer.user.as_ref();
    let media = a.media;
    let st = media["status"].as_i64().unwrap_or(0);
    let st4k = media["status4k"].as_i64().unwrap_or(0);
    let back = urlencoding::encode(&ctx.here()).into_owned();
    let fields = vec![
        ("tmdbId", a.id.to_string()),
        ("mediaType", a.media_type.to_string()),
        ("title", a.title.to_string()),
    ];
    let show_hide = user_has(ctx, &[Permission::ManageBlocklist])
        && ![
            status::PROCESSING,
            status::AVAILABLE,
            status::PARTIALLY_AVAILABLE,
            status::PENDING,
            status::BLOCKLISTED,
        ]
        .contains(&st);
    let four_on = four_k_enabled(ctx, a.media_type);
    let available = if movie {
        st == status::AVAILABLE
            || (four_on
                && user_has(ctx, &[Permission::Request4k, Permission::Request4kMovie])
                && st4k == status::AVAILABLE)
    } else {
        st == status::AVAILABLE
            || st == status::PARTIALLY_AVAILABLE
            || (four_on
                && user_has(ctx, &[Permission::Request4k, Permission::Request4kTv])
                && (st4k == status::AVAILABLE || st4k == status::PARTIALLY_AVAILABLE))
    };
    let can_report =
        available && user_has(ctx, &[Permission::CreateIssues, Permission::ManageIssues]);
    let can_manage = user.is_some_and(|u| u.has_permission(Permission::ManageRequests))
        && media.is_object()
        && (!movie
            || media["jellyfinMediaId"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
            || media["jellyfinMediaId4k"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
            || st != status::UNKNOWN
            || st4k != status::UNKNOWN);
    let open_issues = media["issues"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["status"] == 1)
        .count();
    let show_dot =
        open_issues > 0 && user_has(ctx, &[Permission::ManageIssues, Permission::ViewIssues]);
    let manage_label = tt!(
        lang,
        &format!(
            "{scope}.{}",
            if movie { "managemovie" } else { "manageseries" }
        )
    );
    let report_label = tt!(lang, &format!("{scope}.reportissue"));
    let hide_label = tt!(lang, "i18n.addToBlocklist");
    html! {
        div class="media-actions" {
            @if show_hide {
                a href={ "/" (a.media_type) "/" (a.id) "/blocklist?back=" (back) } class=(widgets::button_class(Look::Ghost, Size::Md, "z-40 mr-2"))
                    aria-label=(hide_label) data-tip=(hide_label) {
                    span class="flex items-center" { (icons::line(outline::EYE_SLASH, "")) }
                }
            }
            @if st != status::BLOCKLISTED && user.is_some_and(|u| u.user_type != crate::user::UserType::Plex as i64) {
                @if a.on_watchlist {
                    @let label = tt!(lang, &format!("{scope}.removefromwatchlist"));
                    (widgets::action_button(ctx, widgets::ActionButton {
                        action: "watchlist-remove", fields: fields.clone(), label: &label,
                        look: Look::Default, extra: "z-40 mr-2", content: icons::line(outline::MINUS_CIRCLE, ""), icon_only: true,
                    }))
                } @else {
                    @let label = tt!(lang, &format!("{scope}.addtowatchlist"));
                    (widgets::action_button(ctx, widgets::ActionButton {
                        action: "watchlist-add", fields: fields.clone(), label: &label,
                        look: Look::Ghost, extra: "z-40 mr-2", content: icons::line(outline::STAR, "text-amber-300"), icon_only: true,
                    }))
                }
            }
            div class="z-20" { (play_button(ctx, a.links)) }
            (request_button(ctx, a.media_type, a.id, media, a.show_complete, a.show_complete_4k))
            @if can_report {
                a href={ "/" (a.media_type) "/" (a.id) "/issue?back=" (back) } class=(widgets::button_class(Look::Warning, Size::Md, "ml-2 first:ml-0"))
                    aria-label=(report_label) data-tip=(report_label) {
                    span class="flex items-center" { (icons::line(outline::EXCLAMATION_TRIANGLE, "")) }
                }
            }
            @if can_manage {
                a href={ "/" (a.media_type) "/" (a.id) "/manage?back=" (back) } class=(widgets::button_class(Look::Ghost, Size::Md, "relative ml-2 first:ml-0"))
                    aria-label=(manage_label) data-tip=(manage_label) {
                    span class="flex items-center" {
                        (icons::line(outline::COG, "!mr-0"))
                        @if show_dot {
                            div class="absolute -right-1 -top-1 h-3 w-3 rounded-full bg-red-600" {}
                            div class="absolute -right-1 -top-1 h-3 w-3 animate-ping rounded-full bg-red-600" {}
                        }
                    }
                }
            }
        }
    }
}

const PRIORITY_JOBS: [&str; 10] = [
    "Director",
    "Creator",
    "Screenplay",
    "Writer",
    "Composer",
    "Editor",
    "Producer",
    "Co-Producer",
    "Executive Producer",
    "Animation",
];

/// sortCrewPriority
fn sorted_crew(crew: &Value) -> Vec<Value> {
    let mut list: Vec<Value> = crew
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| PRIORITY_JOBS.contains(&p["job"].as_str().unwrap_or("")))
        .cloned()
        .collect();
    let score = |p: &Value| {
        let job = p["job"].as_str().unwrap_or("");
        PRIORITY_JOBS
            .iter()
            .position(|j| j.contains(job))
            .unwrap_or(0)
    };
    list.sort_by_key(score);
    list
}

fn overview(
    ctx: &Ctx,
    data: &Value,
    scope: &str,
    crew: &[Value],
    media_type: &str,
    id: i64,
) -> Markup {
    let lang = ctx.lang();
    let discover = if media_type == "movie" {
        "movies"
    } else {
        "tv"
    };
    let text = data["overview"].as_str().filter(|s| !s.is_empty());
    html! {
        @if let Some(tag) = data["tagline"].as_str().filter(|s| !s.is_empty()) {
            div class="tagline" { (tag) }
        }
        h2 { (t!(lang, &format!("{scope}.overview"))) }
        p {
            @if let Some(o) = text { (o) } @else { (t!(lang, &format!("{scope}.overviewunavailable"))) }
        }
        @if !crew.is_empty() {
            ul class="media-crew" {
                @for person in crew.iter().take(6) {
                    li {
                        span { (person["job"].as_str().unwrap_or("")) }
                        a href={ "/person/" (person["id"]) } class="crew-name" { (person["name"].as_str().unwrap_or("")) }
                    }
                }
            }
            div class="mt-4 flex justify-end" {
                a href={ "/" (media_type) "/" (id) "/crew" } class="flex items-center text-gray-400 transition duration-300 hover:text-gray-100" {
                    span { (t!(lang, &format!("{scope}.viewfullcrew"))) }
                    (icons::line(outline::ARROW_RIGHT_CIRCLE, "ml-1.5 inline-block h-5 w-5"))
                }
            }
        }
        @if let Some(keywords) = data["keywords"].as_array().filter(|k| !k.is_empty()) {
            div class="mt-6" {
                @for k in keywords {
                    a href={ "/discover/" (discover) "?keywords=" (k["id"]) } class="mb-2 mr-2 inline-flex last:mr-0" {
                        (widgets::tag(html! { (k["name"].as_str().unwrap_or("")) }, None))
                    }
                }
            }
        }
    }
}

fn compact(n: f64) -> String {
    let (v, s) = if n >= 1e9 {
        (n / 1e9, "B")
    } else if n >= 1e6 {
        (n / 1e6, "M")
    } else if n >= 1e3 {
        (n / 1e3, "K")
    } else {
        (n, "")
    };
    let rounded = (v * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{}{s}", rounded as i64)
    } else {
        format!("{rounded:.1}{s}")
    }
}

fn rating_link(href: &str, label: &str, icon: Markup, value: String) -> Markup {
    html! {
        a href=(href) class="media-rating" target="_blank" rel="noreferrer" data-tip=(label) {
            span class="sr-only" { (label) " " }
            (icon)
            span { (value) }
        }
    }
}

/// The ratings at the top of the facts
fn ratings(
    ctx: &Ctx,
    data: &Value,
    rt: &Value,
    imdb: &Value,
    media_type: &str,
    scope: &str,
) -> Markup {
    let lang = ctx.lang();
    let movie = media_type == "movie";
    let rt_url = rt["url"].as_str().unwrap_or("");
    let critics = rt["criticsRating"]
        .as_str()
        .filter(|s| !s.is_empty())
        .and_then(|r| {
            let score = &rt["criticsScore"];
            let ok = if movie {
                score.is_number()
            } else {
                score.as_f64().is_some_and(|s| s != 0.0)
            };
            ok.then(|| (r.to_string(), score.to_string()))
        });
    let audience = rt["audienceRating"]
        .as_str()
        .filter(|s| !s.is_empty())
        .and_then(|r| {
            rt["audienceScore"]
                .as_f64()
                .filter(|s| *s != 0.0)
                .map(|_| (r.to_string(), rt["audienceScore"].to_string()))
        });
    let imdb_score = imdb["criticsScore"]
        .as_f64()
        .filter(|s| *s != 0.0)
        .map(|_| imdb["criticsScore"].to_string());
    let votes = data["voteCount"].as_f64().is_some_and(|v| v != 0.0);
    if !(votes || critics.is_some() || audience.is_some() || imdb_score.is_some()) {
        return html! {};
    }
    let icon_class = if movie { "w-6" } else { "mr-1 w-6" };
    html! {
        div class="media-ratings" {
            @if let Some((r, score)) = &critics {
                (rating_link(rt_url, &tt!(lang, &format!("{scope}.rtcriticsscore")),
                    widgets::logo(if r == "Rotten" { "rt_rotten.svg" } else { "rt_fresh.svg" }, icon_class), format!("{score}%")))
            }
            @if let Some((r, score)) = &audience {
                (rating_link(rt_url, &tt!(lang, &format!("{scope}.rtaudiencescore")),
                    widgets::logo(if r == "Spilled" { "rt_aud_rotten.svg" } else { "rt_aud_fresh.svg" }, icon_class), format!("{score}%")))
            }
            @if let Some(score) = &imdb_score {
                (rating_link(imdb["url"].as_str().unwrap_or(""),
                    &tt!(lang, "components.MovieDetails.imdbuserscore", formattedCount = compact(imdb["criticsScoreCount"].as_f64().unwrap_or(0.0))),
                    widgets::logo("services/imdb.svg", "mr-1 w-6"), score.clone()))
            }
            @if votes {
                (rating_link(&format!("https://www.themoviedb.org/{media_type}/{}?language={lang}", data["id"]),
                    &tt!(lang, &format!("{scope}.tmdbuserscore")),
                    widgets::logo("tmdb_logo.svg", "mr-1 w-6"),
                    format!("{}%", (data["voteAverage"].as_f64().unwrap_or(0.0) * 10.0).round() as i64)))
            }
        }
    }
}

fn fact(label: Markup, value: Markup) -> Markup {
    html! {
        div class="media-fact" {
            span { (label) }
            span class="media-fact-value" { (value) }
        }
    }
}

fn long_date(date: &str) -> Markup {
    badges::time(date, "utcdate")
}

fn language_fact(ctx: &Ctx, data: &Value, scope: &str, discover: &str) -> Markup {
    let lang = ctx.lang();
    let Some(code) = data["originalLanguage"].as_str().filter(|s| !s.is_empty()) else {
        return html! {};
    };
    let fallback = data["spokenLanguages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| l["iso_639_1"] == code)
        .and_then(|l| l["name"].as_str())
        .unwrap_or(code);
    fact(
        t!(lang, &format!("{scope}.originallanguage")),
        html! {
            a href={ "/discover/" (discover) "/language/" (code) } {
                (widgets::display_name("language", code, fallback))
            }
        },
    )
}

fn countries_fact(ctx: &Ctx, data: &Value, scope: &str) -> Markup {
    let lang = ctx.lang();
    let Some(list) = data["productionCountries"]
        .as_array()
        .filter(|l| !l.is_empty())
    else {
        return html! {};
    };
    fact(
        t!(
            lang,
            &format!("{scope}.productioncountries"),
            countryCount = list.len() as i64
        ),
        html! {
            @for c in list {
                @let code = c["iso_3166_1"].as_str().unwrap_or("");
                span class="flex items-center justify-end" {
                    @if has_flag(code) {
                        span class={ "mr-1.5 text-xs leading-5 flag:" (code) } {}
                    }
                    span { (widgets::display_name("region", code, c["name"].as_str().unwrap_or(code))) }
                }
            }
        },
    )
}

fn providers_fact(ctx: &Ctx, data: &Value, scope: &str) -> Markup {
    let lang = ctx.lang();
    let region = region(ctx, true);
    let providers: Vec<Value> = data["watchProviders"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["iso_3166_1"] == region.as_str())
        .and_then(|p| p["flatrate"].as_array().cloned())
        .unwrap_or_default();
    if providers.is_empty() {
        return html! {};
    }
    html! {
        div class="media-fact flex-col gap-1" {
            span { (t!(lang, &format!("{scope}.streamingproviders"))) }
            span class="media-fact-value flex flex-row flex-wrap gap-5" {
                @for p in &providers {
                    @let name = p["name"].as_str().unwrap_or("");
                    span class="opacity-50 transition duration-300 hover:opacity-100" data-tip=(name) {
                        img src=(ctx.tmdb_image("w45/", p["logoPath"].as_str().unwrap_or("")))
                            alt=(name) width="32" height="32" class="rounded-md";
                    }
                }
            }
        }
    }
}

fn cast_slider(ctx: &Ctx, data: &Value, scope: &str, media_type: &str, id: i64) -> Markup {
    let lang = ctx.lang();
    let cast = data["credits"]["cast"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if cast.is_empty() {
        return html! {};
    }
    let cards: Vec<Markup> = cast
        .iter()
        .take(20)
        .map(|p| {
            cards::person_card(
                ctx,
                p["id"].as_i64().unwrap_or(0),
                p["name"].as_str().unwrap_or(""),
                p["profilePath"].as_str(),
                p["character"].as_str(),
                false,
            )
        })
        .collect();
    html! {
        div class="slider-header" {
            h2 class="flex min-w-0" {
                a href={ "/" (media_type) "/" (id) "/cast" } class="slider-title" {
                    span { (t!(lang, &format!("{scope}.cast"))) }
                    (icons::line(outline::ARROW_RIGHT_CIRCLE, ""))
                }
            }
        }
        (cards::slider(ctx, "cast", &cards, None))
    }
}

/// mediaRefreshInterval: the page looks again every 15 seconds while
/// something downloads, and until it turns available after that
fn refresh_attrs(media: &Value) -> (Option<&'static str>, bool) {
    let downloading = !downloads(media, "downloadStatus").is_empty()
        || !downloads(media, "downloadStatus4k").is_empty();
    let processing = std::iter::once(media)
        .chain(media["seasons"].as_array().into_iter().flatten())
        .any(|m| m["status"] == status::PROCESSING || m["status4k"] == status::PROCESSING);
    (downloading.then_some("15000"), processing)
}

fn not_loaded(ctx: &Ctx, code: u16) -> Response {
    // Seerr's page fails on the server, and Next.js shows its 500 page
    let _ = code;
    widgets::error_page(ctx, 500)
}

/// /movie/{id}
pub async fn movie(ctx: Ctx, Path(id): Path<String>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    if ctx.query_param("manage").as_deref() == Some("1") {
        return Redirect::to(&format!("/movie/{id}/manage")).into_response();
    }
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/movie/{id}"), None).await;
    if code != 200 || !data.is_object() {
        return not_loaded(&ctx, code);
    }
    let ratings_data = ctx
        .get(&format!("/movie/{id}/ratingscombined"))
        .await
        .unwrap_or(Value::Null);
    let scope = "components.MovieDetails";
    let tmdb_id = data["id"].as_i64().unwrap_or(0);
    let title = data["title"].as_str().unwrap_or("").to_string();
    let media = &data["mediaInfo"];
    let urls = deep_links(&ctx, media);
    let region = region(&ctx, false);
    let releases: Vec<Value> = data["releases"]["results"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["iso_3166_1"] == region.as_str())
        .and_then(|r| r["release_dates"].as_array().cloned())
        .unwrap_or_default();
    let mut filtered: Vec<Value> = Vec::new();
    for r in &releases {
        let ty = r["type"].as_i64().unwrap_or(0);
        if ty > 2 && ty < 6 && !filtered.iter().any(|f| f["type"] == r["type"]) {
            filtered.push(r.clone());
        }
    }
    let mut attrs = Vec::new();
    if let Some(cert) = releases
        .iter()
        .filter_map(|r| r["certification"].as_str())
        .find(|c| !c.is_empty())
    {
        attrs.push(html! { span class="rounded-md border p-0.5 py-0" { (cert) } });
    }
    if let Some(rt) = data["runtime"].as_i64().filter(|r| *r != 0) {
        attrs.push(t!(lang, &format!("{scope}.runtime"), minutes = rt));
    }
    if let Some(genres) = data["genres"].as_array().filter(|g| !g.is_empty()) {
        attrs.push(delimited(
            lang,
            genres
                .iter()
                .map(|g| html! { a href={ "/discover/movies?genre=" (g["id"]) } class="hover:underline" { (g["name"].as_str().unwrap_or("")) } })
                .collect(),
        ));
    }
    let crew = sorted_crew(&data["credits"]["crew"]);
    let companies = data["productionCompanies"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let min_studios = 3;
    let show_all = companies.len() <= min_studios + 1;
    let (refresh, processing) = refresh_attrs(media);
    let rec_title = tt!(lang, &format!("{scope}.recommendations"));
    let sim_title = tt!(lang, &format!("{scope}.similar"));
    let rec_url = format!("/movie/{id}/recommendations");
    let sim_url = format!("/movie/{id}/similar");
    let rec_link = format!("/movie/{tmdb_id}/recommendations");
    let sim_link = format!("/movie/{tmdb_id}/similar");
    let (recommendations, similar) = futures::join!(
        cards::media_slider(
            &ctx,
            "recommendations",
            &rec_title,
            &rec_url,
            Some(&rec_link),
            None,
            true
        ),
        cards::media_slider(
            &ctx,
            "similar",
            &sim_title,
            &sim_url,
            Some(&sim_link),
            None,
            true
        )
    );
    let links = media_links(&ctx, &data, "movie", &urls);
    let rt = &ratings_data["rt"];
    let content = html! {
        link rel="stylesheet" href={ "/assets/flags.css?v=" (layout::ASSET_VERSION) };
        div class="media-page" style="height: 493px" data-refresh=[refresh] data-processing=[processing.then_some("1")] {
            (backdrop(&ctx, data["backdropPath"].as_str()))
            div class="media-header" {
                (poster(&ctx, data["posterPath"].as_str()))
                div class="media-title" {
                    (status_badges(&ctx, media, &title, "movie", &urls))
                    h1 data-testid="media-title" {
                        (title) " "
                        @if let Some(y) = data["releaseDate"].as_str().filter(|d| d.len() >= 4) {
                            span class="media-year" { "(" (&y[..4]) ")" }
                        }
                    }
                    (attributes(attrs))
                }
                (actions(&ctx, ActionsFor {
                    media_type: "movie", id: tmdb_id, title: &title, media,
                    on_watchlist: data["onUserWatchlist"] == true, links,
                    show_complete: false, show_complete_4k: false,
                }))
            }
            div class="media-overview" {
                div class="media-overview-left" {
                    (overview(&ctx, &data, scope, &crew, "movie", tmdb_id))
                }
                div class="media-overview-right" {
                    @if let Some(c) = data["collection"].as_object() {
                        div class="mb-6" {
                            a href={ "/collection/" (c["id"]) } class="group relative z-0 block scale-100 transform-gpu cursor-pointer overflow-hidden rounded-lg bg-gray-800 bg-cover bg-center shadow-md ring-1 ring-gray-700 transition duration-300 hover:scale-105 hover:ring-gray-500 focus:ring-gray-500" {
                                div class="absolute inset-0 z-0" {
                                    img src=(ctx.tmdb_image("w1440_and_h320_multi_faces/", c["backdropPath"].as_str().unwrap_or(""))) alt="" class="absolute inset-0 h-full w-full object-cover";
                                    div class="absolute inset-0" style="background-image: linear-gradient(180deg, rgba(31, 41, 55, 0.47) 0%, rgba(31, 41, 55, 0.80) 100%)" {}
                                }
                                div class="relative z-10 flex h-full items-center justify-between p-4 text-gray-200 transition duration-300 group-hover:text-white" {
                                    div { (c["name"].as_str().unwrap_or("")) }
                                    span class=(widgets::button_class(Look::Default, Size::Sm, "")) aria-hidden="true" {
                                        span class="flex items-center" { (t!(lang, "i18n.view")) }
                                    }
                                }
                            }
                        }
                    }
                    div class="media-facts" {
                        (ratings(&ctx, &data, rt, &ratings_data["imdb"], "movie", scope))
                        @if let Some(orig) = data["originalTitle"].as_str().filter(|s| !s.is_empty()) {
                            @if data["originalLanguage"].as_str() != Some(lang.get(..2).unwrap_or(lang)) {
                                (fact(t!(lang, &format!("{scope}.originaltitle")), html! { (orig) }))
                            }
                        }
                        (fact(t!(lang, "i18n.status"), html! { (data["status"].as_str().unwrap_or("")) }))
                        @if !filtered.is_empty() {
                            (fact(t!(lang, &format!("{scope}.releasedate"), releaseCount = filtered.len() as i64), html! {
                                @for r in &filtered {
                                    @let (icon, tip) = match r["type"].as_i64() {
                                        Some(3) => (icons::line(outline::TICKET, "h-4 w-4"), tt!(lang, &format!("{scope}.theatricalrelease"))),
                                        Some(4) => (icons::line(outline::CLOUD, "h-4 w-4"), tt!(lang, &format!("{scope}.digitalrelease"))),
                                        _ => (maud::PreEscaped(PHYSICAL.to_string()), tt!(lang, &format!("{scope}.physicalrelease"))),
                                    };
                                    span class="flex items-center justify-end" {
                                        span data-tip=(tip) { span class="sr-only" { (tip) } (icon) }
                                        span class="ml-1.5" { (long_date(r["release_date"].as_str().unwrap_or(""))) }
                                    }
                                }
                            }))
                        } @else if let Some(d) = data["releaseDate"].as_str().filter(|s| !s.is_empty()) {
                            (fact(t!(lang, &format!("{scope}.releasedate"), releaseCount = 1), long_date(d)))
                        }
                        @if data["revenue"].as_f64().unwrap_or(0.0) > 0.0 {
                            (fact(t!(lang, &format!("{scope}.revenue")), usd(data["revenue"].as_f64().unwrap_or(0.0))))
                        }
                        @if data["budget"].as_f64().unwrap_or(0.0) > 0.0 {
                            (fact(t!(lang, &format!("{scope}.budget")), usd(data["budget"].as_f64().unwrap_or(0.0))))
                        }
                        (language_fact(&ctx, &data, scope, "movies"))
                        (countries_fact(&ctx, &data, scope))
                        @if !companies.is_empty() {
                            (fact(t!(lang, &format!("{scope}.studio"), studioCount = companies.len() as i64), html! {
                                @for (i, s) in companies.iter().enumerate() {
                                    a href={ "/discover/movies/studio/" (s["id"]) } class={ "block" (if !show_all && i >= min_studios { " hidden" } else { "" }) } data-more=[(!show_all && i >= min_studios).then_some("studios")] {
                                        (s["name"].as_str().unwrap_or(""))
                                    }
                                }
                                @if !show_all {
                                    button type="button" data-show-more="studios" aria-expanded="false"
                                        data-more-text=(tt!(lang, &format!("{scope}.showmore"))) data-less-text=(tt!(lang, &format!("{scope}.showless"))) {
                                        span class="flex items-center" {
                                            span data-more-label { (t!(lang, &format!("{scope}.showmore"))) }
                                            span data-more-icon { (icons::solid(solid::CHEVRON_DOUBLE_DOWN, "ml-1 h-4 w-4")) }
                                            span data-less-icon class="hidden" { (icons::solid(solid::CHEVRON_DOUBLE_UP, "ml-1 h-4 w-4")) }
                                        }
                                    }
                                }
                            }))
                        }
                        (providers_fact(&ctx, &data, scope))
                        div class="media-fact" {
                            (widgets::external_links(&ctx, ExternalLinks {
                                media_type: "movie",
                                tmdb_id: Some(tmdb_id),
                                tvdb_id: data["externalIds"]["tvdbId"].as_i64(),
                                imdb_id: data["externalIds"]["imdbId"].as_str(),
                                rt_url: rt["url"].as_str(),
                                media_url: media["mediaUrl"].as_str().or(media["mediaUrl4k"].as_str()),
                            }))
                        }
                    }
                }
            }
            (cast_slider(&ctx, &data, scope, "movie", tmdb_id))
            (recommendations)
            (similar)
            div class="extra-bottom-space relative" {}
        }
    };
    ctx.render(layout::page(&ctx, &title, content))
}

const PHYSICAL: &str = r#"<svg class="h-4 w-4" viewBox="0 0 24 24" xmlns="http://www.w3.org/2000/svg" aria-hidden="true"><path d="m12 2c-5.5242 0-10 4.4758-10 10 0 5.5242 4.4758 10 10 10 5.5242 0 10-4.4758 10-10 0-5.5242-4.4758-10-10-10zm0 18.065c-4.4476 0-8.0645-3.6169-8.0645-8.0645 0-4.4476 3.6169-8.0645 8.0645-8.0645 4.4476 0 8.0645 3.6169 8.0645 8.0645 0 4.4476-3.6169 8.0645-8.0645 8.0645zm0-14.516c-3.5565 0-6.4516 2.8952-6.4516 6.4516h1.2903c0-2.8468 2.3145-5.1613 5.1613-5.1613zm0 2.9032c-1.9597 0-3.5484 1.5887-3.5484 3.5484s1.5887 3.5484 3.5484 3.5484 3.5484-1.5887 3.5484-3.5484-1.5887-3.5484-3.5484-3.5484zm0 4.8387c-0.71371 0-1.2903-0.57661-1.2903-1.2903s0.57661-1.2903 1.2903-1.2903 1.2903 0.57661 1.2903 1.2903-0.57661 1.2903-1.2903 1.2903z" fill="currentColor"/></svg>"#;

fn usd(value: f64) -> Markup {
    let whole = value.round() as i64;
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    widgets::number(value, "usd", &format!("${grouped}.00"))
}

/// The seasons Seerr counts as asked for or there: getAllRequestedSeasons
fn requested_seasons(media: &Value, is4k: bool) -> Vec<i64> {
    let mut seasons: Vec<i64> = media["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            r["is4k"].as_bool() == Some(is4k)
                && r["status"] != request_status::DECLINED
                && r["status"] != request_status::COMPLETED
        })
        .flat_map(|r| {
            r["seasons"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["seasonNumber"].as_i64())
                .collect::<Vec<_>>()
        })
        .collect();
    let key = if is4k { "status4k" } else { "status" };
    let available: Vec<i64> = media["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            let st = s[key].as_i64().unwrap_or(0);
            (st == status::AVAILABLE
                || st == status::PARTIALLY_AVAILABLE
                || st == status::PROCESSING)
                && !s["seasonNumber"]
                    .as_i64()
                    .is_some_and(|n| seasons.contains(&n))
        })
        .filter_map(|s| s["seasonNumber"].as_i64())
        .collect();
    seasons.extend(available);
    seasons
}

fn season_badge(kind: BadgeKind, text: Markup, mini_status: i64, is4k: bool) -> Markup {
    html! {
        div class="hidden md:flex" { (badges::badge(kind, None, "", text)) }
        div class="flex md:hidden" { (cards::status_badge_mini(mini_status, is4k, false, false)) }
    }
}

fn newest_request(media: &Value, season: i64, is4k: bool) -> Option<&Value> {
    let mut list: Vec<&Value> = media["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            r["is4k"].as_bool() == Some(is4k)
                && r["seasons"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|s| s["seasonNumber"] == season)
        })
        .collect();
    list.sort_by(|a, b| b["createdAt"].as_str().cmp(&a["createdAt"].as_str()));
    list.into_iter().next()
}

fn season_badges(ctx: &Ctx, media: &Value, season: i64, show4k: bool) -> Markup {
    let lang = ctx.lang();
    let seasons = media["seasons"].as_array().cloned().unwrap_or_default();
    let m = seasons
        .iter()
        .find(|s| s["seasonNumber"] == season && s["status"] != status::UNKNOWN);
    let m4k = seasons
        .iter()
        .find(|s| s["seasonNumber"] == season && s["status4k"] != status::UNKNOWN);
    let req = newest_request(media, season, false);
    let req4k = newest_request(media, season, true);
    let rs = req.map(|r| r["status"].as_i64().unwrap_or(0));
    let rs4k = req4k.map(|r| r["status"].as_i64().unwrap_or(0));
    let ms = m.map(|s| s["status"].as_i64().unwrap_or(0));
    let ms4k = m4k.map(|s| s["status4k"].as_i64().unwrap_or(0));
    // Seerr reads the pending 4K state from the first season, as it does
    let m_pending4k = m.map(|s| s["status4k"].as_i64().unwrap_or(0));
    let four = |label: &str| {
        t!(
            lang,
            "components.TvDetails.status4k",
            status = tt!(lang, label)
        )
    };
    let approved = Some(request_status::APPROVED);
    html! {
        @if (m.is_none() && rs == approved) || ms == Some(status::PROCESSING) || (rs == approved && ms == Some(status::DELETED)) {
            (season_badge(BadgeKind::Primary, t!(lang, "i18n.requested"), status::PROCESSING, false))
        }
        @if (m.is_none() && rs == Some(request_status::PENDING)) || ms == Some(status::PENDING) {
            (season_badge(BadgeKind::Warning, t!(lang, "i18n.pending"), status::PENDING, false))
        }
        @if ms == Some(status::PARTIALLY_AVAILABLE) {
            (season_badge(BadgeKind::Success, t!(lang, "i18n.partiallyavailable"), status::PARTIALLY_AVAILABLE, false))
        }
        @if ms == Some(status::AVAILABLE) {
            (season_badge(BadgeKind::Success, t!(lang, "i18n.available"), status::AVAILABLE, false))
        }
        @if ms == Some(status::DELETED) && rs != approved {
            (season_badge(BadgeKind::Danger, t!(lang, "i18n.deleted"), status::DELETED, false))
        }
        @if show4k {
            @if (m4k.is_none() && rs4k == approved) || ms4k == Some(status::PROCESSING) || (rs4k == approved && ms4k == Some(status::DELETED)) {
                (season_badge(BadgeKind::Primary, four("i18n.requested"), status::PROCESSING, true))
            }
            @if (m4k.is_none() && rs4k == Some(request_status::PENDING)) || m_pending4k == Some(status::PENDING) {
                (season_badge(BadgeKind::Warning, four("i18n.pending"), status::PENDING, true))
            }
            @if ms4k == Some(status::PARTIALLY_AVAILABLE) {
                (season_badge(BadgeKind::Success, four("i18n.partiallyavailable"), status::PARTIALLY_AVAILABLE, true))
            }
            @if ms4k == Some(status::AVAILABLE) {
                (season_badge(BadgeKind::Success, four("i18n.available"), status::AVAILABLE, true))
            }
            @if ms4k == Some(status::DELETED) && rs4k != approved {
                (season_badge(BadgeKind::Danger, four("i18n.deleted"), status::DELETED, true))
            }
        }
    }
}

/// /tv/{id}
pub async fn tv(ctx: Ctx, Path(id): Path<String>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    if ctx.query_param("manage").as_deref() == Some("1") {
        return Redirect::to(&format!("/tv/{id}/manage")).into_response();
    }
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/tv/{id}"), None).await;
    if code != 200 || !data.is_object() {
        return not_loaded(&ctx, code);
    }
    let rt = ctx
        .get(&format!("/tv/{id}/ratings"))
        .await
        .unwrap_or(Value::Null);
    let scope = "components.TvDetails";
    let tmdb_id = data["id"].as_i64().unwrap_or(0);
    let title = data["name"].as_str().unwrap_or("").to_string();
    let media = &data["mediaInfo"];
    let urls = deep_links(&ctx, media);
    let region = region(&ctx, false);
    let mut attrs = Vec::new();
    if let Some(rating) = data["contentRatings"]["results"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["iso_3166_1"] == region.as_str())
        .and_then(|r| r["rating"].as_str())
        .filter(|r| !r.is_empty())
    {
        attrs.push(html! { span class="rounded-md border p-0.5 py-0" { (rating) } });
    }
    let seasons = data["seasons"].as_array().cloned().unwrap_or_default();
    let season_count = seasons
        .iter()
        .filter(|s| s["seasonNumber"] != 0 && s["episodeCount"] != 0)
        .count() as i64;
    if season_count > 0 {
        attrs.push(t!(
            lang,
            &format!("{scope}.seasons"),
            seasonCount = season_count
        ));
    }
    if let Some(genres) = data["genres"].as_array().filter(|g| !g.is_empty()) {
        attrs.push(delimited(
            lang,
            genres
                .iter()
                .map(|g| html! { a href={ "/discover/tv?genre=" (g["id"]) } class="hover:underline" { (g["name"].as_str().unwrap_or("")) } })
                .collect(),
        ));
    }
    let specials = ctx.app.settings.bool("/main/enableSpecialEpisodes");
    let requestable: Vec<i64> = seasons
        .iter()
        .filter(|s| s["episodeCount"] != 0 && (specials || s["seasonNumber"] != 0))
        .filter_map(|s| s["seasonNumber"].as_i64())
        .collect();
    let complete = |is4k: bool| {
        let asked = requested_seasons(media, is4k);
        requestable.iter().all(|n| asked.contains(n))
    };
    let (is_complete, is_4k_complete) = (complete(false), complete(true));
    let mut crew = sorted_crew(&data["credits"]["crew"]);
    if !crew.is_empty()
        && let Some(created) = data["createdBy"].as_array().filter(|c| !c.is_empty())
    {
        let mut with: Vec<Value> = created
            .iter()
            .map(|p| serde_json::json!({ "id": p["id"], "job": "Creator", "name": p["name"] }))
            .collect();
        with.extend(crew);
        crew = with;
    }
    let show4k = four_k_enabled(&ctx, "tv")
        && user_has(
            &ctx,
            &[
                Permission::ManageRequests,
                Permission::Request4k,
                Permission::Request4kTv,
            ],
        );
    let (refresh, processing) = refresh_attrs(media);
    let rec_title = tt!(lang, &format!("{scope}.recommendations"));
    let sim_title = tt!(lang, &format!("{scope}.similar"));
    let rec_url = format!("/tv/{id}/recommendations");
    let sim_url = format!("/tv/{id}/similar");
    let rec_link = format!("/tv/{tmdb_id}/recommendations");
    let sim_link = format!("/tv/{tmdb_id}/similar");
    let (recommendations, similar) = futures::join!(
        cards::media_slider(
            &ctx,
            "recommendations",
            &rec_title,
            &rec_url,
            Some(&rec_link),
            None,
            true
        ),
        cards::media_slider(
            &ctx,
            "similar",
            &sim_title,
            &sim_url,
            Some(&sim_link),
            None,
            true
        )
    );
    let links = media_links(&ctx, &data, "tv", &urls);
    let networks = data["networks"].as_array().cloned().unwrap_or_default();
    let content = html! {
        link rel="stylesheet" href={ "/assets/flags.css?v=" (layout::ASSET_VERSION) };
        div class="media-page" style="height: 493px" data-refresh=[refresh] data-processing=[processing.then_some("1")] {
            (backdrop(&ctx, data["backdropPath"].as_str()))
            div class="media-header" {
                (poster(&ctx, data["posterPath"].as_str()))
                div class="media-title" {
                    (status_badges(&ctx, media, &title, "tv", &urls))
                    h1 data-testid="media-title" {
                        (title) " "
                        @if let Some(y) = data["firstAirDate"].as_str().filter(|d| d.len() >= 4) {
                            span class="media-year" { "(" (&y[..4]) ")" }
                        }
                    }
                    (attributes(attrs))
                }
                (actions(&ctx, ActionsFor {
                    media_type: "tv", id: tmdb_id, title: &title, media,
                    on_watchlist: data["onUserWatchlist"] == true, links,
                    show_complete: is_complete, show_complete_4k: is_4k_complete,
                }))
            }
            div class="media-overview" {
                div class="media-overview-left" {
                    (overview(&ctx, &data, scope, &crew, "tv", tmdb_id))
                    h2 class="py-4" { (t!(lang, &format!("{scope}.seasonstitle"))) }
                    div class="flex w-full flex-col space-y-2" {
                        @for season in seasons.iter().rev().filter(|s| specials || s["seasonNumber"] != 0) {
                            @let n = season["seasonNumber"].as_i64().unwrap_or(0);
                            @if season["episodeCount"] != 0 {
                                details class="group" data-load={ "/tv/" (tmdb_id) "/season/" (n) } {
                                    summary class="mt-2 flex w-full cursor-pointer list-none items-center justify-between space-x-2 rounded-md border border-gray-700 bg-gray-800 px-4 py-2 text-gray-200 group-open:rounded-b-none group-open:border-b-0" {
                                        div class="flex flex-1 items-center space-x-2 text-lg" {
                                            span {
                                                @if n == 0 { (t!(lang, "i18n.specials")) } @else { (t!(lang, &format!("{scope}.seasonnumber"), seasonNumber = n)) }
                                            }
                                            (badges::badge(BadgeKind::Dark, None, "", t!(lang, &format!("{scope}.episodeCount"), episodeCount = season["episodeCount"].as_i64().unwrap_or(0))))
                                        }
                                        (season_badges(&ctx, media, n, show4k))
                                        (icons::solid(solid::CHEVRON_DOWN, "h-6 w-6 text-gray-500 group-open:rotate-180"))
                                    }
                                    div class="w-full rounded-b-md border-b border-l border-r border-gray-700 px-4 pb-2" data-panel {
                                        div class="py-4" {
                                            a href={ "/tv/" (tmdb_id) "/season/" (n) } class="text-indigo-400 hover:underline" { (t!(lang, "rust.season.episodes")) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div class="media-overview-right" {
                    div class="media-facts" {
                        (ratings(&ctx, &data, &rt, &Value::Null, "tv", scope))
                        @if let Some(orig) = data["originalName"].as_str().filter(|s| !s.is_empty()) {
                            @if data["originalLanguage"].as_str() != Some(lang.get(..2).unwrap_or(lang)) {
                                (fact(t!(lang, &format!("{scope}.originaltitle")), html! { (orig) }))
                            }
                        }
                        @if data["keywords"].as_array().into_iter().flatten().any(|k| k["id"] == ANIME_KEYWORD_ID) {
                            (fact(t!(lang, &format!("{scope}.showtype")), t!(lang, &format!("{scope}.anime"))))
                        }
                        (fact(t!(lang, "i18n.status"), html! { (data["status"].as_str().unwrap_or("")) }))
                        @if let Some(d) = data["firstAirDate"].as_str().filter(|s| !s.is_empty()) {
                            (fact(t!(lang, &format!("{scope}.firstAirDate")), long_date(d)))
                        }
                        @if let Some(next) = data["nextEpisodeToAir"]["airDate"].as_str().filter(|d| !d.is_empty() && Some(*d) != data["firstAirDate"].as_str()) {
                            (fact(t!(lang, &format!("{scope}.nextAirDate")), long_date(next)))
                        }
                        @if let Some(rt) = data["episodeRunTime"].as_array().and_then(|r| r.first()).and_then(Value::as_i64) {
                            (fact(t!(lang, &format!("{scope}.episodeRuntime")), t!(lang, &format!("{scope}.episodeRuntimeMinutes"), runtime = rt)))
                        }
                        (language_fact(&ctx, &data, scope, "tv"))
                        (countries_fact(&ctx, &data, scope))
                        @if !networks.is_empty() {
                            (fact(t!(lang, &format!("{scope}.network"), networkCount = networks.len() as i64),
                                delimited(lang, networks.iter().map(|n| html! { a href={ "/discover/tv/network/" (n["id"]) } { (n["name"].as_str().unwrap_or("")) } }).collect())))
                        }
                        (providers_fact(&ctx, &data, scope))
                        div class="media-fact" {
                            (widgets::external_links(&ctx, ExternalLinks {
                                media_type: "tv",
                                tmdb_id: Some(tmdb_id),
                                tvdb_id: data["externalIds"]["tvdbId"].as_i64(),
                                imdb_id: data["externalIds"]["imdbId"].as_str(),
                                rt_url: rt["url"].as_str(),
                                media_url: urls.0.as_deref().or(urls.1.as_deref()),
                            }))
                        }
                    }
                }
            }
            (cast_slider(&ctx, &data, scope, "tv", tmdb_id))
            (recommendations)
            (similar)
            div class="extra-bottom-space relative" {}
        }
    };
    ctx.render(layout::page(&ctx, &title, content))
}

/// The episodes of a season (Season). seerr.js puts them into the season's
/// panel when it opens; without JavaScript this is a page of its own.
pub async fn season(ctx: Ctx, Path((id, number)): Path<(String, String)>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let data = ctx.get(&format!("/tv/{id}/season/{number}")).await;
    let list = html! {
        div class="flex flex-col justify-center divide-y divide-gray-700" data-season {
            @match &data {
                None => div { (t!(lang, "components.TvDetails.Season.somethingwentwrong")) }
                Some(d) => {
                    @let episodes = d["episodes"].as_array().cloned().unwrap_or_default();
                    @if episodes.is_empty() {
                        p { (t!(lang, "components.TvDetails.Season.noepisodes")) }
                    }
                    @for e in episodes.iter().rev() {
                        div class="flex flex-col space-y-4 py-4 xl:flex-row xl:space-x-4 xl:space-y-4" {
                            div class="flex-1" {
                                div class="flex flex-col space-y-2 xl:flex-row xl:items-center xl:space-x-2 xl:space-y-0" {
                                    h3 class="text-lg" { (e["episodeNumber"]) " - " (e["name"].as_str().unwrap_or("")) }
                                    @if let Some(air) = e["airDate"].as_str().filter(|s| !s.is_empty()) {
                                        (air_date_badge(lang, air))
                                    }
                                }
                                @if let Some(o) = e["overview"].as_str().filter(|s| !s.is_empty()) { p { (o) } }
                            }
                            @if let Some(still) = e["stillPath"].as_str().filter(|s| !s.is_empty()) {
                                div class="relative aspect-video xl:h-32" {
                                    img src=(widgets::cached_tmdb(&ctx, still)) alt="" class="absolute inset-0 h-full w-full rounded-lg object-contain" loading="lazy";
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    if ctx.headers.get("x-seerr-fragment").is_some() {
        return ctx.render(list);
    }
    let name = data
        .as_ref()
        .and_then(|d| d["name"].as_str())
        .unwrap_or("")
        .to_string();
    ctx.render(layout::page(
        &ctx,
        &name,
        html! {
            (layout::header(&html! { (name) }, None))
            a href={ "/tv/" (id) } class="mb-4 inline-flex items-center text-gray-400 hover:text-white" {
                (icons::line(outline::ARROW_LEFT, "mr-1 h-4 w-4"))
                (t!(lang, "rust.season.back"))
            }
            (list)
        },
    ))
}

/// AirDateBadge
fn air_date_badge(lang: &str, air: &str) -> Markup {
    let day = chrono::NaiveDate::parse_from_str(air.get(..10).unwrap_or(air), "%Y-%m-%d").ok();
    let today = chrono::Utc::now().date_naive();
    let diff = day.map(|d| (d - today).num_days());
    html! {
        div class="flex items-center space-x-2" {
            (badges::badge(BadgeKind::Light, None, "", long_date(air)))
            @if let Some(days) = diff.filter(|d| d.abs() <= 8) {
                (badges::badge(BadgeKind::Light, None, "", t!(lang,
                    if days < 0 { "components.AirDateBadge.airedrelative" } else { "components.AirDateBadge.airsrelative" },
                    relativeTime = html! { data value=(days) data-num="days" { (days) } })))
            }
        }
    }
}

fn name_of(data: &Value) -> String {
    data["title"]
        .as_str()
        .or(data["name"].as_str())
        .unwrap_or("")
        .to_string()
}

/// MovieRecommendations, MovieSimilar, TvRecommendations, TvSimilar
async fn related(ctx: Ctx, media_type: &str, id: String, which: &str) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let data = ctx
        .get(&format!("/{media_type}/{id}"))
        .await
        .unwrap_or(Value::Null);
    let scope = if media_type == "movie" {
        "components.MovieDetails"
    } else {
        "components.TvDetails"
    };
    let heading = tt!(lang, &format!("{scope}.{which}"));
    let name = name_of(&data);
    let header = html! {
        div class="mb-5 mt-1" {
            (layout::header(&html! { (heading) }, Some(html! {
                a href={ "/" (media_type) "/" (data["id"]) } class="hover:underline" { (name) }
            })))
        }
    };
    super::browse::list_page(
        &ctx,
        &format!("{heading} - {name}"),
        header,
        &format!("/{media_type}/{id}/{which}"),
        &[],
    )
    .await
}

pub async fn movie_recommendations(ctx: Ctx, Path(id): Path<String>) -> Response {
    related(ctx, "movie", id, "recommendations").await
}
pub async fn movie_similar(ctx: Ctx, Path(id): Path<String>) -> Response {
    related(ctx, "movie", id, "similar").await
}
pub async fn tv_recommendations(ctx: Ctx, Path(id): Path<String>) -> Response {
    related(ctx, "tv", id, "recommendations").await
}
pub async fn tv_similar(ctx: Ctx, Path(id): Path<String>) -> Response {
    related(ctx, "tv", id, "similar").await
}

/// MovieCast, MovieCrew, TvCast, TvCrew
async fn people(ctx: Ctx, media_type: &str, id: String, crew: bool) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let Some(data) = ctx.get(&format!("/{media_type}/{id}")).await else {
        return widgets::error_with(&ctx, 404, &tt!(lang, "pages.somethingwentwrong"));
    };
    let key = match (media_type, crew) {
        ("movie", false) => "components.MovieDetails.MovieCast.fullcast",
        ("movie", true) => "components.MovieDetails.MovieCrew.fullcrew",
        (_, false) => "components.TvDetails.TvCast.fullseriescast",
        (_, true) => "components.TvDetails.TvCrew.fullseriescrew",
    };
    let heading = tt!(lang, key);
    let name = name_of(&data);
    let list = data["credits"][if crew { "crew" } else { "cast" }]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let content = html! {
        div class="mb-5 mt-1" {
            (layout::header(&html! { (heading) }, Some(html! {
                a href={ "/" (media_type) "/" (data["id"]) } class="hover:underline" { (name) }
            })))
        }
        ul class="cards-vertical" {
            @for p in &list {
                li {
                    (cards::person_card(&ctx, p["id"].as_i64().unwrap_or(0), p["name"].as_str().unwrap_or(""),
                        p["profilePath"].as_str(), p[if crew { "job" } else { "character" }].as_str(), true))
                }
            }
        }
    };
    ctx.render(layout::page(&ctx, &format!("{heading} - {name}"), content))
}

pub async fn movie_cast(ctx: Ctx, Path(id): Path<String>) -> Response {
    people(ctx, "movie", id, false).await
}
pub async fn movie_crew(ctx: Ctx, Path(id): Path<String>) -> Response {
    people(ctx, "movie", id, true).await
}
pub async fn tv_cast(ctx: Ctx, Path(id): Path<String>) -> Response {
    people(ctx, "tv", id, false).await
}
pub async fn tv_crew(ctx: Ctx, Path(id): Path<String>) -> Response {
    people(ctx, "tv", id, true).await
}
