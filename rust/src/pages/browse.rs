//! The browse pages: movies and series with their filters, trending,
//! upcoming, genres, languages, studios, networks, keywords and watchlists.

use axum::extract::Path;
use axum::response::{IntoResponse, Redirect, Response};
use futures::future::join_all;
use maud::{Markup, html};
use serde_json::Value;

use super::cards;
use super::discover::{genre_card, genre_colors, tmdb_title_card};
use super::{Ctx, form_urlencoded_pairs, layout};
use crate::icons::{self, outline, solid};
use crate::{t, tt};

/// useDiscover: pages of results, with repeats and hidden titles left out.
/// Shows `pages` pages (three to start with, as Seerr loads). Returns the
/// cards' results, whether more can be loaded, and the first page's answer.
pub async fn discover_pages(
    ctx: &Ctx,
    endpoint: &str,
    params: &[(String, String)],
    pages: i64,
) -> (Vec<Value>, Vec<Value>, bool, Value) {
    discover_pages_with(ctx, endpoint, params, pages, true).await
}

/// useDiscover, with Seerr's hiding settings used or not (search does not)
pub async fn discover_pages_with(
    ctx: &Ctx,
    endpoint: &str,
    params: &[(String, String)],
    pages: i64,
    hide: bool,
) -> (Vec<Value>, Vec<Value>, bool, Value) {
    let mut seen = std::collections::HashSet::new();
    let mut all = Vec::new();
    let mut last_page = Vec::new();
    let mut first = Value::Null;
    let mut last_results = 0;
    let mut last_total = 0;
    let mut fetched = 0;
    for page in 1..=pages {
        let mut query = vec![format!("page={page}")];
        for (k, v) in params {
            query.push(format!("{k}={}", crate::gate::js::encode_uri_component(v)));
        }
        let Some(data) = ctx.get(&format!("{endpoint}?{}", query.join("&"))).await else {
            break;
        };
        if page == 1 {
            first = data.clone();
        }
        fetched = page;
        let results = data["results"].as_array().cloned().unwrap_or_default();
        last_results = results.len();
        last_total = data["totalResults"].as_i64().unwrap_or(0);
        let mut new = Vec::new();
        for r in results {
            let id = r["id"].as_i64().unwrap_or(0);
            if seen.insert(id) {
                new.push(r);
            }
        }
        all.extend(new.clone());
        last_page = new;
        if page >= data["totalPages"].as_i64().unwrap_or(1) {
            break;
        }
    }
    let manage_blocklist = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(crate::permissions::Permission::ManageBlocklist));
    let filter = |list: Vec<Value>| {
        list.into_iter()
            .filter(|r| {
                let media = matches!(r["mediaType"].as_str(), Some("movie") | Some("tv"));
                let s = r["mediaInfo"]["status"].as_i64();
                if !media || !hide {
                    return true;
                }
                if ctx.app.settings.bool("/main/hideAvailable") && matches!(s, Some(4) | Some(5)) {
                    return false;
                }
                if ctx.app.settings.bool("/main/hideBlocklisted")
                    && manage_blocklist
                    && s == Some(cards::status::BLOCKLISTED)
                {
                    return false;
                }
                if ctx.app.settings.bool("/main/hideRequested")
                    && r["mediaInfo"]["hasActiveRequest"] == true
                {
                    return false;
                }
                true
            })
            .collect::<Vec<_>>()
    };
    let all = filter(all);
    let last_page = filter(last_page);
    let empty = all.is_empty();
    let reaching_end = empty || last_results < 20 || last_total <= fetched * 20 || last_total < 41;
    (all, last_page, !reaching_end, first)
}

/// The number of pages asked for in this address
fn pages_param(ctx: &Ctx) -> i64 {
    ctx.query_param("pages")
        .and_then(|p| p.parse().ok())
        .filter(|p| *p >= 1)
        .unwrap_or(3)
        .min(500)
}

/// This address with another number of pages
fn with_pages(ctx: &Ctx, pages: i64) -> String {
    let mut pairs: Vec<(String, String)> = form_urlencoded_pairs(&ctx.query)
        .into_iter()
        .filter(|(k, _)| k != "pages")
        .collect();
    pairs.push(("pages".into(), pages.to_string()));
    let q: Vec<String> = pairs
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                crate::gate::js::encode_uri_component(k),
                crate::gate::js::encode_uri_component(v)
            )
        })
        .collect();
    format!("{}?{}", ctx.path, q.join("&"))
}

/// A list page: the heading, the cards, and "Load More". When seerr.js asks
/// for the next page it gets only that page's cards.
pub async fn list_page(
    ctx: &Ctx,
    title: &str,
    header: Markup,
    endpoint: &str,
    params: &[(String, String)],
) -> Response {
    list_page_with(ctx, title, header, endpoint, params, true).await
}

