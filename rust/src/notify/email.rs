//! Email: the notification agent, the account emails (new password, password
//! reset) and the test email, sent over SMTP with Seerr's templates, and
//! encrypted with a person's PGP key when they have one.

use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::transport::smtp::extension::ClientId;
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use maud::{DOCTYPE, Markup, PreEscaped, html};
use serde_json::Value;

use super::agents::{all_users, locale, msg, msg_with, user_wants};
use super::{Kind, Payload, should_send_admin};
use crate::state::AppRef;
use crate::user::User;

const PUBLIC_LOGO_URL: &str =
    "https://raw.githubusercontent.com/seerr-team/seerr/refs/heads/develop/public/logo_full.svg";
const FONT: &str = "margin: 0 auto; font-family: Inter, system-ui, -apple-system, BlinkMacSystemFont, \"Segoe UI\", Roboto, Oxygen, Ubuntu, Cantarell, \"Helvetica Neue\", Arial, sans-serif; color: #fff; font-size: 16px; width: 26rem;";
const LINE: &str = "margin: 1rem 0 0; font-size: 1.25em;";
const BUTTON_LINK: &str = "display: block; margin: 1.5rem 3rem 0; text-decoration: none; font-size: 1.0em; line-height: 2.25em;";
const BUTTON: &str = "padding: 0.2rem; font-weight: 500; text-align: center; border-radius: 10px; background-color: rgb(99,102,241); color: #fff; display: block; border: 1px solid rgba(255,255,255,0.2);";
const LOGO: &str =
    "width: 26rem; image-rendering: crisp-edges; image-rendering: -webkit-optimize-contrast;";

/// The parts every template shares
pub struct Frame {
    pub application_url: String,
    pub application_title: String,
    pub logo_url: Option<String>,
    pub recipient_name: Option<String>,
    pub recipient_email: Option<String>,
}

/// Stops mail programs from turning names into links, as Seerr does
fn unlink(text: &str) -> String {
    text.replace('.', ".\u{feff}").replace('@', "@\u{feff}")
}

fn document(frame: &Frame, rows: Markup) -> String {
    let page = html! {
        (DOCTYPE)
        head {
            meta charset="utf-8";
            meta name="x-apple-disable-message-reformatting";
            meta http-equiv="x-ua-compatible" content="ie=edge";
            meta name="viewport" content="width=device-width, initial-scale=1";
            meta name="format-detection" content="telephone=no, date=no, address=no, email=no";
            meta name="color-scheme" content="light only";
            meta name="supported-color-schemes" content="light only";
            style { (PreEscaped(".title:hover * {\ntext-decoration: underline;\n}\n@media only screen and (max-width:600px) {\ntable {\nfont-size: 20px !important;\nwidth: 100% !important;\n}\n}")) }
        }
        div bgcolor="#111827" style="display: block; background-color: #111827; padding: 2.5rem 0;" {
            table bgcolor="#111827" style=(FONT) {
                tr {
                    td style="text-align: center;" {
                        @if let Some(logo) = &frame.logo_url {
                            @if !frame.application_url.is_empty() {
                                a href=(frame.application_url) style="margin: 0 1rem;" { img src=(logo) style=(LOGO); }
                            } @else {
                                img src=(logo) style={"margin: 0 1rem; " (LOGO)};
                            }
                        } @else {
                            div style="margin: 0 1rem 2.5rem; font-size: 3em; font-weight: 700;" { (frame.application_title) }
                        }
                    }
                }
                @if frame.recipient_name != frame.recipient_email {
                    tr { td style="text-align: center;" { div style=(LINE) { "Hi, " (unlink(frame.recipient_name.as_deref().unwrap_or(""))) "!" } } }
                }
                (rows)
            }
        }
    };
    page.into_string()
}

fn button(url: &str, label: String) -> Markup {
    html! { tr { td { a href=(url) style=(BUTTON_LINK) { span style=(BUTTON) { (label) } } } } }
}

fn text_row(text: &str) -> Markup {
    html! { tr { td style="text-align: center;" { div style=(LINE) { (text) } } } }
}

pub fn test_email(frame: &Frame, body: &str) -> (String, String) {
    let rows = html! {
        (text_row(body))
        @if !frame.application_url.is_empty() { (button(&frame.application_url, format!("Open {}", frame.application_title))) }
    };
    (
        format!("Test Notification [{}]", frame.application_title),
        document(frame, rows),
    )
}

pub struct RequestEmail<'a> {
    pub event: Option<&'a str>,
    pub body: String,
    pub media_name: &'a str,
    pub extra: &'a [(String, String)],
    pub image_url: Option<&'a str>,
    pub requested_by: String,
    pub action_url: Option<String>,
}

