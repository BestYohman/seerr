//! The audiobook pages of this fork: search (BookSearch), a book's own page
//! (BookDetails), book requests (BookRequestList), and the books shown at
//! the top of search results (BookMatches).

use axum::extract::Path;
use axum::response::Response;
use futures::future::join_all;
use maud::{Markup, html};
use serde_json::Value;

use super::badges::{self, BadgeKind};
use super::widgets::{self, Look, Size};
use super::{Ctx, layout};
use crate::icons::{self, outline, solid};
use crate::permissions::{Check, Permission as P};
use crate::{t, tt};

const UNKNOWN: i64 = 1;
const PENDING: i64 = 2;
const PROCESSING: i64 = 3;
const AVAILABLE: i64 = 5;
const DELETED: i64 = 7;

pub fn enabled(ctx: &Ctx) -> bool {
    ctx.app.settings.bool("/books/listenarr/enabled")
}

/// Names as Intl.ListFormat joins them; the script redoes it in the page's
/// language
fn names(list: &Value) -> Markup {
    let items: Vec<String> = list
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let text = match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        2 => format!("{} and {}", items[0], items[1]),
        n => format!("{}, and {}", items[..n - 1].join(", "), items[n - 1]),
    };
    html! { span data-list=(serde_json::to_string(&items).unwrap_or_default()) { (text) } }
}

fn has_names(list: &Value) -> bool {
    list.as_array().is_some_and(|a| !a.is_empty())
}

/// How long a book runs ("10 hours 5 minutes")
fn length(lang: &str, minutes: i64) -> String {
    tt!(
        lang,
        "components.Books.length",
        hours = minutes / 60,
        minutes = minutes % 60
    )
    .trim()
    .to_string()
}

fn series_text(lang: &str, s: &Value) -> String {
    let name = s["name"].as_str().unwrap_or("");
    match &s["position"] {
        Value::String(p) if !p.is_empty() => tt!(
            lang,
            "components.Books.seriesposition",
            series = name,
            position = p.as_str()
        ),
        Value::Number(n) => tt!(
            lang,
            "components.Books.seriesposition",
            series = name,
            position = n.to_string()
        ),
        _ => name.to_string(),
    }
}

/// A book's state in words, if it has one
fn status_text(lang: &str, book: &Value) -> Option<String> {
    if book["similarCopyOnly"] == true {
        return Some(tt!(lang, "components.Books.similar"));
    }
    match book["status"].as_i64() {
        Some(AVAILABLE) => Some(tt!(lang, "components.Books.available")),
        Some(PROCESSING) => Some(if book["download"].is_object() {
            tt!(
                lang,
                "components.Books.downloading",
                progress = book["download"]["progress"].as_i64().unwrap_or(0)
            )
        } else {
            tt!(lang, "components.Books.processing")
        }),
        Some(PENDING) => Some(tt!(lang, "components.Books.requested")),
        _ => None,
    }
}

fn status_badge(lang: &str, book: &Value) -> Markup {
    let Some(text) = status_text(lang, book) else {
        return html! {};
    };
    let kind = match book["status"].as_i64() {
        Some(AVAILABLE) => BadgeKind::Success,
        Some(PENDING) => BadgeKind::Warning,
        _ => BadgeKind::Primary,
    };
    badges::badge(kind, None, "", html! { (text) })
}

/// BookCover: only decoration, the title is always next to it
fn cover(src: Option<&str>, class: &str) -> Markup {
    html! {
        div class={ "flex aspect-square flex-shrink-0 items-center justify-center overflow-hidden rounded-md bg-gray-700 text-gray-400 " (class) } data-cover {
            @if let Some(src) = src.filter(|s| !s.is_empty()) {
                img src=(src) alt="" loading="lazy" class="h-full w-full object-cover";
                span class="hidden h-1/2 w-1/2" data-cover-fallback { (icons::line(outline::BOOK_OPEN, "h-full w-full")) }
            } @else {
                (icons::line(outline::BOOK_OPEN, "h-1/2 w-1/2"))
            }
        }
    }
}

