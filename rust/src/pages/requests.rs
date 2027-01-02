//! The requests list (RequestList, RequestItem, RequestTabs), for everyone's
//! requests and for one user's.

use axum::extract::Path;
use axum::http::header::SET_COOKIE;
use axum::response::Response;
use futures::future::join_all;
use maud::{Markup, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind, StatusBadge};
use super::discover::request_status;
use super::widgets::{self, Look, Size, Tab};
use super::{Ctx, layout};
use crate::icons::{self, outline, solid};
use crate::permissions::Permission;
use crate::{t, tt};

const FILTERS: [(&str, &str); 9] = [
    ("all", "i18n.all"),
    ("pending", "i18n.pending"),
    ("approved", "i18n.approved"),
    ("completed", "i18n.completed"),
    ("processing", "i18n.processing"),
    ("failed", "i18n.failed"),
    ("available", "i18n.available"),
    ("unavailable", "i18n.unavailable"),
    ("deleted", "i18n.deleted"),
];

const COOKIE: &str = "rl-filter-settings";

/// RequestTabs: movies and series, or books, when books are on
pub fn tabs(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    if !ctx.app.settings.bool("/books/listenarr/enabled") {
        return html! {};
    }
    let scope = "components.RequestList.RequestTabs";
    html! {
        div class="mb-4" {
            (widgets::settings_tabs(ctx, true, Some(&tt!(lang, &format!("{scope}.label"))), &[
                Tab { text: tt!(lang, &format!("{scope}.moviesandseries")), route: "/requests".into(), active: ctx.path == "/requests", hidden: false, allowed: true, content: None },
                Tab { text: tt!(lang, &format!("{scope}.books")), route: "/requests/books".into(), active: ctx.path.starts_with("/requests/books"), hidden: false, allowed: true, content: None },
            ]))
        }
    }
}

fn user_chip(u: &Value, name_class: &str) -> Markup {
    html! {
        a href={ "/users/" (u["id"]) } class="group flex items-center truncate" {
            span class="avatar-sm ml-1.5" {
                img src=(u["avatar"].as_str().unwrap_or("")) alt="" class="avatar-sm object-cover" width="20" height="20";
            }
            span class={ "truncate text-sm " (name_class) } { (u["displayName"].as_str().unwrap_or("")) }
        }
    }
}

fn relative(date: &Value) -> Markup {
    badges::time(date.as_str().unwrap_or(""), "relative")
}

fn requested_fields(ctx: &Ctx, r: &Value, bold: bool) -> Markup {
    let lang = ctx.lang();
    let scope = "components.RequestList.RequestItem";
    let can_see = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_any(&[Permission::ManageRequests, Permission::RequestView]));
    let name_class = if bold {
        "font-semibold group-hover:text-white group-hover:underline"
    } else {
        "group-hover:underline"
    };
    html! {
        div class="card-field" {
            @if can_see {
                span class="card-field-name" { (t!(lang, &format!("{scope}.requested"))) }
                span class="flex truncate text-sm text-gray-300" {
                    (t!(lang, &format!("{scope}.modifieduserdate"), date = relative(&r["createdAt"]), user = user_chip(&r["requestedBy"], name_class)))
                }
            } @else {
                span class="card-field-name" { (t!(lang, &format!("{scope}.requesteddate"))) }
                span class="flex truncate text-sm text-gray-300" { (relative(&r["createdAt"])) }
            }
        }
        @if r["modifiedBy"].is_object() {
            div class="card-field" {
                span class="card-field-name" { (t!(lang, &format!("{scope}.modified"))) }
                span class="flex truncate text-sm text-gray-300" {
                    (t!(lang, &format!("{scope}.modifieduserdate"), date = relative(&r["updatedAt"]), user = user_chip(&r["modifiedBy"], name_class)))
                }
            }
        }
    }
}