fn timestamp() -> String {
    chrono::Local::now().format("%H:%M:%S GMT%z").to_string()
}

pub fn request_email(frame: &Frame, e: &RequestEmail) -> (String, String) {
    let action = e.action_url.clone().unwrap_or_default();
    let rows = html! {
        (text_row(&e.body))
        tr { td {
            div bgcolor="#111827" style="box-sizing: border-box; margin: 1.5rem 0 0; width: 100%; color: #fff; border-radius: .75rem; padding: 1rem; border: 1px solid rgb(100,100,100); background-color: #111827;" {
                table bgcolor="#111827" style="color: #fff; width: 100%; background-color: #111827;" {
                    tr {
                        td style="vertical-align: top;" {
                            a href=(action) style="display: block; max-width: 20rem; color: #fff; font-weight: 700; text-decoration: none; margin: 0 1rem 0.25rem 0; font-size: 1.3em; line-height: 1.25em; margin-bottom: 5px;" class="title" { (e.media_name) }
                            div style="overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: #d1d5db; font-size: .975em; line-height: 1.45em; padding-top: .25rem; padding-bottom: .25rem;" {
                                span style="display: block;" { b style="color: #9ca3af; font-weight: 700;" { "Requested By" (PreEscaped("&nbsp;")) } (unlink(&e.requested_by)) }
                                @for (name, value) in e.extra {
                                    span style="display: block;" { b style="color: #9ca3af; font-weight: 700;" { (name) (PreEscaped("&nbsp;")) } (value) }
                                }
                            }
                        }
                        @if let Some(image) = e.image_url {
                            td rowspan="2" style="width: 7rem;" {
                                a style="display: block; width: 7rem; overflow: hidden; border-radius: .375rem;" href=(action) {
                                    div style="overflow: hidden; box-sizing: border-box; margin: 0px;" {
                                        img alt="" src=(image) style="box-sizing: border-box; padding: 0px; border: none; margin: auto; display: block; min-width: 100%; max-width: 100%; min-height: 100%; max-height: 100%;";
                                    }
                                }
                            }
                        }
                    }
                    tr { td style="font-size: .85em; color: #9ca3af; line-height: 1em; vertical-align: bottom; margin-right: 1rem" { span { (timestamp()) } } }
                }
            }
        } }
        @if let Some(url) = &e.action_url { (button(url, format!("View Media in {}", frame.application_title))) }
    };
    (
        format!(
            "{} - {} [{}]",
            e.event.unwrap_or("undefined"),
            e.media_name,
            frame.application_title
        ),
        document(frame, rows),
    )
}

pub struct IssueEmail<'a> {
    pub event: Option<&'a str>,
    pub body: String,
    pub description: Option<&'a str>,
    pub comment: Option<&'a str>,
    pub media_name: &'a str,
    pub action_url: Option<String>,
}

pub fn issue_email(frame: &Frame, e: &IssueEmail) -> (String, String) {
    let rows = html! {
        (text_row(&e.body))
        @if let Some(c) = e.comment.filter(|c| !c.is_empty()) { (text_row(c)) }
        @else if let Some(d) = e.description.filter(|d| !d.is_empty()) { (text_row(d)) }
        @if let Some(url) = &e.action_url { (button(url, format!("View Issue in {}", frame.application_title))) }
    };
    (
        format!(
            "{} - {} [{}]",
            e.event.unwrap_or("undefined"),
            e.media_name,
            frame.application_title
        ),
        document(frame, rows),
    )
}

pub fn generated_password_email(frame: &Frame, password: &str) -> (String, String) {
    let rows = html! {
        (text_row(&format!("An account has been created for you at {}.", frame.application_title)))
        tr { td style="text-align: center;" {
            div style=(LINE) { "Your password is:" }
            div style="font-size: 1.25em; font-weight: 500; line-height: 2.25em;" {
                span style="padding: 0.5rem; font-weight: 500; border: 1px solid rgb(100,100,100); font-family: monospace;" { (password) }
            }
        } }
        @if !frame.application_url.is_empty() { (button(&frame.application_url, format!("Open {}", frame.application_title))) }
    };
    (
        format!("Account Information [{}]", frame.application_title),
        document(frame, rows),
    )
}