async fn list_page_with(
    ctx: &Ctx,
    title: &str,
    header: Markup,
    endpoint: &str,
    params: &[(String, String)],
    hide: bool,
) -> Response {
    let pages = pages_param(ctx);
    let (all, last, more, _) = discover_pages_with(ctx, endpoint, params, pages, hide).await;
    let shown = if ctx.headers.get("x-seerr-fragment").is_some() {
        last
    } else {
        all
    };
    let next = more.then(|| with_pages(ctx, pages + 1));
    ctx.render(layout::page(
        ctx,
        title,
        html! { (header) (cards::list_view(ctx, &shown, next)) },
    ))
}

fn heading(title: &str) -> Markup {
    html! { div class="mb-5 mt-1" { (layout::header(&html! { (title) }, None)) } }
}

/// The values a browse page passes on to the API
fn params_from(ctx: &Ctx, keys: &[&str]) -> Vec<(String, String)> {
    let pairs = form_urlencoded_pairs(&ctx.query);
    keys.iter()
        .filter_map(|k| {
            pairs
                .iter()
                .find(|(pk, v)| pk == k && !v.is_empty())
                .map(|(_, v)| (k.to_string(), v.clone()))
        })
        .collect()
}

const FILTER_KEYS: &[&str] = &[
    "sortBy",
    "primaryReleaseDateGte",
    "primaryReleaseDateLte",
    "firstAirDateGte",
    "firstAirDateLte",
    "studio",
    "genre",
    "keywords",
    "excludeKeywords",
    "language",
    "withRuntimeGte",
    "withRuntimeLte",
    "voteAverageGte",
    "voteAverageLte",
    "voteCountLte",
    "voteCountGte",
    "watchRegion",
    "watchProviders",
    "status",
    "certification",
    "certificationGte",
    "certificationLte",
    "certificationCountry",
    "certificationMode",
];

/// prepareFilterValues, with the filter form's own fields turned into
/// Seerr's query values: ticked boxes joined, untouched ranges dropped
fn prepare_filters(ctx: &Ctx, kind: &str) -> (Vec<(String, String)>, bool) {
    let pairs = form_urlencoded_pairs(&ctx.query);
    let all = |k: &str| {
        pairs
            .iter()
            .filter(|(pk, v)| pk == k && !v.is_empty())
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
    };
    let one = |k: &str| all(k).into_iter().next();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut changed = false;
    for key in FILTER_KEYS {
        let values = all(key);
        let joined = match *key {
            "genre" | "keywords" | "excludeKeywords" if values.len() > 1 => {
                changed = true;
                Some(values.join(","))
            }
            "status" | "watchProviders" | "certification" if values.len() > 1 => {
                changed = true;
                Some(values.join("|"))
            }
            _ => values.into_iter().next(),
        };
        if let Some(v) = joined {
            out.push((key.to_string(), v));
        }
    }
    // Ranges at their ends mean no filter
    for (min_key, max_key, lo, hi) in [
        ("withRuntimeGte", "withRuntimeLte", 0.0, 400.0),
        ("voteAverageGte", "voteAverageLte", 1.0, 10.0),
        ("voteCountGte", "voteCountLte", 0.0, 1000.0),
    ] {
        if one(min_key).and_then(|v| v.parse::<f64>().ok()) == Some(lo) {
            out.retain(|(k, _)| k != min_key);
            changed = true;
        }
        if one(max_key).and_then(|v| v.parse::<f64>().ok()) == Some(hi) {
            out.retain(|(k, _)| k != max_key);
            changed = true;
        }
    }
    if out.iter().any(|(k, _)| k == "watchRegion")
        && !out.iter().any(|(k, _)| k == "watchProviders")
    {
        out.retain(|(k, _)| k != "watchRegion");
        changed = true;
    }
    if out.iter().any(|(k, _)| k == "certification")
        && !out.iter().any(|(k, _)| k == "certificationCountry")
    {
        out.push(("certificationCountry".into(), "US".into()));
        changed = true;
    }
    if !out.iter().any(|(k, _)| k == "certificationMode") {
        if out.iter().any(|(k, _)| k == "certification") {
            out.push(("certificationMode".into(), "exact".into()));
        } else if out
            .iter()
            .any(|(k, _)| k == "certificationGte" || k == "certificationLte")
        {
            out.push(("certificationMode".into(), "range".into()));
        }
    }
    if kind == "movie" {
        out.retain(|(k, _)| k != "status" && k != "firstAirDateGte" && k != "firstAirDateLte");
    }
    if pairs
        .iter()
        .any(|(k, v)| v.is_empty() && FILTER_KEYS.contains(&k.as_str()))
        || pairs.iter().any(|(k, _)| k == "apply")
    {
        changed = true;
    }
    (out, changed)
}

