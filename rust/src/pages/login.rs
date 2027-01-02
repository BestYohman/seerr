//! Signing in and out: a local account, Plex, Jellyfin or Emby, and Quick Connect.

use axum::Form;
use axum::response::{IntoResponse, Redirect, Response};
use maud::{Markup, PreEscaped, html};
use serde::Deserialize;

use super::{Ctx, html, layout, safe_next, see_other};
use crate::api::auth::end_session;
use crate::i18n::LOCALES;
use crate::icons::{self, outline, solid};
use crate::servers::jellyfin::Jellyfin;
use crate::servers::plextv;
use crate::session;
use crate::settings::MediaServerType;
use crate::signin::{self, JellyfinSignIn, SignInError};
use crate::ui::{self, Kind, Size};
use crate::user::User;
use crate::{t, tt};

const EMBY_LOGO: &str = include_str!("../../../src/assets/services/emby-icon-only.svg");
const JELLYFIN_LOGO: &str = include_str!("../../../src/assets/services/jellyfin-icon.svg");
const PLEX_LOGO: &str = include_str!("../../../src/assets/services/plex.svg");

/// A logo file as an inline picture with the given classes, hidden from screen readers
fn logo(svg: &str, class: &str) -> Markup {
    let svg = svg.trim();
    let svg = svg.find("<svg").map(|i| &svg[i..]).unwrap_or(svg).replacen(
        "<svg",
        &format!(r#"<svg class="{class}" aria-hidden="true" focusable="false""#),
        1,
    );
    PreEscaped(svg)
}

#[derive(Default)]
struct Form_ {
    error: Option<&'static str>,
    username: String,
    email: String,
    next: String,
}

fn server_name(server: MediaServerType) -> &'static str {
    server.name()
}

pub(crate) fn language_picker(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    html! {
        form method="post" action="/locale" class="flex items-center gap-2 rounded-md bg-gray-800/80 p-2" { (ctx.csrf_field())
            input type="hidden" name="back" value={ (ctx.path) @if !ctx.query.is_empty() { "?" (ctx.query) } };
            label for="language" class="sr-only" { (t!(lang, "components.Layout.LanguagePicker.displaylanguage")) }
            (icons::solid(solid::LANGUAGE, "h-5 w-5 text-gray-300"))
            select id="language" name="locale" class="rounded-md" data-autosubmit {
                @for (code, name) in LOCALES {
                    option value=(code) selected[*code == lang] lang=(code) { (name) }
                }
            }
            button type="submit" class=(ui::button(Kind::Default, Size::Small)) data-hide-with-js {
                (t!(lang, "rust.go"))
            }
        }
    }
}

fn jellyfin_form(ctx: &Ctx, form: &Form_, server: MediaServerType) -> Markup {
    let lang = ctx.lang();
    let settings = &ctx.app.settings;
    let name = server_name(server);
    let external = settings.str("/jellyfin/externalHostname");
    let base = if external.is_empty() {
        settings.jellyfin_host()
    } else {
        external
    };
    let forgot = settings.str("/jellyfin/jellyfinForgotPasswordUrl");
    let forgot = if !forgot.is_empty() {
        forgot
    } else {
        format!(
            "{base}/web/index.html#!/{}forgotpassword.html",
            if server == MediaServerType::Emby {
                "startup/"
            } else {
                ""
            }
        )
    };
    html! {
        form method="post" action="/login/jellyfin" data-form-type="login" { (ctx.csrf_field())
            input type="hidden" name="next" value=(form.next);
            h1 class="-mt-1 mb-6 text-center text-lg font-bold text-neutral-200" {
                (t!(lang, "components.Login.loginwithapp", appName = name))
            }
            div class="mb-4 mt-1" {
                label for="username" class="sr-only" { (t!(lang, "components.Login.username")) }
                div class="form-input-field" {
                    input id="username" name="username" type="text" value=(form.username) required autofocus
                        autocomplete="username" autocapitalize="off" spellcheck="false"
                        placeholder=(tt!(lang, "components.Login.username"))
                        class="!bg-gray-700/80 placeholder:text-gray-400"
                        aria-invalid=[form.error.map(|_| "true")] aria-describedby=[form.error.map(|_| "login-error")];
                }
            }
            div class="mb-2 mt-1" {
                label for="password" class="sr-only" { (t!(lang, "components.Login.password")) }
                div class="form-input-field" {
                    input id="password" name="password" type="password" autocomplete="current-password"
                        placeholder=(tt!(lang, "components.Login.password"))
                        class="!bg-gray-700/80 placeholder:text-gray-400";
                }
                div class="flex" {
                    div class="flex-grow" {}
                    @if !base.is_empty() && !base.starts_with("http://:") {
                        a href=(forgot) class="pt-2 text-sm text-indigo-400 hover:text-indigo-300" {
                            (t!(lang, "components.Login.forgotpassword"))
                        }
                    }
                }
            }
            button type="submit" class={ (ui::button(Kind::Primary, Size::Medium)) " mt-2 w-full shadow-sm" } {
                (icons::line(outline::ARROW_LEFT_ON_RECTANGLE, "mr-2 h-5 w-5"))
                span { (t!(lang, "components.Login.signin")) }
            }
        }
        @if server == MediaServerType::Jellyfin {
            div class="mt-4" {
                a href="/login/quickconnect" class={ (ui::button(Kind::Ghost, Size::Medium)) " w-full" } {
                    (icons::line(outline::QR_CODE, "mr-2 h-5 w-5"))
                    span { (t!(lang, "components.Login.quickconnect")) }
                }
            }
        }
    }
}