fn downloads_for(r: &Value) -> Vec<Value> {
    let key = if r["is4k"] == true {
        "downloadStatus4k"
    } else {
        "downloadStatus"
    };
    let seasons: Vec<i64> = if r["type"] == "tv" {
        r["seasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["seasonNumber"].as_i64())
            .collect()
    } else {
        Vec::new()
    };
    badges::request_downloads(&r["media"][key], &seasons)
}

fn play_url(ctx: &Ctx, media: &Value, is4k: bool) -> Option<String> {
    let ua = ctx
        .headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ios = ["iPad", "iPhone", "iPod"].iter().any(|d| ua.contains(d))
        && ctx.app.settings.i64("/main/mediaServerType") == 1;
    let key = match (ios, is4k) {
        (true, true) => "iOSPlexUrl4k",
        (true, false) => "iOSPlexUrl",
        (false, true) => "mediaUrl4k",
        (false, false) => "mediaUrl",
    };
    media[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// RequestItemError: the title could not be found
fn item_error(ctx: &Ctx, r: &Value) -> Markup {
    let lang = ctx.lang();
    let scope = "components.RequestList.RequestItem";
    let manage = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(Permission::ManageRequests));
    let is4k = r["is4k"] == true;
    let dl = downloads_for(r);
    let kind_key = match r["type"].as_str() {
        Some("movie") => "i18n.movie",
        Some(_) => "i18n.tvshow",
        None => "i18n.request",
    };
    let unknown = tt!(lang, &format!("{scope}.unknowntitle"));
    let st = r["status"].as_i64().unwrap_or(0);
    let url = play_url(ctx, &r["media"], is4k);
    html! {
        div class="flex h-64 w-full flex-col justify-center rounded-xl bg-gray-800 py-4 text-gray-400 shadow-md ring-1 ring-red-500 xl:h-28 xl:flex-row" {
            div class="flex w-full flex-col justify-between overflow-hidden sm:flex-row" {
                div class="flex w-full flex-col justify-center overflow-hidden pl-4 pr-4 sm:pr-0 xl:w-7/12 2xl:w-2/3" {
                    div class="flex text-lg font-bold text-white xl:text-xl" {
                        (t!(lang, &format!("{scope}.mediaerror"), mediaType = tt!(lang, kind_key)))
                    }
                    @if manage {
                        div class="card-field" {
                            span class="card-field-name" { (t!(lang, &format!("{scope}.tmdbid"))) }
                            span class="flex truncate text-sm text-gray-300" { (r["media"]["tmdbId"]) }
                        }
                        @if !r["media"]["tvdbId"].is_null() {
                            div class="card-field" {
                                span class="card-field-name" { (t!(lang, &format!("{scope}.tvdbid"))) }
                                span class="flex truncate text-sm text-gray-300" { (r["media"]["tvdbId"]) }
                            }
                        }
                    }
                }
                div class="ml-4 mt-4 flex w-full flex-col justify-center overflow-hidden pr-4 text-sm sm:ml-2 sm:mt-0 xl:flex-1 xl:pr-0" {
                    div class="card-field" {
                        span class="card-field-name" { (t!(lang, "i18n.status")) }
                        @if st == request_status::DECLINED || st == request_status::FAILED {
                            (badges::badge(BadgeKind::Danger, None, "", t!(lang, if st == request_status::DECLINED { "i18n.declined" } else { "i18n.failed" })))
                        } @else {
                            (badges::status_badge(ctx, StatusBadge {
                                status: r["media"][if is4k { "status4k" } else { "status" }].as_i64().unwrap_or(0),
                                downloads: &dl, title: &unknown, in_progress: !dl.is_empty(), is4k,
                                tmdb_id: None, media_type: r["type"].as_str(), plex_url: url.as_deref(),
                                service_url: r["media"][if is4k { "serviceUrl4k" } else { "serviceUrl" }].as_str(),
                                titles: None, label_override: None,
                            }))
                        }
                    }
                    (requested_fields(ctx, r, false))
                }
            }
            div class="z-10 mt-4 flex w-full flex-col justify-center pl-4 pr-4 xl:mt-0 xl:w-96 xl:items-end xl:pl-0" {
                @if manage && !r["media"]["id"].is_null() {
                    (widgets::action_button(ctx, widgets::ActionButton {
                        action: "request-remove-media", fields: vec![("id", r["media"]["id"].to_string())], label: "",
                        look: Look::Danger, extra: "w-full",
                        content: html! { (icons::solid(solid::TRASH, "")) span { (t!(lang, &format!("{scope}.deleterequest"))) } },
                        icon_only: false,
                    }))
                }
            }
        }
    }
}

/// RequestItem
async fn item(ctx: &Ctx, r: &Value) -> Markup {
    let lang = ctx.lang();
    let scope = "components.RequestList.RequestItem";
    let kind = if r["type"] == "movie" { "movie" } else { "tv" };
    let tmdb_id = &r["media"]["tmdbId"];
    let Some(title) = ctx.get(&format!("/{kind}/{tmdb_id}")).await else {
        return item_error(ctx, r);
    };
    let user = ctx.viewer.user.as_ref();
    let manage = user.is_some_and(|u| u.has_permission(Permission::ManageRequests));
    let is4k = r["is4k"] == true;
    let st = r["status"].as_i64().unwrap_or(0);
    let media_status = r["media"][if is4k { "status4k" } else { "status" }]
        .as_i64()
        .unwrap_or(0);
    let dl = downloads_for(r);
    let href = format!("/{kind}/{tmdb_id}");
    let name = title["title"]
        .as_str()
        .or(title["name"].as_str())
        .unwrap_or("")
        .to_string();
    let year = title[if kind == "movie" {
        "releaseDate"
    } else {
        "firstAirDate"
    }]
    .as_str()
    .and_then(|d| d.get(..4))
    .unwrap_or("");
    let seasons = r["seasons"].as_array().cloned().unwrap_or_default();
    let id = r["id"].to_string();
    let mine = user.is_some_and(|u| r["requestedBy"]["id"].as_i64() == Some(u.id));
    let url = play_url(ctx, &r["media"], is4k);
    let here = ctx.here();
    let edit_href = format!(
        "/{kind}/{tmdb_id}/request?edit={id}{}&back={}",
        if is4k { "&is4k=1" } else { "" },
        urlencoding::encode(&here)
    );
    let can_edit = manage
        || (mine
            && (kind == "tv"
                || user.is_some_and(|u| u.has_permission(Permission::RequestAdvanced))));
    let wide = |action: &str, look: Look, content: Markup| {
        widgets::action_button(
            ctx,
            widgets::ActionButton {
                action,
                fields: vec![("id", id.clone())],
                label: "",
                look,
                extra: "w-full",
                content,
                icon_only: false,
            },
        )
    };
    html! {
        div class="relative flex w-full flex-col justify-between overflow-hidden rounded-xl bg-gray-800 py-2 text-gray-400 shadow-md ring-1 ring-gray-700 xl:h-28 xl:flex-row"
            data-refresh=[(!r["media"]["downloadStatus"].as_array().is_none_or(|d| d.is_empty()) || !r["media"]["downloadStatus4k"].as_array().is_none_or(|d| d.is_empty())).then_some("15000")] {
            @if let Some(b) = title["backdropPath"].as_str().filter(|s| !s.is_empty()) {
                div class="absolute inset-0 z-0 w-full bg-cover bg-center xl:w-2/3" {
                    img src=(ctx.tmdb_image("w1920_and_h800_multi_faces/", b)) alt="" class="absolute inset-0 h-full w-full object-cover" loading="lazy";
                    div class="absolute inset-0" style="background-image: linear-gradient(90deg, rgba(31, 41, 55, 0.47) 0%, rgba(31, 41, 55, 1) 100%)" {}
                }
            }
            div class="relative flex w-full flex-col justify-between overflow-hidden sm:flex-row" {
                div class="relative z-10 flex w-full items-center overflow-hidden pl-4 pr-4 sm:pr-0 xl:w-7/12 2xl:w-2/3" {
                    a href=(href) tabindex="-1" aria-hidden="true" class="relative h-auto w-12 flex-shrink-0 scale-100 transform-gpu overflow-hidden rounded-md transition duration-300 hover:scale-105" {
                        @let src = match title["posterPath"].as_str().filter(|s| !s.is_empty()) {
                            Some(p) => ctx.tmdb_image("w600_and_h900_bestv2", p),
                            None => "/images/seerr_poster_not_found.png".to_string(),
                        };
                        img src=(src) alt="" width="600" height="900" style="width: 100%; height: auto; object-fit: cover" loading="lazy";
                    }
                    div class="flex flex-col justify-center overflow-hidden pl-2 xl:pl-4" {
                        div class="pt-0.5 text-xs font-medium text-white sm:pt-1" { (year) }
                        a href=(href) class="mr-2 min-w-0 truncate text-lg font-bold text-white hover:underline xl:text-xl" { (name) }
                        @if kind == "tv" && !seasons.is_empty() {
                            div class="card-field" {
                                span class="card-field-name" { (t!(lang, &format!("{scope}.seasons"), seasonCount = seasons.len() as i64)) }
                                div class="hide-scrollbar flex flex-nowrap overflow-x-scroll" {
                                    @for s in &seasons {
                                        span class="mr-2" {
                                            (badges::badge(BadgeKind::Default, None, "", html! {
                                                @if s["seasonNumber"] == 0 { (t!(lang, "i18n.specials")) } @else { (s["seasonNumber"]) }
                                            }))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div class="z-10 ml-4 mt-4 flex w-full flex-col justify-center gap-1 overflow-hidden pr-4 text-sm sm:ml-2 sm:mt-0 xl:flex-1 xl:pr-0" {
                    div class="card-field" {
                        span class="card-field-name" { (t!(lang, "i18n.status")) }
                        @if st == request_status::DECLINED {
                            (badges::badge(BadgeKind::Danger, None, "", t!(lang, "i18n.declined")))
                        } @else if st == request_status::FAILED {
                            (badges::badge(BadgeKind::Danger, Some(&format!("{href}?manage=1")), "", t!(lang, "i18n.failed")))
                        } @else if st == request_status::PENDING && media_status == super::cards::status::DELETED {
                            (badges::badge(BadgeKind::Warning, Some(&format!("{href}?manage=1")), "", t!(lang, "i18n.pending")))
                        } @else {
                            (badges::status_badge(ctx, StatusBadge {
                                status: media_status, downloads: &dl, title: &name, in_progress: !dl.is_empty(), is4k,
                                tmdb_id: tmdb_id.as_i64(), media_type: Some(kind), plex_url: url.as_deref(),
                                service_url: r["media"][if is4k { "serviceUrl4k" } else { "serviceUrl" }].as_str(),
                                titles: None, label_override: None,
                            }))
                        }
                    }
                    (requested_fields(ctx, r, true))
                    @if let Some(p) = r["profileName"].as_str().filter(|p| !p.is_empty()) {
                        div class="card-field" {
                            span class="card-field-name" { (t!(lang, &format!("{scope}.profileName"))) }
                            span class="flex truncate text-sm text-gray-300" { (p) }
                        }
                    }
                }
            }
            div class="z-10 mt-4 flex w-full flex-col justify-center space-y-2 pl-4 pr-4 xl:mt-0 xl:w-96 xl:items-end xl:pl-0" {
                @if st == request_status::FAILED && manage {
                    (wide("request-retry", Look::Primary, html! { (icons::line(outline::ARROW_PATH, "")) span { (t!(lang, "i18n.retry")) } }))
                }
                @if st != request_status::PENDING && manage {
                    (super::manage::confirm_button(ctx, "request-delete", &[("id", id.clone())], &here,
                        html! { (icons::solid(solid::TRASH, "")) span { (t!(lang, &format!("{scope}.deleterequest"))) } }, "w-full"))
                    @if r["canRemove"] == true {
                        (super::manage::confirm_button(ctx, "media-remove-file", &[("id", r["media"]["id"].to_string()), ("is4k", is4k.to_string())], &here,
                            html! { (icons::solid(solid::TRASH, "")) span { (t!(lang, &format!("{scope}.removearr"), arr = if kind == "movie" { "Radarr" } else { "Sonarr" })) } }, "w-full"))
                    }
                }
                @if st == request_status::PENDING && manage {
                    div class="flex w-full flex-row space-x-2" {
                        span class="w-full" { (wide("request-approve", Look::Success, html! { (icons::solid(solid::CHECK, "")) span { (t!(lang, "i18n.approve")) } })) }
                        span class="w-full" { (wide("request-decline", Look::Danger, html! { (icons::solid(solid::X_MARK, "")) span { (t!(lang, "i18n.decline")) } })) }
                    }
                }
                @if st == request_status::PENDING && can_edit {
                    span class="w-full" {
                        (widgets::link_button(&edit_href, Look::Primary, Size::Md, "w-full", html! { (icons::solid(solid::PENCIL, "")) span { (t!(lang, &format!("{scope}.editrequest"))) } }))
                    }
                }
                @if st == request_status::PENDING && !manage && mine {
                    (super::manage::confirm_button(ctx, "request-delete", &[("id", id.clone())], &here,
                        html! { (icons::solid(solid::X_MARK, "")) span { (t!(lang, &format!("{scope}.cancelRequest"))) } }, "w-full"))
                }
            }
        }
    }
}

/// The list's settings: the address first, then what was last used
struct Settings {
    filter: String,
    media_type: String,
    sort: String,
    direction: String,
    size: i64,
}

fn settings(ctx: &Ctx) -> Settings {
    let saved: Value = ctx
        .headers
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().strip_prefix(&format!("{COOKIE}=")))
        .filter_map(|v| urlencoding::decode(v).ok())
        .find_map(|v| serde_json::from_str(&v).ok())
        .unwrap_or(Value::Null);
    let pick = |q: &str, key: &str, allowed: &[&str], default: &str| {
        ctx.query_param(q)
            .filter(|v| allowed.contains(&v.as_str()))
            .or_else(|| {
                saved[key]
                    .as_str()
                    .filter(|v| allowed.contains(v))
                    .map(str::to_string)
            })
            .unwrap_or_else(|| default.into())
    };
    let filters: Vec<&str> = FILTERS.iter().map(|(f, _)| *f).collect();
    Settings {
        filter: pick("filter", "currentFilter", &filters, "pending"),
        media_type: ctx
            .query_param("mediaType")
            .filter(|v| ["all", "movie", "tv"].contains(&v.as_str()))
            .unwrap_or_else(|| "all".into()),
        sort: pick("sort", "currentSort", &["added", "modified"], "added"),
        direction: pick(
            "sortDirection",
            "currentSortDirection",
            &["asc", "desc"],
            "desc",
        ),
        size: ctx
            .query_param("size")
            .and_then(|s| s.parse().ok())
            .or_else(|| saved["currentPageSize"].as_i64())
            .filter(|s| [5, 10, 25, 50, 100].contains(s))
            .unwrap_or(10),
    }
}

async fn list(ctx: Ctx, user_id: Option<String>) -> Response {
    let lang = ctx.lang();
    let scope = "components.RequestList";
    let s = settings(&ctx);
    let page = ctx
        .query_param("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(1);
    let mut path = format!(
        "/request?take={}&skip={}&filter={}&mediaType={}&sort={}&sortDirection={}",
        s.size,
        (page - 1) * s.size,
        s.filter,
        s.media_type,
        s.sort,
        s.direction
    );
    if let Some(id) = &user_id {
        path.push_str(&format!("&requestedBy={id}"));
    }
    let (code, data) = ctx.api("GET", &path, None).await;
    if code != 200 {
        return widgets::error_page(&ctx, 500);
    }
    let other = match &user_id {
        Some(id) => ctx.get(&format!("/user/{id}")).await,
        None => None,
    };
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let items = join_all(results.iter().map(|r| item(&ctx, r))).await;
    let heading = tt!(lang, &format!("{scope}.requests"));
    let user = ctx.viewer.user.as_ref();
    let errors: Vec<String> = ["radarr", "sonarr"]
        .iter()
        .flat_map(|k| {
            data["serviceErrors"][*k]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e["name"].as_str().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .collect();
    let show_errors = !errors.is_empty()
        && user
            .is_some_and(|u| u.has_any(&[Permission::ManageRequests, Permission::RequestAdvanced]));
    let direction_label = tt!(lang, &format!("{scope}.sortDirection"));
    let flipped = if s.direction == "asc" { "desc" } else { "asc" };
    let content = html! {
        div class="mb-4 flex flex-col justify-between lg:flex-row lg:items-end" {
            (layout::header(&html! { (heading) }, other.as_ref().map(|u| html! {
                a href={ "/users/" (u["id"]) } class="hover:underline" { (u["displayName"].as_str().unwrap_or("")) }
            })))
            div class="mt-2 flex flex-grow flex-col sm:flex-row lg:flex-grow-0" {
                (widgets::list_select(&ctx, "mediaType", &tt!(lang, "i18n.mediatype"), icons::line(outline::CIRCLE_STACK, "h-6 w-6"), &[
                    ("all", tt!(lang, "i18n.all")), ("movie", tt!(lang, "i18n.movies")), ("tv", tt!(lang, "i18n.tvshows")),
                ], &s.media_type))
                (widgets::list_select(&ctx, "filter", &tt!(lang, "i18n.filter"), icons::line(outline::FUNNEL, "h-6 w-6"),
                    &FILTERS.iter().map(|(v, k)| (*v, tt!(lang, k))).collect::<Vec<_>>(), &s.filter))
                div class="mb-2 flex flex-grow sm:mb-0 lg:flex-grow-0" {
                    form method="get" action=(ctx.path) class="flex flex-grow" {
                        @for (k, v) in super::form_urlencoded_pairs(&ctx.query).iter().filter(|(k, _)| k != "sort" && k != "page") {
                            input type="hidden" name=(k) value=(v);
                        }
                        span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-gray-100 sm:text-sm" {
                            (icons::line(outline::BARS3_BOTTOM_LEFT, "h-6 w-6"))
                        }
                        select id="sort" name="sort" aria-label=(tt!(lang, "i18n.sortby")) class="rounded-none border-r-0" data-autosubmit {
                            option value="added" selected[s.sort == "added"] { (t!(lang, &format!("{scope}.sortAdded"))) }
                            option value="modified" selected[s.sort == "modified"] { (t!(lang, &format!("{scope}.sortModified"))) }
                        }
                    }
                    a href=(widgets::with_params(&ctx, &[("sortDirection", Some(flipped.to_string())), ("page", None)]))
                        class=(widgets::button_class(Look::Default, Size::Md, "z-40 mr-2 rounded-l-none border !border-gray-500 !bg-gray-800 !px-3 !text-gray-500 hover:!bg-gray-400 hover:!text-white"))
                        aria-label=(direction_label) data-tip=(direction_label) {
                        span class="flex items-center" {
                            @if s.direction == "asc" { (icons::line(outline::ARROW_UP, "h-6 w-6")) } @else { (icons::line(outline::ARROW_DOWN, "h-6 w-6")) }
                        }
                    }
                }
            }
        }
        @if ctx.path == "/requests" { (tabs(&ctx)) }
        @if show_errors {
            div class="service-error-banner" role="alert" {
                (icons::line(outline::EXCLAMATION_TRIANGLE, "h-5 w-5 flex-shrink-0"))
                span { (t!(lang, &format!("{scope}.unableToConnect"), services = errors.join(", "))) }
            }
        }
        ul role="list" {
            @for i in &items { li class="py-2" { (i) } }
        }
        @if results.is_empty() {
            div class="flex w-full flex-col items-center justify-center py-24 text-white" {
                span class="text-2xl text-gray-400" { (t!(lang, "i18n.noresults")) }
                @if s.filter != "all" || s.media_type != "all" {
                    div class="mt-4" {
                        (widgets::link_button(&widgets::with_params(&ctx, &[("filter", Some("all".into())), ("mediaType", Some("all".into())), ("page", None)]),
                            Look::Primary, Size::Md, "", t!(lang, &format!("{scope}.showallrequests"))))
                    }
                }
            }
        }
        (widgets::pagination(&ctx, page, s.size, results.len(), data["pageInfo"]["results"].as_i64().unwrap_or(0), data["pageInfo"]["pages"].as_i64().unwrap_or(0)))
    };
    let title = match &other {
        Some(u) => format!("{heading} - {}", u["displayName"].as_str().unwrap_or("")),
        None => heading.clone(),
    };
    let mut response = ctx.render(layout::page(&ctx, &title, content));
    let saved = json!({
        "currentFilter": s.filter,
        "currentMediaType": s.media_type,
        "currentSort": s.sort,
        "currentSortDirection": s.direction,
        "currentPageSize": s.size,
    });
    if let Ok(v) = format!(
        "{COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax",
        urlencoding::encode(&saved.to_string())
    )
    .parse()
    {
        response.headers_mut().append(SET_COOKIE, v);
    }
    response
}

/// /requests
pub async fn all(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    list(ctx, None).await
}

/// /users/{id}/requests
pub async fn of_user(ctx: Ctx, Path(id): Path<String>) -> Response {
    if let Err(r) = ctx.guard_any(&[Permission::ManageRequests, Permission::RequestView]) {
        return r;
    }
    list(ctx, Some(id)).await
}