/// countActiveFilters
fn count_filters(filters: &[(String, String)]) -> i64 {
    let has = |k: &str| filters.iter().any(|(fk, _)| fk == k);
    let mut keys: Vec<&str> = filters.iter().map(|(k, _)| k.as_str()).collect();
    let mut total = 0;
    for group in [
        &["voteAverageGte", "voteAverageLte"][..],
        &["voteCountGte", "voteCountLte"],
        &["withRuntimeGte", "withRuntimeLte"],
    ] {
        if group.iter().any(|k| has(k)) {
            total += 1;
            keys.retain(|k| !group.contains(k));
        }
    }
    if has("watchProviders") {
        total += 1;
        keys.retain(|k| *k != "watchProviders" && *k != "watchRegion");
    }
    if [
        "certification",
        "certificationGte",
        "certificationLte",
        "certificationCountry",
    ]
    .iter()
    .any(|k| has(k))
    {
        total += 1;
        keys.retain(|k| {
            ![
                "certification",
                "certificationGte",
                "certificationLte",
                "certificationCountry",
            ]
            .contains(k)
        });
    }
    keys.retain(|k| *k != "certificationMode");
    total + keys.len() as i64
}

fn filter_value<'a>(filters: &'a [(String, String)], key: &str) -> Option<&'a str> {
    filters
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// The filter panel (FilterSlideover), as a form that opens from a button
async fn filter_panel(ctx: &Ctx, kind: &str, filters: &[(String, String)]) -> Markup {
    let lang = ctx.lang();
    let get = |k: &str| filter_value(filters, k).unwrap_or("").to_string();
    let (gte, lte) = if kind == "movie" {
        ("primaryReleaseDateGte", "primaryReleaseDateLte")
    } else {
        ("firstAirDateGte", "firstAirDateLte")
    };
    let genres = ctx
        .get(&format!("/genres/{kind}"))
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let chosen_genres: Vec<String> = get("genre")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let languages = ctx
        .get("/languages")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let region = filter_value(filters, "watchRegion")
        .map(str::to_string)
        .or_else(|| {
            ctx.viewer
                .user
                .as_ref()
                .and_then(|u| u.settings.as_ref())
                .and_then(|s| s.discover_region.clone())
                .filter(|r| !r.is_empty())
        })
        .unwrap_or_else(|| {
            let r = ctx.app.settings.str("/main/discoverRegion");
            if r.is_empty() { "US".into() } else { r }
        });
    let regions = ctx
        .get("/watchproviders/regions")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut providers = ctx
        .get(&format!(
            "/watchproviders/{}?watchRegion={region}",
            if kind == "movie" { "movies" } else { "tv" }
        ))
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    providers.sort_by_key(|p| p["displayPriority"].as_i64().unwrap_or(0));
    let chosen_providers: Vec<String> = get("watchProviders")
        .split('|')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let certs: &[&str] = if kind == "movie" {
        &["NR", "G", "PG", "PG-13", "R", "NC-17"]
    } else {
        &["NR", "TV-Y", "TV-Y7", "TV-G", "TV-PG", "TV-14", "TV-MA"]
    };
    let chosen_certs: Vec<String> = get("certification")
        .split('|')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let statuses = [
        ("0", "components.Selector.returningSeries"),
        ("1", "components.Selector.planned"),
        ("2", "components.Selector.inProduction"),
        ("3", "components.Selector.ended"),
        ("4", "components.Selector.canceled"),
        ("5", "components.Selector.pilot"),
    ];
    let chosen_status: Vec<String> = get("status")
        .split('|')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let label = "mb-2 block text-lg font-semibold text-white";
    let range = |title_key: &str,
                 min_key: &str,
                 max_key: &str,
                 lo: i64,
                 hi: i64,
                 step: &str,
                 text_key: &str| {
        let min = filter_value(filters, min_key)
            .map(str::to_string)
            .unwrap_or(lo.to_string());
        let max = filter_value(filters, max_key)
            .map(str::to_string)
            .unwrap_or(hi.to_string());
        html! {
            fieldset {
                legend class=(label) { (t!(lang, title_key)) }
                div class="flex items-center gap-2" {
                    label class="sr-only" for={ "f-" (min_key) } { (t!(lang, "components.Discover.FilterSlideover.from")) }
                    input id={ "f-" (min_key) } type="text" inputmode="decimal" name=(min_key) data-min=(lo) data-max=(hi) data-step=(step) value=(min) class="w-24";
                    span aria-hidden="true" { "–" }
                    label class="sr-only" for={ "f-" (max_key) } { (t!(lang, "components.Discover.FilterSlideover.to")) }
                    input id={ "f-" (max_key) } type="text" inputmode="decimal" name=(max_key) data-min=(lo) data-max=(hi) data-step=(step) value=(max) class="w-24";
                }
                p class="mt-1 text-sm text-gray-400" { (t!(lang, text_key, minValue = min.as_str(), maxValue = max.as_str())) }
            }
        }
    };
    let count = count_filters(filters);
    html! {
        details class="mb-2 flex flex-grow sm:mb-0 lg:flex-grow-0" data-filters {
            summary class={ (crate::ui::button(crate::ui::Kind::Default, crate::ui::Size::Medium)) " w-full list-none" } {
                (icons::solid(solid::FUNNEL, "mr-2 h-5 w-5"))
                span { (t!(lang, &format!("components.Discover.{}.activefilters", if kind == "movie" { "DiscoverMovies" } else { "DiscoverTv" }), count = count)) }
            }
            div class="fixed inset-y-0 right-0 z-[60] w-full max-w-md overflow-y-auto bg-gray-800 p-6 text-white shadow-xl ring-1 ring-gray-700" role="dialog" aria-label=(tt!(lang, "components.Discover.FilterSlideover.filters")) {
                div class="mb-6 flex items-start justify-between" {
                    div {
                        h2 class="text-xl font-bold" { (t!(lang, "components.Discover.FilterSlideover.filters")) }
                        p class="text-sm text-gray-400" { (t!(lang, "components.Discover.FilterSlideover.activefilters", count = count)) }
                    }
                    a href=(ctx.here()) data-close-details class="rounded-md text-gray-400 hover:text-white focus:outline-none focus:ring-2 focus:ring-white" aria-label=(tt!(lang, "i18n.close")) {
                        (icons::line(outline::X_MARK, "h-6 w-6"))
                    }
                }
                form method="get" action=(ctx.path) class="flex flex-col space-y-4" {
                    @if let Some(sort) = filter_value(filters, "sortBy") { input type="hidden" name="sortBy" value=(sort); }
                    fieldset {
                        legend class=(label) { (t!(lang, if kind == "movie" { "components.Discover.FilterSlideover.releaseDate" } else { "components.Discover.FilterSlideover.firstAirDate" })) }
                        div class="flex space-x-2" {
                            label class="flex flex-col" { span class="mb-2" { (t!(lang, "components.Discover.FilterSlideover.from")) } input type="date" name=(gte) value=(get(gte)); }
                            label class="flex flex-col" { span class="mb-2" { (t!(lang, "components.Discover.FilterSlideover.to")) } input type="date" name=(lte) value=(get(lte)); }
                        }
                    }
                    @if kind == "movie" {
                        div {
                            label class=(label) for="f-studio" { (t!(lang, "components.Discover.FilterSlideover.studio")) }
                            input id="f-studio" type="text" name="studio" value=(get("studio")) inputmode="numeric"
                                data-picker="/search/company" placeholder=(tt!(lang, "components.Selector.searchStudios"));
                        }
                    }
                    fieldset {
                        legend class=(label) { (t!(lang, "components.Discover.FilterSlideover.genres")) }
                        div class="grid grid-cols-2 gap-1" {
                            @for g in &genres {
                                @let id = g["id"].to_string();
                                label class="flex items-center gap-2 text-sm" {
                                    input type="checkbox" name="genre" value=(id) checked[chosen_genres.contains(&id)];
                                    span { (g["name"].as_str().unwrap_or("")) }
                                }
                            }
                        }
                    }
                    @if kind == "tv" {
                        fieldset {
                            legend class=(label) { (t!(lang, "components.Discover.FilterSlideover.status")) }
                            div class="grid grid-cols-2 gap-1" {
                                @for (v, key) in statuses {
                                    label class="flex items-center gap-2 text-sm" {
                                        input type="checkbox" name="status" value=(v) checked[chosen_status.iter().any(|s| s == v)];
                                        span { (t!(lang, key)) }
                                    }
                                }
                            }
                        }
                    }
                    div {
                        label class=(label) for="f-keywords" { (t!(lang, "components.Discover.FilterSlideover.keywords")) }
                        input id="f-keywords" type="text" name="keywords" value=(get("keywords")) data-picker="/search/keyword" data-multi=","
                            placeholder=(tt!(lang, "components.Selector.searchKeywords"));
                    }
                    div {
                        label class=(label) for="f-exclude" { (t!(lang, "components.Discover.FilterSlideover.excludeKeywords")) }
                        input id="f-exclude" type="text" name="excludeKeywords" value=(get("excludeKeywords")) data-picker="/search/keyword" data-multi=","
                            placeholder=(tt!(lang, "components.Selector.searchKeywords"));
                    }
                    div {
                        label class=(label) for="f-language" { (t!(lang, "components.Discover.FilterSlideover.originalLanguage")) }
                        select id="f-language" name="language" {
                            option value="" { (t!(lang, "components.LanguageSelector.originalLanguageDefault")) }
                            @for l in &languages {
                                @let code = l["iso_639_1"].as_str().unwrap_or("");
                                option value=(code) selected[get("language") == code] { (l["english_name"].as_str().unwrap_or(code)) }
                            }
                        }
                    }
                    fieldset {
                        legend class=(label) { (t!(lang, "components.Discover.FilterSlideover.certification")) }
                        input type="hidden" name="certificationCountry" value="US";
                        div class="flex flex-wrap gap-2" {
                            @for c in certs {
                                label class="inline-flex items-center gap-1 rounded-full bg-gray-700 px-3 py-1 text-sm font-medium text-gray-200 has-[:checked]:bg-indigo-600 has-[:checked]:text-white" {
                                    input type="checkbox" class="sr-only" name="certification" value=(c) checked[chosen_certs.iter().any(|x| x == c)];
                                    (c)
                                }
                            }
                        }
                    }
                    (range("components.Discover.FilterSlideover.runtime", "withRuntimeGte", "withRuntimeLte", 0, 400, "1", "components.Discover.FilterSlideover.runtimeText"))
                    (range("components.Discover.FilterSlideover.tmdbuserscore", "voteAverageGte", "voteAverageLte", 1, 10, "0.1", "components.Discover.FilterSlideover.ratingText"))
                    (range("components.Discover.FilterSlideover.tmdbuservotecount", "voteCountGte", "voteCountLte", 0, 1000, "1", "components.Discover.FilterSlideover.voteCount"))
                    fieldset {
                        legend class=(label) { (t!(lang, "components.Discover.FilterSlideover.streamingservices")) }
                        label class="sr-only" for="f-region" { (t!(lang, "components.RegionSelector.regionDefault")) }
                        select id="f-region" name="watchRegion" class="mb-2" {
                            @for r in &regions {
                                @let code = r["iso_3166_1"].as_str().unwrap_or("");
                                option value=(code) selected[region == code] { (r["english_name"].as_str().unwrap_or(code)) }
                            }
                        }
                        div class="provider-icons grid gap-2" {
                            @for p in &providers {
                                @let id = p["id"].to_string();
                                label class="provider-container relative w-full cursor-pointer rounded-lg bg-gray-700 p-2 ring-1 ring-gray-700 has-[:checked]:bg-gray-600 has-[:checked]:ring-indigo-500" title=(p["name"].as_str().unwrap_or("")) {
                                    input type="checkbox" class="sr-only" name="watchProviders" value=(id) checked[chosen_providers.contains(&id)];
                                    img src=(ctx.tmdb_image("original", p["logoPath"].as_str().unwrap_or(""))) alt=(p["name"].as_str().unwrap_or("")) class="w-full rounded-lg";
                                }
                            }
                        }
                    }
                    div class="flex gap-2 pt-4" {
                        button type="submit" name="apply" value="1" class={ (crate::ui::button(crate::ui::Kind::Primary, crate::ui::Size::Medium)) " w-full" } {
                            (icons::solid(solid::FUNNEL, "mr-2 h-5 w-5")) span { (t!(lang, "i18n.filter")) }
                        }
                        a href=(ctx.path) class={ (crate::ui::button(crate::ui::Kind::Default, crate::ui::Size::Medium)) " w-full" } aria-disabled=[(count == 0).then_some("true")] {
                            (icons::solid(solid::X_CIRCLE, "mr-2 h-5 w-5")) span { (t!(lang, "components.Discover.FilterSlideover.clearfilters")) }
                        }
                    }
                }
            }
        }
    }
}