fn local_form(ctx: &Ctx, form: &Form_) -> Markup {
    let lang = ctx.lang();
    let settings = &ctx.app.settings;
    let server = settings.media_server();
    let reset = !settings.str("/main/applicationUrl").is_empty()
        && settings.bool("/notifications/agents/email/enabled");
    html! {
        form method="post" action="/login/local" data-form-type="login" { (ctx.csrf_field())
            input type="hidden" name="next" value=(form.next);
            h1 class="-mt-1 mb-6 text-center text-lg font-bold text-neutral-200" {
                (t!(lang, "components.Login.loginwithapp", appName = settings.application_title()))
            }
            div class="mb-4 mt-1" {
                label for="email" class="sr-only" { (t!(lang, "components.Login.email")) }
                div class="form-input-field" {
                    input id="email" name="email" type="text" inputmode="email" value=(form.email) required autofocus
                        autocomplete="username" autocapitalize="off" spellcheck="false"
                        placeholder=(tt!(lang, "components.Login.email"))
                        class="!bg-gray-700/80 placeholder:text-gray-400"
                        aria-invalid=[form.error.map(|_| "true")]
                        aria-describedby={ @if form.error.is_some() { "login-error " } "email-hint" };
                }
                @if server.is_jellyfin_or_emby() {
                    div id="email-hint" class="mt-1 text-xs text-gray-400" {
                        (t!(lang, "components.Login.jellyfinLocalLoginHint", mediaServerName = server_name(server)))
                    }
                }
            }
            div class="mb-2 mt-1" {
                label for="password" class="sr-only" { (t!(lang, "components.Login.password")) }
                div class="form-input-field" {
                    input id="password" name="password" type="password" required autocomplete="current-password"
                        placeholder=(tt!(lang, "components.Login.password"))
                        class="!bg-gray-700/80 placeholder:text-gray-400";
                }
                @if reset {
                    div class="flex" {
                        div class="flex-grow" {}
                        a href="/resetpassword" class="pt-2 text-sm text-indigo-400 hover:text-indigo-300" {
                            (t!(lang, "components.Login.forgotpassword"))
                        }
                    }
                }
            }
            button type="submit" class={ (ui::button(Kind::Primary, Size::Medium)) " mt-2 w-full shadow-sm" } {
                (icons::line(outline::ARROW_LEFT_ON_RECTANGLE, "mr-2 h-5 w-5"))
                span { (t!(lang, "components.Login.signin")) }
            }
        }
    }
}

