//! The issues pages: the list (IssueList, IssueItem) and one issue
//! (IssueDetails with IssueDescription and IssueComment).

use axum::extract::Path;
use axum::http::header::SET_COOKIE;
use axum::response::Response;
use futures::future::join_all;
use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind};
use super::manage::ISSUE_TYPES;
use super::widgets::{self, Dialog, DialogButton, Look, Size};
use super::{Ctx, flash_cookie, form_urlencoded_pairs, layout, see_other};
use crate::icons::{self, outline, solid};
use crate::permissions::Permission;
use crate::{t, tt};

const COOKIE: &str = "il-filter-settings";

/// ReactMarkdown with only paragraphs, emphasis and lists allowed: other
/// elements go with what is in them, and HTML is left out
pub fn markdown(text: &str) -> Markup {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut out = String::new();
    let mut skip = 0usize;
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    for event in Parser::new(text) {
        match event {
            Event::Start(tag) => {
                if skip > 0 {
                    skip += 1;
                    continue;
                }
                match tag {
                    Tag::Paragraph => out.push_str("<p>"),
                    Tag::Emphasis => out.push_str("<em>"),
                    Tag::Strong => out.push_str("<strong>"),
                    Tag::List(None) => out.push_str("<ul>\n"),
                    Tag::List(Some(1)) => out.push_str("<ol>\n"),
                    Tag::List(Some(n)) => out.push_str(&format!("<ol start=\"{n}\">\n")),
                    Tag::Item => out.push_str("<li>"),
                    _ => skip = 1,
                }
            }
            Event::End(end) => {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                match end {
                    TagEnd::Paragraph => out.push_str("</p>\n"),
                    TagEnd::Emphasis => out.push_str("</em>"),
                    TagEnd::Strong => out.push_str("</strong>"),
                    TagEnd::List(false) => out.push_str("</ul>\n"),
                    TagEnd::List(true) => out.push_str("</ol>\n"),
                    TagEnd::Item => out.push_str("</li>\n"),
                    _ => {}
                }
            }
            Event::Text(t) if skip == 0 => out.push_str(&esc(&t)),
            Event::SoftBreak if skip == 0 => out.push('\n'),
            _ => {}
        }
    }
    PreEscaped(out)
}

fn issue_name(lang: &str, issue_type: &Value, unknown_key: &str) -> Markup {
    match ISSUE_TYPES.iter().find(|(t, _)| issue_type == t) {
        Some((_, key)) => t!(lang, key),
        None => t!(lang, unknown_key),
    }
}