fn sort_select(
    ctx: &Ctx,
    options: &[(&str, &str)],
    current: &str,
    filters: &[(String, String)],
    name: &str,
    label_key: &str,
    icon: &str,
) -> Markup {
    let lang = ctx.lang();
    html! {
        form method="get" action=(ctx.path) class="mb-2 flex flex-grow sm:mb-0 sm:mr-2 lg:flex-grow-0" {
            @for (k, v) in filters { @if k != name { input type="hidden" name=(k) value=(v); } }
            span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-gray-100 sm:text-sm" {
                (icons::line(icon, "h-6 w-6"))
            }
            select id=(name) name=(name) aria-label=(tt!(lang, label_key)) class="rounded-r-only" data-autosubmit {
                @for (value, key) in options { option value=(value) selected[*value == current] { (t!(lang, key)) } }
            }
            noscript { button type="submit" class=(crate::ui::button(crate::ui::Kind::Default, crate::ui::Size::Medium)) { (t!(lang, "i18n.filter")) } }
        }
    }
}

async fn browse(ctx: Ctx, kind: &'static str) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let (filters, changed) = prepare_filters(&ctx, kind);
    if changed {
        let q: Vec<String> = filters
            .iter()
            .map(|(k, v)| format!("{k}={}", crate::gate::js::encode_uri_component(v)))
            .collect();
        let to = if q.is_empty() {
            ctx.path.clone()
        } else {
            format!("{}?{}", ctx.path, q.join("&"))
        };
        return Redirect::to(&to).into_response();
    }
    let (title, endpoint, options): (String, &str, Vec<(&str, &str)>) = if kind == "movie" {
        (
            tt!(lang, "components.Discover.DiscoverMovies.discovermovies"),
            "/discover/movies",
            vec![
                (
                    "popularity.desc",
                    "components.Discover.DiscoverMovies.sortPopularityDesc",
                ),
                (
                    "popularity.asc",
                    "components.Discover.DiscoverMovies.sortPopularityAsc",
                ),
                (
                    "release_date.desc",
                    "components.Discover.DiscoverMovies.sortReleaseDateDesc",
                ),
                (
                    "release_date.asc",
                    "components.Discover.DiscoverMovies.sortReleaseDateAsc",
                ),
                (
                    "vote_average.desc",
                    "components.Discover.DiscoverMovies.sortTmdbRatingDesc",
                ),
                (
                    "vote_average.asc",
                    "components.Discover.DiscoverMovies.sortTmdbRatingAsc",
                ),
                (
                    "original_title.asc",
                    "components.Discover.DiscoverMovies.sortTitleAsc",
                ),
                (
                    "original_title.desc",
                    "components.Discover.DiscoverMovies.sortTitleDesc",
                ),
            ],
        )
    } else {
        (
            tt!(lang, "components.Discover.DiscoverTv.discovertv"),
            "/discover/tv",
            vec![
                (
                    "popularity.desc",
                    "components.Discover.DiscoverTv.sortPopularityDesc",
                ),
                (
                    "popularity.asc",
                    "components.Discover.DiscoverTv.sortPopularityAsc",
                ),
                (
                    "first_air_date.desc",
                    "components.Discover.DiscoverTv.sortFirstAirDateDesc",
                ),
                (
                    "first_air_date.asc",
                    "components.Discover.DiscoverTv.sortFirstAirDateAsc",
                ),
                (
                    "vote_average.desc",
                    "components.Discover.DiscoverTv.sortTmdbRatingDesc",
                ),
                (
                    "vote_average.asc",
                    "components.Discover.DiscoverTv.sortTmdbRatingAsc",
                ),
                (
                    "original_name.asc",
                    "components.Discover.DiscoverTv.sortTitleAsc",
                ),
                (
                    "original_name.desc",
                    "components.Discover.DiscoverTv.sortTitleDesc",
                ),
            ],
        )
    };
    let current = filter_value(&filters, "sortBy")
        .unwrap_or("popularity.desc")
        .to_string();
    let header = html! {
        div class="mb-4 flex flex-col justify-between lg:flex-row lg:items-end" {
            (layout::header(&html! { (title) }, None))
            div class="mt-2 flex flex-grow flex-col sm:flex-row lg:flex-grow-0" {
                (sort_select(&ctx, &options, &current, &filters, "sortBy", "i18n.sortby", outline::BARS_ARROW_DOWN))
                (filter_panel(&ctx, kind, &filters).await)
            }
        }
    };
    list_page(&ctx, &title, header, endpoint, &filters).await
}