fn render(ctx: &Ctx, form: Form_, local_chosen: bool) -> Response {
    let lang = ctx.lang();
    let settings = &ctx.app.settings;
    let server = settings.media_server();
    let media_login = settings.bool("/main/mediaServerLogin");
    let local_login = settings.bool("/main/localLogin");
    let jellyfin = server.is_jellyfin_or_emby();
    let show_media_form = jellyfin && media_login && !(local_chosen && local_login);
    let form_visible = (jellyfin && media_login) || local_login;
    let next_query = if form.next != "/" {
        format!("&next={}", urlencoding::encode(&form.next))
    } else {
        String::new()
    };

    let mut options = Vec::new();
    if media_login {
        if server == MediaServerType::Plex {
            let large = !jellyfin && !local_login;
            options.push(html! {
                a href={ "/login/plex" @if form.next != "/" { "?next=" (urlencoding::encode(&form.next)) } }
                    class={ (ui::button(Kind::Default, Size::Medium)) " relative flex-1 border-[#cc7b19] bg-[rgba(204,123,25,0.3)] hover:border-[#cc7b19] hover:bg-[rgba(204,123,25,0.7)]" }
                    aria-label=(tt!(lang, "components.Login.signinwithplex")) {
                    @if large {
                        span { (tt!(lang, "components.Login.loginwithapp", appName = "")) }
                        (logo(PLEX_LOGO, "ml-[0.35em] mt-[2px] w-8"))
                    } @else {
                        (logo(PLEX_LOGO, "w-8"))
                    }
                }
            });
        } else if local_login && jellyfin {
            if show_media_form {
                options.push(html! {
                    a href={ "/login?method=local" (next_query) } class={ (ui::button(Kind::Default, Size::Medium)) " flex-1 bg-transparent" }
                        aria-label=(tt!(lang, "components.Login.signinwithoverseerr", applicationTitle = settings.application_title())) {
                        img src="/os_icon.svg" alt="" class="mr-2 h-5";
                        span { (settings.application_title()) }
                    }
                });
            } else {
                options.push(html! {
                    a href={ "/login?method=mediaserver" (next_query) } class={ (ui::button(Kind::Default, Size::Medium)) " flex-1 bg-transparent" }
                        aria-label=(tt!(lang, "components.Login.signinwithjellyfin", mediaServerName = server_name(server))) {
                        @if server == MediaServerType::Emby { (logo(EMBY_LOGO, "mr-2 h-5 w-5")) } @else { (logo(JELLYFIN_LOGO, "mr-2 h-5 w-5")) }
                        span { (server_name(server)) }
                    }
                });
            }
        }
    }

    let title = tt!(lang, "components.Login.signin");
    let error = form
        .error
        .map(|id| t!(lang, id, mediaServerName = server_name(server)));
    html(layout::bare(
        ctx,
        &title,
        html! {
            main class="relative flex min-h-screen flex-col bg-gray-900 py-14" {
                div class="absolute right-4 top-4 z-50" { (language_picker(ctx)) }
                div class="relative z-40 mt-10 flex flex-col items-center px-4 sm:mx-auto sm:w-full sm:max-w-md" {
                    div class="relative h-48 w-full max-w-full" {
                        img src="/logo_stacked.svg" alt=(settings.application_title()) class="h-full w-full object-contain";
                    }
                }
                div class="relative z-50 mt-8 sm:mx-auto sm:w-full sm:max-w-md" {
                    div class="bg-gray-800/50 shadow backdrop-blur-[5px] sm:rounded-lg" {
                        @if let Some(error) = &error {
                            div id="login-error" { (ui::error_alert(error)) }
                        }
                        div class="px-10 py-8" {
                            div class="button-container" {
                                @if show_media_form { (jellyfin_form(ctx, &form, server)) }
                                @else if local_login { (local_form(ctx, &form)) }
                            }
                            @if !options.is_empty() {
                                @if form_visible {
                                    div class="flex items-center py-5" {
                                        div class="flex-grow border-t border-gray-600" {}
                                        span class="mx-2 flex-shrink text-sm text-gray-400" { (t!(lang, "components.Login.orsigninwith")) }
                                        div class="flex-grow border-t border-gray-600" {}
                                    }
                                } @else {
                                    h1 class="mb-6 text-center text-lg font-bold text-neutral-200" { (t!(lang, "components.Login.signinheader")) }
                                }
                                div class={ "flex w-full flex-wrap gap-2" @if !form_visible { " flex-col" } } {
                                    @for option in &options { (option) }
                                }
                            }
                        }
                    }
                }
            }
        },
    ))
}

