//! Services: Radarr and Sonarr servers with their dialogs (RadarrModal,
//! SonarrModal), Listenarr for audiobooks, and the override rules
//! (OverrideRuleTiles, OverrideRuleModal).

use axum::extract::Path;
use axum::response::Response;
use futures::future::join_all;
use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind};
use super::forms::{self, Sent};
use super::settings_pages::{self as sp, Row, row, short};
use super::widgets::{self, Dialog, DialogButton, Look, Size};
use super::{Ctx, flash_cookies, layout, see_other};
use crate::icons::{self, outline};
use crate::{t, tt};

const BACK: &str = "/settings/services";

/// Where the dialogs go back to: the services page, or the setup wizard
/// while Seerr is being set up
fn back(ctx: &Ctx) -> String {
    if ctx.initialized() {
        BACK.to_string()
    } else {
        "/setup?step=4".to_string()
    }
}

/// Administrators only; during setup the one who set it up is signed in
/// already, and the usual sign-in check would send them to /setup
fn admin(ctx: &Ctx) -> Result<(), Response> {
    if ctx.initialized() {
        return sp::admin(ctx);
    }
    match &ctx.viewer.user {
        Some(u) if u.has_permission(crate::permissions::Permission::Admin) => Ok(()),
        _ => Err(see_other("/setup", &[])),
    }
}

fn ok(code: u16) -> bool {
    (200..300).contains(&code)
}

/// What /settings/{kind}/test answers for a server, or None when it
/// can't be reached
async fn test(ctx: &Ctx, kind: &str, server: &Value) -> Option<Value> {
    let body = json!({
        "hostname": server["hostname"],
        "apiKey": server["apiKey"],
        "port": server["port"],
        "baseUrl": server["baseUrl"],
        "useSsl": server["useSsl"].as_bool().unwrap_or(false),
    });
    let (code, answer) = ctx
        .api("POST", &format!("/settings/{kind}/test"), Some(&body))
        .await;
    ok(code).then_some(answer)
}

fn server_card(ctx: &Ctx, kind: &str, s: &Value) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Settings";
    let name = s["name"].as_str().unwrap_or("");
    let ssl = s["useSsl"] == true;
    let internal = format!(
        "{}{}:{}",
        if ssl { "https://" } else { "http://" },
        s["hostname"].as_str().unwrap_or(""),
        s["port"]
    );
    let service = s["externalUrl"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| internal.clone());
    let default = s["isDefault"] == true;
    let four = s["is4k"] == true;
    let id = s["id"].as_i64().unwrap_or(0);
    let foot = "focus:ring-blue relative inline-flex w-0 flex-1 items-center justify-center border border-transparent py-4 text-sm font-medium leading-5 text-gray-200 transition duration-150 ease-in-out hover:text-white focus:z-10 focus:border-gray-500 focus:outline-none";
    html! {
        li class="col-span-1 rounded-lg bg-gray-800 shadow ring-1 ring-gray-500" {
            div class="flex w-full items-center justify-between space-x-6 p-6" {
                div class="flex-1 truncate" {
                    div class="mb-2 flex items-center space-x-2" {
                        h3 class="truncate font-medium leading-5 text-white" {
                            a href=(service) target="_blank" rel="noopener noreferrer" class="transition duration-300 hover:text-white hover:underline" { (name) }
                        }
                        @if default && !four { (badges::badge(BadgeKind::Primary, None, "", t!(lang, &format!("{scope}.default")))) }
                        @if default && four { (badges::badge(BadgeKind::Primary, None, "", t!(lang, &format!("{scope}.default4k")))) }
                        @if !default && four { (badges::badge(BadgeKind::Warning, None, "", t!(lang, &format!("{scope}.is4k")))) }
                        @if ssl { (badges::badge(BadgeKind::Success, None, "", t!(lang, &format!("{scope}.ssl")))) }
                    }
                    p class="mt-1 truncate text-sm leading-5 text-gray-300" {
                        span class="mr-2 font-bold" { (t!(lang, &format!("{scope}.address"))) }
                        a href=(internal) target="_blank" rel="noopener noreferrer" class="transition duration-300 hover:text-white hover:underline" { (internal) }
                    }
                    p class="mt-1 truncate text-sm leading-5 text-gray-300" {
                        span class="mr-2 font-bold" { (t!(lang, &format!("{scope}.activeProfile"))) }
                        (s["activeProfileName"].as_str().unwrap_or(""))
                    }
                }
                a href=(service) target="_blank" rel="noopener noreferrer" class="opacity-50 hover:opacity-100" aria-label=(name) {
                    (widgets::logo(&format!("services/{kind}.svg"), "h-10 w-10 flex-shrink-0"))
                }
            }
            div class="border-t border-gray-500" {
                div class="-mt-px flex" {
                    div class="flex w-0 flex-1 border-r border-gray-500" {
                        a href={ (BACK) "/" (kind) "/" (id) } class={ (foot) " -mr-px rounded-bl-lg" } {
                            (icons::line(outline::PENCIL, "mr-2 h-5 w-5")) span { (t!(lang, "i18n.edit")) span class="sr-only" { " " (name) } }
                        }
                    }
                    div class="-ml-px flex w-0 flex-1" {
                        a href={ (BACK) "/" (kind) "/" (id) "/delete" } class={ (foot) " rounded-br-lg" } {
                            (icons::line(outline::TRASH, "mr-2 h-5 w-5")) span { (t!(lang, "i18n.delete")) span class="sr-only" { " " (name) } }
                        }
                    }
                }
            }
        }
    }
}

fn server_alerts(ctx: &Ctx, servers: &[Value], server_type: &str, media: &str) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Settings";
    let media = tt!(lang, &format!("{scope}.{media}"));
    let strong = PreEscaped("<strong class=\"font-semibold text-white\">".to_string());
    if servers.is_empty() {
        return html! {};
    }
    if !servers.iter().any(|s| s["isDefault"] == true) {
        widgets::alert(
            "warning",
            Some(t!(
                lang,
                &format!("{scope}.noDefaultServer"),
                serverType = server_type,
                mediaType = media.as_str()
            )),
            None,
        )
    } else if !servers
        .iter()
        .any(|s| s["isDefault"] == true && s["is4k"] != true)
    {
        widgets::alert(
            "warning",
            Some(crate::i18n::html(
                lang,
                &format!("{scope}.noDefaultNon4kServer"),
                &[
                    ("serverType", server_type.into()),
                    ("strong", strong.into()),
                ],
            )),
            None,
        )
    } else if servers.iter().any(|s| s["is4k"] == true)
        && !servers
            .iter()
            .any(|s| s["isDefault"] == true && s["is4k"] == true)
    {
        widgets::alert(
            "warning",
            Some(t!(
                lang,
                &format!("{scope}.noDefault4kServer"),
                serverType = server_type,
                mediaType = media.as_str()
            )),
            None,
        )
    } else {
        html! {}
    }
}

fn add_tile(label: Markup, href: &str, disabled: bool, class: &str) -> Markup {
    html! {
        li class=(class) {
            div class="flex h-full w-full items-center justify-center" {
                @if disabled {
                    span class=(widgets::button_class(Look::Ghost, Size::Md, "mb-3 mt-3 opacity-50 cursor-not-allowed")) aria-disabled="true" {
                        span class="flex items-center" { (icons::line(outline::PLUS, "")) span { (label) } }
                    }
                } @else {
                    (widgets::link_button(href, Look::Ghost, Size::Md, "mb-3 mt-3", html! { (icons::line(outline::PLUS, "")) span { (label) } }))
                }
            }
        }
    }
}

pub async fn services(ctx: Ctx) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let content = services_content(&ctx).await;
    sp::page(
        &ctx,
        &tt!(ctx.lang(), "components.Settings.services"),
        content,
    )
}

