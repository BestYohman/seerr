//! The notification agents. Each is turned on under Settings > Notifications:
//! Discord, Email, Gotify, ntfy, Pushbullet, Pushover, Slack, Telegram,
//! Webhook and Web Push, as in Seerr.

use crate::http::SendNode;
use serde_json::{Map, Value, json};

use super::{Kind, Payload, has_type, should_send_admin};
use crate::entity::media::MediaStatus;
use crate::i18n;
use crate::state::AppRef;
use crate::user::User;

/// Every notification type together (Seerr's ALL_NOTIFICATIONS)
pub const ALL_NOTIFICATIONS: i64 = 8190;

pub async fn send_all(app: &AppRef, kind: Kind, payload: &Payload) {
    let agents = app.settings.value("/notifications/agents");
    let on = |name: &str| agents[name]["enabled"].as_bool() == Some(true);
    let opt = |name: &str, key: &str| {
        agents[name]["options"][key]
            .as_str()
            .is_some_and(|v| !v.is_empty())
    };
    let mut tasks: Vec<futures::future::BoxFuture<'_, bool>> = Vec::new();
    if on("discord") && opt("discord", "webhookUrl") {
        tasks.push(Box::pin(async {
            discord(app, kind, payload, &agents["discord"]).await
        }));
    }
    if on("email")
        && opt("email", "emailFrom")
        && opt("email", "smtpHost")
        && agents["email"]["options"]["smtpPort"].as_i64().unwrap_or(0) != 0
    {
        tasks.push(Box::pin(async {
            super::email::agent(app, kind, payload).await
        }));
    }
    if on("gotify")
        && opt("gotify", "url")
        && opt("gotify", "token")
        && !agents["gotify"]["options"]["priority"].is_null()
    {
        tasks.push(Box::pin(async {
            gotify(app, kind, payload, &agents["gotify"]).await
        }));
    }
    if on("ntfy") && opt("ntfy", "url") && opt("ntfy", "topic") {
        tasks.push(Box::pin(async {
            ntfy(app, kind, payload, &agents["ntfy"]).await
        }));
    }
    // Pushbullet always runs: people can have their own token even when the shared one is off
    tasks.push(Box::pin(async {
        pushbullet(app, kind, payload, &agents["pushbullet"]).await
    }));
    if on("pushover") && opt("pushover", "accessToken") && opt("pushover", "userToken") {
        tasks.push(Box::pin(async {
            pushover(app, kind, payload, &agents["pushover"]).await
        }));
    }
    if on("slack") && opt("slack", "webhookUrl") {
        tasks.push(Box::pin(async {
            slack(app, kind, payload, &agents["slack"]).await
        }));
    }
    if on("telegram") && opt("telegram", "botAPI") {
        tasks.push(Box::pin(async {
            telegram(app, kind, payload, &agents["telegram"]).await
        }));
    }
    if on("webhook") && opt("webhook", "webhookUrl") {
        tasks.push(Box::pin(async {
            webhook(app, kind, payload, &agents["webhook"]).await
        }));
    }
    if on("webpush") {
        tasks.push(Box::pin(async {
            super::webpush::agent(app, kind, payload).await
        }));
    }
    futures::future::join_all(tasks).await;
}

// Shared parts

/// The language a message is written in: the one given, else the server's, else English
pub fn locale(app: &AppRef, wanted: Option<&str>) -> String {
    match wanted.filter(|l| !l.is_empty()) {
        Some(l) => l.to_string(),
        None => {
            let main = app.settings.str("/main/locale");
            if main.is_empty() { "en".into() } else { main }
        }
    }
}

pub fn msg(lang: &str, key: &str) -> String {
    i18n::text(lang, &format!("notifications.common.{key}"), &[])
}

pub fn msg_with(lang: &str, key: &str, args: &[(&str, i18n::Value)]) -> String {
    i18n::text(lang, key, args)
}

/// A user's notification types, with Seerr's defaults (email and web push on)
pub fn user_types(user: &User) -> Option<Value> {
    let settings = user.settings.as_ref()?;
    let defaults = json!({ "email": ALL_NOTIFICATIONS, "discord": 0, "pushbullet": 0, "pushover": 0, "slack": 0, "telegram": 0, "webhook": 0, "webpush": ALL_NOTIFICATIONS });
    let Some(text) = settings
        .notification_types
        .as_deref()
        .filter(|t| !t.is_empty())
    else {
        return Some(defaults);
    };
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(mut m)) => {
            for key in ["email", "webpush"] {
                if m.get(key).is_none_or(Value::is_null) {
                    m.insert(key.into(), json!(ALL_NOTIFICATIONS));
                }
            }
            Some(Value::Object(m))
        }
        _ => Some(defaults),
    }
}

/// Seerr's user.settings?.hasNotificationType(agent, type): None when the user has no settings
pub fn user_wants(user: &User, agent: &str, kind: Kind) -> Option<bool> {
    let types = user_types(user)?;
    Some(has_type(&[kind], types[agent].as_i64().unwrap_or(0)))
}

pub async fn all_users(app: &AppRef) -> Vec<User> {
    User::list(&app.db, r#"ORDER BY "user"."id""#, &[])
        .await
        .unwrap_or_default()
}

fn issue_type_name(t: i64) -> &'static str {
    match t {
        1 => "Video",
        2 => "Audio",
        3 => "Subtitle",
        _ => "Other",
    }
}

fn user_name(u: &Option<User>) -> String {
    u.as_ref().map(User::display_name).unwrap_or_default()
}

fn title_of(p: &Payload, sep: &str) -> String {
    match &p.event {
        Some(e) => format!("{e}{sep}{}", p.subject),
        None => p.subject.clone(),
    }
}

/// The request status line; `auto_requested` adds Seerr's wording for auto requests
fn request_status(lang: &str, kind: Kind, p: &Payload, auto_requested: bool) -> String {
    match kind {
        Kind::MediaAutoRequested if auto_requested => {
            if p.media.as_ref().map(|m| m.status) == Some(MediaStatus::Pending as i64) {
                msg(lang, "pendingApproval")
            } else {
                msg(lang, "processing")
            }
        }
        Kind::MediaPending => msg(lang, "pendingApproval"),
        Kind::MediaApproved | Kind::MediaAutoApproved => msg(lang, "processing"),
        Kind::MediaAvailable => msg(lang, "available"),
        Kind::MediaDeclined => msg(lang, "declined"),
        Kind::MediaFailed => msg(lang, "failed"),
        _ => String::new(),
    }
}