/// BookRequestButton: nothing at all for people who cannot request this book
fn request_button(ctx: &Ctx, book: &Value, back: &str) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Books.BookRequestButton";
    let allowed = ctx.viewer.user.as_ref().is_some_and(|u| {
        crate::permissions::has(&[P::Request, P::RequestBook], u.permissions, Check::Or)
    });
    let status = book["status"].as_i64().unwrap_or(UNKNOWN);
    let similar = book["similarCopyOnly"] == true;
    if !allowed || !(similar || status == UNKNOWN || status == DELETED) {
        return html! {};
    }
    let asin = book["asin"].as_str().unwrap_or("");
    let title = book["title"].as_str().unwrap_or("");
    let label = t!(lang, &format!("{scope}.request"), title = title);
    let fields = html! {
        (ctx.csrf_field())
        input type="hidden" name="asin" value=(asin);
        input type="hidden" name="title" value=(title);
        input type="hidden" name="back" value=(back);
    };
    html! {
        @if similar {
            details class="inline-block" {
                summary class=(widgets::button_class(Look::Primary, Size::Md, "list-none cursor-pointer")) data-focus-key={ "book-" (asin) } {
                    span class="flex items-center" { (icons::solid(solid::ARROW_DOWN_TRAY, "")) span { (label) } }
                }
                div class="fixed inset-0 z-50 flex items-center justify-center bg-gray-800/70 p-4" {
                    form method="post" action="/actions/book-request" data-async="1" role="dialog" aria-modal="true" aria-labelledby={ "already-" (asin) }
                        class="relative w-full max-w-xl rounded-lg bg-gray-700 p-6 text-left shadow-xl ring-1 ring-gray-700" {
                        (fields)
                        input type="hidden" name="anotherRecording" value="true";
                        h2 id={ "already-" (asin) } class="mb-4 text-xl font-bold text-white" { (t!(lang, &format!("{scope}.alreadytitle"))) }
                        p class="text-sm text-gray-300" {
                            (t!(lang, &format!("{scope}.alreadytext"), title = title, authors = names(&book["authors"])))
                        }
                        div class="mt-5 flex flex-row-reverse justify-center gap-3 sm:justify-start" {
                            button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) { (t!(lang, &format!("{scope}.requestanyway"))) }
                            button type="button" class=(widgets::button_class(Look::Default, Size::Md, "")) data-close-details { (t!(lang, "i18n.cancel")) }
                        }
                    }
                }
            }
        } @else {
            form method="post" action="/actions/book-request" data-async="1" class="inline" {
                (fields)
                button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) data-focus-key={ "book-" (asin) } {
                    span class="flex items-center" { (icons::solid(solid::ARROW_DOWN_TRAY, "")) span { (label) } }
                }
            }
        }
    }
}

