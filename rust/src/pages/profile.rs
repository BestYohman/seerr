//! A user's profile (UserProfile, ProfileHeader) and their settings
//! (UserSettings: general, password, linked accounts, notifications and
//! permissions), for yourself under /profile and for others under /users.

use axum::extract::Path;
use axum::response::{IntoResponse, Redirect, Response};
use futures::future::join_all;
use maud::{Markup, PreEscaped, html};
use serde_json::{Map, Value, json};

use super::badges::{self, BadgeKind};
use super::forms::{self, Input, Sent};
use super::users::{Editing, permission_edit, permissions_sent};
use super::widgets::{self, Look, Size, Tab};
use super::{Ctx, cards, flash_cookie, layout, see_other};
use crate::icons::{self, outline, solid};
use crate::permissions::{self, Check, Permission as P};
use crate::{t, tt};

/// Whose profile or settings a page shows
struct Whose {
    user: Value,
    /// "/profile" or "/users/{id}"
    base: String,
    own: bool,
}

impl Whose {
    fn id(&self) -> i64 {
        self.user["id"].as_i64().unwrap_or(0)
    }
    fn has(&self, list: &[P], check: Check) -> bool {
        permissions::has(list, self.user["permissions"].as_i64().unwrap_or(0), check)
    }
    fn name(&self) -> String {
        self.user["displayName"].as_str().unwrap_or("").to_string()
    }
}

async fn whose(ctx: &Ctx, id: Option<String>) -> Option<Whose> {
    let me = ctx.viewer.user.as_ref()?.id;
    match id {
        None => {
            let user = ctx.get("/auth/me").await?;
            Some(Whose {
                user,
                base: "/profile".into(),
                own: true,
            })
        }
        Some(id) => {
            let user = ctx.get(&format!("/user/{id}")).await?;
            let own = user["id"].as_i64() == Some(me);
            Some(Whose {
                user,
                base: format!("/users/{id}"),
                own,
            })
        }
    }
}

fn me_has(ctx: &Ctx, list: &[P], check: Check) -> bool {
    ctx.viewer
        .user
        .as_ref()
        .is_some_and(|u| permissions::has(list, u.permissions, check))
}

fn my_id(ctx: &Ctx) -> i64 {
    ctx.viewer.user.as_ref().map(|u| u.id).unwrap_or(0)
}

/// ProfileHeader
fn header(ctx: &Ctx, w: &Whose, settings_page: bool) -> Markup {
    let lang = ctx.lang();
    let scope = "components.UserProfile.ProfileHeader";
    let me = my_id(ctx);
    let id = w.id();
    let email = w.user["email"].as_str().unwrap_or("");
    let name = w.name();
    let profile_link = if id == me {
        "/profile".to_string()
    } else {
        format!("/users/{id}")
    };
    let settings_link = if id == me {
        "/profile/settings".to_string()
    } else {
        format!("/users/{id}/settings")
    };
    let mut items = vec![t!(
        lang,
        &format!("{scope}.joindate"),
        joindate = badges::time(w.user["createdAt"].as_str().unwrap_or(""), "date")
    )];
    if me_has(ctx, &[P::ManageRequests], Check::And) {
        items.push(t!(lang, &format!("{scope}.userid"), userid = id));
    }
    html! {
        div class="relative z-40 mb-12 mt-6 lg:flex lg:items-end lg:justify-between lg:space-x-5" {
            div class="flex items-end justify-items-end space-x-5" {
                div class="flex-shrink-0" {
                    div class="relative" {
                        img class="h-24 w-24 rounded-full bg-gray-600 object-cover ring-1 ring-gray-700" src=(w.user["avatar"].as_str().unwrap_or("")) alt="" width="96" height="96";
                        span class="absolute inset-0 rounded-full shadow-inner" aria-hidden="true" {}
                    }
                }
                div class="pt-1.5" {
                    h1 class="mb-1 flex flex-col sm:flex-row sm:items-center" {
                        a href=(profile_link) class="text-overseerr text-lg font-bold hover:to-purple-200 sm:text-2xl" { (name) }
                        @if !email.is_empty() && name.to_lowercase() != email {
                            span class="text-sm text-gray-400 sm:ml-2 sm:text-lg" { "(" (email) ")" }
                        }
                    }
                    p class="text-sm font-medium text-gray-400" {
                        @for (i, item) in items.iter().enumerate() {
                            @if i > 0 { " | " }
                            (item)
                        }
                    }
                }
            }
            div class="mt-6 flex flex-col-reverse justify-stretch space-y-4 space-y-reverse lg:flex-row lg:justify-end lg:space-x-3 lg:space-y-0 lg:space-x-reverse" {
                @if (me == id || (id != 1 && me_has(ctx, &[P::ManageUsers], Check::And))) && !settings_page {
                    (widgets::link_button(&settings_link, Look::Default, Size::Md, "", html! { (icons::line(outline::COG, "")) span { (t!(lang, &format!("{scope}.settings"))) } }))
                } @else if settings_page {
                    (widgets::link_button(&profile_link, Look::Default, Size::Md, "", html! { (icons::line(outline::USER, "")) span { (t!(lang, &format!("{scope}.profile"))) } }))
                }
            }
        }
    }
}

fn quota_card(ctx: &Ctx, q: &Value, label_key: &str) -> Markup {
    let lang = ctx.lang();
    let scope = "components.UserProfile";
    let restricted = q["restricted"] == true;
    let limit = q["limit"].as_i64().unwrap_or(0);
    let remaining = q["remaining"].as_i64().unwrap_or(0);
    let label = tt!(lang, &format!("{scope}.{label_key}"));
    html! {
        div class={ "overflow-hidden rounded-lg bg-gray-800/50 px-4 py-5 shadow ring-1 sm:p-6 " (if restricted { "bg-gradient-to-t from-red-900 to-transparent ring-red-500" } else { "ring-gray-700" }) } {
            dt class={ "truncate text-sm font-bold " (if restricted { "text-red-500" } else { "text-gray-300" }) } {
                @if limit > 0 {
                    (crate::i18n::html(lang, &format!("{scope}.pastdays"), &[("type", label.as_str().into()), ("days", q["days"].as_i64().unwrap_or(0).into())]))
                } @else { (label) }
            }
            dd class={ "mt-1 flex items-center text-sm " (if restricted { "text-red-500" } else { "text-white" }) } {
                @if limit > 0 {
                    (super::request_dialog::progress_circle_pub(((remaining as f64 / limit.max(1) as f64) * 100.0).round() as i64, "mr-2 h-8 w-8"))
                    div {
                        (t!(lang, &format!("{scope}.requestsperdays"), limit = html! {
                            span class="text-3xl font-semibold" { (t!(lang, &format!("{scope}.limit"), remaining = remaining, limit = limit)) }
                        }))
                    }
                } @else {
                    span class="text-3xl font-semibold" { (t!(lang, &format!("{scope}.unlimited"))) }
                }
            }
        }
    }
}

async fn profile(ctx: Ctx, id: Option<String>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.UserProfile";
    let Some(w) = whose(&ctx, id).await else {
        return widgets::error_with(&ctx, 404, &tt!(lang, "pages.somethingwentwrong"));
    };
    let uid = w.id();
    let own = w.own;
    let can_requests = own || me_has(&ctx, &[P::ManageRequests, P::RequestView], Check::Or);
    let can_quota = own || me_has(&ctx, &[P::ManageUsers, P::ManageRequests], Check::And);
    let plex_user = w.user["userType"] == 1;
    let can_watch = plex_user && (own || me_has(&ctx, &[P::Admin], Check::And));
    let can_watchlist = own || me_has(&ctx, &[P::ManageRequests, P::WatchlistView], Check::Or);
    let requests = if can_requests {
        ctx.get(&format!("/user/{uid}/requests?take=10&skip=0"))
            .await
    } else {
        None
    };
    let quota = if can_quota {
        ctx.get(&format!("/user/{uid}/quota")).await
    } else {
        None
    };
    let watch = if can_watch {
        ctx.get(&format!("/user/{uid}/watch_data")).await
    } else {
        None
    };
    let watchlist = if can_watchlist {
        ctx.get(&format!("/user/{uid}/watchlist")).await
    } else {
        None
    };
    let request_list = requests
        .as_ref()
        .and_then(|r| r["results"].as_array().cloned())
        .unwrap_or_default();
    let titles = join_all(request_list.iter().map(|r| {
        let kind = if r["type"] == "movie" { "movie" } else { "tv" };
        ctx.fetch(format!("/{kind}/{}", r["media"]["tmdbId"]))
    }))
    .await;
    let request_cards: Vec<Markup> = request_list
        .iter()
        .zip(titles.iter())
        .map(|(r, t)| super::discover::request_card(&ctx, r, t.as_ref()))
        .collect();
    let backdrops: Vec<String> = titles
        .iter()
        .flatten()
        .filter_map(|t| t["backdropPath"].as_str().filter(|s| !s.is_empty()))
        .take(6)
        .map(|p| ctx.tmdb_image("w1920_and_h800_multi_faces/", p))
        .collect();
    let watchlist_items = watchlist
        .as_ref()
        .and_then(|w| w["results"].as_array().cloned())
        .unwrap_or_default();
    let watchlist_cards: Vec<Markup> = join_all(watchlist_items.iter().map(|i| {
        let kind = i["mediaType"].as_str().unwrap_or("movie").to_string();
        let id = i["tmdbId"].as_i64().unwrap_or(0);
        let ctx = &ctx;
        async move { super::discover::tmdb_title_card(ctx, &kind, id, false).await }
    }))
    .await
    .into_iter()
    .flatten()
    .collect();
    let watched: Vec<Value> = watch
        .as_ref()
        .and_then(|w| w["recentlyWatched"].as_array().cloned())
        .unwrap_or_default();
    let watched_cards: Vec<Markup> = join_all(watched.iter().map(|i| {
        let kind = i["mediaType"].as_str().unwrap_or("movie").to_string();
        let id = i["tmdbId"].as_i64().unwrap_or(0);
        let ctx = &ctx;
        async move { super::discover::tmdb_title_card(ctx, &kind, id, false).await }
    }))
    .await
    .into_iter()
    .flatten()
    .collect();
    let requests_href = if me_has(&ctx, &[P::ManageRequests, P::RequestView], Check::Or) {
        format!("/users/{uid}/requests?filter=all")
    } else {
        "/requests".into()
    };
    let syncing = w.user["settings"]["watchlistSyncMovies"] == true
        || w.user["settings"]["watchlistSyncTv"] == true;
    let watchlist_title = if plex_user {
        tt!(lang, &format!("{scope}.plexwatchlist"))
    } else {
        tt!(
            lang,
            &format!("{scope}.localWatchlist"),
            username = w.name()
        )
    };
    let content = html! {
        @if !backdrops.is_empty() {
            div class="absolute -top-16 left-0 right-0 z-0 h-96" data-fader {
                @for (i, b) in backdrops.iter().enumerate() {
                    div class={ "absolute-top-shift absolute inset-0 bg-cover bg-center transition-opacity duration-300 ease-in " (if i == 0 { "opacity-100" } else { "opacity-0" }) } {
                        img src=(b) alt="" class="absolute inset-0 h-full w-full object-cover";
                        div class="absolute inset-0" style="background-image: linear-gradient(180deg, rgba(17, 24, 39, 0.47) 0%, rgba(17, 24, 39, 1) 100%)" {}
                    }
                }
            }
        }
        (header(&ctx, &w, false))
        @if let Some(q) = &quota {
            div class="relative z-40" {
                dl class="mt-5 grid grid-cols-1 gap-5 lg:grid-cols-3" {
                    div class="overflow-hidden rounded-lg bg-gray-800/50 px-4 py-5 shadow ring-1 ring-gray-700 sm:p-6" {
                        dt class="truncate text-sm font-bold text-gray-300" { (t!(lang, &format!("{scope}.totalrequests"))) }
                        dd class="mt-1 text-3xl font-semibold text-white" {
                            a href=(requests_href) { (widgets::number(w.user["requestCount"].as_f64().unwrap_or(0.0), "number", &w.user["requestCount"].to_string())) }
                        }
                    }
                    (quota_card(&ctx, &q["movie"], "movierequests"))
                    (quota_card(&ctx, &q["tv"], "seriesrequest"))
                }
            }
        }
        @if can_requests && requests.is_some() && !request_list.is_empty() {
            (cards::slider_header(&tt!(lang, &format!("{scope}.recentrequests")), Some(&requests_href)))
            (cards::slider(&ctx, "requests", &request_cards, None))
        }
        @if can_watchlist && watchlist.is_some() && (!watchlist_items.is_empty() || (own && syncing)) {
            (cards::slider_header(&watchlist_title, Some(&if own { "/profile/watchlist".to_string() } else { format!("/users/{uid}/watchlist") })))
            (cards::slider(&ctx, "watchlist", &watchlist_cards, Some(crate::i18n::html(lang, &format!("{scope}.emptywatchlist"), &[
                ("PlexWatchlistSupportLink", PreEscaped("<a href=\"https://support.plex.tv/articles/universal-watchlist/\" class=\"text-white underline transition duration-300\" target=\"_blank\" rel=\"noreferrer\">".to_string()).into()),
            ]))))
        }
        @if can_watch && watch.is_some() && !watched.is_empty() {
            (cards::slider_header(&tt!(lang, &format!("{scope}.recentlywatched")), None))
            (cards::slider(&ctx, "media", &watched_cards, None))
        }
    };
    ctx.render(layout::page(&ctx, &w.name(), content))
}