fn issue_status(lang: &str, p: &Payload) -> String {
    if p.issue.as_ref().map(|i| i.status) == Some(crate::entity::issue::OPEN) {
        msg(lang, "open")
    } else {
        msg(lang, "resolved")
    }
}

fn comment_from(lang: &str, p: &Payload) -> String {
    let name = p
        .comment
        .as_ref()
        .map(|c| user_name(&c.user))
        .unwrap_or_default();
    msg_with(
        lang,
        "notifications.common.commentFrom",
        &[("userName", name.into())],
    )
}

/// Where the title or issue is in Seerr, when an application URL is set
fn action_url(app: &AppRef, p: &Payload) -> Option<String> {
    let base = app.settings.str("/main/applicationUrl");
    if base.is_empty() {
        return None;
    }
    if let Some(i) = &p.issue {
        return Some(format!("{base}/issues/{}", i.id));
    }
    p.media
        .as_ref()
        .map(|m| format!("{base}/{}/{}", m.media_type, m.tmdb_id))
}

fn view_label(app: &AppRef, lang: &str, p: &Payload) -> String {
    let title = app.settings.application_title();
    let key = if p.issue.is_some() {
        "notifications.common.viewIssue"
    } else {
        "notifications.common.viewMedia"
    };
    msg_with(lang, key, &[("applicationTitle", title.into())])
}

async fn post(app: &AppRef, url: &str, body: &Value, headers: &[(&str, String)]) -> bool {
    let mut request = app.http.post(url).json(body);
    for (k, v) in headers {
        request = request.header(*k, v);
    }
    match request.send_node().await {
        Ok(r) if r.status().is_success() => true,
        Ok(r) => {
            tracing::error!(
                label = "Notifications",
                "Error sending notification: {url} answered {}",
                r.status().as_u16()
            );
            false
        }
        Err(e) => {
            tracing::error!(label = "Notifications", "Error sending notification: {e}");
            false
        }
    }
}

fn system_wants(settings: &Value, kind: Kind, p: &Payload) -> bool {
    p.notify_system && has_type(&[kind], settings["types"].as_i64().unwrap_or(0))
}

// Discord

fn snowflake(id: &str) -> bool {
    (17..=20).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit())
}

fn discord_ids(user: &User) -> Vec<String> {
    user.settings
        .as_ref()
        .and_then(|s| s.discord_ids.as_deref())
        .and_then(|t| serde_json::from_str::<Vec<String>>(t).ok())
        .unwrap_or_default()
}

pub fn discord_embed(app: &AppRef, kind: Kind, p: &Payload, lang: &str) -> Value {
    let application_url = app.settings.str("/main/applicationUrl");
    let app_url = if application_url.is_empty() {
        format!(
            "http://localhost:{}",
            std::env::var("port").unwrap_or_else(|_| "5055".into())
        )
    } else {
        application_url.clone()
    };
    let embed_poster = app
        .settings
        .bool("/notifications/agents/discord/embedPoster");
    const DARK_PURPLE: i64 = 7_419_530;
    const ORANGE: i64 = 15_105_570;
    const PURPLE: i64 = 10_181_046;
    const GREEN: i64 = 3_066_993;
    const RED: i64 = 15_158_332;
    let mut color = DARK_PURPLE;
    let mut fields = Vec::new();
    if let Some(r) = &p.request {
        fields.push(json!({ "name": msg(lang, "requestedBy"), "value": user_name(&r.requested_by), "inline": true }));
        let status = match kind {
            Kind::MediaPending => {
                color = ORANGE;
                format!("[{}]({app_url}/requests)", msg(lang, "pendingApproval"))
            }
            Kind::MediaApproved | Kind::MediaAutoApproved => {
                color = PURPLE;
                msg(lang, "processing")
            }
            Kind::MediaAvailable => {
                color = GREEN;
                msg(lang, "available")
            }
            Kind::MediaDeclined => {
                color = RED;
                msg(lang, "declined")
            }
            Kind::MediaFailed => {
                color = RED;
                msg(lang, "failed")
            }
            _ => String::new(),
        };
        if !status.is_empty() {
            fields.push(
                json!({ "name": msg(lang, "requestStatus"), "value": status, "inline": true }),
            );
        }
    } else if let Some(c) = &p.comment {
        fields.push(json!({ "name": comment_from(lang, p), "value": c.message, "inline": false }));
    } else if let Some(i) = &p.issue {
        fields.push(json!({ "name": msg(lang, "reportedBy"), "value": user_name(&i.created_by), "inline": true }));
        fields.push(json!({ "name": msg(lang, "issueType"), "value": issue_type_name(i.issue_type), "inline": true }));
        fields.push(json!({ "name": msg(lang, "issueStatus"), "value": issue_status(lang, p), "inline": true }));
        color = match kind {
            Kind::IssueCreated | Kind::IssueReopened => RED,
            Kind::IssueComment => ORANGE,
            Kind::IssueResolved => GREEN,
            _ => color,
        };
    }
    for (name, value) in &p.extra {
        fields.push(json!({ "name": name, "value": value, "inline": true }));
    }
    let mut embed = Map::new();
    embed.insert("title".into(), json!(title_of(p, ": ")));
    if let Some(url) = action_url(app, p) {
        embed.insert("url".into(), json!(url));
    }
    if let Some(m) = &p.message {
        embed.insert("description".into(), json!(m));
    }
    embed.insert("color".into(), json!(color));
    embed.insert("timestamp".into(), json!(crate::db::iso_now()));
    embed.insert("fields".into(), Value::Array(fields));
    if embed_poster {
        embed.insert("thumbnail".into(), json!({ "url": p.image }));
    }
    Value::Object(embed)
}