/// BookItem
fn book_item(
    ctx: &Ctx,
    book: &Value,
    heading: &str,
    series_asin: Option<&str>,
    back: &str,
) -> Markup {
    let lang = ctx.lang();
    let asin = book["asin"].as_str().unwrap_or("");
    let series_list = book["series"].as_array().cloned().unwrap_or_default();
    let series = series_list
        .iter()
        .find(|s| series_asin.is_some() && s["asin"].as_str() == series_asin)
        .or_else(|| series_list.first());
    let language = book["language"].as_str().unwrap_or("");
    let mut details: Vec<String> = Vec::new();
    if let Some(s) = series {
        details.push(series_text(lang, s));
    }
    if let Some(m) = book["runtimeMinutes"].as_i64().filter(|m| *m > 0) {
        details.push(length(lang, m));
    }
    if let Some(y) = book["releaseDate"].as_str().and_then(|d| d.get(..4)) {
        details.push(y.to_string());
    }
    if !language.is_empty() && language.to_lowercase() != "english" {
        let mut c = language.chars();
        details.push(
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default(),
        );
    }
    if book["abridged"] == true {
        details.push(tt!(lang, "components.Books.abridged"));
    }
    let title = book["title"].as_str().unwrap_or("");
    let link = html! { a href={ "/book/" (asin) } class="hover:underline" data-focus-key={ "book-" (asin) } { (title) } };
    html! {
        div class="flex h-full gap-4 rounded-xl bg-gray-800 p-3 text-sm text-gray-300 shadow-md ring-1 ring-gray-700" {
            (cover(book["imageUrl"].as_str(), "w-20 self-start sm:w-28"))
            div class="flex min-w-0 flex-1 flex-col items-start gap-1" {
                @if heading == "h2" {
                    h2 class="text-base font-bold leading-tight text-white sm:text-lg" { (link) }
                } @else {
                    h3 class="text-base font-bold leading-tight text-white sm:text-lg" { (link) }
                }
                @if let Some(sub) = book["subtitle"].as_str().filter(|s| !s.is_empty()) { p class="text-gray-400" { (sub) } }
                @if has_names(&book["authors"]) { p { (t!(lang, "components.Books.by", names = names(&book["authors"]))) } }
                @if has_names(&book["narrators"]) { p { (t!(lang, "components.Books.narratedby", names = names(&book["narrators"]))) } }
                @if !details.is_empty() { p class="text-gray-400" { (details.join(", ")) } }
                div class="mt-auto flex flex-wrap items-center gap-2 pt-1" {
                    (status_badge(lang, book))
                    (request_button(ctx, book, back))
                }
            }
        }
    }
}

/// BookList
fn book_list(ctx: &Ctx, books: &[Value], heading: &str, series_asin: Option<&str>) -> Markup {
    let back = ctx.here();
    html! {
        ul role="list" class="grid gap-4 lg:grid-cols-2 2xl:grid-cols-3" {
            @for book in books { li { (book_item(ctx, book, heading, series_asin, &back)) } }
        }
    }
}

/// BookMatches: the first few books, at the top of search results
pub async fn matches(ctx: &Ctx, query: &str) -> Markup {
    let query = query.trim();
    if !enabled(ctx) || query.is_empty() {
        return html! {};
    }
    let lang = ctx.lang();
    let scope = "components.Books.BookMatches";
    let Some(data) = ctx
        .get(&format!(
            "/book/search?query={}",
            urlencoding::encode(query)
        ))
        .await
    else {
        return html! {};
    };
    let results = data["results"].as_array().cloned().unwrap_or_default();
    if results.is_empty() {
        return html! {};
    }
    let count = results.len() as i64;
    let shown: Vec<Value> = results.into_iter().take(3).collect();
    html! {
        section class="mb-8" aria-labelledby="book-matches" {
            h2 id="book-matches" class="slider-title mb-4" { (t!(lang, &format!("{scope}.books"))) }
            p class="sr-only" role="status" { (t!(lang, &format!("{scope}.found"), count = count)) }
            (book_list(ctx, &shown, "h3", None))
            @if count > 3 {
                p class="mt-4" {
                    a href={ "/books?q=" (urlencoding::encode(query)) } class="inline-flex items-center font-medium text-indigo-400 hover:underline" {
                        (t!(lang, &format!("{scope}.seeall"), count = count))
                        (icons::solid(solid::ARROW_RIGHT_CIRCLE, "ml-2 h-5 w-5"))
                    }
                }
            }
        }
        h2 class="slider-title mb-4" { (t!(lang, &format!("{scope}.moviesandseries"))) }
    }
}

