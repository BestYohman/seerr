//! Customizing the discover page (Discover in edit mode, DiscoverSliderEdit,
//! CreateSlider): the order and visibility of its rows, and rows of one's own.

use axum::response::Response;
use futures::future::join_all;
use maud::{Markup, html};
use serde_json::{Value, json};

use super::forms::Sent;
use super::widgets::{self, Look, Size};
use super::{Ctx, flash_cookie, layout, see_other};
use crate::icons::{self, outline, solid};
use crate::permissions::Permission as P;
use crate::{t, tt};

const HERE: &str = "/discover/customize";

/// Whether a JSON id is the one a form sent
fn id_is(value: &Value, sent: &str) -> bool {
    value
        .as_i64()
        .is_some_and(|v| sent.parse::<i64>().ok() == Some(v))
}

/// What a form shows after it was sent: its mistakes and a preview
type FormState = (Vec<(&'static str, String)>, Option<Markup>);

/// The name of a kind of row (sliderTitles)
fn type_title(lang: &str, kind: i64) -> String {
    let key = match kind {
        1 => "recentlyAdded",
        2 => "recentrequests",
        3 => "plexwatchlist",
        4 => "trending",
        5 => "popularmovies",
        6 => "moviegenres",
        7 => "upcoming",
        8 => "studios",
        9 => "populartv",
        10 => "tvgenres",
        11 => "upcomingtv",
        12 => "networks",
        13 => "tmdbmoviekeyword",
        14 => "tmdbmoviegenre",
        15 => "tmdbtvkeyword",
        16 => "tmdbtvgenre",
        17 => "tmdbsearch",
        18 => "tmdbstudio",
        19 => "tmdbnetwork",
        20 => "tmdbmoviestreamingservices",
        21 => "tmdbtvstreamingservices",
        _ => return "Unknown Slider".into(),
    };
    tt!(lang, &format!("components.Discover.{key}"))
}

/// The kinds of rows one can make, in CreateSlider's order
const CUSTOM: [i64; 9] = [13, 15, 14, 16, 18, 19, 17, 20, 21];

/// Where a row of a kind finds its titles, to check that it has some
fn data_url(kind: i64, data: &str) -> String {
    let enc = |d: &str| crate::gate::js::encode_uri_component(d);
    let (region, providers) = data.split_once(',').unwrap_or((data, ""));
    match kind {
        13 => format!("/discover/movies?keywords={}", enc(data)),
        15 => format!("/discover/tv?keywords={}", enc(data)),
        14 => format!("/discover/movies/genre/{}", enc(data)),
        16 => format!("/discover/tv/genre/{}", enc(data)),
        18 => format!("/discover/movies/studio/{}", enc(data)),
        19 => format!("/discover/tv/network/{}", enc(data)),
        17 => format!("/search?query={}", enc(data)),
        20 => format!(
            "/discover/movies?watchRegion={}&watchProviders={}",
            enc(region),
            enc(providers)
        ),
        _ => format!(
            "/discover/tv?watchRegion={}&watchProviders={}",
            enc(region),
            enc(providers)
        ),
    }
}

/// The value a CreateSlider form sent for its kind of row
fn sent_data(s: &Sent, kind: i64) -> String {
    match kind {
        13 | 15 => s.text("dataKeywords"),
        14 => s.text("dataMovieGenre"),
        16 => s.text("dataTvGenre"),
        18 => s.text("dataStudio"),
        20 | 21 => {
            let region = s.text(if kind == 20 {
                "dataMovieRegion"
            } else {
                "dataTvRegion"
            });
            let providers = s
                .all(if kind == 20 {
                    "dataMovieProviders"
                } else {
                    "dataTvProviders"
                })
                .join("|");
            if region.is_empty() && providers.is_empty() {
                String::new()
            } else {
                format!("{region},{providers}")
            }
        }
        _ => s.text("dataText"),
    }
}

/// CreateSlider: a form to make a row, or to change one of one's own
async fn create_form(
    ctx: &Ctx,
    slider: Option<&Value>,
    sent: Option<&Sent>,
    errors: &[(&str, String)],
    preview: Option<Markup>,
) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Discover.CreateSlider";
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let mt = |k: &str| tt!(lang, &format!("{scope}.{k}"));
    let kind = match (sent, slider) {
        (Some(s), _) => s.number("sliderType").unwrap_or(13),
        (None, Some(sl)) => sl["type"].as_i64().unwrap_or(13),
        _ => 13,
    };
    let title = match (sent, slider) {
        (Some(s), _) => s.text("title"),
        (None, Some(sl)) => sl["title"].as_str().unwrap_or("").to_string(),
        _ => String::new(),
    };
    let data = match (sent, slider) {
        (Some(s), _) => sent_data(s, kind),
        (None, Some(sl)) => sl["data"].as_str().unwrap_or("").to_string(),
        _ => String::new(),
    };
    let of = |k: i64| {
        if kind == k {
            data.clone()
        } else {
            String::new()
        }
    };
    let id = slider.and_then(|s| s["id"].as_i64());
    let prefix = id.map(|i| format!("s{i}-")).unwrap_or_default();
    let fid = |name: &str| format!("{prefix}{name}");
    let err = |f: &str| errors.iter().find(|(k, _)| *k == f).map(|(_, m)| m.clone());
    let (movie_genres, tv_genres) = futures::join!(
        ctx.fetch("/discover/genreslider/movie".into()),
        ctx.fetch("/discover/genreslider/tv".into())
    );
    let genres = |list: &Option<Value>| {
        list.as_ref()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    };
    let regions = ctx
        .get("/watchproviders/regions")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let streaming = |k: i64, media: &str, region_name: &str, providers_name: &str| {
        let current = of(k);
        let (region, chosen) = current
            .split_once(',')
            .map(|(r, p)| {
                (
                    r.to_string(),
                    p.split('|').map(str::to_string).collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        let region = if region.is_empty() {
            ctx.app.settings.str("/main/streamingRegion")
        } else {
            region
        };
        let region = if region.is_empty() {
            "US".to_string()
        } else {
            region
        };
        let media = media.to_string();
        let region_name = region_name.to_string();
        let providers_name = providers_name.to_string();
        let regions = regions.clone();
        async move {
            let mut providers = ctx
                .fetch(format!("/watchproviders/{media}?watchRegion={region}"))
                .await
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            providers.sort_by_key(|p| p["displayPriority"].as_i64().unwrap_or(0));
            html! {
                fieldset {
                    legend class="text-label" { (t!(lang, "components.Discover.FilterSlideover.streamingservices")) }
                    label class="sr-only" for=(fid(&region_name)) { (t!(lang, "components.RegionSelector.regionDefault")) }
                    select id=(fid(&region_name)) name=(region_name) class="mb-2" {
                        @for r in &regions {
                            @let code = r["iso_3166_1"].as_str().unwrap_or("");
                            option value=(code) selected[region == code] { (r["english_name"].as_str().unwrap_or(code)) }
                        }
                    }
                    div class="provider-icons grid gap-2" {
                        @for p in &providers {
                            @let pid = p["id"].to_string();
                            label class="provider-container relative w-full cursor-pointer rounded-lg bg-gray-700 p-2 ring-1 ring-gray-700 has-[:checked]:bg-gray-600 has-[:checked]:ring-indigo-500" title=(p["name"].as_str().unwrap_or("")) {
                                input type="checkbox" class="sr-only" name=(providers_name) value=(pid) checked[chosen.contains(&pid)];
                                img src=(ctx.tmdb_image("original", p["logoPath"].as_str().unwrap_or(""))) alt=(p["name"].as_str().unwrap_or("")) class="w-full rounded-lg";
                            }
                        }
                    }
                }
            }
        }
    };
    let movie_streaming = streaming(20, "movie", "dataMovieRegion", "dataMovieProviders").await;
    let tv_streaming = streaming(21, "tv", "dataTvRegion", "dataTvProviders").await;
    let genre_select = |name: &str, list: &[Value], current: String| {
        html! {
            select id=(fid(name)) name=(name) aria-label=(mt("searchGenres")) {
                option value="" { (mt("searchGenres")) }
                @for g in list {
                    @let gid = g["id"].to_string();
                    option value=(gid) selected[gid == current] { (g["name"].as_str().unwrap_or("")) }
                }
            }
        }
    };
    let placeholder = match kind {
        13 | 15 => mt("providetmdbkeywordid"),
        14 | 16 => mt("providetmdbgenreid"),
        18 => mt("providetmdbstudio"),
        19 => mt("providetmdbnetwork"),
        _ => mt("providetmdbsearch"),
    };
    let text_kind = kind == 17 || kind == 19;
    let form_id = id
        .map(|i| format!("edit-{i}"))
        .unwrap_or_else(|| "create-slider".into());
    html! {
        form method="post" action=(HERE) id=(form_id) data-testid="create-discover-option-form" {
            (ctx.csrf_field())
            input type="hidden" name="op" value=(if id.is_some() { "edit" } else { "add" });
            @if let Some(i) = id { input type="hidden" name="id" value=(i); }
            div class="flex flex-col space-y-2 text-gray-100" {
                select id=(fid("sliderType")) name="sliderType" aria-label=(mt("slidertype")) {
                    @for k in CUSTOM { option value=(k) selected[k == kind] { (type_title(lang, k)) } }
                }
                input type="text" name="title" id=(fid("title")) value=(title) aria-label=(mt("slidertitle")) placeholder=(mt("slidernameplaceholder"))
                    aria-invalid=[err("title").map(|_| "true")];
                @if let Some(e) = err("title") { div class="error" role="alert" { (e) } }
                div data-show-when="sliderType=13|15" class=[(!(kind == 13 || kind == 15)).then_some("hidden")] {
                    input type="text" name="dataKeywords" id=(fid("dataKeywords")) value=(of(13) + &of(15)) data-picker="/search/keyword" data-multi=","
                        aria-label=(mt("searchKeywords")) placeholder=(mt("searchKeywords"));
                }
                div data-show-when="sliderType=14" class=[(kind != 14).then_some("hidden")] { (genre_select("dataMovieGenre", &genres(&movie_genres), of(14))) }
                div data-show-when="sliderType=16" class=[(kind != 16).then_some("hidden")] { (genre_select("dataTvGenre", &genres(&tv_genres), of(16))) }
                div data-show-when="sliderType=18" class=[(kind != 18).then_some("hidden")] {
                    input type="text" name="dataStudio" id=(fid("dataStudio")) value=(of(18)) data-picker="/search/company"
                        aria-label=(mt("searchStudios")) placeholder=(mt("searchStudios"));
                }
                div data-show-when="sliderType=17|19" class=[(!text_kind).then_some("hidden")] {
                    input type="text" name="dataText" id=(fid("data")) value=(of(17) + &of(19)) aria-label=(mt("slidervalue")) placeholder=(placeholder);
                }
                div data-show-when="sliderType=20" class=[(kind != 20).then_some("hidden")] { (movie_streaming) }
                div data-show-when="sliderType=21" class=[(kind != 21).then_some("hidden")] { (tv_streaming) }
                @if let Some(e) = err("data") { div class="error" role="alert" { (e) } }
                div class="flex flex-wrap gap-2" {
                    button type="submit" name="step" value="preview" class=(widgets::button_class(Look::Default, Size::Sm, "")) { (t!(lang, "rust.slider.preview")) }
                    button type="submit" name="step" value="save" class=(widgets::button_class(Look::Primary, Size::Sm, "")) {
                        (if id.is_some() { m("editSlider") } else { m("addSlider") })
                    }
                }
            }
            @if let Some(p) = preview { div class="relative py-4" { (p) } }
        }
    }
}

fn switch(id: i64, on: bool, label: &str) -> Markup {
    html! {
        label class="relative inline-flex h-5 w-10 flex-shrink-0 cursor-pointer items-center justify-center pt-2" {
            input type="checkbox" name="enabled" value=(id) form="slider-order" class="peer sr-only" checked[on] aria-label=(label);
            span aria-hidden="true" class="absolute mx-auto h-4 w-9 rounded-full bg-gray-700 transition-colors duration-200 ease-in-out peer-checked:bg-indigo-500" {}
            span aria-hidden="true" class="absolute left-0 inline-block h-5 w-5 translate-x-0 rounded-full border border-gray-200 bg-white shadow transition-transform duration-200 ease-in-out peer-checked:translate-x-5 peer-focus-visible:ring peer-focus-visible:ring-indigo-500" {}
        }
    }
}

/// The tags next to a row's kind: its keywords, studio, network, genre or search
async fn tags(ctx: &Ctx, slider: &Value) -> Markup {
    let data = slider["data"].as_str().unwrap_or("");
    if data.is_empty() {
        return html! {};
    }
    let tag = |icon: &str, text: String| {
        html! {
            span class="inline-flex cursor-default items-center rounded-full bg-gray-800 px-2 py-1 text-sm text-gray-200 ring-1 ring-gray-600" {
                (icons::line(icon, "mr-1 h-4 w-4")) (text)
            }
        }
    };
    match slider["type"].as_i64().unwrap_or(0) {
        13 | 15 => {
            let names = join_all(data.split(',').map(|k| ctx.fetch(format!("/keyword/{k}")))).await;
            html! { div class="flex flex-wrap gap-2" { @for (k, n) in data.split(',').zip(names.iter()) {
                (tag(outline::TAG, n.as_ref().and_then(|v| v["name"].as_str()).unwrap_or(k).to_string()))
            } } }
        }
        18 | 19 => {
            let path = if slider["type"] == 18 {
                format!("/studio/{data}")
            } else {
                format!("/network/{data}")
            };
            let name = ctx
                .get(&path)
                .await
                .and_then(|v| v["name"].as_str().map(str::to_string))
                .unwrap_or_else(|| data.to_string());
            tag(outline::BUILDING_OFFICE_2, name)
        }
        14 | 16 => {
            let kind = if slider["type"] == 14 { "movie" } else { "tv" };
            let name = ctx
                .get(&format!("/genres/{kind}"))
                .await
                .and_then(|v| {
                    v.as_array().and_then(|a| {
                        a.iter()
                            .find(|g| id_is(&g["id"], data))
                            .and_then(|g| g["name"].as_str().map(str::to_string))
                    })
                })
                .unwrap_or_default();
            tag(outline::RECTANGLE_STACK, name)
        }
        17 => tag(outline::MAGNIFYING_GLASS, data.to_string()),
        _ => html! {},
    }
}

pub async fn page(ctx: Ctx) -> Response {
    render(ctx, None).await
}

pub async fn post(ctx: Ctx, body: String) -> Response {
    let sent = Sent::parse(&body);
    render(ctx, Some(sent)).await
}

/// One ordering of the rows: what was sent, or what is saved
fn ordered(saved: &[Value], sent: Option<&Sent>) -> Vec<Value> {
    let Some(s) = sent.filter(|s| s.has("order")) else {
        return saved.to_vec();
    };
    let enabled: Vec<&str> = s.all("enabled");
    let mut list: Vec<Value> = s
        .all("order")
        .iter()
        .filter_map(|id| saved.iter().find(|x| id_is(&x["id"], id)).cloned())
        .map(|mut x| {
            x["enabled"] = json!(enabled.contains(&x["id"].to_string().as_str()));
            x
        })
        .collect();
    // Rows the form did not know about stay at the end
    for x in saved {
        if !list.iter().any(|y| y["id"] == x["id"]) {
            list.push(x.clone());
        }
    }
    if let Some(m) = s.get("move") {
        let (id, dir) = m.split_once(':').unwrap_or((m, "up"));
        if let Some(i) = list.iter().position(|x| id_is(&x["id"], id)) {
            let j = if dir == "up" {
                i.checked_sub(1)
            } else {
                Some(i + 1).filter(|j| *j < list.len())
            };
            if let Some(j) = j {
                list.swap(i, j);
            }
        }
    }
    list
}

async fn render(mut ctx: Ctx, sent: Option<Sent>) -> Response {
    let admin = match ctx.guard() {
        Ok(u) => u.has_permission(P::Admin),
        Err(r) => return r,
    };
    if !admin {
        return see_other("/", &[]);
    }
    let lang_owned = ctx.lang().to_string();
    let lang = lang_owned.as_str();
    let scope = "components.Discover";
    let saved = ctx
        .get("/settings/discover")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut create_state: Option<FormState> = None;
    let mut edit_state: Option<(i64, FormState)> = None;
    let op = sent
        .as_ref()
        .and_then(|s| s.get("op").map(str::to_string))
        .unwrap_or_default();
    let cs = "components.Discover.CreateSlider";
    match op.as_str() {
        "save" => {
            let list = ordered(&saved, sent.as_ref());
            let code = ctx
                .api("POST", "/settings/discover", Some(&Value::Array(list)))
                .await
                .0;
            return if (200..300).contains(&code) {
                see_other(
                    "/",
                    &[flash_cookie(
                        "success",
                        &tt!(lang, &format!("{scope}.updatesuccess")),
                    )],
                )
            } else {
                see_other(
                    HERE,
                    &[flash_cookie(
                        "error",
                        &tt!(lang, &format!("{scope}.updatefailed")),
                    )],
                )
            };
        }
        "reset" => {
            let code = ctx.api("GET", "/settings/discover/reset", None).await.0;
            return if (200..300).contains(&code) {
                see_other(
                    "/",
                    &[flash_cookie(
                        "success",
                        &tt!(lang, &format!("{scope}.resetsuccess")),
                    )],
                )
            } else {
                see_other(
                    HERE,
                    &[flash_cookie(
                        "error",
                        &tt!(lang, &format!("{scope}.resetfailed")),
                    )],
                )
            };
        }
        "delete" => {
            let id = sent.as_ref().and_then(|s| s.number("id")).unwrap_or(0);
            let code = ctx
                .api("DELETE", &format!("/settings/discover/{id}"), None)
                .await
                .0;
            let (kind, key) = if (200..300).contains(&code) {
                ("success", "deletesuccess")
            } else {
                ("error", "deletefail")
            };
            return see_other(
                HERE,
                &[flash_cookie(
                    kind,
                    &tt!(lang, &format!("{scope}.DiscoverSliderEdit.{key}")),
                )],
            );
        }
        "add" | "edit" => {
            let s = sent.as_ref().expect("sent");
            let kind = s.number("sliderType").unwrap_or(13);
            let title = s.text("title");
            let data = sent_data(s, kind);
            let mut errors: Vec<(&str, String)> = Vec::new();
            if title.is_empty() {
                errors.push(("title", tt!(lang, &format!("{cs}.validationTitlerequired"))));
            }
            if data.is_empty() {
                errors.push(("data", tt!(lang, &format!("{cs}.validationDatarequired"))));
            }
            let mut preview = None;
            if errors.is_empty() {
                let results = ctx
                    .get(&data_url(kind, &data))
                    .await
                    .and_then(|v| v["results"].as_array().map(|a| a.len()))
                    .unwrap_or(0);
                let row =
                    json!({ "id": 0, "type": kind, "title": title, "data": data, "enabled": true });
                preview = Some(
                    super::discover::slider_row(
                        &ctx,
                        &row,
                        &chrono::Local::now().format("%Y-%m-%d").to_string(),
                    )
                    .await,
                );
                if results == 0 {
                    errors.push(("data", tt!(lang, &format!("{cs}.needresults"))));
                } else if s.get("step") == Some("save") {
                    let body = json!({ "type": kind, "title": title, "data": data });
                    let id = s.number("id");
                    let code = match (op.as_str(), id) {
                        ("edit", Some(id)) => {
                            ctx.api("PUT", &format!("/settings/discover/{id}"), Some(&body))
                                .await
                                .0
                        }
                        _ => {
                            ctx.api("POST", "/settings/discover/add", Some(&body))
                                .await
                                .0
                        }
                    };
                    let (kind, key) = match ((200..300).contains(&code), op.as_str()) {
                        (true, "edit") => ("success", "editsuccess"),
                        (true, _) => ("success", "addsuccess"),
                        (false, "edit") => ("error", "editfail"),
                        (false, _) => ("error", "addfail"),
                    };
                    return see_other(
                        HERE,
                        &[flash_cookie(kind, &tt!(lang, &format!("{cs}.{key}")))],
                    );
                }
            }
            if op == "edit" {
                edit_state = Some((s.number("id").unwrap_or(0), (errors, preview)));
            } else {
                create_state = Some((errors, preview));
            }
        }
        _ => {}
    }
    let list = ordered(&saved, sent.as_ref().filter(|s| s.has("order")));
    let changed = sent.as_ref().is_some_and(|s| s.has("order"));
    let editing: Option<i64> = edit_state
        .as_ref()
        .map(|(id, _)| *id)
        .or_else(|| ctx.query_param("edit").and_then(|e| e.parse().ok()));
    let upcoming = chrono::Local::now().format("%Y-%m-%d").to_string();
    let previews = join_all(
        list.iter()
            .map(|s| super::discover::slider_row(&ctx, s, &upcoming)),
    )
    .await;
    let tag_list = join_all(list.iter().map(|s| tags(&ctx, s))).await;
    let create = match &create_state {
        Some((errors, preview)) => {
            create_form(&ctx, None, sent.as_ref(), errors, preview.clone()).await
        }
        None => create_form(&ctx, None, None, &[], None).await,
    };
    let mut edit_forms: Vec<Option<Markup>> = Vec::new();
    for s in &list {
        let id = s["id"].as_i64().unwrap_or(0);
        edit_forms.push(if editing == Some(id) && s["isBuiltIn"] != true {
            Some(match &edit_state {
                Some((_, (errors, preview))) => {
                    create_form(&ctx, Some(s), sent.as_ref(), errors, preview.clone()).await
                }
                None => create_form(&ctx, Some(s), None, &[], None).await,
            })
        } else {
            None
        });
    }
    let e = "components.Discover.DiscoverSliderEdit";
    let count = list.len();
    if changed && ctx.flash.is_none() {
        ctx.flash = Some(super::Flash {
            appearance: "info".into(),
            message: tt!(lang, "rust.slider.unsaved"),
            more: Vec::new(),
        });
    }
    let content = html! {
        h1 class="sr-only" { (t!(lang, &format!("{scope}.customizediscover"))) }
        div class="my-6 rounded-lg bg-gray-800" {
            h2 class="flex items-center space-x-2 rounded-t-lg border-l border-r border-t border-gray-800 bg-gray-900 p-4 text-lg font-semibold text-gray-400" {
                (icons::solid(solid::PLUS, "w-6")) span data-testid="create-slider-header" { (t!(lang, &format!("{scope}.createnewslider"))) }
            }
            div class="p-4" { (create) }
        }
        ol class="space-y-4 pb-40" data-slider-list {
            @for (i, s) in list.iter().enumerate() {
                @let id = s["id"].as_i64().unwrap_or(0);
                @let kind_title = type_title(lang, s["type"].as_i64().unwrap_or(0));
                @let on = s["enabled"] == true;
                li class="relative rounded-lg bg-gray-800 shadow-md" data-testid="discover-slider-edit-mode" data-slider-row=(id) {
                    input type="hidden" name="order" value=(id) form="slider-order";
                    div class="flex w-full flex-col rounded-t-lg border-l border-r border-t border-gray-800 bg-gray-900 p-4 text-gray-400 md:flex-row md:items-center md:space-x-2" {
                        div class="mb-4 flex space-x-2 md:mb-0" {
                            (icons::solid(solid::BARS_3, "h-6 w-6"))
                            h2 class="w-7/12 truncate md:w-full" { (kind_title) }
                        }
                        div class="mb-4 flex-1 md:mb-0" { (tag_list[i]) }
                        div class="flex items-center space-x-2" {
                            @if s["isBuiltIn"] != true {
                                @if editing == Some(id) {
                                    (widgets::link_button(HERE, Look::Default, Size::Sm, "", html! { (icons::solid(solid::ARROW_UTURN_LEFT, "")) span { (t!(lang, "i18n.cancel")) } }))
                                } @else {
                                    (widgets::link_button(&format!("{HERE}?edit={id}"), Look::Warning, Size::Sm, "", html! { (icons::solid(solid::PENCIL, "")) span { (t!(lang, "i18n.edit")) span class="sr-only" { " " (s["title"].as_str().unwrap_or("")) } } }))
                                }
                                form method="post" action=(HERE) class="inline" {
                                    (ctx.csrf_field())
                                    input type="hidden" name="op" value="delete";
                                    input type="hidden" name="id" value=(id);
                                    button type="submit" class=(widgets::button_class(Look::Danger, Size::Sm, "")) data-testid="discover-slider-remove-button" {
                                        span class="flex items-center" { (icons::solid(solid::X_MARK, "")) span { (t!(lang, &format!("{e}.remove"))) span class="sr-only" { " " (s["title"].as_str().unwrap_or("")) } } }
                                    }
                                }
                            }
                            div class="flex px-2" {
                                button type="submit" form="slider-order" name="move" value={ (id) ":up" } class="hover:text-white disabled:text-gray-800" disabled[i == 0] data-move="up"
                                    aria-label=(tt!(lang, &format!("{e}.moveup"), title = kind_title.as_str())) {
                                    (icons::solid(solid::CHEVRON_UP, "h-7 w-7 md:h-6 md:w-6"))
                                }
                                button type="submit" form="slider-order" name="move" value={ (id) ":down" } class="hover:text-white disabled:text-gray-800" disabled[i + 1 == count] data-move="down"
                                    aria-label=(tt!(lang, &format!("{e}.movedown"), title = kind_title.as_str())) {
                                    (icons::solid(solid::CHEVRON_DOWN, "h-7 w-7 md:h-6 md:w-6"))
                                }
                            }
                            div class="flex-1 text-right" data-tip=(tt!(lang, &format!("{e}.enable"))) {
                                (switch(id, on, &tt!(lang, &format!("{e}.enablelabel"), title = kind_title.as_str())))
                            }
                        }
                    }
                    @if let Some(f) = &edit_forms[i] {
                        div class="p-4" { (f) }
                    } @else {
                        div class={ "-mt-6 p-4" (if on { "" } else { " opacity-50" }) } { (previews[i]) }
                    }
                }
            }
        }
        form method="post" action=(HERE) id="slider-order" class="safe-shift-edit-menu fixed bottom-0 left-0 right-0 z-50 flex flex-col items-center justify-end space-x-0 space-y-2 border-t border-gray-700 bg-gray-800/80 p-4 backdrop-blur sm:flex-row sm:space-x-3 sm:space-y-0 lg:left-64" {
            (ctx.csrf_field())
            (widgets::link_button("/", Look::Default, Size::Md, "w-full sm:w-auto", html! { (icons::solid(solid::ARROW_UTURN_LEFT, "")) span { (t!(lang, &format!("{scope}.stopediting"))) } }))
            details class="relative w-full sm:w-auto" data-menu {
                summary class=(widgets::button_class(Look::Danger, Size::Md, "w-full list-none cursor-pointer")) data-tip=(tt!(lang, &format!("{scope}.resetwarning"))) {
                    span class="flex items-center" { (icons::solid(solid::ARROW_PATH, "")) span { (t!(lang, &format!("{scope}.resettodefault"))) } }
                }
                div class="absolute bottom-full right-0 z-50 mb-2 w-72 rounded-md border border-gray-700 bg-gray-800 p-4 text-sm shadow-lg" {
                    p class="mb-3 text-white" { (t!(lang, &format!("{scope}.resetwarning"))) }
                    button type="submit" name="op" value="reset" class=(widgets::button_class(Look::Danger, Size::Sm, "w-full")) { (t!(lang, "i18n.areyousure")) }
                }
            }
            button type="submit" name="op" value="save" class=(widgets::button_class(Look::Primary, Size::Md, "w-full sm:w-auto")) data-testid="discover-customize-submit" {
                span class="flex items-center" { (icons::solid(solid::ARROW_DOWN_ON_SQUARE, "")) span { (t!(lang, "i18n.save")) } }
            }
        }
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.customizediscover")),
        content,
    ))
}