/// SettingsServices, for the settings and for the last step of the setup
pub async fn services_content(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Settings";
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let radarr = ctx
        .get("/settings/radarr")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let sonarr = ctx
        .get("/settings/sonarr")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let rules = ctx
        .get("/overrideRule")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let tiles = rule_tiles(ctx, &rules, &radarr, &sonarr).await;
    let add_class =
        "col-span-1 h-32 rounded-lg border-2 border-dashed border-gray-400 shadow sm:h-44";
    let content = html! {
        div class="mb-6" {
            h2 class="heading" { (m("radarrsettings")) }
            p class="description" { (t!(lang, &format!("{scope}.serviceSettingsDescription"), serverType = "Radarr")) }
        }
        div class="section" {
            (server_alerts(ctx, &radarr, "Radarr", "mediaTypeMovie"))
            ul class="grid max-w-6xl grid-cols-1 gap-6 lg:grid-cols-2 xl:grid-cols-3" {
                @for s in &radarr { (server_card(ctx, "radarr", s)) }
                (add_tile(m("addradarr"), &format!("{BACK}/radarr"), false, add_class))
            }
        }
        div class="mb-6 mt-10" {
            h2 class="heading" { (m("sonarrsettings")) }
            p class="description" { (t!(lang, &format!("{scope}.serviceSettingsDescription"), serverType = "Sonarr")) }
        }
        div class="section" {
            (server_alerts(ctx, &sonarr, "Sonarr", "mediaTypeSeries"))
            ul class="grid max-w-6xl grid-cols-1 gap-6 lg:grid-cols-2 xl:grid-cols-3" {
                @for s in &sonarr { (server_card(ctx, "sonarr", s)) }
                (add_tile(m("addsonarr"), &format!("{BACK}/sonarr"), false, add_class))
            }
        }
        (listenarr_section(ctx, add_class).await)
        div class="mb-6 mt-10" {
            h2 class="heading" { (m("overrideRules")) }
            p class="description" { (m("overrideRulesDescription")) }
        }
        div class="section" {
            ul class="grid max-w-6xl grid-cols-1 gap-6 lg:grid-cols-2 xl:grid-cols-3" {
                (tiles)
                (add_tile(m("addrule"), &format!("{BACK}/rule"), radarr.is_empty() && sonarr.is_empty(), "min-h-[8rem] rounded-lg border-2 border-dashed border-gray-400 shadow sm:min-h-[11rem]"))
            }
        }
    };
    content
}

/// POSTs on the services page: removing an override rule
pub async fn services_post(ctx: Ctx, body: String) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let sent = Sent::parse(&body);
    if sent.get("op") == Some("delete-rule") {
        ctx.api(
            "DELETE",
            &format!("/overrideRule/{}", sent.number("id").unwrap_or(0)),
            None,
        )
        .await;
    }
    see_other(&back(&ctx), &[])
}

