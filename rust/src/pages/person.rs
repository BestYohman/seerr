//! The person page (PersonDetails) and the collection page
//! (CollectionDetails).

use axum::extract::Path;
use axum::response::Response;
use maud::{Markup, html};
use serde_json::Value;

use super::badges::{self, StatusBadge};
use super::cards::{self, Title, status};
use super::widgets::{self, ExternalLinks, Look, MainButton, MenuItem, Size};
use super::{Ctx, layout};
use crate::icons::{self, outline};
use crate::permissions::Permission;
use crate::{t, tt};

/// The credits of one kind, one card a title, the roles joined, the most
/// voted first
fn grouped(list: &Value, media_type: &str, role: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for item in list.as_array().into_iter().flatten() {
        if media_type != "all" && item["mediaType"] != media_type {
            continue;
        }
        match out.iter_mut().find(|o| o["id"] == item["id"]) {
            Some(existing) => {
                let joined = format!(
                    "{}, {}",
                    existing[role].as_str().unwrap_or(""),
                    item[role].as_str().unwrap_or("")
                );
                existing[role] = Value::String(joined);
            }
            None => out.push(item.clone()),
        }
    }
    // Seerr's sort: higher vote counts first; ties keep no particular order
    out.sort_by(|a, b| {
        let av = a["voteCount"].as_f64().unwrap_or(0.0);
        let bv = b["voteCount"].as_f64().unwrap_or(0.0);
        bv.partial_cmp(&av).unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// A TitleCard as the person page has it: no download or watchlist state
fn plain_title(media: &Value) -> Option<Title> {
    let mut t = Title::from_result(media)?;
    t.in_progress = false;
    t.on_watchlist = false;
    Some(t)
}

fn credit_cards(
    ctx: &Ctx,
    heading: &str,
    list: &[Value],
    role: &str,
    as_character: bool,
) -> Markup {
    let lang = ctx.lang();
    if list.is_empty() {
        return html! {};
    }
    html! {
        div class="slider-header" {
            h2 class="slider-title" { span { (heading) } }
        }
        ul class="cards-vertical" {
            @for (media, title) in list.iter().filter_map(|m| plain_title(m).map(|t| (m, t))) {
                {
                    li {
                        (cards::title_card(ctx, &title, true))
                        @if let Some(r) = media[role].as_str().filter(|r| !r.is_empty()) {
                            div class="mt-2 w-full truncate text-center text-xs text-gray-300" {
                                @if as_character { (t!(lang, "components.PersonDetails.ascharacter", character = r)) } @else { (r) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// /person/{id}
pub async fn person(ctx: Ctx, Path(id): Path<String>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let (person_path, credits_path) = (
        format!("/person/{id}"),
        format!("/person/{id}/combined_credits"),
    );
    let (data, credits) = futures::join!(ctx.get(&person_path), ctx.get(&credits_path));
    let Some(data) = data else {
        return widgets::error_with(&ctx, 404, &tt!(lang, "pages.somethingwentwrong"));
    };
    let credits = credits.unwrap_or(Value::Null);
    let media_type = ctx
        .query_param("mediaType")
        .filter(|m| ["all", "movie", "tv"].contains(&m.as_str()))
        .unwrap_or_else(|| "all".into());
    let cast = grouped(&credits["cast"], &media_type, "character");
    let crew = grouped(&credits["crew"], &media_type, "job");
    let date = |d: &str| badges::time(d, "utcdate");
    let mut attrs: Vec<Markup> = Vec::new();
    if let Some(born) = data["birthday"].as_str().filter(|s| !s.is_empty()) {
        match data["deathday"].as_str().filter(|s| !s.is_empty()) {
            Some(died) => attrs.push(t!(
                lang,
                "components.PersonDetails.lifespan",
                birthdate = date(born),
                deathdate = date(died)
            )),
            None => attrs.push(t!(
                lang,
                "components.PersonDetails.birthdate",
                birthdate = date(born)
            )),
        }
    }
    if let Some(place) = data["placeOfBirth"].as_str().filter(|s| !s.is_empty()) {
        attrs.push(html! { (place) });
    }
    let aka: Vec<String> = data["alsoKnownAs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect();
    let aka_text = aka
        .iter()
        .skip(1)
        .fold(aka.first().cloned().unwrap_or_default(), |a, b| {
            tt!(lang, "i18n.delimitedlist", a = a, b = b.as_str())
        });
    let backdrops: Vec<String> = cast
        .iter()
        .chain(crew.iter())
        .filter_map(|m| m["backdropPath"].as_str().filter(|s| !s.is_empty()))
        .take(6)
        .map(|p| ctx.tmdb_image("w1920_and_h800_multi_faces/", p))
        .collect();
    let bio = data["biography"].as_str().filter(|s| !s.is_empty());
    let name = data["name"].as_str().unwrap_or("").to_string();
    let picker = html! {
        form method="get" action=(ctx.path) class="mb-2 flex flex-grow sm:mb-0 sm:mr-2 lg:flex-grow-0" {
            span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-sm text-gray-100" {
                (icons::line(outline::CIRCLE_STACK, "h-6 w-6"))
            }
            select name="mediaType" aria-label=(tt!(lang, "i18n.mediatype")) class="rounded-r-only" data-autosubmit {
                option value="all" selected[media_type == "all"] { (t!(lang, "i18n.all")) }
                option value="movie" selected[media_type == "movie"] { (t!(lang, "i18n.movies")) }
                option value="tv" selected[media_type == "tv"] { (t!(lang, "i18n.tvshows")) }
            }
            noscript { button type="submit" class=(widgets::button_class(Look::Default, Size::Md, "ml-2")) { (t!(lang, "i18n.filter")) } }
        }
    };
    let cast_part = credit_cards(
        &ctx,
        &tt!(lang, "components.PersonDetails.appearsin"),
        &cast,
        "character",
        true,
    );
    let crew_part = credit_cards(
        &ctx,
        &tt!(lang, "components.PersonDetails.crewmember"),
        &crew,
        "job",
        false,
    );
    let content = html! {
        @if !backdrops.is_empty() {
            div class="absolute left-0 right-0 top-0 z-0 h-96" data-fader {
                @for (i, b) in backdrops.iter().enumerate() {
                    div class={ "absolute-top-shift absolute inset-0 bg-cover bg-center transition-opacity duration-300 ease-in " (if i == 0 { "opacity-100" } else { "opacity-0" }) } {
                        img src=(b) alt="" class="absolute inset-0 h-full w-full object-cover" loading=[(i > 0).then_some("lazy")];
                        div class="absolute inset-0" style="background-image: linear-gradient(180deg, rgba(17, 24, 39, 0.47) 0%, rgba(17, 24, 39, 1) 100%)" {}
                    }
                }
            }
        }
        div class={ "relative z-10 mb-8 mt-4 flex flex-col items-center lg:flex-row " (if bio.is_some() { "lg:items-start" } else { "" }) } {
            @if let Some(p) = data["profilePath"].as_str().filter(|s| !s.is_empty()) {
                div class="relative mb-6 mr-0 h-36 w-36 flex-shrink-0 overflow-hidden rounded-full ring-1 ring-gray-700 lg:mb-0 lg:mr-6 lg:h-44 lg:w-44" {
                    img src=(ctx.tmdb_image("w600_and_h900_bestv2", p)) alt="" class="absolute inset-0 h-full w-full object-cover";
                }
            }
            div class="w-full text-center text-gray-300 lg:text-left" {
                div class="flex w-full items-center justify-center lg:justify-between" {
                    h1 class="text-3xl text-white lg:text-4xl" { (name) }
                    div class="hidden flex-shrink-0 lg:block" { (picker) }
                }
                div class="flex w-full items-center justify-center lg:justify-between" {
                    div class="mb-3 mt-3" {
                        (widgets::external_links(&ctx, ExternalLinks {
                            media_type: "person", tmdb_id: data["id"].as_i64(), tvdb_id: None,
                            imdb_id: data["imdbId"].as_str(), rt_url: None, media_url: None,
                        }))
                    }
                }
                div class="mb-2 mt-1 space-y-1 text-xs text-white sm:text-sm lg:text-base" {
                    div {
                        @for (i, a) in attrs.iter().enumerate() {
                            @if i > 0 { " | " }
                            (a)
                        }
                    }
                    @if !aka.is_empty() {
                        div { (t!(lang, "components.PersonDetails.alsoknownas", names = aka_text)) }
                    }
                }
                div class="lg:hidden" { (picker) }
                @if let Some(bio) = bio {
                    div class="relative text-left" {
                        p class="sr-only" { (bio) }
                        div class="group outline-none ring-0" aria-hidden="true" data-clamp-toggle {
                            p class="line-clamp-6 cursor-pointer whitespace-pre-line pt-2 text-sm lg:text-base" { (bio) }
                        }
                    }
                }
            }
        }
        @if data["knownForDepartment"] == "Acting" { (cast_part) (crew_part) } @else { (crew_part) (cast_part) }
    };
    ctx.render(layout::page(&ctx, &name, content))
}

/// /collection/{id}
pub async fn collection(ctx: Ctx, Path(id): Path<String>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/collection/{id}"), None).await;
    if code != 200 || !data.is_object() {
        // Seerr's page asks on the server first, and Next.js shows its 500 page
        return widgets::error_page(&ctx, 500);
    }
    let genres = ctx.get("/genres/movie").await;
    let user = ctx.viewer.user.as_ref();
    let can = |list: &[Permission]| user.is_some_and(|u| u.has_any(list));
    let parts = data["parts"].as_array().cloned().unwrap_or_default();
    let info = |p: &Value, k: &str| p["mediaInfo"][k].as_i64();
    let blocklisted: Vec<&Value> = parts
        .iter()
        .filter(|p| info(p, "status") == Some(status::BLOCKLISTED))
        .collect();
    let is_blocklisted = !blocklisted.is_empty();
    let partially = is_blocklisted && blocklisted.len() < parts.len();
    let all =
        |k: &str| !parts.is_empty() && parts.iter().all(|p| info(p, k) == Some(status::AVAILABLE));
    let some = |k: &str| parts.iter().any(|p| info(p, k) == Some(status::AVAILABLE));
    let st = if is_blocklisted {
        status::BLOCKLISTED
    } else if all("status") {
        status::AVAILABLE
    } else if some("status") {
        status::PARTIALLY_AVAILABLE
    } else {
        status::UNKNOWN
    };
    let st4k = if all("status4k") {
        status::AVAILABLE
    } else if some("status4k") {
        status::PARTIALLY_AVAILABLE
    } else {
        status::UNKNOWN
    };
    let four_on = super::titles::four_k_enabled(&ctx, "movie");
    let open = |p: &Value, k: &str| {
        !p["mediaInfo"].is_object()
            || matches!(info(p, k), Some(status::DELETED) | Some(status::UNKNOWN))
    };
    let requestable = can(&[Permission::Request, Permission::RequestMovie])
        && parts.iter().any(|p| open(p, "status"));
    let requestable4k = four_on
        && can(&[Permission::Request4k, Permission::Request4kMovie])
        && parts.iter().any(|p| open(p, "status4k"));
    let show_blocklisted = can(&[Permission::ManageBlocklist, Permission::ViewBlocklist]);
    let dl: Vec<Value> = parts
        .iter()
        .flat_map(|p| {
            p["mediaInfo"]["downloadStatus"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    let dl4k: Vec<Value> = parts
        .iter()
        .flat_map(|p| {
            p["mediaInfo"]["downloadStatus4k"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    let titles_for = |k: &str| -> Vec<String> {
        parts
            .iter()
            .filter(|p| p["mediaInfo"][k].as_array().is_some_and(|d| !d.is_empty()))
            .map(|p| p["title"].as_str().unwrap_or("").to_string())
            .collect()
    };
    let (titles, titles4k) = (titles_for("downloadStatus"), titles_for("downloadStatus4k"));
    let name = data["name"].as_str().unwrap_or("").to_string();
    let mut attrs: Vec<Markup> = vec![t!(
        lang,
        "components.CollectionDetails.numberofmovies",
        count = parts.len() as i64
    )];
    if let Some(genres) = genres.as_ref().and_then(Value::as_array)
        && parts
            .iter()
            .any(|p| p["genreIds"].as_array().is_some_and(|g| !g.is_empty()))
    {
        let mut ids: Vec<i64> = Vec::new();
        for g in parts
            .iter()
            .flat_map(|p| p["genreIds"].as_array().cloned().unwrap_or_default())
        {
            if let Some(g) = g.as_i64()
                && !ids.contains(&g)
            {
                ids.push(g);
            }
        }
        let links: Vec<Markup> = ids
            .iter()
            .map(|g| {
                let gname = genres.iter().find(|x| x["id"] == *g).and_then(|x| x["name"].as_str()).unwrap_or("");
                html! { a href={ "/discover/movies/genre/" (g) } class="hover:underline" { (gname) } }
            })
            .collect();
        let mut iter = links.into_iter();
        if let Some(mut joined) = iter.next() {
            for l in iter {
                joined = t!(lang, "i18n.delimitedlist", a = joined, b = l);
            }
            attrs.push(joined);
        }
    }
    let back = urlencoding::encode(&ctx.here()).into_owned();
    let fields = vec![
        ("tmdbId", data["id"].to_string()),
        ("mediaType", "collection".to_string()),
        ("title", name.clone()),
    ];
    let unblock_label = if blocklisted.len() == parts.len() {
        tt!(lang, "i18n.removefromBlocklist")
    } else {
        tt!(
            lang,
            "components.CollectionDetails.removefromblocklistpartialcount",
            removeLabel = tt!(lang, "i18n.removefromBlocklist"),
            count = blocklisted.len() as i64
        )
    };
    let hide_label = tt!(lang, "i18n.addToBlocklist");
    let request_url = |four: bool| {
        format!(
            "/collection/{}/request?{}back={back}",
            data["id"],
            if four { "is4k=1&" } else { "" }
        )
    };
    let tray = icons::line(outline::ARROW_DOWN_TRAY, "");
    let partially_label = tt!(lang, "i18n.partiallyblocklisted");
    let cards: Vec<Markup> = parts
        .iter()
        .filter(|p| show_blocklisted || info(p, "status") != Some(status::BLOCKLISTED))
        .filter_map(|p| {
            let mut t = Title::from_result(&{
                let mut p = p.clone();
                if p["mediaType"].is_null() {
                    p["mediaType"] = Value::String("movie".into());
                }
                p
            })?;
            t.in_progress = false;
            Some(cards::title_card(&ctx, &t, false))
        })
        .collect();
    let content = html! {
        div class="media-page" style="height: 493px" data-refresh=[(!dl.is_empty() || !dl4k.is_empty()).then_some("15000")] {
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
                        (badges::status_badge(&ctx, StatusBadge {
                            status: st, downloads: &dl, title: titles.first().map(String::as_str).unwrap_or(""),
                            in_progress: parts.iter().any(|p| p["mediaInfo"]["downloadStatus"].as_array().is_some_and(|d| !d.is_empty())),
                            is4k: false, tmdb_id: None, media_type: None, plex_url: None, service_url: None,
                            titles: Some(&titles), label_override: partially.then_some(partially_label.as_str()),
                        }))
                        @if four_on && can(&[Permission::Request4k, Permission::Request4kMovie]) {
                            (badges::status_badge(&ctx, StatusBadge {
                                status: st4k, downloads: &dl4k, title: titles4k.first().map(String::as_str).unwrap_or(""),
                                in_progress: parts.iter().any(|p| p["mediaInfo"]["downloadStatus4k"].as_array().is_some_and(|d| !d.is_empty())),
                                is4k: true, tmdb_id: None, media_type: None, plex_url: None, service_url: None,
                                titles: Some(&titles4k), label_override: None,
                            }))
                        }
                    }
                    h1 { (name) }
                    span class="media-attributes" {
                        @for (i, a) in attrs.iter().enumerate() {
                            @if i > 0 { span { "|" } }
                            span { (a) }
                        }
                    }
                }
                div class="media-actions" {
                    @if can(&[Permission::ManageBlocklist]) {
                        @if is_blocklisted {
                            (widgets::action_button(&ctx, widgets::ActionButton {
                                action: "blocklist-remove", fields: fields.clone(), label: &unblock_label,
                                look: Look::Ghost, extra: "z-40 mr-2", content: icons::line(outline::EYE, ""), icon_only: true,
                            }))
                        } @else {
                            a href={ "/collection/" (data["id"]) "/blocklist?back=" (back) } class=(widgets::button_class(Look::Ghost, Size::Md, "z-40 mr-2"))
                                aria-label=(hide_label) data-tip=(hide_label) {
                                span class="flex items-center" { (icons::line(outline::EYE_SLASH, "")) }
                            }
                        }
                    }
                    @if requestable || requestable4k {
                        (widgets::button_with_dropdown(&ctx, false,
                            MainButton::Link { href: request_url(!requestable), new_tab: false },
                            html! { (tray) span { (t!(lang, if requestable { "components.CollectionDetails.requestcollection" } else { "components.CollectionDetails.requestcollection4k" })) } },
                            if requestable && requestable4k {
                                vec![MenuItem::Link { href: request_url(true), new_tab: false,
                                    content: html! { (tray) span { (t!(lang, "components.CollectionDetails.requestcollection4k")) } } }]
                            } else { vec![] },
                            ""))
                    }
                }
            }
            @if let Some(o) = data["overview"].as_str().filter(|s| !s.is_empty()) {
                div class="media-overview" {
                    div class="flex-1" {
                        h2 { (t!(lang, "components.CollectionDetails.overview")) }
                        p { (o) }
                    }
                }
            }
            div class="slider-header" {
                h2 class="slider-title" { span { (t!(lang, "i18n.movies")) } }
            }
            (cards::slider(&ctx, "collection-movies", &cards, None))
            div class="extra-bottom-space relative" {}
        }
    };
    ctx.render(layout::page(&ctx, &name, content))
}