/// /books: search, or the books you requested
pub async fn search(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Books.BookSearch";
    let query = ctx.query_param("q").unwrap_or_default().trim().to_string();
    let quota = ctx.get("/book/quota").await.unwrap_or(Value::Null);
    let results = if query.is_empty() {
        None
    } else {
        Some(
            ctx.api(
                "GET",
                &format!("/book/search?query={}", urlencoding::encode(&query)),
                None,
            )
            .await,
        )
    };
    let books_word = tt!(lang, "components.Books.books");
    let title = if query.is_empty() {
        books_word.clone()
    } else {
        format!("{query} - {books_word}")
    };
    let content = html! {
        div class="mb-5 mt-1" { (layout::header(&html! { (books_word) }, None)) }
        form method="get" action="/books" role="search" aria-label=(tt!(lang, &format!("{scope}.searchbooks"))) class="mb-6 max-w-2xl" {
            label for="book_search" { (t!(lang, &format!("{scope}.searchlabel"))) }
            div class="flex gap-2" {
                input id="book_search" name="q" type="text" inputmode="search" enterkeyhint="search" autocomplete="off" autocorrect="off" spellcheck="false" value=(query);
                button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) {
                    span class="flex items-center" { (icons::solid(solid::MAGNIFYING_GLASS, "")) span { (t!(lang, &format!("{scope}.search"))) } }
                }
            }
            @if quota["limit"].as_i64().is_some_and(|l| l != 0) {
                p class="mt-2 text-sm text-gray-400" {
                    (crate::i18n::html(lang, &format!("{scope}.quota"), &[
                        ("remaining", quota["remaining"].as_i64().unwrap_or(0).into()),
                        ("limit", quota["limit"].as_i64().unwrap_or(0).into()),
                        ("days", quota["days"].as_i64().unwrap_or(0).into()),
                    ]))
                }
            }
        }
        @match &results {
            None => (my_requests(&ctx).await),
            Some((code, data)) if !(200..300).contains(code) || !data["results"].is_array() => {
                (widgets::alert("error", Some(html! { (data["message"].as_str().map(str::to_string).unwrap_or_else(|| tt!(lang, "components.Books.listenarrdown"))) }), None))
            }
            Some((_, data)) => {
                @let list = data["results"].as_array().cloned().unwrap_or_default();
                section aria-labelledby="book-results" {
                    h2 id="book-results" class="slider-title mb-4" {
                        (t!(lang, &format!("{scope}.results"), count = list.len() as i64, query = query.as_str()))
                    }
                    p class="sr-only" role="status" { (t!(lang, &format!("{scope}.results"), count = list.len() as i64, query = query.as_str())) }
                    @if data["audiobookshelfUnavailable"] == true {
                        (widgets::alert("warning", Some(t!(lang, "components.Books.audiobookshelfdown")), None))
                    }
                    @if list.is_empty() {
                        p class="text-gray-400" { (t!(lang, &format!("{scope}.noresultstip"))) }
                    } @else {
                        (book_list(&ctx, &list, "h3", None))
                    }
                }
            }
        }
    };
    ctx.render(layout::page(&ctx, &title, content))
}

/// MyBookRequests
async fn my_requests(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Books.MyBookRequests";
    let Some(data) = ctx.get("/book/request?take=12&mine=true").await else {
        return html! {};
    };
    let mut books: Vec<Value> = Vec::new();
    for request in data["results"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[])
    {
        let book = &request["book"];
        if !books.iter().any(|b| b["asin"] == book["asin"]) {
            books.push(book.clone());
        }
    }
    html! {
        section aria-labelledby="my-book-requests" {
            h2 id="my-book-requests" class="slider-title mb-4" { (t!(lang, &format!("{scope}.myrequests"))) }
            @if books.is_empty() {
                p class="text-gray-400" { (t!(lang, &format!("{scope}.norequests"))) }
            } @else {
                (book_list(ctx, &books, "h3", None))
            }
            @if data["pageInfo"]["results"].as_i64().unwrap_or(0) > 12 {
                p class="mt-4" { a href="/requests/books" class="text-indigo-400 hover:underline" { (t!(lang, &format!("{scope}.seeall"))) } }
            }
        }
    }
}

