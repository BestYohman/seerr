//! Seerr's small shared pieces: buttons, buttons with a menu, tags,
//! tooltips, the logos of other sites, dialogs as pages, and error pages.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};

use super::{Ctx, layout};
use crate::icons::{self, outline, solid};
use crate::{t, tt};

/// Button's buttonType
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Default,
    Primary,
    Danger,
    Warning,
    Success,
    Ghost,
}

/// Button's buttonSize
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Sm,
    Md,
    Lg,
}

/// The classes of Seerr's Button
pub fn button_class(look: Look, size: Size, extra: &str) -> String {
    let base = "inline-flex items-center justify-center border leading-5 font-medium rounded-md focus:outline-none transition ease-in-out duration-150 cursor-pointer disabled:opacity-50 whitespace-nowrap";
    let look = match look {
        Look::Primary => {
            "text-white border border-indigo-500 bg-indigo-600/80 hover:bg-indigo-600 hover:border-indigo-500 focus:border-indigo-700 focus:ring-indigo active:bg-indigo-600 active:border-indigo-700"
        }
        Look::Danger => {
            "text-white bg-red-600/80 border-red-500 hover:bg-red-600 hover:border-red-500 focus:border-red-700 focus:ring-red active:bg-red-700 active:border-red-700"
        }
        Look::Warning => {
            "text-white border border-yellow-600 bg-yellow-700 hover:bg-yellow-600 hover:border-yellow-500 focus:border-yellow-700 focus:ring-yellow active:bg-yellow-700 active:border-yellow-700"
        }
        Look::Success => {
            "text-white bg-green-700 border-green-600 hover:bg-green-600 hover:border-green-500 focus:border-green-700 focus:ring-green active:bg-green-700 active:border-green-700"
        }
        Look::Ghost => {
            "text-white bg-transparent border-gray-600 hover:border-gray-200 focus:border-gray-100 active:border-gray-100"
        }
        Look::Default => {
            "text-gray-200 bg-gray-800/80 border-gray-600 hover:text-white hover:bg-gray-700 hover:border-gray-600 group-hover:text-white group-hover:bg-gray-700 group-hover:border-gray-600 focus:border-blue-300 focus:ring-blue active:text-gray-200 active:bg-gray-700 active:border-gray-600"
        }
    };
    let size = match size {
        Size::Sm => "px-2.5 py-1.5 text-xs button-sm",
        Size::Lg => "px-6 py-3 text-base button-lg",
        Size::Md => "px-4 py-2 text-sm button-md",
    };
    format!("{base} {look} {size} {extra}")
}

/// A link that looks like Seerr's Button
pub fn link_button(href: &str, look: Look, size: Size, extra: &str, content: Markup) -> Markup {
    html! {
        a href=(href) class=(button_class(look, size, extra)) { span class="flex items-center" { (content) } }
    }
}

/// Table.TH and Table.TD of the fork (headers dark enough to read)
pub const TH: &str = "px-4 py-3 bg-gray-600 text-left text-xs leading-4 font-medium text-gray-200 uppercase tracking-wider truncate";
pub const TD: &str = "px-4 py-4 text-left text-sm leading-5 text-white";

/// Table: scrolls sideways on narrow screens
pub fn table(content: maud::Markup) -> maud::Markup {
    maud::html! {
        div class="flex flex-col" {
            div class="-mx-4 my-2 overflow-x-auto md:mx-0 lg:mx-0" {
                div class="inline-block min-w-full py-2 align-middle" {
                    div class="overflow-hidden rounded-lg shadow md:mx-0 lg:mx-0" {
                        table class="min-w-full" { (content) }
                    }
                }
            }
        }
    }
}

/// A link styled as a button that opens another site in a new tab
pub fn external_button(href: &str, look: Look, size: Size, extra: &str, content: Markup) -> Markup {
    html! {
        a href=(href) target="_blank" rel="noreferrer" class=(button_class(look, size, extra)) { span class="flex items-center" { (content) } }
    }
}