async fn rule_tiles(ctx: &Ctx, rules: &[Value], radarr: &[Value], sonarr: &[Value]) -> Markup {
    if rules.is_empty() {
        return html! {};
    }
    let lang = ctx.lang();
    let scope = "components.Settings.OverrideRuleTile";
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    // What each service offers, for the names of profiles and tags
    let tests = join_all(
        radarr
            .iter()
            .map(|s| ("radarr", s))
            .chain(sonarr.iter().map(|s| ("sonarr", s)))
            .map(|(kind, s)| {
                let id = s["id"].as_i64().unwrap_or(0);
                async move { (kind, id, test(ctx, kind, s).await.unwrap_or(Value::Null)) }
            }),
    )
    .await;
    let keyword_ids: Vec<String> = rules
        .iter()
        .filter_map(|r| r["keywords"].as_str())
        .flat_map(|k| k.split(',').map(str::to_string))
        .filter(|k| !k.is_empty())
        .collect();
    let keywords: Vec<(String, String)> = join_all(keyword_ids.iter().map(|id| {
        let id = id.clone();
        async move {
            let name = ctx
                .fetch(format!("/keyword/{id}"))
                .await
                .and_then(|k| k["name"].as_str().map(str::to_string));
            (id, name.unwrap_or_default())
        }
    }))
    .await;
    let user_ids: Vec<&str> = rules
        .iter()
        .filter_map(|r| r["users"].as_str())
        .filter(|u| !u.is_empty())
        .collect();
    let users = if user_ids.is_empty() {
        Vec::new()
    } else {
        ctx.get(&format!(
            "/user?includeIds={}",
            urlencoding::encode(&user_ids.join(","))
        ))
        .await
        .and_then(|v| v["results"].as_array().cloned())
        .unwrap_or_default()
    };
    let languages = ctx
        .get("/languages")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let genres = ctx
        .get("/genres/movie")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let line = |label: Markup, items: Markup| {
        html! {
            p class="truncate text-sm leading-5 text-gray-300" {
                span class="mr-2 font-bold" { (label) }
                span class="inline-flex gap-2" { (items) }
            }
        }
    };
    let foot = "focus:ring-blue relative inline-flex w-0 flex-1 items-center justify-center border border-transparent py-4 text-sm font-medium leading-5 text-gray-200 transition duration-150 ease-in-out hover:text-white focus:z-10 focus:border-gray-500 focus:outline-none";
    html! {
        @for rule in rules {
            @let id = rule["id"].as_i64().unwrap_or(0);
            @let service = tests.iter().find(|(kind, sid, _)| (*kind == "radarr" && rule["radarrServiceId"].as_i64() == Some(*sid)) || (*kind == "sonarr" && rule["sonarrServiceId"].as_i64() == Some(*sid))).map(|(_, _, t)| t.clone()).unwrap_or(Value::Null);
            li class="flex h-full flex-col rounded-lg bg-gray-800 text-left shadow ring-1 ring-gray-500" {
                div class="flex w-full flex-1 items-center justify-between space-x-6 p-6" {
                    div class="flex-1 truncate" {
                        h3 class="text-lg" { (m("conditions")) }
                        @if let Some(list) = rule["users"].as_str().filter(|s| !s.is_empty()) {
                            (line(m("users"), html! { @for uid in list.split(',') {
                                span { (users.iter().find(|u| u["id"].as_i64().map(|i| i.to_string()).as_deref() == Some(uid)).and_then(|u| u["displayName"].as_str()).unwrap_or("")) }
                            } }))
                        }
                        @if let Some(list) = rule["genre"].as_str().filter(|s| !s.is_empty()) {
                            (line(m("genre"), html! { @for gid in list.split(',') {
                                span { (genres.iter().find(|g| g["id"].as_i64().map(|i| i.to_string()).as_deref() == Some(gid)).and_then(|g| g["name"].as_str()).unwrap_or("")) }
                            } }))
                        }
                        @if let Some(list) = rule["language"].as_str().filter(|s| !s.is_empty()) {
                            (line(m("language"), html! { @for code in list.split('|').filter(|c| *c != "server") {
                                @if let Some(l) = languages.iter().find(|l| l["iso_639_1"].as_str() == Some(code)) {
                                    span data-display="language" data-code=(code) { (l["english_name"].as_str().unwrap_or(code)) }
                                }
                            } }))
                        }
                        @if let Some(list) = rule["keywords"].as_str().filter(|s| !s.is_empty()) {
                            (line(m("keywords"), html! { @for kid in list.split(',') {
                                span { (keywords.iter().find(|(k, _)| k == kid).map(|(_, n)| n.as_str()).unwrap_or("")) }
                            } }))
                        }
                        h3 class="text-lg" { (m("settings")) }
                        @if let Some(pid) = rule["profileId"].as_i64() {
                            p class="truncate text-sm leading-5 text-gray-300" {
                                span class="mr-2 font-bold" { (m("qualityprofile")) }
                                (service["profiles"].as_array().and_then(|p| p.iter().find(|p| p["id"].as_i64() == Some(pid))).and_then(|p| p["name"].as_str()).map(str::to_string).unwrap_or_else(|| pid.to_string()))
                            }
                        }
                        @if let Some(folder) = rule["rootFolder"].as_str().filter(|s| !s.is_empty()) {
                            p class="truncate text-sm leading-5 text-gray-300" { span class="mr-2 font-bold" { (m("rootfolder")) } (folder) }
                        }
                        @if let Some(list) = rule["tags"].as_str().filter(|s| !s.is_empty()) {
                            (line(m("tags"), html! { @for tag in list.split(',') {
                                span { (service["tags"].as_array().and_then(|t| t.iter().find(|t| t["id"].as_i64().map(|i| i.to_string()).as_deref() == Some(tag))).and_then(|t| t["label"].as_str()).unwrap_or(tag)) }
                            } }))
                        }
                    }
                }
                div class="border-t border-gray-500" {
                    div class="-mt-px flex" {
                        div class="flex w-0 flex-1 border-r border-gray-500" {
                            a href={ (BACK) "/rule/" (id) } class={ (foot) " -mr-px rounded-bl-lg" } {
                                (icons::line(outline::PENCIL, "mr-2 h-5 w-5")) span { (t!(lang, "i18n.edit")) }
                            }
                        }
                        form method="post" action=(BACK) class="-ml-px flex w-0 flex-1" {
                            (ctx.csrf_field())
                            input type="hidden" name="op" value="delete-rule";
                            input type="hidden" name="id" value=(id);
                            button type="submit" class={ (foot) " rounded-br-lg" } {
                                (icons::line(outline::TRASH, "mr-2 h-5 w-5")) span { (t!(lang, "i18n.delete")) }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- radarr and sonarr dialogs

fn tag_boxes(
    ctx: &Ctx,
    name: &str,
    tags: &[Value],
    chosen: &[i64],
    enabled: bool,
    placeholder: &str,
) -> Markup {
    let lang = ctx.lang();
    html! {
        @if !enabled {
            p class="rounded-md border border-gray-500 bg-gray-700 px-3 py-2 text-sm text-gray-300" { (placeholder) }
            @for id in chosen { input type="hidden" name=(name) value=(id); }
        } @else if tags.is_empty() {
            p class="rounded-md border border-gray-500 bg-gray-700 px-3 py-2 text-sm text-gray-300" { (tt!(lang, "components.Settings.RadarrModal.notagoptions")) }
        } @else {
            div class="max-h-48 overflow-y-auto rounded-md border border-gray-500 bg-gray-700 px-3 py-2" {
                @for tag in tags {
                    @let id = tag["id"].as_i64().unwrap_or(0);
                    label class="flex items-center gap-2 py-1 text-sm font-normal text-white" {
                        input type="checkbox" name=(name) value=(id) checked[chosen.contains(&id)];
                        span { (tag["label"].as_str().unwrap_or("")) }
                    }
                }
            }
        }
    }
}

fn option_list(
    items: &[Value],
    id_key: &str,
    text_key: &str,
    current: &str,
    placeholder: &str,
) -> Markup {
    html! {
        option value="" { (placeholder) }
        @for i in items {
            @let value = match &i[id_key] { Value::String(s) => s.clone(), other => other.to_string() };
            option value=(value) selected[value == current] { (i[text_key].as_str().unwrap_or("")) }
        }
    }
}

/// Profiles sorted as Seerr sorts them (by name, numbers in order)
fn sorted_profiles(test: &Value) -> Vec<Value> {
    let mut list = test["profiles"].as_array().cloned().unwrap_or_default();
    list.sort_by(|a, b| {
        natural(
            a["name"].as_str().unwrap_or(""),
            b["name"].as_str().unwrap_or(""),
        )
    });
    list
}

fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |s: &str| -> Vec<(bool, String)> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut digits = false;
        for c in s.chars() {
            if c.is_ascii_digit() != digits && !cur.is_empty() {
                out.push((digits, std::mem::take(&mut cur)));
            }
            digits = c.is_ascii_digit();
            cur.push(c.to_ascii_lowercase());
        }
        if !cur.is_empty() {
            out.push((digits, cur));
        }
        out
    };
    let (ka, kb) = (key(a), key(b));
    for (x, y) in ka.iter().zip(kb.iter()) {
        let o = if x.0 && y.0 {
            x.1.parse::<u128>()
                .unwrap_or(0)
                .cmp(&y.1.parse::<u128>().unwrap_or(0))
        } else {
            x.1.cmp(&y.1)
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    ka.len().cmp(&kb.len())
}

pub async fn arr_new(ctx: Ctx, Path(kind): Path<String>) -> Response {
    arr_page(ctx, kind, None, None).await
}

pub async fn arr_new_post(ctx: Ctx, Path(kind): Path<String>, body: String) -> Response {
    arr_page(ctx, kind, None, Some(body)).await
}

pub async fn arr_edit(ctx: Ctx, Path((kind, id)): Path<(String, i64)>) -> Response {
    arr_page(ctx, kind, Some(id), None).await
}

pub async fn arr_edit_post(
    ctx: Ctx,
    Path((kind, id)): Path<(String, i64)>,
    body: String,
) -> Response {
    arr_page(ctx, kind, Some(id), Some(body)).await
}

async fn arr_page(mut ctx: Ctx, kind: String, id: Option<i64>, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang_owned = ctx.lang().to_string();
    let lang = lang_owned.as_str();
    if kind != "radarr" && kind != "sonarr" {
        return widgets::error_page(&ctx, 404);
    }
    let sonarr = kind == "sonarr";
    let scope = if sonarr {
        "components.Settings.SonarrModal"
    } else {
        "components.Settings.RadarrModal"
    };
    let mt = |k: &str| tt!(lang, &format!("{scope}.{k}"));
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let saved = match id {
        Some(id) => {
            let list = ctx
                .get(&format!("/settings/{kind}"))
                .await
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            match list.into_iter().find(|s| s["id"].as_i64() == Some(id)) {
                Some(s) => Some(s),
                None => return widgets::error_page(&ctx, 404),
            }
        }
        None => None,
    };
    let sent = body.as_deref().map(Sent::parse);
    let op = sent
        .as_ref()
        .and_then(|s| s.get("op").map(str::to_string))
        .unwrap_or_default();
    // The connection the page tries: what was sent, else what is saved
    let connection = match &sent {
        Some(s) => json!({
            "hostname": s.text("hostname"),
            "port": s.text("port").trim().parse::<f64>().map(|n| json!(n as i64)).unwrap_or(Value::Null),
            "apiKey": s.text("apiKey"),
            "baseUrl": s.text("baseUrl"),
            "useSsl": s.checked("ssl"),
        }),
        None => saved.clone().unwrap_or(Value::Null),
    };
    let can_test = connection["hostname"]
        .as_str()
        .is_some_and(|h| !h.is_empty())
        && connection["apiKey"].as_str().is_some_and(|k| !k.is_empty())
        && !connection["port"].is_null();
    let tested = if can_test && (saved.is_some() || sent.is_some()) {
        test(&ctx, &kind, &connection).await
    } else {
        None
    };
    let validated = tested.is_some();
    let answer = tested
        .clone()
        .unwrap_or(json!({ "profiles": [], "rootFolders": [], "tags": [] }));
    let mut errors: Vec<(&str, String)> = Vec::new();
    let mut base_url_fill: Option<String> = None;
    if let Some(s) = &sent {
        if op == "test" {
            let message = if validated {
                mt(if sonarr {
                    "toastSonarrTestSuccess"
                } else {
                    "toastRadarrTestSuccess"
                })
            } else {
                mt(if sonarr {
                    "toastSonarrTestFailure"
                } else {
                    "toastRadarrTestFailure"
                })
            };
            if validated && (s.text("baseUrl").is_empty() || s.text("baseUrl") == "/") {
                base_url_fill = answer["urlBase"].as_str().map(str::to_string);
            }
            ctx.flash = Some(super::Flash {
                appearance: if validated {
                    "success".into()
                } else {
                    "error".into()
                },
                message,
                more: Vec::new(),
            });
        } else if op == "ok" {
            let t = |k: &str| s.text(k);
            if t("name").is_empty() {
                errors.push(("name", mt("validationNameRequired")));
            }
            if t("hostname").is_empty() {
                errors.push(("hostname", mt("validationHostnameRequired")));
            }
            if t("port").trim().parse::<f64>().is_err() {
                errors.push(("port", mt("validationPortRequired")));
            }
            if t("apiKey").is_empty() {
                errors.push(("apiKey", mt("validationApiKeyRequired")));
            }
            if t("rootFolder").is_empty() {
                errors.push(("rootFolder", mt("validationRootFolderRequired")));
            }
            if t("activeProfileId").is_empty() {
                errors.push(("activeProfileId", mt("validationProfileRequired")));
            }
            if !sonarr && t("minimumAvailability").is_empty() {
                errors.push((
                    "minimumAvailability",
                    mt("validationMinimumAvailabilityRequired"),
                ));
            }
            if sonarr
                && answer["languageProfiles"].is_array()
                && t("activeLanguageProfileId").is_empty()
            {
                errors.push((
                    "activeLanguageProfileId",
                    mt("validationLanguageProfileRequired"),
                ));
            }
            let ext = t("externalUrl");
            if !sp::valid_url(&ext) {
                errors.push(("externalUrl", mt("validationApplicationUrl")));
            } else if ext.ends_with('/') {
                errors.push(("externalUrl", mt("validationApplicationUrlTrailingSlash")));
            }
            let base = t("baseUrl");
            if !base.is_empty() && !base.starts_with('/') {
                errors.push(("baseUrl", mt("validationBaseUrlLeadingSlash")));
            } else if !base.is_empty() && base.ends_with('/') {
                errors.push(("baseUrl", mt("validationBaseUrlTrailingSlash")));
            }
            if errors.is_empty() && !validated {
                ctx.flash = Some(super::Flash {
                    appearance: "error".into(),
                    message: mt(if sonarr {
                        "toastSonarrTestFailure"
                    } else {
                        "toastRadarrTestFailure"
                    }),
                    more: Vec::new(),
                });
            } else if errors.is_empty() {
                let profiles = answer["profiles"].as_array().cloned().unwrap_or_default();
                let profile_name = |field: &str| {
                    profiles
                        .iter()
                        .find(|p| p["id"].as_i64().map(|i| i.to_string()) == Some(t(field)))
                        .and_then(|p| p["name"].as_str())
                        .map(str::to_string)
                };
                let num = |field: &str| t(field).parse::<i64>().ok();
                let ids = |field: &str| {
                    s.all(field)
                        .iter()
                        .filter_map(|v| v.parse::<i64>().ok())
                        .collect::<Vec<_>>()
                };
                let mut submission = json!({
                    "name": t("name"),
                    "hostname": t("hostname"),
                    "port": connection["port"],
                    "apiKey": t("apiKey"),
                    "useSsl": s.checked("ssl"),
                    "baseUrl": base,
                    "activeProfileId": num("activeProfileId"),
                    "activeProfileName": profile_name("activeProfileId"),
                    "activeDirectory": t("rootFolder"),
                    "is4k": s.checked("is4k"),
                    "tags": ids("tags"),
                    "isDefault": s.checked("isDefault"),
                    "externalUrl": ext,
                    "syncEnabled": s.checked("syncEnabled"),
                    "preventSearch": !s.checked("enableSearch"),
                    "tagRequests": s.checked("tagRequests"),
                });
                if sonarr {
                    let o = submission.as_object_mut().expect("object");
                    o.insert(
                        "activeLanguageProfileId".into(),
                        json!(num("activeLanguageProfileId")),
                    );
                    o.insert("seriesType".into(), json!(t("seriesType")));
                    o.insert("animeSeriesType".into(), json!(t("animeSeriesType")));
                    o.insert(
                        "activeAnimeProfileId".into(),
                        json!(num("activeAnimeProfileId")),
                    );
                    o.insert(
                        "activeAnimeLanguageProfileId".into(),
                        json!(num("activeAnimeLanguageProfileId")),
                    );
                    o.insert(
                        "activeAnimeProfileName".into(),
                        json!(profile_name("activeAnimeProfileId")),
                    );
                    o.insert(
                        "activeAnimeDirectory".into(),
                        json!(t("activeAnimeRootFolder")),
                    );
                    o.insert("animeTags".into(), json!(ids("animeTags")));
                    o.insert(
                        "enableSeasonFolders".into(),
                        json!(s.checked("enableSeasonFolders")),
                    );
                    o.insert("monitorNewItems".into(), json!(t("monitorNewItems")));
                    // undefined is left out of the JSON Seerr sends
                    for k in [
                        "activeLanguageProfileId",
                        "activeAnimeProfileId",
                        "activeAnimeLanguageProfileId",
                        "activeAnimeProfileName",
                    ] {
                        if o.get(k).is_some_and(Value::is_null) {
                            o.remove(k);
                        }
                    }
                } else {
                    submission["minimumAvailability"] = json!(t("minimumAvailability"));
                }
                let code = match id {
                    None => {
                        ctx.api("POST", &format!("/settings/{kind}"), Some(&submission))
                            .await
                            .0
                    }
                    Some(id) => {
                        ctx.api("PUT", &format!("/settings/{kind}/{id}"), Some(&submission))
                            .await
                            .0
                    }
                };
                if ok(code) {
                    let message = tt!(
                        lang,
                        "components.Settings.toastServerSaved",
                        name = t("name")
                    );
                    return see_other(&back(&ctx), &[flash_cookies(&[("success", &message)])]);
                }
                ctx.flash = Some(super::Flash {
                    appearance: "error".into(),
                    message: tt!(
                        lang,
                        "components.Settings.SettingsMain.toastSettingsFailure"
                    ),
                    more: Vec::new(),
                });
            }
        }
    }
    // What the form shows
    let val = |field: &str, key: &str, default: &str| -> String {
        match &sent {
            Some(s) => s.text(field),
            None => match saved.as_ref().map(|v| &v[key]) {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::Null) | None => default.to_string(),
                Some(other) => other.to_string(),
            },
        }
    };
    let on = |field: &str, key: &str, default: bool| match &sent {
        Some(s) => s.checked(field),
        None => saved
            .as_ref()
            .and_then(|v| v[key].as_bool())
            .unwrap_or(default),
    };
    let chosen = |field: &str, key: &str| -> Vec<i64> {
        match &sent {
            Some(s) => s.all(field).iter().filter_map(|v| v.parse().ok()).collect(),
            None => saved
                .as_ref()
                .and_then(|v| {
                    v[key]
                        .as_array()
                        .map(|a| a.iter().filter_map(Value::as_i64).collect())
                })
                .unwrap_or_default(),
        }
    };
    let four = on("is4k", "is4k", false);
    let ssl = on("ssl", "useSsl", false);
    let enable_search = match &sent {
        Some(s) => s.checked("enableSearch"),
        None => saved
            .as_ref()
            .map(|v| v["preventSearch"] != true)
            .unwrap_or(true),
    };
    let err = |f: &str| errors.iter().find(|(k, _)| *k == f).map(|(_, m)| m.clone());
    let profiles = sorted_profiles(&answer);
    let folders = answer["rootFolders"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let tags = answer["tags"].as_array().cloned().unwrap_or_default();
    let languages = answer["languageProfiles"].as_array().cloned();
    let profile_hint = if validated {
        mt("selectQualityProfile")
    } else {
        mt("testFirstQualityProfiles")
    };
    let folder_hint = if validated {
        mt("selectRootFolder")
    } else {
        mt("testFirstRootFolders")
    };
    let tag_hint = if validated {
        mt("selecttags")
    } else {
        mt("testFirstTags")
    };
    // After a test that worked, the list it filled is next
    let focus_next = op == "test" && validated;
    let select = |id: &str, field: &str, options: Markup, error: Option<String>| {
        html! {
            div class="form-input-field" {
                select id=(id) name=(field) disabled[!validated] data-focus=[(focus_next && id == "activeProfileId").then_some("")] aria-invalid=[error.as_ref().map(|_| "true")] aria-describedby=[error.as_ref().map(|_| format!("{id}-error"))] { (options) }
            }
            (forms::error(id, error.as_deref()))
            // A turned-off list sends nothing; keep what it held
            @if !validated { input type="hidden" name=(field) value=(val(field, "", "")); }
        }
    };
    let base_value = base_url_fill.unwrap_or_else(|| val("baseUrl", "baseUrl", ""));
    let default_port = if sonarr { "8989" } else { "7878" };
    let body_markup = html! {
        div class="mb-6" {
            (row(&ctx, Row::check("isDefault", m(if four { "default4kserver" } else { "defaultserver" })), sp::checkbox("isDefault", on("isDefault", "isDefault", false), None)))
            (row(&ctx, Row::check("is4k", m("server4k")).tip(m("server4kHelp")), sp::checkbox("is4k", four, None)))
            (row(&ctx, Row::text("name", m("servername")).required(), html! {
                div class="form-input-field" {
                    input id="name" name="name" type="text" value=(val("name", "name", "")) autocomplete="off" data-form-type="other" data-1pignore="true" data-lpignore="true" data-bwignore="true"
                        aria-invalid=[err("name").map(|_| "true")] aria-describedby=[err("name").map(|_| "name-error")];
                }
                (forms::error("name", err("name").as_deref()))
            }))
            (row(&ctx, Row::text("hostname", m("hostname")).required(), html! {
                div class="form-input-field" {
                    span class="protocol" data-scheme-for="ssl" { (if ssl { "https://" } else { "http://" }) }
                    input id="hostname" name="hostname" type="text" inputmode="url" class="rounded-r-only" value=(val("hostname", "hostname", ""))
                        aria-invalid=[err("hostname").map(|_| "true")] aria-describedby=[err("hostname").map(|_| "hostname-error")];
                }
                (forms::error("hostname", err("hostname").as_deref()))
            }))
            (row(&ctx, Row::text("port", m("port")).required(), short("port", &val("port", "port", default_port), err("port").as_deref(), None)))
            (row(&ctx, Row::check("ssl", m("ssl")), sp::checkbox("ssl", ssl, None)))
            (row(&ctx, Row::text("apiKey", m("apiKey")).required().tip(m("apiKeyHelp")), forms::sensitive(&ctx, "apiKey", "apiKey", &val("apiKey", "apiKey", ""), "off", err("apiKey").as_deref(), false)))
            (row(&ctx, Row::text("baseUrl", m("baseUrl")).tip(m("baseUrlHelp")), forms::input(forms::Input { inputmode: Some("url"), error: err("baseUrl").as_deref(), ..forms::Input::new("baseUrl", &base_value) })))
            @if sonarr {
                (row(&ctx, Row::text("seriesType", m("seriesType")), select("seriesType", "seriesType", html! {
                    @let v = val("seriesType", "seriesType", "standard");
                    option value="standard" selected[v == "standard"] { "Standard" }
                    option value="daily" selected[v == "daily"] { "Daily" }
                }, None)))
            }
            (row(&ctx, Row::text("activeProfileId", m("qualityprofile")).required(), select("activeProfileId", "activeProfileId", option_list(&profiles, "id", "name", &val("activeProfileId", "activeProfileId", ""), &profile_hint), err("activeProfileId"))))
            (row(&ctx, Row::text("rootFolder", m("rootfolder")).required(), select("rootFolder", "rootFolder", option_list(&folders, "path", "path", &val("rootFolder", "activeDirectory", ""), &folder_hint), err("rootFolder"))))
            @if sonarr {
                @if let Some(langs) = &languages {
                    @let hint = if validated { mt("selectLanguageProfile") } else { mt("testFirstLanguageProfiles") };
                    (row(&ctx, Row::text("activeLanguageProfileId", m("languageprofile")).required(), select("activeLanguageProfileId", "activeLanguageProfileId", option_list(langs, "id", "name", &val("activeLanguageProfileId", "activeLanguageProfileId", ""), &hint), err("activeLanguageProfileId"))))
                }
                (row(&ctx, Row::text("tags", m("tags")), tag_boxes(&ctx, "tags", &tags, &chosen("tags", "tags"), validated, &tag_hint)))
                (row(&ctx, Row::text("animeSeriesType", m("animeSeriesType")), select("animeSeriesType", "animeSeriesType", html! {
                    @let v = val("animeSeriesType", "animeSeriesType", "anime");
                    option value="anime" selected[v == "anime"] { "Anime" }
                    option value="standard" selected[v == "standard"] { "Standard" }
                }, None)))
                (row(&ctx, Row::text("activeAnimeProfileId", m("animequalityprofile")), select("activeAnimeProfileId", "activeAnimeProfileId", option_list(&profiles, "id", "name", &val("activeAnimeProfileId", "activeAnimeProfileId", ""), &profile_hint), None)))
                (row(&ctx, Row::text("activeAnimeRootFolder", m("animerootfolder")), select("activeAnimeRootFolder", "activeAnimeRootFolder", option_list(&folders, "path", "path", &val("activeAnimeRootFolder", "activeAnimeDirectory", ""), &folder_hint), None)))
                @if let Some(langs) = &languages {
                    @let hint = if validated { mt("selectLanguageProfile") } else { mt("testFirstLanguageProfiles") };
                    (row(&ctx, Row::text("activeAnimeLanguageProfileId", m("animelanguageprofile")), select("activeAnimeLanguageProfileId", "activeAnimeLanguageProfileId", option_list(langs, "id", "name", &val("activeAnimeLanguageProfileId", "activeAnimeLanguageProfileId", ""), &hint), None)))
                }
                (row(&ctx, Row::text("animeTags", m("animeTags")), tag_boxes(&ctx, "animeTags", &tags, &chosen("animeTags", "animeTags"), validated, &tag_hint)))
                (row(&ctx, Row::check("enableSeasonFolders", m("seasonfolders")), sp::checkbox("enableSeasonFolders", on("enableSeasonFolders", "enableSeasonFolders", false), None)))
                (row(&ctx, Row::text("monitorNewItems", m("monitorNewItems")).tip(m("monitorNewItemsHelp")), select("monitorNewItems", "monitorNewItems", html! {
                    @let v = val("monitorNewItems", "monitorNewItems", "all");
                    option value="all" selected[v == "all"] { "All" }
                    option value="none" selected[v == "none"] { "None" }
                }, None)))
            } @else {
                (row(&ctx, Row::text("minimumAvailability", m("minimumAvailability")).required(), html! {
                    @let v = val("minimumAvailability", "minimumAvailability", "released");
                    div class="form-input-field" {
                        select id="minimumAvailability" name="minimumAvailability" {
                            option value="announced" selected[v == "announced"] { (m("announced")) }
                            option value="inCinemas" selected[v == "inCinemas"] { (m("inCinemas")) }
                            option value="released" selected[v == "released"] { (m("released")) }
                        }
                    }
                    (forms::error("minimumAvailability", err("minimumAvailability").as_deref()))
                }))
                (row(&ctx, Row::text("tags", m("tags")), tag_boxes(&ctx, "tags", &tags, &chosen("tags", "tags"), validated, &tag_hint)))
            }
            (row(&ctx, Row::text("externalUrl", m("externalUrl")).tip(m("externalUrlHelp")), forms::input(forms::Input { inputmode: Some("url"), error: err("externalUrl").as_deref(), ..forms::Input::new("externalUrl", &val("externalUrl", "externalUrl", "")) })))
            (row(&ctx, Row::check("syncEnabled", m("syncEnabled")).tip(m("syncEnabledHelp")), sp::checkbox("syncEnabled", on("syncEnabled", "syncEnabled", false), None)))
            (row(&ctx, Row::check("enableSearch", m("enableSearch")).tip(m("enableSearchHelp")), sp::checkbox("enableSearch", enable_search, None)))
            (row(&ctx, Row::check("tagRequests", m("tagRequests")).tip(m("tagRequestsInfo")), sp::checkbox("tagRequests", on("tagRequests", "tagRequests", false), None)))
        }
    };
    let title = match (saved.is_some(), four, sonarr) {
        (false, false, false) => mt("createradarr"),
        (false, true, false) => mt("create4kradarr"),
        (true, false, false) => mt("editradarr"),
        (true, true, false) => mt("edit4kradarr"),
        (false, false, true) => mt("createsonarr"),
        (false, true, true) => mt("create4ksonarr"),
        (true, false, true) => mt("editsonarr"),
        (true, true, true) => mt("edit4ksonarr"),
    };
    let dialog = Dialog {
        title: Some(title.clone()),
        subtitle: None,
        backdrop: None,
        action: ctx.path.clone(),
        body: body_markup,
        ok: Some(DialogButton {
            text: if saved.is_some() {
                tt!(lang, "i18n.save")
            } else {
                mt("add")
            },
            look: Look::Primary,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: Some(DialogButton {
            text: tt!(lang, "i18n.test"),
            look: Look::Warning,
            op: Some("test"),
            href: None,
            disabled: false,
        }),
        tertiary: None,
        cancel: Some(DialogButton {
            text: tt!(lang, "i18n.cancel"),
            look: Look::Default,
            op: None,
            href: Some(back(&ctx)),
            disabled: false,
        }),
        multipart: false,
    };
    let page_title = format!("{title} - {}", tt!(lang, "i18n.settings"));
    ctx.render(layout::page(
        &ctx,
        &page_title,
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn arr_delete(ctx: Ctx, Path((kind, id)): Path<(String, i64)>) -> Response {
    arr_delete_page(ctx, kind, id, None).await
}

pub async fn arr_delete_post(
    ctx: Ctx,
    Path((kind, id)): Path<(String, i64)>,
    body: String,
) -> Response {
    arr_delete_page(ctx, kind, id, Some(body)).await
}

async fn arr_delete_page(ctx: Ctx, kind: String, id: i64, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    if kind != "radarr" && kind != "sonarr" {
        return widgets::error_page(&ctx, 404);
    }
    let server_type = if kind == "radarr" { "Radarr" } else { "Sonarr" };
    if body.is_some() {
        let name = ctx
            .get(&format!("/settings/{kind}"))
            .await
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .find(|s| s["id"].as_i64() == Some(id))
            .and_then(|s| s["name"].as_str().map(str::to_string))
            .unwrap_or_else(|| server_type.to_string());
        let (code, _) = ctx
            .api("DELETE", &format!("/settings/{kind}/{id}"), None)
            .await;
        let cookies = if ok(code) {
            let message = tt!(lang, "components.Settings.toastServerDeleted", name = name);
            vec![flash_cookies(&[("success", &message)])]
        } else {
            let message = tt!(
                lang,
                "components.Settings.SettingsMain.toastSettingsFailure"
            );
            vec![flash_cookies(&[("error", &message)])]
        };
        return see_other(&back(&ctx), &cookies);
    }
    let title = tt!(
        lang,
        "components.Settings.deleteServer",
        serverType = server_type
    );
    let dialog = Dialog {
        title: Some(title.clone()),
        subtitle: None,
        backdrop: None,
        action: ctx.path.clone(),
        body: t!(lang, "components.Settings.deleteserverconfirm"),
        ok: Some(DialogButton {
            text: tt!(lang, "i18n.delete"),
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
            href: Some(back(&ctx)),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(&ctx, &title, widgets::dialog(&ctx, dialog)))
}

// ---------------------------------------------------------------- override rules

pub async fn rule_new(ctx: Ctx) -> Response {
    rule_page(ctx, None, None).await
}

pub async fn rule_new_post(ctx: Ctx, body: String) -> Response {
    rule_page(ctx, None, Some(body)).await
}

pub async fn rule_edit(ctx: Ctx, Path(id): Path<i64>) -> Response {
    rule_page(ctx, Some(id), None).await
}

pub async fn rule_edit_post(ctx: Ctx, Path(id): Path<i64>, body: String) -> Response {
    rule_page(ctx, Some(id), Some(body)).await
}

async fn rule_page(mut ctx: Ctx, id: Option<i64>, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang_owned = ctx.lang().to_string();
    let lang = lang_owned.as_str();
    let scope = "components.Settings.OverrideRuleModal";
    let mt = |k: &str| tt!(lang, &format!("{scope}.{k}"));
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let radarr = ctx
        .get("/settings/radarr")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let sonarr = ctx
        .get("/settings/sonarr")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let rule = match id {
        Some(id) => {
            let rules = ctx
                .get("/overrideRule")
                .await
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            match rules.into_iter().find(|r| r["id"].as_i64() == Some(id)) {
                Some(r) => Some(r),
                None => return widgets::error_page(&ctx, 404),
            }
        }
        None => None,
    };
    let sent = body.as_deref().map(Sent::parse);
    let service = match &sent {
        Some(s) => s.text("service"),
        None => match &rule {
            Some(r) if r["radarrServiceId"].as_i64().is_some() => {
                format!("radarr-{}", r["radarrServiceId"])
            }
            Some(r) if r["sonarrServiceId"].as_i64().is_some() => {
                format!("sonarr-{}", r["sonarrServiceId"])
            }
            _ => String::new(),
        },
    };
    let (kind, service_id) = match service.split_once('-') {
        Some((k, i)) if k == "radarr" || k == "sonarr" => (k.to_string(), i.parse::<i64>().ok()),
        _ => (String::new(), None),
    };
    let server = match kind.as_str() {
        "radarr" => radarr
            .iter()
            .find(|s| s["id"].as_i64() == service_id)
            .cloned(),
        "sonarr" => sonarr
            .iter()
            .find(|s| s["id"].as_i64() == service_id)
            .cloned(),
        _ => None,
    };
    let answer = match &server {
        Some(s) => test(&ctx, &kind, s).await,
        None => None,
    };
    let validated = answer.is_some();
    let answer = answer.unwrap_or(json!({ "profiles": [], "rootFolders": [], "tags": [] }));
    let text = |field: &str| -> String {
        match &sent {
            Some(s) if field == "language" => forms::language_value(s, "language", false),
            Some(s) if field == "tags" || field == "genre" => s.all(field).join(","),
            Some(s) => s.text(field),
            None => match rule.as_ref().map(|r| &r[field]) {
                Some(Value::String(v)) => v.clone(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            },
        }
    };
    let mut problem: Option<String> = None;
    if let Some(s) = &sent
        && s.get("op") == Some("ok")
    {
        let (users, genre, language, keywords) = (
            text("users"),
            text("genre"),
            text("language"),
            text("keywords"),
        );
        let (profile, folder, tags) = (text("profileId"), text("rootFolder"), text("tags"));
        if users.is_empty() && genre.is_empty() && language.is_empty() && keywords.is_empty() {
            problem = Some(tt!(lang, "rust.rule.needCondition"));
        } else if profile.is_empty() && folder.is_empty() && tags.is_empty() {
            problem = Some(tt!(lang, "rust.rule.needSetting"));
        } else {
            let or_null = |v: String| if v.is_empty() { Value::Null } else { json!(v) };
            let submission = json!({
                "users": or_null(users),
                "genre": or_null(genre),
                "language": or_null(language),
                "keywords": or_null(keywords),
                "profileId": profile.parse::<i64>().ok().filter(|p| *p != 0),
                "rootFolder": or_null(folder),
                "tags": or_null(tags),
                "radarrServiceId": if kind == "radarr" { json!(service_id) } else { Value::Null },
                "sonarrServiceId": if kind == "sonarr" { json!(service_id) } else { Value::Null },
            });
            let (code, message) = match &rule {
                None => (
                    ctx.api("POST", "/overrideRule", Some(&submission)).await.0,
                    mt("ruleCreated"),
                ),
                Some(r) => (
                    ctx.api(
                        "PUT",
                        &format!("/overrideRule/{}", r["id"]),
                        Some(&submission),
                    )
                    .await
                    .0,
                    mt("ruleUpdated"),
                ),
            };
            if ok(code) {
                return see_other(&back(&ctx), &[flash_cookies(&[("success", &message)])]);
            }
        }
    }
    if let Some(p) = &problem {
        ctx.flash = Some(super::Flash {
            appearance: "error".into(),
            message: p.clone(),
            more: Vec::new(),
        });
    }
    let genre_type = if kind == "radarr" { "movie" } else { "tv" };
    let genres = ctx
        .get(&format!("/genres/{genre_type}"))
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let chosen_genres: Vec<String> = text("genre")
        .split(',')
        .filter(|g| !g.is_empty())
        .map(str::to_string)
        .collect();
    let chosen_tags: Vec<i64> = text("tags")
        .split(',')
        .filter_map(|t| t.parse().ok())
        .collect();
    let language_picker =
        forms::language_select(&ctx, "language", &text("language"), false, !validated).await;
    let body_markup = html! {
        div class="mb-6" {
            h2 class="text-lg font-bold leading-8 text-gray-100" { (m("service")) }
            p class="description" { (m("serviceDescription")) }
            (row(&ctx, Row::text("service", m("service")), html! {
                div class="form-input-field" {
                    select id="service" name="service" data-dialog-refresh {
                        option value="" { (m("selectService")) }
                        @for s in &radarr { option value={ "radarr-" (s["id"]) } selected[service == format!("radarr-{}", s["id"])] { (s["name"].as_str().unwrap_or("")) } }
                        @for s in &sonarr { option value={ "sonarr-" (s["id"]) } selected[service == format!("sonarr-{}", s["id"])] { (s["name"].as_str().unwrap_or("")) } }
                    }
                }
                noscript { button type="submit" name="op" value="refresh" class=(widgets::button_class(Look::Default, Size::Sm, "mt-2")) { (t!(lang, "rust.dialog.update")) } }
            }))
            h2 class="text-lg font-bold leading-8 text-gray-100" { (m("conditions")) }
            p class="description" { (m("conditionsDescription")) }
            (row(&ctx, Row::text("users", m("users")), html! {
                div class="form-input-field" {
                    div class="flex-1" {
                        input id="users" type="text" name="users" value=(text("users")) disabled[!validated] data-picker="/user" data-picker-param="q" data-picker-label="displayName" data-picker-lookup="/user/" data-multi=","
                            placeholder=(tt!(lang, "components.Selector.searchUsers"));
                    }
                }
            }))
            (row(&ctx, Row::text("genre", m("genres")), html! {
                @if validated {
                    div class="max-h-48 overflow-y-auto rounded-md border border-gray-500 bg-gray-700 px-3 py-2" id="genre" role="group" aria-label=(mt("genres")) {
                        @for g in &genres {
                            @let gid = g["id"].as_i64().unwrap_or(0).to_string();
                            label class="flex items-center gap-2 py-1 text-sm font-normal text-white" {
                                input type="checkbox" name="genre" value=(gid) checked[chosen_genres.contains(&gid)];
                                span { (g["name"].as_str().unwrap_or("")) }
                            }
                        }
                    }
                } @else {
                    p id="genre" class="rounded-md border border-gray-500 bg-gray-700 px-3 py-2 text-sm text-gray-300" { (m("selectService")) }
                    @for g in &chosen_genres { input type="hidden" name="genre" value=(g); }
                }
            }))
            (row(&ctx, Row::text("language", m("languages")), html! { div class="form-input-field" { (language_picker) } }))
            (row(&ctx, Row::text("keywords", m("keywords")), html! {
                div class="form-input-field" {
                    div class="flex-1" {
                        input id="keywords" type="text" name="keywords" value=(text("keywords")) disabled[!validated] data-picker="/search/keyword" data-multi=","
                            placeholder=(tt!(lang, "components.Selector.searchKeywords"));
                    }
                }
            }))
            h2 class="mt-4 text-lg font-bold leading-8 text-gray-100" { (m("settings")) }
            p class="description" { (m("settingsDescription")) }
            (row(&ctx, Row::text("rootFolderRule", m("rootfolder")), html! {
                div class="form-input-field" {
                    select id="rootFolderRule" name="rootFolder" disabled[!validated] {
                        (option_list(answer["rootFolders"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), "path", "path", &text("rootFolder"), &mt("selectRootFolder")))
                    }
                }
            }))
            (row(&ctx, Row::text("profileIdRule", m("qualityprofile")), html! {
                div class="form-input-field" {
                    select id="profileIdRule" name="profileId" disabled[!validated] {
                        (option_list(answer["profiles"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), "id", "name", &text("profileId"), &mt("selectQualityProfile")))
                    }
                }
            }))
            (row(&ctx, Row::text("tags", m("tags")), tag_boxes(&ctx, "tags", answer["tags"].as_array().map(|a| a.as_slice()).unwrap_or(&[]), &chosen_tags, validated, &mt("selecttags"))))
        }
    };
    let title = if rule.is_some() {
        mt("editrule")
    } else {
        mt("createrule")
    };
    let dialog = Dialog {
        title: Some(title.clone()),
        subtitle: None,
        backdrop: None,
        action: ctx.path.clone(),
        body: body_markup,
        ok: Some(DialogButton {
            text: if rule.is_some() {
                tt!(lang, "i18n.save")
            } else {
                mt("create")
            },
            look: Look::Primary,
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
            href: Some(back(&ctx)),
            disabled: false,
        }),
        multipart: false,
    };
    let page_title = format!("{title} - {}", tt!(lang, "i18n.settings"));
    ctx.render(layout::page(
        &ctx,
        &page_title,
        widgets::dialog(&ctx, dialog),
    ))
}

// ---------------------------------------------------------------- Listenarr

const LISTENARR: &str = "/settings/services/listenarr";

/// Listenarr, which finds and downloads the audiobooks people request: one
/// server, kept with the other audiobook settings
async fn listenarr_section(ctx: &Ctx, add_class: &str) -> Markup {
    let lang = ctx.lang();
    let m = |k: &str| t!(lang, &format!("components.Settings.{k}"));
    let books = ctx.get("/settings/books").await.unwrap_or(Value::Null);
    let l = &books["listenarr"];
    let configured = l["url"].as_str().is_some_and(|u| !u.is_empty());
    html! {
        div class="mb-6 mt-10" {
            h2 class="heading" { (m("listenarrsettings")) }
            p class="description" { (m("listenarrDescription")) }
        }
        div class="section" {
            ul class="grid max-w-6xl grid-cols-1 gap-6 lg:grid-cols-2 xl:grid-cols-3" {
                @if configured {
                    (listenarr_card(ctx, l))
                } @else {
                    (add_tile(m("addlistenarr"), LISTENARR, false, add_class))
                }
            }
        }
    }
}

fn listenarr_card(ctx: &Ctx, l: &Value) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Settings";
    let name = "Listenarr";
    let internal = l["url"].as_str().unwrap_or("").to_string();
    let service = l["externalUrl"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| internal.clone());
    let folder = l["rootFolder"].as_str().unwrap_or("");
    let foot = "focus:ring-blue relative inline-flex w-0 flex-1 items-center justify-center border border-transparent py-4 text-sm font-medium leading-5 text-gray-200 transition duration-150 ease-in-out hover:text-white focus:z-10 focus:border-gray-500 focus:outline-none";
    html! {
        li class="col-span-1 rounded-lg bg-gray-800 shadow ring-1 ring-gray-500" {
            div class="flex w-full items-center justify-between space-x-6 p-6" {
                div class="flex-1 truncate" {
                    div class="mb-2 flex items-center space-x-2" {
                        h3 class="truncate font-medium leading-5 text-white" {
                            a href=(service) target="_blank" rel="noopener noreferrer" class="transition duration-300 hover:text-white hover:underline" { (name) }
                        }
                        @if l["enabled"] != true { (badges::badge(BadgeKind::Warning, None, "", t!(lang, &format!("{scope}.listenarrOff")))) }
                        @if internal.starts_with("https://") { (badges::badge(BadgeKind::Success, None, "", t!(lang, &format!("{scope}.ssl")))) }
                    }
                    p class="mt-1 truncate text-sm leading-5 text-gray-300" {
                        span class="mr-2 font-bold" { (t!(lang, &format!("{scope}.address"))) }
                        a href=(internal) target="_blank" rel="noopener noreferrer" class="transition duration-300 hover:text-white hover:underline" { (internal) }
                    }
                    p class="mt-1 truncate text-sm leading-5 text-gray-300" {
                        span class="mr-2 font-bold" { (t!(lang, "components.Settings.SettingsBooks.folder")) }
                        @if folder.is_empty() { (t!(lang, "components.Settings.SettingsBooks.listenarrdefault")) } @else { (folder) }
                    }
                }
                span class="opacity-50" aria-hidden="true" {
                    (icons::line(outline::BOOK_OPEN, "h-10 w-10 flex-shrink-0 text-gray-300"))
                }
            }
            div class="border-t border-gray-500" {
                div class="-mt-px flex" {
                    div class="flex w-0 flex-1 border-r border-gray-500" {
                        a href=(LISTENARR) class={ (foot) " -mr-px rounded-bl-lg" } {
                            (icons::line(outline::PENCIL, "mr-2 h-5 w-5")) span { (t!(lang, "i18n.edit")) span class="sr-only" { " " (name) } }
                        }
                    }
                    div class="-ml-px flex w-0 flex-1" {
                        a href={ (LISTENARR) "/delete" } class={ (foot) " rounded-br-lg" } {
                            (icons::line(outline::TRASH, "mr-2 h-5 w-5")) span { (t!(lang, "i18n.delete")) span class="sr-only" { " " (name) } }
                        }
                    }
                }
            }
        }
    }
}

pub async fn listenarr(ctx: Ctx) -> Response {
    listenarr_page(ctx, None).await
}

pub async fn listenarr_post(ctx: Ctx, body: String) -> Response {
    listenarr_page(ctx, Some(body)).await
}

/// The dialog that adds or changes Listenarr, as the Radarr and Sonarr ones
async fn listenarr_page(mut ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang_owned = ctx.lang().to_string();
    let lang = lang_owned.as_str();
    let scope = "components.Settings.SettingsBooks";
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let mt = |k: &str| tt!(lang, &format!("{scope}.{k}"));
    let mr = |k: &str| tt!(lang, &format!("components.Settings.RadarrModal.{k}"));
    let Some(books) = ctx.get("/settings/books").await else {
        return widgets::error_page(&ctx, 500);
    };
    let saved = books["listenarr"].clone();
    let is_new = saved["url"].as_str().is_none_or(str::is_empty);
    let sent = body.as_deref().map(Sent::parse);
    let op = sent
        .as_ref()
        .and_then(|s| s.get("op").map(str::to_string))
        .unwrap_or_default();
    let text = |field: &str, key: &str| -> String {
        match &sent {
            Some(s) => s.text(field),
            None => match &saved[key] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            },
        }
    };
    let url = text("url", "url");
    let api_key = text("apiKey", "apiKey");
    // What Listenarr offers, when it answers
    let can_test = !url.trim().is_empty() && !api_key.trim().is_empty();
    let (validated, answer) = if can_test && (!is_new || sent.is_some()) {
        let (code, answer) = ctx
            .api(
                "POST",
                "/settings/books/listenarr/test",
                Some(&json!({ "url": url, "apiKey": api_key })),
            )
            .await;
        (ok(code), answer)
    } else {
        (false, Value::Null)
    };
    let failure = || {
        answer["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| tt!(lang, "i18n.error"))
    };
    let mut errors: Vec<(&str, String)> = Vec::new();
    if let Some(s) = &sent {
        if op == "test" {
            ctx.flash = Some(super::Flash {
                appearance: if validated { "success" } else { "error" }.into(),
                message: if validated {
                    mt("listenarrworks")
                } else if can_test {
                    failure()
                } else {
                    tt!(lang, "components.Settings.listenarrNeedsAddress")
                },
                more: Vec::new(),
            });
        } else if op == "ok" {
            if url.trim().is_empty() {
                errors.push((
                    "url",
                    tt!(lang, "components.Settings.validationAddressRequired"),
                ));
            } else if !sp::valid_url(url.trim()) {
                errors.push(("url", mr("validationApplicationUrl")));
            }
            if api_key.trim().is_empty() {
                errors.push(("apiKey", mr("validationApiKeyRequired")));
            }
            let ext = s.text("externalUrl");
            if !sp::valid_url(ext.trim()) {
                errors.push(("externalUrl", mr("validationApplicationUrl")));
            }
            if errors.is_empty() && !validated {
                ctx.flash = Some(super::Flash {
                    appearance: "error".into(),
                    message: failure(),
                    more: Vec::new(),
                });
            } else if errors.is_empty() {
                let mut values = books.clone();
                let l = &mut values["listenarr"];
                l["enabled"] = json!(s.checked("enabled"));
                l["url"] = json!(url.trim());
                l["apiKey"] = json!(api_key.trim());
                l["externalUrl"] = json!(ext.trim());
                l["qualityProfileId"] = s
                    .text("qualityProfileId")
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .map(|n| json!(n))
                    .unwrap_or(Value::Null);
                l["rootFolder"] = json!(s.text("rootFolder"));
                l["searchNow"] = json!(s.checked("searchNow"));
                let (code, answer) = ctx.api("POST", "/settings/books", Some(&values)).await;
                if ok(code) {
                    let message = tt!(
                        lang,
                        "components.Settings.toastServerSaved",
                        name = "Listenarr"
                    );
                    return see_other(&back(&ctx), &[flash_cookies(&[("success", &message)])]);
                }
                ctx.flash = Some(super::Flash {
                    appearance: "error".into(),
                    message: answer["message"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| mt("notsaved")),
                    more: Vec::new(),
                });
            }
        }
    }
    let on = |field: &str, key: &str, default: bool| match &sent {
        Some(s) => s.checked(field),
        None if is_new => default,
        None => saved[key].as_bool().unwrap_or(default),
    };
    let err = |f: &str| errors.iter().find(|(k, _)| *k == f).map(|(_, m)| m.clone());
    let profile = text("qualityProfileId", "qualityProfileId");
    let folder = text("rootFolder", "rootFolder");
    let profiles = answer["qualityProfiles"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let folders = answer["rootFolders"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let focus_next = op == "test" && validated;
    // A list Listenarr has not filled yet is turned off, and keeps its value
    let list = |id: &str, options: Markup, focus: bool| {
        html! {
            div class="form-input-field" {
                select id=(id) name=(id) disabled[!validated] data-focus=[(focus && focus_next).then_some("")] { (options) }
            }
            @if !validated { input type="hidden" name=(id) value=(text(id, id)); }
        }
    };
    let hint = (!validated).then(|| m("tofindprofiles"));
    let body_markup = html! {
        div class="mb-6" {
            (row(&ctx, Row::check("enabled", m("enablelistenarr")), sp::checkbox("enabled", on("enabled", "enabled", true), None)))
            (row(&ctx, Row::text("url", m("address")).required().tip(m("listenarraddresstip")), forms::input(forms::Input { inputmode: Some("url"), error: err("url").as_deref(), ..forms::Input::new("url", &url) })))
            (row(&ctx, Row::text("apiKey", m("apikey")).required().tip(m("listenarrkeytip")), forms::sensitive(&ctx, "apiKey", "apiKey", &api_key, "off", err("apiKey").as_deref(), false)))
            (row(&ctx, Row::text("externalUrl", m("externaladdress")).tip(m("externaladdresstip")), forms::input(forms::Input { inputmode: Some("url"), error: err("externalUrl").as_deref(), ..forms::Input::new("externalUrl", &text("externalUrl", "externalUrl")) })))
            @if let Some(h) = &hint {
                p class="mb-4 text-sm text-gray-400" { (h) }
            }
            (row(&ctx, Row::text("qualityProfileId", m("qualityprofile")), list("qualityProfileId", html! {
                option value="" { (m("listenarrdefault")) }
                @for p in &profiles {
                    @let id = match &p["id"] { Value::String(s) => s.clone(), other => other.to_string() };
                    option value=(id) selected[id == profile] { (p["name"].as_str().unwrap_or("")) }
                }
            }, true)))
            (row(&ctx, Row::text("rootFolder", m("folder")), list("rootFolder", html! {
                option value="" { (m("listenarrdefault")) }
                @for f in &folders {
                    @let path = f["path"].as_str().unwrap_or("");
                    @let name = f["name"].as_str().unwrap_or(path);
                    option value=(path) selected[path == folder] { @if name == path { (path) } @else { (name) " (" (path) ")" } }
                }
            }, false)))
            (row(&ctx, Row::check("searchNow", m("searchnow")).tip(m("searchnowtip")), sp::checkbox("searchNow", on("searchNow", "searchNow", true), None)))
        }
    };
    let title = tt!(
        lang,
        if is_new {
            "components.Settings.addlistenarr"
        } else {
            "components.Settings.editlistenarr"
        }
    );
    let dialog = Dialog {
        title: Some(title.clone()),
        subtitle: None,
        backdrop: None,
        action: ctx.path.clone(),
        body: body_markup,
        ok: Some(DialogButton {
            text: if is_new {
                mr("add")
            } else {
                tt!(lang, "i18n.save")
            },
            look: Look::Primary,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: Some(DialogButton {
            text: tt!(lang, "i18n.test"),
            look: Look::Warning,
            op: Some("test"),
            href: None,
            disabled: false,
        }),
        tertiary: None,
        cancel: Some(DialogButton {
            text: tt!(lang, "i18n.cancel"),
            look: Look::Default,
            op: None,
            href: Some(back(&ctx)),
            disabled: false,
        }),
        multipart: false,
    };
    let page_title = format!("{title} - {}", tt!(lang, "i18n.settings"));
    ctx.render(layout::page(
        &ctx,
        &page_title,
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn listenarr_delete(ctx: Ctx) -> Response {
    listenarr_delete_page(ctx, None).await
}

pub async fn listenarr_delete_post(ctx: Ctx, body: String) -> Response {
    listenarr_delete_page(ctx, Some(body)).await
}

/// Removing Listenarr: audiobook requests stop until it is added again
async fn listenarr_delete_page(ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    if body.is_some() {
        let Some(mut values) = ctx.get("/settings/books").await else {
            return widgets::error_page(&ctx, 500);
        };
        let l = &mut values["listenarr"];
        l["enabled"] = json!(false);
        l["url"] = json!("");
        l["apiKey"] = json!("");
        l["externalUrl"] = json!("");
        l["qualityProfileId"] = Value::Null;
        l["rootFolder"] = json!("");
        let (code, _) = ctx.api("POST", "/settings/books", Some(&values)).await;
        let cookie = if ok(code) {
            let message = tt!(
                lang,
                "components.Settings.toastServerDeleted",
                name = "Listenarr"
            );
            flash_cookies(&[("success", &message)])
        } else {
            let message = tt!(
                lang,
                "components.Settings.SettingsMain.toastSettingsFailure"
            );
            flash_cookies(&[("error", &message)])
        };
        return see_other(&back(&ctx), &[cookie]);
    }
    let title = tt!(
        lang,
        "components.Settings.deleteServer",
        serverType = "Listenarr"
    );
    let dialog = Dialog {
        title: Some(title.clone()),
        subtitle: None,
        backdrop: None,
        action: ctx.path.clone(),
        body: html! {
            p { (t!(lang, "components.Settings.deleteserverconfirm")) }
            p class="mt-2" { (t!(lang, "components.Settings.listenarrDeleteNote")) }
        },
        ok: Some(DialogButton {
            text: tt!(lang, "i18n.delete"),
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
            href: Some(back(&ctx)),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(&ctx, &title, widgets::dialog(&ctx, dialog)))
}

#[cfg(test)]
mod tests {
    use super::natural;
    use std::cmp::Ordering;

    #[test]
    fn sorts_profiles_with_numbers_in_order() {
        assert_eq!(natural("HD-720p", "HD-1080p"), Ordering::Less);
        assert_eq!(natural("any", "Any"), Ordering::Equal);
        assert_eq!(natural("Ultra-HD", "HD"), Ordering::Greater);
    }
}