pub async fn page(ctx: Ctx) -> Response {
    if !ctx.initialized() {
        return Redirect::temporary("/setup").into_response();
    }
    let next = safe_next(ctx.query_param("next").as_deref());
    if ctx.viewer.user.is_some() {
        return Redirect::temporary(&next).into_response();
    }
    let error = match ctx.query_param("error").as_deref() {
        Some("credentials") => Some("components.Login.credentialerror"),
        Some("plex") => Some("components.Login.loginerror"),
        Some("quickconnect") => Some("components.Login.quickconnecterror"),
        _ => None,
    };
    let local = ctx.query_param("method").as_deref() == Some("local");
    render(
        &ctx,
        Form_ {
            error,
            next,
            ..Default::default()
        },
        local,
    )
}

pub(crate) async fn signed_in(ctx: &Ctx, user: &User, next: &str) -> Response {
    let strict = crate::state::csrf_protection(&ctx.app);
    match session::create(&ctx.app.db, user.id, ctx.viewer.secure, strict).await {
        Ok(id) => {
            let cookie = session::set_cookie(
                &ctx.app.settings.str("/sessionSecret"),
                &id,
                ctx.viewer.secure,
                strict,
            );
            see_other(&safe_next(Some(next)), &[cookie])
        }
        Err(e) => {
            tracing::error!(error = %e, "Could not save the session");
            see_other("/login?error=plex", &[])
        }
    }
}

#[derive(Deserialize)]
pub struct LocalForm {
    email: Option<String>,
    password: Option<String>,
    next: Option<String>,
}