pub async fn movies(ctx: Ctx) -> Response {
    browse(ctx, "movie").await
}

pub async fn tv(ctx: Ctx) -> Response {
    browse(ctx, "tv").await
}

pub async fn trending(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let media = ctx
        .query_param("mediaType")
        .filter(|m| ["movie", "tv", "all"].contains(&m.as_str()))
        .unwrap_or_else(|| "all".into());
    let window = ctx
        .query_param("timeWindow")
        .filter(|w| w == "week" || w == "day")
        .unwrap_or_else(|| "day".into());
    let params = vec![
        ("mediaType".to_string(), media.clone()),
        ("timeWindow".to_string(), window.clone()),
    ];
    let title = tt!(lang, "components.Discover.trending");
    let header = html! {
        div class="mb-5 mt-1 flex flex-col justify-between lg:flex-row lg:items-end" {
            (layout::header(&html! { (title) }, None))
            div class="mt-2 flex flex-grow flex-col sm:flex-row lg:flex-grow-0" {
                (sort_select(&ctx, &[("all", "i18n.all"), ("movie", "i18n.movies"), ("tv", "i18n.tvshows")], &media, &params, "mediaType", "i18n.mediatype", outline::CIRCLE_STACK))
                (sort_select(&ctx, &[("day", "components.Discover.timeWindowDay"), ("week", "components.Discover.timeWindowWeek")], &window, &params, "timeWindow", "i18n.filter", outline::FUNNEL))
            }
        }
    };
    list_page(&ctx, &title, header, "/discover/trending", &params).await
}