pub async fn my_profile(ctx: Ctx) -> Response {
    profile(ctx, None).await
}
pub async fn user_profile(ctx: Ctx, Path(id): Path<String>) -> Response {
    profile(ctx, Some(id)).await
}

// ---------------------------------------------------------------- settings layout

/// UserSettings: the header, the tabs and the page inside them
async fn settings_page(ctx: &Ctx, w: &Whose, title: &str, inner: Markup) -> Response {
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings";
    let me = my_id(ctx);
    let notifications = ctx
        .get(&format!("/user/{}/settings/notifications", w.id()))
        .await
        .unwrap_or(Value::Null);
    let page_title = format!(
        "{title} - {} - {}",
        tt!(lang, "i18n.usersettings"),
        w.name()
    );
    if me != 1 && w.id() == 1 {
        return ctx.render(layout::page(ctx, &page_title, html! {
            (header(ctx, w, true))
            div class="mt-6" { (widgets::alert("error", Some(t!(lang, &format!("{scope}.unauthorizedDescription"))), None)) }
        }));
    }
    let path = ctx.path.trim_start_matches(&w.base).to_string();
    let notif = if notifications["emailEnabled"] == true {
        "email"
    } else if notifications["webPushEnabled"] == true {
        "webpush"
    } else if notifications["discordEnabled"] == true {
        "discord"
    } else {
        "pushbullet"
    };
    let admin_me = me_has(ctx, &[P::Admin], Check::And);
    let tabs = vec![
        Tab {
            text: tt!(lang, &format!("{scope}.menuGeneralSettings")),
            route: format!("{}/settings/main", w.base),
            active: path == "/settings" || path == "/settings/main",
            hidden: false,
            allowed: true,
            content: None,
        },
        Tab {
            text: tt!(lang, &format!("{scope}.menuChangePass")),
            route: format!("{}/settings/password", w.base),
            active: path.starts_with("/settings/password"),
            hidden: (!ctx.app.settings.bool("/main/localLogin") && !admin_me)
                || (me != 1 && me != w.id() && w.has(&[P::Admin], Check::And)),
            allowed: true,
            content: None,
        },
        Tab {
            text: tt!(lang, &format!("{scope}.menuLinkedAccounts")),
            route: format!("{}/settings/linked-accounts", w.base),
            active: path.starts_with("/settings/linked-accounts"),
            hidden: false,
            allowed: true,
            content: None,
        },
        Tab {
            text: tt!(lang, &format!("{scope}.menuNotifications")),
            route: format!("{}/settings/notifications/{notif}", w.base),
            active: path.starts_with("/settings/notifications"),
            hidden: false,
            allowed: true,
            content: None,
        },
        Tab {
            text: tt!(lang, &format!("{scope}.menuPermissions")),
            route: format!("{}/settings/permissions", w.base),
            active: path.starts_with("/settings/permissions"),
            hidden: me != 1 && me == w.id(),
            allowed: me_has(ctx, &[P::ManageUsers], Check::And),
            content: None,
        },
    ];
    ctx.render(layout::page(ctx, &page_title, html! {
        (header(ctx, w, true))
        div class="mt-6" { (widgets::settings_tabs(ctx, false, Some(&tt!(lang, "i18n.usersettings")), &tabs)) }
        div class="mt-10 text-white" { (inner) }
    }))
}

/// Who may open someone's settings: themselves, or a user manager
async fn settings_whose(ctx: &Ctx, id: Option<String>) -> Result<Whose, Response> {
    let lang = ctx.lang();
    ctx.guard()?;
    if id.is_some() && !me_has(ctx, &[P::ManageUsers], Check::And) {
        return Err(Redirect::temporary("/").into_response());
    }
    whose(ctx, id)
        .await
        .ok_or_else(|| widgets::error_with(ctx, 500, &tt!(lang, "pages.internalservererror")))
}

fn heading(title: Markup, description: Option<Markup>) -> Markup {
    html! {
        div class="mb-6" {
            h2 class="heading" { (title) }
            @if let Some(d) = description { p class="mt-1 text-sm text-gray-400" { (d) } }
        }
    }
}

fn settings_form(ctx: &Ctx, action: &str, body: Markup) -> Markup {
    html! {
        form method="post" action=(action) class="section" {
            (ctx.csrf_field())
            (body)
        }
    }
}

fn back_with(path: &str, appearance: &str, message: &str) -> Response {
    see_other(path, &[flash_cookie(appearance, message)])
}

// ---------------------------------------------------------------- general

