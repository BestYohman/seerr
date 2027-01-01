//! The blocklist page (Blocklist, BlocklistedItem) and BlocklistedTagsBadge.

use axum::response::Response;
use futures::future::join_all;
use maud::{Markup, html};
use serde_json::Value;

use super::badges::{self, BadgeKind};
use super::widgets::{self, Look};
use super::{Ctx, layout};
use crate::icons::{self, outline};
use crate::permissions::Permission;
use crate::{t, tt};

/// BlocklistedTagsBadge: the keywords a title was blocklisted for
pub async fn tags_badge(ctx: &Ctx, tags: &str) -> Markup {
    let lang = ctx.lang();
    let inner = tags.get(1..tags.len().saturating_sub(1)).unwrap_or("");
    let ids: Vec<String> = inner.split(',').map(|s| s.trim().to_string()).collect();
    let names: Vec<String> = join_all(ids.iter().map(|id| async move {
        match ctx.get(&format!("/keyword/{id}")).await {
            Some(k) if k["name"].is_string() => k["name"].as_str().unwrap_or("").to_string(),
            _ => format!("[Invalid: {id}]"),
        }
    }))
    .await;
    let joined = names.join(", ");
    html! {
        span data-tip=(joined) {
            (badges::badge(BadgeKind::Dark, None, "items-center border border-red-500 !text-red-400", html! {
                (icons::line(outline::TAG, "mr-1 h-4"))
                (t!(lang, "components.Settings.blocklistedTagsText"))
                span class="sr-only" { ": " (joined) }
            }))
        }
    }
}

async fn item(ctx: &Ctx, item: &Value) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Blocklist";
    let kind = if item["mediaType"] == "movie" {
        "movie"
    } else {
        "tv"
    };
    let title = ctx
        .get(&format!("/{kind}/{}", item["tmdbId"]))
        .await
        .unwrap_or(Value::Null);
    let href = format!("/{kind}/{}", item["tmdbId"]);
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
    let by = if item["user"].is_object() {
        html! {
            a href={ "/users/" (item["user"]["id"]) } {
                span class="group flex items-center truncate" {
                    img src=(item["user"]["avatar"].as_str().unwrap_or("")) alt="" class="avatar-sm ml-1.5 object-cover" width="20" height="20";
                    span class="ml-1 truncate text-sm font-semibold group-hover:text-white group-hover:underline" { (item["user"]["displayName"].as_str().unwrap_or("")) }
                }
            }
        }
    } else if let Some(tags) = item["blocklistedTags"].as_str().filter(|t| !t.is_empty()) {
        html! { span class="ml-1" { (tags_badge(ctx, tags).await) } }
    } else {
        html! { span class="ml-1 truncate text-sm font-semibold" { "???" } }
    };
    let can_remove = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(Permission::ManageBlocklist));
    html! {
        div class="relative flex w-full flex-col justify-between overflow-hidden rounded-xl bg-gray-800 py-4 text-gray-400 shadow-md ring-1 ring-gray-700 xl:h-28 xl:flex-row" {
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
                        a href=(href) {
                            span class="mr-2 min-w-0 truncate text-lg font-bold text-white hover:underline xl:text-xl" { (name) }
                        }
                    }
                }
                div class="z-10 ml-4 mt-4 flex w-full flex-col justify-center overflow-hidden pr-4 text-sm sm:ml-2 sm:mt-0 xl:flex-1 xl:pr-0" {
                    div class="card-field" {
                        span class="card-field-name" { "Status" }
                        (badges::badge(BadgeKind::Danger, None, "", t!(lang, "i18n.blocklisted")))
                    }
                    @if let Some(date) = item["createdAt"].as_str() {
                        div class="card-field" {
                            span class="card-field-name" { (t!(lang, "i18n.blocklisted")) }
                            span class="flex truncate text-sm text-gray-300" {
                                (t!(lang, &format!("{scope}.blocklistedby"), date = badges::time(date, "relative"), user = by))
                            }
                        }
                    }
                    div class="card-field" {
                        @if kind == "movie" {
                            div class="pointer-events-none z-40 self-start rounded-full border border-blue-500 bg-blue-600/80 shadow-md" {
                                div class="flex h-4 items-center px-2 py-2 text-center text-xs font-medium uppercase tracking-wider text-white sm:h-5" { (t!(lang, "i18n.movie")) }
                            }
                        } @else {
                            div class="pointer-events-none z-40 self-start rounded-full border border-purple-600 bg-purple-600/80 shadow-md" {
                                div class="flex h-4 items-center px-2 py-2 text-center text-xs font-medium uppercase tracking-wider text-white sm:h-5" { (t!(lang, "i18n.tvshow")) }
                            }
                        }
                    }
                }
            }
            div class="z-10 mt-4 flex w-full flex-col justify-center space-y-2 pl-4 pr-4 xl:mt-0 xl:w-96 xl:items-end xl:pl-0" {
                @if can_remove {
                    (super::manage::confirm_button(ctx, "blocklist-remove", &[
                        ("tmdbId", item["tmdbId"].to_string()),
                        ("mediaType", kind.to_string()),
                        ("title", name.clone()),
                    ], &ctx.here(), html! {
                        (icons::solid(crate::icons::solid::TRASH, ""))
                        span { (t!(lang, "i18n.removefromBlocklist")) }
                    }, "w-full"))
                }
            }
        }
    }
}