pub async fn upcoming_movies(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let title = tt!(ctx.lang(), "components.Discover.upcomingmovies");
    list_page(
        &ctx,
        &title,
        heading(&title),
        "/discover/movies/upcoming",
        &[],
    )
    .await
}

pub async fn upcoming_tv(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let title = tt!(ctx.lang(), "components.Discover.upcomingtv");
    list_page(&ctx, &title, heading(&title), "/discover/tv/upcoming", &[]).await
}

/// Genre, language, studio and network pages: the heading comes from the first answer
async fn named_list(
    ctx: Ctx,
    endpoint: String,
    message: &str,
    name_of: impl Fn(&Value) -> Option<String>,
    logo_of: impl Fn(&Value) -> Option<(String, String)>,
) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let pages = pages_param(&ctx);
    let (all, last, more, first) = discover_pages(&ctx, &endpoint, &[], pages).await;
    let name = name_of(&first).unwrap_or_default();
    let title = t!(
        lang,
        message,
        genre = name.as_str(),
        language = name.as_str(),
        studio = name.as_str(),
        network = name.as_str(),
        keywordTitle = name.as_str()
    )
    .into_string();
    let title_text = tt!(
        lang,
        message,
        genre = name.as_str(),
        language = name.as_str(),
        studio = name.as_str(),
        network = name.as_str(),
        keywordTitle = name.as_str()
    );
    let _ = title;
    let header = match logo_of(&first) {
        Some((logo, alt)) => html! {
            div class="mb-5 mt-1" {
                (layout::header(&html! {
                    div class="relative mb-6 flex h-24 justify-center sm:h-32" {
                        img src=(ctx.tmdb_image("w780_filter(duotone,ffffff,bababa)", &logo)) alt=(alt) class="h-full object-contain";
                    }
                }, None))
            }
        },
        None => heading(&title_text),
    };
    let shown = if ctx.headers.get("x-seerr-fragment").is_some() {
        last
    } else {
        all
    };
    let next = more.then(|| with_pages(&ctx, pages + 1));
    ctx.render(layout::page(
        &ctx,
        &title_text,
        html! { (header) (cards::list_view(&ctx, &shown, next)) },
    ))
}