pub async fn local(ctx: Ctx, Form(form): Form<LocalForm>) -> Response {
    if !ctx.same_origin() {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    let email = form.email.unwrap_or_default();
    let next = safe_next(form.next.as_deref());
    match signin::local(
        &ctx.app,
        email.trim(),
        &form.password.unwrap_or_default(),
        &ctx.viewer.ip,
    )
    .await
    {
        Ok(user) => signed_in(&ctx, &user, &next).await,
        Err(e) => render(
            &ctx,
            Form_ {
                error: Some(e.message_id()),
                email,
                next,
                ..Default::default()
            },
            true,
        ),
    }
}

#[derive(Deserialize)]
pub struct JellyfinForm {
    username: Option<String>,
    password: Option<String>,
    next: Option<String>,
}

pub async fn jellyfin(ctx: Ctx, Form(form): Form<JellyfinForm>) -> Response {
    if !ctx.same_origin() {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    let username = form.username.unwrap_or_default();
    let next = safe_next(form.next.as_deref());
    let request = JellyfinSignIn {
        username: Some(username.clone()),
        password: form.password,
        email: Some(username.clone()),
        ..Default::default()
    };
    match signin::jellyfin(&ctx.app, request, &ctx.viewer.ip).await {
        Ok(user) => signed_in(&ctx, &user, &next).await,
        Err(e) => render(
            &ctx,
            Form_ {
                error: Some(e.message_id()),
                username,
                next,
                ..Default::default()
            },
            false,
        ),
    }
}

const PIN_COOKIE: &str = "plex_pin";

/// Sends the person to plex.tv, which sends them back to /login/plex/loading
pub async fn plex_start(ctx: Ctx) -> Response {
    let client_id = ctx.app.settings.str("/clientId");
    let next = safe_next(ctx.query_param("next").as_deref());
    match plextv::create_pin(&ctx.app.http, &client_id).await {
        Ok(pin) => {
            let back = format!("{}/login/plex/loading", ctx.origin());
            let cookie = format!(
                "{PIN_COOKIE}={}|{}; Path=/login/plex; Max-Age=900; HttpOnly; SameSite=Lax{}",
                pin.id,
                urlencoding::encode(&next),
                if ctx.viewer.secure { "; Secure" } else { "" }
            );
            see_other(&plextv::auth_url(&client_id, &pin.code, &back), &[cookie])
        }
        Err(e) => {
            tracing::error!(error = %e, "Could not reach plex.tv");
            see_other("/login?error=plex", &[])
        }
    }
}

pub async fn plex_done(ctx: Ctx) -> Response {
    let lang = ctx.lang().to_string();
    let Some(value) = crate::auth::cookie(&ctx.headers, PIN_COOKIE) else {
        return see_other("/login?error=plex", &[]);
    };
    let (id, next) = value.split_once('|').unwrap_or((&value, "/"));
    let next = urlencoding::decode(next)
        .map(|n| n.into_owned())
        .unwrap_or_else(|_| "/".into());
    let Ok(id) = id.parse::<i64>() else {
        return see_other("/login?error=plex", &[]);
    };
    let client_id = ctx.app.settings.str("/clientId");
    let clear = format!("{PIN_COOKIE}=; Path=/login/plex; Max-Age=0");
    match plextv::check_pin(&ctx.app.http, &client_id, id).await {
        Ok(Some(token)) => match signin::plex(&ctx.app, &token, &ctx.viewer.ip).await {
            Ok(user) => {
                let mut response = signed_in(&ctx, &user, &next).await;
                if let Ok(v) = axum::http::HeaderValue::from_str(&clear) {
                    response
                        .headers_mut()
                        .append(axum::http::header::SET_COOKIE, v);
                }
                response
            }
            Err(SignInError::AccessDenied) => see_other("/login?error=credentials", &[clear]),
            Err(_) => see_other("/login?error=plex", &[clear]),
        },
        // Not signed in on plex.tv yet: they can try again
        Ok(None) => html(layout::bare(
            &ctx,
            &tt!(&lang, "components.Login.signin"),
            html! {
                main class="flex min-h-screen flex-col items-center justify-center bg-gray-900 px-4 text-center text-white" {
                    h1 class="heading mb-4" { (t!(&lang, "rust.plex.waiting")) }
                    p class="description mb-6" { (t!(&lang, "rust.plex.waitingDescription")) }
                    div class="flex gap-2" {
                        a href="/login/plex/loading" class=(ui::button(Kind::Primary, Size::Medium)) { (t!(&lang, "rust.tryAgain")) }
                        a href="/login" class=(ui::button(Kind::Default, Size::Medium)) { (t!(&lang, "components.Login.back")) }
                    }
                }
            },
        )),
        Err(_) => see_other("/login?error=plex", &[clear]),
    }
}

pub async fn quick_connect_page(ctx: Ctx) -> Response {
    let lang = ctx.lang().to_string();
    let server = ctx.app.settings.media_server();
    if server != MediaServerType::Jellyfin {
        return Redirect::temporary("/login").into_response();
    }
    let client = Jellyfin::new(
        &ctx.app.http,
        &ctx.app.settings.jellyfin_host(),
        None,
        None,
        server,
    );
    let Ok(started) = client.quick_connect_initiate().await else {
        return see_other("/login?error=quickconnect", &[]);
    };
    let code = started["Code"].as_str().unwrap_or("").to_string();
    let secret = started["Secret"].as_str().unwrap_or("").to_string();
    html(layout::bare(
        &ctx,
        &tt!(&lang, "components.Login.JellyfinQuickConnectModal.title"),
        html! {
            main class="flex min-h-screen flex-col items-center justify-center bg-gray-900 px-4 py-14" {
                div class="w-full max-w-md rounded-lg bg-gray-800/50 px-10 py-8 text-center text-white shadow" {
                    h1 class="heading mb-2" { (t!(&lang, "components.Login.JellyfinQuickConnectModal.title")) }
                    p class="description mb-6" { (t!(&lang, "components.Login.JellyfinQuickConnectModal.subtitle")) }
                    p class="text-gray-300" id="qc-instructions" {
                        (t!(&lang, "components.Login.JellyfinQuickConnectModal.instructions", mediaServerName = "Jellyfin"))
                    }
                    p class="my-6 font-mono text-4xl font-bold tracking-widest text-white" aria-describedby="qc-instructions" {
                        (code)
                    }
                    form method="post" action="/login/quickconnect" data-quickconnect { (ctx.csrf_field())
                        input type="hidden" name="secret" value=(secret);
                        p class="sr-only" role="status" data-quickconnect-status {}
                        button type="submit" class={ (ui::button(Kind::Primary, Size::Medium)) " w-full" } {
                            (t!(&lang, "rust.quickConnect.done"))
                        }
                    }
                    a href="/login" class={ (ui::button(Kind::Default, Size::Medium)) " mt-4 w-full" } {
                        (t!(&lang, "components.Login.JellyfinQuickConnectModal.cancel"))
                    }
                }
            }
        },
    ))
}

#[derive(Deserialize)]
pub struct SecretForm {
    secret: String,
}

pub async fn quick_connect(ctx: Ctx, Form(form): Form<SecretForm>) -> Response {
    if !ctx.same_origin() {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    match signin::quick_connect(&ctx.app, &form.secret, &ctx.viewer.ip).await {
        Ok(user) => signed_in(&ctx, &user, "/").await,
        Err(_) => see_other("/login?error=quickconnect", &[]),
    }
}

pub async fn logout(ctx: Ctx) -> Response {
    if !ctx.same_origin() {
        return axum::http::StatusCode::FORBIDDEN.into_response();
    }
    end_session(&ctx.app, &ctx.viewer).await;
    see_other("/login", &[session::clear_cookie()])
}

#[derive(Deserialize)]
pub struct LocaleForm {
    locale: String,
    back: Option<String>,
}

pub async fn set_locale(ctx: Ctx, Form(form): Form<LocaleForm>) -> Response {
    let back = safe_next(form.back.as_deref());
    if !crate::i18n::is_locale(&form.locale) {
        return see_other(&back, &[]);
    }
    let cookie = format!(
        "locale={}; Path=/; Max-Age=31536000; SameSite=Lax{}",
        form.locale,
        if ctx.viewer.secure { "; Secure" } else { "" }
    );
    see_other(&back, &[cookie])
}

// ---------------------------------------------------------------- password reset

/// The frame of the password reset pages: logo, heading and a panel
fn reset_frame(ctx: &Ctx, content: Markup) -> Response {
    let lang = ctx.lang();
    let settings = &ctx.app.settings;
    html(layout::bare(
        ctx,
        &tt!(lang, "components.ResetPassword.passwordreset"),
        html! {
            main class="relative flex min-h-screen flex-col bg-gray-900 py-14" {
                div class="absolute right-4 top-4 z-50" { (language_picker(ctx)) }
                div class="relative z-40 mt-10 flex flex-col items-center px-4 sm:mx-auto sm:w-full sm:max-w-md" {
                    div class="relative h-48 w-full max-w-full" {
                        img src="/logo_stacked.svg" alt=(settings.application_title()) class="h-full w-full object-contain";
                    }
                    h1 class="mt-12 text-center text-3xl font-extrabold leading-9 text-gray-100" { (t!(lang, "components.ResetPassword.resetpassword")) }
                }
                div class="relative z-50 mt-8 sm:mx-auto sm:w-full sm:max-w-md" {
                    div class="bg-gray-800/50 shadow backdrop-blur-[5px] sm:rounded-lg" {
                        div class="px-10 py-8" { (content) }
                    }
                }
            }
        },
    ))
}

fn back_to_login(ctx: &Ctx, arrow: bool) -> Markup {
    let lang = ctx.lang();
    html! {
        span class="mt-4 flex justify-center rounded-md shadow-sm" {
            a href="/login" class=(ui::button(Kind::Ghost, Size::Medium)) {
                @if arrow { (icons::line(outline::ARROW_LEFT, "")) }
                span { (t!(lang, "components.ResetPassword.gobacklogin")) }
            }
        }
    }
}

const FIELD: &str = "form-input-area block w-full min-w-0 flex-1 rounded-md border border-gray-500 bg-gray-700 text-white transition duration-150 ease-in-out sm:text-sm sm:leading-5";
const LABEL: &str = "my-1 block text-sm font-medium leading-5 text-gray-400 sm:mt-px";

/// /resetpassword: asks for the address to send a recovery link to
pub async fn reset_request(ctx: Ctx) -> Response {
    reset_request_page(ctx, None).await
}

pub async fn reset_request_post(ctx: Ctx, body: String) -> Response {
    reset_request_page(ctx, Some(body)).await
}

async fn reset_request_page(ctx: Ctx, body: Option<String>) -> Response {
    let lang = ctx.lang();
    let scope = "components.ResetPassword";
    let mut email = String::new();
    let mut error = None;
    if let Some(body) = &body {
        let sent = super::forms::Sent::parse(body);
        email = sent.text("email");
        if email.is_empty() || !super::forms::is_email(&email) {
            error = Some(tt!(lang, &format!("{scope}.validationemailrequired")));
        } else {
            let (code, _) = ctx
                .api(
                    "POST",
                    "/auth/reset-password",
                    Some(&serde_json::json!({ "email": email })),
                )
                .await;
            if code == 200 {
                return reset_frame(
                    &ctx,
                    html! {
                        p class="text-md text-gray-300" role="status" { (t!(lang, &format!("{scope}.requestresetlinksuccessmessage"))) }
                        (back_to_login(&ctx, true))
                    },
                );
            }
        }
    }
    reset_frame(
        &ctx,
        html! {
            form method="post" action="/resetpassword" {
                (ctx.csrf_field())
                div {
                    label for="email" class=(LABEL) { (t!(lang, &format!("{scope}.email"))) }
                    div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
                        div class="form-input-field" {
                            input id="email" name="email" type="text" inputmode="email" autocomplete="email" value=(email) class=(FIELD)
                                aria-invalid=[error.as_ref().map(|_| "true")] aria-describedby=[error.as_ref().map(|_| "email-error")];
                        }
                        @if let Some(e) = &error { div class="error" role="alert" id="email-error" { (e) } }
                    }
                }
                div class="mt-4 border-t border-gray-700 pt-5" {
                    div class="flex justify-end" {
                        span class="inline-flex rounded-md shadow-sm" {
                            button type="submit" class=(ui::button(Kind::Primary, Size::Medium)) {
                                (icons::line(outline::ENVELOPE, ""))
                                span { (t!(lang, &format!("{scope}.emailresetlink"))) }
                            }
                        }
                    }
                }
            }
        },
    )
}

/// /resetpassword/{guid}: sets a new password from a recovery link
pub async fn reset_password(
    ctx: Ctx,
    axum::extract::Path(guid): axum::extract::Path<String>,
) -> Response {
    reset_password_page(ctx, guid, None).await
}

pub async fn reset_password_post(
    ctx: Ctx,
    axum::extract::Path(guid): axum::extract::Path<String>,
    body: String,
) -> Response {
    reset_password_page(ctx, guid, Some(body)).await
}

async fn reset_password_page(ctx: Ctx, guid: String, body: Option<String>) -> Response {
    let lang = ctx.lang();
    let scope = "components.ResetPassword";
    let (mut e_password, mut e_confirm, mut failed) = (None, None, false);
    if let Some(body) = &body {
        let sent = super::forms::Sent::parse(body);
        let (password, confirm) = (sent.text("password"), sent.text("confirmPassword"));
        if password.is_empty() {
            e_password = Some(tt!(lang, &format!("{scope}.validationpasswordrequired")));
        } else if password.chars().count() < 8 {
            e_password = Some(tt!(lang, &format!("{scope}.validationpasswordminchars")));
        }
        if confirm.is_empty() || confirm != password {
            e_confirm = Some(tt!(lang, &format!("{scope}.validationpasswordmatch")));
        }
        if e_password.is_none() && e_confirm.is_none() {
            let path = format!("/auth/reset-password/{}", urlencoding::encode(&guid));
            let (code, _) = ctx
                .api(
                    "POST",
                    &path,
                    Some(&serde_json::json!({ "password": password })),
                )
                .await;
            if code == 200 {
                return reset_frame(
                    &ctx,
                    html! {
                        p class="text-md text-gray-300" role="status" { (t!(lang, &format!("{scope}.resetpasswordsuccessmessage"))) }
                        (back_to_login(&ctx, false))
                    },
                );
            }
            failed = true;
        }
    }
    let field = |id: &str, label: Markup, error: &Option<String>| {
        html! {
            label for=(id) class=(LABEL) { (label) }
            div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
                div class="form-input-field" {
                    input id=(id) name=(id) type="password" autocomplete="new-password" class={ (FIELD) " rounded-l-only" }
                        aria-invalid=[error.as_ref().map(|_| "true")] aria-describedby=[error.as_ref().map(|_| format!("{id}-error"))];
                    button type="button" class="input-action" aria-label=(tt!(lang, "components.Common.SensitiveInput.show"))
                        data-reveal=(id) data-show=(tt!(lang, "components.Common.SensitiveInput.show")) data-hide=(tt!(lang, "components.Common.SensitiveInput.hide")) {
                        span data-eye-closed { (icons::solid(solid::EYE_SLASH, "")) }
                        span data-eye-open class="hidden" { (icons::solid(solid::EYE, "")) }
                    }
                }
                @if let Some(e) = error { div class="error" role="alert" id={ (id) "-error" } { (e) } }
            }
        }
    };
    reset_frame(
        &ctx,
        html! {
            @if failed { (ui::error_alert(&t!(lang, "i18n.error"))) }
            form method="post" action={ "/resetpassword/" (guid) } {
                (ctx.csrf_field())
                div {
                    (field("password", t!(lang, &format!("{scope}.password")), &e_password))
                    (field("confirmPassword", t!(lang, &format!("{scope}.confirmpassword")), &e_confirm))
                }
                div class="mt-4 border-t border-gray-700 pt-5" {
                    div class="flex justify-end" {
                        span class="inline-flex rounded-md shadow-sm" {
                            button type="submit" class=(ui::button(Kind::Primary, Size::Medium)) {
                                (icons::line(outline::LIFEBUOY, ""))
                                span { (t!(lang, "i18n.save")) }
                            }
                        }
                    }
                }
            }
        },
    )
}

/// Seerr's AddEmailModal, opened from the "Profile is incomplete" banner
pub async fn add_email(ctx: Ctx) -> Response {
    add_email_page(ctx, None).await
}

pub async fn add_email_post(ctx: Ctx, body: String) -> Response {
    add_email_page(ctx, Some(body)).await
}

async fn add_email_page(mut ctx: Ctx, body: Option<String>) -> Response {
    let user_id = match ctx.guard() {
        Ok(u) => u.id,
        Err(r) => return r,
    };
    let lang_owned = ctx.lang().to_string();
    let lang = lang_owned.as_str();
    let next = safe_next(ctx.query_param("next").as_deref());
    let sent = body.as_deref().map(super::forms::Sent::parse);
    let email = sent.as_ref().map(|s| s.text("email")).unwrap_or_default();
    let mut error: Option<String> = None;
    if sent.is_some() {
        let trimmed = email.trim();
        if trimmed.is_empty() {
            error = Some(tt!(lang, "components.Login.validationEmailRequired"));
        } else if !super::forms::is_email(trimmed) {
            error = Some(tt!(lang, "components.Login.validationEmailFormat"));
        } else {
            let saved = match ctx.get(&format!("/user/{user_id}/settings/main")).await {
                Some(mut current) => {
                    current["email"] = serde_json::Value::String(email.clone());
                    let (status, answer) = ctx
                        .api(
                            "POST",
                            &format!("/user/{user_id}/settings/main"),
                            Some(&current),
                        )
                        .await;
                    if status < 300 {
                        Ok(())
                    } else if answer["message"] == "INVALID_EMAIL" {
                        Err("components.Login.emailAlreadyTaken")
                    } else {
                        Err("components.Login.saveFailed")
                    }
                }
                None => Err("components.Login.saveFailed"),
            };
            match saved {
                Ok(()) => return see_other(&next, &[]),
                Err(key) => {
                    ctx.flash = Some(super::Flash {
                        appearance: "error".into(),
                        message: tt!(lang, key),
                        more: Vec::new(),
                    });
                }
            }
        }
    }
    let title = tt!(lang, "components.Login.title");
    let body = html! {
        p { (t!(lang, "components.Login.description")) }
        label for="email" class="text-label" { (t!(lang, "components.Login.email")) }
        div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
            div class="flex rounded-md shadow-sm" {
                input id="email" name="email" type="text" value=(email) autocomplete="email" required
                    placeholder=(tt!(lang, "components.Login.email"))
                    aria-invalid=[error.is_some().then_some("true")]
                    aria-describedby=[error.is_some().then_some("email-error")];
            }
            (super::forms::error("email", error.as_deref()))
        }
    };
    let dialog = super::widgets::Dialog {
        title: Some(title.clone()),
        subtitle: None,
        backdrop: None,
        action: ctx.here(),
        body,
        ok: Some(super::widgets::DialogButton {
            text: tt!(lang, "components.Login.save"),
            look: super::widgets::Look::Primary,
            op: Some("save"),
            href: None,
            disabled: false,
        }),
        secondary: None,
        tertiary: None,
        cancel: Some(super::widgets::DialogButton {
            text: tt!(lang, "i18n.cancel"),
            look: super::widgets::Look::Default,
            op: None,
            href: Some(next.clone()),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(
        &ctx,
        &title,
        super::widgets::dialog(&ctx, dialog),
    ))
}
