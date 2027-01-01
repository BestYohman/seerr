//! The notification agents' settings (SettingsNotifications and the
//! Notifications* pages): email, web push, Discord, Gotify, ntfy,
//! Pushbullet, Pushover, Slack, Telegram and webhooks.

use axum::extract::Path;
use axum::response::Response;
use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use super::forms::{self, Input, Sent};
use super::profile::{notification_types, types_sent};
use super::settings_pages::{self as sp, Row, Values, checkbox, row, short};
use super::widgets::{self, Look, Size, Tab};
use super::{Ctx, flash_cookie, see_other};
use crate::icons::{self, outline, solid};
use crate::{t, tt};

const AGENTS: [&str; 10] = [
    "email",
    "webpush",
    "discord",
    "gotify",
    "ntfy",
    "pushbullet",
    "pushover",
    "slack",
    "telegram",
    "webhook",
];

/// Every notification type, for the agents' type lists
const ALL_TYPES: i64 = 2 | 4 | 8 | 16 | 32 | 64 | 128 | 256 | 512 | 1024 | 2048 | 4096;

/// Where each agent keeps its messages, and their names
struct Words {
    scope: &'static str,
    enabled: &'static str,
    saved: &'static str,
    failed: &'static str,
    sending: &'static str,
    sent: &'static str,
    not_sent: &'static str,
}

fn words(agent: &str) -> Words {
    let base = "components.Settings.Notifications";
    let w = |scope, enabled, saved, failed, name: &'static str| -> Words {
        let (sending, sent, not_sent) = match name {
            "Email" => (
                "toastEmailTestSending",
                "toastEmailTestSuccess",
                "toastEmailTestFailed",
            ),
            "WebPush" => (
                "toastWebPushTestSending",
                "toastWebPushTestSuccess",
                "toastWebPushTestFailed",
            ),
            "Discord" => (
                "toastDiscordTestSending",
                "toastDiscordTestSuccess",
                "toastDiscordTestFailed",
            ),
            "Gotify" => (
                "toastGotifyTestSending",
                "toastGotifyTestSuccess",
                "toastGotifyTestFailed",
            ),
            "Ntfy" => (
                "toastNtfyTestSending",
                "toastNtfyTestSuccess",
                "toastNtfyTestFailed",
            ),
            "Pushbullet" => (
                "toastPushbulletTestSending",
                "toastPushbulletTestSuccess",
                "toastPushbulletTestFailed",
            ),
            "Pushover" => (
                "toastPushoverTestSending",
                "toastPushoverTestSuccess",
                "toastPushoverTestFailed",
            ),
            "Slack" => (
                "toastSlackTestSending",
                "toastSlackTestSuccess",
                "toastSlackTestFailed",
            ),
            "Telegram" => (
                "toastTelegramTestSending",
                "toastTelegramTestSuccess",
                "toastTelegramTestFailed",
            ),
            _ => (
                "toastWebhookTestSending",
                "toastWebhookTestSuccess",
                "toastWebhookTestFailed",
            ),
        };
        Words {
            scope,
            enabled,
            saved,
            failed,
            sending,
            sent,
            not_sent,
        }
    };
    match agent {
        "email" => w(
            base,
            "agentenabled",
            "emailsettingssaved",
            "emailsettingsfailed",
            "Email",
        ),
        "webpush" => w(
            "components.Settings.Notifications.NotificationsWebPush",
            "agentenabled",
            "webpushsettingssaved",
            "webpushsettingsfailed",
            "WebPush",
        ),
        "discord" => w(
            base,
            "agentenabled",
            "discordsettingssaved",
            "discordsettingsfailed",
            "Discord",
        ),
        "gotify" => w(
            "components.Settings.Notifications.NotificationsGotify",
            "agentenabled",
            "gotifysettingssaved",
            "gotifysettingsfailed",
            "Gotify",
        ),
        "ntfy" => w(
            "components.Settings.Notifications.NotificationsNtfy",
            "agentenabled",
            "ntfysettingssaved",
            "ntfysettingsfailed",
            "Ntfy",
        ),
        "pushbullet" => w(
            "components.Settings.Notifications.NotificationsPushbullet",
            "agentEnabled",
            "pushbulletSettingsSaved",
            "pushbulletSettingsFailed",
            "Pushbullet",
        ),
        "pushover" => w(
            "components.Settings.Notifications.NotificationsPushover",
            "agentenabled",
            "pushoversettingssaved",
            "pushoversettingsfailed",
            "Pushover",
        ),
        "slack" => w(
            "components.Settings.Notifications.NotificationsSlack",
            "agentenabled",
            "slacksettingssaved",
            "slacksettingsfailed",
            "Slack",
        ),
        "telegram" => w(
            base,
            "agentenabled",
            "telegramsettingssaved",
            "telegramsettingsfailed",
            "Telegram",
        ),
        _ => w(
            "components.Settings.Notifications.NotificationsWebhook",
            "agentenabled",
            "webhooksettingssaved",
            "webhooksettingsfailed",
            "Webhook",
        ),
    }
}