pub async fn movie_genre(ctx: Ctx, Path(id): Path<String>) -> Response {
    named_list(
        ctx,
        format!("/discover/movies/genre/{id}"),
        "components.Discover.DiscoverMovieGenre.genreMovies",
        |f| f["genre"]["name"].as_str().map(str::to_string),
        |_| None,
    )
    .await
}

pub async fn tv_genre(ctx: Ctx, Path(id): Path<String>) -> Response {
    named_list(
        ctx,
        format!("/discover/tv/genre/{id}"),
        "components.Discover.DiscoverTvGenre.genreSeries",
        |f| f["genre"]["name"].as_str().map(str::to_string),
        |_| None,
    )
    .await
}

pub async fn movie_language(ctx: Ctx, Path(code): Path<String>) -> Response {
    named_list(
        ctx,
        format!("/discover/movies/language/{code}"),
        "components.Discover.DiscoverMovieLanguage.languageMovies",
        |f| {
            f["originalLanguage"]["english_name"]
                .as_str()
                .map(str::to_string)
        },
        |_| None,
    )
    .await
}

pub async fn tv_language(ctx: Ctx, Path(code): Path<String>) -> Response {
    named_list(
        ctx,
        format!("/discover/tv/language/{code}"),
        "components.Discover.DiscoverTvLanguage.languageSeries",
        |f| {
            f["originalLanguage"]["english_name"]
                .as_str()
                .map(str::to_string)
        },
        |_| None,
    )
    .await
}

pub async fn studio(ctx: Ctx, Path(id): Path<String>) -> Response {
    named_list(
        ctx,
        format!("/discover/movies/studio/{id}"),
        "components.Discover.DiscoverStudio.studioMovies",
        |f| f["studio"]["name"].as_str().map(str::to_string),
        |f| {
            f["studio"]["logoPath"].as_str().map(|l| {
                (
                    l.to_string(),
                    f["studio"]["name"].as_str().unwrap_or("").to_string(),
                )
            })
        },
    )
    .await
}

pub async fn network(ctx: Ctx, Path(id): Path<String>) -> Response {
    named_list(
        ctx,
        format!("/discover/tv/network/{id}"),
        "components.Discover.DiscoverNetwork.networkSeries",
        |f| f["network"]["name"].as_str().map(str::to_string),
        |f| {
            f["network"]["logoPath"].as_str().map(|l| {
                (
                    l.to_string(),
                    f["network"]["name"].as_str().unwrap_or("").to_string(),
                )
            })
        },
    )
    .await
}

