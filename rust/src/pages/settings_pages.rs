//! The settings pages of the whole program (Settings*), and the pieces they
//! share such as SettingsBadge and the settings tabs.

use axum::response::Response;
use maud::{Markup, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind};
use super::forms::{self, Input, Sent};
use super::users::{Editing, permission_edit, permissions_sent};
use super::widgets::{self, Look, Size, Tab};
use super::{Ctx, flash_cookie, layout, see_other};
use crate::icons::{self, outline, solid};
use crate::permissions::Permission as P;
use crate::settings::MediaServerType;
use crate::{t, tt};

/// SettingsBadge: advanced, experimental or needs a restart
pub fn badge(ctx: &Ctx, kind: &str) -> Markup {
    let lang = ctx.lang();
    let (look, text, tip) = match kind {
        "advanced" => (
            BadgeKind::Danger,
            "i18n.advanced",
            "components.Settings.advancedTooltip",
        ),
        "experimental" => (
            BadgeKind::Warning,
            "i18n.experimental",
            "components.Settings.experimentalTooltip",
        ),
        _ => (
            BadgeKind::Primary,
            "i18n.restartRequired",
            "components.Settings.restartrequiredTooltip",
        ),
    };
    let tip = tt!(lang, tip);
    html! {
        span data-tip=(tip) class="mr-2 inline-block" {
            (badges::badge(look, None, "", html! { (t!(lang, text)) span class="sr-only" { ": " (tip) } }))
        }
    }
}

/// The media server's name as Seerr writes it in settings
pub fn server_name(ctx: &Ctx) -> &'static str {
    match ctx.app.settings.media_server() {
        MediaServerType::Plex => "Plex",
        MediaServerType::Jellyfin => "Jellyfin",
        MediaServerType::Emby => "Emby",
        _ => "",
    }
}

/// Only administrators see the settings (useRouteGuard(Permission.ADMIN))
pub fn admin(ctx: &Ctx) -> Result<(), Response> {
    ctx.guard_any(&[P::Admin]).map(|_| ())
}

/// SettingsLayout: the sections of the settings, then the page
pub fn page(ctx: &Ctx, title: &str, inner: Markup) -> Response {
    let lang = ctx.lang();
    let scope = "components.Settings";
    let p = ctx.path.as_str();
    let on = |route: &str| p == route || p.starts_with(&format!("{route}/"));
    let server = if ctx.app.settings.media_server() == MediaServerType::Plex {
        Tab {
            text: tt!(lang, &format!("{scope}.menuPlexSettings")),
            route: "/settings/plex".into(),
            active: on("/settings/plex"),
            hidden: false,
            allowed: true,
            content: None,
        }
    } else {
        Tab {
            text: tt!(
                lang,
                &format!("{scope}.menuJellyfinSettings"),
                mediaServerName = server_name(ctx)
            ),
            route: "/settings/jellyfin".into(),
            active: on("/settings/jellyfin"),
            hidden: false,
            allowed: true,
            content: None,
        }
    };
    let tab = |key: &str, route: &str, active: bool| Tab {
        text: tt!(lang, &format!("{scope}.{key}")),
        route: route.into(),
        active,
        hidden: false,
        allowed: true,
        content: None,
    };
    let tabs = vec![
        tab(
            "menuGeneralSettings",
            "/settings/main",
            p == "/settings" || p == "/settings/main",
        ),
        tab("menuUsers", "/settings/users", on("/settings/users")),
        server,
        tab(
            "menuServices",
            "/settings/services",
            on("/settings/services"),
        ),
        tab("menuBooks", "/settings/books", on("/settings/books")),
        tab("menuNetwork", "/settings/network", on("/settings/network")),
        tab(
            "menuMetadataProviders",
            "/settings/metadata",
            on("/settings/metadata"),
        ),
        tab(
            "menuNotifications",
            "/settings/notifications/email",
            on("/settings/notifications"),
        ),
        tab("menuLogs", "/settings/logs", on("/settings/logs")),
        tab("menuJobs", "/settings/jobs", on("/settings/jobs")),
        tab("menuAbout", "/settings/about", on("/settings/about")),
    ];
    let settings = tt!(lang, "i18n.settings");
    let full = if title.is_empty() {
        settings.clone()
    } else {
        format!("{title} - {settings}")
    };
    ctx.render(layout::page(
        ctx,
        &full,
        html! {
            h1 class="sr-only" { (settings) }
            div class="mt-6" { (widgets::settings_tabs(ctx, false, Some(&settings), &tabs)) }
            div class="mt-10 text-white" { (inner) }
        },
    ))
}

/// The button Enter presses in a form whose first visible button is not
/// the one that saves (such as Test)
pub fn default_submit(op: &str) -> Markup {
    html! {
        button type="submit" name="op" value=(op) class="sr-only" tabindex="-1" aria-hidden="true" {}
    }
}

/// The heading and description at the top of a settings page
pub fn heading(title: Markup, description: Option<Markup>) -> Markup {
    html! {
        div class="mb-6" {
            h2 class="heading" { (title) }
            @if let Some(d) = description { p class="description" { (d) } }
        }
    }
}

/// A settings row whose label can carry SettingsBadges
pub struct Row<'a> {
    pub id: &'a str,
    pub label: Markup,
    pub badges: &'a [&'a str],
    pub tip: Option<Markup>,
    pub checkbox: bool,
    pub required: bool,
}

impl<'a> Row<'a> {
    pub fn text(id: &'a str, label: Markup) -> Row<'a> {
        Row {
            id,
            label,
            badges: &[],
            tip: None,
            checkbox: false,
            required: false,
        }
    }
    pub fn check(id: &'a str, label: Markup) -> Row<'a> {
        Row {
            id,
            label,
            badges: &[],
            tip: None,
            checkbox: true,
            required: false,
        }
    }
    pub fn tip(mut self, tip: Markup) -> Self {
        self.tip = Some(tip);
        self
    }
    pub fn badges(mut self, badges: &'a [&'a str]) -> Self {
        self.badges = badges;
        self
    }
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

pub fn row(ctx: &Ctx, r: Row<'_>, content: Markup) -> Markup {
    html! {
        div class="form-row" {
            label for=(r.id) class=(if r.checkbox { "checkbox-label" } else { "text-label" }) {
                span class="mr-2" { (r.label) }
                @if r.required { span class="label-required" { "*" } }
                @for b in r.badges { (badge(ctx, b)) }
                @if let Some(t) = r.tip { span class="label-tip" { (t) } }
            }
            div class="form-input-area" { (content) }
        }
    }
}

/// A checkbox that sends "true" when ticked
pub fn checkbox(id: &str, checked: bool, extra: Option<&str>) -> Markup {
    html! {
        input type="checkbox" id=(id) name=(id) value="true" checked[checked] data-tip=[extra];
    }
}

/// A short text box for numbers
pub fn short(id: &str, value: &str, error: Option<&str>, placeholder: Option<&str>) -> Markup {
    html! {
        input id=(id) name=(id) type="text" inputmode="numeric" class="short" value=(value) placeholder=[placeholder]
            aria-invalid=[error.map(|_| "true")] aria-describedby=[error.map(|_| format!("{id}-error"))];
        (forms::error(id, error))
    }
}

/// A part of a form shown only while the fields it names are set so
/// (checkbox:on, checkbox:off, field=value, field!=value)
pub fn shown_when(condition: &str, visible: bool, content: Markup) -> Markup {
    html! {
        div data-show-when=(condition) class=[(!visible).then_some("hidden")] { (content) }
    }
}

/// An input-action button that opens a small panel (a <details> summary)
pub const SUMMARY_ACTION: &str = "relative -ml-px inline-flex h-full cursor-pointer list-none items-center border border-gray-500 bg-indigo-600/80 px-3 py-2 text-sm font-medium leading-5 text-white transition duration-150 ease-in-out hover:bg-indigo-600 sm:px-3.5";

/// CopyButton
pub fn copy_button(ctx: &Ctx, from: &str, copied: &str, tip: Option<&str>) -> Markup {
    let lang = ctx.lang();
    let label = tip
        .map(str::to_string)
        .unwrap_or_else(|| tt!(lang, "i18n.copy"));
    html! {
        button type="button" class="input-action" data-copy-from=(from) data-copied=(copied) aria-label=(label) data-tip=[tip] {
            (icons::solid(solid::CLIPBOARD_DOCUMENT, ""))
        }
    }
}

/// The values a settings form shows: what was just sent when it had
/// mistakes, otherwise what is saved
pub struct Values<'a> {
    pub data: &'a Value,
    pub sent: Option<&'a Sent>,
}

impl Values<'_> {
    pub fn text(&self, field: &str, pointer: &str) -> String {
        match self.sent {
            Some(s) => s.text(field),
            None => match self.data.pointer(pointer) {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Null) | None => String::new(),
                Some(v) => v.to_string(),
            },
        }
    }
    pub fn on(&self, field: &str, pointer: &str) -> bool {
        match self.sent {
            Some(s) => s.checked(field),
            None => self.data.pointer(pointer) == Some(&Value::Bool(true)),
        }
    }
}