/// The webhook's default JSON payload, as Seerr's page writes it
pub fn default_payload() -> String {
    let payload = json!({
        "notification_type": "{{notification_type}}",
        "event": "{{event}}",
        "subject": "{{subject}}",
        "message": "{{message}}",
        "image": "{{image}}",
        "{{media}}": {
            "media_type": "{{media_type}}",
            "imdbId": "{{media_imdbid}}",
            "tmdbId": "{{media_tmdbid}}",
            "tvdbId": "{{media_tvdbid}}",
            "jellyfinMediaId": "{{media_jellyfinMediaId}}",
            "status": "{{media_status}}",
            "status4k": "{{media_status4k}}",
        },
        "{{request}}": {
            "request_id": "{{request_id}}",
            "requestedBy_email": "{{requestedBy_email}}",
            "requestedBy_username": "{{requestedBy_username}}",
            "requestedBy_avatar": "{{requestedBy_avatar}}",
            "requestedBy_jellyfinUserId": "{{requestedBy_jellyfinUserId}}",
            "requestedBy_settings_discordIds": "{{requestedBy_settings_discordIds}}",
            "requestedBy_settings_telegramChatId": "{{requestedBy_settings_telegramChatId}}",
        },
        "{{issue}}": {
            "issue_id": "{{issue_id}}",
            "issue_type": "{{issue_type}}",
            "issue_status": "{{issue_status}}",
            "reportedBy_email": "{{reportedBy_email}}",
            "reportedBy_username": "{{reportedBy_username}}",
            "reportedBy_avatar": "{{reportedBy_avatar}}",
            "reportedBy_settings_discordIds": "{{reportedBy_settings_discordIds}}",
            "reportedBy_settings_telegramChatId": "{{reportedBy_settings_telegramChatId}}",
        },
        "{{comment}}": {
            "comment_message": "{{comment_message}}",
            "commentedBy_email": "{{commentedBy_email}}",
            "commentedBy_username": "{{commentedBy_username}}",
            "commentedBy_avatar": "{{commentedBy_avatar}}",
            "commentedBy_settings_discordIds": "{{commentedBy_settings_discordIds}}",
            "commentedBy_settings_telegramChatId": "{{commentedBy_settings_telegramChatId}}",
        },
        "{{extra}}": [],
    });
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
    serde::Serialize::serialize(&payload, &mut ser).expect("payload");
    String::from_utf8(out).unwrap_or_default()
}

fn link(href: &str) -> maud::PreEscaped<String> {
    PreEscaped(format!(
        "<a href=\"{href}\" class=\"text-white underline transition duration-300\" target=\"_blank\" rel=\"noreferrer\">"
    ))
}

/// A text box that password managers leave alone
fn plain(
    id: &str,
    value: &str,
    error: Option<&str>,
    inputmode: Option<&str>,
    placeholder: Option<&str>,
) -> Markup {
    html! {
        div class="form-input-field" {
            input id=(id) name=(id) type="text" value=(value) inputmode=[inputmode] placeholder=[placeholder] autocomplete="off"
                data-form-type="other" data-1pignore="true" data-lpignore="true" data-bwignore="true"
                aria-invalid=[error.map(|_| "true")] aria-describedby=[error.map(|_| format!("{id}-error"))];
        }
        (forms::error(id, error))
    }
}

fn locale_select(ctx: &Ctx, value: &str) -> Markup {
    let lang = ctx.lang();
    let value = if value.is_empty() { "en" } else { value };
    row(
        ctx,
        Row::text("locale", t!(lang, "i18n.notificationLocale")),
        html! {
            div class="form-input-field" {
                select id="locale" name="locale" {
                    @for (code, name) in forms::locales() {
                        option value=(code) lang=(code) selected[value == code] { (name) }
                    }
                }
            }
        },
    )
}

pub async fn agent(ctx: Ctx, Path(agent): Path<String>) -> Response {
    agent_page(ctx, agent, None).await
}

pub async fn agent_post(ctx: Ctx, Path(agent): Path<String>, body: String) -> Response {
    agent_page(ctx, agent, Some(body)).await
}

