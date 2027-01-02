//! The request dialogs (RequestModal: MovieRequestModal, TvRequestModal,
//! CollectionRequestModal, SearchByNameModal) with AdvancedRequester and
//! QuotaDisplay, each as a page of its own. A change of server or user sends
//! the dialog again so the choices that depend on them are filled in, as
//! Seerr does; seerr.js does that by itself, and without it there is a button.

use axum::extract::Path;
use axum::response::Response;
use maud::{Markup, html};
use serde_json::{Map, Value, json};

use super::badges::{self, BadgeKind};
use super::cards::status;
use super::discover::request_status;
use super::widgets::{self, Dialog, DialogButton, Look};
use super::{Ctx, flash_cookie, form_urlencoded_pairs, layout, safe_next, see_other};
use crate::icons::{self, solid};
use crate::permissions::{self, Permission};
use crate::{t, tt};

const ANIME_KEYWORD_ID: i64 = 210024;

/// What a dialog was opened with, and what its form sent
pub struct Req<'a> {
    ctx: &'a Ctx,
    kind: &'static str,
    id: String,
    is4k: bool,
    edit: Option<i64>,
    back: String,
    form: Vec<(String, String)>,
    posted: bool,
}

impl Req<'_> {
    fn field(&self, k: &str) -> Option<&str> {
        self.form
            .iter()
            .find(|(fk, _)| fk == k)
            .map(|(_, v)| v.as_str())
    }
    fn all(&self, k: &str) -> Vec<&str> {
        self.form
            .iter()
            .filter(|(fk, _)| fk == k)
            .map(|(_, v)| v.as_str())
            .collect()
    }
    fn op(&self) -> &str {
        self.field("op").unwrap_or("")
    }
    fn action(&self) -> String {
        let mut q = Vec::new();
        if self.is4k {
            q.push("is4k=1".to_string());
        }
        if let Some(e) = self.edit {
            q.push(format!("edit={e}"));
        }
        q.push(format!("back={}", urlencoding::encode(&self.back)));
        format!("/{}/{}/request?{}", self.kind, self.id, q.join("&"))
    }
    fn has(&self, list: &[Permission]) -> bool {
        self.ctx
            .viewer
            .user
            .as_ref()
            .is_some_and(|u| u.has_any(list))
    }
    fn me(&self) -> i64 {
        self.ctx.viewer.user.as_ref().map(|u| u.id).unwrap_or(0)
    }
    /// Back to the page the dialog came from, with a toast
    fn done(&self, appearance: &str, message: &str) -> Response {
        see_other(&self.back, &toast(appearance, message))
    }
    /// Back to the dialog, with a toast
    fn again(&self, appearance: &str, message: &str) -> Response {
        see_other(&self.action(), &toast(appearance, message))
    }
}

fn toast(appearance: &str, message: &str) -> Vec<String> {
    if message.is_empty() {
        Vec::new()
    } else {
        vec![flash_cookie(appearance, message)]
    }
}

fn new_req<'a>(ctx: &'a Ctx, kind: &'static str, id: String, body: Option<String>) -> Req<'a> {
    let default_back = format!("/{kind}/{id}");
    let back = ctx
        .query_param("back")
        .map(|b| safe_next(Some(&b)))
        .filter(|b| b != "/")
        .unwrap_or(default_back);
    let form = body
        .as_deref()
        .map(form_urlencoded_pairs)
        .unwrap_or_default();
    Req {
        ctx,
        kind,
        is4k: ctx.query_param("is4k").as_deref() == Some("1"),
        edit: ctx.query_param("edit").and_then(|e| e.parse().ok()),
        back,
        posted: body.is_some(),
        form,
        id,
    }
}

/// formatBytes
fn format_bytes(bytes: f64) -> String {
    if bytes == 0.0 {
        return "0 Bytes".into();
    }
    let sizes = ["Bytes", "KB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"];
    let i = (bytes.ln() / 1024f64.ln()).floor().clamp(0.0, 8.0) as usize;
    let v = bytes / 1024f64.powi(i as i32);
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} {}", sizes[i])
}

/// The choices an edited request starts with (defaultOverrides). None is
/// JavaScript's null: the server's default is used.
#[derive(Default)]
struct Defaults {
    server: Option<i64>,
    profile: Option<i64>,
    folder: Option<String>,
    language: Option<i64>,
    tags: Option<Vec<i64>>,
}

impl Defaults {
    fn from_request(r: &Value) -> Defaults {
        Defaults {
            server: r["serverId"].as_i64(),
            profile: r["profileId"].as_i64(),
            folder: r["rootFolder"].as_str().map(str::to_string),
            language: r["languageProfileId"].as_i64(),
            tags: r["tags"]
                .as_array()
                .map(|t| t.iter().filter_map(Value::as_i64).collect()),
        }
    }
}

/// AdvancedRequester's state
struct Adv {
    kind: &'static str,
    servers: Vec<Value>,
    server: Option<i64>,
    data: Option<Value>,
    profile: Option<i64>,
    folder: Option<String>,
    language: Option<i64>,
    tags: Vec<i64>,
    users: Vec<Value>,
    user: Option<Value>,
    ignore_visible: bool,
    ignore: bool,
    is_anime: bool,
    user_changed: bool,
}

impl Adv {
    /// RequestOverrides, as the request's body has them
    fn body(&self, out: &mut Map<String, Value>, with_language: bool) {
        if self.server.is_none() && self.user.is_none() {
            return;
        }
        if let Some(s) = self.server {
            out.insert("serverId".into(), json!(s));
        }
        if let Some(p) = self.profile {
            out.insert("profileId".into(), json!(p));
        }
        if let Some(f) = self.folder.as_ref().filter(|f| !f.is_empty()) {
            out.insert("rootFolder".into(), json!(f));
        }
        if with_language && let Some(l) = self.language {
            out.insert("languageProfileId".into(), json!(l));
        }
        if let Some(u) = &self.user {
            out.insert("userId".into(), u["id"].clone());
        }
        out.insert("tags".into(), json!(self.tags));
    }
    fn user_id(&self) -> Option<i64> {
        self.user.as_ref().and_then(|u| u["id"].as_i64())
    }
}

struct AdvIn<'a> {
    kind: &'static str,
    tmdb_id: Option<i64>,
    is_anime: bool,
    defaults: Option<Defaults>,
    request_user: Option<&'a Value>,
    request_id: Option<i64>,
}