pub fn reset_password_email(frame: &Frame, link: &str) -> (String, String) {
    let rows = html! {
        (text_row(&format!("A request has been received to change the password for your {} account.", frame.application_title)))
        tr { td { a href=(link) style="display: block; margin: 1.5rem 3rem; text-decoration: none; font-size: 1.0em; line-height: 2.25em;" { span style=(BUTTON) { "Reset Password" } } } }
        (text_row("The above link will expire in 24 hours."))
        tr { td style="text-align: center;" { div style="margin: 1rem 1rem 0; font-size: 1.25em;" { "If you did not initiate this request, you may safely disregard this message." } } }
    };
    (
        format!("Password Reset [{}]", frame.application_title),
        document(frame, rows),
    )
}

/// A plain text copy of an email, for mail programs that do not show HTML
pub fn html_to_text(html: &str) -> String {
    let mut text = html.to_string();
    if let (Some(a), Some(b)) = (text.find("<head>"), text.find("</head>")) {
        text.replace_range(a..b + 7, "");
    }
    let any = regex::Regex::new(r"(?s)<[^>]+>").unwrap();
    let links = regex::Regex::new(r"(?is)<a [^>]*href=.([^\x22\x27]*).[^>]*>(.*?)</a>").unwrap();
    text = links
        .replace_all(&text, |c: &regex::Captures| {
            format!("{} [{}]", any.replace_all(&c[2], "").trim(), &c[1])
        })
        .into_owned();
    let breaks = regex::Regex::new(r"(?i)</(div|tr|span|p)>|<br\s*/?>").unwrap();
    text = breaks.replace_all(&text, "\n").into_owned();
    text = any.replace_all(&text, "").into_owned();
    let text = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .replace('\u{feff}', "");
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n\n")
}

// Sending

pub fn looks_like_email(text: &str) -> bool {
    text.parse::<Address>().is_ok()
}

fn transport(app: &AppRef, o: &Value) -> anyhow::Result<AsyncSmtpTransport<Tokio1Executor>> {
    let host = o["smtpHost"].as_str().unwrap_or("").to_string();
    let port = o["smtpPort"].as_u64().unwrap_or(587) as u16;
    let params = TlsParameters::builder(host.clone())
        .dangerous_accept_invalid_certs(o["allowSelfSigned"].as_bool() == Some(true))
        .build()?;
    let tls = if o["secure"].as_bool() == Some(true) {
        Tls::Wrapper(params)
    } else if o["ignoreTls"].as_bool() == Some(true) {
        Tls::None
    } else if o["requireTls"].as_bool() == Some(true) {
        Tls::Required(params)
    } else {
        Tls::Opportunistic(params)
    };
    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
        .port(port)
        .tls(tls)
        .timeout(Some(Duration::from_secs(10)));
    let (user, pass) = (
        o["authUser"].as_str().unwrap_or(""),
        o["authPass"].as_str().unwrap_or(""),
    );
    if !user.is_empty() && !pass.is_empty() {
        builder = builder.credentials(Credentials::new(user.into(), pass.into()));
    }
    let url = app.settings.str("/main/applicationUrl");
    if let Some(name) = reqwest::Url::parse(&url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
    {
        builder = builder.hello_name(ClientId::Domain(name));
    }
    Ok(builder.build())
}

/// Sends one email; `pgp_key` encrypts it for the person who gets it
pub async fn send(
    app: &AppRef,
    to: &str,
    subject: &str,
    html: &str,
    pgp_key: Option<&str>,
) -> anyhow::Result<()> {
    let o = app.settings.value("/notifications/agents/email/options");
    send_with(app, &o, to, subject, html, pgp_key).await
}

/// Sends one email with these SMTP options
pub async fn send_with(
    app: &AppRef,
    o: &Value,
    to: &str,
    subject: &str,
    html: &str,
    pgp_key: Option<&str>,
) -> anyhow::Result<()> {
    let from: Address = o["emailFrom"].as_str().unwrap_or("").parse()?;
    let sender = o["senderName"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let message = Message::builder()
        .from(Mailbox::new(sender, from))
        .to(Mailbox::new(None, to.parse()?))
        .subject(subject)
        .multipart(
            MultiPart::alternative()
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_PLAIN)
                        .body(html_to_text(html)),
                )
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_HTML)
                        .body(html.to_string()),
                ),
        )?;
    let envelope = message.envelope().clone();
    let mut bytes = message.formatted();
    if let Some(key) = pgp_key.filter(|k| !k.trim().is_empty()) {
        let signing = (
            o["pgpPrivateKey"].as_str().unwrap_or(""),
            o["pgpPassword"].as_str().unwrap_or(""),
        );
        match super::pgp::encrypt_email(&bytes, key, signing) {
            Ok(encrypted) => bytes = encrypted,
            Err(e) => tracing::error!(
                label = "Notifications",
                "Could not encrypt the email with PGP, sending it as it is: {e}"
            ),
        }
    }
    transport(app, o)?.send_raw(&envelope, &bytes).await?;
    Ok(())
}

