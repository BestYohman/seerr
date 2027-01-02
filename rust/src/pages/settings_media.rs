//! The media server settings: Plex with Tautulli (SettingsPlex), and
//! Jellyfin or Emby (SettingsJellyfin). The setup wizard shows them too.

use axum::response::Response;
use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind};
use super::forms::{self, Sent};
use super::settings_pages::{self as sp, Row, row, short};
use super::widgets::{self, Look, Size};
use super::{Ctx, flash_cookies, see_other};
use crate::icons::{self, solid};
use crate::permissions::Permission as P;
use crate::{t, tt};

const SCOPE: &str = "components.Settings";

fn m(ctx: &Ctx, key: &str) -> Markup {
    t!(ctx.lang(), &format!("{SCOPE}.{key}"))
}

fn mt(ctx: &Ctx, key: &str) -> String {
    tt!(ctx.lang(), &format!("{SCOPE}.{key}"))
}

/// What a page shows after it was sent with mistakes: the values sent and
/// the messages for each field
#[derive(Default)]
pub struct Sent2 {
    pub sent: Option<Sent>,
    pub errors: Vec<(&'static str, String)>,
    pub presets: Option<Vec<Value>>,
}

impl Sent2 {
    fn err(&self, field: &str) -> Option<String> {
        self.errors
            .iter()
            .find(|(k, _)| *k == field)
            .map(|(_, m)| m.clone())
    }
}

/// LibraryItem: a library with a switch that turns its scanning on or off
fn library_item(ctx: &Ctx, action: &str, library: &Value) -> Markup {
    let lang = ctx.lang();
    let name = library["name"].as_str().unwrap_or("");
    let on = library["enabled"] == true;
    html! {
        li class="col-span-1 flex rounded-md shadow-sm" {
            div class="flex flex-1 items-center justify-between truncate rounded-md border-b border-r border-t border-gray-700 bg-gray-600" {
                div class="flex-1 cursor-default truncate px-4 py-6 text-sm leading-5" { (name) }
                div class="flex-shrink-0 pr-2" {
                    form method="post" action=(action) {
                        (ctx.csrf_field())
                        input type="hidden" name="op" value="toggle-library";
                        input type="hidden" name="library" value=(library["id"].as_str().unwrap_or(""));
                        input type="hidden" name="enabled" value=(if on { "false" } else { "true" });
                        button type="submit" role="switch" aria-checked=(if on { "true" } else { "false" }) aria-label=(name)
                            title=(tt!(lang, "rust.library.toggle"))
                            class={ (if on { "bg-indigo-600" } else { "bg-gray-700" }) " relative inline-flex h-6 w-11 flex-shrink-0 cursor-pointer rounded-full border-2 border-transparent transition-colors duration-200 ease-in-out focus:outline-none focus:ring" } {
                            span aria-hidden="true" class={ (if on { "translate-x-5" } else { "translate-x-0" }) " relative inline-block h-5 w-5 rounded-full bg-white shadow transition duration-200 ease-in-out" } {
                                span class={ (if on { "opacity-0" } else { "opacity-100" }) " absolute inset-0 flex h-full w-full items-center justify-center transition-opacity" } {
                                    (icons::solid(solid::X_MARK, "h-3 w-3 text-gray-400"))
                                }
                                span class={ (if on { "opacity-100" } else { "opacity-0" }) " absolute inset-0 flex h-full w-full items-center justify-center transition-opacity" } {
                                    (icons::solid(solid::CHECK, "h-3 w-3 text-indigo-600"))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The manual library scan with its progress bar
fn scan_box(ctx: &Ctx, action: &str, sync: &Value, can_start: bool, id: &str) -> Markup {
    let lang = ctx.lang();
    let running = sync["running"] == true;
    let progress = sync["progress"].as_i64().unwrap_or(0);
    let total = sync["total"].as_i64().unwrap_or(0);
    let percent = if total > 0 {
        ((progress as f64 / total as f64) * 100.0).round() as i64
    } else {
        0
    };
    let remaining = match sync["currentLibrary"]["id"].as_str() {
        Some(current) => {
            let list = sync["libraries"].as_array().cloned().unwrap_or_default();
            list.iter()
                .position(|l| l["id"].as_str() == Some(current))
                .map(|i| list.len() - i - 1)
                .unwrap_or(0)
        }
        None => 0,
    };
    let scan_form = |op: &str, look: Look, icon: &str, text: Markup, disabled: bool| {
        html! {
            form method="post" action=(action) class="inline" {
                (ctx.csrf_field())
                input type="hidden" name="op" value=(op);
                button type="submit" class=(widgets::button_class(look, Size::Md, "")) disabled[disabled] {
                    span class="flex items-center" { (icons::solid(icon, "")) span { (text) } }
                }
            }
        }
    };
    html! {
        div class="rounded-md bg-gray-800 p-4" id=(id) data-auto-refresh=(if running { "1000" } else { "10000" }) {
            div class="relative mb-6 h-8 w-full overflow-hidden rounded-full bg-gray-600" role="progressbar" aria-valuemin="0" aria-valuemax=(total) aria-valuenow=(progress) aria-label=(mt(ctx, "manualscan")) {
                @if running {
                    div class="h-8 bg-indigo-600 transition-all duration-200 ease-in-out" style={ "width: " (percent) "%" } {}
                }
                div class="absolute inset-0 flex h-8 w-full items-center justify-center text-sm" {
                    span { @if running { (progress) " of " (total) } @else { "Not running" } }
                }
            }
            div class="flex w-full flex-col sm:flex-row" {
                @if running {
                    @if let Some(name) = sync["currentLibrary"]["name"].as_str() {
                        div class="mb-2 mr-0 flex items-center sm:mb-0 sm:mr-2" {
                            (badges::badge(BadgeKind::Primary, None, "", t!(lang, &format!("{SCOPE}.currentlibrary"), name = name)))
                        }
                    }
                    div class="flex items-center" {
                        (badges::badge(BadgeKind::Warning, None, "", t!(lang, &format!("{SCOPE}.librariesRemaining"), count = remaining as i64)))
                    }
                }
                div class="flex-1 text-right" {
                    @if !running {
                        (scan_form("start-scan", Look::Warning, solid::MAGNIFYING_GLASS, m(ctx, "startscan"), !can_start))
                    } @else {
                        (scan_form("cancel-scan", Look::Danger, solid::X_MARK, m(ctx, "cancelscan"), false))
                    }
                }
            }
        }
    }
}

fn scheme_prefix(ssl: bool, field: &str) -> Markup {
    html! {
        span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-gray-100 sm:text-sm" data-scheme-for=(field) {
            (if ssl { "https://" } else { "http://" })
        }
    }
}

fn url_input(
    id: &str,
    value: &str,
    error: Option<&str>,
    class: &str,
    placeholder: Option<&str>,
) -> Markup {
    html! {
        input type="text" inputmode="url" id=(id) name=(id) value=(value) class=(class) placeholder=[placeholder]
            autocomplete="off" data-form-type="other" data-1pignore="true" data-lpignore="true" data-bwignore="true"
            aria-invalid=[error.map(|_| "true")] aria-describedby=[error.map(|_| format!("{id}-error"))];
    }
}

fn hostname_pattern() -> regex::Regex {
    regex::Regex::new(r"(?i)^(([a-z]|\d|_|[\x{00A0}-\x{D7FF}\x{F900}-\x{FDCF}\x{FDF0}-\x{FFEF}])([a-z]|\d|-|\.|_|~|[\x{00A0}-\x{D7FF}\x{F900}-\x{FDCF}\x{FDF0}-\x{FFEF}])*)?([a-z]|\d|[\x{00A0}-\x{D7FF}\x{F900}-\x{FDCF}\x{FDF0}-\x{FFEF}])$").expect("pattern")
}

fn url_base_error(ctx: &Ctx, v: &str) -> Option<String> {
    if !v.is_empty() && !v.starts_with('/') {
        Some(mt(ctx, "validationUrlBaseLeadingSlash"))
    } else if !v.is_empty() && v.ends_with('/') {
        Some(mt(ctx, "validationUrlBaseTrailingSlash"))
    } else {
        None
    }
}

fn url_error(ctx: &Ctx, v: &str) -> Option<String> {
    if !sp::valid_url(v) {
        Some(mt(ctx, "validationUrl"))
    } else if v.ends_with('/') {
        Some(mt(ctx, "validationUrlTrailingSlash"))
    } else {
        None
    }
}

fn port_ok(v: &str) -> bool {
    v.trim().parse::<f64>().is_ok()
}

fn number(v: &str) -> Value {
    match v.trim().parse::<f64>() {
        Ok(n) if n.fract() == 0.0 => json!(n as i64),
        Ok(n) => json!(n),
        Err(_) => json!(0),
    }
}

// ---------------------------------------------------------------- plex

/// SettingsPlex. `action` is where its forms post; in the setup wizard the
/// Tautulli part is left out.
pub async fn plex_section(ctx: &Ctx, action: &str, setup: bool, state: &Sent2) -> Markup {
    let lang = ctx.lang();
    let data = ctx.get("/settings/plex").await.unwrap_or(Value::Null);
    let tautulli = if setup {
        Value::Null
    } else {
        ctx.get("/settings/tautulli").await.unwrap_or(Value::Null)
    };
    let sync = ctx.get("/settings/plex/sync").await.unwrap_or(Value::Null);
    let sent = state
        .sent
        .as_ref()
        .filter(|s| s.get("op") == Some("save") || s.get("op") == Some("presets"));
    let sent_t = state
        .sent
        .as_ref()
        .filter(|s| s.get("op") == Some("tautulli"));
    let text = |field: &str, saved: &Value, default: &str| match sent {
        Some(s) => s.text(field),
        None => match saved {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => default.to_string(),
        },
    };
    let text_t = |field: &str, saved: &Value, default: &str| match sent_t {
        Some(s) => s.text(field),
        None => match saved {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => default.to_string(),
        },
    };
    let ssl = match sent {
        Some(s) => s.checked("useSsl"),
        None => data["useSsl"] == true,
    };
    let ssl_t = match sent_t {
        Some(s) => s.checked("tautulliUseSsl"),
        None => tautulli["useSsl"] == true,
    };
    let libraries = data["libraries"].as_array().cloned().unwrap_or_default();
    let active = libraries.iter().any(|l| l["enabled"] == true);
    let configured = data["ip"].as_str().is_some_and(|s| !s.is_empty())
        && data["port"].as_i64().is_some_and(|p| p != 0);
    // The servers found on plex.tv, best first (status, then SSL)
    let mut presets: Vec<(String, String, i64, bool, bool, bool, String)> = Vec::new();
    if let Some(devices) = &state.presets {
        for dev in devices {
            for conn in dev["connection"]
                .as_array()
                .map(|a| a.as_slice())
                .unwrap_or(&[])
            {
                presets.push((
                    dev["name"].as_str().unwrap_or("").to_string(),
                    conn["address"].as_str().unwrap_or("").to_string(),
                    conn["port"].as_i64().unwrap_or(0),
                    conn["protocol"] == "https",
                    conn["local"] == true,
                    conn["status"] == 200,
                    conn["message"].as_str().unwrap_or("").to_string(),
                ));
            }
        }
        presets.sort_by(|a, b| b.5.cmp(&a.5).then(b.3.cmp(&a.3)));
    }
    let preset_text = if state.presets.is_some() {
        mt(ctx, "serverpresetManualMessage")
    } else {
        mt(ctx, "serverpresetLoad")
    };
    let e = |f: &str| state.err(f);
    let link = |href: &str| {
        PreEscaped(format!(
            "<a href=\"{href}\" class=\"text-white underline transition duration-300\" target=\"_blank\" rel=\"noreferrer\">"
        ))
    };
    html! {
        div class="mb-6" {
            h2 class="heading" { (m(ctx, "plexsettings")) }
            p class="description" { (m(ctx, "plexsettingsDescription")) }
            @if setup {
                div class="section" {
                    (widgets::alert("info", Some(crate::i18n::html(lang, &format!("{SCOPE}.settingUpPlexDescription"), &[("RegisterPlexTVLink", link("https://plex.tv").into())])), None))
                }
            }
        }
        form method="post" action=(action) class="section" {
            (ctx.csrf_field())
            (sp::default_submit("save"))
            (row(ctx, Row::text("preset", m(ctx, "serverpreset")), html! {
                div class="form-input-field" {
                    select id="preset" name="preset" class="rounded-l-only" disabled[state.presets.is_none()] data-plex-preset {
                        option value="manual" { (preset_text) }
                        @for (name, address, port, secure, local, status, message) in &presets {
                            option value={ (address) "|" (port) "|" (secure) } disabled[!status] data-address=(address) data-port=(port) data-ssl=(secure) {
                                " " (name) " (" (address) ") [" (if *local { mt(ctx, "serverLocal") } else { mt(ctx, "serverRemote") }) "]"
                                @if *secure { " [" (mt(ctx, "serverSecure")) "]" }
                                " " @if !status { "(" (message) ")" } " "
                            }
                        }
                    }
                    button type="submit" name="op" value="presets" formnovalidate class="input-action" aria-label=(tt!(lang, "i18n.refresh")) data-sending=(mt(ctx, "toastPlexRefresh")) {
                        (icons::solid(solid::ARROW_PATH, ""))
                    }
                }
            }))
            (row(ctx, Row::text("hostname", m(ctx, "hostname")).required(), html! {
                div class="form-input-field" {
                    (scheme_prefix(ssl, "useSsl"))
                    (url_input("hostname", &text("hostname", &data["ip"], ""), e("hostname").as_deref(), "rounded-r-only", None))
                }
                (forms::error("hostname", e("hostname").as_deref()))
            }))
            (row(ctx, Row::text("port", m(ctx, "port")).required(), short("port", &text("port", &data["port"], "32400"), e("port").as_deref(), None)))
            (row(ctx, Row::check("useSsl", m(ctx, "enablessl")), sp::checkbox("useSsl", ssl, None)))
            (row(ctx, Row::text("webAppUrl", crate::i18n::html(lang, &format!("{SCOPE}.webAppUrl"), &[("WebAppLink", link("https://support.plex.tv/articles/200288666-opening-plex-web-app/").into())])).badges(&["advanced"]).tip(m(ctx, "webAppUrlTip")), html! {
                div class="form-input-field" {
                    (url_input("webAppUrl", &text("webAppUrl", &data["webAppUrl"], ""), e("webAppUrl").as_deref(), "", Some("https://your-server-fqdn.com/web/index.html")))
                }
                (forms::error("webAppUrl", e("webAppUrl").as_deref()))
            }))
            div class="actions" {
                div class="flex justify-end" {
                    span class="ml-3 inline-flex rounded-md shadow-sm" {
                        button type="submit" name="op" value="save" class=(widgets::button_class(Look::Primary, Size::Md, "")) {
                            span class="flex items-center" { (icons::line(crate::icons::outline::ARROW_DOWN_ON_SQUARE, "")) span { (t!(lang, "i18n.save")) } }
                        }
                    }
                }
            }
        }
        div class="mb-6 mt-10" {
            h2 class="heading" { (m(ctx, "plexlibraries")) }
            p class="description" { (m(ctx, "plexlibrariesDescription")) }
        }
        div class="section" {
            form method="post" action=(action) {
                (ctx.csrf_field())
                input type="hidden" name="op" value="sync-libraries";
                button type="submit" class=(widgets::button_class(Look::Default, Size::Md, "")) disabled[!configured] {
                    span class="flex items-center" { (icons::solid(solid::ARROW_PATH, "")) span { (m(ctx, "scan")) } }
                }
            }
            ul class="mt-6 grid grid-cols-1 gap-5 sm:grid-cols-2 sm:gap-6 lg:grid-cols-4" {
                @for library in &libraries { (library_item(ctx, action, library)) }
            }
        }
        div class="mb-6 mt-10" {
            h2 class="heading" { (m(ctx, "manualscan")) }
            p class="description" { (m(ctx, "manualscanDescription")) }
        }
        div class="section" { (scan_box(ctx, action, &sync, active, "plex-scan")) }
        @if !setup {
            div class="mb-6 mt-10" {
                h2 class="heading" { (m(ctx, "tautulliSettings")) }
                p class="description" { (m(ctx, "tautulliSettingsDescription")) }
            }
            form method="post" action=(action) class="section" {
                (ctx.csrf_field())
                input type="hidden" name="op" value="tautulli";
                (row(ctx, Row::text("tautulliHostname", m(ctx, "hostname")).required(), html! {
                    div class="form-input-field" {
                        (scheme_prefix(ssl_t, "tautulliUseSsl"))
                        (url_input("tautulliHostname", &text_t("tautulliHostname", &tautulli["hostname"], ""), e("tautulliHostname").as_deref(), "rounded-r-only", None))
                    }
                    (forms::error("tautulliHostname", e("tautulliHostname").as_deref()))
                }))
                (row(ctx, Row::text("tautulliPort", m(ctx, "port")).required(), short("tautulliPort", &text_t("tautulliPort", &tautulli["port"], "8181"), e("tautulliPort").as_deref(), None)))
                (row(ctx, Row::check("tautulliUseSsl", m(ctx, "enablessl")), sp::checkbox("tautulliUseSsl", ssl_t, None)))
                (row(ctx, Row::text("tautulliUrlBase", m(ctx, "urlBase")), html! {
                    div class="form-input-field" { (url_input("tautulliUrlBase", &text_t("tautulliUrlBase", &tautulli["urlBase"], ""), e("tautulliUrlBase").as_deref(), "", None)) }
                    (forms::error("tautulliUrlBase", e("tautulliUrlBase").as_deref()))
                }))
                (row(ctx, Row::text("tautulliApiKey", m(ctx, "tautulliApiKey")).required(),
                    forms::sensitive(ctx, "tautulliApiKey", "tautulliApiKey", &text_t("tautulliApiKey", &tautulli["apiKey"], ""), "off", e("tautulliApiKey").as_deref(), false)))
                (row(ctx, Row::text("tautulliExternalUrl", m(ctx, "externalUrl")), html! {
                    div class="form-input-field" { (url_input("tautulliExternalUrl", &text_t("tautulliExternalUrl", &tautulli["externalUrl"], ""), e("tautulliExternalUrl").as_deref(), "", None)) }
                    (forms::error("tautulliExternalUrl", e("tautulliExternalUrl").as_deref()))
                }))
                (forms::save_bar(ctx, html! {}))
            }
        }
    }
}

/// What happens when a Plex form is sent. Ok(response) when it is done;
/// Err(state) when the page should show again with mistakes or servers.
pub async fn plex_post(ctx: &Ctx, back: &str, body: &str) -> Result<Response, Sent2> {
    let sent = Sent::parse(body);
    let done = |toasts: &[(&str, &str)]| Ok(see_other(back, &[flash_cookies(toasts)]));
    match sent.get("op").unwrap_or("") {
        "presets" => {
            let (code, devices) = ctx.api("GET", "/settings/plex/devices/servers", None).await;
            let mut state = Sent2 {
                sent: Some(sent),
                ..Default::default()
            };
            if (200..300).contains(&code) {
                state.presets = Some(devices.as_array().cloned().unwrap_or_default());
                state
                    .errors
                    .push(("__toast", mt(ctx, "toastPlexRefreshSuccess")));
            } else {
                state
                    .errors
                    .push(("__toast_error", mt(ctx, "toastPlexRefreshFailure")));
            }
            Err(state)
        }
        "save" => {
            let mut errors = Vec::new();
            let (mut host, mut port, mut ssl) = (
                sent.text("hostname"),
                sent.text("port"),
                sent.checked("useSsl"),
            );
            if let Some(preset) = sent.get("preset").filter(|p| *p != "manual") {
                let parts: Vec<&str> = preset.split('|').collect();
                if let [a, p, s] = parts.as_slice() {
                    host = a.to_string();
                    port = p.to_string();
                    ssl = *s == "true";
                }
            }
            if host.is_empty() {
                errors.push(("hostname", mt(ctx, "validationHostnameRequired")));
            }
            if !port_ok(&port) {
                errors.push(("port", mt(ctx, "validationPortRequired")));
            }
            let web = sent.text("webAppUrl");
            if !sp::yup_url(&web) {
                errors.push(("webAppUrl", mt(ctx, "validationUrl")));
            }
            if !errors.is_empty() {
                return Err(Sent2 {
                    sent: Some(sent),
                    errors,
                    presets: None,
                });
            }
            let payload =
                json!({ "ip": host, "port": number(&port), "useSsl": ssl, "webAppUrl": web });
            let code = ctx.api("POST", "/settings/plex", Some(&payload)).await.0;
            if !(200..300).contains(&code) {
                return done(&[("error", &mt(ctx, "toastPlexConnectingFailure"))]);
            }
            let success = mt(ctx, "toastPlexConnectingSuccess");
            match plex_sync(ctx).await {
                Some(error) => done(&[("success", &success), ("error", &error)]),
                None => done(&[("success", &success)]),
            }
        }
        "sync-libraries" => match plex_sync(ctx).await {
            Some(error) => done(&[("error", &error)]),
            None => done(&[]),
        },
        "toggle-library" => toggle(ctx, "plex", &sent, back).await,
        "start-scan" => {
            ctx.api(
                "POST",
                "/settings/plex/sync",
                Some(&json!({ "start": true })),
            )
            .await;
            done(&[])
        }
        "cancel-scan" => {
            ctx.api(
                "POST",
                "/settings/plex/sync",
                Some(&json!({ "cancel": true })),
            )
            .await;
            done(&[])
        }
        "tautulli" => {
            let t = |k: &str| sent.text(k);
            let (host, port, key) = (
                t("tautulliHostname"),
                t("tautulliPort"),
                t("tautulliApiKey"),
            );
            let any = !host.is_empty() || !port.is_empty() || !key.is_empty();
            let mut errors = Vec::new();
            if (any && host.is_empty()) || (!host.is_empty() && !hostname_pattern().is_match(&host))
            {
                errors.push(("tautulliHostname", mt(ctx, "validationHostnameRequired")));
            }
            if (!port.is_empty() && !port_ok(&port))
                || ((!host.is_empty() || !key.is_empty()) && port.is_empty())
            {
                errors.push(("tautulliPort", mt(ctx, "validationPortRequired")));
            }
            if let Some(e) = url_base_error(ctx, &t("tautulliUrlBase")) {
                errors.push(("tautulliUrlBase", e));
            }
            if (!host.is_empty() || !port.is_empty()) && key.is_empty() {
                errors.push(("tautulliApiKey", mt(ctx, "validationApiKey")));
            }
            if let Some(e) = url_error(ctx, &t("tautulliExternalUrl")) {
                errors.push(("tautulliExternalUrl", e));
            }
            if !errors.is_empty() {
                return Err(Sent2 {
                    sent: Some(sent),
                    errors,
                    presets: None,
                });
            }
            let payload = json!({
                "hostname": host,
                "port": number(&port),
                "useSsl": sent.checked("tautulliUseSsl"),
                "urlBase": t("tautulliUrlBase"),
                "apiKey": key,
                "externalUrl": t("tautulliExternalUrl"),
            });
            let code = ctx
                .api("POST", "/settings/tautulli", Some(&payload))
                .await
                .0;
            if (200..300).contains(&code) {
                done(&[("success", &mt(ctx, "toastTautulliSettingsSuccess"))])
            } else {
                done(&[("error", &mt(ctx, "toastTautulliSettingsFailure"))])
            }
        }
        _ => done(&[]),
    }
}

/// Reads the Plex libraries again; the message when it fails
async fn plex_sync(ctx: &Ctx) -> Option<String> {
    let (code, err) = ctx.api("POST", "/settings/plex/library/sync", None).await;
    if (200..300).contains(&code) {
        None
    } else if err["message"] == "CONNECTION_ERROR" {
        Some(tt!(
            ctx.lang(),
            &format!("{SCOPE}.invalidurlerror"),
            mediaServerName = "Plex"
        ))
    } else {
        Some(mt(ctx, "toastPlexSyncFailure"))
    }
}

async fn toggle(ctx: &Ctx, server: &str, sent: &Sent, back: &str) -> Result<Response, Sent2> {
    let id = sent.text("library");
    let enabled = sent.text("enabled") == "true";
    let code = ctx
        .api(
            "PUT",
            &format!("/settings/{server}/library/{}", urlencoding::encode(&id)),
            Some(&json!({ "enabled": enabled })),
        )
        .await
        .0;
    if (200..300).contains(&code) {
        Ok(see_other(back, &[]))
    } else {
        Ok(see_other(
            back,
            &[flash_cookies(&[(
                "error",
                &mt(ctx, "toggleLibraryFailure"),
            )])],
        ))
    }
}

/// Shows a page again with the toasts a Sent2 carries
fn with_toasts(mut ctx: Ctx, state: &Sent2) -> Ctx {
    let toast = state.errors.iter().find(|(k, _)| k.starts_with("__toast"));
    if let Some((kind, message)) = toast {
        ctx.flash = Some(super::Flash {
            appearance: if *kind == "__toast" {
                "success".into()
            } else {
                "error".into()
            },
            message: message.clone(),
            more: Vec::new(),
        });
    }
    ctx
}

pub async fn plex(ctx: Ctx) -> Response {
    if let Err(r) = sp::admin(&ctx) {
        return r;
    }
    let body = plex_section(&ctx, "/settings/plex", false, &Sent2::default()).await;
    let title = mt(&ctx, "plex");
    sp::page(&ctx, &title, body)
}

pub async fn plex_form(ctx: Ctx, body: String) -> Response {
    if let Err(r) = sp::admin(&ctx) {
        return r;
    }
    match plex_post(&ctx, "/settings/plex", &body).await {
        Ok(response) => response,
        Err(state) => {
            let ctx = with_toasts(ctx, &state);
            let page = plex_section(&ctx, "/settings/plex", false, &state).await;
            let title = mt(&ctx, "plex");
            sp::page(&ctx, &title, page)
        }
    }
}

// ---------------------------------------------------------------- jellyfin and emby

fn server_name(ctx: &Ctx) -> &'static str {
    match ctx.app.settings.media_server() {
        crate::settings::MediaServerType::Emby => "Emby",
        crate::settings::MediaServerType::Jellyfin => "Jellyfin",
        _ => "",
    }
}

/// SettingsJellyfin
pub async fn jellyfin_section(ctx: &Ctx, action: &str, setup: bool, state: &Sent2) -> Markup {
    let lang = ctx.lang();
    let data = ctx.get("/settings/jellyfin").await.unwrap_or(Value::Null);
    let sync = ctx
        .get("/settings/jellyfin/sync")
        .await
        .unwrap_or(Value::Null);
    let name = server_name(ctx);
    let mn = |key: &str| t!(lang, &format!("{SCOPE}.{key}"), mediaServerName = name);
    let sent = state.sent.as_ref().filter(|s| s.get("op") == Some("save"));
    let text = |field: &str, saved: &Value, default: &str| match sent {
        Some(s) => s.text(field),
        None => match saved {
            Value::String(s) if !s.is_empty() => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => default.to_string(),
        },
    };
    let ssl = match sent {
        Some(s) => s.checked("useSsl"),
        None => data["useSsl"] == true,
    };
    let libraries = data["libraries"].as_array().cloned().unwrap_or_default();
    let e = |f: &str| state.err(f);
    html! {
        div class="mb-6" {
            h2 class="heading" { (mn("jellyfinlibraries")) }
            p class="description" { (mn("jellyfinlibrariesDescription")) }
        }
        div class="section" {
            form method="post" action=(action) {
                (ctx.csrf_field())
                input type="hidden" name="op" value="sync-libraries";
                button type="submit" class=(widgets::button_class(Look::Default, Size::Md, "")) {
                    span class="flex items-center" { (icons::solid(solid::ARROW_PATH, "mr-1 h-5 w-5")) (m(ctx, "syncJellyfin")) }
                }
            }
            ul class="mt-6 grid grid-cols-1 gap-5 sm:grid-cols-2 sm:gap-6 lg:grid-cols-4" {
                @for library in &libraries { (library_item(ctx, action, library)) }
            }
        }
        div class="mb-6 mt-10" {
            h2 class="heading" { (m(ctx, "manualscanJellyfin")) }
            p class="description" { (mn("manualscanDescriptionJellyfin")) }
        }
        div class="section" { (scan_box(ctx, action, &sync, true, "jellyfin-scan")) }
        @if setup {
            div class="text-sm text-gray-400" {
                span class="mr-2" { (badges::badge(BadgeKind::Primary, None, "", m(ctx, "tip"))) }
                (m(ctx, "scanbackground"))
            }
        }
        div class="mb-6 mt-10" {
            h2 class="heading" { (mn("jellyfinSettings")) }
            p class="description" { (mn("jellyfinSettingsDescription")) }
        }
        form method="post" action=(action) class="section" {
            (ctx.csrf_field())
            input type="hidden" name="op" value="save";
            @if !setup {
                (row(ctx, Row::text("hostname", m(ctx, "hostname")).required(), html! {
                    div class="form-input-field" {
                        (scheme_prefix(ssl, "useSsl"))
                        (url_input("hostname", &text("hostname", &data["ip"], ""), e("hostname").as_deref(), "rounded-r-only", None))
                    }
                    (forms::error("hostname", e("hostname").as_deref()))
                }))
                (row(ctx, Row::text("port", m(ctx, "port")).required(), short("port", &text("port", &data["port"], "8096"), e("port").as_deref(), None)))
                (row(ctx, Row::check("useSsl", m(ctx, "enablessl")), html! {
                    input type="checkbox" id="useSsl" name="useSsl" value="true" checked[ssl] data-ssl-port="port";
                }))
            }
            (row(ctx, Row::text("apiKey", m(ctx, "apiKey")), forms::sensitive(ctx, "apiKey", "apiKey", &text("apiKey", &data["apiKey"], ""), "off", e("apiKey").as_deref(), false)))
            @if !setup {
                (row(ctx, Row::text("urlBase", m(ctx, "urlBase")), html! {
                    div class="form-input-field" { (url_input("urlBase", &text("urlBase", &data["urlBase"], ""), e("urlBase").as_deref(), "", None)) }
                    (forms::error("urlBase", e("urlBase").as_deref()))
                }))
            }
            (row(ctx, Row::text("jellyfinExternalUrl", m(ctx, "externalUrl")), html! {
                div class="form-input-field" { (url_input("jellyfinExternalUrl", &text("jellyfinExternalUrl", &data["externalHostname"], ""), e("jellyfinExternalUrl").as_deref(), "", None)) }
                (forms::error("jellyfinExternalUrl", e("jellyfinExternalUrl").as_deref()))
            }))
            (row(ctx, Row::text("jellyfinForgotPasswordUrl", m(ctx, "jellyfinForgotPasswordUrl")), html! {
                div class="form-input-field" { (url_input("jellyfinForgotPasswordUrl", &text("jellyfinForgotPasswordUrl", &data["jellyfinForgotPasswordUrl"], ""), e("jellyfinForgotPasswordUrl").as_deref(), "", None)) }
                (forms::error("jellyfinForgotPasswordUrl", e("jellyfinForgotPasswordUrl").as_deref()))
            }))
            div class={ "actions" (if setup { " mt-0 border-0" } else { "" }) } {
                div class="flex justify-end" {
                    span class="ml-3 inline-flex rounded-md shadow-sm" {
                        button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) {
                            span class="flex items-center" { (icons::line(crate::icons::outline::ARROW_DOWN_ON_SQUARE, "")) span { (t!(lang, "i18n.save")) } }
                        }
                    }
                }
            }
        }
    }
}

pub async fn jellyfin_post(
    ctx: &Ctx,
    back: &str,
    body: &str,
    setup: bool,
) -> Result<Response, Sent2> {
    let lang = ctx.lang();
    let name = server_name(ctx);
    let sent = Sent::parse(body);
    let done = |toasts: &[(&str, &str)]| Ok(see_other(back, &[flash_cookies(toasts)]));
    match sent.get("op").unwrap_or("") {
        "save" => {
            let data = ctx.get("/settings/jellyfin").await.unwrap_or(Value::Null);
            let t = |k: &str| sent.text(k);
            let (host, port, url_base, ssl) = if setup {
                (
                    data["ip"].as_str().unwrap_or("").to_string(),
                    data["port"]
                        .as_i64()
                        .map(|p| p.to_string())
                        .unwrap_or_else(|| "8096".into()),
                    data["urlBase"].as_str().unwrap_or("").to_string(),
                    data["useSsl"] == true,
                )
            } else {
                (
                    t("hostname"),
                    t("port"),
                    t("urlBase"),
                    sent.checked("useSsl"),
                )
            };
            let mut errors = Vec::new();
            if host.is_empty() {
                errors.push(("hostname", mt(ctx, "validationHostnameRequired")));
            }
            if (!port.is_empty() && !port_ok(&port)) || (!host.is_empty() && port.is_empty()) {
                errors.push(("port", mt(ctx, "validationPortRequired")));
            }
            if let Some(e) = url_base_error(ctx, &url_base) {
                errors.push(("urlBase", e));
            }
            if let Some(e) = url_error(ctx, &t("jellyfinExternalUrl")) {
                errors.push(("jellyfinExternalUrl", e));
            }
            if let Some(e) = url_error(ctx, &t("jellyfinForgotPasswordUrl")) {
                errors.push(("jellyfinForgotPasswordUrl", e));
            }
            if !errors.is_empty() {
                return Err(Sent2 {
                    sent: Some(sent),
                    errors,
                    presets: None,
                });
            }
            let payload = json!({
                "ip": host,
                "port": number(&port),
                "useSsl": ssl,
                "urlBase": url_base,
                "externalHostname": t("jellyfinExternalUrl"),
                "jellyfinForgotPasswordUrl": t("jellyfinForgotPasswordUrl"),
                "apiKey": t("apiKey"),
            });
            let (code, err) = ctx.api("POST", "/settings/jellyfin", Some(&payload)).await;
            if (200..300).contains(&code) {
                done(&[(
                    "success",
                    &tt!(
                        lang,
                        &format!("{SCOPE}.jellyfinSettingsSuccess"),
                        mediaServerName = name
                    ),
                )])
            } else if err["message"] == "INVALID_URL" {
                done(&[(
                    "error",
                    &tt!(
                        lang,
                        &format!("{SCOPE}.invalidurlerror"),
                        mediaServerName = name
                    ),
                )])
            } else {
                done(&[(
                    "error",
                    &tt!(
                        lang,
                        &format!("{SCOPE}.jellyfinSettingsFailure"),
                        mediaServerName = name
                    ),
                )])
            }
        }
        "sync-libraries" => {
            let (code, err) = ctx
                .api("POST", "/settings/jellyfin/library/sync", None)
                .await;
            if (200..300).contains(&code) {
                return done(&[]);
            }
            match err["message"].as_str() {
                Some("SYNC_ERROR_GROUPED_FOLDERS") => done(&[(
                    "warning",
                    &mt(ctx, "jellyfinSyncFailedAutomaticGroupedFolders"),
                )]),
                Some("CONNECTION_ERROR") => done(&[(
                    "error",
                    &tt!(
                        lang,
                        &format!("{SCOPE}.jellyfinSyncFailedConnectionError"),
                        mediaServerName = name
                    ),
                )]),
                Some("SYNC_ERROR_NO_LIBRARIES") => {
                    done(&[("error", &mt(ctx, "jellyfinSyncFailedNoLibrariesFound"))])
                }
                _ => done(&[("error", &mt(ctx, "jellyfinSyncFailedGenericError"))]),
            }
        }
        "toggle-library" => toggle(ctx, "jellyfin", &sent, back).await,
        "start-scan" => {
            ctx.api(
                "POST",
                "/settings/jellyfin/sync",
                Some(&json!({ "start": true })),
            )
            .await;
            done(&[])
        }
        "cancel-scan" => {
            ctx.api(
                "POST",
                "/settings/jellyfin/sync",
                Some(&json!({ "cancel": true })),
            )
            .await;
            done(&[])
        }
        _ => done(&[]),
    }
}

/// /settings/jellyfin is open to those who may manage settings
fn manager(ctx: &Ctx) -> Result<(), Response> {
    ctx.guard_any(&[P::ManageSettings]).map(|_| ())
}

pub async fn jellyfin(ctx: Ctx) -> Response {
    if let Err(r) = manager(&ctx) {
        return r;
    }
    let body = jellyfin_section(&ctx, "/settings/jellyfin", false, &Sent2::default()).await;
    sp::page(&ctx, "", body)
}

pub async fn jellyfin_form(ctx: Ctx, body: String) -> Response {
    if let Err(r) = manager(&ctx) {
        return r;
    }
    match jellyfin_post(&ctx, "/settings/jellyfin", &body, false).await {
        Ok(response) => response,
        Err(state) => {
            let page = jellyfin_section(&ctx, "/settings/jellyfin", false, &state).await;
            sp::page(&ctx, "", page)
        }
    }
}