async fn discord(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    if !system_wants(s, kind, p) {
        return true;
    }
    let o = &s["options"];
    let mut mentions: Vec<String> = Vec::new();
    if o["enableMentions"].as_bool() == Some(true) {
        if let Some(user) = &p.notify_user
            && user_wants(user, "discord", kind) == Some(true)
        {
            mentions.extend(
                discord_ids(user)
                    .into_iter()
                    .filter(|id| snowflake(id))
                    .map(|id| format!("<@{id}>")),
            );
        }
        if p.notify_admin {
            for user in all_users(app).await {
                let ids = discord_ids(&user);
                if user_wants(&user, "discord", kind) == Some(true)
                    && !ids.is_empty()
                    && should_send_admin(kind, &user, p)
                {
                    mentions.extend(
                        ids.into_iter()
                            .filter(|id| snowflake(id))
                            .map(|id| format!("<@{id}>")),
                    );
                }
            }
        }
    }
    let allowed_users: Vec<String> = mentions
        .iter()
        .map(|m| m.replace(['<', '@', '>'], ""))
        .collect();
    let mut allowed_roles = Vec::new();
    if let Some(role) = o["webhookRoleId"].as_str().filter(|r| snowflake(r)) {
        mentions.push(format!("<@&{role}>"));
        allowed_roles.push(role.to_string());
    }
    let lang = if o["useUserLocale"].as_bool() == Some(true) {
        locale(
            app,
            p.notify_user
                .as_ref()
                .and_then(|u| u.settings.as_ref())
                .map(|s| s.locale.as_str()),
        )
    } else {
        locale(app, o["locale"].as_str())
    };
    let Ok(mut url) = reqwest::Url::parse(o["webhookUrl"].as_str().unwrap_or("")) else {
        tracing::error!(
            label = "Notifications",
            "Error sending Discord notification: the webhook URL is not valid"
        );
        return false;
    };
    if let Some(thread) = o["webhookThreadId"].as_str().filter(|t| !t.is_empty()) {
        url.query_pairs_mut().append_pair("thread_id", thread);
    }
    let username = o["botUsername"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| app.settings.application_title());
    let mut body = json!({
        "username": username,
        "embeds": [discord_embed(app, kind, p, &lang)],
        "content": mentions.join(" "),
        "allowed_mentions": { "users": allowed_users, "roles": allowed_roles },
    });
    if let Some(avatar) = o["botAvatarUrl"].as_str() {
        body["avatar_url"] = json!(avatar);
    }
    tracing::debug!(
        label = "Notifications",
        "Sending Discord notification: {}",
        p.subject
    );
    post(app, url.as_str(), &body, &[]).await
}

// Gotify

async fn gotify(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    if !system_wants(s, kind, p) {
        return true;
    }
    let o = &s["options"];
    let lang = locale(app, o["locale"].as_str());
    let embed_poster = s["embedPoster"].as_bool() == Some(true);
    let mut message = p
        .message
        .as_ref()
        .map(|m| format!("{m}  \n\n"))
        .unwrap_or_default();
    if let Some(r) = &p.request {
        message += &format!(
            "\n**{}:** {}  ",
            msg(&lang, "requestedBy"),
            user_name(&r.requested_by)
        );
        let status = request_status(&lang, kind, p, false);
        if !status.is_empty() {
            message += &format!("\n**{}:** {status}  ", msg(&lang, "requestStatus"));
        }
    } else if let Some(c) = &p.comment {
        message += &format!("\n{}:\n{}  ", comment_from(&lang, p), c.message);
    } else if let Some(i) = &p.issue {
        message += &format!(
            "\n\n**{}:** {}  ",
            msg(&lang, "reportedBy"),
            user_name(&i.created_by)
        );
        message += &format!(
            "\n**{}:** {}  ",
            msg(&lang, "issueType"),
            issue_type_name(i.issue_type)
        );
        message += &format!(
            "\n**{}:** {}  ",
            msg(&lang, "issueStatus"),
            issue_status(&lang, p)
        );
    }
    for (name, value) in &p.extra {
        message += &format!("\n\n**{name}**\n{value}  ");
    }
    if let (true, Some(image)) = (embed_poster, &p.image) {
        message += &format!("\n\n![]({image})  ");
    }
    let base = app.settings.str("/main/applicationUrl");
    if let (false, Some(m)) = (base.is_empty(), &p.media) {
        let url = format!("{base}/{}/{}", m.media_type, m.tmdb_id);
        let shown = if url.chars().count() > 40 {
            format!("{}...", url.chars().take(41).collect::<String>())
        } else {
            url.clone()
        };
        let open = msg_with(
            &lang,
            "notifications.common.openIn",
            &[("applicationTitle", app.settings.application_title().into())],
        );
        message += &format!("\n\n**{open}:** [{shown}]({url})  ");
    }
    let mut extras = json!({ "client::display": { "contentType": "text/markdown" } });
    if let (true, Some(image)) = (embed_poster, &p.image) {
        extras["client::notification"] = json!({ "bigImageUrl": image });
    }
    let body = json!({ "extras": extras, "title": title_of(p, " - "), "message": message, "priority": o["priority"].as_i64().unwrap_or(1) });
    let url = format!(
        "{}/message?token={}",
        o["url"].as_str().unwrap_or(""),
        o["token"].as_str().unwrap_or("")
    );
    post(app, &url, &body, &[]).await
}

// ntfy