/// /book/{asin}
pub async fn details(ctx: Ctx, Path(asin): Path<String>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Books.BookDetails";
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let (code, book) = ctx
        .api(
            "GET",
            &format!("/book/{}", urlencoding::encode(&asin)),
            None,
        )
        .await;
    if !(200..300).contains(&code) {
        return widgets::error_page(&ctx, code);
    }
    let series_list = book["series"].as_array().cloned().unwrap_or_default();
    let series_books = join_all(
        series_list
            .iter()
            .filter_map(|s| s["asin"].as_str().map(|a| (a.to_string(), s.clone())))
            .map(|(series_asin, s)| {
                let ctx = &ctx;
                async move {
                    let list = ctx
                        .fetch(format!(
                            "/book/series/{}",
                            urlencoding::encode(&series_asin)
                        ))
                        .await
                        .and_then(|v| v["results"].as_array().cloned())
                        .unwrap_or_default();
                    (series_asin, s, list)
                }
            }),
    )
    .await;
    let language = book["language"].as_str().unwrap_or("");
    let capital = |s: &str| {
        let mut c = s.chars();
        c.next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or_default()
    };
    let release = book["releaseDate"].as_str().unwrap_or("");
    let facts: Vec<(Markup, Markup)> = [
        (
            m("author"),
            if has_names(&book["authors"]) {
                Some(names(&book["authors"]))
            } else {
                None
            },
        ),
        (
            m("narrator"),
            if has_names(&book["narrators"]) {
                Some(names(&book["narrators"]))
            } else {
                None
            },
        ),
        (
            m("series"),
            Some(
                series_list
                    .iter()
                    .map(|s| series_text(lang, s))
                    .collect::<Vec<_>>()
                    .join(", "),
            )
            .filter(|s| !s.is_empty())
            .map(|s| html! { (s) }),
        ),
        (
            m("length"),
            book["runtimeMinutes"]
                .as_i64()
                .filter(|m| *m > 0)
                .map(|mins| html! { (length(lang, mins)) }),
        ),
        (
            m("released"),
            if release.len() == 10 {
                Some(badges::time(&format!("{release}T12:00:00"), "date"))
            } else if !release.is_empty() {
                Some(html! { (release) })
            } else {
                None
            },
        ),
        (
            m("language"),
            (!language.is_empty()).then(|| html! { (capital(language)) }),
        ),
        (
            m("version"),
            (book["abridged"] == true).then(|| t!(lang, "components.Books.abridged")),
        ),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| (k, v)))
    .collect();
    let description = book["description"]
        .as_str()
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| tt!(lang, &format!("{scope}.nodescription")));
    let paragraphs: Vec<String> = regex::Regex::new(r"\n{2,}")
        .expect("pattern")
        .split(&description)
        .map(str::to_string)
        .collect();
    let requests = book["requests"].as_array().cloned().unwrap_or_default();
    let here = ctx.here();
    let title = book["title"].as_str().unwrap_or("").to_string();
    let content = html! {
        div class="mt-6 flex flex-col gap-6 text-white sm:flex-row" data-refresh=[book["download"].is_object().then_some("30000")] id="book-top" {
            (cover(book["imageUrl"].as_str(), "w-40 self-center shadow-lg sm:w-56 sm:self-start"))
            div class="min-w-0 flex-1" {
                h1 class="text-2xl font-bold xl:text-4xl" { (title) }
                @if let Some(sub) = book["subtitle"].as_str().filter(|s| !s.is_empty()) { p class="mt-1 text-lg text-gray-300" { (sub) } }
                p class="mt-1 text-gray-300" { (t!(lang, "components.Books.by", names = names(&book["authors"]))) }
                div class="mt-4 flex flex-wrap items-center gap-2" {
                    (status_badge(lang, &book))
                    (request_button(&ctx, &book, &here))
                    @if let Some(url) = book["audiobookshelfUrl"].as_str().filter(|u| !u.is_empty()) {
                        (widgets::external_button(url, Look::Primary, Size::Md, "", html! { (icons::solid(solid::PLAY, "")) span { (m("openinaudiobookshelf")) } }))
                    }
                    @if let Some(url) = book["listenarrUrl"].as_str().filter(|u| !u.is_empty()) {
                        (widgets::external_button(url, Look::Default, Size::Md, "", html! { span { (m("openinlistenarr")) } }))
                    }
                }
                @if book["audiobookshelfUnavailable"] == true {
                    div class="mt-4" { (widgets::alert("warning", Some(t!(lang, "components.Books.audiobookshelfdown")), None)) }
                }
                dl class="mt-6 grid gap-x-6 gap-y-2 text-sm sm:grid-cols-[max-content_1fr]" {
                    @for (name, value) in &facts {
                        div class="contents" {
                            dt class="font-bold text-gray-300" { (name) }
                            dd class="mb-2 text-gray-400 sm:mb-0" { (value) }
                        }
                    }
                }
            }
        }
        section class="mt-8 text-white" aria-labelledby="about-book" {
            h2 id="about-book" class="slider-title mb-2" { (m("about")) }
            div class="max-w-4xl space-y-3 text-gray-300" {
                @for p in &paragraphs { p class="whitespace-pre-line" { (p) } }
            }
        }
        @if !requests.is_empty() {
            section class="mt-8" aria-labelledby="book-requests" {
                h2 id="book-requests" class="slider-title mb-4" { (m("requests")) }
                ul role="list" class="space-y-4" {
                    @for r in &requests {
                        li { (request_item(&ctx, &with_book(r, &book), true)) }
                    }
                }
            }
        }
        @for (series_asin, s, list) in &series_books {
            @let others: Vec<Value> = list.iter().filter(|b| b["asin"].as_str() != Some(asin.as_str())).cloned().collect();
            @if !others.is_empty() {
                section class="mt-8" aria-labelledby={ "series-" (series_asin) } {
                    h2 id={ "series-" (series_asin) } class="slider-title mb-4" { (t!(lang, &format!("{scope}.moreinseries"), series = s["name"].as_str().unwrap_or(""))) }
                    (book_list(&ctx, &others, "h3", Some(series_asin)))
                }
            }
        }
        p class="mt-8" { a href="/books" class="text-indigo-400 hover:underline" { (t!(lang, "components.Books.books")) } }
    };
    ctx.render(layout::page(&ctx, &title, content))
}