fn ok(code: u16) -> bool {
    (200..300).contains(&code)
}

fn back(ctx: &Ctx, appearance: &str, message: &str) -> Response {
    see_other(&ctx.path, &[flash_cookie(appearance, message)])
}

/// Seerr's isValidURL: empty, or an http(s) address
pub fn valid_url(v: &str) -> bool {
    v.is_empty()
        || ((v.starts_with("http://") || v.starts_with("https://"))
            && reqwest::Url::parse(v).is_ok())
}

/// Yup's url(): an address with a scheme and a host
pub fn yup_url(v: &str) -> bool {
    v.is_empty()
        || reqwest::Url::parse(v).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https" | "ftp")
                && u.host_str()
                    .is_some_and(|h| h.contains('.') || h == "localhost")
        })
}

// ---------------------------------------------------------------- general

pub async fn main(ctx: Ctx) -> Response {
    main_page(ctx, None).await
}

pub async fn main_post(ctx: Ctx, body: String) -> Response {
    main_page(ctx, Some(body)).await
}

async fn main_page(ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Settings.SettingsMain";
    let Some(data) = ctx.get("/settings/main").await else {
        return widgets::error_page(&ctx, 500);
    };
    let sent = body.as_deref().map(Sent::parse);
    let mut errors: Vec<(&str, String)> = Vec::new();
    if let Some(sent) = &sent {
        if sent.get("op") == Some("regenerate") {
            return match ctx.api("POST", "/settings/main/regenerate", None).await.0 {
                c if ok(c) => back(
                    &ctx,
                    "success",
                    &tt!(lang, &format!("{scope}.toastApiKeySuccess")),
                ),
                _ => back(
                    &ctx,
                    "error",
                    &tt!(lang, &format!("{scope}.toastApiKeyFailure")),
                ),
            };
        }
        let title = sent.text("applicationTitle");
        if title.is_empty() {
            errors.push((
                "applicationTitle",
                tt!(lang, &format!("{scope}.validationApplicationTitle")),
            ));
        }
        let url = sent.text("applicationUrl");
        if !valid_url(&url) {
            errors.push((
                "applicationUrl",
                tt!(lang, &format!("{scope}.validationApplicationUrl")),
            ));
        } else if url.ends_with('/') {
            errors.push((
                "applicationUrl",
                tt!(
                    lang,
                    &format!("{scope}.validationApplicationUrlTrailingSlash")
                ),
            ));
        }
        let limit_text = sent.text("blocklistedTagsLimit");
        let limit = if limit_text.trim().is_empty() {
            Some(0.0)
        } else {
            limit_text.trim().parse::<f64>().ok()
        };
        match limit {
            None => errors.push((
                "blocklistedTagsLimit",
                "blocklistedTagsLimit must be a `number` type".into(),
            )),
            Some(n) if n < 0.0 => errors.push((
                "blocklistedTagsLimit",
                "Number must be greater than 0.".into(),
            )),
            Some(n) if n > 250.0 => errors.push((
                "blocklistedTagsLimit",
                "Number must be less than or equal to 250.".into(),
            )),
            _ => {}
        }
        let youtube = sent.text("youtubeUrl");
        if !yup_url(&youtube) {
            errors.push(("youtubeUrl", tt!(lang, &format!("{scope}.validationUrl"))));
        }
        let tags = sent.text("blocklistedTags").replace(' ', "");
        if !tags.is_empty()
            && !tags
                .split(',')
                .all(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
        {
            errors.push((
                "blocklistedTags",
                tt!(lang, "components.Settings.noSpecialCharacters"),
            ));
        }
        if errors.is_empty() {
            let blank_default =
                |v: String, default: &str| if v.is_empty() { default.to_string() } else { v };
            let payload = json!({
                "applicationTitle": title,
                "applicationUrl": url,
                "hideAvailable": sent.checked("hideAvailable"),
                "hideBlocklisted": sent.checked("hideBlocklisted"),
                "hideRequested": sent.checked("hideRequested"),
                "locale": blank_default(sent.text("locale"), "en"),
                "discoverRegion": sent.text("discoverRegion"),
                "streamingRegion": sent.text("streamingRegion"),
                "originalLanguage": forms::language_value(sent, "originalLanguage", false),
                "blocklistRegion": sent.text("blocklistRegion"),
                "blocklistLanguage": forms::language_value(sent, "blocklistLanguage", false),
                "blocklistedTags": tags,
                "blocklistedTagsLimit": limit.map(|n| if n == 0.0 { 50.0 } else { n }).unwrap_or(50.0) as i64,
                "partialRequestsEnabled": sent.checked("partialRequestsEnabled"),
                "enableSpecialEpisodes": sent.checked("enableSpecialEpisodes"),
                "cacheImages": sent.checked("cacheImages"),
                "youtubeUrl": youtube,
                "versionCheck": sent.checked("versionCheck"),
            });
            let code = ctx.api("POST", "/settings/main", Some(&payload)).await.0;
            if !ok(code) {
                return back(
                    &ctx,
                    "error",
                    &tt!(lang, &format!("{scope}.toastSettingsFailure")),
                );
            }
            let mut response = back(
                &ctx,
                "success",
                &tt!(lang, &format!("{scope}.toastSettingsSuccess")),
            );
            // setLocale: the user's own language, or else the new default
            let me = ctx.viewer.user.as_ref().map(|u| u.id).unwrap_or(0);
            let own = ctx
                .get(&format!("/user/{me}/settings/main"))
                .await
                .and_then(|u| u["locale"].as_str().map(str::to_string))
                .unwrap_or_default();
            let locale = if own.is_empty() {
                blank_default(sent.text("locale"), "en")
            } else {
                own
            };
            if let Ok(v) =
                format!("locale={locale}; Path=/; Max-Age=31536000; SameSite=Lax").parse()
            {
                response
                    .headers_mut()
                    .append(axum::http::header::SET_COOKIE, v);
            }
            return response;
        }
    }
    let v = Values {
        data: &data,
        sent: sent.as_ref(),
    };
    let err = |f: &str| errors.iter().find(|(k, _)| *k == f).map(|(_, m)| m.clone());
    let locale = {
        let l = v.text("locale", "/locale");
        if l.is_empty() { "en".to_string() } else { l }
    };
    let streaming = {
        let s = v.text("streamingRegion", "/streamingRegion");
        if s.is_empty() { "US".to_string() } else { s }
    };
    let discover_region = forms::region_select(
        &ctx,
        "discoverRegion",
        &v.text("discoverRegion", "/discoverRegion"),
        false,
        false,
        false,
        false,
    )
    .await;
    let streaming_region =
        forms::region_select(&ctx, "streamingRegion", &streaming, false, true, true, true).await;
    let blocklist_region = forms::region_select(
        &ctx,
        "blocklistRegion",
        &v.text("blocklistRegion", "/blocklistRegion"),
        false,
        false,
        false,
        false,
    )
    .await;
    let languages = |field: &'static str, pointer: &'static str| {
        let value = match &sent {
            Some(s) => forms::language_value(s, field, false),
            None => data
                .pointer(pointer)
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
        };
        let ctx = &ctx;
        async move { forms::language_select(ctx, field, &value, false, false).await }
    };
    let original_language = languages("originalLanguage", "/originalLanguage").await;
    let blocklist_language = languages("blocklistLanguage", "/blocklistLanguage").await;
    let tags = v.text("blocklistedTags", "/blocklistedTags");
    let limit = {
        let l = v.text("blocklistedTagsLimit", "/blocklistedTagsLimit");
        if l.is_empty() || l == "0" {
            "50".to_string()
        } else {
            l
        }
    };
    let api_key = data["apiKey"].as_str().unwrap_or("");
    let s = |k: &str| tt!(lang, &format!("components.Settings.{k}"));
    let inner = html! {
        (heading(t!(lang, &format!("{scope}.generalsettings")), Some(t!(lang, &format!("{scope}.generalsettingsDescription")))))
        div class="section" {
            form method="post" action=(ctx.path) class="section" data-testid="settings-main-form" {
                (ctx.csrf_field())
                (default_submit("save"))
                (row(&ctx, Row::text("apiKey", t!(lang, &format!("{scope}.apikey"))), html! {
                    div class="form-input-field" {
                        input type="password" id="apiKey" class="rounded-l-only" value=(api_key) readonly autocomplete="off" data-1pignore="true" data-lpignore="true";
                        button type="button" class="input-action" aria-label=(tt!(lang, "components.Common.SensitiveInput.show")) data-reveal="apiKey"
                            data-show=(tt!(lang, "components.Common.SensitiveInput.show")) data-hide=(tt!(lang, "components.Common.SensitiveInput.hide")) {
                            span data-eye-closed { (icons::solid(solid::EYE_SLASH, "")) }
                            span data-eye-open class="hidden" { (icons::solid(solid::EYE, "")) }
                        }
                        (copy_button(&ctx, "apiKey", &tt!(lang, &format!("{scope}.apikeyCopied")), None))
                        button type="submit" name="op" value="regenerate" formnovalidate class="input-action" aria-label=(tt!(lang, &format!("{scope}.regenerateapikey"))) data-tip=(tt!(lang, &format!("{scope}.regenerateapikey"))) {
                            (icons::solid(solid::ARROW_PATH, ""))
                        }
                    }
                }))
                (row(&ctx, Row::text("applicationTitle", t!(lang, &format!("{scope}.applicationTitle"))),
                    forms::input(Input { error: err("applicationTitle").as_deref(), ..Input::new("applicationTitle", &v.text("applicationTitle", "/applicationTitle")) })))
                (row(&ctx, Row::text("applicationUrl", t!(lang, &format!("{scope}.applicationurl"))),
                    forms::input(Input { inputmode: Some("url"), error: err("applicationUrl").as_deref(), ..Input::new("applicationUrl", &v.text("applicationUrl", "/applicationUrl")) })))
                (row(&ctx, Row::check("cacheImages", t!(lang, &format!("{scope}.cacheImages"))).badges(&["experimental"]).tip(t!(lang, &format!("{scope}.cacheImagesTip"))),
                    checkbox("cacheImages", v.on("cacheImages", "/cacheImages"), None)))
                (row(&ctx, Row::text("locale", t!(lang, &format!("{scope}.locale"))), html! {
                    div class="form-input-field" {
                        select id="locale" name="locale" {
                            @for (code, name) in forms::locales() {
                                option value=(code) lang=(code) selected[locale == code] { (name) }
                            }
                        }
                    }
                }))
                (row(&ctx, Row::text("discoverRegion", t!(lang, &format!("{scope}.discoverRegion"))).tip(t!(lang, &format!("{scope}.discoverRegionTip"))),
                    html! { div class="form-input-field" { (discover_region) } }))
                (row(&ctx, Row::text("originalLanguage", t!(lang, &format!("{scope}.originallanguage"))).tip(t!(lang, &format!("{scope}.originallanguageTip"))),
                    html! { div class="form-input-field relative z-30" { (original_language) } }))
                (row(&ctx, Row::text("streamingRegion", t!(lang, &format!("{scope}.streamingRegion"))).tip(t!(lang, &format!("{scope}.streamingRegionTip"))),
                    html! { div class="form-input-field relative" { (streaming_region) } }))
                (row(&ctx, Row::text("blocklistRegion", t!(lang, &format!("{scope}.blocklistRegion"))).tip(t!(lang, &format!("{scope}.blocklistRegionTip"))),
                    html! { div class="form-input-field" { (blocklist_region) } }))
                (row(&ctx, Row::text("blocklistLanguage", t!(lang, &format!("{scope}.blocklistLanguage"))).tip(t!(lang, &format!("{scope}.blocklistLanguageTip"))),
                    html! { div class="form-input-field relative z-20" { (blocklist_language) } }))
                (row(&ctx, Row::text("blocklistedTags", t!(lang, &format!("{scope}.blocklistedTags"))).tip(t!(lang, &format!("{scope}.blocklistedTagsTip"))), html! {
                    div class="form-input-field relative z-10" {
                        div class="flex-1" {
                            input id="blocklistedTags" type="text" name="blocklistedTags" value=(tags) data-picker="/search/keyword" data-multi=","
                                placeholder=(s("searchKeywords")) aria-describedby=[err("blocklistedTags").map(|_| "blocklistedTags-error")];
                        }
                        (copy_button(&ctx, "blocklistedTags", &s("copyBlocklistedTags"), Some(&s("copyBlocklistedTagsTip"))))
                        details class="relative" data-menu {
                            summary class=(SUMMARY_ACTION) aria-label=(s("importBlocklistedTagsTip")) data-tip=(s("importBlocklistedTagsTip")) {
                                (icons::solid(solid::ARROW_DOWN, "h-5 w-5"))
                            }
                            div class="absolute right-0 z-40 mt-2 w-80 rounded-md border border-gray-700 bg-gray-800 p-4 shadow-lg" {
                                p class="mb-2 text-sm font-bold text-white" { (s("blocklistedTagImportTitle")) }
                                label for="importTags" { (s("blocklistedTagImportInstructions")) }
                                textarea id="importTags" rows="4" class="font-mono text-xs" data-import-into="blocklistedTags"
                                    data-required=(s("valueRequired")) data-format=(s("noSpecialCharacters")) data-invalid=(s("invalidKeyword")) {}
                                div class="error hidden" role="alert" data-import-error {}
                                div class="mt-2 flex justify-end gap-2" {
                                    button type="button" class=(widgets::button_class(Look::Primary, Size::Sm, "")) data-import-apply { (t!(lang, "i18n.import")) }
                                }
                            }
                        }
                        details class="relative" data-menu {
                            summary class={ (SUMMARY_ACTION) " rounded-r-md" } aria-label=(s("clearBlocklistedTags")) data-tip=(s("clearBlocklistedTags")) {
                                (icons::solid(solid::X_MARK, "h-5 w-5"))
                            }
                            div class="absolute right-0 z-40 mt-2 w-72 rounded-md border border-gray-700 bg-gray-800 p-4 text-sm shadow-lg" {
                                p class="mb-3 text-white" { (s("clearBlocklistedTagsConfirm")) }
                                div class="flex justify-end gap-2" {
                                    button type="button" class=(widgets::button_class(Look::Default, Size::Sm, "")) data-menu-close { (s("no")) }
                                    button type="button" class=(widgets::button_class(Look::Danger, Size::Sm, "")) data-clear-picker="blocklistedTags" { (s("yes")) }
                                }
                            }
                        }
                    }
                    (forms::error("blocklistedTags", err("blocklistedTags").as_deref()))
                }))
                (row(&ctx, Row::text("blocklistedTagsLimit", t!(lang, &format!("{scope}.blocklistedTagsLimit"))).badges(&["advanced"]).tip(t!(lang, &format!("{scope}.blocklistedTagsLimitTip"))),
                    short("blocklistedTagsLimit", &limit, err("blocklistedTagsLimit").as_deref(), Some("50"))))
                (row(&ctx, Row::check("hideAvailable", t!(lang, &format!("{scope}.hideAvailable"))).badges(&["experimental"]).tip(t!(lang, &format!("{scope}.hideAvailableTip"))),
                    checkbox("hideAvailable", v.on("hideAvailable", "/hideAvailable"), None)))
                (row(&ctx, Row::check("hideBlocklisted", t!(lang, &format!("{scope}.hideBlocklisted"))).tip(t!(lang, &format!("{scope}.hideBlocklistedTip"))),
                    checkbox("hideBlocklisted", v.on("hideBlocklisted", "/hideBlocklisted"), None)))
                (row(&ctx, Row::check("hideRequested", t!(lang, &format!("{scope}.hideRequested"))).tip(t!(lang, &format!("{scope}.hideRequestedTip"))),
                    checkbox("hideRequested", v.on("hideRequested", "/hideRequested"), None)))
                (row(&ctx, Row::check("partialRequestsEnabled", t!(lang, &format!("{scope}.partialRequestsEnabled"))),
                    checkbox("partialRequestsEnabled", v.on("partialRequestsEnabled", "/partialRequestsEnabled"), None)))
                (row(&ctx, Row::check("enableSpecialEpisodes", t!(lang, &format!("{scope}.enableSpecialEpisodes"))),
                    checkbox("enableSpecialEpisodes", v.on("enableSpecialEpisodes", "/enableSpecialEpisodes"), None)))
                (row(&ctx, Row::text("youtubeUrl", t!(lang, &format!("{scope}.youtubeUrl"))).tip(t!(lang, &format!("{scope}.youtubeUrlTip"))),
                    forms::input(Input { inputmode: Some("url"), error: err("youtubeUrl").as_deref(), ..Input::new("youtubeUrl", &v.text("youtubeUrl", "/youtubeUrl")) })))
                (row(&ctx, Row::check("versionCheck", t!(lang, &format!("{scope}.versionCheck"))).tip(t!(lang, &format!("{scope}.versionCheckTip"))),
                    checkbox("versionCheck", v.on("versionCheck", "/versionCheck"), None)))
                (forms::save_bar(&ctx, html! {}))
            }
        }
    };
    page(&ctx, &tt!(lang, &format!("{scope}.general")), inner)
}

// ---------------------------------------------------------------- users

pub async fn users(ctx: Ctx) -> Response {
    users_page(ctx, None).await
}

pub async fn users_post(ctx: Ctx, body: String) -> Response {
    users_page(ctx, Some(body)).await
}

async fn users_page(ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Settings.SettingsUsers";
    let Some(data) = ctx.get("/settings/main").await else {
        return widgets::error_page(&ctx, 500);
    };
    let who = Editing {
        acting_owner: false,
        editing_owner: false,
    };
    let sent = body.as_deref().map(Sent::parse);
    let mut auth_error = false;
    if let Some(sent) = &sent {
        let (local, media) = (sent.checked("localLogin"), sent.checked("mediaServerLogin"));
        if !local && !media {
            auth_error = true;
        } else {
            let number = |k: &str, default: i64| sent.number(k).unwrap_or(default);
            let payload = json!({
                "localLogin": local,
                "mediaServerLogin": media,
                "newPlexLogin": sent.checked("newPlexLogin"),
                "defaultQuotas": {
                    "movie": { "quotaLimit": number("movieQuotaLimit", 0), "quotaDays": number("movieQuotaDays", 7) },
                    "tv": { "quotaLimit": number("tvQuotaLimit", 0), "quotaDays": number("tvQuotaDays", 7) },
                },
                "defaultPermissions": permissions_sent(&ctx, sent, &who),
            });
            return match ctx.api("POST", "/settings/main", Some(&payload)).await.0 {
                c if ok(c) => back(
                    &ctx,
                    "success",
                    &tt!(lang, &format!("{scope}.toastSettingsSuccess")),
                ),
                _ => back(
                    &ctx,
                    "error",
                    &tt!(lang, &format!("{scope}.toastSettingsFailure")),
                ),
            };
        }
    }
    let v = Values {
        data: &data,
        sent: sent.as_ref(),
    };
    let server = server_name(&ctx);
    let app_title = ctx.app.settings.application_title();
    let (local, media) = (
        v.on("localLogin", "/localLogin"),
        v.on("mediaServerLogin", "/mediaServerLogin"),
    );
    let quota = |k: &str, pointer: &str, default: i64| match &sent {
        Some(s) => s.number(k).unwrap_or(default),
        None => data
            .pointer(pointer)
            .and_then(|x| x.as_i64())
            .unwrap_or(default),
    };
    let permissions = match &sent {
        Some(s) => permissions_sent(&ctx, s, &who),
        None => data["defaultPermissions"].as_i64().unwrap_or(0),
    };
    let labelled = |id: &str, on: bool, label: Markup, description: Markup, extra: &str| {
        html! {
            div class={ "relative flex items-start " (extra) } {
                div class="flex h-6 items-center" { input type="checkbox" id=(id) name=(id) value="true" checked[on]; }
                div class="ml-3 text-sm leading-6" {
                    label for=(id) class="block" {
                        div class="flex flex-col" {
                            span class="font-medium text-white" { (label) }
                            span class="font-normal text-gray-400" { (description) }
                        }
                    }
                }
            }
        }
    };
    let inner = html! {
        (heading(t!(lang, &format!("{scope}.userSettings")), Some(t!(lang, &format!("{scope}.userSettingsDescription")))))
        div class="section" {
            form method="post" action=(ctx.path) class="section" {
                (ctx.csrf_field())
                div role="group" aria-labelledby="login-methods-label" class="form-group" {
                    div class="form-row" {
                        span id="login-methods-label" class="group-label" {
                            (t!(lang, &format!("{scope}.loginMethods")))
                            span class="label-tip" { (t!(lang, &format!("{scope}.loginMethodsTip"))) }
                            @if auth_error { span class="error" role="alert" { (t!(lang, &format!("{scope}.atLeastOneAuth"))) } }
                        }
                        div class="form-input-area max-w-lg" {
                            (labelled("localLogin", local, t!(lang, &format!("{scope}.localLogin")), t!(lang, &format!("{scope}.localLoginTip"), mediaServerName = server), ""))
                            (labelled("mediaServerLogin", media, t!(lang, &format!("{scope}.mediaServerLogin"), mediaServerName = server), t!(lang, &format!("{scope}.mediaServerLoginTip"), mediaServerName = server), "mt-4"))
                            (shown_when("mediaServerLogin:off localLogin:on", !media && local, html! {
                                div class="mt-4" {
                                    (widgets::alert("warning", Some(t!(lang, &format!("{scope}.disabledMediaServerLoginWarning"), applicationTitle = app_title.as_str(), mediaServerName = server)), None))
                                }
                            }))
                        }
                    }
                }
                (row(&ctx, Row::check("newPlexLogin", t!(lang, &format!("{scope}.newPlexLogin"), mediaServerName = server)).tip(t!(lang, &format!("{scope}.newPlexLoginTip"), mediaServerName = server)),
                    checkbox("newPlexLogin", v.on("newPlexLogin", "/newPlexLogin"), None)))
                (row(&ctx, Row::text("movieQuotaLimit", t!(lang, &format!("{scope}.movieRequestLimitLabel"))),
                    forms::quota_selector(&ctx, "movie", "movieQuotaLimit", "movieQuotaDays", quota("movieQuotaLimit", "/defaultQuotas/movie/quotaLimit", 0), quota("movieQuotaDays", "/defaultQuotas/movie/quotaDays", 7), false)))
                (row(&ctx, Row::text("tvQuotaLimit", t!(lang, &format!("{scope}.tvRequestLimitLabel"))),
                    forms::quota_selector(&ctx, "tv", "tvQuotaLimit", "tvQuotaDays", quota("tvQuotaLimit", "/defaultQuotas/tv/quotaLimit", 0), quota("tvQuotaDays", "/defaultQuotas/tv/quotaDays", 7), false)))
                div role="group" aria-labelledby="default-permissions-label" class="form-group" {
                    div class="form-row" {
                        span id="default-permissions-label" class="group-label" {
                            (t!(lang, &format!("{scope}.defaultPermissions")))
                            span class="label-tip" { (t!(lang, &format!("{scope}.defaultPermissionsTip"))) }
                        }
                        div class="form-input-area" { div class="max-w-lg" { (permission_edit(&ctx, permissions, &who)) } }
                    }
                }
                (forms::save_bar(&ctx, html! {}))
            }
        }
    };
    page(&ctx, &tt!(lang, &format!("{scope}.users")), inner)
}

// ---------------------------------------------------------------- network

pub async fn network(ctx: Ctx) -> Response {
    network_page(ctx, None).await
}

pub async fn network_post(ctx: Ctx, body: String) -> Response {
    network_page(ctx, Some(body)).await
}

async fn network_page(ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Settings.SettingsNetwork";
    let Some(data) = ctx.get("/settings/network").await else {
        return widgets::error_page(&ctx, 500);
    };
    let sent = body.as_deref().map(Sent::parse);
    let mut errors: Vec<(&str, String)> = Vec::new();
    let num = |s: &Sent, k: &str| -> Option<f64> {
        let v = s.text(k);
        let v = v.trim();
        if v.is_empty() {
            None
        } else {
            v.parse::<f64>().ok()
        }
    };
    if let Some(sent) = &sent {
        let msg = |k: &str| tt!(lang, &format!("{scope}.{k}"));
        if sent.checked("dnsCacheEnabled") {
            if !num(sent, "dnsCacheForceMinTtl").is_some_and(|n| n >= 0.0) {
                errors.push(("dnsCacheForceMinTtl", msg("validationDnsCacheMinTtl")));
            }
            if !num(sent, "dnsCacheForceMaxTtl").is_some_and(|n| n >= -1.0) {
                errors.push(("dnsCacheForceMaxTtl", msg("validationDnsCacheMaxTtl")));
            }
        }
        if sent.checked("proxyEnabled")
            && !num(sent, "proxyPort")
                .is_some_and(|n| n.fract() == 0.0 && (1.0..=65535.0).contains(&n))
        {
            errors.push(("proxyPort", msg("validationProxyPort")));
        }
        if !num(sent, "apiRequestTimeout").is_some_and(|n| n >= 0.0) {
            errors.push(("apiRequestTimeout", msg("validationApiRequestTimeout")));
        }
        if errors.is_empty() {
            // Number("") is 0 in Seerr's page
            let n = |k: &str| num(sent, k).unwrap_or(0.0);
            let whole = |x: f64| {
                if x.fract() == 0.0 {
                    json!(x as i64)
                } else {
                    json!(x)
                }
            };
            let payload = json!({
                "csrfProtection": sent.checked("csrfProtection"),
                "forceIpv4First": sent.checked("forceIpv4First"),
                "trustProxy": sent.checked("trustProxy"),
                "dnsCache": {
                    "enabled": sent.checked("dnsCacheEnabled"),
                    "forceMinTtl": whole(n("dnsCacheForceMinTtl")),
                    "forceMaxTtl": whole(n("dnsCacheForceMaxTtl")),
                },
                "proxy": {
                    "enabled": sent.checked("proxyEnabled"),
                    "hostname": sent.text("proxyHostname"),
                    "port": whole(n("proxyPort")),
                    "useSsl": sent.checked("proxySsl"),
                    "user": sent.text("proxyUser"),
                    "password": sent.text("proxyPassword"),
                    "bypassFilter": sent.text("proxyBypassFilter"),
                    "bypassLocalAddresses": sent.checked("proxyBypassLocalAddresses"),
                },
                "apiRequestTimeout": whole(n("apiRequestTimeout") * 1000.0),
            });
            return match ctx.api("POST", "/settings/network", Some(&payload)).await.0 {
                c if ok(c) => back(
                    &ctx,
                    "success",
                    &tt!(lang, &format!("{scope}.toastSettingsSuccess")),
                ),
                _ => back(
                    &ctx,
                    "error",
                    &tt!(lang, &format!("{scope}.toastSettingsFailure")),
                ),
            };
        }
    }
    let v = Values {
        data: &data,
        sent: sent.as_ref(),
    };
    let err = |f: &str| errors.iter().find(|(k, _)| *k == f).map(|(_, m)| m.clone());
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let timeout = match &sent {
        Some(s) => s.text("apiRequestTimeout"),
        None => data["apiRequestTimeout"]
            .as_f64()
            .map(|ms| {
                let s = ms / 1000.0;
                if s.fract() == 0.0 {
                    (s as i64).to_string()
                } else {
                    s.to_string()
                }
            })
            .unwrap_or_default(),
    };
    let dns_on = v.on("dnsCacheEnabled", "/dnsCache/enabled");
    let proxy_on = v.on("proxyEnabled", "/proxy/enabled");
    let inner = html! {
        (heading(m("networksettings"), Some(m("networksettingsDescription"))))
        div class="section" {
            form method="post" action=(ctx.path) class="section" data-testid="settings-network-form" {
                (ctx.csrf_field())
                (row(&ctx, Row::check("trustProxy", m("trustProxy")).badges(&["restartRequired"]).tip(m("trustProxyTip")),
                    checkbox("trustProxy", v.on("trustProxy", "/trustProxy"), None)))
                (row(&ctx, Row::check("csrfProtection", m("csrfProtection")).badges(&["advanced", "restartRequired"]).tip(m("csrfProtectionTip")),
                    checkbox("csrfProtection", v.on("csrfProtection", "/csrfProtection"), Some(&tt!(lang, &format!("{scope}.csrfProtectionHoverTip"))))))
                (row(&ctx, Row::check("forceIpv4First", m("forceIpv4First")).badges(&["advanced", "restartRequired", "experimental"]).tip(m("forceIpv4FirstTip")),
                    checkbox("forceIpv4First", v.on("forceIpv4First", "/forceIpv4First"), None)))
                (row(&ctx, Row::check("dnsCacheEnabled", m("dnsCache")).badges(&["advanced", "restartRequired", "experimental"]).tip(m("dnsCacheTip")),
                    checkbox("dnsCacheEnabled", dns_on, Some(&tt!(lang, &format!("{scope}.dnsCacheHoverTip"))))))
                (shown_when("dnsCacheEnabled:on", dns_on, html! {
                    div class="ml-4 mr-2" {
                        (row(&ctx, Row::text("dnsCacheForceMinTtl", m("dnsCacheForceMinTtl")),
                            short("dnsCacheForceMinTtl", &v.text("dnsCacheForceMinTtl", "/dnsCache/forceMinTtl"), err("dnsCacheForceMinTtl").as_deref(), None)))
                        (row(&ctx, Row::text("dnsCacheForceMaxTtl", m("dnsCacheForceMaxTtl")),
                            short("dnsCacheForceMaxTtl", &v.text("dnsCacheForceMaxTtl", "/dnsCache/forceMaxTtl"), err("dnsCacheForceMaxTtl").as_deref(), None)))
                    }
                }))
                (row(&ctx, Row::text("apiRequestTimeout", m("apiRequestTimeout")).badges(&["restartRequired"]).tip(m("apiRequestTimeoutTip")),
                    short("apiRequestTimeout", &timeout, err("apiRequestTimeout").as_deref(), None)))
                (row(&ctx, Row::check("proxyEnabled", m("proxyEnabled")).badges(&["advanced", "restartRequired"]).tip(m("proxyEnabledTip")),
                    checkbox("proxyEnabled", proxy_on, None)))
                (shown_when("proxyEnabled:on", proxy_on, html! {
                    div class="ml-4 mr-2" {
                        (row(&ctx, Row::check("proxyHostname", m("proxyHostname")), forms::input(Input::new("proxyHostname", &v.text("proxyHostname", "/proxy/hostname")))))
                        (row(&ctx, Row::check("proxyPort", m("proxyPort")), short("proxyPort", &v.text("proxyPort", "/proxy/port"), err("proxyPort").as_deref(), None)))
                        (row(&ctx, Row::check("proxySsl", m("proxySsl")), checkbox("proxySsl", v.on("proxySsl", "/proxy/useSsl"), None)))
                        (row(&ctx, Row::check("proxyUser", m("proxyUser")), forms::input(Input::new("proxyUser", &v.text("proxyUser", "/proxy/user")))))
                        (row(&ctx, Row::check("proxyPassword", m("proxyPassword")), forms::input(Input { kind: "password", autocomplete: Some("off"), ..Input::new("proxyPassword", &v.text("proxyPassword", "/proxy/password")) })))
                        (row(&ctx, Row::check("proxyBypassFilter", m("proxyBypassFilter")).tip(m("proxyBypassFilterTip")), forms::input(Input::new("proxyBypassFilter", &v.text("proxyBypassFilter", "/proxy/bypassFilter")))))
                        (row(&ctx, Row::check("proxyBypassLocalAddresses", m("proxyBypassLocalAddresses")), checkbox("proxyBypassLocalAddresses", v.on("proxyBypassLocalAddresses", "/proxy/bypassLocalAddresses"), None)))
                    }
                }))
                (forms::save_bar(&ctx, html! {}))
            }
        }
    };
    page(&ctx, &tt!(lang, &format!("{scope}.network")), inner)
}

// ---------------------------------------------------------------- metadata

pub async fn metadata(ctx: Ctx) -> Response {
    metadata_page(ctx, None).await
}

pub async fn metadata_post(ctx: Ctx, body: String) -> Response {
    metadata_page(ctx, Some(body)).await
}

async fn metadata_page(mut ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Settings";
    let Some(mut data) = ctx.get("/settings/metadatas").await else {
        return widgets::error_page(&ctx, 500);
    };
    let mut status = ("not tested".to_string(), "not tested".to_string());
    let mut toast: Option<(&str, String)> = None;
    let read_tests = |v: &Value| {
        let map = |s: &Value| match s.as_str() {
            Some("ok") => "ok".to_string(),
            Some("failed") => "failed".to_string(),
            _ => "not tested".to_string(),
        };
        (map(&v["tests"]["tmdb"]), map(&v["tests"]["tvdb"]))
    };
    if let Some(body) = &body {
        let sent = Sent::parse(body);
        let (tv, anime) = (sent.text("tv"), sent.text("anime"));
        data["tv"] = json!(tv);
        data["anime"] = json!(anime);
        if sent.get("op") == Some("test") {
            let (use_tmdb, use_tvdb) = (
                tv == "tmdb" || anime == "tmdb",
                tv == "tvdb" || anime == "tvdb",
            );
            let (code, result) = ctx
                .api(
                    "POST",
                    "/settings/metadatas/test",
                    Some(&json!({ "tmdb": use_tmdb, "tvdb": use_tvdb })),
                )
                .await;
            if result["tests"].is_object() || ok(code) {
                let (tmdb, tvdb) = read_tests(&result);
                status = (
                    if use_tmdb { tmdb } else { "not tested".into() },
                    if use_tvdb { tvdb } else { "not tested".into() },
                );
                toast = Some(if status.1 == "failed" {
                    (
                        "error",
                        tt!(lang, &format!("{scope}.tvdbProviderDoesnotWork")),
                    )
                } else if status.0 == "failed" {
                    (
                        "error",
                        tt!(lang, &format!("{scope}.tmdbProviderDoesnotWork")),
                    )
                } else {
                    (
                        "success",
                        tt!(lang, &format!("{scope}.allChosenProvidersAreOperational")),
                    )
                });
            } else {
                toast = Some(("error", tt!(lang, &format!("{scope}.connectionTestFailed"))));
            }
        } else {
            let (code, result) = ctx
                .api(
                    "PUT",
                    "/settings/metadatas",
                    Some(&json!({ "tv": tv, "anime": anime })),
                )
                .await;
            if result["tests"].is_object() {
                status = read_tests(&result);
            }
            toast = Some(if ok(code) {
                (
                    "success",
                    tt!(lang, &format!("{scope}.metadataSettingsSaved")),
                )
            } else {
                (
                    "error",
                    tt!(lang, &format!("{scope}.failedToSaveMetadataSettings")),
                )
            });
        }
    }
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let status_badge = |s: &str| {
        let (kind, key) = match s {
            "ok" => (BadgeKind::Success, "operational"),
            "failed" => (BadgeKind::Danger, "failed"),
            _ => (BadgeKind::Warning, "notTested"),
        };
        badges::badge(kind, None, "", m(key))
    };
    let picker = |id: &str, name: &str, value: &str| {
        html! {
            div class="form-input-field" {
                select id=(id) name=(name) aria-label=(tt!(lang, "components.MetadataSelector.selectMetdataProvider")) {
                    option value="tmdb" selected[value != "tvdb"] { (t!(lang, "components.MetadataSelector.tmdbLabel")) }
                    option value="tvdb" selected[value == "tvdb"] { (t!(lang, "components.MetadataSelector.tvdbLabel")) }
                }
            }
        }
    };
    let inner = html! {
        (heading(m("metadataProviderSettings"), Some(m("metadataSettings"))))
        div class="mb-6 rounded-lg bg-gray-800 p-4" {
            h3 class="mb-3 text-lg font-medium" { (m("providerStatus")) }
            div class="flex flex-col space-y-3" role="status" {
                div class="flex items-center" { span class="mr-2 w-24" { "TheMovieDB:" } span class="text-sm" data-testid="tmdb-status-container" { (status_badge(&status.0)) } }
                div class="flex items-center" { span class="mr-2 w-24" { "TheTVDB:" } span class="text-sm" data-testid="tvdb-status" { (status_badge(&status.1)) } }
            }
        }
        div class="section" {
            form method="post" action=(ctx.path) class="section" data-testid="settings-main-form" {
                (ctx.csrf_field())
                (default_submit("save"))
                (heading(m("metadataProviderSelection"), Some(m("chooseProvider"))))
                (row(&ctx, Row::check("tv-metadata-provider", m("seriesMetadataProvider")), picker("tv-metadata-provider", "tv", data["tv"].as_str().unwrap_or("tmdb"))))
                (row(&ctx, Row::check("anime-metadata-provider", m("animeMetadataProvider")), picker("anime-metadata-provider", "anime", data["anime"].as_str().unwrap_or("tmdb"))))
                div class="actions" {
                    div class="flex justify-end" {
                        span class="ml-3 inline-flex rounded-md shadow-sm" {
                            button type="submit" name="op" value="test" class=(widgets::button_class(Look::Warning, Size::Md, "")) {
                                span class="flex items-center" { (icons::line(outline::BEAKER, "")) span { (t!(lang, "i18n.test")) } }
                            }
                        }
                        span class="ml-3 inline-flex rounded-md shadow-sm" {
                            button type="submit" name="op" value="save" class=(widgets::button_class(Look::Primary, Size::Md, "")) {
                                span class="flex items-center" { (icons::line(outline::ARROW_DOWN_ON_SQUARE, "")) span { (t!(lang, "i18n.save")) } }
                            }
                        }
                    }
                }
            }
        }
    };
    let title = tt!(lang, &format!("{scope}.general"));
    if let Some((appearance, message)) = toast {
        ctx.flash = Some(super::Flash {
            appearance: appearance.into(),
            message,
            more: Vec::new(),
        });
    }
    page(&ctx, &title, inner)
}

// ---------------------------------------------------------------- audiobooks

pub async fn books(ctx: Ctx) -> Response {
    books_page(ctx, None).await
}

pub async fn books_post(ctx: Ctx, body: String) -> Response {
    books_page(ctx, Some(body)).await
}

async fn books_page(mut ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = admin(&ctx) {
        return r;
    }
    let lang_owned = ctx.lang().to_string();
    let lang = lang_owned.as_str();
    let scope = "components.Settings.SettingsBooks";
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let mt = |k: &str| tt!(lang, &format!("{scope}.{k}"));
    let Some(data) = ctx.get("/settings/books").await else {
        return widgets::error_page(&ctx, 500);
    };
    let sent = body.as_deref().map(Sent::parse);
    // The settings as the form holds them
    let mut values = data.clone();
    if let Some(s) = &sent {
        let digits = |k: &str| {
            s.text(k)
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
        };
        values["listenarr"]["enabled"] = json!(s.checked("listenarr.enabled"));
        values["listenarr"]["url"] = json!(s.text("listenarr.url"));
        values["listenarr"]["apiKey"] = json!(s.text("listenarr.apiKey"));
        values["listenarr"]["externalUrl"] = json!(s.text("listenarr.externalUrl"));
        values["listenarr"]["qualityProfileId"] = s
            .text("listenarr.qualityProfileId")
            .parse::<i64>()
            .ok()
            .filter(|n| *n != 0)
            .map(|n| json!(n))
            .unwrap_or(Value::Null);
        values["listenarr"]["rootFolder"] = json!(s.text("listenarr.rootFolder"));
        values["listenarr"]["searchNow"] = json!(s.checked("listenarr.searchNow"));
        values["audiobookshelf"]["enabled"] = json!(s.checked("audiobookshelf.enabled"));
        values["audiobookshelf"]["url"] = json!(s.text("audiobookshelf.url"));
        values["audiobookshelf"]["apiKey"] = json!(s.text("audiobookshelf.apiKey"));
        values["audiobookshelf"]["externalUrl"] = json!(s.text("audiobookshelf.externalUrl"));
        values["autoApprove"] = json!(s.checked("autoApprove"));
        values["quota"] = json!({
            "quotaLimit": digits("quota.quotaLimit").parse::<i64>().unwrap_or(0),
            "quotaDays": digits("quota.quotaDays").parse::<i64>().unwrap_or(0),
        });
    }
    let error_of = |v: &Value| {
        v["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| tt!(lang, "i18n.error"))
    };
    let connection = |service: &str| json!({ "url": values[service]["url"], "apiKey": values[service]["apiKey"] });
    let mut options: Option<Value> = None;
    let mut toasts: Vec<(String, String)> = Vec::new();
    match sent.as_ref().and_then(|s| s.get("op")) {
        Some("test-listenarr") => {
            let (code, answer) = ctx
                .api(
                    "POST",
                    "/settings/books/listenarr/test",
                    Some(&connection("listenarr")),
                )
                .await;
            if ok(code) {
                options = Some(answer);
                toasts.push(("success".into(), mt("listenarrworks")));
            } else {
                toasts.push(("error".into(), error_of(&answer)));
            }
        }
        Some("test-audiobookshelf") => {
            let (code, answer) = ctx
                .api(
                    "POST",
                    "/settings/books/audiobookshelf/test",
                    Some(&connection("audiobookshelf")),
                )
                .await;
            if ok(code) {
                toasts.push((
                    "success".into(),
                    tt!(
                        lang,
                        &format!("{scope}.audiobookshelfworks"),
                        count = answer["bookCount"].as_i64().unwrap_or(0)
                    ),
                ));
            } else {
                toasts.push(("error".into(), error_of(&answer)));
            }
        }
        Some(_) => {
            let (code, answer) = ctx.api("POST", "/settings/books", Some(&values)).await;
            return if ok(code) {
                back(&ctx, "success", &mt("saved"))
            } else {
                back(
                    &ctx,
                    "error",
                    &answer["message"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| mt("notsaved")),
                )
            };
        }
        None => {}
    }
    // The names of the saved profile and folder come from Listenarr
    if options.is_none() && values["listenarr"]["enabled"] == true {
        let (code, answer) = ctx
            .api(
                "POST",
                "/settings/books/listenarr/test",
                Some(&connection("listenarr")),
            )
            .await;
        if ok(code) {
            options = Some(answer);
        } else if sent.is_none() {
            toasts.push(("error".into(), error_of(&answer)));
        }
    }
    // Shown with any toast the page already carries, such as "saved"
    match (&mut ctx.flash, toasts.split_first()) {
        (Some(flash), Some(_)) => flash.more.extend(toasts.iter().cloned()),
        (None, Some((first, rest))) => {
            ctx.flash = Some(super::Flash {
                appearance: first.0.clone(),
                message: first.1.clone(),
                more: rest.to_vec(),
            });
        }
        _ => {}
    }
    let l = &values["listenarr"];
    let a = &values["audiobookshelf"];
    let s = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let profiles = options
        .as_ref()
        .and_then(|o| o["qualityProfiles"].as_array().cloned())
        .unwrap_or_default();
    let folders = options
        .as_ref()
        .and_then(|o| o["rootFolders"].as_array().cloned())
        .unwrap_or_default();
    let folder = s(&l["rootFolder"]);
    let profile = s(&l["qualityProfileId"]);
    let book_row =
        |id: &str, label: Markup, tip: Option<Markup>, checkbox: bool, content: Markup| {
            html! {
                div class="form-row" {
                    label for=(id) class=(if checkbox { "checkbox-label" } else { "text-label" }) {
                        (label)
                        @if let Some(t) = tip { span class="label-tip" { (t) } }
                    }
                    div class="form-input-area" { div class="form-input-field" { (content) } }
                }
            }
        };
    let url_box = |id: &str, value: String| {
        html! {
            input type="text" inputmode="url" autocapitalize="none" id=(id) name=(id) value=(value);
        }
    };
    let check = |id: &str, on: bool| html! { input type="checkbox" id=(id) name=(id) value="true" checked[on]; };
    let test_button = |op: &str, text: Markup| {
        html! {
            div class="mt-6" {
                button type="submit" name="op" value=(op) class=(widgets::button_class(Look::Default, Size::Md, "")) data-sending=(mt("testing")) {
                    span class="flex items-center" { (icons::line(outline::BEAKER, "")) span { (text) } }
                }
            }
        }
    };
    let content = html! {
        h2 class="heading" { (m("books")) }
        p class="description" { (m("booksdescription")) }
        form method="post" action=(ctx.path) {
            (ctx.csrf_field())
            (default_submit("save"))
            section class="section" aria-labelledby="listenarr-settings" {
                h3 id="listenarr-settings" class="text-xl font-bold" { (m("listenarr")) }
                (book_row("listenarr.enabled", m("enablelistenarr"), None, true, check("listenarr.enabled", l["enabled"] == true)))
                (book_row("listenarr.url", m("address"), Some(m("listenarraddresstip")), false, url_box("listenarr.url", s(&l["url"]))))
                div class="form-row" {
                    label for="listenarr.apiKey" class="text-label" { (m("apikey")) span class="label-tip" { (m("listenarrkeytip")) } }
                    div class="form-input-area" { (forms::sensitive(&ctx, "listenarr.apiKey", "listenarr.apiKey", &s(&l["apiKey"]), "off", None, false)) }
                }
                (book_row("listenarr.externalUrl", m("externaladdress"), Some(m("externaladdresstip")), false, url_box("listenarr.externalUrl", s(&l["externalUrl"]))))
                (test_button("test-listenarr", m("testlistenarr")))
                (book_row("listenarr.qualityProfileId", m("qualityprofile"), options.is_none().then(|| m("tofindprofiles")), false, html! {
                    select id="listenarr.qualityProfileId" name="listenarr.qualityProfileId" {
                        option value="" { (m("listenarrdefault")) }
                        @if options.is_none() && !profile.is_empty() { option value=(profile) selected { (profile) } }
                        @for p in &profiles {
                            @let id = s(&p["id"]);
                            option value=(id) selected[id == profile] { (p["name"].as_str().unwrap_or("")) }
                        }
                    }
                }))
                (book_row("listenarr.rootFolder", m("folder"), None, false, html! {
                    select id="listenarr.rootFolder" name="listenarr.rootFolder" {
                        option value="" { (m("listenarrdefault")) }
                        @if !folder.is_empty() && !folders.iter().any(|f| f["path"].as_str() == Some(folder.as_str())) {
                            option value=(folder) selected { (folder) }
                        }
                        @for f in &folders {
                            @let path = f["path"].as_str().unwrap_or("");
                            @let name = f["name"].as_str().unwrap_or(path);
                            option value=(path) selected[path == folder] { @if name == path { (path) } @else { (name) " (" (path) ")" } }
                        }
                    }
                }))
                (book_row("listenarr.searchNow", m("searchnow"), Some(m("searchnowtip")), true, check("listenarr.searchNow", l["searchNow"] == true)))
            }
            section class="section" aria-labelledby="audiobookshelf-settings" {
                h3 id="audiobookshelf-settings" class="text-xl font-bold" { (m("audiobookshelf")) }
                p class="description" { (m("audiobookshelfdescription")) }
                (book_row("audiobookshelf.enabled", m("enableaudiobookshelf"), None, true, check("audiobookshelf.enabled", a["enabled"] == true)))
                (book_row("audiobookshelf.url", m("address"), Some(m("audiobookshelfaddresstip")), false, url_box("audiobookshelf.url", s(&a["url"]))))
                div class="form-row" {
                    label for="audiobookshelf.apiKey" class="text-label" { (m("apikey")) span class="label-tip" { (m("audiobookshelfkeytip")) } }
                    div class="form-input-area" { (forms::sensitive(&ctx, "audiobookshelf.apiKey", "audiobookshelf.apiKey", &s(&a["apiKey"]), "off", None, false)) }
                }
                (book_row("audiobookshelf.externalUrl", m("externaladdress"), Some(m("externaladdresstip")), false, url_box("audiobookshelf.externalUrl", s(&a["externalUrl"]))))
                (test_button("test-audiobookshelf", m("testaudiobookshelf")))
            }
            section class="section" aria-labelledby="request-settings" {
                h3 id="request-settings" class="text-xl font-bold" { (m("requests")) }
                (book_row("autoApprove", m("autoapprove"), Some(m("autoapprovetip")), true, check("autoApprove", values["autoApprove"] == true)))
                (book_row("quota.quotaLimit", m("limit"), Some(m("limittip")), false, html! {
                    input type="text" inputmode="numeric" class="short" id="quota.quotaLimit" name="quota.quotaLimit" value=(s(&values["quota"]["quotaLimit"])) data-digits-only;
                }))
                (book_row("quota.quotaDays", m("days"), None, false, html! {
                    input type="text" inputmode="numeric" class="short" id="quota.quotaDays" name="quota.quotaDays" value=(s(&values["quota"]["quotaDays"])) data-digits-only;
                }))
            }
            div class="actions" {
                div class="flex justify-end" {
                    button type="submit" name="op" value="save" class=(widgets::button_class(Look::Primary, Size::Md, "")) {
                        span class="flex items-center" { (icons::line(outline::ARROW_DOWN_ON_SQUARE, "")) span { (t!(lang, "i18n.save")) } }
                    }
                }
            }
        }
    };
    page(&ctx, &mt("books"), content)
}