/// A form with one button that posts to one of the page actions
pub struct ActionButton<'a> {
    pub action: &'a str,
    pub fields: Vec<(&'a str, String)>,
    pub label: &'a str,
    pub look: Look,
    pub extra: &'a str,
    pub content: Markup,
    /// The text is only a tooltip: the button shows an icon
    pub icon_only: bool,
}

pub fn action_button(ctx: &Ctx, b: ActionButton<'_>) -> Markup {
    html! {
        form method="post" action={ "/actions/" (b.action) } class="contents" data-async {
            (ctx.csrf_field())
            input type="hidden" name="back" value=(ctx.here());
            @for (k, v) in &b.fields { input type="hidden" name=(k) value=(v); }
            @if b.icon_only {
                button type="submit" class=(button_class(b.look, Size::Md, b.extra)) aria-label=(b.label) data-tip=(b.label) {
                    span class="flex items-center" { (b.content) }
                }
            } @else {
                button type="submit" class=(button_class(b.look, Size::Md, b.extra)) {
                    span class="flex items-center" { (b.content) }
                }
            }
        }
    }
}

/// One choice in the menu of a ButtonWithDropdown
pub enum MenuItem {
    Link {
        href: String,
        new_tab: bool,
        content: Markup,
    },
    Action {
        action: String,
        fields: Vec<(String, String)>,
        content: Markup,
    },
}

/// The main part of a ButtonWithDropdown
pub enum MainButton {
    Link {
        href: String,
        new_tab: bool,
    },
    Action {
        action: String,
        fields: Vec<(String, String)>,
    },
}