/// A request with its book, as the book's own page knows it
fn with_book(request: &Value, book: &Value) -> Value {
    let mut r = request.clone();
    if r["book"].is_null() {
        r["book"] = book.clone();
    }
    r
}

/// BookRequestItem
fn request_item(ctx: &Ctx, request: &Value, hide_book: bool) -> Markup {
    let lang = ctx.lang();
    let scope = "components.Books.BookRequestItem";
    let book = &request["book"];
    let title = book["title"].as_str().unwrap_or("");
    let status = request["status"].as_i64().unwrap_or(0);
    let pending = status == 1;
    let me = ctx.viewer.user.as_ref();
    let can_manage = me
        .is_some_and(|u| crate::permissions::has(&[P::ManageRequests], u.permissions, Check::And));
    let can_delete = can_manage
        || (pending && me.is_some_and(|u| request["requestedBy"]["id"].as_i64() == Some(u.id)));
    let (kind, text) = match status {
        3 => (BadgeKind::Danger, tt!(lang, "i18n.declined")),
        4 => (BadgeKind::Danger, tt!(lang, "i18n.failed")),
        5 if book["status"].as_i64() == Some(AVAILABLE) => {
            (BadgeKind::Success, tt!(lang, "components.Books.available"))
        }
        5 => (BadgeKind::Default, tt!(lang, &format!("{scope}.gone"))),
        1 => (BadgeKind::Warning, tt!(lang, "components.Books.requested")),
        _ => (
            BadgeKind::Primary,
            if book["download"].is_object() {
                status_text(lang, book).unwrap_or_default()
            } else {
                tt!(lang, "components.Books.processing")
            },
        ),
    };
    let id = request["id"].as_i64().unwrap_or(0);
    let back = ctx.here();
    let form = |action: &str, look: Look, icon: &str, label: Markup| {
        html! {
            form method="post" action={ "/actions/" (action) } data-async="1" class="inline" {
                (ctx.csrf_field())
                input type="hidden" name="id" value=(id);
                input type="hidden" name="title" value=(title);
                input type="hidden" name="back" value=(back);
                button type="submit" class=(widgets::button_class(look, Size::Md, "")) {
                    span class="flex items-center" { (icons::solid(icon, "")) span { (label) } }
                }
            }
        }
    };
    let date = request["createdAt"].as_str().unwrap_or("");
    html! {
        div tabindex="-1" class="flex flex-col gap-4 rounded-xl bg-gray-800 p-3 text-sm text-gray-300 shadow-md ring-1 ring-gray-700 md:flex-row md:items-center" {
            div class="flex min-w-0 flex-1 gap-4" {
                @if !hide_book { (cover(book["imageUrl"].as_str(), "w-20 self-start")) }
                div class="flex min-w-0 flex-col items-start gap-1" {
                    @if !hide_book {
                        h2 class="text-base font-bold leading-tight text-white sm:text-lg" {
                            a href={ "/book/" (book["asin"].as_str().unwrap_or("")) } class="hover:underline" { (title) }
                        }
                        p { (t!(lang, "components.Books.by", names = names(&book["authors"]))) }
                    }
                    (badges::badge(kind, None, "", html! { (text) }))
                    p class="text-gray-400" {
                        (t!(lang, &format!("{scope}.requestedby"), user = request["requestedBy"]["displayName"].as_str().unwrap_or(""), date = badges::time(date, "date")))
                        @if !request["modifiedBy"].is_null() && !pending {
                            ". "
                            (t!(lang, &format!("{scope}.{}", if status == 3 { "declinedby" } else { "approvedby" }), user = request["modifiedBy"]["displayName"].as_str().unwrap_or("")))
                        }
                    }
                    @if let Some(reason) = request["failureReason"].as_str().filter(|r| !r.is_empty()) {
                        p class="text-red-300" { (t!(lang, &format!("{scope}.reason"), reason = reason)) }
                    }
                }
            }
            div class="flex flex-wrap gap-2 md:justify-end" {
                @if can_manage && pending {
                    (form("book-approve", Look::Success, solid::CHECK, t!(lang, &format!("{scope}.approve"), title = title)))
                    (form("book-decline", Look::Danger, solid::X_MARK, t!(lang, &format!("{scope}.decline"), title = title)))
                }
                @if can_manage && (status == 4 || status == 2) {
                    (form("book-send-again", Look::Primary, solid::ARROW_PATH, t!(lang, &format!("{scope}.sendagain"), title = title)))
                }
                @if can_delete {
                    (super::manage::confirm_button(ctx, "book-delete", &[("id", id.to_string()), ("title", title.to_string())], &back, html! {
                        (icons::solid(solid::TRASH, ""))
                        span { (t!(lang, &format!("{scope}.{}", if can_manage { "deleterequest" } else { "cancelrequest" }), title = title)) }
                    }, ""))
                }
            }
        }
    }
}