async fn general(ctx: Ctx, id: Option<String>, body: Option<String>) -> Response {
    let w = match settings_whose(&ctx, id).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings.UserGeneralSettings";
    let uid = w.id();
    let Some(data) = ctx.get(&format!("/user/{uid}/settings/main")).await else {
        return widgets::error_page(&ctx, 500);
    };
    let here = ctx.path.clone();
    let user_type = w.user["userType"].as_i64().unwrap_or(0);
    let email_required = uid == 1 || (user_type != 3 && user_type != 4);
    let mut email_error: Option<String> = None;
    if let Some(body) = &body {
        let sent = Sent::parse(body);
        let email = sent.text("email").trim().to_string();
        if !email.is_empty() && !forms::is_email(&email) {
            email_error = Some(tt!(lang, &format!("{scope}.validationemailformat")));
        } else if email.is_empty()
            && email_required
            && !w.user["plexUsername"]
                .as_str()
                .is_some_and(|p| !p.is_empty())
        {
            email_error = Some(tt!(lang, &format!("{scope}.validationemailrequired")));
        }
        if email_error.is_none() {
            let manage_quota = me_has(&ctx, &[P::ManageUsers], Check::And)
                && !w.has(&[P::ManageUsers], Check::And);
            let movie_on = if manage_quota {
                sent.checked("movieQuotaOverride")
            } else {
                !data["movieQuotaLimit"].is_null() && !data["movieQuotaDays"].is_null()
            };
            let tv_on = if manage_quota {
                sent.checked("tvQuotaOverride")
            } else {
                !data["tvQuotaLimit"].is_null() && !data["tvQuotaDays"].is_null()
            };
            let quota = |on: bool, field: &str, current: &Value| {
                if !on {
                    Value::Null
                } else if manage_quota {
                    json!(sent.number(field).unwrap_or(0))
                } else {
                    current.clone()
                }
            };
            let fallback = w.user["jellyfinUsername"]
                .as_str()
                .or(w.user["plexUsername"].as_str())
                .unwrap_or("");
            let plex_sync = user_type == 1;
            let mut payload = json!({
                "username": sent.text("displayName"),
                "email": if email.is_empty() { json!(fallback) } else { json!(email) },
                "locale": sent.text("locale"),
                "discoverRegion": sent.text("discoverRegion"),
                "streamingRegion": sent.text("streamingRegion"),
                "originalLanguage": forms::language_value(&sent, "originalLanguage", true),
                "movieQuotaLimit": quota(movie_on, "movieQuotaLimit", &data["movieQuotaLimit"]),
                "movieQuotaDays": quota(movie_on, "movieQuotaDays", &data["movieQuotaDays"]),
                "tvQuotaLimit": quota(tv_on, "tvQuotaLimit", &data["tvQuotaLimit"]),
                "tvQuotaDays": quota(tv_on, "tvQuotaDays", &data["tvQuotaDays"]),
                "watchlistSyncMovies": data["watchlistSyncMovies"],
                "watchlistSyncTv": data["watchlistSyncTv"],
            });
            if plex_sync {
                if w.has(&[P::AutoRequest, P::AutoRequestMovie], Check::Or) {
                    payload["watchlistSyncMovies"] = json!(sent.checked("watchlistSyncMovies"));
                }
                if w.has(&[P::AutoRequest, P::AutoRequestTv], Check::Or) {
                    payload["watchlistSyncTv"] = json!(sent.checked("watchlistSyncTv"));
                }
            }
            let (code, err) = ctx
                .api(
                    "POST",
                    &format!("/user/{uid}/settings/main"),
                    Some(&payload),
                )
                .await;
            let mut response = if (200..300).contains(&code) {
                back_with(
                    &here,
                    "success",
                    &tt!(lang, &format!("{scope}.toastSettingsSuccess")),
                )
            } else if err["message"] == "INVALID_EMAIL" {
                back_with(
                    &here,
                    "error",
                    &tt!(
                        lang,
                        &format!(
                            "{scope}.{}",
                            if email.is_empty() {
                                "toastSettingsFailureEmailEmpty"
                            } else {
                                "toastSettingsFailureEmail"
                            }
                        )
                    ),
                )
            } else {
                back_with(
                    &here,
                    "error",
                    &tt!(lang, &format!("{scope}.toastSettingsFailure")),
                )
            };
            // Your own language takes effect at once, as Seerr's setLocale does
            if (200..300).contains(&code) && w.own {
                let locale = sent.text("locale");
                let value = if locale.is_empty() {
                    ctx.app.settings.locale()
                } else {
                    locale
                };
                if let Ok(v) =
                    format!("locale={value}; Path=/; Max-Age=31536000; SameSite=Lax").parse()
                {
                    response
                        .headers_mut()
                        .append(axum::http::header::SET_COOKIE, v);
                }
            }
            return response;
        }
    }
    let str_of = |k: &str| data[k].as_str().unwrap_or("").to_string();
    let display = if data["username"] != w.user["email"] {
        str_of("username")
    } else {
        String::new()
    };
    let email = data["email"]
        .as_str()
        .filter(|e| e.contains('@'))
        .unwrap_or("")
        .to_string();
    let warn_email = w.user["warnings"]
        .as_array()
        .is_some_and(|w| w.iter().any(|x| x == "userEmailRequired"));
    let default_locale = ctx.app.settings.locale();
    let default_name = forms::locales()
        .iter()
        .find(|(c, _)| *c == default_locale)
        .map(|(_, n)| *n)
        .unwrap_or("English");
    let manage_quota =
        me_has(&ctx, &[P::ManageUsers], Check::And) && !w.has(&[P::ManageUsers], Check::And);
    let movie_on = !data["movieQuotaLimit"].is_null() && !data["movieQuotaDays"].is_null();
    let tv_on = !data["tvQuotaLimit"].is_null() && !data["tvQuotaDays"].is_null();
    let pick = |on: bool, own: &str, global: &str| {
        if on {
            data[own].as_i64()
        } else {
            data[global].as_i64()
        }
    };
    let role = if uid == 1 {
        tt!(lang, &format!("{scope}.owner"))
    } else if w.has(&[P::Admin], Check::And) {
        tt!(lang, &format!("{scope}.admin"))
    } else {
        tt!(lang, &format!("{scope}.user"))
    };
    let plex_link = PreEscaped("<a href=\"https://support.plex.tv/articles/universal-watchlist/\" class=\"text-white underline transition duration-300\" target=\"_blank\" rel=\"noreferrer\">".to_string());
    let discover_region = forms::region_select(
        &ctx,
        "discoverRegion",
        &str_of("discoverRegion"),
        true,
        false,
        false,
        false,
    )
    .await;
    let streaming_region = forms::region_select(
        &ctx,
        "streamingRegion",
        &str_of("streamingRegion"),
        true,
        true,
        true,
        false,
    )
    .await;
    let languages = forms::language_select(
        &ctx,
        "originalLanguage",
        &str_of("originalLanguage"),
        true,
        false,
    )
    .await;
    let quota_row = |kind: &str,
                     label_key: &str,
                     on: bool,
                     limit_field: &str,
                     days_field: &str,
                     global_limit: &str,
                     global_days: &str| {
        let override_id = format!("{kind}QuotaOverride");
        let box_id = format!("{kind}-quota");
        html! {
            div class="form-row" {
                label for=(limit_field) class="text-label" { span { (t!(lang, &format!("{scope}.{label_key}"))) } }
                div class="form-input-area" {
                    div class="flex flex-col" {
                        div class="mb-4 flex items-center" {
                            input type="checkbox" id=(override_id) name=(override_id) checked[on] data-enables={ "#" (box_id) };
                            label for=(override_id) class="mb-0 ml-2 font-normal text-gray-300" { (t!(lang, &format!("{scope}.enableOverride"))) }
                        }
                        div id=(box_id) {
                            (forms::quota_selector(&ctx, if kind == "movie" { "movie" } else { "tv" }, limit_field, days_field,
                                pick(on, limit_field, global_limit).unwrap_or(0), pick(on, days_field, global_days).unwrap_or(7), !on))
                        }
                    }
                }
            }
        }
    };
    let type_badge = match user_type {
        1 => badges::badge(
            BadgeKind::Warning,
            None,
            "",
            t!(lang, &format!("{scope}.plexuser")),
        ),
        2 => badges::badge(
            BadgeKind::Default,
            None,
            "",
            t!(lang, &format!("{scope}.localuser")),
        ),
        4 => badges::badge(
            BadgeKind::Success,
            None,
            "",
            t!(
                lang,
                &format!("{scope}.mediaServerUser"),
                mediaServerName = "Emby"
            ),
        ),
        3 => badges::badge(
            BadgeKind::Default,
            None,
            "",
            t!(
                lang,
                &format!("{scope}.mediaServerUser"),
                mediaServerName = "Jellyfin"
            ),
        ),
        _ => html! {},
    };
    let inner = html! {
        (heading(t!(lang, &format!("{scope}.generalsettings")), None))
        (settings_form(&ctx, &here, html! {
            div class="form-row" {
                span class="group-label sm:mt-2" { (t!(lang, &format!("{scope}.accounttype"))) }
                div class="mb-1 text-sm font-medium leading-5 text-gray-400 sm:mt-2" { div class="flex max-w-lg items-center" { (type_badge) } }
            }
            div class="form-row" {
                span class="group-label sm:mt-2" { (t!(lang, &format!("{scope}.role"))) }
                div class="mb-1 text-sm font-medium leading-5 text-gray-400 sm:mt-2" { div class="flex max-w-lg items-center" { (role) } }
            }
            (forms::row(t!(lang, &format!("{scope}.displayName")), Some("displayName"), false, None, forms::input(Input {
                placeholder: w.user["jellyfinUsername"].as_str().or(w.user["plexUsername"].as_str()).or(w.user["email"].as_str()),
                ..Input::new("displayName", &display)
            })))
            (forms::row(t!(lang, &format!("{scope}.email")), Some("email"), warn_email, None, forms::input(Input {
                placeholder: Some("example@domain.com"),
                disabled: w.user["plexUsername"].as_str().is_some_and(|p| !p.is_empty()),
                extra_class: if warn_email { "border-2 border-red-400 focus:border-blue-600" } else { "" },
                error: email_error.as_deref(),
                inputmode: Some("email"),
                ..Input::new("email", &email)
            })))
            (forms::row(t!(lang, &format!("{scope}.applanguage")), Some("locale"), false, None, html! {
                div class="form-input-field" {
                    select id="locale" name="locale" {
                        option value="" lang=(lang) selected[str_of("locale").is_empty()] { (t!(lang, &format!("{scope}.languageDefault"), language = default_name)) }
                        @for (code, name) in forms::locales() {
                            option value=(code) lang=(code) selected[str_of("locale") == code] { (name) }
                        }
                    }
                }
            }))
            (forms::row(t!(lang, &format!("{scope}.discoverRegion")), Some("discoverRegion"), false, Some(t!(lang, &format!("{scope}.discoverRegionTip"))),
                html! { div class="form-input-field relative z-[22]" { (discover_region) } }))
            (forms::row(t!(lang, &format!("{scope}.originallanguage")), Some("originalLanguage"), false, Some(t!(lang, &format!("{scope}.originallanguageTip"))),
                html! { div class="form-input-field relative z-[21]" { (languages) } }))
            (forms::row(t!(lang, &format!("{scope}.streamingRegion")), Some("streamingRegion"), false, Some(t!(lang, &format!("{scope}.streamingRegionTip"))),
                html! { div class="form-input-field relative z-20" { (streaming_region) } }))
            @if manage_quota {
                (quota_row("movie", "movierequestlimit", movie_on, "movieQuotaLimit", "movieQuotaDays", "globalMovieQuotaLimit", "globalMovieQuotaDays"))
                (quota_row("tv", "seriesrequestlimit", tv_on, "tvQuotaLimit", "tvQuotaDays", "globalTvQuotaLimit", "globalTvQuotaDays"))
            }
            @if w.has(&[P::AutoRequest, P::AutoRequestMovie], Check::Or) && user_type == 1 {
                (forms::checkbox_row("watchlistSyncMovies", data["watchlistSyncMovies"] == true, false, t!(lang, &format!("{scope}.plexwatchlistsyncmovies")),
                    Some(crate::i18n::html(lang, &format!("{scope}.plexwatchlistsyncmoviestip"), &[("PlexWatchlistSupportLink", plex_link.clone().into())]))))
            }
            @if w.has(&[P::AutoRequest, P::AutoRequestTv], Check::Or) && user_type == 1 {
                (forms::checkbox_row("watchlistSyncTv", data["watchlistSyncTv"] == true, false, t!(lang, &format!("{scope}.plexwatchlistsyncseries")),
                    Some(crate::i18n::html(lang, &format!("{scope}.plexwatchlistsyncseriestip"), &[("PlexWatchlistSupportLink", plex_link.clone().into())]))))
            }
            (forms::save_bar(&ctx, html! {}))
        }))
    };
    settings_page(&ctx, &w, &tt!(lang, &format!("{scope}.general")), inner).await
}

pub async fn my_general(ctx: Ctx) -> Response {
    general(ctx, None, None).await
}
pub async fn my_general_post(ctx: Ctx, body: String) -> Response {
    general(ctx, None, Some(body)).await
}
pub async fn user_general(ctx: Ctx, Path(id): Path<String>) -> Response {
    general(ctx, Some(id), None).await
}
pub async fn user_general_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    general(ctx, Some(id), Some(body)).await
}

// ---------------------------------------------------------------- password