/// /blocklist
pub async fn page(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard_any(&[Permission::ManageBlocklist, Permission::ViewBlocklist]) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Blocklist";
    let (page, size) = widgets::paging(&ctx, 10);
    let filter = ctx
        .query_param("filter")
        .filter(|f| ["all", "manual", "blocklistedTags"].contains(&f.as_str()))
        .unwrap_or_else(|| "manual".into());
    let search = ctx.query_param("search").unwrap_or_default();
    let mut path = format!(
        "/blocklist/?take={size}&skip={}&filter={filter}",
        (page - 1) * size
    );
    if !search.is_empty() {
        path.push_str(&format!("&search={}", urlencoding::encode(&search)));
    }
    let Some(data) = ctx.get(&path).await else {
        return widgets::error_page(&ctx, 500);
    };
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let items = join_all(results.iter().map(|r| item(&ctx, r))).await;
    let title = tt!(lang, "i18n.blocklist");
    let content = html! {
        div class="mb-4 flex flex-col justify-between lg:flex-row lg:items-end" {
            (layout::header(&html! { (title) }, None))
            div class="mt-2 flex flex-grow flex-col sm:flex-row lg:flex-grow-0" {
                (widgets::list_select(&ctx, "filter", &tt!(lang, "i18n.filter"), icons::line(outline::FUNNEL, "h-6 w-6"), &[
                    ("all", tt!(lang, "i18n.all")),
                    ("manual", tt!(lang, &format!("{scope}.filterManual"))),
                    ("blocklistedTags", tt!(lang, &format!("{scope}.filterBlocklistedTags"))),
                ], &filter))
                form method="get" action="/blocklist" role="search" aria-label=(tt!(lang, "i18n.blocklist")) class="mb-2 flex flex-grow sm:mb-0 sm:mr-2 md:flex-grow-0" {
                    input type="hidden" name="filter" value=(filter);
                    span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-sm text-gray-100" {
                        (icons::line(outline::MAGNIFYING_GLASS, "h-6 w-6"))
                    }
                    input type="search" name="search" class="rounded-r-only" aria-label=(tt!(lang, "i18n.search")) value=(search) data-search-as-you-type;
                }
            }
        }
        @if results.is_empty() {
            div class="flex w-full flex-col items-center justify-center py-24 text-white" {
                span class="text-2xl text-gray-400" { (t!(lang, "i18n.noresults")) }
                @if filter != "all" {
                    div class="mt-4" {
                        (widgets::link_button(&widgets::with_params(&ctx, &[("filter", Some("all".into())), ("page", None)]), Look::Primary, widgets::Size::Md, "", t!(lang, &format!("{scope}.showAllBlocklisted"))))
                    }
                }
            }
        } @else {
            @for i in &items { div class="py-2" { (i) } }
        }
        (widgets::pagination(&ctx, page, size, results.len(), data["pageInfo"]["results"].as_i64().unwrap_or(0), data["pageInfo"]["pages"].as_i64().unwrap_or(0)))
    };
    ctx.render(layout::page(&ctx, &title, content))
}