async fn advanced(r: &Req<'_>, a: AdvIn<'_>) -> Option<Adv> {
    if !r.has(&[Permission::RequestAdvanced, Permission::ManageRequests]) {
        return None;
    }
    let ctx = r.ctx;
    let service = if a.kind == "movie" {
        "radarr"
    } else {
        "sonarr"
    };
    let list: Vec<Value> = ctx
        .get(&format!("/service/{service}"))
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let posted_server = r.field("server").and_then(|s| s.parse::<i64>().ok());
    let prev_server = r.field("prevServer").and_then(|s| s.parse::<i64>().ok());
    let defaults = a.defaults.unwrap_or_default();
    let has_defaults = a.request_user.is_some() || r.edit.is_some();
    let default_server = list
        .iter()
        .find(|s| s["isDefault"] == true && s["is4k"].as_bool() == Some(r.is4k))
        .or_else(|| list.first())
        .and_then(|s| s["id"].as_i64());
    let server = posted_server
        .or(if has_defaults { defaults.server } else { None })
        .or(default_server);
    let fresh = !r.posted || prev_server != server;
    let data = match server {
        Some(s) => ctx.get(&format!("/service/{service}/{s}")).await,
        None => None,
    };
    // Who may be chosen to request as
    let me = r.me();
    let users: Vec<Value> = if r.has(&[Permission::ManageRequests, Permission::ManageUsers]) {
        let wanted = if r.is4k {
            [
                Permission::Request4k,
                if a.kind == "movie" {
                    Permission::Request4kMovie
                } else {
                    Permission::Request4kTv
                },
            ]
        } else {
            [
                Permission::Request,
                if a.kind == "movie" {
                    Permission::RequestMovie
                } else {
                    Permission::RequestTv
                },
            ]
        };
        ctx.get("/user?take=1000&sort=displayname")
            .await
            .and_then(|v| v["results"].as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter(|u| {
                permissions::has(
                    &wanted,
                    u["permissions"].as_i64().unwrap_or(0),
                    permissions::Check::Or,
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let posted_user = r.field("userId").and_then(|s| s.parse::<i64>().ok());
    let user = match posted_user {
        Some(id) => users.iter().find(|u| u["id"] == id).cloned(),
        None => match a.request_user {
            Some(u) => Some(u.clone()),
            None => users.iter().find(|u| u["id"] == me).cloned(),
        },
    };
    let prev_user = r.field("prevUser").and_then(|s| s.parse::<i64>().ok());
    let user_changed = r.posted && prev_user != user.as_ref().and_then(|u| u["id"].as_i64());
    let mut adv = Adv {
        kind: a.kind,
        servers: list
            .iter()
            .filter(|s| s["is4k"].as_bool() == Some(r.is4k))
            .cloned()
            .collect(),
        server,
        data: data.clone(),
        profile: None,
        folder: None,
        language: None,
        tags: Vec::new(),
        users,
        user,
        ignore_visible: false,
        ignore: false,
        is_anime: a.is_anime,
        user_changed,
    };
    if fresh {
        // What the server sets up, unless the edited request chose otherwise
        if has_defaults {
            adv.profile = defaults.profile;
            adv.folder = defaults.folder.clone();
            adv.language = defaults.language;
            adv.tags = defaults.tags.clone().unwrap_or_default();
        }
        if let Some(d) = &data {
            let sv = &d["server"];
            let pick = |anime_key: &str, key: &str| {
                if a.is_anime
                    && !sv[anime_key].is_null()
                    && sv[anime_key] != 0
                    && sv[anime_key] != ""
                {
                    sv[anime_key].clone()
                } else {
                    sv[key].clone()
                }
            };
            let default_profile = d["profiles"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|p| p["id"] == pick("activeAnimeProfileId", "activeProfileId"))
                .and_then(|p| p["id"].as_i64());
            let default_folder = d["rootFolders"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["path"] == pick("activeAnimeDirectory", "activeDirectory"))
                .and_then(|f| f["path"].as_str().map(str::to_string));
            let default_language = d["languageProfiles"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|l| {
                    l["id"] == pick("activeAnimeLanguageProfileId", "activeLanguageProfileId")
                })
                .and_then(|l| l["id"].as_i64());
            let default_tags: Option<Vec<i64>> = sv[if a.is_anime {
                "activeAnimeTags"
            } else {
                "activeTags"
            }]
            .as_array()
            .map(|t| t.iter().filter_map(Value::as_i64).collect());
            let apply = has_defaults
                && ((defaults.server.is_none() && sv["isDefault"] == true)
                    || defaults.server == sv["id"].as_i64());
            if default_profile.is_some() && (!apply || defaults.profile.is_none()) {
                adv.profile = default_profile;
            }
            if default_folder.is_some()
                && (!apply || defaults.folder.as_deref().unwrap_or("").is_empty())
            {
                adv.folder = default_folder;
            }
            if default_language.is_some() && (!apply || defaults.language.is_none()) {
                adv.language = default_language;
            }
            if let Some(t) = default_tags
                && (!apply || defaults.tags.is_none())
            {
                adv.tags = t;
            }
        }
    } else {
        adv.profile = r.field("profile").and_then(|s| s.parse().ok());
        adv.folder = r
            .field("folder")
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        adv.language = r.field("language").and_then(|s| s.parse().ok());
        adv.tags = r
            .all("tags")
            .iter()
            .filter_map(|t| t.parse().ok())
            .collect();
    }
    // The override rules, when the server or the user is new
    if let (Some(tmdb), Some(d)) = (a.tmdb_id, &data)
        && d["server"]["id"].as_i64() == server
        && (fresh || user_changed)
    {
        let mut body = json!({
            "mediaType": a.kind,
            "is4k": r.is4k,
            "requestUser": adv.user_id().or(a.request_user.and_then(|u| u["id"].as_i64())).unwrap_or(me),
            "tmdbId": tmdb,
            "serviceId": server,
        });
        if !adv.tags.is_empty() {
            body["tags"] = json!(adv.tags);
        }
        if let Some(id) = a.request_id {
            body["requestId"] = json!(id);
        }
        if let (200..=299, o) = ctx
            .api("POST", "/overrideRule/advancedRequest", Some(&body))
            .await
        {
            if defaults.folder.as_deref().unwrap_or("").is_empty()
                && let Some(f) = o["rootFolder"].as_str().filter(|f| !f.is_empty())
            {
                adv.folder = Some(f.to_string());
            }
            if defaults.profile.unwrap_or(0) == 0
                && let Some(p) = o["profileId"].as_i64().filter(|p| *p != 0)
            {
                adv.profile = Some(p);
            }
            if defaults.tags.is_none()
                && let Some(t) = o["tags"].as_array()
            {
                adv.tags = t.iter().filter_map(Value::as_i64).collect();
            }
        }
    }
    Some(adv)
}

/// The quota of the person the request is for
async fn quota(r: &Req<'_>, adv: &Option<Adv>) -> Value {
    let me = r.me();
    let target = adv.as_ref().and_then(Adv::user_id);
    let allowed = target.is_none_or(|t| t == me) || r.has(&[Permission::ManageUsers]);
    if !allowed {
        return Value::Null;
    }
    r.ctx
        .get(&format!("/user/{}/quota", target.unwrap_or(me)))
        .await
        .unwrap_or(Value::Null)
}

fn finish_quota(r: &Req<'_>, adv: &mut Option<Adv>, quota: &Value) {
    if let Some(a) = adv {
        let limit = quota[if a.kind == "movie" { "movie" } else { "tv" }]["limit"]
            .as_i64()
            .unwrap_or(0);
        a.ignore_visible = r.has(&[Permission::ManageRequests]) && limit > 0;
        a.ignore = a.ignore_visible && !a.user_changed && r.field("ignoreQuota") == Some("1");
    }
}

/// A SlideCheckbox that is a real checkbox
pub fn slide_checkbox(
    name: &str,
    value: &str,
    checked: bool,
    disabled: bool,
    label: &str,
) -> Markup {
    html! {
        label class={ "relative inline-flex h-5 w-10 flex-shrink-0 cursor-pointer items-center justify-center pt-2 " (if disabled { "opacity-50" } else { "" }) } {
            input type="checkbox" name=(name) value=(value) class="peer sr-only" checked[checked] disabled[disabled] aria-label=(label);
            span aria-hidden="true" class="absolute mx-auto h-4 w-9 rounded-full bg-gray-700 transition-colors duration-200 ease-in-out peer-checked:bg-indigo-500" {}
            span aria-hidden="true" class="absolute left-0 inline-block h-5 w-5 translate-x-0 rounded-full border border-gray-200 bg-white shadow transition-transform duration-200 ease-in-out peer-checked:translate-x-5 peer-focus-visible:ring peer-focus-visible:ring-indigo-500" {}
        }
    }
}

fn advanced_markup(ctx: &Ctx, adv: &Option<Adv>) -> Markup {
    let lang = ctx.lang();
    let Some(a) = adv else {
        return html! {};
    };
    let scope = "components.RequestModal.AdvancedRequester";
    let d = a.data.as_ref();
    let count = |k: &str| {
        d.and_then(|d| d[k].as_array())
            .map(|l| l.len())
            .unwrap_or(0)
    };
    let has_tags = count("tags") > 0;
    let hidden = (a.server.is_none()
        || (a.servers.len() < 2
            && d.is_none_or(|_| {
                count("profiles") < 2
                    && count("rootFolders") < 2
                    && count("languageProfiles") < 2
                    && !has_tags
            })))
        && (a.user.is_none() || a.users.len() < 2);
    let sv = d.map(|d| d["server"].clone()).unwrap_or(Value::Null);
    let default_of = |key: &str, anime: &str, v: &Value| {
        let k = if a.is_anime { anime } else { key };
        sv[k] == *v
    };
    let named = |name: String, is_default: bool| {
        if is_default {
            tt!(lang, &format!("{scope}.default"), name = name)
        } else {
            name
        }
    };
    let keep = html! {
        @if let Some(s) = a.server { input type="hidden" name="prevServer" value=(s); }
        @if let Some(u) = a.user_id() { input type="hidden" name="prevUser" value=(u); }
    };
    if hidden {
        return html! {
            (keep)
            @if let Some(s) = a.server { input type="hidden" name="server" value=(s); }
            @if let Some(p) = a.profile { input type="hidden" name="profile" value=(p); }
            @if let Some(f) = &a.folder { input type="hidden" name="folder" value=(f); }
            @if let Some(l) = a.language { input type="hidden" name="language" value=(l); }
            @for t in &a.tags { input type="hidden" name="tags" value=(t); }
            @if let Some(u) = a.user_id() { input type="hidden" name="userId" value=(u); }
        };
    }
    let mut profiles: Vec<Value> = d
        .and_then(|d| d["profiles"].as_array().cloned())
        .unwrap_or_default();
    profiles.sort_by_key(|p| p["name"].as_str().unwrap_or("").to_lowercase());
    let field = "mb-3 w-full flex-shrink-0 flex-grow last:pr-0 md:w-1/4 md:pr-4";
    html! {
        (keep)
        div class="mb-2 mt-4 flex items-center text-lg font-semibold" { (t!(lang, &format!("{scope}.advancedoptions"))) }
        div class="rounded-md" {
            @if let Some(server) = a.server {
                div class="flex flex-col md:flex-row" {
                    @if a.servers.len() > 1 {
                        div class=(field) {
                            label for="server" { (t!(lang, &format!("{scope}.destinationserver"))) }
                            select id="server" name="server" class="border-gray-700 bg-gray-800" data-dialog-refresh {
                                @for s in &a.servers {
                                    option value=(s["id"]) selected[s["id"] == server] {
                                        (named(s["name"].as_str().unwrap_or("").to_string(), s["isDefault"] == true))
                                    }
                                }
                            }
                        }
                    } @else {
                        input type="hidden" name="server" value=(server);
                    }
                    @if count("profiles") > 1 || d.is_none() {
                        div class=(field) {
                            label for="profile" { (t!(lang, &format!("{scope}.qualityprofile"))) }
                            select id="profile" name="profile" class="border-gray-700 bg-gray-800" disabled[d.is_none()] {
                                @for p in &profiles {
                                    option value=(p["id"]) selected[p["id"].as_i64() == a.profile] {
                                        (named(p["name"].as_str().unwrap_or("").to_string(), default_of("activeProfileId", "activeAnimeProfileId", &p["id"])))
                                    }
                                }
                            }
                        }
                    } @else if let Some(p) = a.profile {
                        input type="hidden" name="profile" value=(p);
                    }
                    @if count("rootFolders") > 1 || d.is_none() {
                        div class=(field) {
                            label for="folder" { (t!(lang, &format!("{scope}.rootfolder"))) }
                            select id="folder" name="folder" class="border-gray-700 bg-gray-800" disabled[d.is_none()] {
                                @for f in d.and_then(|d| d["rootFolders"].as_array()).into_iter().flatten() {
                                    @let path = f["path"].as_str().unwrap_or("");
                                    @let text = tt!(lang, &format!("{scope}.folder"), path = path, space = format_bytes(f["freeSpace"].as_f64().unwrap_or(0.0)));
                                    option value=(path) selected[a.folder.as_deref() == Some(path)] {
                                        (named(text, default_of("activeDirectory", "activeAnimeDirectory", &f["path"])))
                                    }
                                }
                            }
                        }
                    } @else if let Some(f) = &a.folder {
                        input type="hidden" name="folder" value=(f);
                    }
                    @if a.kind == "tv" && (count("languageProfiles") > 1 || d.is_none()) {
                        div class=(field) {
                            label for="language" { (t!(lang, &format!("{scope}.languageprofile"))) }
                            select id="language" name="language" class="border-gray-700 bg-gray-800" disabled[d.is_none()] {
                                @for l in d.and_then(|d| d["languageProfiles"].as_array()).into_iter().flatten() {
                                    option value=(l["id"]) selected[l["id"].as_i64() == a.language] {
                                        (named(l["name"].as_str().unwrap_or("").to_string(), default_of("activeLanguageProfileId", "activeAnimeLanguageProfileId", &l["id"])))
                                    }
                                }
                            }
                        }
                    } @else if let Some(l) = a.language {
                        input type="hidden" name="language" value=(l);
                    }
                }
            }
            @if a.server.is_some() {
                @if has_tags || d.is_none() {
                    fieldset class="mb-2" {
                        legend class="mb-1 block text-sm font-medium" { (t!(lang, &format!("{scope}.tags"))) }
                        div class="flex flex-wrap gap-2" {
                            @for tag in d.and_then(|d| d["tags"].as_array()).into_iter().flatten() {
                                @let id = tag["id"].as_i64().unwrap_or(0);
                                label class="inline-flex cursor-pointer items-center rounded-full border border-gray-600 bg-gray-800 px-3 py-1 text-sm text-gray-200 has-[:checked]:border-indigo-500 has-[:checked]:bg-indigo-600" {
                                    input type="checkbox" name="tags" value=(id) checked[a.tags.contains(&id)] class="mr-2 rounded border-gray-500 bg-gray-700 text-indigo-600";
                                    (tag["label"].as_str().unwrap_or(""))
                                }
                            }
                        }
                    }
                } @else {
                    @for t in &a.tags { input type="hidden" name="tags" value=(t); }
                }
            }
            @if a.ignore_visible {
                div class="mb-2" {
                    span class="group-label" { (t!(lang, &format!("{scope}.ignoreQuotaTitle"))) }
                    div class="flex items-center justify-between" {
                        p class="text-sm text-gray-400" { (t!(lang, &format!("{scope}.ignoreQuotaDescription"))) }
                        (slide_checkbox("ignoreQuota", "1", a.ignore, false, &tt!(lang, &format!("{scope}.ignoreQuotaTitle"))))
                    }
                }
            }
            @if a.user.is_some() && a.users.len() > 1 {
                div class="space-y-1" {
                    label for="userId" class="block" { (t!(lang, &format!("{scope}.requestas"))) }
                    select id="userId" name="userId" class="w-full border-gray-700 bg-gray-800" data-dialog-refresh {
                        @for u in &a.users {
                            @let name = u["displayName"].as_str().unwrap_or("");
                            @let email = u["email"].as_str().unwrap_or("");
                            option value=(u["id"]) selected[Some(&u["id"]) == a.user.as_ref().map(|s| &s["id"])] {
                                (name)
                                @if name.to_lowercase() != email { " (" (email) ")" }
                            }
                        }
                    }
                }
            } @else if let Some(u) = a.user_id() {
                input type="hidden" name="userId" value=(u);
            }
            noscript {
                button type="submit" name="op" value="refresh" class=(widgets::button_class(Look::Default, widgets::Size::Sm, "mt-2")) {
                    (t!(lang, "rust.dialog.update"))
                }
            }
            @if a.is_anime {
                div class="mt-4 italic" { (t!(lang, &format!("{scope}.animenote"))) }
            }
        }
    }
}

/// ProgressCircle
pub fn progress_circle_pub(progress: i64, class: &str) -> Markup {
    progress_circle(progress, class)
}

fn progress_circle(progress: i64, class: &str) -> Markup {
    let mut color = "text-green-500";
    let mut empty = "text-gray-300";
    if progress <= 50 {
        color = "text-yellow-500";
    }
    if progress <= 10 {
        color = "text-red-500";
    }
    if progress == 0 {
        empty = "text-red-600";
    }
    let c = 10.0 * 2.0 * std::f64::consts::PI;
    let offset = c - (progress as f64 / 100.0) * c;
    html! {
        svg class={ (class) " " (color) } viewBox="0 0 24 24" aria-hidden="true" {
            circle class={ (empty) " opacity-30" } stroke="currentColor" stroke-width="3" fill="transparent" r="10" cx="12" cy="12" {}
            circle style={ "transform: rotate(-90deg); transform-origin: 50% 50%; stroke-dasharray: " (c) " " (c) "; stroke-dashoffset: " (offset) }
                stroke="currentColor" stroke-width="3" fill="transparent" r="10" cx="12" cy="12" {}
        }
    }
}

/// QuotaDisplay: the summary opens to the details
fn quota_display(
    ctx: &Ctx,
    kind: &str,
    q: &Value,
    user_override: Option<i64>,
    remaining: Option<i64>,
    over_limit: Option<i64>,
) -> Markup {
    let lang = ctx.lang();
    let scope = "components.RequestModal.QuotaDisplay";
    let left = remaining.or(q["remaining"].as_i64()).unwrap_or(0);
    let limit = q["limit"].as_i64().unwrap_or(1).max(1);
    let pct = ((left as f64 / limit as f64) * 100.0).round() as i64;
    let red = left <= 0 || q["restricted"] == true;
    let type_name = tt!(
        lang,
        &format!(
            "{scope}.{}",
            if kind == "movie" { "movie" } else { "season" }
        )
    );
    html! {
        details class="group my-4 flex flex-col rounded-md border border-gray-700 p-4 backdrop-blur" {
            summary class="flex cursor-pointer list-none items-center" {
                (progress_circle(pct.clamp(0, 100), "h-8 w-8"))
                div class={ "flex items-end " (if red { "text-red-500" } else { "" }) } {
                    div class="ml-2 text-lg" {
                        @if over_limit.is_some() {
                            (t!(lang, &format!("{scope}.notenoughseasonrequests")))
                        } @else {
                            (crate::i18n::html(lang, &format!("{scope}.requestsremaining"), &[("remaining", left.into()), ("type", type_name.as_str().into())]))
                        }
                    }
                }
                div class="flex flex-1 justify-end" {
                    span class="group-open:hidden" { (icons::solid(solid::CHEVRON_DOWN, "h-6 w-6")) }
                    span class="hidden group-open:inline" { (icons::solid(solid::CHEVRON_UP, "h-6 w-6")) }
                }
            }
            div class="mt-4" {
                @if let Some(n) = over_limit {
                    div class="mb-2" {
                        (t!(lang, &format!("{scope}.{}", if user_override.is_some() { "requiredquotaUser" } else { "requiredquota" }), seasons = n))
                    }
                }
                div {
                    (crate::i18n::html(lang, &format!("{scope}.{}", if user_override.is_some() { "allowedRequestsUser" } else { "allowedRequests" }), &[
                        ("limit", q["limit"].as_i64().unwrap_or(0).into()),
                        ("days", q["days"].as_i64().unwrap_or(0).into()),
                        ("type", tt!(lang, &format!("{scope}.{}", if kind == "movie" { "movielimit" } else { "seasonlimit" }), limit = q["limit"].as_i64().unwrap_or(0)).into()),
                    ]))
                }
                div class="mt-2" {
                    (t!(lang, &format!("{scope}.{}", if user_override.is_some() { "quotaLinkUser" } else { "quotaLink" }),
                        ProfileLink = maud::PreEscaped(format!("<a href=\"{}\" class=\"text-white transition duration-300 hover:underline\">", match user_override { Some(u) => format!("/users/{u}"), None => "/profile".into() }))))
                }
            }
        }
    }
}

fn info_alert(lang: &str) -> Markup {
    html! {
        div class="mt-6" {
            (widgets::alert("info", Some(t!(lang, "components.RequestModal.requestadmin")), None))
        }
    }
}

fn backdrop(ctx: &Ctx, data: &Value) -> Option<String> {
    Some(ctx.tmdb_image(
        "w1920_and_h800_multi_faces/",
        data["backdropPath"].as_str().unwrap_or("undefined"),
    ))
}

fn show(ctx: &Ctx, title: &str, dialog: Markup) -> Response {
    ctx.render(layout::page(ctx, title, dialog))
}

fn cancel_button<'a>(lang: &str, href: String, key: &str) -> Option<DialogButton<'a>> {
    Some(DialogButton {
        text: tt!(lang, key),
        look: Look::Default,
        op: None,
        href: Some(href),
        disabled: false,
    })
}

fn submit_button<'a>(
    text: String,
    look: Look,
    op: &'a str,
    disabled: bool,
) -> Option<DialogButton<'a>> {
    Some(DialogButton {
        text,
        look,
        op: Some(op),
        href: None,
        disabled,
    })
}

async fn find_request(r: &Req<'_>) -> Option<Value> {
    let id = r.edit?;
    match r.ctx.api("GET", &format!("/request/{id}"), None).await {
        (200, v) if v.is_object() => Some(v),
        _ => None,
    }
}

async fn guard_and<F>(ctx: &Ctx, f: F) -> Response
where
    F: std::future::Future<Output = Response>,
{
    if let Err(r) = ctx.guard() {
        return r;
    }
    f.await
}

// ---------------------------------------------------------------- movies

async fn movie_dialog(r: Req<'_>) -> Response {
    let ctx = r.ctx;
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/movie/{}", r.id), None).await;
    if code != 200 {
        return widgets::error_page(ctx, 404);
    }
    let title = data["title"].as_str().unwrap_or("").to_string();
    let tmdb_id = data["id"].as_i64();
    let edit = find_request(&r).await;
    let scope = "components.RequestModal";
    let mut adv = advanced(
        &r,
        AdvIn {
            kind: "movie",
            tmdb_id,
            is_anime: false,
            defaults: edit.as_ref().map(Defaults::from_request),
            request_user: edit.as_ref().map(|e| &e["requestedBy"]),
            request_id: edit.as_ref().and_then(|e| e["id"].as_i64()),
        },
    )
    .await;
    let quota = quota(&r, &adv).await;
    finish_quota(&r, &mut adv, &quota);
    let strong = |key: &str| t!(lang, key, title = title.as_str()).into_string();

    // What the buttons do
    if r.posted && r.op() != "refresh" {
        let mut body = Map::new();
        if let Some(e) = &edit {
            let id = e["id"].as_i64().unwrap_or(0);
            let manage = r.has(&[Permission::ManageRequests]);
            let advanced_user = r.has(&[Permission::RequestAdvanced]);
            let cancel = r.op() == "secondary" || (r.op() == "ok" && !manage && !advanced_user);
            if cancel {
                return match ctx.api("DELETE", &format!("/request/{id}"), None).await.0 {
                    204 => r.done("success", &strong(&format!("{scope}.requestCancel"))),
                    _ => r.again("error", ""),
                };
            }
            body.insert("mediaType".into(), json!("movie"));
            if let Some(a) = &adv {
                body.insert("serverId".into(), json!(a.server));
                body.insert("profileId".into(), json!(a.profile));
                body.insert("rootFolder".into(), json!(a.folder));
                body.insert("userId".into(), json!(a.user_id()));
                body.insert("tags".into(), json!(a.tags));
            }
            let body = Value::Object(body.into_iter().filter(|(_, v)| !v.is_null()).collect());
            let ok = (200..300).contains(
                &ctx.api("PUT", &format!("/request/{id}"), Some(&body))
                    .await
                    .0,
            ) && (!manage
                || (200..300).contains(
                    &ctx.api("POST", &format!("/request/{id}/approve"), None)
                        .await
                        .0,
                ));
            return if ok {
                r.done(
                    "success",
                    &strong(&format!(
                        "{scope}.{}",
                        if manage {
                            "requestApproved"
                        } else {
                            "requestedited"
                        }
                    )),
                )
            } else {
                r.again("error", &tt!(lang, &format!("{scope}.errorediting")))
            };
        }
        body.insert("mediaId".into(), json!(tmdb_id));
        body.insert("mediaType".into(), json!("movie"));
        body.insert("is4k".into(), json!(r.is4k));
        if let Some(a) = &adv {
            if a.ignore {
                body.insert("ignoreQuota".into(), json!(true));
            }
            a.body(&mut body, false);
        }
        return match ctx
            .api("POST", "/request", Some(&Value::Object(body)))
            .await
        {
            (200..=299, v) if !v.is_null() => {
                r.done("success", &strong(&format!("{scope}.requestSuccess")))
            }
            _ => r.again("error", &tt!(lang, &format!("{scope}.requesterror"))),
        };
    }

    let manage = r.has(&[Permission::ManageRequests]);
    let advanced_user = r.has(&[Permission::RequestAdvanced]);
    let dialog = if let Some(e) = &edit {
        let owner = e["requestedBy"]["id"].as_i64() == Some(r.me());
        let (ok_text, ok_look) = if manage {
            (tt!(lang, &format!("{scope}.approve")), Look::Success)
        } else if advanced_user {
            (tt!(lang, &format!("{scope}.edit")), Look::Primary)
        } else {
            (tt!(lang, &format!("{scope}.cancel")), Look::Danger)
        };
        Dialog {
            title: Some(tt!(
                lang,
                &format!(
                    "{scope}.{}",
                    if r.is4k {
                        "pending4krequest"
                    } else {
                        "pendingrequest"
                    }
                )
            )),
            subtitle: Some(title.clone()),
            backdrop: backdrop(ctx, &data),
            action: r.action(),
            body: html! {
                @if owner { (t!(lang, &format!("{scope}.pendingapproval"))) }
                @else { (t!(lang, &format!("{scope}.requestfrom"), username = e["requestedBy"]["displayName"].as_str().unwrap_or(""))) }
                (advanced_markup(ctx, &adv))
            },
            ok: submit_button(ok_text, ok_look, "ok", false),
            secondary: (owner && (manage || advanced_user)).then(|| DialogButton {
                text: tt!(lang, &format!("{scope}.cancel")),
                look: Look::Danger,
                op: Some("secondary"),
                href: None,
                disabled: false,
            }),
            tertiary: None,
            cancel: cancel_button(lang, r.back.clone(), "i18n.close"),
            multipart: false,
        }
    } else {
        let auto = r.has(&[
            Permission::ManageRequests,
            if r.is4k {
                Permission::AutoApprove4k
            } else {
                Permission::AutoApprove
            },
            if r.is4k {
                Permission::AutoApprove4kMovie
            } else {
                Permission::AutoApproveMovie
            },
        ]);
        let restricted = quota["movie"]["restricted"] == true;
        let override_user = adv.as_ref().and_then(Adv::user_id).filter(|u| *u != r.me());
        Dialog {
            title: Some(tt!(
                lang,
                &format!(
                    "{scope}.{}",
                    if r.is4k {
                        "requestmovie4ktitle"
                    } else {
                        "requestmovietitle"
                    }
                )
            )),
            subtitle: Some(title.clone()),
            backdrop: backdrop(ctx, &data),
            action: r.action(),
            body: html! {
                @if auto && !restricted { (info_alert(lang)) }
                @if quota["movie"]["limit"].as_i64().unwrap_or(0) > 0 {
                    (quota_display(ctx, "movie", &quota["movie"], override_user, None, None))
                }
                (advanced_markup(ctx, &adv))
            },
            ok: submit_button(
                tt!(
                    lang,
                    if r.is4k {
                        "i18n.request4k"
                    } else {
                        "i18n.request"
                    }
                ),
                Look::Primary,
                "ok",
                restricted && !adv.as_ref().is_some_and(|a| a.ignore),
            ),
            secondary: None,
            tertiary: None,
            cancel: cancel_button(lang, r.back.clone(), "i18n.cancel"),
            multipart: false,
        }
    };
    show(ctx, &title, widgets::dialog(ctx, dialog))
}

pub async fn movie_get(ctx: Ctx, Path(id): Path<String>) -> Response {
    guard_and(&ctx, movie_dialog(new_req(&ctx, "movie", id, None))).await
}

pub async fn movie_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    guard_and(&ctx, movie_dialog(new_req(&ctx, "movie", id, Some(body)))).await
}

// ---------------------------------------------------------------- series

fn all_seasons(ctx: &Ctx, data: &Value) -> Vec<i64> {
    let specials = ctx.app.settings.bool("/main/enableSpecialEpisodes");
    data["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            s["episodeCount"] != 0 && (specials || s["seasonNumber"].as_i64().unwrap_or(0) > 0)
        })
        .filter_map(|s| s["seasonNumber"].as_i64())
        .collect()
}

fn live_requests(data: &Value, is4k: bool) -> Vec<Value> {
    data["mediaInfo"]["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            r["is4k"].as_bool() == Some(is4k)
                && r["status"] != request_status::DECLINED
                && r["status"] != request_status::COMPLETED
        })
        .cloned()
        .collect()
}