/// IssueItem
async fn item(ctx: &Ctx, issue: &Value) -> Markup {
    let lang = ctx.lang();
    let scope = "components.IssueList.IssueItem";
    let kind = if issue["media"]["mediaType"] == "movie" {
        "movie"
    } else {
        "tv"
    };
    let tmdb_id = &issue["media"]["tmdbId"];
    let Some(title) = ctx.get(&format!("/{kind}/{tmdb_id}")).await else {
        return html! { div { "uh oh" } };
    };
    let href = format!("/{kind}/{tmdb_id}");
    let is_movie = title["title"].is_string();
    let name = title["title"]
        .as_str()
        .or(title["name"].as_str())
        .unwrap_or("");
    let year = title[if is_movie {
        "releaseDate"
    } else {
        "firstAirDate"
    }]
    .as_str()
    .and_then(|d| d.get(..4))
    .unwrap_or("");
    let description = issue["comments"][0]["message"].as_str().unwrap_or("");
    let short: String = description.chars().take(120).collect();
    let truncated = description.chars().count() > 120;
    let season = issue["problemSeason"].as_i64().unwrap_or(0);
    let episode = issue["problemEpisode"].as_i64().unwrap_or(0);
    let can_see = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_any(&[Permission::ManageIssues, Permission::ViewIssues]));
    let open = issue["status"] == 1;
    let view = format!("/issues/{}", issue["id"]);
    html! {
        div class="relative flex w-full flex-col justify-between overflow-hidden rounded-xl bg-gray-800 py-4 text-gray-400 shadow-md ring-1 ring-gray-700 xl:flex-row" {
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
                        div class="pt-0.5 text-xs text-white sm:pt-1" { (year) }
                        a href=(href) class="mr-2 min-w-0 truncate text-lg font-bold text-white hover:underline xl:text-xl" { (name) }
                        @if !description.is_empty() {
                            div class="mt-1 max-w-full" {
                                div class="overflow-hidden text-sm text-gray-300" {
                                    @if truncated {
                                        span class="block cursor-help truncate transition-colors hover:text-gray-200" data-tip=(description) {
                                            span aria-hidden="true" { (short) "..." }
                                            span class="sr-only" { (t!(lang, &format!("{scope}.descriptionpreview"))) ": " (description) }
                                        }
                                    } @else {
                                        span class="block break-words" { (description) }
                                    }
                                }
                            }
                        }
                        @if !is_movie {
                            div class="card-field mt-1" {
                                span {
                                    span class="card-field-name" { (t!(lang, &format!("{scope}.seasons"), seasonCount = if season > 0 { 1 } else { 0 })) }
                                    span class="mr-4 uppercase" {
                                        (badges::badge(BadgeKind::Default, None, "", html! { @if season > 0 { (season) } @else { (t!(lang, "i18n.all")) } }))
                                    }
                                }
                                @if season > 0 {
                                    span {
                                        span class="card-field-name" { (t!(lang, &format!("{scope}.episodes"), episodeCount = if episode > 0 { 1 } else { 0 })) }
                                        span class="uppercase" {
                                            (badges::badge(BadgeKind::Default, None, "", html! { @if episode > 0 { (episode) } @else { (t!(lang, "i18n.all")) } }))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div class="z-10 ml-4 mt-4 flex w-full flex-col justify-center overflow-hidden pr-4 text-sm sm:ml-2 sm:mt-0 xl:flex-1 xl:pr-0" {
                    div class="card-field" {
                        span class="card-field-name" { (t!(lang, &format!("{scope}.issuestatus"))) }
                        @if open {
                            (badges::badge(BadgeKind::Warning, Some(&view), "", t!(lang, "i18n.open")))
                        } @else {
                            (badges::badge(BadgeKind::Success, Some(&view), "", t!(lang, "i18n.resolved")))
                        }
                    }
                    div class="card-field" {
                        span class="card-field-name" { (t!(lang, &format!("{scope}.issuetype"))) }
                        span class="flex truncate text-sm text-gray-300" { (issue_name(lang, &issue["issueType"], &format!("{scope}.unknownissuetype"))) }
                    }
                    div class="card-field" {
                        span class="card-field-name" { (t!(lang, &format!("{scope}.opened"))) }
                        span class="flex truncate text-sm text-gray-300" {
                            @let when = badges::time(issue["createdAt"].as_str().unwrap_or(""), "relative");
                            @if can_see {
                                (t!(lang, &format!("{scope}.openeduserdate"), date = when, user = html! {
                                    a href={ "/users/" (issue["createdBy"]["id"]) } class="group flex items-center truncate" {
                                        img src=(issue["createdBy"]["avatar"].as_str().unwrap_or("")) alt="" class="avatar-sm ml-1.5 object-cover" width="20" height="20";
                                        span class="truncate text-sm font-semibold group-hover:text-white group-hover:underline" { (issue["createdBy"]["displayName"].as_str().unwrap_or("")) }
                                    }
                                }))
                            } @else {
                                (when)
                            }
                        }
                    }
                }
            }
            div class="z-10 mt-4 flex w-full flex-col justify-center pl-4 pr-4 xl:mt-0 xl:w-96 xl:items-end xl:pl-0" {
                span class="w-full" {
                    (widgets::link_button(&view, Look::Primary, Size::Md, "w-full", html! { (icons::line(outline::EYE, "")) span { (t!(lang, &format!("{scope}.viewissue"))) } }))
                }
            }
        }
    }
}

fn saved_settings(ctx: &Ctx) -> Value {
    ctx.headers
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().strip_prefix(&format!("{COOKIE}=")))
        .filter_map(|v| urlencoding::decode(v).ok())
        .find_map(|v| serde_json::from_str(&v).ok())
        .unwrap_or(Value::Null)
}

/// /issues
pub async fn list(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard_any(&[
        Permission::ManageIssues,
        Permission::CreateIssues,
        Permission::ViewIssues,
    ]) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.IssueList";
    let saved = saved_settings(&ctx);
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
    let filter = pick(
        "filter",
        "currentFilter",
        &["all", "open", "resolved"],
        "open",
    );
    let sort = pick("sort", "currentSort", &["added", "modified"], "added");
    let size = ctx
        .query_param("size")
        .and_then(|s| s.parse().ok())
        .or_else(|| saved["currentPageSize"].as_i64())
        .filter(|s| [5, 10, 25, 50, 100].contains(s))
        .unwrap_or(10);
    let page = ctx
        .query_param("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(1);
    let Some(data) = ctx
        .get(&format!(
            "/issue?take={size}&skip={}&filter={filter}&sort={sort}",
            (page - 1) * size
        ))
        .await
    else {
        return widgets::error_page(&ctx, 500);
    };
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let items = join_all(results.iter().map(|i| item(&ctx, i))).await;
    let heading = tt!(lang, &format!("{scope}.issues"));
    let content = html! {
        div class="mb-4 flex flex-col justify-between lg:flex-row lg:items-end" {
            (layout::header(&html! { (heading) }, None))
            div class="mt-2 flex flex-grow flex-col sm:flex-row lg:flex-grow-0" {
                (widgets::list_select(&ctx, "filter", &tt!(lang, "i18n.filter"), icons::line(outline::FUNNEL, "h-6 w-6"), &[
                    ("all", tt!(lang, "i18n.all")), ("open", tt!(lang, "i18n.open")), ("resolved", tt!(lang, "i18n.resolved")),
                ], &filter))
                (widgets::list_select(&ctx, "sort", &tt!(lang, "i18n.sortby"), icons::line(outline::BARS_ARROW_DOWN, "h-6 w-6"), &[
                    ("added", tt!(lang, &format!("{scope}.sortAdded"))), ("modified", tt!(lang, &format!("{scope}.sortModified"))),
                ], &sort))
            }
        }
        @for i in &items { div class="py-2" { (i) } }
        @if results.is_empty() {
            div class="flex w-full flex-col items-center justify-center py-24 text-white" {
                span class="text-2xl text-gray-400" { (t!(lang, "i18n.noresults")) }
                @if filter != "all" {
                    div class="mt-4" {
                        (widgets::link_button(&widgets::with_params(&ctx, &[("filter", Some("all".into())), ("page", None)]), Look::Primary, Size::Md, "", t!(lang, &format!("{scope}.showallissues"))))
                    }
                }
            }
        }
        (widgets::pagination(&ctx, page, size, results.len(), data["pageInfo"]["results"].as_i64().unwrap_or(0), data["pageInfo"]["pages"].as_i64().unwrap_or(0)))
    };
    let mut response = ctx.render(layout::page(&ctx, &heading, content));
    let saved = json!({ "currentFilter": filter, "currentSort": sort, "currentPageSize": size });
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

fn options_menu(items: Vec<(String, String)>) -> Markup {
    html! {
        details class="relative inline-block text-left" data-menu {
            summary class="flex cursor-pointer list-none items-center rounded-full text-gray-400 hover:text-gray-200 focus:outline-none focus:ring-2 focus:ring-indigo-500 focus:ring-offset-2 focus:ring-offset-gray-100" {
                span class="sr-only" { "Open options" }
                (icons::solid(solid::ELLIPSIS_VERTICAL, "h-5 w-5"))
            }
            div class="absolute right-0 z-40 mt-2 w-56 origin-top-right rounded-md bg-gray-700 shadow-lg ring-1 ring-black ring-opacity-5 focus:outline-none" {
                div class="py-1" {
                    @for (href, text) in &items {
                        a href=(href) class="block w-full px-4 py-2 text-left text-sm text-gray-100 hover:bg-gray-600 hover:text-white focus:bg-gray-600 focus:text-white" { (text) }
                    }
                }
            }
        }
    }
}

fn user_href(ctx: &Ctx, u: &Value) -> String {
    if ctx.viewer.user.as_ref().map(|me| me.id) == u["id"].as_i64() {
        "/profile".into()
    } else {
        format!("/users/{}", u["id"])
    }
}

/// /issues/{id}
pub async fn details(ctx: Ctx, Path(id): Path<String>) -> Response {
    if let Err(r) = ctx.guard_any(&[
        Permission::ManageIssues,
        Permission::CreateIssues,
        Permission::ViewIssues,
    ]) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.IssueDetails";
    let Some(issue) = ctx.get(&format!("/issue/{id}")).await else {
        return widgets::error_with(&ctx, 404, &tt!(lang, "pages.somethingwentwrong"));
    };
    let kind = issue["media"]["mediaType"]
        .as_str()
        .unwrap_or("movie")
        .to_string();
    let Some(data) = ctx
        .get(&format!("/{kind}/{}", issue["media"]["tmdbId"]))
        .await
    else {
        return widgets::error_with(&ctx, 404, &tt!(lang, "pages.somethingwentwrong"));
    };
    let user = ctx.viewer.user.as_ref();
    let me = user.map(|u| u.id);
    let manage = user.is_some_and(|u| u.has_permission(Permission::ManageIssues));
    let admin = user.is_some_and(|u| u.has_permission(Permission::Admin));
    let belongs = issue["createdBy"]["id"].as_i64() == me;
    let comments = issue["comments"].as_array().cloned().unwrap_or_default();
    let first = comments.first().cloned().unwrap_or(Value::Null);
    let others: Vec<Value> = comments.iter().skip(1).cloned().collect();
    let title = data["title"]
        .as_str()
        .or(data["name"].as_str())
        .unwrap_or("")
        .to_string();
    let year = data[if kind == "movie" {
        "releaseDate"
    } else {
        "firstAirDate"
    }]
    .as_str()
    .and_then(|d| d.get(..4));
    let editing_description = ctx.query_param("edit").as_deref() == Some("description") && belongs;
    let editing_comment = ctx
        .query_param("editComment")
        .and_then(|c| c.parse::<i64>().ok());
    let here = format!("/issues/{id}");
    let ua = ctx
        .headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ios = ["iPad", "iPhone", "iPod"].iter().any(|d| ua.contains(d))
        && ctx.app.settings.i64("/main/mediaServerType") == 1;
    let pick = |plain: &str, ios_key: &str| {
        data["mediaInfo"][if ios { ios_key } else { plain }]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let (media_url, media_url4k) = (
        pick("mediaUrl", "iOSPlexUrl"),
        pick("mediaUrl4k", "iOSPlexUrl4k"),
    );
    let server = widgets::media_server_name(&ctx);
    let arr = if kind == "movie" { "Radarr" } else { "Sonarr" };
    let media = &issue["media"];
    let season = issue["problemSeason"].as_i64().unwrap_or(0);
    let episode = issue["problemEpisode"].as_i64().unwrap_or(0);
    let facts = html! {
        div class="media-facts" {
            div class="media-fact" {
                span { (t!(lang, &format!("{scope}.issuetype"))) }
                span class="media-fact-value" { (issue_name(lang, &issue["issueType"], &format!("{scope}.unknownissuetype"))) }
            }
            @if kind == "tv" {
                div class="media-fact" {
                    span { (t!(lang, &format!("{scope}.problemseason"))) }
                    span class="media-fact-value" {
                        @if season > 0 { (t!(lang, &format!("{scope}.season"), seasonNumber = season)) } @else { (t!(lang, &format!("{scope}.allseasons"))) }
                    }
                }
                @if season > 0 {
                    div class="media-fact" {
                        span { (t!(lang, &format!("{scope}.problemepisode"))) }
                        span class="media-fact-value" {
                            @if episode > 0 { (t!(lang, &format!("{scope}.episode"), episodeNumber = episode)) } @else { (t!(lang, &format!("{scope}.allepisodes"))) }
                        }
                    }
                }
            }
            div class="media-fact" {
                span { (t!(lang, &format!("{scope}.lastupdated"))) }
                span class="media-fact-value" { (badges::time(issue["updatedAt"].as_str().unwrap_or(""), "relative")) }
            }
        }
    };
    let ghost = |href: &str, icon: Markup, text: Markup| {
        html! {
            a href=(href) target="_blank" rel="noreferrer" class=(widgets::button_class(Look::Ghost, Size::Md, "w-full")) {
                span class="flex items-center" { (icon) span { (text) } }
            }
        }
    };
    let links = html! {
        div class="mb-6 mt-4 flex flex-col space-y-2" {
            @if media["mediaUrl"].as_str().is_some_and(|s| !s.is_empty()) {
                (ghost(media_url.as_deref().unwrap_or(""), icons::solid(solid::PLAY, ""), t!(lang, &format!("{scope}.playonplex"), mediaServerName = server)))
            }
            @if let Some(s) = media["serviceUrl"].as_str().filter(|s| !s.is_empty() && admin) {
                (ghost(s, icons::line(outline::SERVER, ""), t!(lang, &format!("{scope}.openinarr"), arr = arr)))
            }
            @if media["mediaUrl4k"].as_str().is_some_and(|s| !s.is_empty()) {
                (ghost(media_url4k.as_deref().unwrap_or(""), icons::solid(solid::PLAY, ""), t!(lang, &format!("{scope}.play4konplex"), mediaServerName = server)))
            }
            @if let Some(s) = media["serviceUrl4k"].as_str().filter(|s| !s.is_empty() && admin) {
                (ghost(s, icons::line(outline::SERVER, ""), t!(lang, &format!("{scope}.openin4karr"), arr = arr)))
            }
        }
    };
    let dscope = "components.IssueDetails.IssueDescription";
    let mut description_menu = Vec::new();
    if belongs {
        description_menu.push((
            format!("{here}?edit=description#description"),
            tt!(lang, &format!("{dscope}.edit")),
        ));
    }
    if manage || others.is_empty() {
        description_menu.push((
            format!("{here}/delete"),
            tt!(lang, &format!("{dscope}.deleteissue")),
        ));
    }
    let cscope = "components.IssueDetails.IssueComment";
    let comment = |c: &Value| {
        let reversed = issue["createdBy"]["id"] == c["user"]["id"];
        let active = c["user"]["id"].as_i64() == me;
        let cid = c["id"].as_i64().unwrap_or(0);
        let mut menu = Vec::new();
        if active {
            menu.push((
                format!("{here}?editComment={cid}#comment-{cid}"),
                tt!(lang, &format!("{cscope}.edit")),
            ));
        }
        menu.push((
            format!("{here}/comment/{cid}/delete"),
            tt!(lang, &format!("{cscope}.delete")),
        ));
        let edited = c["createdAt"] != c["updatedAt"];
        let name_link = html! {
            a href=(user_href(&ctx, &c["user"])) class="font-semibold text-gray-100 transition duration-300 hover:text-white hover:underline" {
                (c["user"]["displayName"].as_str().unwrap_or(""))
            }
        };
        html! {
            div id={ "comment-" (cid) } class={ "flex mt-4 space-x-4 " (if reversed { "flex-row" } else { "flex-row-reverse space-x-reverse" }) } {
                a href=(user_href(&ctx, &c["user"])) aria-label=(c["user"]["displayName"].as_str().unwrap_or("")) {
                    img src=(c["user"]["avatar"].as_str().unwrap_or("")) alt="" width="40" height="40"
                        class="h-10 w-10 scale-100 transform-gpu rounded-full object-cover ring-1 ring-gray-500 transition duration-300 hover:scale-105";
                }
                div class="relative flex-1" {
                    div class="w-full rounded-md shadow ring-1 ring-gray-500" {
                        @if active || manage {
                            div class="absolute right-1 top-2 z-40" { (options_menu(menu)) }
                        }
                        div class={ "absolute top-3 z-10 h-3 w-3 rotate-45 bg-gray-800 shadow ring-1 ring-gray-500 " (if reversed { "-left-1" } else { "-right-1" }) } {}
                        div class="relative z-20 w-full rounded-md bg-gray-800 py-4 pl-4 pr-8" {
                            @if editing_comment == Some(cid) && active {
                                form method="post" action={ "/actions/comment-edit" } {
                                    (ctx.csrf_field())
                                    input type="hidden" name="back" value={ (here) "#comment-" (cid) };
                                    input type="hidden" name="id" value=(cid);
                                    textarea id="newMessage" name="message" aria-label=(tt!(lang, &format!("{cscope}.commenttext"))) class="h-24" required autofocus { (c["message"].as_str().unwrap_or("")) }
                                    div class="mt-4 flex items-center justify-end space-x-2" {
                                        (widgets::link_button(&format!("{here}#comment-{cid}"), Look::Default, Size::Md, "", t!(lang, "i18n.cancel")))
                                        button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) { span class="flex items-center" { (t!(lang, "i18n.save")) } }
                                    }
                                }
                            } @else {
                                div class="prose w-full max-w-full" { (markdown(c["message"].as_str().unwrap_or(""))) }
                            }
                        }
                    }
                    div class={ "flex items-center justify-between pt-2 text-xs " (if reversed { "flex-row-reverse" } else { "flex-row" }) } {
                        span {
                            (t!(lang, &format!("{cscope}.{}", if edited { "postedbyedited" } else { "postedby" }),
                                username = name_link, relativeTime = badges::time(c["createdAt"].as_str().unwrap_or(""), "relative")))
                        }
                    }
                }
            }
        }
    };
    let open = issue["status"] == 1;
    let content = html! {
        div class="media-page" style="height: 493px" {
            @if let Some(b) = data["backdropPath"].as_str().filter(|s| !s.is_empty()) {
                div class="media-page-bg-image" {
                    img src=(ctx.tmdb_image("w1920_and_h800_multi_faces/", b)) alt="" class="absolute inset-0 h-full w-full object-cover";
                    div class="absolute inset-0" style="background-image: linear-gradient(180deg, rgba(17, 24, 39, 0.47) 0%, rgba(17, 24, 39, 1) 100%)" {}
                }
            }
            div class="media-header" {
                div class="media-poster" {
                    @let src = match data["posterPath"].as_str().filter(|s| !s.is_empty()) {
                        Some(p) => ctx.tmdb_image("w600_and_h900_bestv2", p),
                        None => "/images/seerr_poster_not_found.png".to_string(),
                    };
                    img src=(src) alt="" width="600" height="900" style="width: 100%; height: auto";
                }
                div class="media-title" {
                    div class="media-status" {
                        @if open { (badges::badge(BadgeKind::Warning, None, "", t!(lang, "i18n.open"))) }
                        @else if issue["status"] == 2 { (badges::badge(BadgeKind::Success, None, "", t!(lang, "i18n.resolved"))) }
                    }
                    h1 {
                        a href={ "/" (if kind == "movie" { "movie" } else { "tv" }) "/" (data["id"]) } class="hover:underline" { (title) }
                        " "
                        @if let Some(y) = year { span class="media-year" { "(" (y) ")" } }
                    }
                    span class="media-attributes" {
                        (t!(lang, &format!("{scope}.openedby"),
                            issueId = issue["id"].as_i64().unwrap_or(0),
                            username = html! {
                                a href=(user_href(&ctx, &issue["createdBy"])) class="group ml-1 inline-flex h-full items-center xl:ml-1.5" {
                                    img src=(issue["createdBy"]["avatar"].as_str().unwrap_or("")) alt="" width="20" height="20"
                                        class="mr-0.5 h-5 w-5 scale-100 transform-gpu rounded-full object-cover transition duration-300 group-hover:scale-105 xl:mr-1 xl:h-6 xl:w-6";
                                    span class="font-semibold text-gray-100 transition duration-300 group-hover:text-white group-hover:underline" { (issue["createdBy"]["displayName"].as_str().unwrap_or("")) }
                                }
                            },
                            relativeTime = badges::time(issue["createdAt"].as_str().unwrap_or(""), "relative")))
                    }
                }
            }
            div class="relative z-10 mt-6 flex text-gray-300" {
                div class="flex-1 lg:pr-4" {
                    div class="relative" id="description" {
                        div class="flex items-center justify-between" {
                            h2 class="font-semibold text-gray-100 lg:text-xl" { (t!(lang, &format!("{dscope}.description"))) }
                            @if (manage || belongs) && !description_menu.is_empty() { (options_menu(description_menu)) }
                        }
                        @if editing_description {
                            form method="post" action="/actions/comment-edit" class="mt-4" {
                                (ctx.csrf_field())
                                input type="hidden" name="back" value=(here);
                                input type="hidden" name="id" value=(first["id"]);
                                input type="hidden" name="description" value="1";
                                textarea id="newMessage" name="message" aria-label=(tt!(lang, &format!("{dscope}.description"))) class="h-40" autofocus { (first["message"].as_str().unwrap_or("")) }
                                div class="mt-2 flex justify-end" {
                                    (widgets::link_button(&here, Look::Default, Size::Md, "mr-2", html! { span { (t!(lang, "i18n.cancel")) } }))
                                    button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) { span class="flex items-center" { span { (t!(lang, "i18n.save")) } } }
                                }
                            }
                        } @else {
                            div class="prose mt-4" { (markdown(first["message"].as_str().unwrap_or(""))) }
                        }
                    }
                    div class="mt-8 lg:hidden" { (facts) (links) }
                    div class="mt-6" {
                        h2 class="font-semibold text-gray-100 lg:text-xl" { (t!(lang, &format!("{scope}.comments"))) }
                        @for c in &others { (comment(c)) }
                        @if others.is_empty() {
                            div class="mb-10 mt-4 text-gray-400" { span { (t!(lang, &format!("{scope}.nocomments"))) } }
                        }
                        @if manage || belongs {
                            form method="post" action="/actions/issue-comment" data-comment-form {
                                (ctx.csrf_field())
                                input type="hidden" name="back" value=(here);
                                input type="hidden" name="id" value=(issue["id"]);
                                div class="my-6" {
                                    textarea id="message" name="message" aria-label=(tt!(lang, &format!("{scope}.commentplaceholder")))
                                        placeholder=(tt!(lang, &format!("{scope}.commentplaceholder"))) class="h-20" {}
                                    div class="mt-4 flex items-center justify-end space-x-2" {
                                        @if open {
                                            button type="submit" name="status" value="resolved" class=(widgets::button_class(Look::Danger, Size::Md, ""))
                                                data-with-text=(tt!(lang, &format!("{scope}.closeissueandcomment"))) data-without-text=(tt!(lang, &format!("{scope}.closeissue"))) {
                                                span class="flex items-center" { (icons::solid(solid::CHECK_CIRCLE, "")) span data-label { (t!(lang, &format!("{scope}.closeissue"))) } }
                                            }
                                        } @else {
                                            button type="submit" name="status" value="open" class=(widgets::button_class(Look::Default, Size::Md, ""))
                                                data-with-text=(tt!(lang, &format!("{scope}.reopenissueandcomment"))) data-without-text=(tt!(lang, &format!("{scope}.reopenissue"))) {
                                                span class="flex items-center" { (icons::line(outline::ARROW_PATH, "")) span data-label { (t!(lang, &format!("{scope}.reopenissue"))) } }
                                            }
                                        }
                                        button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) data-needs-text {
                                            span class="flex items-center" { (icons::solid(solid::CHAT_BUBBLE_OVAL_LEFT_ELLIPSIS, "")) span { (t!(lang, &format!("{scope}.leavecomment"))) } }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div class="hidden lg:block lg:w-80 lg:pl-4" { (facts) (links) }
            }
            div class="extra-bottom-space relative" {}
        }
    };
    let page_title = format!(
        "{} - {title}",
        tt!(lang, &format!("{scope}.issuepagetitle"))
    );
    ctx.render(layout::page(&ctx, &page_title, content))
}

/// The confirmation before an issue or a comment is deleted
async fn confirm_delete(
    ctx: Ctx,
    id: String,
    comment: Option<String>,
    body: Option<String>,
) -> Response {
    if let Err(r) = ctx.guard_any(&[
        Permission::ManageIssues,
        Permission::CreateIssues,
        Permission::ViewIssues,
    ]) {
        return r;
    }
    let lang = ctx.lang();
    let here = format!("/issues/{id}");
    let (title_key, text_key, ok_key) = match &comment {
        Some(_) => (
            "components.IssueDetails.IssueComment.delete",
            "components.IssueDetails.IssueComment.areyousuredelete",
            "components.IssueDetails.IssueComment.delete",
        ),
        None => (
            "components.IssueDetails.deleteissue",
            "components.IssueDetails.deleteissueconfirm",
            "components.IssueDetails.deleteissue",
        ),
    };
    if body.is_some() {
        let sent = body
            .as_deref()
            .map(form_urlencoded_pairs)
            .unwrap_or_default();
        if sent.iter().any(|(k, v)| k == "op" && v == "ok") {
            return match &comment {
                Some(c) => {
                    ctx.api("DELETE", &format!("/issueComment/{c}"), None).await;
                    see_other(&here, &[])
                }
                None => match ctx.api("DELETE", &format!("/issue/{id}"), None).await.0 {
                    200..=299 => see_other(
                        "/issues",
                        &[flash_cookie(
                            "success",
                            &tt!(lang, "components.IssueDetails.toastissuedeleted"),
                        )],
                    ),
                    _ => see_other(
                        &here,
                        &[flash_cookie(
                            "error",
                            &tt!(lang, "components.IssueDetails.toastissuedeletefailed"),
                        )],
                    ),
                },
            };
        }
    }
    let dialog = Dialog {
        title: Some(tt!(lang, title_key)),
        subtitle: None,
        backdrop: None,
        action: ctx.path.clone(),
        body: html! { (t!(lang, text_key)) },
        ok: Some(DialogButton {
            text: tt!(lang, ok_key),
            look: Look::Danger,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: None,
        tertiary: None,
        cancel: Some(DialogButton {
            text: tt!(lang, "i18n.cancel"),
            look: Look::Default,
            op: None,
            href: Some(here.clone()),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, title_key),
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn delete_issue(ctx: Ctx, Path(id): Path<String>) -> Response {
    confirm_delete(ctx, id, None, None).await
}
pub async fn delete_issue_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    confirm_delete(ctx, id, None, Some(body)).await
}
pub async fn delete_comment(ctx: Ctx, Path((id, c)): Path<(String, String)>) -> Response {
    confirm_delete(ctx, id, Some(c), None).await
}
pub async fn delete_comment_post(
    ctx: Ctx,
    Path((id, c)): Path<(String, String)>,
    body: String,
) -> Response {
    confirm_delete(ctx, id, Some(c), Some(body)).await
}

#[cfg(test)]
mod tests {
    use super::markdown;

    #[test]
    fn markdown_keeps_only_what_seerr_allows() {
        assert_eq!(
            markdown("**a** _b_").0,
            "<p><strong>a</strong> <em>b</em></p>\n"
        );
        assert_eq!(markdown("# Title\n\ntext").0, "<p>text</p>\n");
        assert_eq!(
            markdown("- one\n- two").0,
            "<ul>\n<li>one</li>\n<li>two</li>\n</ul>\n"
        );
        assert_eq!(markdown("<b>x</b> y").0, "<p>x y</p>\n");
        assert_eq!(markdown("a [link](http://x) b").0, "<p>a  b</p>\n");
    }
}