const FILTERS: [&str; 6] = [
    "all",
    "pending",
    "processing",
    "available",
    "failed",
    "declined",
];

/// /requests/books
pub async fn requests(ctx: Ctx) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Books.BookRequestList";
    let filter = ctx
        .query_param("filter")
        .filter(|f| FILTERS.contains(&f.as_str()))
        .unwrap_or_else(|| "all".into());
    let page = ctx
        .query_param("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(1);
    let data = ctx
        .get(&format!(
            "/book/request?take=10&skip={}&filter={filter}",
            (page - 1) * 10
        ))
        .await
        .unwrap_or(Value::Null);
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let pages = data["pageInfo"]["pages"].as_i64().unwrap_or(0);
    let mut summary = tt!(
        lang,
        &format!("{scope}.count"),
        count = data["pageInfo"]["results"].as_i64().unwrap_or(0)
    );
    if pages > 1 {
        summary = format!(
            "{summary}, {}",
            tt!(lang, &format!("{scope}.page"), page = page, pages = pages)
        );
    }
    let downloading = results.iter().any(|r| r["book"]["download"].is_object());
    let link = |p: i64| {
        let mut q = format!("/requests/books?filter={filter}");
        if p > 1 {
            q.push_str(&format!("&page={p}"));
        }
        q
    };
    let content = html! {
        div class="mb-4 flex flex-col justify-between gap-2 sm:flex-row sm:items-end" {
            (layout::header(&html! { (t!(lang, &format!("{scope}.bookrequests"))) }, None))
            form method="get" action="/requests/books" class="sm:w-64" {
                label for="book-filter" { (t!(lang, &format!("{scope}.show"))) }
                select id="book-filter" name="filter" data-submit-on-change {
                    option value="all" selected[filter == "all"] { (t!(lang, "i18n.all")) }
                    option value="pending" selected[filter == "pending"] { (t!(lang, &format!("{scope}.waiting"))) }
                    option value="processing" selected[filter == "processing"] { (t!(lang, "i18n.processing")) }
                    option value="available" selected[filter == "available"] { (t!(lang, "i18n.available")) }
                    option value="failed" selected[filter == "failed"] { (t!(lang, "i18n.failed")) }
                    option value="declined" selected[filter == "declined"] { (t!(lang, "i18n.declined")) }
                }
                noscript { button type="submit" class=(widgets::button_class(Look::Default, Size::Sm, "mt-2")) { (t!(lang, "rust.go")) } }
            }
        }
        (super::requests::tabs(&ctx))
        div id="book-request-list" data-auto-refresh=[downloading.then_some("30000")] {
            p class="mb-4 text-sm text-gray-400" role="status" { (summary) }
            ul role="list" class="space-y-4" {
                @for r in &results { li { (request_item(&ctx, r, false)) } }
            }
            @if pages > 1 {
                nav aria-label=(tt!(lang, &format!("{scope}.pagination"))) class="actions flex justify-end gap-2" {
                    @if page > 1 {
                        (widgets::link_button(&link(page - 1), Look::Default, Size::Md, "", html! { (icons::solid(solid::CHEVRON_LEFT, "")) span { (t!(lang, "i18n.previous")) } }))
                    } @else {
                        span class=(widgets::button_class(Look::Default, Size::Md, "opacity-50 cursor-default")) aria-disabled="true" { span class="flex items-center" { (icons::solid(solid::CHEVRON_LEFT, "")) span { (t!(lang, "i18n.previous")) } } }
                    }
                    @if page < pages {
                        (widgets::link_button(&link(page + 1), Look::Default, Size::Md, "", html! { span { (t!(lang, "i18n.next")) } (icons::solid(solid::CHEVRON_RIGHT, "")) }))
                    } @else {
                        span class=(widgets::button_class(Look::Default, Size::Md, "opacity-50 cursor-default")) aria-disabled="true" { span class="flex items-center" { span { (t!(lang, "i18n.next")) } (icons::solid(solid::CHEVRON_RIGHT, "")) } }
                    }
                }
            }
        }
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.bookrequests")),
        content,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn joins_names_like_list_format() {
        assert!(names(&json!(["A"])).0.contains(">A<"));
        assert!(names(&json!(["A", "B"])).0.contains(">A and B<"));
        assert!(names(&json!(["A", "B", "C"])).0.contains(">A, B, and C<"));
    }
}