async fn agent_page(ctx: Ctx, agent: String, body: Option<String>) -> Response {
    if let Err(r) = sp::admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    if !AGENTS.contains(&agent.as_str()) {
        return widgets::error_page(&ctx, 404);
    }
    let w = words(&agent);
    let Some(data) = ctx.get(&format!("/settings/notifications/{agent}")).await else {
        return widgets::error_page(&ctx, 500);
    };
    let m = |k: &str| tt!(lang, &format!("{}.{k}", w.scope));
    let sent = body.as_deref().map(Sent::parse);
    let mut errors: Vec<(&str, String)> = Vec::new();
    let mut payload_override: Option<String> = None;
    let has_types = !matches!(agent.as_str(), "email" | "webpush");
    let mut types = data["types"].as_i64().unwrap_or(0);
    let mut enabled = data["enabled"] == true;
    if let Some(sent) = &sent {
        let op = sent.get("op").unwrap_or("save");
        if op == "reset" {
            payload_override = Some(default_payload());
        }
        enabled = sent.checked("enabled");
        if has_types {
            let chosen = types_sent(sent);
            // Ticking a type turns the agent on, as Seerr's page does; with
            // the agent off its types show empty but stay as they were
            if chosen != 0 {
                types = chosen;
                enabled = true;
            } else if enabled {
                types = 0;
            }
        }
        let (options, mut found) = options(&ctx, &agent, sent, &data, enabled, types);
        errors.append(&mut found);
        if op != "reset" && op != "test" && has_types && enabled && types == 0 {
            errors.push(("types", m("validationTypes")));
        }
        if op != "reset" && errors.is_empty() {
            let mut payload = json!({ "enabled": enabled, "options": options });
            if has_types {
                payload["types"] = json!(types);
            }
            if agent != "pushbullet" && agent != "webhook" {
                payload["embedPoster"] = json!(sent.checked("embedPoster"));
            }
            if op == "test" {
                payload["enabled"] = json!(true);
                if agent == "email"
                    && let Some(o) = payload["options"].as_object_mut()
                {
                    o.remove("userEmailRequired");
                }
                let code = ctx
                    .api(
                        "POST",
                        &format!("/settings/notifications/{agent}/test"),
                        Some(&payload),
                    )
                    .await
                    .0;
                let (appearance, key) = if (200..300).contains(&code) {
                    ("success", w.sent)
                } else {
                    ("error", w.not_sent)
                };
                return see_other(&ctx.path, &[flash_cookie(appearance, &m(key))]);
            }
            let code = ctx
                .api(
                    "POST",
                    &format!("/settings/notifications/{agent}"),
                    Some(&payload),
                )
                .await
                .0;
            let (appearance, key) = if (200..300).contains(&code) {
                ("success", w.saved)
            } else {
                ("error", w.failed)
            };
            return see_other(&ctx.path, &[flash_cookie(appearance, &m(key))]);
        }
    }
    let v = Values {
        data: &data,
        sent: sent.as_ref(),
    };
    let err = |f: &str| errors.iter().find(|(k, _)| *k == f).map(|(_, m)| m.clone());
    let body_markup = form_body(&ctx, &agent, &v, &err, payload_override.as_deref()).await;
    let type_list = if has_types {
        notification_types(
            &ctx,
            None,
            ALL_TYPES,
            if enabled { types } else { 0 },
            err("types").as_deref(),
        )
    } else {
        html! {}
    };
    let https = ctx.origin().starts_with("https");
    let inner = html! {
        @if agent == "webpush" {
            div data-https-warning class=[https.then_some("hidden")] {
                (widgets::alert("warning", Some(t!(lang, &format!("{}.httpsRequirement", w.scope))), None))
            }
        }
        form method="post" action=(ctx.path) class="section" {
            (ctx.csrf_field())
            (sp::default_submit("save"))
            div class="form-row" {
                label for="enabled" class="checkbox-label" {
                    (t!(lang, &format!("{}.{}", w.scope, w.enabled)))
                    span class="label-required" { "*" }
                }
                div class="form-input-area" {
                    input type="checkbox" id="enabled" name="enabled" value="true" checked[enabled] data-auto-enable;
                }
            }
            @if agent != "pushbullet" && agent != "webhook" {
                (row(&ctx, Row::check("embedPoster", t!(lang, &format!("{}.embedPoster", w.scope))), checkbox("embedPoster", v.on("embedPoster", "/embedPoster"), None)))
            }
            (body_markup)
            (type_list)
            div class="actions" {
                div class="flex justify-end" {
                    span class="ml-3 inline-flex rounded-md shadow-sm" {
                        button type="submit" name="op" value="test" class=(widgets::button_class(Look::Warning, Size::Md, "")) data-sending=(m(w.sending)) {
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
    };
    let reset_toast = payload_override.is_some().then(|| m("resetPayloadSuccess"));
    let mut page_ctx = ctx;
    if let Some(message) = reset_toast {
        page_ctx.flash = Some(super::Flash {
            appearance: "success".into(),
            message,
            more: Vec::new(),
        });
    }
    layout(&page_ctx, &agent, inner)
}

/// SettingsNotifications: the agents as buttons, then the agent's form
fn layout(ctx: &Ctx, agent: &str, inner: Markup) -> Response {
    let lang = ctx.lang();
    let scope = "components.Settings";
    let tab = |name: &str, text: String, icon: Markup| Tab {
        route: format!("/settings/notifications/{name}"),
        active: agent == name,
        hidden: false,
        allowed: true,
        content: Some(html! { span class="flex items-center" { (icon) (text) } }),
        text,
    };
    let logo = |name: &str| widgets::logo(&format!("extlogos/{name}.svg"), "mr-2 h-4");
    let tabs = vec![
        tab(
            "email",
            tt!(lang, &format!("{scope}.email")),
            icons::line(outline::ENVELOPE, "mr-2 h-4"),
        ),
        tab(
            "webpush",
            tt!(lang, &format!("{scope}.webpush")),
            icons::line(outline::CLOUD, "mr-2 h-4"),
        ),
        tab("discord", "Discord".into(), logo("discord")),
        tab("gotify", "Gotify".into(), logo("gotify")),
        tab("ntfy", "ntfy.sh".into(), logo("ntfy")),
        tab("pushbullet", "Pushbullet".into(), logo("pushbullet")),
        tab("pushover", "Pushover".into(), logo("pushover")),
        tab("slack", "Slack".into(), logo("slack")),
        tab("telegram", "Telegram".into(), logo("telegram")),
        tab(
            "webhook",
            tt!(lang, &format!("{scope}.webhook")),
            icons::line(outline::BOLT, "mr-2 h-4"),
        ),
    ];
    let label = tt!(lang, &format!("{scope}.notificationsettings"));
    sp::page(
        ctx,
        &tt!(lang, &format!("{scope}.notifications")),
        html! {
            (sp::heading(t!(lang, &format!("{scope}.notificationsettings")), Some(t!(lang, &format!("{scope}.notificationAgentSettingsDescription")))))
            (widgets::settings_tabs(ctx, true, Some(&label), &tabs))
            div class="section" { (inner) }
        },
    )
}

/// What a form sent, as the agent's options, with any mistakes
fn options(
    ctx: &Ctx,
    agent: &str,
    s: &Sent,
    data: &Value,
    enabled: bool,
    types: i64,
) -> (Value, Vec<(&'static str, String)>) {
    let lang = ctx.lang();
    let w = words(agent);
    let m = |k: &str| tt!(lang, &format!("{}.{k}", w.scope));
    let t = |k: &str| s.text(k);
    let mut errors: Vec<(&'static str, String)> = Vec::new();
    let number = |k: &str| -> Value {
        let v = s.text(k);
        match v.trim().parse::<f64>() {
            Ok(n) if n.fract() == 0.0 => json!(n as i64),
            Ok(n) => json!(n),
            Err(_) if v.trim().is_empty() => json!(0),
            Err(_) => Value::Null,
        }
    };
    let options = match agent {
        "email" => {
            let from = t("emailFrom");
            if (enabled && from.is_empty()) || (!from.is_empty() && !forms::is_email(&from)) {
                errors.push(("emailFrom", m("validationEmail")));
            }
            if enabled && t("smtpHost").is_empty() {
                errors.push(("smtpHost", m("validationSmtpHostRequired")));
            }
            let port = t("smtpPort");
            if (enabled && port.trim().is_empty())
                || (!port.trim().is_empty() && port.trim().parse::<f64>().is_err())
            {
                errors.push(("smtpPort", m("validationSmtpPortRequired")));
            }
            let (key, pass) = (t("pgpPrivateKey"), t("pgpPassword"));
            let pattern = regex::Regex::new(
                r"(?s)-----BEGIN PGP PRIVATE KEY BLOCK-----.+-----END PGP PRIVATE KEY BLOCK-----",
            )
            .expect("pattern");
            if (!pass.is_empty() && key.is_empty()) || (!key.is_empty() && !pattern.is_match(&key))
            {
                errors.push(("pgpPrivateKey", m("validationPgpPrivateKey")));
            }
            if !key.is_empty() && pass.is_empty() {
                errors.push(("pgpPassword", m("validationPgpPassword")));
            }
            let enc = t("encryption");
            json!({
                "userEmailRequired": s.checked("userEmailRequired"),
                "usePublicLogo": s.checked("usePublicLogo"),
                "emailFrom": from,
                "smtpHost": t("smtpHost"),
                "smtpPort": number("smtpPort"),
                "secure": enc == "implicit",
                "ignoreTls": enc == "none",
                "requireTls": enc == "opportunistic",
                "authUser": t("authUser"),
                "authPass": t("authPass"),
                "allowSelfSigned": s.checked("allowSelfSigned"),
                "senderName": t("senderName"),
                "pgpPrivateKey": key,
                "pgpPassword": pass,
            })
        }
        "webpush" => json!({}),
        "discord" => {
            if !sp::yup_url(&t("botAvatarUrl")) {
                errors.push(("botAvatarUrl", m("validationUrl")));
            }
            let hook = t("webhookUrl");
            if (enabled && hook.is_empty()) || !sp::yup_url(&hook) {
                errors.push(("webhookUrl", m("validationUrl")));
            }
            let id_pattern = regex::Regex::new(r"^\d{17,19}$").expect("pattern");
            if !t("webhookRoleId").is_empty() && !id_pattern.is_match(&t("webhookRoleId")) {
                errors.push(("webhookRoleId", m("validationWebhookRoleId")));
            }
            if !t("webhookThreadId").is_empty() && !id_pattern.is_match(&t("webhookThreadId")) {
                errors.push(("webhookThreadId", m("validationWebhookThreadId")));
            }
            let locale = if t("locale").is_empty() {
                data["options"]["locale"]
                    .as_str()
                    .unwrap_or("en")
                    .to_string()
            } else {
                t("locale")
            };
            json!({
                "botUsername": t("botUsername"),
                "botAvatarUrl": t("botAvatarUrl"),
                "webhookUrl": hook,
                "webhookRoleId": t("webhookRoleId"),
                "webhookThreadId": t("webhookThreadId"),
                "enableMentions": s.checked("enableMentions"),
                "locale": locale,
                "useUserLocale": s.checked("useUserLocale"),
            })
        }
        "gotify" => {
            let url = t("url");
            if (enabled && url.is_empty()) || !sp::valid_url(&url) {
                errors.push(("url", m("validationUrlRequired")));
            } else if url.ends_with('/') {
                errors.push(("url", m("validationUrlTrailingSlash")));
            }
            if enabled && t("token").is_empty() {
                errors.push(("token", m("validationTokenRequired")));
            }
            let priority = t("priority");
            if enabled && (priority.is_empty() || priority.chars().count() > 9) {
                errors.push(("priority", m("validationPriorityRequired")));
            }
            json!({ "url": url, "token": t("token"), "priority": number("priority"), "locale": t("locale") })
        }
        "ntfy" => {
            let url = t("url");
            if (enabled && url.is_empty()) || !sp::valid_url(&url) {
                errors.push(("url", m("validationNtfyUrl")));
            }
            if enabled && t("topic").is_empty() {
                errors.push(("topic", m("validationNtfyTopic")));
            }
            let priority = s.number("priority");
            if enabled && !priority.is_some_and(|p| (1..=5).contains(&p)) {
                errors.push(("priority", m("validationPriorityRequired")));
            }
            let token_auth = s.checked("authMethodToken");
            let user_auth = s.checked("authMethodUsernamePassword") && !token_auth;
            json!({
                "url": url,
                "topic": t("topic"),
                "tags": t("tags"),
                "authMethodUsernamePassword": user_auth,
                "username": t("username"),
                "password": t("password"),
                "authMethodToken": token_auth,
                "token": t("token"),
                "priority": number("priority"),
                "locale": t("locale"),
            })
        }
        "pushbullet" => {
            if enabled && t("accessToken").is_empty() {
                errors.push(("accessToken", m("validationAccessTokenRequired")));
            }
            json!({ "accessToken": t("accessToken"), "channelTag": t("channelTag") })
        }
        "pushover" => {
            let pattern = regex::Regex::new(r"(?i)^[a-z\d]{30}$").expect("pattern");
            for (field, key) in [
                ("accessToken", "validationAccessTokenRequired"),
                ("userToken", "validationUserTokenRequired"),
            ] {
                let v = t(field);
                if (enabled && v.is_empty()) || (!v.is_empty() && !pattern.is_match(&v)) {
                    errors.push((
                        if field == "accessToken" {
                            "accessToken"
                        } else {
                            "userToken"
                        },
                        m(key),
                    ));
                }
            }
            json!({ "accessToken": t("accessToken"), "userToken": t("userToken"), "sound": t("sound") })
        }
        "slack" => {
            let hook = t("webhookUrl");
            if (enabled && hook.is_empty()) || !sp::yup_url(&hook) {
                errors.push(("webhookUrl", m("validationWebhookUrl")));
            }
            json!({ "webhookUrl": hook, "locale": t("locale") })
        }
        "telegram" => {
            if enabled && t("botAPI").is_empty() {
                errors.push(("botAPI", m("validationBotAPIRequired")));
            }
            let chat = t("chatId");
            if (enabled && types != 0 && chat.is_empty())
                || (!chat.is_empty()
                    && !regex::Regex::new(r"^-?\d+$")
                        .expect("pattern")
                        .is_match(&chat))
            {
                errors.push(("chatId", m("validationChatIdRequired")));
            }
            let thread = t("messageThreadId");
            if !thread.is_empty() && !thread.chars().all(|c| c.is_ascii_digit()) {
                errors.push(("messageThreadId", m("validationMessageThreadId")));
            }
            json!({
                "botAPI": t("botAPI"),
                "chatId": chat,
                "messageThreadId": thread,
                "sendSilently": s.checked("sendSilently"),
                "botUsername": t("botUsername"),
            })
        }
        _ => {
            let hook = t("webhookUrl");
            let variables = s.checked("supportVariables");
            if (enabled && hook.is_empty()) || !(variables || sp::valid_url(&hook)) {
                errors.push(("webhookUrl", m("validationWebhookUrl")));
            }
            let keys = s.all("headerKey");
            let values = s.all("headerValue");
            let headers: Vec<(String, String)> = keys
                .iter()
                .zip(values.iter())
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .collect();
            if headers.iter().any(|(k, v)| k.is_empty() != v.is_empty()) {
                errors.push(("customHeaders", m("customHeadersIncomplete")));
            } else if !t("authHeader").is_empty()
                && headers
                    .iter()
                    .any(|(k, v)| !v.is_empty() && k.to_lowercase() == "authorization")
            {
                errors.push(("customHeaders", m("customHeadersAuthConflict")));
            }
            let json_payload = t("jsonPayload");
            if (enabled && json_payload.is_empty())
                || serde_json::from_str::<Value>(&json_payload).is_err()
            {
                errors.push(("jsonPayload", m("validationJsonPayloadRequired")));
            }
            let headers: Vec<Value> = headers
                .into_iter()
                .filter(|(k, v)| !k.is_empty() && !v.is_empty())
                .map(|(k, v)| json!({ "key": k, "value": v }))
                .collect();
            json!({
                "webhookUrl": hook,
                "jsonPayload": json_payload,
                "authHeader": t("authHeader"),
                "customHeaders": headers,
                "supportVariables": variables,
            })
        }
    };
    (options, errors)
}

/// The fields of each agent's form
async fn form_body(
    ctx: &Ctx,
    agent: &str,
    v: &Values<'_>,
    err: &(dyn Fn(&str) -> Option<String> + Sync),
    payload: Option<&str>,
) -> Markup {
    let lang = ctx.lang();
    let w = words(agent);
    let m = |k: &str| t!(lang, &format!("{}.{k}", w.scope));
    let mt = |k: &str| tt!(lang, &format!("{}.{k}", w.scope));
    let o = |field: &str| v.text(field, &format!("/options/{field}"));
    let on = |field: &str| v.on(field, &format!("/options/{field}"));
    let e = |f: &str| err(f);
    match agent {
        "email" => {
            let encryption = match v.sent {
                Some(s) => s.text("encryption"),
                None => {
                    let opt = &v.data["options"];
                    if opt["secure"] == true {
                        "implicit"
                    } else if opt["requireTls"] == true {
                        "opportunistic"
                    } else if opt["ignoreTls"] == true {
                        "none"
                    } else {
                        "default"
                    }
                    .to_string()
                }
            };
            let port = {
                let p = o("smtpPort");
                if p.is_empty() && v.sent.is_none() {
                    "587".to_string()
                } else {
                    p
                }
            };
            html! {
                (row(ctx, Row::check("usePublicLogo", m("usePublicLogo")).tip(m("usePublicLogoTip")), checkbox("usePublicLogo", on("usePublicLogo"), None)))
                (row(ctx, Row::check("userEmailRequired", m("userEmailRequired")), checkbox("userEmailRequired", on("userEmailRequired"), None)))
                (row(ctx, Row::text("senderName", m("senderName")), forms::input(Input::new("senderName", &o("senderName")))))
                (row(ctx, Row::text("emailFrom", m("emailsender")).required(), plain("emailFrom", &o("emailFrom"), e("emailFrom").as_deref(), Some("email"), None)))
                (row(ctx, Row::text("smtpHost", m("smtpHost")).required(), plain("smtpHost", &o("smtpHost"), e("smtpHost").as_deref(), Some("url"), None)))
                (row(ctx, Row::text("smtpPort", m("smtpPort")).required(), short("smtpPort", &port, e("smtpPort").as_deref(), None)))
                (row(ctx, Row::text("encryption", m("encryption")).required().tip(m("encryptionTip")), html! {
                    div class="form-input-field" {
                        select id="encryption" name="encryption" {
                            @for (value, key) in [("none", "encryptionNone"), ("default", "encryptionDefault"), ("opportunistic", "encryptionOpportunisticTls"), ("implicit", "encryptionImplicitTls")] {
                                option value=(value) selected[encryption == value] { (m(key)) }
                            }
                        }
                    }
                }))
                (row(ctx, Row::check("allowSelfSigned", m("allowselfsigned")), checkbox("allowSelfSigned", on("allowSelfSigned"), None)))
                (row(ctx, Row::text("authUser", m("authUser")), plain("authUser", &o("authUser"), None, None, None)))
                (row(ctx, Row::text("authPass", m("authPass")), forms::sensitive(ctx, "authPass", "authPass", &o("authPass"), "off", None, false)))
                (row(ctx, Row::text("pgpPrivateKey", m("pgpPrivateKey")).badges(&["advanced"]).tip(crate::i18n::html(lang, &format!("{}.pgpPrivateKeyTip", w.scope), &[("OpenPgpLink", link("https://www.openpgp.org/").into())])), html! {
                    div class="form-input-field" {
                        textarea id="pgpPrivateKey" name="pgpPrivateKey" rows="10" class="rounded-l-only font-mono text-xs" style="-webkit-text-security: disc"
                            autocomplete="off" data-form-type="other" data-1pignore="true" data-lpignore="true" data-bwignore="true"
                            aria-invalid=[e("pgpPrivateKey").map(|_| "true")] aria-describedby=[e("pgpPrivateKey").map(|_| "pgpPrivateKey-error")] { (o("pgpPrivateKey")) }
                        button type="button" class="input-action" aria-label=(tt!(lang, "components.Common.SensitiveInput.show")) data-reveal-area="pgpPrivateKey"
                            data-show=(tt!(lang, "components.Common.SensitiveInput.show")) data-hide=(tt!(lang, "components.Common.SensitiveInput.hide")) {
                            span data-eye-closed { (icons::solid(solid::EYE_SLASH, "")) }
                            span data-eye-open class="hidden" { (icons::solid(solid::EYE, "")) }
                        }
                    }
                    (forms::error("pgpPrivateKey", e("pgpPrivateKey").as_deref()))
                }))
                (row(ctx, Row::text("pgpPassword", m("pgpPassword")).badges(&["advanced"]).tip(crate::i18n::html(lang, &format!("{}.pgpPasswordTip", w.scope), &[("OpenPgpLink", link("https://www.openpgp.org/").into())])),
                    forms::sensitive(ctx, "pgpPassword", "pgpPassword", &o("pgpPassword"), "off", e("pgpPassword").as_deref(), false)))
            }
        }
        "webpush" => html! {},
        "discord" => {
            let user_locale = on("useUserLocale");
            let app_title = ctx.app.settings.application_title();
            html! {
                (row(ctx, Row::text("webhookUrl", m("webhookUrl")).required().tip(crate::i18n::html(lang, &format!("{}.webhookUrlTip", w.scope), &[("DiscordWebhookLink", link("https://support.discord.com/hc/en-us/articles/228383668-Intro-to-Webhooks").into())])),
                    forms::input(Input { inputmode: Some("url"), error: e("webhookUrl").as_deref(), ..Input::new("webhookUrl", &o("webhookUrl")) })))
                (row(ctx, Row::text("botUsername", m("botUsername")), plain("botUsername", &o("botUsername"), e("botUsername").as_deref(), None, Some(&app_title))))
                (row(ctx, Row::text("botAvatarUrl", m("botAvatarUrl")), forms::input(Input { inputmode: Some("url"), error: e("botAvatarUrl").as_deref(), ..Input::new("botAvatarUrl", &o("botAvatarUrl")) })))
                (row(ctx, Row::text("webhookRoleId", m("webhookRoleId")), forms::input(Input { error: e("webhookRoleId").as_deref(), ..Input::new("webhookRoleId", &o("webhookRoleId")) })))
                (row(ctx, Row::text("webhookThreadId", m("webhookThreadId")).tip(m("webhookThreadIdTip")), forms::input(Input { error: e("webhookThreadId").as_deref(), ..Input::new("webhookThreadId", &o("webhookThreadId")) })))
                (row(ctx, Row::check("enableMentions", m("enableMentions")), checkbox("enableMentions", on("enableMentions"), None)))
                (row(ctx, Row::check("useUserLocale", m("useUserLocale")), checkbox("useUserLocale", user_locale, None)))
                (sp::shown_when("useUserLocale:off", !user_locale, locale_select(ctx, &o("locale"))))
            }
        }
        "gotify" => html! {
            (row(ctx, Row::text("url", m("url")).required(), forms::input(Input { error: e("url").as_deref(), ..Input::new("url", &o("url")) })))
            (row(ctx, Row::text("token", m("token")).required(), forms::input(Input { error: e("token").as_deref(), ..Input::new("token", &o("token")) })))
            (row(ctx, Row::text("priority", m("priority")).required(), short("priority", &o("priority"), e("priority").as_deref(), None)))
            (locale_select(ctx, &o("locale")))
        },
        "ntfy" => {
            let user_auth = on("authMethodUsernamePassword");
            let token_auth = on("authMethodToken");
            let priority = {
                let p = o("priority");
                if p.is_empty() { "3".to_string() } else { p }
            };
            html! {
                (row(ctx, Row::text("url", m("url")).required(), forms::input(Input { inputmode: Some("url"), error: e("url").as_deref(), ..Input::new("url", &o("url")) })))
                (row(ctx, Row::text("topic", m("topic")).required(), forms::input(Input { error: e("topic").as_deref(), ..Input::new("topic", &o("topic")) })))
                (row(ctx, Row::text("tags", m("tags")), forms::input(Input { placeholder: Some(&mt("tagsPlaceholder")), ..Input::new("tags", &o("tags")) })))
                (row(ctx, Row::check("authMethodUsernamePassword", m("usernamePasswordAuth")), html! {
                    input type="checkbox" id="authMethodUsernamePassword" name="authMethodUsernamePassword" value="true" checked[user_auth] disabled[token_auth] data-excludes="authMethodToken";
                }))
                (sp::shown_when("authMethodUsernamePassword:on", user_auth, html! {
                    div class="ml-4 mr-2" {
                        (row(ctx, Row::text("username", m("username")), forms::input(Input::new("username", &o("username")))))
                        (row(ctx, Row::text("password", m("password")), forms::sensitive(ctx, "password", "password", &o("password"), "off", None, false)))
                    }
                }))
                (row(ctx, Row::check("authMethodToken", m("tokenAuth")), html! {
                    input type="checkbox" id="authMethodToken" name="authMethodToken" value="true" checked[token_auth] disabled[user_auth] data-excludes="authMethodUsernamePassword";
                }))
                (sp::shown_when("authMethodToken:on", token_auth, html! {
                    div class="ml-4 mr-2" {
                        (row(ctx, Row::text("token", m("token")), forms::sensitive(ctx, "token", "token", &o("token"), "off", None, false)))
                    }
                }))
                (row(ctx, Row::text("priority", m("priority")), html! {
                    div class="form-input-field" {
                        select id="priority" name="priority" {
                            @for (value, name) in [("1", "Minimum"), ("2", "Low"), ("3", "Default"), ("4", "High"), ("5", "Urgent")] {
                                option value=(value) selected[priority == value] { (name) }
                            }
                        }
                    }
                    (forms::error("priority", e("priority").as_deref()))
                }))
                (locale_select(ctx, &o("locale")))
            }
        }
        "pushbullet" => html! {
            (row(ctx, Row::text("accessToken", m("accessToken")).required().tip(crate::i18n::html(lang, &format!("{}.accessTokenTip", w.scope), &[("PushbulletSettingsLink", link("https://www.pushbullet.com/#settings/account").into())])),
                forms::sensitive(ctx, "accessToken", "accessToken", &o("accessToken"), "one-time-code", e("accessToken").as_deref(), false)))
            (row(ctx, Row::text("channelTag", m("channelTag")), forms::input(Input::new("channelTag", &o("channelTag")))))
        },
        "pushover" => {
            let token = v.data["options"]["accessToken"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let sounds = if token.is_empty() {
                Vec::new()
            } else {
                ctx.get(&format!(
                    "/settings/notifications/pushover/sounds?token={}",
                    urlencoding::encode(&token)
                ))
                .await
                .and_then(|s| s.as_array().cloned())
                .unwrap_or_default()
            };
            let sound = o("sound");
            html! {
                (row(ctx, Row::text("accessToken", m("accessToken")).required().tip(crate::i18n::html(lang, &format!("{}.accessTokenTip", w.scope), &[("ApplicationRegistrationLink", link("https://pushover.net/api#registration").into())])),
                    forms::input(Input { error: e("accessToken").as_deref(), ..Input::new("accessToken", &o("accessToken")) })))
                (row(ctx, Row::text("userToken", m("userToken")).required().tip(crate::i18n::html(lang, &format!("{}.userTokenTip", w.scope), &[("UsersGroupsLink", link("https://pushover.net/api#identifiers").into())])),
                    forms::input(Input { error: e("userToken").as_deref(), ..Input::new("userToken", &o("userToken")) })))
                (row(ctx, Row::text("sound", m("sound")), html! {
                    div class="form-input-field" {
                        select id="sound" name="sound" disabled[sounds.is_empty()] {
                            option value="" { (m("deviceDefault")) }
                            @for s in &sounds {
                                option value=(s["name"].as_str().unwrap_or("")) selected[s["name"].as_str() == Some(sound.as_str())] { (s["description"].as_str().unwrap_or("")) }
                            }
                        }
                    }
                }))
            }
        }
        "slack" => html! {
            (row(ctx, Row::text("webhookUrl", m("webhookUrl")).required().tip(crate::i18n::html(lang, &format!("{}.webhookUrlTip", w.scope), &[("WebhookLink", link("https://my.slack.com/services/new/incoming-webhook/").into())])),
                forms::input(Input { inputmode: Some("url"), error: e("webhookUrl").as_deref(), ..Input::new("webhookUrl", &o("webhookUrl")) })))
            (locale_select(ctx, &o("locale")))
        },
        "telegram" => html! {
            (row(ctx, Row::text("botAPI", m("botAPI")).required().tip(crate::i18n::html(lang, &format!("{}.botApiTip", w.scope), &[
                ("CreateBotLink", link("https://core.telegram.org/bots#6-botfather").into()),
                ("GetIdBotLink", link("https://telegram.me/get_id_bot").into()),
                ("code", PreEscaped("<code class=\"bg-gray-800/50\">".to_string()).into()),
            ])), forms::sensitive(ctx, "botAPI", "botAPI", &o("botAPI"), "off", e("botAPI").as_deref(), false)))
            (row(ctx, Row::text("botUsername", m("botUsername")).tip(m("botUsernameTip")), plain("botUsername", &o("botUsername"), e("botUsername").as_deref(), None, None)))
            (row(ctx, Row::text("chatId", m("chatId")).required().tip(crate::i18n::html(lang, &format!("{}.chatIdTip", w.scope), &[
                ("GetIdBotLink", link("https://telegram.me/get_id_bot").into()),
            ])), plain("chatId", &o("chatId"), e("chatId").as_deref(), None, None)))
            (row(ctx, Row::text("messageThreadId", m("messageThreadId")).tip(m("messageThreadIdTip")),
                forms::input(Input { error: e("messageThreadId").as_deref(), ..Input::new("messageThreadId", &o("messageThreadId")) })))
            (row(ctx, Row::check("sendSilently", m("sendSilently")).tip(m("sendSilentlyTip")), checkbox("sendSilently", on("sendSilently"), None)))
        },
        _ => {
            let variables = on("supportVariables");
            let headers: Vec<(String, String)> = match v.sent {
                Some(s) => s
                    .all("headerKey")
                    .iter()
                    .zip(s.all("headerValue").iter())
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .filter(|(k, v)| !k.is_empty() || !v.is_empty())
                    .collect(),
                None => v.data["options"]["customHeaders"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|h| {
                                (
                                    h["key"].as_str().unwrap_or("").to_string(),
                                    h["value"].as_str().unwrap_or("").to_string(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            let json_payload = payload
                .map(str::to_string)
                .unwrap_or_else(|| o("jsonPayload"));
            let help =
                "https://docs.seerr.dev/using-seerr/notifications/webhook#template-variables";
            let header_row = |k: &str, val: &str| {
                html! {
                    div class="flex gap-2" data-repeat-row {
                        div class="flex-1" { div class="form-input-field" { input name="headerKey" type="text" value=(k) placeholder=(mt("customHeadersKey")) aria-label=(mt("customHeadersKey")); } }
                        div class="flex-1" { div class="form-input-field" { input name="headerValue" type="text" value=(val) placeholder=(mt("customHeadersValue")) aria-label=(mt("customHeadersValue")); } }
                        div class="flex items-center" {
                            button type="button" class=(widgets::button_class(Look::Danger, Size::Sm, "")) title=(mt("customHeadersRemove")) aria-label=(mt("customHeadersRemove")) data-repeat-remove {
                                span class="flex items-center" { (icons::line(outline::TRASH, "")) }
                            }
                        }
                    }
                }
            };
            html! {
                (row(ctx, Row::check("supportVariables", m("supportVariables")).badges(&["experimental"]).tip(m("supportVariablesTip")), checkbox("supportVariables", variables, None)))
                (sp::shown_when("supportVariables:on", variables, html! {
                    div class="mt-2" {
                        (widgets::external_button(help, Look::Default, Size::Sm, "", html! { (icons::solid(solid::QUESTION_MARK_CIRCLE, "")) span { (m("templatevariablehelp")) } }))
                    }
                }))
                div class="form-row" {
                    label for="webhookUrl" class="text-label" {
                        (m("webhookUrl"))
                        span class="label-required" { "*" }
                        (sp::shown_when("supportVariables:on", variables, html! { span class="label-tip" { (t!(lang, &format!("{}.webhookUrlTip", w.scope), testUrl = "/test")) } }))
                    }
                    div class="form-input-area" { (forms::input(Input { inputmode: Some("url"), error: e("webhookUrl").as_deref(), ..Input::new("webhookUrl", &o("webhookUrl")) })) }
                }
                (row(ctx, Row::text("authHeader", m("authheader")), forms::input(Input::new("authHeader", &o("authHeader")))))
                div class="form-row" {
                    span class="group-label sm:mt-2" {
                        (m("customHeaders"))
                        span class="label-tip" { (m("customHeadersTip")) }
                    }
                    div class="form-input-area" {
                        div class="space-y-2" data-repeat="headers" data-repeat-empty {
                            template data-repeat-template { (header_row("", "")) }
                            @for (k, val) in &headers { (header_row(k, val)) }
                            (header_row("", ""))
                            button type="button" class=(widgets::button_class(Look::Default, Size::Sm, "")) data-repeat-add {
                                span class="flex items-center" { (icons::line(outline::PLUS, "")) span { (m("customHeadersAdd")) } }
                            }
                        }
                        (forms::error("customHeaders", e("customHeaders").as_deref()))
                    }
                }
                div class="form-row" {
                    label for="webhook-json-payload" class="text-label" { (m("customJson")) span class="label-required" { "*" } }
                    div class="form-input-area" {
                        div class="form-input-field" {
                            textarea id="webhook-json-payload" name="jsonPayload" rows="20" spellcheck="false" class="font-mono text-xs"
                                aria-invalid=[e("jsonPayload").map(|_| "true")] aria-describedby=[e("jsonPayload").map(|_| "jsonPayload-error")] { (json_payload) }
                        }
                        (forms::error("jsonPayload", e("jsonPayload").as_deref()))
                        div class="mt-2" {
                            button type="submit" name="op" value="reset" formnovalidate class=(widgets::button_class(Look::Default, Size::Sm, "mr-2")) data-reset-payload=(default_payload()) data-reset-done=(mt("resetPayloadSuccess")) {
                                span class="flex items-center" { (icons::solid(solid::ARROW_PATH, "")) span { (m("resetPayload")) } }
                            }
                            (widgets::external_button(help, Look::Default, Size::Sm, "", html! { (icons::solid(solid::QUESTION_MARK_CIRCLE, "")) span { (m("templatevariablehelp")) } }))
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_payload_uses_four_spaces() {
        let p = default_payload();
        assert!(p.starts_with("{\n    \"notification_type\": \"{{notification_type}}\","));
        assert!(p.contains("\n        \"media_type\": \"{{media_type}}\","));
        assert!(p.ends_with("\"{{extra}}\": []\n}"));
    }
}