/// getAllRequestedSeasons, leaving out the seasons of the edited request
fn requested_seasons(data: &Value, is4k: bool, editing: &[i64]) -> Vec<i64> {
    let mut seasons: Vec<i64> = live_requests(data, is4k)
        .iter()
        .flat_map(|r| {
            r["seasons"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["seasonNumber"].as_i64())
                .filter(|n| !editing.contains(n))
                .collect::<Vec<_>>()
        })
        .collect();
    let key = if is4k { "status4k" } else { "status" };
    let available: Vec<i64> = data["mediaInfo"]["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            let st = s[key].as_i64().unwrap_or(0);
            [
                status::AVAILABLE,
                status::PARTIALLY_AVAILABLE,
                status::PROCESSING,
            ]
            .contains(&st)
                && !s["seasonNumber"]
                    .as_i64()
                    .is_some_and(|n| seasons.contains(&n))
        })
        .filter_map(|s| s["seasonNumber"].as_i64())
        .collect();
    seasons.extend(available);
    seasons
}

/// SearchByNameModal: the series has no TVDB id, so the person picks the match
async fn tvdb_match(r: &Req<'_>, data: &Value, title: &str, heading: &str) -> Response {
    let ctx = r.ctx;
    let lang = ctx.lang();
    let scope = "components.RequestModal.SearchByNameModal";
    let list: Vec<Value> = ctx
        .get(&format!("/service/sonarr/lookup/{}", r.id))
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let chosen = r.field("tvdbId").and_then(|s| s.parse::<i64>().ok());
    let dialog = if list.is_empty() {
        Dialog {
            title: Some(heading.to_string()),
            subtitle: Some(title.to_string()),
            backdrop: backdrop(ctx, data),
            action: r.action(),
            body: widgets::alert("info", Some(t!(lang, &format!("{scope}.nomatches"))), None),
            ok: Some(DialogButton {
                text: tt!(lang, "i18n.close"),
                look: Look::Primary,
                op: None,
                href: Some(r.back.clone()),
                disabled: false,
            }),
            secondary: None,
            tertiary: None,
            cancel: None,
            multipart: false,
        }
    } else {
        Dialog {
            title: Some(heading.to_string()),
            subtitle: Some(title.to_string()),
            backdrop: backdrop(ctx, data),
            action: r.action(),
            body: html! {
                (widgets::alert("info", Some(t!(lang, &format!("{scope}.notvdbiddescription"))), None))
                fieldset {
                    legend class="sr-only" { (t!(lang, &format!("{scope}.notvdbiddescription"))) }
                    div class="grid grid-cols-1 gap-4 pb-2 md:grid-cols-2" {
                        @for item in list.iter().take(6) {
                            @let id = item["tvdbId"].as_i64().unwrap_or(0);
                            label class="container mx-auto flex h-40 scale-100 transform-gpu cursor-pointer flex-col items-center justify-center space-y-4 rounded-xl outline-none transition hover:scale-105 focus-within:ring focus-within:ring-indigo-500/70" {
                                input type="radio" name="tvdbId" value=(id) class="peer sr-only" checked[chosen == Some(id)] required;
                                div class="flex h-40 w-full items-center overflow-hidden rounded-xl border border-gray-700 bg-gray-700/20 p-2 shadow backdrop-blur transition peer-checked:ring peer-checked:ring-indigo-500" {
                                    div class="relative flex w-24 flex-none items-center space-x-4 self-stretch" {
                                        @let poster = item["remotePoster"].as_str().map(|p| {
                                            if ctx.app.settings.bool("/main/cacheImages") && !p.starts_with('/') {
                                                p.replacen("https://artworks.thetvdb.com/", "/imageproxy/tvdb/", 1)
                                            } else { p.to_string() }
                                        }).unwrap_or_else(|| "/images/seerr_poster_not_found.png".into());
                                        img src=(poster) alt=(item["title"].as_str().unwrap_or("")) class="absolute inset-0 h-full w-full rounded-md object-contain";
                                    }
                                    div class="flex-grow self-start p-3 text-left" {
                                        div class="text-sm font-medium leading-tight" { (item["year"]) }
                                        div class="text-grey-200 line-clamp-1 break-words text-xl font-bold leading-tight" { (item["title"].as_str().unwrap_or("")) }
                                        @if let Some(o) = item["overview"].as_str().filter(|o| !o.is_empty()) {
                                            div class="line-clamp-5 whitespace-normal break-words text-xs text-gray-400" { (o) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
            ok: submit_button(tt!(lang, "i18n.next"), Look::Primary, "match", false),
            secondary: None,
            tertiary: None,
            cancel: cancel_button(lang, r.back.clone(), "i18n.cancel"),
            multipart: false,
        }
    };
    show(ctx, title, widgets::dialog(ctx, dialog))
}

async fn tv_dialog(r: Req<'_>) -> Response {
    let ctx = r.ctx;
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/tv/{}", r.id), None).await;
    if code != 200 {
        return widgets::error_page(ctx, 404);
    }
    let scope = "components.RequestModal";
    let title = data["name"].as_str().unwrap_or("").to_string();
    let tmdb_id = data["id"].as_i64();
    let edit = find_request(&r).await;
    let heading_new = tt!(
        lang,
        &format!(
            "{scope}.{}",
            if r.is4k {
                "requestseries4ktitle"
            } else {
                "requestseriestitle"
            }
        )
    );
    // No TVDB id: pick the match first ("match" goes on with it)
    let tvdb_id = r.field("tvdbId").and_then(|s| s.parse::<i64>().ok());
    let needs_match = data["externalIds"]["tvdbId"].as_i64().is_none();
    if needs_match && (tvdb_id.is_none() || r.op() == "back") {
        return tvdb_match(&r, &data, &title, &heading_new).await;
    }
    let editing: Vec<i64> = edit
        .as_ref()
        .map(|e| {
            e["seasons"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["seasonNumber"].as_i64())
                .collect()
        })
        .unwrap_or_default();
    let is_anime = data["keywords"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|k| k["id"] == ANIME_KEYWORD_ID);
    let mut adv = advanced(
        &r,
        AdvIn {
            kind: "tv",
            tmdb_id,
            is_anime,
            defaults: edit.as_ref().map(Defaults::from_request),
            request_user: edit.as_ref().map(|e| &e["requestedBy"]),
            request_id: edit.as_ref().and_then(|e| e["id"].as_i64()),
        },
    )
    .await;
    let quota = quota(&r, &adv).await;
    finish_quota(&r, &mut adv, &quota);
    let partial = ctx.app.settings.bool("/main/partialRequestsEnabled");
    let all = all_seasons(ctx, &data);
    let requested = requested_seasons(&data, r.is4k, &editing);
    let unrequested: Vec<i64> = all
        .iter()
        .copied()
        .filter(|s| !requested.contains(s))
        .collect();
    let selected: Vec<i64> = if r.posted && r.op() != "match" {
        let mut s: Vec<i64> = r
            .all("season")
            .iter()
            .filter_map(|v| v.parse().ok())
            .filter(|n| !requested.contains(n))
            .collect();
        if r.field("allSeasons") == Some("1") {
            s = unrequested.clone();
        }
        s.sort();
        s.dedup();
        s
    } else if edit.is_some() {
        editing.clone()
    } else {
        Vec::new()
    };
    let strong = |key: &str| t!(lang, key, title = title.as_str()).into_string();
    let manage = r.has(&[Permission::ManageRequests]);

    if r.posted && r.op() == "ok" {
        if let Some(e) = &edit {
            let id = e["id"].as_i64().unwrap_or(0);
            if selected.is_empty() {
                return match ctx.api("DELETE", &format!("/request/{id}"), None).await.0 {
                    200..=299 => r.done("success", &strong(&format!("{scope}.requestcancelled"))),
                    _ => r.again("error", &tt!(lang, &format!("{scope}.errorediting"))),
                };
            }
            let mut body = Map::new();
            body.insert("mediaType".into(), json!("tv"));
            if let Some(a) = &adv {
                body.insert("serverId".into(), json!(a.server));
                body.insert("profileId".into(), json!(a.profile));
                body.insert("rootFolder".into(), json!(a.folder));
                body.insert("languageProfileId".into(), json!(a.language));
                body.insert("userId".into(), json!(a.user_id()));
                body.insert("tags".into(), json!(a.tags));
            }
            body.insert("seasons".into(), json!(selected));
            let body = Value::Object(body.into_iter().filter(|(_, v)| !v.is_null()).collect());
            return match ctx
                .api("PUT", &format!("/request/{id}"), Some(&body))
                .await
                .0
            {
                202 => r.done("info", &tt!(lang, &format!("{scope}.noSeasonsAvailable"))),
                200..=299 => {
                    if manage
                        && !(200..300).contains(
                            &ctx.api("POST", &format!("/request/{id}/approve"), None)
                                .await
                                .0,
                        )
                    {
                        return r.again("error", &tt!(lang, &format!("{scope}.errorediting")));
                    }
                    r.done(
                        "success",
                        &strong(&format!(
                            "{scope}.{}",
                            if manage {
                                "requestApproved"
                            } else {
                                "requestedited"
                            }
                        )),
                    )
                }
                _ => r.again("error", &tt!(lang, &format!("{scope}.errorediting"))),
            };
        }
        if partial && selected.is_empty() {
            return r.again("", "");
        }
        let mut body = Map::new();
        body.insert("mediaId".into(), json!(tmdb_id));
        body.insert(
            "tvdbId".into(),
            json!(tvdb_id.or(data["externalIds"]["tvdbId"].as_i64())),
        );
        body.insert("mediaType".into(), json!("tv"));
        body.insert("is4k".into(), json!(r.is4k));
        if let Some(a) = &adv
            && a.ignore
        {
            body.insert("ignoreQuota".into(), json!(true));
        }
        body.insert(
            "seasons".into(),
            json!(if partial {
                selected.clone()
            } else {
                unrequested.clone()
            }),
        );
        if let Some(a) = &adv {
            a.body(&mut body, true);
        }
        let body = Value::Object(body.into_iter().filter(|(_, v)| !v.is_null()).collect());
        return match ctx.api("POST", "/request", Some(&body)).await {
            (202, _) => r.done("info", &tt!(lang, &format!("{scope}.noSeasonsAvailable"))),
            (200..=299, v) if v["media"].is_object() => {
                r.done("success", &strong(&format!("{scope}.requestSuccess")))
            }
            (200..=299, _) => r.done("", ""),
            _ => r.again("error", &tt!(lang, &format!("{scope}.requesterror"))),
        };
    }

    let tv_quota = &quota["tv"];
    let limit = tv_quota["limit"].as_i64().unwrap_or(0);
    let remaining_now =
        tv_quota["remaining"].as_i64().unwrap_or(0) - selected.len() as i64 + editing.len() as i64;
    let over = !partial
        && limit > 0
        && unrequested.len() as i64 > tv_quota["remaining"].as_i64().unwrap_or(0);
    let auto = r.has(&[
        Permission::ManageRequests,
        if r.is4k {
            Permission::AutoApprove4k
        } else {
            Permission::AutoApprove
        },
        if r.is4k {
            Permission::AutoApprove4kTv
        } else {
            Permission::AutoApproveTv
        },
    ]);
    let ok_text = if edit.is_some() {
        if selected.is_empty() {
            tt!(lang, &format!("{scope}.cancel"))
        } else if manage {
            tt!(lang, &format!("{scope}.approve"))
        } else {
            tt!(lang, &format!("{scope}.edit"))
        }
    } else if unrequested.is_empty() {
        tt!(lang, &format!("{scope}.alreadyrequested"))
    } else if !partial {
        tt!(
            lang,
            if r.is4k {
                "i18n.request4k"
            } else {
                "i18n.request"
            }
        )
    } else if selected.is_empty() {
        tt!(lang, &format!("{scope}.selectseason"))
    } else {
        tt!(
            lang,
            &format!(
                "{scope}.{}",
                if r.is4k {
                    "requestseasons4k"
                } else {
                    "requestseasons"
                }
            ),
            seasonCount = selected.len() as i64
        )
    };
    let ok_disabled = if edit.is_some() {
        false
    } else if !partial
        && limit > 0
        && unrequested.len() as i64 > limit
        && !adv.as_ref().is_some_and(|a| a.ignore)
    {
        true
    } else {
        // Without JavaScript the count of chosen seasons is only known on sending
        unrequested.is_empty()
    };
    let ok_look = if edit.is_some() {
        if partial && selected.is_empty() {
            Look::Danger
        } else if manage {
            Look::Success
        } else {
            Look::Primary
        }
    } else {
        Look::Primary
    };
    let owner = edit
        .as_ref()
        .is_some_and(|e| e["requestedBy"]["id"].as_i64() == Some(r.me()));
    let live = live_requests(&data, r.is4k);
    let season_request = |n: i64| -> Option<Value> {
        live.iter().find_map(|req| {
            req["seasons"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|s| s["seasonNumber"] == n && s["status"] != request_status::COMPLETED)
                .cloned()
        })
    };
    let key = if r.is4k { "status4k" } else { "status" };
    let override_user = adv.as_ref().and_then(Adv::user_id).filter(|u| *u != r.me());
    let all_checked = selected.iter().filter(|s| **s != 0).count()
        == unrequested.iter().filter(|s| **s != 0).count();
    let quota_blocks_all =
        limit > 0 && tv_quota["remaining"].as_i64().unwrap_or(0) < unrequested.len() as i64;
    let th = "bg-gray-700/80 py-3 text-left text-xs font-medium uppercase leading-4 tracking-wider text-gray-200 md:px-6";
    let specials = ctx.app.settings.bool("/main/enableSpecialEpisodes");
    // The OK button as Seerr's changes with the count of chosen seasons: its
    // words for each count, its look with none and with some, and whether none
    // turns it off. Only with partial requests, where seasons are chosen.
    let rows = data["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["episodeCount"] != 0 && (specials || s["seasonNumber"] != 0))
        .count();
    let by_count: Option<(Vec<String>, Look, Look, bool)> = if !partial {
        None
    } else if edit.is_some() {
        let some = tt!(
            lang,
            &format!("{scope}.{}", if manage { "approve" } else { "edit" })
        );
        let mut texts = vec![tt!(lang, &format!("{scope}.cancel"))];
        texts.extend(std::iter::repeat_n(some, rows));
        let look_some = if manage { Look::Success } else { Look::Primary };
        Some((texts, Look::Danger, look_some, false))
    } else if unrequested.is_empty() {
        None
    } else {
        let mut texts = vec![tt!(lang, &format!("{scope}.selectseason"))];
        for count in 1..=rows {
            texts.push(tt!(
                lang,
                &format!(
                    "{scope}.{}",
                    if r.is4k {
                        "requestseasons4k"
                    } else {
                        "requestseasons"
                    }
                ),
                seasonCount = count as i64
            ));
        }
        Some((texts, Look::Primary, Look::Primary, true))
    };
    let body = html! {
        @if let Some((texts, empty, some, off)) = &by_count {
            div hidden data-ok-by-count=(serde_json::Value::from(texts.clone()).to_string())
                data-ok-look-empty=(widgets::button_class(*empty, widgets::Size::Md, "ml-3"))
                data-ok-look-some=(widgets::button_class(*some, widgets::Size::Md, "ml-3"))
                data-ok-off-empty=[off.then_some("1")] {}
        }
        @if tvdb_id.is_some() { input type="hidden" name="tvdbId" value=(tvdb_id.unwrap_or(0)); }
        @if let Some(e) = &edit {
            @if owner { (t!(lang, &format!("{scope}.pendingapproval"))) }
            @else { (t!(lang, &format!("{scope}.requestfrom"), username = e["requestedBy"]["displayName"].as_str().unwrap_or(""))) }
        }
        @if auto && !over && requested.len() < all.len() && edit.is_none() { (info_alert(lang)) }
        @if limit > 0 {
            (quota_display(ctx, "tv", tv_quota, override_user,
                Some(if over { 0 } else { remaining_now }),
                over.then_some(unrequested.len() as i64)))
        }
        div class="flex flex-col" data-quota-left=[(limit > 0).then_some(tv_quota["remaining"].as_i64().unwrap_or(0) + editing.len() as i64)] {
            div class="-mx-4 sm:mx-0" {
                div class="inline-block min-w-full py-2 align-middle" {
                    div class="overflow-hidden border border-gray-700 shadow backdrop-blur sm:rounded-lg" {
                        table class="min-w-full" {
                            thead {
                                tr {
                                    th class={ "w-16 bg-gray-700/80 px-4 py-3 " (if partial { "" } else { "hidden" }) } {
                                        (slide_checkbox("allSeasons", "1", edit.is_none() && all_checked && !unrequested.is_empty() && !selected.is_empty(), quota_blocks_all, &tt!(lang, "rust.dialog.allSeasons")))
                                    }
                                    th class={ "px-1 " (th) } { (t!(lang, &format!("{scope}.season"))) }
                                    th class={ "px-5 " (th) } { (t!(lang, &format!("{scope}.numberofepisodes"))) }
                                    th class={ "px-2 " (th) } { (t!(lang, "i18n.status")) }
                                }
                            }
                            tbody class="divide-y divide-gray-700" {
                                @for season in data["seasons"].as_array().into_iter().flatten().filter(|s| s["episodeCount"] != 0 && (specials || s["seasonNumber"] != 0)) {
                                    @let n = season["seasonNumber"].as_i64().unwrap_or(0);
                                    @let req = season_request(n);
                                    @let media_season = data["mediaInfo"]["seasons"].as_array().into_iter().flatten()
                                        .find(|s| s["seasonNumber"] == n && s[key] != status::UNKNOWN && s[key] != status::DELETED).cloned();
                                    @let locked = media_season.is_some() || (req.is_some() && !editing.contains(&n));
                                    @let name = if n == 0 { tt!(lang, "i18n.specials") } else { tt!(lang, &format!("{scope}.seasonnumber"), number = n) };
                                    tr {
                                        td class={ "whitespace-nowrap px-4 py-4 text-sm font-medium leading-5 text-gray-100 " (if partial { "" } else { "hidden" }) } {
                                            (slide_checkbox("season", &n.to_string(), locked || selected.contains(&n), locked, &name))
                                        }
                                        td class="whitespace-nowrap px-1 py-4 text-sm font-medium leading-5 text-gray-100 md:px-6" { (name) }
                                        td class="whitespace-nowrap px-5 py-4 text-sm leading-5 text-gray-200 md:px-6" { (season["episodeCount"]) }
                                        td class="whitespace-nowrap py-4 pr-2 text-sm leading-5 text-gray-200 md:px-6" {
                                            @let ms = media_season.as_ref().and_then(|s| s[key].as_i64());
                                            @let rs = req.as_ref().and_then(|s| s["status"].as_i64());
                                            @if req.is_none() && media_season.is_none() { (badges::badge(BadgeKind::Default, None, "", t!(lang, "i18n.notrequested"))) }
                                            @if media_season.is_none() && rs == Some(request_status::PENDING) { (badges::badge(BadgeKind::Warning, None, "", t!(lang, "i18n.pending"))) }
                                            @if (media_season.is_none() && rs == Some(request_status::APPROVED)) || ms == Some(status::PROCESSING) { (badges::badge(BadgeKind::Primary, None, "", t!(lang, "i18n.requested"))) }
                                            @if ms == Some(status::PARTIALLY_AVAILABLE) { (badges::badge(BadgeKind::Success, None, "", t!(lang, "i18n.partiallyavailable"))) }
                                            @if ms == Some(status::AVAILABLE) { (badges::badge(BadgeKind::Success, None, "", t!(lang, "i18n.available"))) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        (advanced_markup(ctx, &adv))
    };
    let heading = if edit.is_some() {
        tt!(
            lang,
            &format!(
                "{scope}.{}",
                if r.is4k {
                    "pending4krequest"
                } else {
                    "pendingrequest"
                }
            )
        )
    } else {
        heading_new
    };
    let cancel = if edit.is_some() {
        cancel_button(lang, r.back.clone(), "i18n.close")
    } else if tvdb_id.is_some() {
        Some(DialogButton {
            text: tt!(lang, "i18n.back"),
            look: Look::Default,
            op: Some("back"),
            href: None,
            disabled: false,
        })
    } else {
        cancel_button(lang, r.back.clone(), "i18n.cancel")
    };
    let dialog = Dialog {
        title: Some(heading),
        subtitle: Some(title.clone()),
        backdrop: backdrop(ctx, &data),
        action: r.action(),
        body,
        ok: submit_button(ok_text, ok_look, "ok", ok_disabled),
        secondary: None,
        tertiary: None,
        cancel,
        multipart: false,
    };
    show(ctx, &title, widgets::dialog(ctx, dialog))
}

pub async fn tv_get(ctx: Ctx, Path(id): Path<String>) -> Response {
    guard_and(&ctx, tv_dialog(new_req(&ctx, "tv", id, None))).await
}

pub async fn tv_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    guard_and(&ctx, tv_dialog(new_req(&ctx, "tv", id, Some(body)))).await
}

// ---------------------------------------------------------------- collections

async fn collection_dialog(r: Req<'_>) -> Response {
    let ctx = r.ctx;
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/collection/{}", r.id), None).await;
    if code != 200 {
        return widgets::error_page(ctx, 404);
    }
    let scope = "components.RequestModal";
    let title = data["name"].as_str().unwrap_or("").to_string();
    let mut adv = advanced(
        &r,
        AdvIn {
            kind: "movie",
            tmdb_id: None,
            is_anime: false,
            defaults: None,
            request_user: None,
            request_id: None,
        },
    )
    .await;
    let quota = quota(&r, &adv).await;
    // The collection dialog gives AdvancedRequester no quota
    finish_quota(&r, &mut adv, &Value::Null);
    let parts = data["parts"].as_array().cloned().unwrap_or_default();
    let key = if r.is4k { "status4k" } else { "status" };
    let all: Vec<i64> = parts
        .iter()
        .filter(|p| p["mediaInfo"]["status"] != status::BLOCKLISTED)
        .filter_map(|p| p["id"].as_i64())
        .collect();
    let part_request = |p: &Value| -> Option<Value> {
        p["mediaInfo"]["requests"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|req| {
                req["is4k"].as_bool() == Some(r.is4k)
                    && req["status"] != request_status::DECLINED
                    && req["status"] != request_status::COMPLETED
            })
            .cloned()
    };
    // getAllRequestedParts: Seerr lists the requests' own ids here, then the
    // parts that are there or on their way
    let requested_ids: Vec<i64> = parts
        .iter()
        .flat_map(|p| {
            p["mediaInfo"]["requests"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|req| {
                    req["is4k"].as_bool() == Some(r.is4k)
                        && req["status"] != request_status::DECLINED
                        && req["status"] != request_status::COMPLETED
                })
                .filter_map(|req| req["id"].as_i64())
                .collect::<Vec<_>>()
        })
        .collect();
    let mut requested = requested_ids.clone();
    requested.extend(
        parts
            .iter()
            .filter(|p| {
                p["mediaInfo"].is_object()
                    && [status::AVAILABLE, status::PROCESSING]
                        .contains(&p["mediaInfo"][key].as_i64().unwrap_or(0))
                    && !p["id"]
                        .as_i64()
                        .is_some_and(|id| requested_ids.contains(&id))
            })
            .filter_map(|p| p["id"].as_i64()),
    );
    let unrequested: Vec<i64> = all
        .iter()
        .copied()
        .filter(|p| !requested.contains(p))
        .collect();
    let selected: Vec<i64> = {
        let mut s: Vec<i64> = r
            .all("part")
            .iter()
            .filter_map(|v| v.parse().ok())
            .filter(|p| !requested.contains(p))
            .collect();
        if r.field("allParts") == Some("1") {
            s = unrequested.clone();
        }
        s.dedup();
        s
    };
    if r.posted && r.op() == "ok" {
        if selected.is_empty() {
            return r.again("", "");
        }
        let mut overrides = Map::new();
        if let Some(a) = &adv {
            a.body(&mut overrides, false);
        }
        let calls = parts
            .iter()
            .filter(|p| p["id"].as_i64().is_some_and(|id| selected.contains(&id)))
            .map(|p| {
                let mut body = overrides.clone();
                body.insert("mediaId".into(), p["id"].clone());
                body.insert("mediaType".into(), json!("movie"));
                body.insert("is4k".into(), json!(r.is4k));
                async move {
                    ctx.api("POST", "/request", Some(&Value::Object(body)))
                        .await
                }
            })
            .collect::<Vec<_>>();
        let results = futures::future::join_all(calls).await;
        return if results.iter().all(|(c, _)| (200..300).contains(c)) {
            r.done(
                "success",
                &t!(
                    lang,
                    &format!("{scope}.requestSuccess"),
                    title = title.as_str()
                )
                .into_string(),
            )
        } else {
            r.again("error", &tt!(lang, &format!("{scope}.requesterror")))
        };
    }
    let movie_quota = &quota["movie"];
    let limit = movie_quota["limit"].as_i64().unwrap_or(0);
    let remaining_now = movie_quota["remaining"].as_i64().unwrap_or(0) - selected.len() as i64;
    let auto = r.has(&[
        Permission::ManageRequests,
        if r.is4k {
            Permission::AutoApprove4k
        } else {
            Permission::AutoApprove
        },
        if r.is4k {
            Permission::AutoApprove4kMovie
        } else {
            Permission::AutoApproveMovie
        },
    ]);
    let show_blocklisted = r.has(&[Permission::ManageBlocklist, Permission::ViewBlocklist]);
    let override_user = adv.as_ref().and_then(Adv::user_id).filter(|u| *u != r.me());
    let th = "bg-gray-700/80 py-3 text-left text-xs font-medium uppercase leading-4 tracking-wider text-gray-200 md:px-6";
    let body = html! {
        @if auto && movie_quota["restricted"] != true { (info_alert(lang)) }
        @if limit > 0 { (quota_display(ctx, "movie", movie_quota, override_user, Some(remaining_now), None)) }
        div class="flex flex-col" data-quota-left=[(limit > 0).then_some(movie_quota["remaining"].as_i64().unwrap_or(0))] {
            div class="-mx-4 sm:mx-0" {
                div class="inline-block min-w-full py-2 align-middle" {
                    div class="overflow-hidden border border-gray-700 backdrop-blur sm:rounded-lg" {
                        table class="min-w-full" {
                            thead {
                                tr {
                                    th class="w-16 bg-gray-700/80 px-4 py-3" {
                                        (slide_checkbox("allParts", "1", false, limit > 0 && movie_quota["remaining"].as_i64().unwrap_or(0) < unrequested.len() as i64, &tt!(lang, "rust.dialog.allMovies")))
                                    }
                                    th class={ "px-1 " (th) } { (t!(lang, "i18n.movie")) }
                                    th class={ "px-2 " (th) } { (t!(lang, "i18n.status")) }
                                }
                            }
                            tbody class="divide-y divide-gray-700" {
                                @for part in parts.iter().filter(|p| show_blocklisted || p["mediaInfo"]["status"] != status::BLOCKLISTED) {
                                    @let id = part["id"].as_i64().unwrap_or(0);
                                    @let req = part_request(part);
                                    @let media = part["mediaInfo"].as_object().filter(|m| ![status::UNKNOWN, status::DELETED].contains(&m.get(key).and_then(Value::as_i64).unwrap_or(0))).map(|m| Value::Object(m.clone()));
                                    @let blocked = media.as_ref().is_some_and(|m| m["status"] == status::BLOCKLISTED);
                                    @let locked = (media.is_some() && !blocked) || req.is_some() || blocked;
                                    @let name = part["title"].as_str().unwrap_or("");
                                    tr {
                                        td class={ "whitespace-nowrap px-4 py-4 text-sm font-medium leading-5 text-gray-100 " (if blocked { "pointer-events-none opacity-50" } else { "" }) } {
                                            (slide_checkbox("part", &id.to_string(), (media.is_some() && !blocked) || selected.contains(&id), locked, name))
                                        }
                                        td class={ "flex items-center px-1 py-4 text-sm font-medium leading-5 text-gray-100 md:px-6 " (if blocked { "pointer-events-none opacity-50" } else { "" }) } {
                                            div class="relative h-auto w-10 flex-shrink-0 overflow-hidden rounded-md" {
                                                @let src = match part["posterPath"].as_str().filter(|s| !s.is_empty()) {
                                                    Some(p) => ctx.tmdb_image("w600_and_h900_bestv2", p),
                                                    None => "/images/seerr_poster_not_found.png".to_string(),
                                                };
                                                img src=(src) alt="" width="600" height="900" style="width: 100%; height: auto; object-fit: cover";
                                            }
                                            div class="flex flex-col justify-center pl-2" {
                                                div class="text-xs font-medium" { (part["releaseDate"].as_str().and_then(|d| d.get(..4)).unwrap_or("")) }
                                                div class="text-base font-bold" { (name) }
                                            }
                                        }
                                        td class="whitespace-nowrap py-4 pr-2 text-sm leading-5 text-gray-200 md:px-6" {
                                            @let ms = media.as_ref().and_then(|m| m[key].as_i64());
                                            @let rs = req.as_ref().and_then(|q| q["status"].as_i64());
                                            @if media.is_none() && req.is_none() { (badges::badge(BadgeKind::Default, None, "", t!(lang, "i18n.notrequested"))) }
                                            @if media.is_none() && rs == Some(request_status::PENDING) { (badges::badge(BadgeKind::Warning, None, "", t!(lang, "i18n.pending"))) }
                                            @if (media.is_none() && rs == Some(request_status::APPROVED)) || ms == Some(status::PROCESSING) { (badges::badge(BadgeKind::Primary, None, "", t!(lang, "i18n.requested"))) }
                                            @if ms == Some(status::AVAILABLE) { (badges::badge(BadgeKind::Success, None, "", t!(lang, "i18n.available"))) }
                                            @if blocked { (badges::badge(BadgeKind::Danger, None, "", t!(lang, "i18n.blocklisted"))) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        (advanced_markup(ctx, &adv))
    };
    let ok_text = if selected.is_empty() {
        tt!(lang, &format!("{scope}.selectmovies"))
    } else {
        tt!(
            lang,
            &format!(
                "{scope}.{}",
                if r.is4k {
                    "requestmovies4k"
                } else {
                    "requestmovies"
                }
            ),
            count = selected.len() as i64
        )
    };
    let dialog = Dialog {
        title: Some(tt!(
            lang,
            &format!(
                "{scope}.{}",
                if r.is4k {
                    "requestcollection4ktitle"
                } else {
                    "requestcollectiontitle"
                }
            )
        )),
        subtitle: Some(title.clone()),
        backdrop: backdrop(ctx, &data),
        action: r.action(),
        body,
        ok: submit_button(ok_text, Look::Primary, "ok", unrequested.is_empty()),
        secondary: None,
        tertiary: None,
        cancel: cancel_button(lang, r.back.clone(), "i18n.cancel"),
        multipart: false,
    };
    show(ctx, &title, widgets::dialog(ctx, dialog))
}

pub async fn collection_get(ctx: Ctx, Path(id): Path<String>) -> Response {
    guard_and(
        &ctx,
        collection_dialog(new_req(&ctx, "collection", id, None)),
    )
    .await
}

pub async fn collection_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    guard_and(
        &ctx,
        collection_dialog(new_req(&ctx, "collection", id, Some(body))),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::format_bytes;

    #[test]
    fn bytes_like_seerr() {
        assert_eq!(format_bytes(0.0), "0 Bytes");
        assert_eq!(format_bytes(1024.0), "1 KB");
        assert_eq!(format_bytes(1536.0), "1.5 KB");
        assert_eq!(format_bytes(1_000_000_000_000.0), "931.32 GB");
    }
}