fn ntfy_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\`*_{}[]()#+-.!|>~<".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

async fn ntfy(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    if !system_wants(s, kind, p) {
        return true;
    }
    let o = &s["options"];
    let lang = locale(app, o["locale"].as_str());
    let mut message = p.message.clone().unwrap_or_default();
    if let Some(r) = &p.request {
        let sep = if message.is_empty() { "" } else { "\n\n" };
        message += &format!(
            "{sep}**{}:** {}",
            msg(&lang, "requestedBy"),
            ntfy_escape(&user_name(&r.requested_by))
        );
        let status = request_status(&lang, kind, p, false);
        if !status.is_empty() {
            message += &format!("\n**{}:** {status}", msg(&lang, "requestStatus"));
        }
    } else if let Some(c) = &p.comment {
        message += &format!(
            "\n**{}:**\n{}",
            ntfy_escape(&comment_from(&lang, p)),
            c.message
        );
    } else if let Some(i) = &p.issue {
        message += &format!(
            "\n\n**{}:** {}",
            msg(&lang, "reportedBy"),
            ntfy_escape(&user_name(&i.created_by))
        );
        message += &format!(
            "\n**{}:** {}",
            msg(&lang, "issueType"),
            issue_type_name(i.issue_type)
        );
        message += &format!(
            "\n**{}:** {}",
            msg(&lang, "issueStatus"),
            issue_status(&lang, p)
        );
    }
    for (name, value) in &p.extra {
        message += &format!("\n\n**{name}**\n{value}");
    }
    let mut body = json!({
        "topic": o["topic"],
        "priority": o["priority"].as_i64().unwrap_or(3),
        "title": title_of(p, " - "),
        "message": message,
        "markdown": true,
    });
    let tags: Vec<String> = o["tags"]
        .as_str()
        .unwrap_or("")
        .split(',')
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if !tags.is_empty() {
        body["tags"] = json!(tags);
    }
    if s["embedPoster"].as_bool() == Some(true)
        && let Some(image) = &p.image
    {
        body["attach"] = json!(image);
    }
    let base = app.settings.str("/main/applicationUrl");
    if let (false, Some(m)) = (base.is_empty(), &p.media) {
        body["click"] = json!(format!("{base}/{}/{}", m.media_type, m.tmdb_id));
    }
    let mut headers = Vec::new();
    let (user, pass) = (
        o["username"].as_str().unwrap_or(""),
        o["password"].as_str().unwrap_or(""),
    );
    if o["authMethodUsernamePassword"].as_bool() == Some(true)
        && !user.is_empty()
        && !pass.is_empty()
    {
        use base64::Engine;
        headers.push((
            "Authorization",
            format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
            ),
        ));
    } else if o["authMethodToken"].as_bool() == Some(true) {
        headers.push((
            "Authorization",
            format!("Bearer {}", o["token"].as_str().unwrap_or("")),
        ));
    }
    post(app, o["url"].as_str().unwrap_or(""), &body, &headers).await
}

// Pushbullet

fn pushbullet_payload(kind: Kind, p: &Payload, lang: &str) -> Value {
    let mut body = p.message.clone().unwrap_or_default();
    if let Some(r) = &p.request {
        body += &format!(
            "\n\n{}: {}",
            msg(lang, "requestedBy"),
            user_name(&r.requested_by)
        );
        let status = request_status(lang, kind, p, true);
        if !status.is_empty() {
            body += &format!("\n{}: {status}", msg(lang, "requestStatus"));
        }
    } else if let Some(c) = &p.comment {
        body += &format!("\n\n{}:\n{}", comment_from(lang, p), c.message);
    } else if let Some(i) = &p.issue {
        body += &format!(
            "\n\n{}: {}",
            msg(lang, "reportedBy"),
            user_name(&i.created_by)
        );
        body += &format!(
            "\n{}: {}",
            msg(lang, "issueType"),
            issue_type_name(i.issue_type)
        );
        body += &format!("\n{}: {}", msg(lang, "issueStatus"), issue_status(lang, p));
    }
    for (name, value) in &p.extra {
        body += &format!("\n{name}: {value}");
    }
    json!({ "type": "note", "title": title_of(p, " - "), "body": body })
}

const PUSHBULLET: &str = "https://api.pushbullet.com/v2/pushes";

async fn pushbullet(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    let shared = s["options"]["accessToken"].as_str().unwrap_or("");
    let channel = s["options"]["channelTag"].as_str().unwrap_or("");
    if system_wants(s, kind, p) && s["enabled"].as_bool() == Some(true) && !shared.is_empty() {
        let mut body = pushbullet_payload(kind, p, &locale(app, None));
        body["channel_tag"] = if channel.is_empty() {
            Value::Null
        } else {
            json!(channel)
        };
        if !post(
            app,
            PUSHBULLET,
            &body,
            &[("Access-Token", shared.to_string())],
        )
        .await
        {
            return false;
        }
    }
    if let Some(user) = &p.notify_user {
        let token = user
            .settings
            .as_ref()
            .and_then(|s| s.pushbullet_access_token.clone())
            .unwrap_or_default();
        if user_wants(user, "pushbullet", kind) == Some(true)
            && !token.is_empty()
            && token != shared
        {
            let lang = locale(app, user.settings.as_ref().map(|s| s.locale.as_str()));
            if !post(
                app,
                PUSHBULLET,
                &pushbullet_payload(kind, p, &lang),
                &[("Access-Token", token)],
            )
            .await
            {
                return false;
            }
        }
    }
    if p.notify_admin {
        let mut sends = Vec::new();
        for user in all_users(app).await {
            if user_wants(&user, "pushbullet", kind) != Some(true)
                || !should_send_admin(kind, &user, p)
            {
                continue;
            }
            let token = user
                .settings
                .as_ref()
                .and_then(|s| s.pushbullet_access_token.clone())
                .unwrap_or_default();
            if !token.is_empty() && (!channel.is_empty() || token != shared) {
                let lang = locale(app, user.settings.as_ref().map(|s| s.locale.as_str()));
                let body = pushbullet_payload(kind, p, &lang);
                sends.push(async move {
                    post(app, PUSHBULLET, &body, &[("Access-Token", token)]).await
                });
            }
        }
        futures::future::join_all(sends).await;
    }
    true
}

// Pushover

async fn pushover_payload(app: &AppRef, kind: Kind, p: &Payload, lang: &str) -> Map<String, Value> {
    let title = p.event.clone().unwrap_or_else(|| p.subject.clone());
    let mut message = if p.event.is_some() {
        format!("<b>{}</b>", p.subject)
    } else {
        String::new()
    };
    let mut priority = 0;
    if let Some(m) = &p.message {
        let sep = if message.is_empty() { "" } else { "\n" };
        message += &format!("<small>{sep}{m}</small>");
    }
    if let Some(r) = &p.request {
        message += &format!(
            "<small>\n\n<b>{}:</b> {}</small>",
            msg(lang, "requestedBy"),
            user_name(&r.requested_by)
        );
        if matches!(kind, Kind::MediaDeclined | Kind::MediaFailed) {
            priority = 1;
        }
        let status = request_status(lang, kind, p, true);
        if !status.is_empty() {
            message += &format!(
                "<small>\n<b>{}:</b> {status}</small>",
                msg(lang, "requestStatus")
            );
        }
    } else if let Some(c) = &p.comment {
        message += &format!(
            "<small>\n\n<b>{}:</b> {}</small>",
            comment_from(lang, p),
            c.message
        );
    } else if let Some(i) = &p.issue {
        message += &format!(
            "<small>\n\n<b>{}:</b> {}</small>",
            msg(lang, "reportedBy"),
            user_name(&i.created_by)
        );
        message += &format!(
            "<small>\n<b>{}:</b> {}</small>",
            msg(lang, "issueType"),
            issue_type_name(i.issue_type)
        );
        message += &format!(
            "<small>\n<b>{}:</b> {}</small>",
            msg(lang, "issueStatus"),
            issue_status(lang, p)
        );
        if kind == Kind::IssueCreated {
            priority = 1;
        }
    }
    for (name, value) in &p.extra {
        message += &format!("<small>\n<b>{name}:</b> {value}</small>");
    }
    let mut out = Map::new();
    out.insert("title".into(), json!(title));
    out.insert("message".into(), json!(message));
    if let Some(url) = action_url(app, p) {
        out.insert("url".into(), json!(url));
        out.insert("url_title".into(), json!(view_label(app, lang, p)));
    }
    out.insert("priority".into(), json!(priority));
    out.insert("html".into(), json!(1));
    if app
        .settings
        .bool("/notifications/agents/pushover/embedPoster")
        && let Some(image) = &p.image
    {
        if let Ok(r) = app.http.get(image).send_node().await {
            let kind = r
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            if let (Ok(bytes), Some(kind)) = (r.bytes().await, kind) {
                use base64::Engine;
                out.insert(
                    "attachment_base64".into(),
                    json!(base64::engine::general_purpose::STANDARD.encode(&bytes)),
                );
                out.insert("attachment_type".into(), json!(kind));
            }
        } else {
            tracing::error!(
                label = "Notifications",
                "Error getting image payload for Pushover"
            );
        }
    }
    out
}

const PUSHOVER: &str = "https://api.pushover.net/1/messages.json";

async fn pushover(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    let o = &s["options"];
    let (shared_app, shared_user) = (
        o["accessToken"].as_str().unwrap_or(""),
        o["userToken"].as_str().unwrap_or(""),
    );
    if system_wants(s, kind, p) {
        let mut body = pushover_payload(app, kind, p, &locale(app, None)).await;
        body.insert("token".into(), json!(shared_app));
        body.insert("user".into(), json!(shared_user));
        body.insert("sound".into(), o["sound"].clone());
        if !post(app, PUSHOVER, &Value::Object(body), &[]).await {
            return false;
        }
    }
    if let Some(user) = &p.notify_user {
        let st = user.settings.as_ref();
        let token = st
            .and_then(|s| s.pushover_application_token.clone())
            .unwrap_or_default();
        let key = st
            .and_then(|s| s.pushover_user_key.clone())
            .unwrap_or_default();
        if user_wants(user, "pushover", kind) == Some(true)
            && !token.is_empty()
            && !key.is_empty()
            && (token != shared_app || key != shared_user)
        {
            let mut body =
                pushover_payload(app, kind, p, &locale(app, st.map(|s| s.locale.as_str()))).await;
            body.insert("token".into(), json!(token));
            body.insert("user".into(), json!(key));
            body.insert(
                "sound".into(),
                json!(st.and_then(|s| s.pushover_sound.clone())),
            );
            if !post(app, PUSHOVER, &Value::Object(body), &[]).await {
                return false;
            }
        }
    }
    if p.notify_admin {
        let mut sends = Vec::new();
        for user in all_users(app).await {
            if user_wants(&user, "pushover", kind) != Some(true)
                || !should_send_admin(kind, &user, p)
            {
                continue;
            }
            let st = user.settings.clone();
            let token = st
                .as_ref()
                .and_then(|s| s.pushover_application_token.clone())
                .unwrap_or_default();
            let key = st
                .as_ref()
                .and_then(|s| s.pushover_user_key.clone())
                .unwrap_or_default();
            if !token.is_empty() && !key.is_empty() && token != shared_app && key != shared_user {
                sends.push(async move {
                    let mut body = pushover_payload(
                        app,
                        kind,
                        p,
                        &locale(app, st.as_ref().map(|s| s.locale.as_str())),
                    )
                    .await;
                    body.insert("token".into(), json!(token));
                    body.insert("user".into(), json!(key));
                    post(app, PUSHOVER, &Value::Object(body), &[]).await
                });
            }
        }
        futures::future::join_all(sends).await;
    }
    true
}

// Slack

pub fn slack_embed(app: &AppRef, kind: Kind, p: &Payload, lang: &str, embed_poster: bool) -> Value {
    let mut fields = Vec::new();
    let field = |text: String| json!({ "type": "mrkdwn", "text": text });
    if let Some(r) = &p.request {
        fields.push(field(format!(
            "*{}*\n{}",
            msg(lang, "requestedBy"),
            user_name(&r.requested_by)
        )));
        let status = request_status(lang, kind, p, false);
        if !status.is_empty() {
            fields.push(field(format!("*{}*\n{status}", msg(lang, "requestStatus"))));
        }
    } else if let Some(c) = &p.comment {
        fields.push(field(format!("*{}*\n{}", comment_from(lang, p), c.message)));
    } else if let Some(i) = &p.issue {
        fields.push(field(format!(
            "*{}*\n{}",
            msg(lang, "reportedBy"),
            user_name(&i.created_by)
        )));
        fields.push(field(format!(
            "*{}*\n{}",
            msg(lang, "issueType"),
            issue_type_name(i.issue_type)
        )));
        fields.push(field(format!(
            "*{}*\n{}",
            msg(lang, "issueStatus"),
            issue_status(lang, p)
        )));
    }
    for (name, value) in &p.extra {
        fields.push(field(format!("*{name}*\n{value}")));
    }
    let mut blocks = Vec::new();
    if let Some(e) = &p.event {
        blocks.push(json!({ "type": "context", "elements": [{ "type": "mrkdwn", "text": format!("*{e}*") }] }));
    }
    blocks.push(json!({ "type": "header", "text": { "type": "plain_text", "text": p.subject } }));
    if let Some(m) = &p.message {
        let mut section = json!({ "type": "section", "text": { "type": "mrkdwn", "text": m } });
        if let (true, Some(image)) = (embed_poster, &p.image) {
            section["accessory"] =
                json!({ "type": "image", "image_url": image, "alt_text": p.subject });
        }
        blocks.push(section);
    }
    if !fields.is_empty() {
        blocks.push(json!({ "type": "section", "fields": fields }));
    }
    if let Some(url) = action_url(app, p) {
        blocks.push(json!({
            "type": "actions",
            "elements": [{ "action_id": "open-in-seerr", "type": "button", "url": url, "text": { "type": "plain_text", "text": view_label(app, lang, p) } }],
        }));
    }
    json!({ "text": p.event.clone().unwrap_or_else(|| p.subject.clone()), "blocks": blocks })
}

async fn slack(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    if !system_wants(s, kind, p) {
        return true;
    }
    let lang = locale(app, s["options"]["locale"].as_str());
    let body = slack_embed(
        app,
        kind,
        p,
        &lang,
        s["embedPoster"].as_bool() == Some(true),
    );
    post(
        app,
        s["options"]["webhookUrl"].as_str().unwrap_or(""),
        &body,
        &[],
    )
    .await;
    true
}

// Telegram

fn tg_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "_*[]()~>#+=|{}.!-".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn telegram_payload(
    app: &AppRef,
    kind: Kind,
    p: &Payload,
    lang: &str,
    photo: bool,
) -> Map<String, Value> {
    let mut message = format!("*{}*", tg_escape(&title_of(p, " - ")));
    if let Some(m) = &p.message {
        message += &format!("\n{}", tg_escape(m));
    }
    if let Some(r) = &p.request {
        message += &format!(
            "\n\n*{}:* {}",
            tg_escape(&msg(lang, "requestedBy")),
            tg_escape(&user_name(&r.requested_by))
        );
        let status = request_status(lang, kind, p, true);
        if !status.is_empty() {
            message += &format!(
                "\n*{}:* {}",
                tg_escape(&msg(lang, "requestStatus")),
                tg_escape(&status)
            );
        }
    } else if let Some(c) = &p.comment {
        message += &format!(
            "\n\n*{}:* {}",
            tg_escape(&comment_from(lang, p)),
            tg_escape(&c.message)
        );
    } else if let Some(i) = &p.issue {
        message += &format!(
            "\n\n*{}:* {}",
            tg_escape(&msg(lang, "reportedBy")),
            tg_escape(&user_name(&i.created_by))
        );
        message += &format!(
            "\n*{}:* {}",
            tg_escape(&msg(lang, "issueType")),
            tg_escape(issue_type_name(i.issue_type))
        );
        message += &format!(
            "\n*{}:* {}",
            tg_escape(&msg(lang, "issueStatus")),
            tg_escape(&issue_status(lang, p))
        );
    }
    for (name, value) in &p.extra {
        message += &format!("\n*{name}:* {value}");
    }
    if let Some(url) = action_url(app, p) {
        message += &format!("\n\n[{}]({url})", tg_escape(&view_label(app, lang, p)));
    }
    let mut out = Map::new();
    if photo {
        out.insert("photo".into(), json!(p.image));
        out.insert("caption".into(), json!(message));
    } else {
        out.insert("text".into(), json!(message));
    }
    out.insert("parse_mode".into(), json!("MarkdownV2"));
    out
}

async fn telegram(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    let o = &s["options"];
    let photo = s["embedPoster"].as_bool() == Some(true) && p.image.is_some();
    let endpoint = format!(
        "https://api.telegram.org/bot{}/{}",
        o["botAPI"].as_str().unwrap_or(""),
        if photo { "sendPhoto" } else { "sendMessage" }
    );
    let shared_chat = o["chatId"].as_str().unwrap_or("");
    let send = |chat: String, thread: Value, silent: bool, lang: String| {
        let endpoint = endpoint.clone();
        async move {
            let mut body = telegram_payload(app, kind, p, &lang, photo);
            body.insert("chat_id".into(), json!(chat));
            body.insert("message_thread_id".into(), thread);
            body.insert("disable_notification".into(), json!(silent));
            post(app, &endpoint, &Value::Object(body), &[]).await
        }
    };
    if system_wants(s, kind, p) && !shared_chat.is_empty() {
        let thread = o["messageThreadId"].clone();
        if !send(
            shared_chat.into(),
            thread,
            o["sendSilently"].as_bool() == Some(true),
            locale(app, None),
        )
        .await
        {
            return false;
        }
    }
    if let Some(user) = &p.notify_user {
        let st = user.settings.as_ref();
        let chat = st
            .and_then(|s| s.telegram_chat_id.clone())
            .unwrap_or_default();
        if user_wants(user, "telegram", kind) == Some(true)
            && !chat.is_empty()
            && chat != shared_chat
        {
            let thread = json!(st.and_then(|s| s.telegram_message_thread_id.clone()));
            let silent = st.and_then(|s| s.telegram_send_silently).unwrap_or(false);
            if !send(
                chat,
                thread,
                silent,
                locale(app, st.map(|s| s.locale.as_str())),
            )
            .await
            {
                return false;
            }
        }
    }
    if p.notify_admin {
        let mut sends = Vec::new();
        for user in all_users(app).await {
            if user_wants(&user, "telegram", kind) != Some(true)
                || !should_send_admin(kind, &user, p)
            {
                continue;
            }
            let st = user.settings.as_ref();
            let chat = st
                .and_then(|s| s.telegram_chat_id.clone())
                .unwrap_or_default();
            if !chat.is_empty() && chat != shared_chat {
                let thread = json!(st.and_then(|s| s.telegram_message_thread_id.clone()));
                let silent = st.and_then(|s| s.telegram_send_silently).unwrap_or(false);
                sends.push(send(
                    chat,
                    thread,
                    silent,
                    locale(app, st.map(|s| s.locale.as_str())),
                ));
            }
        }
        futures::future::join_all(sends).await;
    }
    true
}

// Webhook

fn media_status_name(status: i64) -> &'static str {
    match status {
        1 => "UNKNOWN",
        2 => "PENDING",
        3 => "PROCESSING",
        4 => "PARTIALLY_AVAILABLE",
        5 => "AVAILABLE",
        6 => "BLOCKLISTED",
        7 => "DELETED",
        _ => "",
    }
}

fn issue_type_key(t: i64) -> &'static str {
    match t {
        1 => "VIDEO",
        2 => "AUDIO",
        3 => "SUBTITLES",
        4 => "OTHER",
        _ => "",
    }
}

fn user_field(u: Option<&User>, field: &str) -> Option<String> {
    let u = u?;
    match field {
        "displayName" => Some(u.display_name()),
        "email" => Some(u.email.clone()),
        "avatar" => Some(u.avatar.clone()),
        "jellyfinUserId" => u.jellyfin_user_id.clone(),
        "discordIds" => u.settings.as_ref().map(|_| discord_ids(u).join(",")),
        "telegramChatId" => u.settings.as_ref().and_then(|s| s.telegram_chat_id.clone()),
        _ => None,
    }
}

/// Seerr's webhook variables, in the order they are filled in
pub const WEBHOOK_KEYS: [&str; 40] = [
    "notification_type",
    "event",
    "subject",
    "message",
    "image",
    "notifyuser_username",
    "notifyuser_email",
    "notifyuser_avatar",
    "notifyuser_settings_discordIds",
    "notifyuser_settings_telegramChatId",
    "media_imdbid",
    "media_tmdbid",
    "media_tvdbid",
    "media_type",
    "media_jellyfinMediaId",
    "media_status",
    "media_status4k",
    "media_plexRatingKey",
    "media_plexRatingKey4k",
    "request_id",
    "requestedBy_jellyfinUserId",
    "requestedBy_username",
    "requestedBy_email",
    "requestedBy_avatar",
    "requestedBy_settings_discordIds",
    "requestedBy_settings_telegramChatId",
    "issue_id",
    "issue_type",
    "issue_status",
    "reportedBy_username",
    "reportedBy_email",
    "reportedBy_avatar",
    "reportedBy_settings_discordIds",
    "reportedBy_settings_telegramChatId",
    "comment_message",
    "commentedBy_username",
    "commentedBy_email",
    "commentedBy_avatar",
    "commentedBy_settings_discordIds",
    "commentedBy_settings_telegramChatId",
];

/// A webhook variable. The bool says whether it was computed (a function in
/// Seerr), which changes how missing values are shown.
fn webhook_value(kind: Kind, p: &Payload, key: &str) -> (Option<String>, bool) {
    let m = p.media.as_ref();
    let r = p.request.as_ref();
    let i = p.issue.as_ref();
    let c = p.comment.as_ref();
    let computed = |v: String| (Some(v), true);
    match key {
        "notification_type" => computed(kind.name().into()),
        "event" => (p.event.clone(), false),
        "subject" => (Some(p.subject.clone()), false),
        "message" => (p.message.clone(), false),
        "image" => (p.image.clone(), false),
        "notifyuser_username" => (user_field(p.notify_user.as_ref(), "displayName"), false),
        "notifyuser_email" => (user_field(p.notify_user.as_ref(), "email"), false),
        "notifyuser_avatar" => (user_field(p.notify_user.as_ref(), "avatar"), false),
        "notifyuser_settings_discordIds" => {
            (user_field(p.notify_user.as_ref(), "discordIds"), false)
        }
        "notifyuser_settings_telegramChatId" => {
            (user_field(p.notify_user.as_ref(), "telegramChatId"), false)
        }
        "media_imdbid" => (m.and_then(|m| m.imdb_id.clone()), false),
        "media_tmdbid" => (m.map(|m| m.tmdb_id.clone()), false),
        "media_tvdbid" => (m.and_then(|m| m.tvdb_id).map(|v| v.to_string()), false),
        "media_type" => (m.map(|m| m.media_type.clone()), false),
        "media_jellyfinMediaId" => computed(
            m.and_then(|m| {
                m.jellyfin_media_id
                    .clone()
                    .or(m.jellyfin_media_id4k.clone())
            })
            .unwrap_or_default(),
        ),
        "media_status" => computed(
            m.map(|m| media_status_name(m.status).to_string())
                .unwrap_or_default(),
        ),
        "media_status4k" => computed(
            m.map(|m| media_status_name(m.status4k).to_string())
                .unwrap_or_default(),
        ),
        "media_plexRatingKey" => computed(m.and_then(|m| m.rating_key.clone()).unwrap_or_default()),
        "media_plexRatingKey4k" => {
            computed(m.and_then(|m| m.rating_key4k.clone()).unwrap_or_default())
        }
        "request_id" => (r.map(|r| r.id.to_string()), false),
        "requestedBy_jellyfinUserId" => (
            user_field(r.and_then(|r| r.requested_by.as_ref()), "jellyfinUserId"),
            false,
        ),
        "requestedBy_username" => (
            user_field(r.and_then(|r| r.requested_by.as_ref()), "displayName"),
            false,
        ),
        "requestedBy_email" => (
            user_field(r.and_then(|r| r.requested_by.as_ref()), "email"),
            false,
        ),
        "requestedBy_avatar" => (
            user_field(r.and_then(|r| r.requested_by.as_ref()), "avatar"),
            false,
        ),
        "requestedBy_settings_discordIds" => (
            user_field(r.and_then(|r| r.requested_by.as_ref()), "discordIds"),
            false,
        ),
        "requestedBy_settings_telegramChatId" => (
            user_field(r.and_then(|r| r.requested_by.as_ref()), "telegramChatId"),
            false,
        ),
        "issue_id" => (i.map(|i| i.id.to_string()), false),
        "issue_type" => computed(
            i.map(|i| issue_type_key(i.issue_type).to_string())
                .unwrap_or_default(),
        ),
        "issue_status" => computed(
            i.map(|i| {
                if i.status == crate::entity::issue::OPEN {
                    "OPEN"
                } else {
                    "RESOLVED"
                }
                .to_string()
            })
            .unwrap_or_default(),
        ),
        "reportedBy_username" => (
            user_field(i.and_then(|i| i.created_by.as_ref()), "displayName"),
            false,
        ),
        "reportedBy_email" => (
            user_field(i.and_then(|i| i.created_by.as_ref()), "email"),
            false,
        ),
        "reportedBy_avatar" => (
            user_field(i.and_then(|i| i.created_by.as_ref()), "avatar"),
            false,
        ),
        "reportedBy_settings_discordIds" => (
            user_field(i.and_then(|i| i.created_by.as_ref()), "discordIds"),
            false,
        ),
        "reportedBy_settings_telegramChatId" => (
            user_field(i.and_then(|i| i.created_by.as_ref()), "telegramChatId"),
            false,
        ),
        "comment_message" => (c.map(|c| c.message.clone()), false),
        "commentedBy_username" => (
            user_field(c.and_then(|c| c.user.as_ref()), "displayName"),
            false,
        ),
        "commentedBy_email" => (user_field(c.and_then(|c| c.user.as_ref()), "email"), false),
        "commentedBy_avatar" => (user_field(c.and_then(|c| c.user.as_ref()), "avatar"), false),
        "commentedBy_settings_discordIds" => (
            user_field(c.and_then(|c| c.user.as_ref()), "discordIds"),
            false,
        ),
        "commentedBy_settings_telegramChatId" => (
            user_field(c.and_then(|c| c.user.as_ref()), "telegramChatId"),
            false,
        ),
        _ => (None, false),
    }
}

fn webhook_keys() -> impl Iterator<Item = &'static str> {
    WEBHOOK_KEYS.iter().copied()
}

fn parse_keys(value: Map<String, Value>, kind: Kind, p: &Payload) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, v) in value {
        let (key, v) = match key.as_str() {
            "{{extra}}" => (
                "extra".to_string(),
                Value::Array(
                    p.extra
                        .iter()
                        .map(|(n, v)| json!({ "name": n, "value": v }))
                        .collect(),
                ),
            ),
            "{{media}}" => (
                "media".to_string(),
                if p.media.is_some() { v } else { Value::Null },
            ),
            "{{request}}" => (
                "request".to_string(),
                if p.request.is_some() { v } else { Value::Null },
            ),
            "{{issue}}" => (
                "issue".to_string(),
                if p.issue.is_some() { v } else { Value::Null },
            ),
            "{{comment}}" => (
                "comment".to_string(),
                if p.comment.is_some() { v } else { Value::Null },
            ),
            _ => (key, v),
        };
        let v = match v {
            Value::String(mut s) => {
                for k in webhook_keys() {
                    let (value, _) = webhook_value(kind, p, k);
                    if let Some(pos) = s.find(&format!("{{{{{k}}}}}")) {
                        s.replace_range(pos..pos + k.len() + 4, &value.unwrap_or_default());
                    }
                }
                Value::String(s)
            }
            Value::Object(m) => Value::Object(parse_keys(m, kind, p)),
            other => other,
        };
        out.insert(key, v);
    }
    out
}

pub fn webhook_body(settings: &Value, kind: Kind, p: &Payload) -> anyhow::Result<Value> {
    use base64::Engine;
    let text = String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(settings["options"]["jsonPayload"].as_str().unwrap_or(""))?,
    )?;
    let inner: String = serde_json::from_str(&text)?;
    let parsed: Value = serde_json::from_str(&inner)?;
    Ok(match parsed {
        Value::Object(m) => Value::Object(parse_keys(m, kind, p)),
        other => other,
    })
}

async fn webhook(app: &AppRef, kind: Kind, p: &Payload, s: &Value) -> bool {
    if !system_wants(s, kind, p) {
        return true;
    }
    let o = &s["options"];
    let mut url = o["webhookUrl"].as_str().unwrap_or("").to_string();
    if o["supportVariables"].as_bool() == Some(true) {
        for k in webhook_keys() {
            let value = if kind == Kind::TestNotification {
                "test".to_string()
            } else {
                let (v, computed) = webhook_value(kind, p, k);
                if computed {
                    v.unwrap_or_default()
                } else {
                    v.filter(|v| !v.is_empty()).unwrap_or_else(|| "test".into())
                }
            };
            url = url.replace(&format!("{{{{{k}}}}}"), &urlencoding::encode(&value));
        }
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    let auth = o["authHeader"].as_str().unwrap_or("");
    if !auth.is_empty() {
        headers.push(("Authorization".into(), auth.into()));
    }
    for h in o["customHeaders"].as_array().cloned().unwrap_or_default() {
        let key = h["key"].as_str().unwrap_or("").trim().to_string();
        let value = h["value"].as_str().unwrap_or("").trim().to_string();
        if !key.is_empty()
            && !value.is_empty()
            && (!key.eq_ignore_ascii_case("authorization") || auth.is_empty())
        {
            headers.retain(|(k, _)| *k != key);
            headers.push((key, value));
        }
    }
    let body = match webhook_body(s, kind, p) {
        Ok(b) => b,
        Err(e) => {
            tracing::error!(
                label = "Notifications",
                "Error sending webhook notification: {e}"
            );
            return false;
        }
    };
    let list: Vec<(&str, String)> = headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    post(app, &url, &body, &list).await
}

/// Sends a test notification through one agent with the settings being edited
pub async fn test(app: &AppRef, agent: &str, settings: &Value, user: &User) -> bool {
    let lang = locale(app, user.settings.as_ref().map(|s| s.locale.as_str()));
    let kind = Kind::TestNotification;
    let p = Payload {
        notify_system: true,
        notify_admin: false,
        notify_user: Some(user.clone()),
        subject: i18n::text(&lang, "notifications.test.subject", &[]),
        message: Some(i18n::text(&lang, "notifications.test.message", &[])),
        ..Default::default()
    };
    match agent {
        "discord" => discord(app, kind, &p, settings).await,
        "slack" => slack(app, kind, &p, settings).await,
        "telegram" => telegram(app, kind, &p, settings).await,
        "pushbullet" => pushbullet(app, kind, &p, settings).await,
        "pushover" => pushover(app, kind, &p, settings).await,
        "gotify" => gotify(app, kind, &p, settings).await,
        "ntfy" => ntfy(app, kind, &p, settings).await,
        "webhook" => webhook(app, kind, &p, settings).await,
        "email" => super::email::agent_with(app, kind, &p, &settings["options"]).await,
        "webpush" => super::webpush::agent(app, kind, &p).await,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telegram_and_ntfy_escaping() {
        assert_eq!(tg_escape("a.b-c!"), "a\\.b\\-c\\!");
        assert_eq!(ntfy_escape("a*b<c"), "a\\*b\\<c");
        assert!(snowflake("123456789012345678"));
        assert!(!snowflake("12ab"));
    }

    #[test]
    fn default_webhook_payload() {
        let defaults: Value =
            serde_json::from_str(include_str!("../settings/defaults.json")).unwrap();
        let p = Payload {
            subject: "Dune".into(),
            event: Some("New Movie Request".into()),
            notify_system: true,
            ..Default::default()
        };
        let body = webhook_body(
            &defaults["notifications"]["agents"]["webhook"],
            Kind::MediaPending,
            &p,
        )
        .unwrap();
        assert_eq!(body["notification_type"], "MEDIA_PENDING");
        assert_eq!(body["subject"], "Dune");
        assert_eq!(body["event"], "New Movie Request");
        assert_eq!(body["media"], Value::Null);
        assert_eq!(body["extra"], json!([]));
    }
}