pub fn frame(
    app: &AppRef,
    recipient_name: Option<String>,
    recipient_email: Option<String>,
    with_logo: bool,
) -> Frame {
    let application_url = app.settings.str("/main/applicationUrl");
    let logo_url = if !with_logo {
        None
    } else if app
        .settings
        .bool("/notifications/agents/email/options/usePublicLogo")
    {
        Some(PUBLIC_LOGO_URL.to_string())
    } else if !application_url.is_empty() {
        Some(format!("{application_url}/logo_full.svg"))
    } else {
        None
    };
    Frame {
        application_url,
        application_title: app.settings.application_title(),
        logo_url,
        recipient_name,
        recipient_email,
    }
}

fn issue_type_lower(t: i64) -> &'static str {
    match t {
        1 => "video",
        2 => "audio",
        3 => "subtitle",
        _ => "other",
    }
}

/// The email for one person, or None when there is nothing to say
fn build(
    app: &AppRef,
    kind: Kind,
    p: &Payload,
    to: &str,
    name: &str,
    lang: &str,
) -> Option<(String, String)> {
    let frame = frame(app, Some(name.to_string()), Some(to.to_string()), true);
    let embed = app.settings.bool("/notifications/agents/email/embedPoster");
    if kind == Kind::TestNotification {
        return Some(test_email(&frame, p.message.as_deref().unwrap_or("")));
    }
    let media_type = p.media.as_ref().map(|m| {
        if p.is_book() {
            msg(lang, "audiobook")
        } else if m.media_type == "movie" {
            msg(lang, "movie")
        } else {
            msg(lang, "series")
        }
    });
    let mt = || crate::i18n::Value::from(media_type.clone().unwrap_or_default());
    let base = &frame.application_url;
    if let Some(r) = &p.request {
        let suffix = if r.is4k { "4k" } else { "" };
        let key = match kind {
            Kind::MediaPending => "pendingRequest",
            Kind::MediaAutoRequested => "autoRequested",
            Kind::MediaApproved => "approvedRequest",
            Kind::MediaAutoApproved => "autoApproved",
            Kind::MediaAvailable => "availableRequest",
            Kind::MediaDeclined => "declinedRequest",
            Kind::MediaFailed => "failedRequest",
            _ => "",
        };
        let body = if key.is_empty() {
            String::new()
        } else {
            let service = if p.is_book() {
                "Listenarr"
            } else if p.media.as_ref().map(|m| m.media_type.as_str()) == Some("movie") {
                "Radarr"
            } else {
                "Sonarr"
            };
            msg_with(
                lang,
                &format!("notifications.agents.email.{key}{suffix}"),
                &[("mediaType", mt()), ("service", service.into())],
            )
        };
        let action_url = (!base.is_empty()).then(|| {
            format!(
                "{base}/{}/{}",
                p.media
                    .as_ref()
                    .map(|m| m.media_type.as_str())
                    .unwrap_or("undefined"),
                p.media
                    .as_ref()
                    .map(|m| m.tmdb_id.as_str())
                    .unwrap_or("undefined")
            )
        });
        let email = RequestEmail {
            event: p.event.as_deref(),
            body,
            media_name: &p.subject,
            extra: &p.extra,
            image_url: if embed { p.image.as_deref() } else { None },
            requested_by: r
                .requested_by
                .as_ref()
                .map(User::display_name)
                .unwrap_or_default(),
            action_url,
        };
        return Some(request_email(&frame, &email));
    }
    if let Some(i) = &p.issue {
        let issue_type = if i.issue_type != 4 {
            msg_with(
                lang,
                "notifications.agents.email.issueType",
                &[("type", issue_type_lower(i.issue_type).into())],
            )
        } else {
            msg_with(lang, "notifications.agents.email.issue", &[])
        };
        let name_of = |u: &Option<User>| u.as_ref().map(User::display_name).unwrap_or_default();
        let (key, user) = match kind {
            Kind::IssueCreated => ("issueCreated", name_of(&i.created_by)),
            Kind::IssueComment => (
                "issueComment",
                p.comment
                    .as_ref()
                    .map(|c| name_of(&c.user))
                    .unwrap_or_default(),
            ),
            Kind::IssueResolved => ("issueResolved", name_of(&i.modified_by)),
            Kind::IssueReopened => ("issueReopened", name_of(&i.modified_by)),
            _ => ("", String::new()),
        };
        let body = if key.is_empty() {
            String::new()
        } else {
            msg_with(
                lang,
                &format!("notifications.agents.email.{key}"),
                &[
                    ("issueType", issue_type.into()),
                    ("userName", user.into()),
                    ("mediaType", mt()),
                    ("subject", p.subject.clone().into()),
                ],
            )
        };
        let email = IssueEmail {
            event: p.event.as_deref(),
            body,
            description: p.message.as_deref(),
            comment: p.comment.as_ref().map(|c| c.message.as_str()),
            media_name: &p.subject,
            action_url: (!base.is_empty()).then(|| format!("{base}/issues/{}", i.id)),
        };
        return Some(issue_email(&frame, &email));
    }
    None
}