async fn password(ctx: Ctx, id: Option<String>, body: Option<String>) -> Response {
    let w = match settings_whose(&ctx, id).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings.UserPasswordChange";
    let uid = w.id();
    let me = my_id(&ctx);
    let Some(data) = ctx.get(&format!("/user/{uid}/settings/password")).await else {
        return widgets::error_page(&ctx, 500);
    };
    let title = tt!(lang, &format!("{scope}.password"));
    if me != uid && w.has(&[P::Admin], Check::And) && me != 1 {
        let inner = html! {
            (heading(html! { (title) }, None))
            (widgets::alert("error", Some(t!(lang, &format!("{scope}.nopermissionDescription"))), None))
        };
        return settings_page(&ctx, &w, &title, inner).await;
    }
    let has_password = data["hasPassword"] == true;
    let own = me == uid;
    let (mut e_current, mut e_new, mut e_confirm) = (None, None, None);
    if let Some(body) = &body {
        let sent = Sent::parse(body);
        let (current, new, confirm) = (
            sent.text("currentPassword"),
            sent.text("newPassword"),
            sent.text("confirmPassword"),
        );
        if has_password && own && current.is_empty() {
            e_current = Some(tt!(lang, &format!("{scope}.validationCurrentPassword")));
        }
        if new.is_empty() {
            e_new = Some(tt!(lang, &format!("{scope}.validationNewPassword")));
        } else if new.chars().count() < 8 {
            e_new = Some(tt!(lang, &format!("{scope}.validationNewPasswordLength")));
        }
        if confirm.is_empty() {
            e_confirm = Some(tt!(lang, &format!("{scope}.validationConfirmPassword")));
        } else if confirm != new {
            e_confirm = Some(tt!(lang, &format!("{scope}.validationConfirmPasswordSame")));
        }
        if e_current.is_none() && e_new.is_none() && e_confirm.is_none() {
            let payload = json!({ "currentPassword": current, "newPassword": new, "confirmPassword": confirm });
            let code = ctx
                .api(
                    "POST",
                    &format!("/user/{uid}/settings/password"),
                    Some(&payload),
                )
                .await
                .0;
            return if (200..300).contains(&code) {
                back_with(
                    &ctx.path,
                    "success",
                    &tt!(lang, &format!("{scope}.toastSettingsSuccess")),
                )
            } else {
                back_with(
                    &ctx.path,
                    "error",
                    &tt!(
                        lang,
                        &format!(
                            "{scope}.{}",
                            if has_password && own {
                                "toastSettingsFailureVerifyCurrent"
                            } else {
                                "toastSettingsFailure"
                            }
                        )
                    ),
                )
            };
        }
    }
    let app_title = ctx.app.settings.application_title();
    let inner = html! {
        (heading(html! { (title) }, Some(t!(lang, &format!("{scope}.localPasswordDescription"), applicationTitle = app_title.as_str()))))
        (settings_form(&ctx, &ctx.path, html! {
            @if !has_password {
                (widgets::alert("warning", Some(t!(lang, &format!("{scope}.{}", if own { "noPasswordSetOwnAccount" } else { "noPasswordSet" }))), None))
            }
            @if has_password && own {
                div class="form-row pb-6" {
                    label for="currentPassword" class="text-label" { (t!(lang, &format!("{scope}.currentpassword"))) }
                    div class="form-input-area" { (forms::sensitive(&ctx, "currentPassword", "currentPassword", "", "current-password", e_current.as_deref(), false)) }
                }
            }
            (forms::row(t!(lang, &format!("{scope}.newpassword")), Some("newPassword"), false, None,
                forms::sensitive(&ctx, "newPassword", "newPassword", "", "new-password", e_new.as_deref(), false)))
            (forms::row(t!(lang, &format!("{scope}.confirmpassword")), Some("confirmPassword"), false, None,
                forms::sensitive(&ctx, "confirmPassword", "confirmPassword", "", "new-password", e_confirm.as_deref(), false)))
            (forms::save_bar(&ctx, html! {}))
        }))
    };
    settings_page(&ctx, &w, &title, inner).await
}

pub async fn my_password(ctx: Ctx) -> Response {
    password(ctx, None, None).await
}
pub async fn my_password_post(ctx: Ctx, body: String) -> Response {
    password(ctx, None, Some(body)).await
}
pub async fn user_password(ctx: Ctx, Path(id): Path<String>) -> Response {
    password(ctx, Some(id), None).await
}
pub async fn user_password_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    password(ctx, Some(id), Some(body)).await
}

// ---------------------------------------------------------------- permissions

async fn permissions_page(ctx: Ctx, id: Option<String>, body: Option<String>) -> Response {
    let w = match settings_whose(&ctx, id).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings.UserPermissions";
    let uid = w.id();
    let me = my_id(&ctx);
    let title = tt!(lang, &format!("{scope}.permissions"));
    if !me_has(&ctx, &[P::ManageUsers], Check::And) {
        return Redirect::temporary("/").into_response();
    }
    let Some(data) = ctx.get(&format!("/user/{uid}/settings/permissions")).await else {
        return widgets::error_page(&ctx, 500);
    };
    if me != 1 && me == uid {
        let inner = html! {
            (heading(html! { (title) }, None))
            (widgets::alert("error", Some(t!(lang, &format!("{scope}.unauthorizedDescription"))), None))
        };
        return settings_page(&ctx, &w, &title, inner).await;
    }
    let who = Editing {
        acting_owner: me == 1,
        editing_owner: uid == 1,
    };
    if let Some(body) = &body {
        let sent = Sent::parse(body);
        let value = permissions_sent(&ctx, &sent, &who);
        let code = ctx
            .api(
                "POST",
                &format!("/user/{uid}/settings/permissions"),
                Some(&json!({ "permissions": value })),
            )
            .await
            .0;
        return if (200..300).contains(&code) {
            back_with(
                &ctx.path,
                "success",
                &tt!(lang, &format!("{scope}.toastSettingsSuccess")),
            )
        } else {
            back_with(
                &ctx.path,
                "error",
                &tt!(lang, &format!("{scope}.toastSettingsFailure")),
            )
        };
    }
    let inner = html! {
        (heading(html! { (title) }, None))
        (settings_form(&ctx, &ctx.path, html! {
            div class="max-w-3xl" { (permission_edit(&ctx, data["permissions"].as_i64().unwrap_or(0), &who)) }
            (forms::save_bar(&ctx, html! {}))
        }))
    };
    settings_page(&ctx, &w, &title, inner).await
}

pub async fn my_permissions(ctx: Ctx) -> Response {
    permissions_page(ctx, None, None).await
}
pub async fn my_permissions_post(ctx: Ctx, body: String) -> Response {
    permissions_page(ctx, None, Some(body)).await
}
pub async fn user_permissions(ctx: Ctx, Path(id): Path<String>) -> Response {
    permissions_page(ctx, Some(id), None).await
}
pub async fn user_permissions_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    permissions_page(ctx, Some(id), Some(body)).await
}

// ---------------------------------------------------------------- linked accounts

