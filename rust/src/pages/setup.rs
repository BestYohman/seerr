//! The setup wizard (Setup, SetupSteps, SetupLogin, JellyfinSetup): choose
//! the media server, sign in with it, set it up, then the services.

use axum::response::{IntoResponse, Redirect, Response};
use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use super::forms::Sent;
use super::settings_media::{self, Sent2};
use super::settings_pages;
use super::widgets::{self, Look, Size};
use super::{Ctx, flash_cookie, html as page_html, layout, see_other};
use crate::icons::{self, outline, solid};
use crate::settings::MediaServerType as M;
use crate::signin::{self, JellyfinSignIn};
use crate::{t, tt};

const SCOPE: &str = "components.Setup";

fn kind_of(name: &str) -> Option<M> {
    match name {
        "jellyfin" => Some(M::Jellyfin),
        "plex" => Some(M::Plex),
        "emby" => Some(M::Emby),
        _ => None,
    }
}

fn name_of(kind: M) -> &'static str {
    match kind {
        M::Jellyfin => "jellyfin",
        M::Plex => "plex",
        M::Emby => "emby",
        M::NotConfigured => "",
    }
}

/// SetupSteps
fn step_item(
    number: i64,
    description: Markup,
    active: bool,
    completed: bool,
    last: bool,
) -> Markup {
    html! {
        li class="relative md:flex md:flex-1" aria-current=[active.then_some("step")] {
            div class="flex items-center space-x-4 px-6 py-4 text-sm font-medium leading-5" {
                div class={ "flex h-10 w-10 flex-shrink-0 items-center justify-center rounded-full border-2 "
                    (if completed { "border-indigo-600 bg-indigo-600" } else if active { "border-indigo-600" } else { "border-white" }) } {
                    @if completed { (icons::solid(solid::CHECK, "h-6 w-6 text-white")) }
                    @else { p class=(if active { "text-white" } else { "text-indigo-200" }) { (number) } }
                }
                p class={ "text-sm font-medium leading-5 " (if active { "text-white" } else { "text-indigo-200" }) } { (description) }
            }
            @if !last {
                div class="absolute right-0 top-0 hidden h-full w-5 md:block" aria-hidden="true" {
                    (PreEscaped(r#"<svg class="h-full w-full text-gray-600" viewBox="0 0 22 80" fill="none" preserveAspectRatio="none"><path d="M0 -2L20 40L0 82" vector-effect="non-scaling-stroke" stroke="currentcolor" stroke-linejoin="round"/></svg>"#))
                }
            }
        }
    }
}

fn frame(ctx: &Ctx, step: i64, body: Markup, app_data: &Value) -> Response {
    let lang = ctx.lang();
    let m = |k: &str| t!(lang, &format!("{SCOPE}.{k}"));
    page_html(layout::bare(
        ctx,
        &tt!(lang, &format!("{SCOPE}.setup")),
        html! {
            (layout::toasts(ctx))
            main class="relative flex min-h-screen flex-col justify-center bg-gray-900 py-12" {
                div class="absolute right-4 top-4 z-50" { (super::login::language_picker(ctx)) }
                div class="relative z-40 px-4 sm:mx-auto sm:w-full sm:max-w-4xl" {
                    div class="relative mb-10 h-48 max-w-full sm:mx-auto sm:h-64 sm:max-w-md" {
                        img src="/logo_stacked.svg" alt="" class="h-full w-full object-contain";
                    }
                    @if app_data["appData"] == false {
                        (widgets::alert("warning", Some(crate::i18n::html(lang, "components.AppDataWarning.dockerVolumeMissingDescription", &[
                            ("code", PreEscaped("<code class=\"bg-gray-800/50\">".to_string()).into()),
                            ("appDataPath", app_data["appDataPath"].as_str().unwrap_or("").into()),
                        ])), None))
                    }
                    h1 class="sr-only" { (m("setup")) }
                    nav class="relative z-50" aria-label=(tt!(lang, &format!("{SCOPE}.setup"))) {
                        ul class="divide-y divide-gray-600 rounded-md border border-gray-600 bg-gray-800/50 backdrop-blur-[5px] md:flex md:divide-y-0" {
                            (step_item(1, m("servertype"), step == 1, step > 1, false))
                            (step_item(2, m("signin"), step == 2, step > 2, false))
                            (step_item(3, m("configuremediaserver"), step == 3, step > 3, false))
                            (step_item(4, m("configureservices"), step == 4, false, true))
                        }
                    }
                    div class="mt-10 w-full rounded-md border border-gray-600 bg-gray-800/50 p-4 text-white" { (body) }
                }
            }
        },
    ))
}

fn choose_server(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let m = |k: &str| t!(lang, &format!("{SCOPE}.{k}"));
    let button = "button-md relative z-10 inline-flex h-full w-full items-center justify-center rounded-md border border-gray-600 bg-transparent px-4 py-2 text-sm font-medium leading-5 text-white transition duration-150 ease-in-out hover:z-20 hover:border-gray-200 focus:z-20 focus:border-gray-100 focus:outline-none active:border-gray-100";
    let column = |corner: &str, logo: Markup, href: &str, text: Markup| {
        html! {
            div class={ "flex flex-col divide-y divide-gray-600 border border-gray-600 py-2 " (corner) } {
                div class="mb-2 flex flex-1 items-center justify-center px-2 py-2" { (logo) }
                div class="px-2 pt-2" { a href=(href) class=(button) { (text) } }
            }
        }
    };
    html! {
        div class="flex flex-col items-center pb-6" {
            h2 class="mb-2 flex justify-center text-xl font-bold" { (m("welcome")) }
            div class="mb-2 flex justify-center pb-6 text-sm" { (m("subtitle")) }
            div class="grid grid-cols-3" {
                (column("rounded-l", widgets::logo("services/jellyfin.svg", "h-10"), "/setup?server=jellyfin", m("configjellyfin")))
                (column("border-x-0", widgets::logo("services/plex.svg", "h-8"), "/setup?server=plex", m("configplex")))
                (column("rounded-r", widgets::logo("services/emby.svg", "h-9"), "/setup?server=emby", m("configemby")))
            }
        }
    }
}

/// SetupLogin with JellyfinSetup
fn sign_in(
    ctx: &Ctx,
    kind: M,
    sent: Option<&Sent>,
    errors: &[(&str, String)],
    failure: Option<&str>,
) -> Markup {
    let lang = ctx.lang();
    let m = |k: &str| t!(lang, &format!("{SCOPE}.{k}"));
    let l = "components.Login";
    let server = match kind {
        M::Jellyfin => "Jellyfin",
        M::Emby => "Emby",
        _ => "Plex",
    };
    let ml = |k: &str| t!(lang, &format!("{l}.{k}"), mediaServerName = server);
    let mlt = |k: &str| tt!(lang, &format!("{l}.{k}"), mediaServerName = server);
    let val = |k: &str, default: &str| {
        sent.map(|s| s.text(k))
            .unwrap_or_else(|| default.to_string())
    };
    let err = |k: &str| errors.iter().find(|(f, _)| *f == k).map(|(_, e)| e.clone());
    let ssl = sent.is_some_and(|s| s.checked("useSsl"));
    // The server was chosen already and the sign-in was lost (another
    // browser, or the browser was closed): only the account is asked for
    let again = ctx.app.settings.media_server() != M::NotConfigured;
    let error_box = |k: &str| {
        html! {
            @if let Some(e) = err(k) { div class="error" role="alert" id={ (k) "-error" } { (e) } }
        }
    };
    let field = |id: &str, kind: &str, placeholder: String, extra: &str| {
        html! {
            input id=(id) name=(id) type=(kind) value=(if kind == "password" { String::new() } else { val(id, "") }) placeholder=(placeholder) class=(extra)
                autocomplete="off" data-form-type="other" data-1pignore="true" data-lpignore="true" data-bwignore="true"
                aria-invalid=[err(id).map(|_| "true")] aria-describedby=[err(id).map(|_| format!("{id}-error"))];
        }
    };
    html! {
        div class="p-4" {
            h2 class="mb-2 flex justify-center text-xl font-bold" { (m("signin")) }
            div class="mb-2 flex justify-center pb-6 text-sm" {
                @match kind { M::Jellyfin => (m("signinWithJellyfin")), M::Emby => (m("signinWithEmby")), _ => (m("signinWithPlex")) }
            }
            @if let Some(f) = failure { (widgets::alert("error", Some(html! { (f) }), None)) }
            @if kind == M::Plex {
                div class="flex justify-center bg-black/30 px-10 py-8" {
                    a href="/login/plex?next=%2Fsetup" class={ (widgets::button_class(Look::Default, Size::Lg, "relative flex-1 border-[#cc7b19] bg-[rgba(204,123,25,0.3)] hover:border-[#cc7b19] hover:bg-[rgba(204,123,25,0.7)]")) }
                        aria-label=(tt!(lang, "components.Login.signinwithplex")) {
                        span class="flex items-center" {
                            span { (tt!(lang, "components.Login.loginwithapp", appName = "")) }
                            (widgets::logo("services/plex.svg", "ml-[0.35em] mt-[2px] w-8"))
                        }
                    }
                }
                div class="mt-4" {
                    (widgets::link_button("/setup?server=none", Look::Default, Size::Md, "", m("back")))
                }
            } @else {
                form method="post" action="/setup" {
                    (ctx.csrf_field())
                    input type="hidden" name="op" value="signin";
                    input type="hidden" name="server" value=(name_of(kind));
                    div class="sm:border-t sm:border-gray-800" {
                        @if again {
                            p class="mb-4 mt-2 text-sm text-gray-300" { (t!(lang, &format!("{SCOPE}.signinagain"), mediaServerName = server)) }
                        } @else {
                        div class="flex flex-col sm:flex-row sm:gap-4" {
                            div class="w-full" {
                                label for="hostname" class="text-label" { (ml("hostname")) }
                                div class="mb-2 mt-1 sm:col-span-2 sm:mb-0 sm:mt-0" {
                                    div class="flex rounded-md shadow-sm" {
                                        span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-gray-100 sm:text-sm" data-scheme-for="useSsl" {
                                            (if ssl { "https://" } else { "http://" })
                                        }
                                        (field("hostname", "text", mlt("hostname"), "rounded-r-only flex-1"))
                                    }
                                    (error_box("hostname"))
                                }
                            }
                            div class="flex-1" {
                                label for="port" class="text-label" { (ml("port")) }
                                div class="mt-1 sm:mt-0" {
                                    input id="port" name="port" inputmode="numeric" type="text" class="short flex-1" value=(val("port", "8096")) placeholder=(mlt("port"))
                                        aria-invalid=[err("port").map(|_| "true")] aria-describedby=[err("port").map(|_| "port-error")];
                                    (error_box("port"))
                                }
                            }
                        }
                        label for="useSsl" class="text-label mt-2" { (ml("enablessl")) }
                        div class="mb-2 mt-1 sm:col-span-2" {
                            div class="flex rounded-md shadow-sm" {
                                input id="useSsl" name="useSsl" type="checkbox" value="true" checked[ssl] data-ssl-port="port";
                            }
                        }
                        label for="urlBase" class="text-label mt-1" {
                            (ml("urlBase"))
                            span class="label-tip" { (ml("urlBaseHelp")) }
                        }
                        div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
                            div class="flex rounded-md shadow-sm" {
                                input type="text" inputmode="url" id="urlBase" name="urlBase" value=(val("urlBase", "")) placeholder=(mlt("urlBase"))
                                    aria-invalid=[err("urlBase").map(|_| "true")] aria-describedby=[err("urlBase").map(|_| "urlBase-error")];
                            }
                            (error_box("urlBase"))
                        }
                        label for="email" class="text-label" {
                            (ml("email"))
                            span class="label-tip" { (ml("emailtooltip")) }
                        }
                        div class="mt-1 sm:col-span-2 sm:mb-2 sm:mt-0" {
                            div class="flex rounded-md shadow-sm" { (field("email", "text", mlt("email"), "")) }
                            (error_box("email"))
                        }
                        }
                        label for="username" class="text-label" { (ml("username")) }
                        div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
                            div class="flex rounded-md shadow-sm" { (field("username", "text", mlt("username"), "")) }
                            (error_box("username"))
                        }
                        label for="password" class="text-label" { (ml("password")) }
                        div class="mb-2 mt-1 sm:col-span-2 sm:mt-0" {
                            div class="flex rounded-md shadow-sm" { (field("password", "password", mlt("password"), "")) }
                        }
                    }
                    div class="mt-8 border-t border-gray-700 pt-5" {
                        div class="flex flex-row-reverse justify-between" {
                            span class="inline-flex rounded-md shadow-sm" {
                                button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) { (ml("signin")) }
                            }
                            @if !again {
                                span class="inline-flex rounded-md shadow-sm" {
                                    (widgets::link_button("/setup?server=none", Look::Default, Size::Md, "", ml("back")))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Where the wizard is: the chosen server, whether someone is signed in
fn current(ctx: &Ctx) -> (i64, M) {
    let configured = ctx.app.settings.media_server();
    let chosen = ctx.query_param("server").and_then(|s| kind_of(&s));
    if configured != M::NotConfigured {
        if ctx.viewer.user.is_none() {
            return (2, configured);
        }
        let step = if ctx.query_param("step").as_deref() == Some("4") {
            4
        } else {
            3
        };
        return (step, configured);
    }
    match chosen {
        Some(kind) => (2, kind),
        None => (1, M::NotConfigured),
    }
}

async fn step_body(ctx: &Ctx, step: i64, kind: M, state: &Sent2, shelf: Option<&Value>) -> Markup {
    let lang = ctx.lang();
    let m = |k: &str| t!(lang, &format!("{SCOPE}.{k}"));
    match step {
        1 => choose_server(ctx),
        2 => sign_in(ctx, kind, None, &[], None),
        3 => {
            let (path, section) = if kind == M::Plex {
                (
                    "/settings/plex",
                    settings_media::plex_section(ctx, "/setup/media", true, state).await,
                )
            } else {
                (
                    "/settings/jellyfin",
                    settings_media::jellyfin_section(ctx, "/setup/media", true, state).await,
                )
            };
            let (code, data) = ctx.api("GET", path, None).await;
            let complete = data["libraries"]
                .as_array()
                .is_some_and(|l| l.iter().any(|x| x["enabled"] == true));
            // Audiobookshelf, for the audiobooks people already have; turned
            // on to begin with, until it has been set up
            let shelf = match shelf {
                Some(v) => v.clone(),
                None => {
                    let mut a = ctx
                        .get("/settings/books")
                        .await
                        .map(|b| b["audiobookshelf"].clone())
                        .unwrap_or(Value::Null);
                    if a["url"].as_str().is_none_or(str::is_empty) {
                        a["enabled"] = json!(true);
                    }
                    a
                }
            };
            html! {
                div class="p-2" {
                    @if !(200..300).contains(&code) { (widgets::alert("error", Some(m("librarieserror")), None)) }
                    (section)
                    form method="post" action="/setup/audiobookshelf" class="mt-10" {
                        (ctx.csrf_field())
                        (settings_pages::default_submit("save"))
                        h2 class="heading" { (m("audiobooks")) }
                        p class="description" { (m("audiobookshelfsetup")) }
                        (settings_pages::audiobookshelf_fields(ctx, &shelf, "test"))
                        div class="mt-4 flex justify-end" {
                            button type="submit" name="op" value="save" class=(widgets::button_class(Look::Default, Size::Md, "")) {
                                span class="flex items-center" { (icons::line(outline::ARROW_DOWN_ON_SQUARE, "")) span { (t!(lang, "components.Setup.saveaudiobookshelf")) } }
                            }
                        }
                    }
                    div class="actions" {
                        div class="flex justify-end" {
                            span class="ml-3 inline-flex rounded-md shadow-sm" {
                                @if complete {
                                    (widgets::link_button("/setup?step=4", Look::Primary, Size::Md, "", m("continue")))
                                } @else {
                                    span class=(widgets::button_class(Look::Primary, Size::Md, "opacity-50 cursor-not-allowed")) aria-disabled="true" { span class="flex items-center" { (m("continue")) } }
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => html! {
            div {
                (super::settings_services::services_content(ctx).await)
                div class="actions" {
                    div class="flex justify-end" {
                        span class="ml-3 inline-flex rounded-md shadow-sm" {
                            form method="post" action="/setup" {
                                (ctx.csrf_field())
                                input type="hidden" name="op" value="finish";
                                button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) { (m("finish")) }
                            }
                        }
                    }
                }
            }
        },
    }
}

pub async fn page(ctx: Ctx) -> Response {
    if ctx.initialized() {
        return Redirect::temporary("/").into_response();
    }
    let (step, kind) = current(&ctx);
    let app_data = ctx.get("/status/appdata").await.unwrap_or(Value::Null);
    let body = step_body(&ctx, step, kind, &Sent2::default(), None).await;
    frame(&ctx, step, body, &app_data)
}

pub async fn post(ctx: Ctx, body: String) -> Response {
    if ctx.initialized() {
        return Redirect::temporary("/").into_response();
    }
    let lang = ctx.lang();
    let sent = Sent::parse(&body);
    match sent.get("op") {
        Some("finish") => {
            if ctx.viewer.user.is_none() {
                return see_other("/setup", &[]);
            }
            let (code, answer) = ctx.api("POST", "/settings/initialize", None).await;
            if (200..300).contains(&code) && answer["initialized"] == true {
                ctx.api("POST", "/settings/main", Some(&json!({ "locale": lang })))
                    .await;
                return see_other("/", &[]);
            }
            see_other("/setup?step=4", &[])
        }
        Some("signin") => {
            let configured = ctx.app.settings.media_server();
            let again = configured != M::NotConfigured;
            let kind = if again {
                configured
            } else {
                kind_of(&sent.text("server")).unwrap_or(M::Jellyfin)
            };
            let l = "components.Login";
            let server = if kind == M::Emby { "Emby" } else { "Jellyfin" };
            let mut errors: Vec<(&str, String)> = Vec::new();
            if again {
                // Only the account, as on the sign-in page
                let username = sent.text("username");
                if username.is_empty() {
                    errors.push((
                        "username",
                        tt!(lang, &format!("{l}.validationusernamerequired")),
                    ));
                }
                let app_data = ctx.get("/status/appdata").await.unwrap_or(Value::Null);
                if !errors.is_empty() {
                    return frame(
                        &ctx,
                        2,
                        sign_in(&ctx, kind, Some(&sent), &errors, None),
                        &app_data,
                    );
                }
                let request = JellyfinSignIn {
                    username: Some(username.clone()),
                    password: Some(sent.text("password")),
                    email: Some(username),
                    ..Default::default()
                };
                return match signin::jellyfin(&ctx.app, request, &ctx.viewer.ip).await {
                    Ok(user) => super::login::signed_in(&ctx, &user, "/setup").await,
                    Err(e) => {
                        let failure = tt!(lang, e.message_id(), mediaServerName = server);
                        frame(
                            &ctx,
                            2,
                            sign_in(&ctx, kind, Some(&sent), &[], Some(&failure)),
                            &app_data,
                        )
                    }
                };
            }
            if sent.text("hostname").is_empty() {
                errors.push((
                    "hostname",
                    tt!(
                        lang,
                        &format!("{l}.validationhostrequired"),
                        mediaServerName = server
                    ),
                ));
            }
            let port = sent.text("port").trim().parse::<f64>().ok();
            if port.is_none() {
                errors.push(("port", tt!(lang, &format!("{l}.validationPortRequired"))));
            }
            let base = sent.text("urlBase");
            if !base.is_empty() && !base.starts_with('/') {
                errors.push((
                    "urlBase",
                    tt!(lang, &format!("{l}.validationUrlBaseLeadingSlash")),
                ));
            } else if !base.is_empty() && base.ends_with('/') {
                errors.push((
                    "urlBase",
                    tt!(lang, &format!("{l}.validationUrlBaseTrailingSlash")),
                ));
            }
            let email = sent.text("email");
            if email.is_empty() {
                errors.push(("email", tt!(lang, &format!("{l}.validationemailrequired"))));
            } else if !super::forms::is_email(&email) {
                errors.push(("email", tt!(lang, &format!("{l}.validationemailformat"))));
            }
            if sent.text("username").is_empty() {
                errors.push((
                    "username",
                    tt!(lang, &format!("{l}.validationusernamerequired")),
                ));
            }
            let app_data = ctx.get("/status/appdata").await.unwrap_or(Value::Null);
            if !errors.is_empty() {
                return frame(
                    &ctx,
                    2,
                    sign_in(&ctx, kind, Some(&sent), &errors, None),
                    &app_data,
                );
            }
            let request = JellyfinSignIn {
                username: Some(sent.text("username")),
                password: Some(sent.text("password")),
                hostname: Some(sent.text("hostname")),
                port: port.map(|p| p as i64),
                url_base: Some(base),
                use_ssl: Some(sent.checked("useSsl")),
                email: Some(email),
                server_type: Some(kind as i64),
            };
            match signin::jellyfin(&ctx.app, request, &ctx.viewer.ip).await {
                Ok(user) => super::login::signed_in(&ctx, &user, "/setup").await,
                Err(e) => {
                    let failure = tt!(lang, e.message_id(), mediaServerName = server);
                    frame(
                        &ctx,
                        2,
                        sign_in(&ctx, kind, Some(&sent), &[], Some(&failure)),
                        &app_data,
                    )
                }
            }
        }
        _ => see_other("/setup", &[]),
    }
}

/// The forms of the media server step
pub async fn media(ctx: Ctx, body: String) -> Response {
    if ctx.initialized() {
        return Redirect::temporary("/").into_response();
    }
    if ctx.viewer.user.is_none() {
        return see_other("/setup", &[]);
    }
    let kind = ctx.app.settings.media_server();
    let result = if kind == M::Plex {
        settings_media::plex_post(&ctx, "/setup", &body).await
    } else {
        settings_media::jellyfin_post(&ctx, "/setup", &body, true).await
    };
    match result {
        Ok(response) => response,
        Err(state) => {
            let app_data = ctx.get("/status/appdata").await.unwrap_or(Value::Null);
            let body = step_body(&ctx, 3, kind, &state, None).await;
            frame(&ctx, 3, body, &app_data)
        }
    }
}

/// The Audiobookshelf form of the media server step
pub async fn audiobookshelf(mut ctx: Ctx, body: String) -> Response {
    if ctx.initialized() {
        return Redirect::temporary("/").into_response();
    }
    if ctx.viewer.user.is_none() || ctx.app.settings.media_server() == M::NotConfigured {
        return see_other("/setup", &[]);
    }
    let lang = ctx.lang().to_string();
    let sent = Sent::parse(&body);
    let Some(mut books) = ctx.get("/settings/books").await else {
        return see_other("/setup", &[]);
    };
    let shelf = settings_pages::audiobookshelf_values(&sent, &books["audiobookshelf"]);
    if sent.get("op") == Some("test") {
        let (appearance, message) = settings_pages::test_audiobookshelf(&ctx, &shelf).await;
        ctx.flash = Some(super::Flash {
            appearance,
            message,
            more: Vec::new(),
        });
    } else {
        books["audiobookshelf"] = shelf.clone();
        let (code, answer) = ctx.api("POST", "/settings/books", Some(&books)).await;
        if (200..300).contains(&code) {
            let message = tt!(
                &lang,
                "components.Settings.toastServerSaved",
                name = "Audiobookshelf"
            );
            return see_other("/setup", &[flash_cookie("success", &message)]);
        }
        ctx.flash = Some(super::Flash {
            appearance: "error".into(),
            message: answer["message"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| tt!(&lang, "components.Settings.SettingsBooks.notsaved")),
            more: Vec::new(),
        });
    }
    let kind = ctx.app.settings.media_server();
    let app_data = ctx.get("/status/appdata").await.unwrap_or(Value::Null);
    let body = step_body(&ctx, 3, kind, &Sent2::default(), Some(&shelf)).await;
    frame(&ctx, 3, body, &app_data)
}