async fn send_to(app: &AppRef, kind: Kind, p: &Payload, user: &User, options: &Value) -> bool {
    if !looks_like_email(&user.email) {
        tracing::warn!(
            label = "Notifications",
            "Invalid email address provided for user {}",
            user.id
        );
        return true;
    }
    let lang = locale(app, user.settings.as_ref().map(|s| s.locale.as_str()));
    let Some((subject, html)) = build(app, kind, p, &user.email, &user.display_name(), &lang)
    else {
        return true;
    };
    let key = user.settings.as_ref().and_then(|s| s.pgp_key.clone());
    tracing::debug!(
        label = "Notifications",
        "Sending email notification to {}",
        user.email
    );
    match send_with(app, options, &user.email, &subject, &html, key.as_deref()).await {
        Ok(()) => true,
        Err(e) => {
            tracing::error!(
                label = "Notifications",
                "Error sending email notification: {e}"
            );
            false
        }
    }
}

pub async fn agent(app: &AppRef, kind: Kind, p: &Payload) -> bool {
    let options = app.settings.value("/notifications/agents/email/options");
    agent_with(app, kind, p, &options).await
}

/// The email agent with these SMTP options (the saved ones, or ones being tested)
pub async fn agent_with(app: &AppRef, kind: Kind, p: &Payload, options: &Value) -> bool {
    if let Some(user) = &p.notify_user
        && user_wants(user, "email", kind).unwrap_or(true)
        && !send_to(app, kind, p, user, options).await
    {
        return false;
    }
    if p.notify_admin {
        let users = all_users(app).await;
        let sends = users
            .iter()
            .filter(|u| {
                user_wants(u, "email", kind).unwrap_or(true) && should_send_admin(kind, u, p)
            })
            .map(|u| send_to(app, kind, p, u, options));
        futures::future::join_all(sends).await;
    }
    true
}

/// The email a new local account gets, with its password
pub async fn send_generated_password(app: &AppRef, user: &User, password: &str) {
    tracing::info!(
        label = "User Management",
        "Sending generated password email for {}",
        user.email
    );
    let frame = frame(
        app,
        user.username.clone().filter(|u| !u.is_empty()),
        None,
        false,
    );
    let (subject, html) = generated_password_email(&frame, password);
    if let Err(e) = send(app, &user.email, &subject, &html, None).await {
        tracing::error!(
            label = "User Management",
            "Failed to send out generated password email: {e}"
        );
    }
}

/// The password reset email with its link
pub async fn send_reset_password(app: &AppRef, user: &User, link: &str) {
    tracing::info!(
        label = "User Management",
        "Sending reset password email for {}",
        user.email
    );
    let frame = frame(
        app,
        Some(user.display_name()),
        Some(user.email.clone()),
        false,
    );
    let (subject, html) = reset_password_email(&frame, link);
    if let Err(e) = send(app, &user.email, &subject, &html, None).await {
        tracing::error!(
            label = "User Management",
            "Failed to send out reset password email: {e}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_and_text() {
        let frame = Frame {
            application_url: "https://seerr.example".into(),
            application_title: "Seerr".into(),
            logo_url: None,
            recipient_name: Some("sam.doe".into()),
            recipient_email: Some("sam@example.com".into()),
        };
        let (subject, html) =
            reset_password_email(&frame, "https://seerr.example/resetpassword/abc");
        assert_eq!(subject, "Password Reset [Seerr]");
        assert!(html.contains("Hi, sam.\u{feff}doe!"));
        let text = html_to_text(&html);
        assert!(text.contains("Reset Password [https://seerr.example/resetpassword/abc]"));
        assert!(text.contains("The above link will expire in 24 hours."));
        assert!(looks_like_email("a@b"));
        assert!(!looks_like_email("not an email"));
    }
}