async fn linked(ctx: Ctx, id: Option<String>) -> Response {
    let w = match settings_whose(&ctx, id).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings.UserLinkedAccountsSettings";
    let uid = w.id();
    let me = my_id(&ctx);
    let title = tt!(lang, &format!("{scope}.linkedAccounts"));
    if me != uid && w.has(&[P::Admin], Check::And) && me != 1 {
        let inner = html! {
            (heading(html! { (title) }, None))
            (widgets::alert("error", Some(t!(lang, &format!("{scope}.noPermissionDescription"))), None))
        };
        return settings_page(&ctx, &w, &title, inner).await;
    }
    let password_info = ctx
        .get(&format!("/user/{uid}/settings/password"))
        .await
        .unwrap_or(Value::Null);
    let user_type = w.user["userType"].as_i64().unwrap_or(0);
    let mut accounts: Vec<(&str, String)> = Vec::new();
    let s = |k: &str| {
        w.user[k]
            .as_str()
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    if user_type == 1
        && let Some(u) = s("plexUsername")
    {
        accounts.push(("Plex", u));
    }
    if user_type == 4
        && let Some(u) = s("jellyfinUsername")
    {
        accounts.push(("Emby", u));
    }
    if user_type == 3
        && let Some(u) = s("jellyfinUsername")
    {
        accounts.push(("Jellyfin", u));
    }
    let server = ctx.app.settings.media_server();
    use crate::settings::MediaServerType as M;
    let linkable: Vec<(&str, String)> = [
        (
            "Plex",
            format!("{}/settings/linked-accounts/plex", w.base),
            server != M::Plex || accounts.iter().any(|a| a.0 == "Plex"),
        ),
        (
            "Jellyfin",
            format!("{}/settings/linked-accounts/jellyfin", w.base),
            server != M::Jellyfin || accounts.iter().any(|a| a.0 == "Jellyfin"),
        ),
        (
            "Emby",
            format!("{}/settings/linked-accounts/jellyfin", w.base),
            server != M::Emby || accounts.iter().any(|a| a.0 == "Emby"),
        ),
    ]
    .into_iter()
    .filter(|l| !l.2)
    .map(|l| (l.0, l.1))
    .collect();
    let unlink = uid != 1 && password_info["hasPassword"] == true;
    let error = ctx.query_param("error");
    let app_title = ctx.app.settings.application_title();
    let inner = html! {
        div class="mb-6 flex items-end justify-between" {
            div {
                h2 class="heading" { (title) }
                p class="description" { (t!(lang, &format!("{scope}.linkedAccountsHint"), applicationName = app_title.as_str())) }
            }
            @if me == uid && !linkable.is_empty() {
                details class="relative z-10" data-menu {
                    summary class="button-md inline-flex h-full cursor-pointer list-none items-center space-x-2 rounded-md border border-gray-600 bg-transparent px-4 py-2 text-sm font-medium leading-5 text-white transition duration-150 ease-in-out hover:border-gray-200 focus:border-gray-100" {
                        span { "Link Account" }
                        (icons::solid(solid::CHEVRON_DOWN, "h-5 w-5"))
                    }
                    div class="absolute right-0 z-40 -mr-1 mt-2 w-56 origin-top-right rounded-md border border-gray-700 bg-gray-800/80 p-1 shadow-lg backdrop-blur" {
                        div class="py-1" {
                            @for (name, href) in &linkable {
                                a href=(href) class="button-md flex cursor-pointer items-center rounded bg-indigo-600 px-4 py-2 text-sm leading-5 text-white hover:bg-indigo-500 focus:text-white focus:outline-none" { (name) }
                            }
                        }
                    }
                }
            }
        }
        @if let Some(e) = error {
            (widgets::alert("error", Some(html! { (e) }), None))
        }
        @if !accounts.is_empty() {
            ul class="space-y-4" {
                @for (kind, username) in &accounts {
                    li class="flex items-center gap-4 overflow-hidden rounded-lg bg-gray-800/50 px-4 py-5 shadow ring-1 ring-gray-700 sm:p-6" {
                        div class="w-12" {
                            @match *kind {
                                "Plex" => div class="flex aspect-square h-full items-center justify-center rounded-full bg-neutral-800" { (widgets::logo("services/plex.svg", "w-9")) },
                                "Emby" => (widgets::logo("services/emby.svg", "w-full")),
                                _ => (widgets::logo("services/jellyfin.svg", "w-full")),
                            }
                        }
                        div {
                            div class="truncate text-sm font-bold text-gray-300" { (kind) }
                            div class="text-xl font-semibold text-white" { (username) }
                        }
                        div class="flex-grow" {}
                        @if unlink {
                            (super::manage::confirm_button(&ctx, "unlink-account", &[
                                ("id", uid.to_string()),
                                ("account", if *kind == "Plex" { "plex".into() } else { "jellyfin".into() }),
                            ], &ctx.path, html! { (icons::line(outline::TRASH, "")) span { (t!(lang, "i18n.delete")) } }, ""))
                        }
                    }
                }
            }
        } @else {
            div class="mt-4 text-center md:py-12" {
                h3 class="text-lg font-semibold text-gray-400" { (t!(lang, &format!("{scope}.noLinkedAccounts"))) }
            }
        }
    };
    settings_page(&ctx, &w, &title, inner).await
}

pub async fn my_linked(ctx: Ctx) -> Response {
    linked(ctx, None).await
}
pub async fn user_linked(ctx: Ctx, Path(id): Path<String>) -> Response {
    linked(ctx, Some(id)).await
}

/// LinkJellyfinModal, as a page
async fn link_jellyfin(ctx: Ctx, id: Option<String>, body: Option<String>) -> Response {
    let w = match settings_whose(&ctx, id).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings.LinkJellyfinModal";
    let server = if matches!(
        ctx.app.settings.media_server(),
        crate::settings::MediaServerType::Emby
    ) {
        "Emby"
    } else {
        "Jellyfin"
    };
    let app_title = ctx.app.settings.application_title();
    let back = format!("{}/settings/linked-accounts", w.base);
    let me = my_id(&ctx);
    let sent = Sent::parse(body.as_deref().unwrap_or(""));
    let (mut e_user, mut e_pass, mut error) = (None, None, None);
    if body.is_some() {
        if sent.text("username").is_empty() {
            e_user = Some(tt!(lang, &format!("{scope}.usernameRequired")));
        }
        if sent.text("password").is_empty() {
            e_pass = Some(tt!(lang, &format!("{scope}.passwordRequired")));
        }
        if e_user.is_none() && e_pass.is_none() {
            let payload =
                json!({ "username": sent.text("username"), "password": sent.text("password") });
            match ctx
                .api(
                    "POST",
                    &format!("/user/{me}/settings/linked-accounts/jellyfin"),
                    Some(&payload),
                )
                .await
                .0
            {
                200..=299 => return see_other(&back, &[]),
                401 => {
                    error = Some(tt!(
                        lang,
                        &format!("{scope}.errorUnauthorized"),
                        mediaServerName = server
                    ))
                }
                422 => {
                    error = Some(tt!(
                        lang,
                        &format!("{scope}.errorExists"),
                        applicationName = app_title.as_str()
                    ))
                }
                _ => error = Some(tt!(lang, &format!("{scope}.errorUnknown"))),
            }
        }
    }
    let dialog = widgets::Dialog {
        title: Some(tt!(
            lang,
            &format!("{scope}.title"),
            mediaServerName = server
        )),
        subtitle: None,
        backdrop: None,
        action: ctx.path.clone(),
        body: html! {
            (t!(lang, &format!("{scope}.description"), mediaServerName = server, applicationName = app_title.as_str()))
            @if let Some(e) = &error { div class="mt-2" { (widgets::alert("error", None, Some(html! { (e) }))) } }
            label for="username" class="text-label" { (t!(lang, &format!("{scope}.username"))) }
            div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
                div class="flex rounded-md shadow-sm" {
                    input id="username" name="username" type="text" value=(sent.text("username")) placeholder=(tt!(lang, &format!("{scope}.username")))
                        aria-invalid=[e_user.is_some().then_some("true")];
                }
                (forms::error("username", e_user.as_deref()))
            }
            label for="password" class="text-label" { (t!(lang, &format!("{scope}.password"))) }
            div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
                div class="flex rounded-md shadow-sm" {
                    input id="password" name="password" type="password" placeholder=(tt!(lang, &format!("{scope}.password")))
                        aria-invalid=[e_pass.is_some().then_some("true")];
                }
                (forms::error("password", e_pass.as_deref()))
            }
            @if server == "Jellyfin" {
                a href={ (w.base) "/settings/linked-accounts/quickconnect" } class="mt-2 inline-block text-sm text-indigo-400 hover:underline" { (t!(lang, &format!("{scope}.quickConnect"))) }
            }
        },
        ok: Some(widgets::DialogButton {
            text: tt!(lang, &format!("{scope}.save")),
            look: Look::Primary,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: None,
        tertiary: None,
        cancel: Some(widgets::DialogButton {
            text: tt!(lang, "i18n.cancel"),
            look: Look::Default,
            op: None,
            href: Some(back.clone()),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.title"), mediaServerName = server),
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn my_link_jellyfin(ctx: Ctx) -> Response {
    link_jellyfin(ctx, None, None).await
}
pub async fn my_link_jellyfin_post(ctx: Ctx, body: String) -> Response {
    link_jellyfin(ctx, None, Some(body)).await
}

/// LinkJellyfinQuickConnectModal, as a page
async fn link_quick_connect(ctx: Ctx, body: Option<String>) -> Response {
    let w = match settings_whose(&ctx, None).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings.LinkJellyfinQuickConnectModal";
    let server = if matches!(
        ctx.app.settings.media_server(),
        crate::settings::MediaServerType::Jellyfin
    ) {
        "Jellyfin"
    } else {
        "Emby"
    };
    let back = format!("{}/settings/linked-accounts", w.base);
    if let Some(body) = &body {
        let sent = Sent::parse(body);
        let payload = json!({ "secret": sent.text("secret") });
        return match ctx
            .api(
                "POST",
                &format!(
                    "/user/{}/settings/linked-accounts/jellyfin/quickconnect",
                    w.id()
                ),
                Some(&payload),
            )
            .await
        {
            (200..=299, _) => see_other(&back, &[]),
            (_, e) => see_other(
                &format!(
                    "{back}?error={}",
                    urlencoding::encode(
                        e["message"].as_str().unwrap_or("An unknown error occurred")
                    )
                ),
                &[],
            ),
        };
    }
    let (code, started) = ctx
        .api("POST", "/auth/jellyfin/quickconnect/initiate", None)
        .await;
    if !(200..300).contains(&code) {
        return see_other(
            &format!("{}/settings/linked-accounts/jellyfin", w.base),
            &[],
        );
    }
    let dialog = widgets::Dialog {
        title: Some(tt!(
            lang,
            &format!("{scope}.title"),
            mediaServerName = server
        )),
        subtitle: Some(tt!(lang, &format!("{scope}.subtitle"))),
        backdrop: None,
        action: ctx.path.clone(),
        body: html! {
            p class="text-gray-300" id="qc-instructions" { (t!(lang, &format!("{scope}.instructions"), mediaServerName = server)) }
            p class="my-6 text-center font-mono text-4xl font-bold tracking-widest text-white" aria-describedby="qc-instructions" { (started["code"].as_str().unwrap_or("")) }
            input type="hidden" name="secret" value=(started["secret"].as_str().unwrap_or(""));
        },
        ok: Some(widgets::DialogButton {
            text: tt!(lang, "rust.quickConnect.done"),
            look: Look::Primary,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: None,
        tertiary: None,
        cancel: Some(widgets::DialogButton {
            text: tt!(lang, &format!("{scope}.usePassword")),
            look: Look::Default,
            op: None,
            href: Some(format!("{}/settings/linked-accounts/jellyfin", w.base)),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.title"), mediaServerName = server),
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn my_quick_connect(ctx: Ctx) -> Response {
    link_quick_connect(ctx, None).await
}
pub async fn my_quick_connect_post(ctx: Ctx, body: String) -> Response {
    link_quick_connect(ctx, Some(body)).await
}

const LINK_PIN_COOKIE: &str = "seerr-link-plex";

/// Linking a Plex account: sign in on plex.tv, then come back
pub async fn my_link_plex(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let client_id = ctx.app.settings.str("/clientId");
    match crate::servers::plextv::create_pin(&ctx.app.http, &client_id).await {
        Ok(pin) => {
            let back = format!(
                "{}/profile/settings/linked-accounts/plex/done",
                ctx.origin()
            );
            let cookie = format!(
                "{LINK_PIN_COOKIE}={}; Path=/profile/settings/linked-accounts; Max-Age=900; HttpOnly; SameSite=Lax",
                pin.id
            );
            see_other(
                &crate::servers::plextv::auth_url(&client_id, &pin.code, &back),
                &[cookie],
            )
        }
        Err(_) => see_other(
            "/profile/settings/linked-accounts?error=Unable+to+connect+to+Plex+using+your+credentials",
            &[],
        ),
    }
}

pub async fn my_link_plex_done(ctx: Ctx) -> Response {
    let Ok(me) = ctx.guard().map(|u| u.id) else {
        return see_other("/login", &[]);
    };
    let lang = ctx.lang();
    let scope = "components.UserProfile.UserSettings.UserLinkedAccountsSettings";
    let back = "/profile/settings/linked-accounts";
    let clear = format!("{LINK_PIN_COOKIE}=; Path=/profile/settings/linked-accounts; Max-Age=0");
    let Some(id) =
        crate::auth::cookie(&ctx.headers, LINK_PIN_COOKIE).and_then(|v| v.parse::<i64>().ok())
    else {
        return see_other(back, &[]);
    };
    let client_id = ctx.app.settings.str("/clientId");
    let error = match crate::servers::plextv::check_pin(&ctx.app.http, &client_id, id).await {
        Ok(Some(token)) => match ctx
            .api(
                "POST",
                &format!("/user/{me}/settings/linked-accounts/plex"),
                Some(&json!({ "authToken": token })),
            )
            .await
            .0
        {
            200..=299 => return see_other(back, &[clear]),
            401 => tt!(lang, &format!("{scope}.plexErrorUnauthorized")),
            422 => tt!(lang, &format!("{scope}.plexErrorExists")),
            _ => tt!(lang, &format!("{scope}.errorUnknown")),
        },
        _ => tt!(lang, &format!("{scope}.errorUnknown")),
    };
    see_other(
        &format!("{back}?error={}", urlencoding::encode(&error)),
        &[clear],
    )
}

// ---------------------------------------------------------------- notifications

const AGENTS: [&str; 6] = [
    "email",
    "webpush",
    "discord",
    "pushbullet",
    "pushover",
    "telegram",
];

/// NotificationTypeSelector
pub fn notification_types(
    ctx: &Ctx,
    user: Option<&Value>,
    enabled: i64,
    current: i64,
    error: Option<&str>,
) -> Markup {
    let lang = ctx.lang();
    let scope = "components.NotificationTypeSelector";
    let perms = user.map(|u| u["permissions"].as_i64().unwrap_or(0));
    let has = |list: &[P], check: Check| perms.is_some_and(|p| permissions::has(list, p, check));
    let movie4k = super::titles::four_k_enabled(ctx, "movie");
    let series4k = super::titles::four_k_enabled(ctx, "tv");
    let all_auto = user.is_some()
        && (has(&[P::ManageRequests], Check::And)
            || !has(
                &[
                    P::Request,
                    P::RequestMovie,
                    P::RequestTv,
                    P::Request4k,
                    P::Request4kMovie,
                    P::Request4kTv,
                ],
                Check::Or,
            )
            || ((!has(&[P::Request, P::RequestMovie], Check::Or)
                || has(&[P::AutoApprove, P::AutoApproveMovie], Check::Or))
                && (!has(&[P::Request, P::RequestTv], Check::Or)
                    || has(&[P::AutoApprove, P::AutoApproveTv], Check::Or))
                && (!movie4k
                    || !has(&[P::Request4k, P::Request4kMovie], Check::Or)
                    || has(&[P::AutoApprove4k, P::AutoApprove4kMovie], Check::Or))
                && (!series4k
                    || !has(&[P::Request4k, P::Request4kTv], Check::Or)
                    || has(&[P::AutoApprove4k, P::AutoApprove4kTv], Check::Or))));
    let u = user.is_some();
    let manage_issues = has(&[P::ManageIssues], Check::And);
    let issues_hidden = u && !has(&[P::ManageIssues, P::CreateIssues], Check::Or);
    let issue_desc = |key: &str| {
        if !u {
            format!("{key}Description")
        } else if manage_issues {
            format!("admin{key}Description")
        } else {
            format!("user{key}Description")
        }
    };
    let plain_desc = |key: &str| {
        if u {
            format!("user{key}Description")
        } else {
            format!("{key}Description")
        }
    };
    let syncing = user.is_some_and(|u| {
        u["settings"]["watchlistSyncMovies"] == true || u["settings"]["watchlistSyncTv"] == true
    });
    // (id, name key, description key, value, hidden, notifies the user)
    let types: Vec<(&str, String, String, i64, bool, bool)> = vec![
        (
            "media-auto-requested",
            "mediaautorequested".into(),
            "mediaautorequestedDescription".into(),
            4096,
            !u || !syncing
                || !has(
                    &[P::AutoRequest, P::AutoRequestMovie, P::AutoRequestTv],
                    Check::Or,
                ),
            true,
        ),
        (
            "media-requested",
            "mediarequested".into(),
            plain_desc("mediarequested"),
            2,
            u && !has(&[P::ManageRequests], Check::And),
            false,
        ),
        (
            "media-auto-approved",
            "mediaAutoApproved".into(),
            plain_desc("mediaAutoApproved"),
            128,
            u && !has(&[P::ManageRequests], Check::And),
            false,
        ),
        (
            "media-approved",
            "mediaapproved".into(),
            plain_desc("mediaapproved"),
            4,
            all_auto,
            true,
        ),
        (
            "media-declined",
            "mediadeclined".into(),
            plain_desc("mediadeclined"),
            64,
            all_auto,
            true,
        ),
        (
            "media-available",
            "mediaavailable".into(),
            plain_desc("mediaavailable"),
            8,
            false,
            true,
        ),
        (
            "media-failed",
            "mediafailed".into(),
            plain_desc("mediafailed"),
            16,
            u && !has(&[P::ManageRequests], Check::And),
            false,
        ),
        (
            "issue-created",
            "issuecreated".into(),
            plain_desc("issuecreated"),
            256,
            u && !manage_issues,
            false,
        ),
        (
            "issue-comment",
            "issuecomment".into(),
            issue_desc("issuecomment"),
            512,
            issues_hidden,
            !(!u || manage_issues),
        ),
        (
            "issue-resolved",
            "issueresolved".into(),
            issue_desc("issueresolved"),
            1024,
            issues_hidden,
            !(!u || manage_issues),
        ),
        (
            "issue-reopened",
            "issuereopened".into(),
            issue_desc("issuereopened"),
            2048,
            issues_hidden,
            !(!u || manage_issues),
        ),
    ];
    let enabled_has = |v: i64| v == 0 || ((enabled | 32) & v) != 0;
    let mut shown: Vec<_> = types
        .into_iter()
        .filter(|t| !t.4 && enabled_has(t.3))
        .collect();
    if u {
        // lodash's sortBy with "hasNotifyUser": false first, keeping the order
        shown.sort_by_key(|t| t.5);
    }
    if shown.is_empty() {
        return html! {};
    }
    let checked = |v: i64| ((current | 32) & v) != 0;
    html! {
        div role="group" aria-labelledby="group-label" class="form-group" {
            div class="form-row" {
                span id="group-label" class="group-label" {
                    (t!(lang, &format!("{scope}.notificationTypes")))
                    @if !u { span class="label-required" { "*" } }
                }
                div class="form-input-area" {
                    div class="max-w-lg" {
                        input type="hidden" name="typesShown" value="1";
                        @for (id, name, desc, value, _, _) in &shown {
                            div class="relative mt-4 flex items-start first:mt-0" {
                                div class="flex h-6 items-center" {
                                    input id=(id) name="types" value=(value) type="checkbox" checked[checked(*value)];
                                }
                                div class="ml-3 text-sm leading-6" {
                                    label for=(id) class="block" {
                                        div class="flex flex-col" {
                                            span class="font-medium text-white" { (t!(lang, &format!("{scope}.{name}"))) }
                                            span class="font-normal text-gray-400" { (t!(lang, &format!("{scope}.{desc}"))) }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    (forms::error("types", error))
                }
            }
        }
    }
}

/// The notification types a form sent
pub fn types_sent(sent: &Sent) -> i64 {
    sent.all("types")
        .iter()
        .filter_map(|v| v.parse::<i64>().ok())
        .fold(0, |a, v| a | v)
}

fn ext_logo(name: &str) -> Markup {
    widgets::logo(&format!("extlogos/{name}.svg"), "mr-2 h-4")
}

/// A simple reading of a browser's description, for the device list
/// The device a browser said it runs on, as ua-parser-js names it: Apple's
/// own (iPhone, iPad, Macintosh) or the model an Android phone gives
fn device_model(ua: &str) -> Option<String> {
    for (mark, name) in [
        ("iPad", "iPad"),
        ("iPhone", "iPhone"),
        ("iPod", "iPod"),
        ("Macintosh", "Macintosh"),
    ] {
        if ua.contains(mark) {
            return Some(name.to_string());
        }
    }
    static ANDROID: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"Android[^;)]*;(?:\s*[a-z]{2}[-_][a-zA-Z]{2};)?\s*([^;)]+?)(?:\s+Build/[^;)]*)?\s*[;)]").expect("valid")
    });
    ANDROID
        .captures(ua)
        .map(|c| c[1].trim().to_string())
        .filter(|m| !m.is_empty() && m != "wv" && m != "Mobile")
}

fn user_agent(
    ua: &str,
) -> (
    Option<&'static str>,
    Option<&'static str>,
    Option<&'static str>,
    bool,
) {
    let os = if ua.contains("Windows") {
        Some("Windows")
    } else if ua.contains("Android") {
        Some("Android")
    } else if ua.contains("iPhone") || ua.contains("iPad") || ua.contains("iPod") {
        Some("iOS")
    } else if ua.contains("Mac OS X") || ua.contains("Macintosh") {
        Some("macOS")
    } else if ua.contains("CrOS") {
        Some("Chrome OS")
    } else if ua.contains("Linux") {
        Some("Linux")
    } else {
        None
    };
    let browser = if ua.contains("Edg/") {
        Some("Edge")
    } else if ua.contains("OPR/") || ua.contains("Opera") {
        Some("Opera")
    } else if ua.contains("Firefox/") {
        Some("Firefox")
    } else if ua.contains("Chrome/") {
        Some("Chrome")
    } else if ua.contains("Safari/") {
        Some("Safari")
    } else {
        None
    };
    let engine = if ua.contains("Gecko/") && ua.contains("Firefox/") {
        Some("Gecko")
    } else if ua.contains("Chrome/") {
        Some("Blink")
    } else if ua.contains("AppleWebKit") {
        Some("WebKit")
    } else {
        None
    };
    let mobile = ua.contains("Mobile") || ua.contains("iPhone") || ua.contains("Android");
    (os, browser, engine, mobile)
}

async fn notifications(
    ctx: Ctx,
    id: Option<String>,
    agent: String,
    body: Option<String>,
) -> Response {
    let w = match settings_whose(&ctx, id).await {
        Ok(w) => w,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    if !AGENTS.contains(&agent.as_str()) {
        return widgets::error_page(&ctx, 404);
    }
    let scope = "components.UserProfile.UserSettings.UserNotificationSettings";
    let uid = w.id();
    let me = my_id(&ctx);
    let Some(data) = ctx
        .get(&format!("/user/{uid}/settings/notifications"))
        .await
    else {
        return widgets::error_page(&ctx, 500);
    };
    let here = ctx.path.clone();
    let types_of =
        |agent: &str, default: i64| data["notificationTypes"][agent].as_i64().unwrap_or(default);
    let all = 2 | 4 | 8 | 16 | 32 | 64 | 128 | 256 | 512 | 1024 | 2048 | 4096;
    let mut errors: Map<String, Value> = Map::new();
    if let Some(body) = &body {
        let sent = Sent::parse(body);
        if sent.get("op") == Some("webpush-delete") {
            let endpoint = sent.text("endpoint");
            let ws = "components.UserProfile.UserSettings.UserNotificationSettings.UserNotificationsWebPush";
            return match ctx
                .api(
                    "DELETE",
                    &format!(
                        "/user/{uid}/pushSubscription/{}",
                        urlencoding::encode(&endpoint)
                    ),
                    None,
                )
                .await
                .0
            {
                200..=299 => back_with(
                    &here,
                    "success",
                    &tt!(lang, &format!("{ws}.subscriptiondeleted")),
                ),
                _ => back_with(
                    &here,
                    "error",
                    &tt!(lang, &format!("{ws}.subscriptiondeleteerror")),
                ),
            };
        }
        let types = types_sent(&sent);
        let mut payload = json!({
            "pgpKey": data["pgpKey"],
            "discordIds": data["discordIds"],
            "pushbulletAccessToken": data["pushbulletAccessToken"],
            "pushoverApplicationToken": data["pushoverApplicationToken"],
            "pushoverUserKey": data["pushoverUserKey"],
            "pushoverSound": data["pushoverSound"],
            "telegramChatId": data["telegramChatId"],
            "telegramSendSilently": data["telegramSendSilently"],
            "notificationTypes": { agent.as_str(): types },
        });
        let text = |k: &str| sent.text(k);
        match agent.as_str() {
            "email" => {
                let key = text("pgpKey");
                let re = regex::Regex::new(
                    r"(?s)-----BEGIN PGP PUBLIC KEY BLOCK-----.+-----END PGP PUBLIC KEY BLOCK-----",
                )
                .expect("pattern");
                if !key.is_empty() && !re.is_match(&key) {
                    errors.insert(
                        "pgpKey".into(),
                        json!(tt!(lang, &format!("{scope}.validationPgpPublicKey"))),
                    );
                }
                payload["pgpKey"] = json!(key);
            }
            "discord" => {
                let ids: Vec<String> = sent
                    .all("discordIds")
                    .iter()
                    .map(|s| s.trim().to_string())
                    .collect();
                let re = regex::Regex::new(r"^\d{17,20}$").expect("pattern");
                if ids.iter().any(|i| !i.is_empty() && !re.is_match(i))
                    || (types != 0 && ids.iter().all(|i| i.is_empty()))
                {
                    errors.insert(
                        "discordIds".into(),
                        json!(tt!(lang, &format!("{scope}.validationDiscordId"))),
                    );
                }
                payload["discordIds"] = json!(ids);
            }
            "pushbullet" => {
                if types != 0 && text("pushbulletAccessToken").is_empty() {
                    errors.insert(
                        "pushbulletAccessToken".into(),
                        json!(tt!(
                            lang,
                            &format!("{scope}.validationPushbulletAccessToken")
                        )),
                    );
                }
                payload["pushbulletAccessToken"] = json!(text("pushbulletAccessToken"));
            }
            "pushover" => {
                let re = regex::Regex::new(r"(?i)^([a-z\d]{30}|\*{16})$").expect("pattern");
                for (field, key) in [
                    (
                        "pushoverApplicationToken",
                        "validationPushoverApplicationToken",
                    ),
                    ("pushoverUserKey", "validationPushoverUserKey"),
                ] {
                    let v = text(field);
                    if (types != 0 && v.is_empty()) || (!v.is_empty() && !re.is_match(&v)) {
                        errors.insert(field.into(), json!(tt!(lang, &format!("{scope}.{key}"))));
                    }
                    payload[field] = json!(v);
                }
                payload["pushoverSound"] = json!(text("pushoverSound"));
            }
            "telegram" => {
                let chat = text("telegramChatId");
                if (types != 0 && chat.is_empty())
                    || (!chat.is_empty()
                        && !regex::Regex::new(r"^-?\d+$")
                            .expect("pattern")
                            .is_match(&chat))
                {
                    errors.insert(
                        "telegramChatId".into(),
                        json!(tt!(lang, &format!("{scope}.validationTelegramChatId"))),
                    );
                }
                let thread = text("telegramMessageThreadId");
                if !thread.is_empty() && !thread.chars().all(|c| c.is_ascii_digit()) {
                    errors.insert(
                        "telegramMessageThreadId".into(),
                        json!(tt!(
                            lang,
                            &format!("{scope}.validationTelegramMessageThreadId")
                        )),
                    );
                }
                payload["telegramChatId"] = json!(chat);
                payload["telegramMessageThreadId"] = if thread.is_empty() {
                    Value::Null
                } else {
                    json!(thread)
                };
                payload["telegramSendSilently"] = json!(sent.checked("telegramSendSilently"));
            }
            _ => {}
        }
        if errors.is_empty() {
            let ok = (200..300).contains(
                &ctx.api(
                    "POST",
                    &format!("/user/{uid}/settings/notifications"),
                    Some(&payload),
                )
                .await
                .0,
            );
            let (saved, failed) = match agent.as_str() {
                "webpush" => (
                    "components.UserProfile.UserSettings.UserNotificationSettings.UserNotificationsWebPush.webpushsettingssaved".to_string(),
                    "components.UserProfile.UserSettings.UserNotificationSettings.UserNotificationsWebPush.webpushsettingsfailed".to_string(),
                ),
                a => (format!("{scope}.{a}settingssaved"), format!("{scope}.{a}settingsfailed")),
            };
            return if ok {
                back_with(&here, "success", &tt!(lang, &saved))
            } else {
                back_with(&here, "error", &tt!(lang, &failed))
            };
        }
    }
    let err = |k: &str| errors.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let link = |href: &str| {
        PreEscaped(format!(
            "<a href=\"{href}\" class=\"text-white underline transition duration-300\" target=\"_blank\" rel=\"noreferrer\">"
        ))
    };
    let s = |k: &str| data[k].as_str().unwrap_or("").to_string();
    let form_body = match agent.as_str() {
        "email" => html! {
            div class="form-row" {
                label for="pgpKey" class="text-label" {
                    span class="mr-2" { (t!(lang, &format!("{scope}.pgpPublicKey"))) }
                    (super::settings_pages::badge(&ctx, "advanced"))
                    span class="label-tip" { (crate::i18n::html(lang, &format!("{scope}.pgpPublicKeyTip"), &[("OpenPgpLink", link("https://www.openpgp.org/").into())])) }
                }
                div class="form-input-area" {
                    div class="form-input-field" {
                        textarea id="pgpKey" name="pgpKey" rows="10" class="rounded-l-only font-mono text-xs" style="-webkit-text-security: disc" data-masked
                            autocomplete="off" aria-invalid=[err("pgpKey").map(|_| "true")] { (s("pgpKey")) }
                        button type="button" class="input-action" aria-label=(tt!(lang, "components.Common.SensitiveInput.show")) data-reveal-area="pgpKey"
                            data-show=(tt!(lang, "components.Common.SensitiveInput.show")) data-hide=(tt!(lang, "components.Common.SensitiveInput.hide")) {
                            span data-eye-closed { (icons::solid(solid::EYE_SLASH, "")) }
                            span data-eye-open class="hidden" { (icons::solid(solid::EYE, "")) }
                        }
                    }
                    (forms::error("pgpKey", err("pgpKey").as_deref()))
                }
            }
            (notification_types(&ctx, Some(&w.user), all, types_of("email", all), None))
        },
        "discord" => {
            let ids: Vec<String> = data["discordIds"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| vec![String::new()]);
            let enabled_types = data["discordEnabledTypes"].as_i64().unwrap_or(0);
            html! {
                @if enabled_types == 0 {
                    (widgets::alert("warning", Some(t!(lang, &format!("{scope}.discordNotificationsNotEnabled"))), None))
                }
                div class="form-row" {
                    span class="group-label sm:mt-2" {
                        (t!(lang, &format!("{scope}.discordId")))
                        @if enabled_types != 0 { span class="label-required" { "*" } }
                        @if me == uid {
                            span class="label-tip" { (crate::i18n::html(lang, &format!("{scope}.discordIdTip"), &[("FindDiscordIdLink", link("https://support.discord.com/hc/en-us/articles/206346498-Where-can-I-find-my-User-Server-Message-ID-").into())])) }
                        }
                    }
                    div class="form-input-area" data-repeat="discordIds" {
                        @for id in ids.iter().chain(std::iter::once(&String::new())) {
                            div class="mb-2 flex items-center gap-2" data-repeat-row {
                                div class="form-input-field flex-1" {
                                    input name="discordIds" type="text" value=(id) placeholder=(tt!(lang, &format!("{scope}.discordIdPlaceholder"))) aria-label=(tt!(lang, &format!("{scope}.discordId")));
                                }
                                button type="button" class=(widgets::button_class(Look::Danger, Size::Sm, "")) title=(tt!(lang, &format!("{scope}.discordIdRemove"))) aria-label=(tt!(lang, &format!("{scope}.discordIdRemove"))) data-repeat-remove {
                                    span class="flex items-center" { (icons::line(outline::TRASH, "")) }
                                }
                            }
                        }
                        button type="button" class=(widgets::button_class(Look::Default, Size::Sm, "")) data-repeat-add {
                            span class="flex items-center" { (icons::line(outline::PLUS, "")) span { (t!(lang, &format!("{scope}.discordIdAdd"))) } }
                        }
                        (forms::error("discordIds", err("discordIds").as_deref()))
                    }
                }
                (notification_types(&ctx, Some(&w.user), enabled_types, enabled_types & types_of("discord", 0), None))
            }
        }
        "pushbullet" => html! {
            div class="form-row" {
                label for="pushbulletAccessToken" class="text-label" {
                    (t!(lang, &format!("{scope}.pushbulletAccessToken")))
                    span class="label-required" { "*" }
                    @if !s("pushbulletAccessToken").is_empty() {
                        span class="label-tip" { (crate::i18n::html(lang, &format!("{scope}.pushbulletAccessTokenTip"), &[("PushbulletSettingsLink", link("https://www.pushbullet.com/#settings/account").into())])) }
                    }
                }
                div class="form-input-area" {
                    (forms::sensitive(&ctx, "pushbulletAccessToken", "pushbulletAccessToken", &s("pushbulletAccessToken"), "off", err("pushbulletAccessToken").as_deref(), false))
                }
            }
            (notification_types(&ctx, Some(&w.user), all, types_of("pushbullet", 0), None))
        },
        "pushover" => {
            let sounds = if s("pushoverApplicationToken").is_empty() {
                Vec::new()
            } else {
                ctx.get(&format!(
                    "/user/{uid}/settings/notifications/pushover/sounds"
                ))
                .await
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
            };
            let app_title = ctx.app.settings.application_title();
            html! {
                div class="form-row" {
                    label for="pushoverApplicationToken" class="text-label" {
                        (t!(lang, &format!("{scope}.pushoverApplicationToken")))
                        span class="label-required" { "*" }
                        span class="label-tip" { (crate::i18n::html(lang, &format!("{scope}.pushoverApplicationTokenTip"), &[
                            ("ApplicationRegistrationLink", link("https://pushover.net/api#registration").into()),
                            ("applicationTitle", app_title.as_str().into()),
                        ])) }
                    }
                    div class="form-input-area" { (forms::input(Input { error: err("pushoverApplicationToken").as_deref(), ..Input::new("pushoverApplicationToken", &s("pushoverApplicationToken")) })) }
                }
                div class="form-row" {
                    label for="pushoverUserKey" class="checkbox-label" {
                        (t!(lang, &format!("{scope}.pushoverUserKey")))
                        span class="label-tip" { (crate::i18n::html(lang, &format!("{scope}.pushoverUserKeyTip"), &[("UsersGroupsLink", link("https://pushover.net/api#identifiers").into())])) }
                    }
                    div class="form-input-area" { (forms::input(Input { error: err("pushoverUserKey").as_deref(), ..Input::new("pushoverUserKey", &s("pushoverUserKey")) })) }
                }
                (forms::row(t!(lang, &format!("{scope}.sound")), Some("pushoverSound"), false, None, html! {
                    div class="form-input-field" {
                        select id="pushoverSound" name="pushoverSound" disabled[sounds.is_empty()] {
                            option value="" { (t!(lang, &format!("{scope}.deviceDefault"))) }
                            @for sound in &sounds {
                                option value=(sound["name"].as_str().unwrap_or("")) selected[sound["name"] == data["pushoverSound"]] { (sound["description"].as_str().unwrap_or("")) }
                            }
                        }
                    }
                }))
                (notification_types(&ctx, Some(&w.user), all, types_of("pushover", 0), None))
            }
        }
        "telegram" => {
            let bot = s("telegramBotUsername");
            html! {
                div class="form-row" {
                    label for="telegramChatId" class="text-label" {
                        (t!(lang, &format!("{scope}.telegramChatId")))
                        span class="label-required" { "*" }
                        @if !bot.is_empty() {
                            span class="label-tip" { (crate::i18n::html(lang, &format!("{scope}.telegramChatIdTipLong"), &[
                                ("TelegramBotLink", PreEscaped(format!("<a href=\"https://telegram.me/{bot}\" target=\"_blank\" rel=\"noreferrer\">")).into()),
                                ("GetIdBotLink", PreEscaped("<a href=\"https://telegram.me/get_id_bot\" target=\"_blank\" rel=\"noreferrer\">".to_string()).into()),
                            ])) }
                        }
                    }
                    div class="form-input-area" { (forms::input(Input { error: err("telegramChatId").as_deref(), ..Input::new("telegramChatId", &s("telegramChatId")) })) }
                }
                (forms::row(t!(lang, &format!("{scope}.telegramMessageThreadId")), Some("telegramMessageThreadId"), false, Some(t!(lang, &format!("{scope}.telegramMessageThreadIdTip"))),
                    forms::input(Input { error: err("telegramMessageThreadId").as_deref(), ..Input::new("telegramMessageThreadId", &data["telegramMessageThreadId"].as_str().map(str::to_string).unwrap_or_else(|| if data["telegramMessageThreadId"].is_null() { String::new() } else { data["telegramMessageThreadId"].to_string() })) })))
                (forms::checkbox_row("telegramSendSilently", data["telegramSendSilently"] == true, false, t!(lang, &format!("{scope}.sendSilently")), Some(t!(lang, &format!("{scope}.sendSilentlyDescription")))))
                (notification_types(&ctx, Some(&w.user), all, types_of("telegram", 0), None))
            }
        }
        _ => {
            html! { (notification_types(&ctx, Some(&w.user), all, types_of("webpush", all), None)) }
        }
    };
    let ws =
        "components.UserProfile.UserSettings.UserNotificationSettings.UserNotificationsWebPush";
    let devices = if agent == "webpush" {
        ctx.get(&format!("/user/{uid}/pushSubscriptions"))
            .await
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let webpush_button = html! {
        @if agent == "webpush" {
            span class="ml-3 inline-flex rounded-md shadow-sm" {
                // Turned on by the script, which does the subscribing
                button type="button" class=(widgets::button_class(Look::Primary, Size::Md, "")) data-webpush-toggle=(uid) disabled
                    data-focus-key="webpush-toggle"
                    data-class-on=(widgets::button_class(Look::Danger, Size::Md, "")) data-class-off=(widgets::button_class(Look::Primary, Size::Md, ""))
                    data-enable-text=(tt!(lang, &format!("{ws}.enablewebpush"))) data-disable-text=(tt!(lang, &format!("{ws}.disablewebpush")))
                    data-enabled-toast=(tt!(lang, &format!("{ws}.webpushhasbeenenabled"))) data-disabled-toast=(tt!(lang, &format!("{ws}.webpushhasbeendisabled")))
                    data-enable-error=(tt!(lang, &format!("{ws}.enablingwebpusherror"))) data-disable-error=(tt!(lang, &format!("{ws}.disablingwebpusherror"))) {
                    span class="flex items-center" {
                        span data-webpush-icon-on class="hidden" { (icons::line(outline::CLOUD_ARROW_DOWN, "")) }
                        span data-webpush-icon-off { (icons::line(outline::CLOUD_ARROW_UP, "")) }
                        span data-webpush-label { (t!(lang, &format!("{ws}.enablewebpush"))) }
                    }
                }
            }
        }
    };
    let tabs = vec![
        Tab {
            text: tt!(lang, &format!("{scope}.email")),
            route: format!("{}/settings/notifications/email", w.base),
            active: agent == "email",
            hidden: data["emailEnabled"] != true,
            allowed: true,
            content: Some(
                html! { span class="flex items-center" { (icons::line(outline::ENVELOPE, "mr-2 h-4")) (t!(lang, &format!("{scope}.email"))) } },
            ),
        },
        Tab {
            text: tt!(lang, &format!("{scope}.webpush")),
            route: format!("{}/settings/notifications/webpush", w.base),
            active: agent == "webpush",
            hidden: data["webPushEnabled"] != true,
            allowed: true,
            content: Some(
                html! { span class="flex items-center" { (icons::line(outline::CLOUD, "mr-2 h-4")) (t!(lang, &format!("{scope}.webpush"))) } },
            ),
        },
        Tab {
            text: "Discord".into(),
            route: format!("{}/settings/notifications/discord", w.base),
            active: agent == "discord",
            hidden: false,
            allowed: true,
            content: Some(
                html! { span class="flex items-center" { (ext_logo("discord")) "Discord" } },
            ),
        },
        Tab {
            text: "Pushbullet".into(),
            route: format!("{}/settings/notifications/pushbullet", w.base),
            active: agent == "pushbullet",
            hidden: false,
            allowed: true,
            content: Some(
                html! { span class="flex items-center" { (ext_logo("pushbullet")) "Pushbullet" } },
            ),
        },
        Tab {
            text: "Pushover".into(),
            route: format!("{}/settings/notifications/pushover", w.base),
            active: agent == "pushover",
            hidden: false,
            allowed: true,
            content: Some(
                html! { span class="flex items-center" { (ext_logo("pushover")) "Pushover" } },
            ),
        },
        Tab {
            text: "Telegram".into(),
            route: format!("{}/settings/notifications/telegram", w.base),
            active: agent == "telegram",
            hidden: data["telegramEnabled"] != true || s("telegramBotUsername").is_empty(),
            allowed: true,
            content: Some(
                html! { span class="flex items-center" { (ext_logo("telegram")) "Telegram" } },
            ),
        },
    ];
    let inner = html! {
        div class="mb-6" { h2 class="heading" { (t!(lang, &format!("{scope}.notificationsettings"))) } }
        (widgets::settings_tabs(&ctx, true, Some(&tt!(lang, &format!("{scope}.notificationsettings"))), &tabs))
        div class="section" {
            form method="post" action=(here) class="section" {
                (ctx.csrf_field())
                (form_body)
                (forms::save_bar(&ctx, webpush_button))
            }
            @if agent == "webpush" {
                div class="mb-6 mt-10" {
                    h2 class="heading" { (t!(lang, &format!("{ws}.managedevices"))) }
                    div class="section" data-devices {
                        @if devices.is_empty() {
                            (widgets::alert("info", Some(t!(lang, &format!("{ws}.nodevicestoshow"))), None))
                        }
                        @for d in &devices {
                            @let ua = d["userAgent"].as_str().unwrap_or("");
                            @let (os, browser, engine, mobile) = user_agent(ua);
                            @let endpoint = d["endpoint"].as_str().unwrap_or("");
                            div class="py-2" data-endpoint=(endpoint) {
                                div class="relative flex w-full flex-col justify-between overflow-hidden rounded-xl bg-gray-800 py-4 text-gray-400 shadow-md ring-1 ring-gray-700 xl:h-28 xl:flex-row" {
                                    div class="relative flex w-full flex-col justify-between overflow-hidden sm:flex-row" {
                                        div class="relative z-10 flex w-full items-center overflow-hidden pl-4 pr-4 sm:pr-0 xl:w-7/12 2xl:w-2/3" {
                                            div class="relative h-auto w-12 flex-shrink-0 scale-100 transform-gpu overflow-hidden rounded-md transition duration-300 hover:scale-105" {
                                                @if mobile { (icons::line(outline::DEVICE_PHONE_MOBILE, "")) } @else { (icons::line(outline::COMPUTER_DESKTOP, "")) }
                                            }
                                            div class="flex flex-col justify-center overflow-hidden pl-2 xl:pl-4" {
                                                div class="pt-0.5 text-xs font-medium text-white sm:pt-1" {
                                                    @if let Some(c) = d["createdAt"].as_str() { (badges::time(c, "date")) } @else { "N/A" }
                                                }
                                                div class="mr-2 min-w-0 truncate text-lg font-bold text-white hover:underline xl:text-xl" {
                                                    @if let Some(model) = device_model(ua) { (model) } @else { (t!(lang, &format!("{ws}.unknown"))) }
                                                }
                                            }
                                        }
                                        div class="z-10 ml-4 mt-4 flex w-full flex-col justify-center overflow-hidden pr-4 text-sm sm:ml-2 sm:mt-0 xl:flex-1 xl:pr-0" {
                                            @for (key, value) in [("operatingsystem", os), ("browser", browser), ("engine", engine)] {
                                                div class="card-field" {
                                                    span class="card-field-name" { (t!(lang, &format!("{ws}.{key}"))) }
                                                    span class="flex truncate text-sm text-gray-300" { (if ua.is_empty() { "N/A" } else { value.unwrap_or("") }) }
                                                }
                                            }
                                        }
                                    }
                                    div class="z-10 mt-4 flex w-full flex-col justify-center space-y-2 pl-4 pr-4 xl:mt-0 xl:w-96 xl:items-end xl:pl-0" {
                                        span class={ (widgets::button_class(Look::Primary, Size::Md, "hidden w-full pointer-events-none opacity-50")) } data-active-subscription {
                                            span class="flex items-center" { (icons::line(outline::LOCK_CLOSED, "")) " " span { (t!(lang, &format!("{ws}.activesubscription"))) } }
                                        }
                                        details class="group relative w-full" data-confirm data-delete-subscription {
                                            summary class=(widgets::button_class(Look::Danger, Size::Md, "relative w-full list-none overflow-hidden group-open:hidden")) {
                                                span class="flex items-center" { (icons::line(outline::TRASH, "")) span { (t!(lang, &format!("{ws}.deletesubscription"))) } }
                                            }
                                            form method="post" action=(here) class="hidden group-open:block" {
                                                (ctx.csrf_field())
                                                input type="hidden" name="op" value="webpush-delete";
                                                input type="hidden" name="endpoint" value=(endpoint);
                                                button type="submit" class=(widgets::button_class(Look::Danger, Size::Md, "w-full")) { span class="flex items-center" { (t!(lang, "i18n.areyousure")) } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    settings_page(
        &ctx,
        &w,
        &tt!(lang, &format!("{scope}.notifications")),
        inner,
    )
    .await
}

pub async fn my_notifications(ctx: Ctx, Path(agent): Path<String>) -> Response {
    notifications(ctx, None, agent, None).await
}
pub async fn my_notifications_post(ctx: Ctx, Path(agent): Path<String>, body: String) -> Response {
    notifications(ctx, None, agent, Some(body)).await
}
pub async fn user_notifications(ctx: Ctx, Path((id, agent)): Path<(String, String)>) -> Response {
    notifications(ctx, Some(id), agent, None).await
}
pub async fn user_notifications_post(
    ctx: Ctx,
    Path((id, agent)): Path<(String, String)>,
    body: String,
) -> Response {
    notifications(ctx, Some(id), agent, Some(body)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_models() {
        assert_eq!(
            super::device_model("Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36")
                .as_deref(),
            Some("Pixel 7")
        );
        assert_eq!(
            super::device_model(
                "Mozilla/5.0 (Linux; Android 12; SM-G991B Build/SP1A.210812.016; wv) AppleWebKit"
            )
            .as_deref(),
            Some("SM-G991B")
        );
        assert_eq!(
            super::device_model("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)")
                .as_deref(),
            Some("iPhone")
        );
        assert_eq!(
            super::device_model("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)").as_deref(),
            Some("Macintosh")
        );
        assert_eq!(
            super::device_model("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120"),
            None
        );
    }

    #[test]
    fn reads_browser_descriptions() {
        let chrome = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
        assert_eq!(
            user_agent(chrome),
            (Some("Windows"), Some("Chrome"), Some("Blink"), false)
        );
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
        assert_eq!(
            user_agent(iphone),
            (Some("iOS"), Some("Safari"), Some("WebKit"), true)
        );
        let firefox = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";
        assert_eq!(
            user_agent(firefox),
            (Some("Linux"), Some("Firefox"), Some("Gecko"), false)
        );
    }

    #[test]
    fn adds_up_ticked_types() {
        let sent = Sent::parse("typesShown=1&types=2&types=8&types=4096");
        assert_eq!(types_sent(&sent), 4106);
    }
}