/// ButtonWithDropdown: a button and, when there are more choices, a menu
/// beside it. The menu is a details element, so it opens without JavaScript.
pub fn button_with_dropdown(
    ctx: &Ctx,
    ghost: bool,
    main: MainButton,
    text: Markup,
    items: Vec<MenuItem>,
    extra: &str,
) -> Markup {
    let lang = ctx.lang();
    let (main_classes, side_classes) = if ghost {
        let c = "button-md text-white border bg-transparent border-gray-600 hover:border-gray-200 focus:border-gray-100 active:border-gray-100";
        (c.to_string(), c.to_string())
    } else {
        (
            "button-md text-white border bg-indigo-600/80 border-indigo-500 hover:bg-indigo-600 hover:border-indigo-500 active:bg-indigo-700 active:border-indigo-700 focus:ring-blue".to_string(),
            "button-md border bg-indigo-600/80 border-indigo-500 hover:bg-indigo-600 active:bg-indigo-600 focus:ring-blue".to_string(),
        )
    };
    let rounded = if items.is_empty() {
        "rounded-md"
    } else {
        "rounded-l-md"
    };
    let trigger = format!(
        "relative z-10 inline-flex h-full items-center px-4 py-2 text-sm font-medium leading-5 transition duration-150 ease-in-out hover:z-20 focus:z-20 focus:outline-none {main_classes} {rounded} {extra}"
    );
    let item_class = if ghost {
        "button-md flex w-full cursor-pointer items-center rounded px-4 py-2 text-sm leading-5 text-white focus:text-white focus:outline-none bg-transparent from-indigo-600 to-purple-600 hover:bg-gradient-to-br focus:border-gray-500"
    } else {
        "button-md flex w-full cursor-pointer items-center rounded px-4 py-2 text-sm leading-5 text-white focus:text-white focus:outline-none bg-indigo-600 hover:bg-indigo-500 focus:border-indigo-700"
    };
    let menu_class = if ghost {
        "absolute right-0 z-40 -mr-1 mt-2 w-56 origin-top-right rounded-md p-1 shadow-lg border border-gray-700 bg-gray-800/80 backdrop-blur"
    } else {
        "absolute right-0 z-40 -mr-1 mt-2 w-56 origin-top-right rounded-md p-1 shadow-lg bg-indigo-600"
    };
    let action_form = |action: &str, fields: &[(String, String)], class: &str, content: Markup| {
        html! {
            form method="post" action={ "/actions/" (action) } class="contents" data-async {
                (ctx.csrf_field())
                input type="hidden" name="back" value=(ctx.here());
                @for (k, v) in fields { input type="hidden" name=(k) value=(v); }
                button type="submit" class=(class) { (content) }
            }
        }
    };
    html! {
        div class="relative z-10 inline-flex" {
            @match &main {
                MainButton::Link { href, new_tab: true } => {
                    a href=(href) target="_blank" rel="noreferrer" class=(trigger) { (text) }
                }
                MainButton::Link { href, new_tab: false } => {
                    a href=(href) class=(trigger) { (text) }
                }
                MainButton::Action { action, fields } => {
                    (action_form(action, fields, &trigger, text.clone()))
                }
            }
            @if !items.is_empty() {
                details class="relative -ml-px block" data-menu {
                    summary class={ "relative z-10 inline-flex h-full cursor-pointer list-none items-center rounded-r-md px-2 py-2 text-sm font-medium leading-5 text-white transition duration-150 ease-in-out hover:z-20 focus:z-20 " (side_classes) }
                        aria-label=(tt!(lang, "rust.expand")) {
                        (icons::solid(solid::CHEVRON_DOWN, ""))
                    }
                    div class=(menu_class) {
                        div class="py-1" {
                            @for item in &items {
                                @match item {
                                    MenuItem::Link { href, new_tab, content } => {
                                        @if *new_tab {
                                            a href=(href) target="_blank" rel="noreferrer" class=(item_class) { (content) }
                                        } @else {
                                            a href=(href) class=(item_class) { (content) }
                                        }
                                    }
                                    MenuItem::Action { action, fields, content } => {
                                        (action_form(action, fields, item_class, content.clone()))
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

/// Tag
pub fn tag(content: Markup, icon: Option<Markup>) -> Markup {
    html! {
        div class="inline-flex cursor-pointer items-center rounded-full bg-gray-800 px-2 py-1 text-sm leading-snug text-gray-200 ring-1 ring-inset ring-gray-600 transition hover:bg-gray-700" {
            @if let Some(i) = icon { (i) } @else { (icons::line(outline::TAG, "mr-1 h-4 w-4")) }
            span { (content) }
        }
    }
}

/// One of the logos from Seerr's assets folder, as a picture. The link or
/// button around it gives the name.
pub fn logo(name: &str, class: &str) -> Markup {
    html! { img src={ "/assets/app/" (name) } alt="" class=(class) aria-hidden="true"; }
}

/// CachedImage for a whole TMDB address: through this server when the
/// settings keep pictures
pub fn cached_tmdb(ctx: &Ctx, url: &str) -> String {
    if ctx.app.settings.bool("/main/cacheImages") && !url.starts_with('/') {
        url.replacen("https://image.tmdb.org/", "/imageproxy/tmdb/", 1)
    } else {
        url.to_string()
    }
}

/// The name of the media server the settings choose
pub fn media_server_name(ctx: &Ctx) -> &'static str {
    match ctx.app.settings.media_server() {
        crate::settings::MediaServerType::Plex => "Plex",
        crate::settings::MediaServerType::Emby => "Emby",
        _ => "Jellyfin",
    }
}

/// ExternalLinkBlock
pub struct ExternalLinks<'a> {
    pub media_type: &'a str,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<&'a str>,
    pub rt_url: Option<&'a str>,
    pub media_url: Option<&'a str>,
}

pub fn external_links(ctx: &Ctx, l: ExternalLinks<'_>) -> Markup {
    let lang = ctx.lang();
    let link = "opacity-50 transition duration-300 hover:opacity-100";
    let server = media_server_name(ctx);
    let server_logo = match server {
        "Plex" => "services/plex.svg",
        "Emby" => "services/emby.svg",
        _ => "services/jellyfin.svg",
    };
    let person = l.media_type == "person";
    html! {
        div class="flex w-full items-center justify-center space-x-2 sm:space-x-5" {
            @if let Some(u) = l.media_url {
                a href=(u) class={ "w-12 " (link) } target="_blank" rel="noreferrer" aria-label=(server) { (logo(server_logo, "w-full")) }
            }
            @if let Some(id) = l.tmdb_id {
                a href={ "https://www.themoviedb.org/" (l.media_type) "/" (id) "?language=" (lang) } class={ "w-8 " (link) } target="_blank" rel="noreferrer" aria-label="TMDB" { (logo("services/tmdb.svg", "w-full")) }
            }
            @if let (Some(id), "tv") = (l.tvdb_id, l.media_type) {
                a href={ "http://www.thetvdb.com/?tab=series&id=" (id) } class={ "w-9 " (link) } target="_blank" rel="noreferrer" aria-label="TheTVDB" { (logo("services/tvdb.svg", "w-full")) }
            }
            @if let Some(imdb) = l.imdb_id.filter(|i| !i.is_empty()) {
                a href={ "https://www.imdb.com/" (if person { "name" } else { "title" }) "/" (imdb) } class={ "w-8 " (link) } target="_blank" rel="noreferrer" aria-label="IMDb" { (logo("services/imdb.svg", "w-full")) }
            }
            @if let Some(rt) = l.rt_url {
                a href=(rt) class={ "w-14 " (link) } target="_blank" rel="noreferrer" aria-label="Rotten Tomatoes" { (logo("services/rt.svg", "w-full")) }
            }
            @if let Some(imdb) = l.imdb_id.filter(|i| !i.is_empty() && !person) {
                a href={ "https://trakt.tv/" (if l.media_type == "movie" { "movies" } else { "shows" }) "/" (imdb) } class={ "w-8 " (link) } target="_blank" rel="noreferrer" aria-label="Trakt" { (logo("services/trakt.svg", "w-full")) }
                a href={ "https://api.simkl.com/redirect?to=Simkl&imdb=" (urlencoding::encode(imdb)) } aria-label="Simkl" class={ "w-8 " (link) } target="_blank" rel="noreferrer" { (logo("services/simkl.svg", "w-full")) }
            }
            @if let (Some(id), "movie") = (l.tmdb_id, l.media_type) {
                a href={ "https://letterboxd.com/tmdb/" (id) } class={ "w-8 " (link) } target="_blank" rel="noreferrer" aria-label="Letterboxd" { (logo("services/letterboxd.svg", "w-full")) }
            }
        }
    }
}

/// Seerr's error page, with the status it has
pub fn error_page(ctx: &Ctx, code: u16) -> Response {
    let lang = ctx.lang();
    let message = match code {
        404 => tt!(lang, "pages.pagenotfound"),
        500 => tt!(lang, "pages.internalservererror"),
        503 => tt!(lang, "pages.serviceunavailable"),
        _ => tt!(lang, "pages.somethingwentwrong"),
    };
    error_with(ctx, code, &message)
}

/// An error page for a title or item that could not be loaded: Seerr shows
/// "Something Went Wrong" with the code
pub fn error_with(ctx: &Ctx, code: u16, message: &str) -> Response {
    let lang = ctx.lang();
    let body = layout::page(
        ctx,
        message,
        html! {
            div class="error-message" {
                div class="text-4xl" {
                    (t!(lang, "pages.errormessagewithcode", statusCode = code as i64, error = message))
                }
                a href="/" class="mt-2 flex" {
                    (t!(lang, "pages.returnHome"))
                    (icons::line(outline::ARROW_RIGHT_CIRCLE, "ml-2 h-6 w-6"))
                }
            }
        },
    );
    let status = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, ctx.render(body)).into_response()
}

/// A button of a dialog page
pub struct DialogButton<'a> {
    pub text: String,
    pub look: Look,
    /// Sent as op=value when pressed; a link when None
    pub op: Option<&'a str>,
    pub href: Option<String>,
    pub disabled: bool,
}

/// Seerr's Modal, shown as a page of its own. The dialog is one form: its
/// buttons send it with the choice in "op", and Cancel goes back.
pub struct Dialog<'a> {
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub backdrop: Option<String>,
    pub action: String,
    pub body: Markup,
    pub ok: Option<DialogButton<'a>>,
    pub secondary: Option<DialogButton<'a>>,
    pub tertiary: Option<DialogButton<'a>>,
    pub cancel: Option<DialogButton<'a>>,
    pub multipart: bool,
}

fn dialog_button(b: &DialogButton<'_>, extra: &str) -> Markup {
    let class = button_class(b.look, Size::Md, extra);
    html! {
        @if let Some(op) = b.op {
            button type="submit" name="op" value=(op) class=(class) disabled[b.disabled] {
                span class="flex items-center" { (b.text) }
            }
        } @else if let Some(href) = &b.href {
            a href=(href) class=(class) { span class="flex items-center" { (b.text) } }
        }
    }
}

pub fn dialog(ctx: &Ctx, d: Dialog<'_>) -> Markup {
    let has_buttons =
        d.ok.is_some() || d.secondary.is_some() || d.tertiary.is_some() || d.cancel.is_some();
    html! {
        section class="relative mx-auto mt-6 w-full overflow-hidden bg-gray-800 px-4 pb-4 pt-4 text-left shadow-xl ring-1 ring-gray-700 sm:max-w-3xl sm:rounded-lg"
            aria-labelledby="dialog-title" {
            @if let Some(b) = &d.backdrop {
                div class="absolute left-0 right-0 top-0 z-0 h-64 max-h-full w-full" {
                    img src=(b) alt="" class="absolute inset-0 h-full w-full object-cover";
                    div class="absolute inset-0" style="background-image: linear-gradient(180deg, rgba(31, 41, 55, 0.75) 0%, rgba(31, 41, 55, 1) 100%)" {}
                }
            }
            form method="post" action=(d.action) enctype=[d.multipart.then_some("multipart/form-data")] {
                (ctx.csrf_field())
                div class="relative -mx-4 overflow-x-hidden px-4 pt-0.5 sm:flex sm:items-center" {
                    div class="mt-3 truncate text-center text-white sm:mt-0 sm:text-left" {
                        @if d.title.is_some() || d.subtitle.is_some() {
                            h1 id="dialog-title" class="flex flex-col space-y-1" {
                                @if let Some(t) = &d.title {
                                    span class="text-overseerr truncate pb-0.5 text-2xl font-bold leading-6" data-testid="modal-title" { (t) }
                                }
                                @if let Some(s) = &d.subtitle {
                                    span class="truncate text-lg font-semibold leading-6 text-gray-200" data-testid="modal-title" { (s) }
                                }
                            }
                        }
                    }
                }
                div class={ "relative mt-4 text-sm leading-5 text-gray-300 " (if has_buttons { "" } else { "mb-3" }) } {
                    (d.body)
                }
                @if has_buttons {
                    div class="relative mt-5 flex flex-row-reverse justify-center sm:mt-4 sm:justify-start" {
                        @if let Some(b) = &d.ok { (dialog_button(b, "ml-3")) }
                        @if let Some(b) = &d.secondary { (dialog_button(b, "ml-3")) }
                        @if let Some(b) = &d.tertiary { (dialog_button(b, "ml-3")) }
                        @if let Some(b) = &d.cancel { (dialog_button(b, "ml-3 sm:ml-0")) }
                    }
                }
            }
        }
    }
}

/// Alert
pub fn alert(kind: &str, title: Option<Markup>, body: Option<Markup>) -> Markup {
    let (wrap, title_class, text_class, icon) = match kind {
        "info" => (
            "border border-indigo-500 backdrop-blur bg-indigo-400/20",
            "text-gray-100",
            "text-gray-300",
            icons::solid(solid::INFORMATION_CIRCLE, "h-5 w-5"),
        ),
        "error" => (
            "bg-red-600",
            "text-red-100",
            "text-red-300",
            icons::solid(solid::X_CIRCLE, "h-5 w-5"),
        ),
        _ => (
            "border border-yellow-500 backdrop-blur bg-yellow-400/20",
            "text-yellow-100",
            "text-yellow-300",
            icons::solid(solid::EXCLAMATION_TRIANGLE, "h-5 w-5"),
        ),
    };
    html! {
        div class={ "mb-4 rounded-md p-4 " (wrap) } role=[(kind == "error").then_some("alert")] {
            div class="flex" {
                div class={ "flex-shrink-0 " (title_class) } { (icon) }
                div class="ml-3" {
                    @if let Some(t) = title { div class={ "text-sm font-medium " (title_class) } { (t) } }
                    @if let Some(b) = body { div class={ "mt-2 text-sm first:mt-0 " (text_class) } { (b) } }
                }
            }
        }
    }
}

/// A number the browser writes out in the page's language
pub fn number(value: f64, style: &str, fallback: &str) -> Markup {
    html! { data value=(value) data-num=(style) { (fallback) } }
}

/// A language or country name the browser writes out in the page's language
pub fn display_name(kind: &str, code: &str, fallback: &str) -> Markup {
    html! { span data-display=(kind) data-code=(code) { (fallback) } }
}

/// A page's address with some of its values changed (None removes one)
pub fn with_params(ctx: &Ctx, changes: &[(&str, Option<String>)]) -> String {
    let mut pairs: Vec<(String, String)> = super::form_urlencoded_pairs(&ctx.query)
        .into_iter()
        .filter(|(k, _)| !changes.iter().any(|(c, _)| c == k))
        .collect();
    for (k, v) in changes {
        if let Some(v) = v {
            pairs.push((k.to_string(), v.clone()));
        }
    }
    if pairs.is_empty() {
        return ctx.path.clone();
    }
    let q: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect();
    format!("{}?{}", ctx.path, q.join("&"))
}

/// The page number and page size a list page was asked for
pub fn paging(ctx: &Ctx, default_size: i64) -> (i64, i64) {
    let page = ctx
        .query_param("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(1);
    let size = ctx
        .query_param("size")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|s| [5, 10, 25, 50, 100].contains(s))
        .unwrap_or(default_size);
    (page, size)
}

/// The navigation under Seerr's lists: how many are shown, how many a page,
/// and the previous and next pages
pub fn pagination(ctx: &Ctx, page: i64, size: i64, shown: usize, total: i64, pages: i64) -> Markup {
    let lang = ctx.lang();
    let index = page - 1;
    let from = index * size + 1;
    let to = if (shown as i64) < size {
        index * size + shown as i64
    } else {
        (index + 1) * size
    };
    let span = maud::PreEscaped("<span class=\"font-medium\">".to_string());
    let page_size_select = html! {
        form method="get" action=(ctx.path) class="inline" {
            @for (k, v) in super::form_urlencoded_pairs(&ctx.query).iter().filter(|(k, _)| k != "size" && k != "page") {
                input type="hidden" name=(k) value=(v);
            }
            select id="pageSize" name="size" aria-label=(tt!(lang, "i18n.resultsperpagelabel")) class="short inline" data-autosubmit {
                @for n in [5, 10, 25, 50, 100] { option value=(n) selected[n == size] { (n) } }
            }
            noscript { button type="submit" class=(button_class(Look::Default, Size::Sm, "ml-1")) { (t!(lang, "i18n.filter")) } }
        }
    };
    let prev = (index > 0).then(|| with_params(ctx, &[("page", Some((page - 1).to_string()))]));
    let next =
        (pages > index + 1).then(|| with_params(ctx, &[("page", Some((page + 1).to_string()))]));
    let nav_button = |href: Option<String>, content: Markup| {
        html! {
            @match href {
                Some(h) => a href=(h) class=(button_class(Look::Default, Size::Md, "")) { span class="flex items-center" { (content) } },
                None => span class=(button_class(Look::Default, Size::Md, "pointer-events-none opacity-50")) aria-disabled="true" { span class="flex items-center" { (content) } },
            }
        }
    };
    html! {
        div class="actions" {
            nav class="mb-3 flex flex-col items-center space-y-3 sm:flex-row sm:space-y-0" aria-label="Pagination" {
                div class="hidden lg:flex lg:flex-1" {
                    p class="text-sm" {
                        @if shown > 0 {
                            (crate::i18n::html(lang, "i18n.showingresults", &[("from", from.into()), ("to", to.into()), ("total", total.into()), ("strong", span.into())]))
                        }
                    }
                }
                div class="flex justify-center sm:flex-1 sm:justify-start lg:justify-center" {
                    span class="-mt-3 items-center truncate text-sm sm:mt-0" {
                        (t!(lang, "i18n.resultsperpage", pageSize = page_size_select))
                    }
                }
                div class="flex flex-auto justify-center space-x-2 sm:flex-1 sm:justify-end" {
                    (nav_button(prev, html! { (icons::solid(solid::CHEVRON_LEFT, "")) span { (t!(lang, "i18n.previous")) } }))
                    (nav_button(next, html! { span { (t!(lang, "i18n.next")) } (icons::solid(solid::CHEVRON_RIGHT, "")) }))
                }
            }
        }
    }
}

/// The select beside an icon that Seerr's list pages filter and sort with
pub fn list_select(
    ctx: &Ctx,
    name: &str,
    label: &str,
    icon: Markup,
    options: &[(&str, String)],
    current: &str,
) -> Markup {
    let lang = ctx.lang();
    html! {
        form method="get" action=(ctx.path) class="mb-2 flex flex-grow sm:mb-0 sm:mr-2 lg:flex-grow-0" {
            @for (k, v) in super::form_urlencoded_pairs(&ctx.query).iter().filter(|(k, _)| k != name && k != "page") {
                input type="hidden" name=(k) value=(v);
            }
            span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-sm text-gray-100" { (icon) }
            select id=(name) name=(name) aria-label=(label) class="rounded-r-only" data-autosubmit {
                @for (value, text) in options { option value=(value) selected[*value == current] { (text) } }
            }
            noscript { button type="submit" class=(button_class(Look::Default, Size::Md, "ml-2")) { (t!(lang, "i18n.filter")) } }
        }
    }
}

/// One of the links of SettingsTabs
pub struct Tab {
    pub text: String,
    pub route: String,
    /// Whether this page belongs to the tab (Seerr's regex)
    pub active: bool,
    pub hidden: bool,
    /// Who sees it in the list (the buttons show every tab, as Seerr's do)
    pub allowed: bool,
    pub content: Option<Markup>,
}

/// SettingsTabs: a list to pick from on small screens, links on larger ones
pub fn settings_tabs(ctx: &Ctx, button: bool, label: Option<&str>, tabs: &[Tab]) -> Markup {
    let lang = ctx.lang();
    let name = label
        .map(str::to_string)
        .unwrap_or_else(|| tt!(lang, "components.Common.SettingsTabs.sections"));
    let (link, active, inactive) = if button {
        (
            "px-3 py-2 text-sm font-medium transition duration-300 rounded-md whitespace-nowrap mx-2 my-1",
            "bg-indigo-700 text-white",
            "bg-gray-800 text-white hover:bg-gray-700 focus:bg-gray-700",
        )
    } else {
        (
            "px-1 py-4 ml-8 text-sm font-medium leading-5 transition duration-300 border-b-2 border-transparent whitespace-nowrap first:ml-0",
            "text-indigo-400 border-indigo-500",
            "text-gray-400 border-transparent hover:text-gray-300 hover:border-gray-400 focus:text-gray-300 focus:border-gray-400",
        )
    };
    let id = format!("tabs-{}", name.len());
    let tab_link = |t: &Tab| {
        html! {
            @if !t.hidden {
                a href=(t.route) class={ (link) " " (if t.active { active } else { inactive }) } aria-current=[t.active.then_some("page")] {
                    @if let Some(c) = &t.content { (c) } @else { (t.text) }
                }
            }
        }
    };
    html! {
        div class="sm:hidden" {
            form method="get" action="/go" class="flex gap-2" {
                label for=(id) class="sr-only" { (name) }
                select id=(id) name="to" data-navigate {
                    @for t in tabs.iter().filter(|t| !t.hidden && t.allowed) {
                        option value=(t.route) selected[t.active] { (t.text) }
                    }
                }
                noscript { button type="submit" class=(button_class(Look::Default, Size::Md, "")) { (t!(lang, "rust.go")) } }
            }
        }
        @if button {
            div class="hidden sm:block" {
                nav class="-mx-2 -my-1 flex flex-wrap" aria-label=(name) {
                    @for t in tabs { (tab_link(t)) }
                }
            }
        } @else {
            div class="hide-scrollbar hidden overflow-x-scroll border-b border-gray-600 sm:block" {
                nav class="flex" aria-label=(name) data-testid="settings-nav-desktop" {
                    @for t in tabs.iter().filter(|t| t.allowed) { (tab_link(t)) }
                }
            }
        }
    }
}