async fn keyword(ctx: Ctx, kind: &str) -> Response {
    let keywords = ctx.query_param("keywords").unwrap_or_default();
    let (endpoint, message) = if kind == "movie" {
        (
            "/discover/movies",
            "components.Discover.DiscoverMovieKeyword.keywordMovies",
        )
    } else {
        (
            "/discover/tv",
            "components.Discover.DiscoverTvKeyword.keywordSeries",
        )
    };
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let pages = pages_param(&ctx);
    let params = vec![("keywords".to_string(), keywords)];
    let (all, last, more, first) = discover_pages(&ctx, endpoint, &params, pages).await;
    let names: Vec<String> = first["keywords"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|k| k["name"].as_str())
                .map(|n| {
                    let mut c = n.chars();
                    match c.next() {
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::new(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    let title = tt!(lang, message, keywordTitle = names.join(", "));
    let shown = if ctx.headers.get("x-seerr-fragment").is_some() {
        last
    } else {
        all
    };
    let next = more.then(|| with_pages(&ctx, pages + 1));
    ctx.render(layout::page(
        &ctx,
        &title,
        html! { (heading(&title)) (cards::list_view(&ctx, &shown, next)) },
    ))
}

pub async fn movie_keyword(ctx: Ctx) -> Response {
    keyword(ctx, "movie").await
}

pub async fn tv_keyword(ctx: Ctx) -> Response {
    keyword(ctx, "tv").await
}

async fn genre_list(ctx: Ctx, kind: &str) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let (title, base) = if kind == "movie" {
        (
            tt!(lang, "components.Discover.MovieGenreList.moviegenres"),
            "/discover/movies",
        )
    } else {
        (
            tt!(lang, "components.Discover.TvGenreList.seriesgenres"),
            "/discover/tv",
        )
    };
    let genres = ctx
        .get(&format!("/discover/genreslider/{kind}"))
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    ctx.render(layout::page(
        &ctx,
        &title,
        html! {
            div class="mb-5 mt-1" { (layout::header(&html! { (title) }, None)) }
            ul class="cards-horizontal" {
                @for g in &genres {
                    @let id = g["id"].as_i64().unwrap_or(0);
                    li {
                        (genre_card(&ctx, g["name"].as_str().unwrap_or(""),
                            &format!("https://image.tmdb.org/t/p/w1280_filter(duotone,{}){}", genre_colors(id), g["backdrops"][4].as_str().unwrap_or("")),
                            &format!("{base}?genre={id}"), true))
                    }
                }
            }
        },
    ))
}

pub async fn movie_genres(ctx: Ctx) -> Response {
    genre_list(ctx, "movie").await
}

pub async fn tv_genres(ctx: Ctx) -> Response {
    genre_list(ctx, "tv").await
}

/// DiscoverWatchlist: yours, or another person's
pub async fn watchlist(ctx: Ctx, user_id: Option<i64>, profile: bool) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let me = ctx.viewer.user.as_ref().map(|u| u.id).unwrap_or(0);
    let endpoint = if profile {
        format!("/user/{me}/watchlist")
    } else if let Some(id) = user_id {
        format!("/user/{id}/watchlist")
    } else {
        "/discover/watchlist".to_string()
    };
    let other = if user_id.is_some() {
        ctx.get(&format!("/user/{}", user_id.unwrap_or(0))).await
    } else {
        None
    };
    let title = tt!(
        lang,
        if user_id.is_some() {
            "components.Discover.DiscoverWatchlist.watchlist"
        } else {
            "components.Discover.DiscoverWatchlist.discoverwatchlist"
        }
    );
    let name = other
        .as_ref()
        .and_then(|u| u["displayName"].as_str())
        .unwrap_or("")
        .to_string();
    let pages = pages_param(&ctx);
    let (items, last, more, _) = discover_pages(&ctx, &endpoint, &[], pages).await;
    let shown = if ctx.headers.get("x-seerr-fragment").is_some() {
        last
    } else {
        items
    };
    let cards: Vec<Markup> = join_all(shown.iter().map(|i| {
        let ctx = &ctx;
        async move {
            tmdb_title_card(
                ctx,
                i["mediaType"].as_str().unwrap_or("movie"),
                i["tmdbId"].as_i64().unwrap_or(0),
                true,
            )
            .await
        }
    }))
    .await
    .into_iter()
    .flatten()
    .collect();
    let next = more.then(|| with_pages(&ctx, pages + 1));
    let page_title = if user_id.is_some() {
        format!("{title} - {name}")
    } else {
        title.clone()
    };
    ctx.render(layout::page(
        &ctx,
        &page_title,
        html! {
            div class="mb-5 mt-1" {
                (layout::header(&html! { (title) }, user_id.map(|id| html! { a href={ "/users/" (id) } class="hover:underline" { (name) } })))
            }
            @if cards.is_empty() { div class="mt-64 w-full text-center text-2xl text-gray-400" { (t!(lang, "i18n.noresults")) } }
            ul role="list" class="cards-vertical" { @for c in &cards { li { (c) } } }
            @if let Some(href) = next.filter(|_| !cards.is_empty()) {
                div class="mt-6 flex justify-center" {
                    a href=(href) class=(crate::ui::button(crate::ui::Kind::Default, crate::ui::Size::Medium)) data-load-more { span { (t!(lang, "i18n.loadmore")) } }
                }
            }
        },
    ))
}

pub async fn my_watchlist(ctx: Ctx) -> Response {
    watchlist(ctx, None, false).await
}

pub async fn profile_watchlist(ctx: Ctx) -> Response {
    watchlist(ctx, None, true).await
}

pub async fn user_watchlist(ctx: Ctx, Path(id): Path<i64>) -> Response {
    if let Err(r) = ctx.guard_any(&[
        crate::permissions::Permission::ManageRequests,
        crate::permissions::Permission::WatchlistView,
    ]) {
        return r;
    }
    watchlist(ctx, Some(id), false).await
}

/// Search: results for what was typed in the search field
pub async fn search(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let query = ctx.query_param("query").unwrap_or_default();
    let title = tt!(lang, "components.Search.search");
    let header = html! {
        div class="mb-5 mt-1" { (layout::header(&html! { (tt!(lang, "components.Search.searchresults")) }, None)) }
    };
    if query.is_empty() {
        return ctx.render(layout::page(
            &ctx,
            &title,
            html! { (header) (cards::list_view(&ctx, &[], None)) },
        ));
    }
    let books = super::books::matches(&ctx, &query).await;
    let header = html! { (header) (books) };
    list_page_with(
        &ctx,
        &title,
        header,
        "/search",
        &[("query".to_string(), query)],
        false,
    )
    .await
}
