//! Logs, Jobs & Cache and About (SettingsLogs, SettingsJobsCache,
//! SettingsAbout with its releases).

use axum::http::header::SET_COOKIE;
use axum::response::Response;
use maud::{Markup, PreEscaped, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind};
use super::forms::Sent;
use super::settings_pages::{self as sp};
use super::widgets::{self, Look, Size};
use super::{Ctx, flash_cookie, see_other};
use crate::icons::{self, outline, solid};
use crate::settings::MediaServerType;
use crate::{t, tt};

const LOG_COOKIE: &str = "logs-display-settings";

fn level_badge(level: &str) -> Markup {
    let kind = match level {
        "error" => BadgeKind::Danger,
        "warn" => BadgeKind::Warning,
        "info" => BadgeKind::Success,
        _ => BadgeKind::Default,
    };
    badges::badge(kind, None, "", html! { (level.to_uppercase()) })
}

/// The line Seerr copies for a log entry
fn log_line(log: &Value) -> String {
    let label = log["label"]
        .as_str()
        .map(|l| format!("[{l}]"))
        .unwrap_or_default();
    let data = if log["data"].is_null() {
        String::new()
    } else {
        log["data"].to_string()
    };
    format!(
        "{} [{}]{}: {}{}",
        log["timestamp"].as_str().unwrap_or(""),
        log["level"].as_str().unwrap_or(""),
        label,
        log["message"].as_str().unwrap_or(""),
        data
    )
}

fn saved_cookie(ctx: &Ctx, name: &str) -> Value {
    ctx.headers
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().strip_prefix(&format!("{name}=")))
        .filter_map(|v| urlencoding::decode(v).ok())
        .find_map(|v| serde_json::from_str(&v).ok())
        .unwrap_or(Value::Null)
}

pub async fn logs(ctx: Ctx) -> Response {
    if let Err(r) = sp::admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Settings.SettingsLogs";
    let saved = saved_cookie(&ctx, LOG_COOKIE);
    let filters = ["debug", "info", "warn", "error"];
    let filter = ctx
        .query_param("filter")
        .filter(|f| filters.contains(&f.as_str()))
        .or_else(|| {
            saved["currentFilter"]
                .as_str()
                .filter(|f| filters.contains(f))
                .map(str::to_string)
        })
        .unwrap_or_else(|| "debug".into());
    let size = ctx
        .query_param("size")
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| saved["currentPageSize"].as_i64())
        .filter(|s| [10, 25, 50, 100].contains(s))
        .unwrap_or(25);
    let page = ctx
        .query_param("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(1);
    let search = ctx.query_param("search").unwrap_or_default();
    let paused = ctx.query_param("paused").is_some_and(|p| p == "1");
    let mut path = format!(
        "/settings/logs?take={size}&skip={}&filter={filter}",
        (page - 1) * size
    );
    if !search.is_empty() {
        path.push_str(&format!("&search={}", urlencoding::encode(&search)));
    }
    let Some(data) = ctx.get(&path).await else {
        return widgets::error_page(&ctx, 500);
    };
    let app_data = ctx.get("/status/appdata").await.unwrap_or(Value::Null);
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let mt = |k: &str| tt!(lang, &format!("{scope}.{k}"));
    let code =
        PreEscaped("<code class=\"whitespace-normal break-words bg-gray-800/50\">".to_string());
    let data_path = app_data["appDataPath"]
        .as_str()
        .unwrap_or("/app/config")
        .to_string();
    let toggle = widgets::with_params(
        &ctx,
        &[("paused", if paused { None } else { Some("1".to_string()) })],
    );
    let row = |label: Markup, value: Markup, wide: bool| {
        html! {
            div class="form-row" {
                div class="text-label" { (label) }
                div class={ (if wide { "col-span-2 " } else { "" }) "mb-1 text-sm font-medium leading-5 text-gray-400 sm:mt-2" } {
                    div class="flex max-w-lg items-center" { (value) }
                }
            }
        }
    };
    let content = html! {
        div class="mb-2" {
            h2 class="heading" { (m("logs")) }
            p class="description" { (crate::i18n::html(lang, &format!("{scope}.logsDescription"), &[("code", code.into()), ("appDataPath", data_path.as_str().into())])) }
            div class="mt-2 flex flex-grow flex-col sm:flex-grow-0 sm:flex-row sm:justify-end" {
                form method="get" action=(ctx.path) role="search" aria-label=(mt("logs")) class="mb-2 flex flex-grow sm:mb-0 sm:mr-2 md:flex-grow-0" {
                    input type="hidden" name="filter" value=(filter);
                    @if paused { input type="hidden" name="paused" value="1"; }
                    span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-sm text-gray-100" {
                        (icons::solid(solid::MAGNIFYING_GLASS, "h-6 w-6"))
                    }
                    input type="search" name="search" class="rounded-r-only" aria-label=(tt!(lang, "i18n.search")) value=(search) data-search-as-you-type;
                }
                div class="mb-2 flex flex-1 flex-row justify-between sm:mb-0 sm:flex-none" {
                    a href=(toggle) class=(widgets::button_class(if paused { Look::Primary } else { Look::Default }, Size::Md, "mr-2 flex flex-grow")) {
                        span class="flex items-center" {
                            @if paused { (icons::solid(solid::PLAY, "")) span { (m("resumeLogs")) } }
                            @else { (icons::solid(solid::PAUSE, "")) span { (m("pauseLogs")) } }
                        }
                    }
                    form method="get" action=(ctx.path) class="flex flex-grow" {
                        @if !search.is_empty() { input type="hidden" name="search" value=(search); }
                        @if paused { input type="hidden" name="paused" value="1"; }
                        span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-sm text-gray-100" {
                            (icons::solid(solid::FUNNEL, "h-6 w-6"))
                        }
                        select id="filter" name="filter" aria-label=(tt!(lang, "i18n.filter")) class="rounded-r-only" data-submit-on-change {
                            @for (value, key) in [("debug", "filterDebug"), ("info", "filterInfo"), ("warn", "filterWarn"), ("error", "filterError")] {
                                option value=(value) selected[filter == value] { (m(key)) }
                            }
                        }
                        noscript { button type="submit" class=(widgets::button_class(Look::Default, Size::Md, "ml-2")) { (t!(lang, "rust.go")) } }
                    }
                }
            }
            div id="logs-table" data-auto-refresh=[(!paused).then_some("5000")] {
                (widgets::table(html! {
                    thead {
                        tr {
                            @for key in ["time", "level", "label", "message"] {
                                th scope="col" class=(widgets::TH) { (m(key)) }
                            }
                            th scope="col" class=(widgets::TH) { span class="sr-only" { (t!(lang, "rust.actions")) } }
                        }
                    }
                    tbody class="divide-y divide-gray-700 bg-gray-800" {
                        @for (i, log) in results.iter().enumerate() {
                            @let ts = log["timestamp"].as_str().unwrap_or("");
                            @let line = log_line(log);
                            tr {
                                td class="whitespace-nowrap px-4 py-4 text-sm text-gray-300" { (badges::time(ts, "logtime")) }
                                td class="px-4 py-4 text-sm text-gray-300" { (level_badge(log["level"].as_str().unwrap_or(""))) }
                                td class="px-4 py-4 text-sm text-gray-300" { (log["label"].as_str().unwrap_or("")) }
                                td class="px-4 py-4 text-sm text-gray-300" { (log["message"].as_str().unwrap_or("")) }
                                td class="-m-1 flex flex-wrap items-center justify-end px-4 py-4" {
                                    @if !log["data"].is_null() {
                                        details class="m-1" {
                                            summary class=(widgets::button_class(Look::Primary, Size::Sm, "list-none cursor-pointer")) aria-label=(mt("viewdetails")) data-tip=(mt("viewdetails")) {
                                                (icons::solid(solid::DOCUMENT_MAGNIFYING_GLASS, "icon-md"))
                                            }
                                            div class="fixed inset-0 z-50 flex items-center justify-center bg-gray-800/70 p-4" {
                                                div role="dialog" aria-modal="true" aria-labelledby={ "log-title-" (i) } class="relative w-full max-w-3xl overflow-auto rounded-lg bg-gray-700 p-6 text-left shadow-xl ring-1 ring-gray-700" style="max-height: 90vh" {
                                                    h3 id={ "log-title-" (i) } class="mb-4 text-xl font-bold text-white" { (m("logDetails")) }
                                                    (row(m("time"), badges::time(ts, "logtime"), false))
                                                    (row(m("level"), level_badge(log["level"].as_str().unwrap_or("")), false))
                                                    (row(m("label"), html! { (log["label"].as_str().unwrap_or("")) }, false))
                                                    (row(m("message"), html! { (log["message"].as_str().unwrap_or("")) }, true))
                                                    div class="form-row" {
                                                        div class="text-label" { (m("extraData")) }
                                                        div class="col-span-2 mb-1 text-sm font-medium leading-5 text-gray-400 sm:mt-2" {
                                                            code class="block max-h-64 w-full overflow-auto whitespace-pre bg-gray-800 px-6 py-4 ring-1 ring-gray-700" {
                                                                (serde_json::to_string_pretty(&log["data"]).unwrap_or_default())
                                                            }
                                                        }
                                                    }
                                                    div class="mt-5 flex flex-row-reverse justify-center gap-3 sm:justify-start" {
                                                        button type="button" class=(widgets::button_class(Look::Primary, Size::Md, "")) data-copy-text=(line) data-copied=(mt("copiedLogMessage")) { (m("copyToClipboard")) }
                                                        button type="button" class=(widgets::button_class(Look::Default, Size::Md, "")) data-close-details { (t!(lang, "i18n.close")) }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    button type="button" class=(widgets::button_class(Look::Primary, Size::Sm, "m-1")) aria-label=(mt("copyToClipboard")) data-tip=(mt("copyToClipboard"))
                                        data-copy-text=(line) data-copied=(mt("copiedLogMessage")) {
                                        (icons::solid(solid::CLIPBOARD_DOCUMENT, "icon-md"))
                                    }
                                }
                            }
                        }
                        @if results.is_empty() {
                            tr class="relative h-24 p-2 text-white" {
                                td colspan="5" {
                                    div class="flex w-screen flex-col items-center justify-center p-6 md:w-full" {
                                        span class="text-base" { (t!(lang, "i18n.noresults")) }
                                        @if filter != "debug" {
                                            div class="mt-4" {
                                                (widgets::link_button(&widgets::with_params(&ctx, &[("filter", Some("debug".to_string())), ("page", None)]), Look::Primary, Size::Sm, "", m("showall")))
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        tr class="bg-gray-700" {
                            td colspan="5" {
                                (widgets::pagination(&ctx, page, size, results.len(), data["pageInfo"]["results"].as_i64().unwrap_or(0), data["pageInfo"]["pages"].as_i64().unwrap_or(0)))
                            }
                        }
                    }
                }))
            }
        }
    };
    let mut response = sp::page(&ctx, &mt("logs"), content);
    let cookie = format!(
        "{LOG_COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax",
        urlencoding::encode(
            &json!({ "currentFilter": filter, "currentPageSize": size }).to_string()
        )
    );
    if let Ok(v) = cookie.parse() {
        response.headers_mut().append(SET_COOKIE, v);
    }
    response
}

// ---------------------------------------------------------------- jobs & cache

/// cronstrue, for the schedules Seerr's jobs use (in English)
pub fn describe_cron(expr: &str) -> String {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    let (sec, min, hour, dom) = match parts.as_slice() {
        [s, m, h, d, _, _] => (*s, *m, *h, *d),
        [m, h, d, _, _] => ("0", *m, *h, *d),
        _ => return expr.to_string(),
    };
    let every = |n: &str, one: &str, many: &str| {
        if n == "1" {
            format!("Every {one}")
        } else {
            format!("Every {n} {many}")
        }
    };
    let clock = |h: &str, m: &str| -> Option<String> {
        let h: u32 = h.parse().ok()?;
        let m: u32 = m.parse().ok()?;
        let (h12, ampm) = match h {
            0 => (12, "AM"),
            1..=11 => (h, "AM"),
            12 => (12, "PM"),
            _ => (h - 12, "PM"),
        };
        Some(format!("At {h12:02}:{m:02} {ampm}"))
    };
    let mut out = if let Some(n) = sec.strip_prefix("*/") {
        every(n, "second", "seconds")
    } else if let Some(n) = min.strip_prefix("*/") {
        let base = every(n, "minute", "minutes");
        if sec != "0" && sec != "*" {
            format!("At {sec} seconds past the minute, {}", base.to_lowercase())
        } else {
            base
        }
    } else if let Some(n) = hour.strip_prefix("*/") {
        let base = every(n, "hour", "hours");
        if min != "0" && min != "*" {
            format!("At {min} minutes past the hour, {}", base.to_lowercase())
        } else {
            base
        }
    } else if min == "*" && hour == "*" {
        if sec == "*" {
            "Every second".to_string()
        } else {
            "Every minute".to_string()
        }
    } else if let Some(at) = clock(hour, min) {
        if sec != "0" {
            format!(
                "At {sec} seconds past the minute, {}",
                at.replacen("At", "at", 1)
            )
        } else {
            at
        }
    } else {
        expr.to_string()
    };
    if let Some(n) = dom.strip_prefix("*/") {
        out.push_str(&if n == "1" {
            ", every day".to_string()
        } else {
            format!(", every {n} days")
        });
    } else if dom != "*" && dom != "?" {
        out.push_str(&format!(", on day {dom} of the month"));
    }
    out
}

fn job_name(ctx: &Ctx, id: &str) -> String {
    let lang = ctx.lang();
    let scope = "components.Settings.SettingsJobsCache";
    let emby = ctx.app.settings.media_server() == MediaServerType::Emby;
    match id {
        "jellyfin-recently-added-scan" if emby => "Emby Recently Added Scan".into(),
        "jellyfin-full-scan" if emby => "Emby Full Library Scan".into(),
        "book-sync" => tt!(lang, "rust.job.bookSync"),
        "plex-recently-added-scan"
        | "plex-full-scan"
        | "plex-watchlist-sync"
        | "plex-refresh-token"
        | "jellyfin-full-scan"
        | "jellyfin-recently-added-scan"
        | "availability-sync"
        | "radarr-scan"
        | "sonarr-scan"
        | "download-sync"
        | "download-sync-reset"
        | "image-cache-cleanup"
        | "process-blocklisted-tags" => tt!(lang, &format!("{scope}.{id}")),
        _ => tt!(lang, &format!("{scope}.unknownJob")),
    }
}

/// Seerr's formatBytes
pub fn format_bytes(bytes: f64) -> String {
    if bytes <= 0.0 {
        return "0 Bytes".into();
    }
    let sizes = ["Bytes", "KB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"];
    let i = (bytes.ln() / 1024f64.ln()).floor().clamp(0.0, 8.0) as usize;
    let v = bytes / 1024f64.powi(i as i32);
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} {}", sizes[i])
}

/// The choices of a job's new schedule, by how often it runs
fn schedule_choices(interval: &str) -> (&'static str, &'static [i64], i64) {
    match interval {
        "seconds" => ("editJobScheduleSelectorSeconds", &[30, 45, 60], 30),
        "minutes" => (
            "editJobScheduleSelectorMinutes",
            &[3, 5, 10, 15, 20, 30, 60],
            5,
        ),
        "days" => (
            "editJobScheduleSelectorDays",
            &[1, 2, 3, 4, 5, 6, 7, 10, 14, 21],
            1,
        ),
        _ => (
            "editJobScheduleSelectorHours",
            &[1, 2, 3, 4, 6, 8, 12, 24, 48, 72],
            1,
        ),
    }
}

pub async fn jobs(ctx: Ctx) -> Response {
    jobs_page(ctx, None).await
}

pub async fn jobs_post(ctx: Ctx, body: String) -> Response {
    jobs_page(ctx, Some(body)).await
}

async fn jobs_page(ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = sp::admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Settings.SettingsJobsCache";
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let mt = |k: &str| tt!(lang, &format!("{scope}.{k}"));
    if let Some(body) = &body {
        let sent = Sent::parse(body);
        let id = sent.text("id");
        let done = |appearance: &str, message: String| {
            see_other(&ctx.path, &[flash_cookie(appearance, &message)])
        };
        match sent.get("op") {
            Some("run") => {
                ctx.api(
                    "POST",
                    &format!("/settings/jobs/{}/run", urlencoding::encode(&id)),
                    None,
                )
                .await;
                return done(
                    "success",
                    tt!(
                        lang,
                        &format!("{scope}.jobstarted"),
                        jobname = job_name(&ctx, &id)
                    ),
                );
            }
            Some("cancel") => {
                ctx.api(
                    "POST",
                    &format!("/settings/jobs/{}/cancel", urlencoding::encode(&id)),
                    None,
                )
                .await;
                return done(
                    "error",
                    tt!(
                        lang,
                        &format!("{scope}.jobcancelled"),
                        jobname = job_name(&ctx, &id)
                    ),
                );
            }
            Some("flush") => {
                ctx.api(
                    "POST",
                    &format!("/settings/cache/{}/flush", urlencoding::encode(&id)),
                    None,
                )
                .await;
                return done(
                    "success",
                    tt!(
                        lang,
                        &format!("{scope}.cacheflushed"),
                        cachename = sent.text("name")
                    ),
                );
            }
            Some("flush-dns") => {
                ctx.api(
                    "POST",
                    &format!("/settings/cache/dns/{}/flush", urlencoding::encode(&id)),
                    None,
                )
                .await;
                return done(
                    "success",
                    tt!(
                        lang,
                        &format!("{scope}.dnscacheflushed"),
                        hostname = id.as_str()
                    ),
                );
            }
            Some("schedule") => {
                let every = sent.number("every").unwrap_or(1);
                let mut cron = ["0", "0", "*", "*", "*", "*"].map(String::from).to_vec();
                match sent.get("interval") {
                    Some("seconds") => {
                        cron[0] = format!("*/{every}");
                        cron[1] = "*".into();
                    }
                    Some("minutes") => cron[1] = format!("*/{every}"),
                    Some("hours") => cron[2] = format!("*/{every}"),
                    Some("days") => {
                        cron[2] = "1".into();
                        cron[3] = format!("*/{every}");
                    }
                    _ => return done("error", mt("jobScheduleEditFailed")),
                }
                let code = ctx
                    .api(
                        "POST",
                        &format!("/settings/jobs/{}/schedule", urlencoding::encode(&id)),
                        Some(&json!({ "schedule": cron.join(" ") })),
                    )
                    .await
                    .0;
                return if (200..300).contains(&code) {
                    done("success", mt("jobScheduleEditSaved"))
                } else {
                    done("error", mt("jobScheduleEditFailed"))
                };
            }
            _ => {}
        }
    }
    let jobs = ctx
        .get("/settings/jobs")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let cache = ctx.get("/settings/cache").await.unwrap_or(Value::Null);
    let app_data = ctx.get("/status/appdata").await.unwrap_or(Value::Null);
    let th = |content: Markup| html! { th scope="col" class=(widgets::TH) { (content) } };
    let td = "px-4 py-4 text-sm leading-5 text-white";
    let number = |v: &Value| widgets::number(v.as_f64().unwrap_or(0.0), "number", &v.to_string());
    let op_form = |op: &str, id: &str, extra: &[(&str, String)], button: Markup| {
        html! {
            form method="post" action=(ctx.path) class="inline" data-async="0" {
                (ctx.csrf_field())
                input type="hidden" name="op" value=(op);
                input type="hidden" name="id" value=(id);
                @for (k, v) in extra { input type="hidden" name=(k) value=(v); }
                (button)
            }
        }
    };
    let code = PreEscaped("<code class=\"bg-gray-800/50\">".to_string());
    let data_path = app_data["appDataPath"]
        .as_str()
        .unwrap_or("/app/config")
        .to_string();
    let dns = &cache["dnsCache"];
    let stat_name = |name: &str| -> String {
        match name {
            "size" | "hits" | "misses" | "failures" | "ipv4Fallbacks" | "hitRate" => {
                tt!(lang, &format!("{scope}.{name}"))
            }
            other => other.to_string(),
        }
    };
    let content = html! {
        (sp::heading(m("jobs"), Some(m("jobsDescription"))))
        div class="section" id="jobs-table" data-auto-refresh="5000" {
            (widgets::table(html! {
                thead { tr { (th(m("jobname"))) (th(m("jobtype"))) (th(m("nextexecution"))) th scope="col" class=(widgets::TH) { span class="sr-only" { (t!(lang, "rust.actions")) } } } }
                tbody class="divide-y divide-gray-700 bg-gray-800" {
                    @for job in &jobs {
                        @let id = job["id"].as_str().unwrap_or("");
                        @let name = job_name(&ctx, id);
                        @let interval = job["interval"].as_str().unwrap_or("fixed");
                        @let running = job["running"] == true;
                        tr {
                            td class=(td) {
                                div class="flex items-center text-sm leading-5 text-white" {
                                    span { (name) }
                                    @if running { span class="ml-2 h-5 w-5" role="img" aria-label=(tt!(lang, "rust.running")) { (PreEscaped(SPINNER)) } }
                                }
                            }
                            td class=(td) {
                                @if job["type"] == "process" { (badges::badge(BadgeKind::Primary, None, "uppercase", m("process"))) }
                                @else { (badges::badge(BadgeKind::Warning, None, "uppercase", m("command"))) }
                            }
                            td class=(td) { div class="text-sm leading-5 text-white" { (badges::time(job["nextExecutionTime"].as_str().unwrap_or(""), "relative")) } }
                            td class={ (td) " text-right" } {
                                @if interval != "fixed" {
                                    @let (key, choices, default) = schedule_choices(interval);
                                    @let cron = job["cronSchedule"].as_str().unwrap_or("");
                                    details class="mr-2 inline-block text-left" {
                                        summary class=(widgets::button_class(Look::Warning, Size::Md, "list-none cursor-pointer")) {
                                            span class="flex items-center" { (icons::line(outline::PENCIL, "")) span { (t!(lang, "i18n.edit")) span class="sr-only" { " " (name) } } }
                                        }
                                        div class="fixed inset-0 z-50 flex items-center justify-center bg-gray-800/70 p-4" {
                                            form method="post" action=(ctx.path) role="dialog" aria-modal="true" aria-labelledby={ "job-title-" (id) } class="relative w-full max-w-2xl rounded-lg bg-gray-700 p-6 text-left shadow-xl ring-1 ring-gray-700" {
                                                (ctx.csrf_field())
                                                input type="hidden" name="op" value="schedule";
                                                input type="hidden" name="id" value=(id);
                                                input type="hidden" name="interval" value=(interval);
                                                h3 id={ "job-title-" (id) } class="mb-4 text-xl font-bold text-white" { (m("editJobSchedule")) }
                                                div class="section" {
                                                    div class="form-row" {
                                                        span class="group-label sm:mt-2" { (m("editJobScheduleCurrent")) }
                                                        div class="form-input-area mb-1 mt-2" {
                                                            div { (describe_cron(cron)) }
                                                            div class="text-sm text-gray-400" { (cron) }
                                                        }
                                                    }
                                                    div class="form-row" {
                                                        label for={ "jobSchedule-" (id) } class="text-label" { (m("editJobSchedulePrompt")) }
                                                        div class="form-input-area" {
                                                            @let arg = match interval { "seconds" => "jobScheduleSeconds", "minutes" => "jobScheduleMinutes", "days" => "jobScheduleDays", _ => "jobScheduleHours" };
                                                            select id={ "jobSchedule-" (id) } name="every" class="inline" {
                                                                @for v in choices {
                                                                    option value=(v) selected[*v == default] { (crate::i18n::html(lang, &format!("{scope}.{key}"), &[(arg, (*v).into())])) }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                div class="mt-5 flex flex-row-reverse justify-center gap-3 sm:justify-start" {
                                                    button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) { (t!(lang, "i18n.save")) }
                                                    button type="button" class=(widgets::button_class(Look::Default, Size::Md, "")) data-close-details { (t!(lang, "i18n.cancel")) }
                                                }
                                            }
                                        }
                                    }
                                }
                                @if running {
                                    (op_form("cancel", id, &[], html! {
                                        button type="submit" class=(widgets::button_class(Look::Danger, Size::Md, "")) {
                                            span class="flex items-center" { (icons::line(outline::STOP, "")) span { (m("canceljob")) span class="sr-only" { " " (name) } } }
                                        }
                                    }))
                                } @else {
                                    (op_form("run", id, &[], html! {
                                        button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) {
                                            span class="flex items-center" { (icons::line(outline::PLAY, "")) span { (m("runnow")) span class="sr-only" { " " (name) } } }
                                        }
                                    }))
                                }
                            }
                        }
                    }
                }
            }))
        }
        div { h2 class="heading" { (m("cache")) } p class="description" { (m("cacheDescription")) } }
        div class="section" id="cache-table" data-auto-refresh="10000" {
            (widgets::table(html! {
                thead { tr {
                    @for k in ["cachename", "cachehits", "cachemisses", "cachekeys", "cacheksize", "cachevsize"] { (th(m(k))) }
                    th scope="col" class=(widgets::TH) { span class="sr-only" { (t!(lang, "rust.actions")) } }
                } }
                tbody class="divide-y divide-gray-700 bg-gray-800" {
                    @for c in cache["apiCaches"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                        @let name = c["name"].as_str().unwrap_or("");
                        tr {
                            td class=(td) { (name) }
                            td class=(td) { (number(&c["stats"]["hits"])) }
                            td class=(td) { (number(&c["stats"]["misses"])) }
                            td class=(td) { (number(&c["stats"]["keys"])) }
                            td class=(td) { (format_bytes(c["stats"]["ksize"].as_f64().unwrap_or(0.0))) }
                            td class=(td) { (format_bytes(c["stats"]["vsize"].as_f64().unwrap_or(0.0))) }
                            td class={ (td) " text-right" } {
                                (op_form("flush", c["id"].as_str().unwrap_or(""), &[("name", name.to_string())], html! {
                                    button type="submit" class=(widgets::button_class(Look::Danger, Size::Md, "")) {
                                        span class="flex items-center" { (icons::line(outline::TRASH, "")) span { (m("flushcache")) span class="sr-only" { " " (name) } } }
                                    }
                                }))
                            }
                        }
                    }
                }
            }))
        }
        @if !dns.is_null() {
            div { h2 class="heading" { (m("dnsCache")) } p class="description" { (m("dnsCacheDescription")) } }
            div class="section" id="dns-table" data-auto-refresh="10000" {
                (widgets::table(html! {
                    thead { tr {
                        @for k in ["dnscachename", "dnscacheactiveaddress", "dnscachehits", "dnscachemisses", "dnscacheage"] { (th(m(k))) }
                        th scope="col" class=(widgets::TH) { span class="sr-only" { (t!(lang, "rust.actions")) } }
                    } }
                    tbody class="divide-y divide-gray-700 bg-gray-800" {
                        @let entries = dns["entries"].as_object().cloned().unwrap_or_default();
                        @if entries.is_empty() {
                            tr { td colspan="6" class={ (td) " text-center" } { (m("dnsNoCacheEntries")) } }
                        }
                        @for (host, d) in &entries {
                            tr {
                                td class=(td) { (host) }
                                td class=(td) { (d["activeAddress"].as_str().unwrap_or("")) }
                                td class=(td) { (number(&d["hits"])) }
                                td class=(td) { (number(&d["misses"])) }
                                td class={ (td) " whitespace-nowrap" } {
                                    @let age = d["age"].as_f64().unwrap_or(0.0);
                                    @let when = chrono::Utc::now() - chrono::Duration::milliseconds(age as i64);
                                    (badges::time(&when.to_rfc3339(), "relative"))
                                }
                                td class={ (td) " text-right" } {
                                    (op_form("flush-dns", host, &[], html! {
                                        button type="submit" class=(widgets::button_class(Look::Danger, Size::Md, "")) {
                                            span class="flex items-center" { (icons::line(outline::TRASH, "")) span { (m("flushdnscache")) span class="sr-only" { " " (host) } } }
                                        }
                                    }))
                                }
                            }
                        }
                    }
                }))
            }
            div { h2 class="heading" { (m("dnsCacheGlobalStats")) } p class="description" { (m("dnsCacheGlobalStatsDescription")) } }
            div class="section" {
                @let stats: Vec<(String, Value)> = dns["stats"].as_object().map(|o| o.iter().filter(|(k, _)| *k != "cacheMaxEntries").map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
                (widgets::table(html! {
                    thead { tr { @for (k, _) in &stats { (th(html! { (stat_name(k)) })) } } }
                    tbody class="divide-y divide-gray-700 bg-gray-800" {
                        tr {
                            @for (k, v) in &stats {
                                td class=(td) {
                                    @if k == "hitRate" { (widgets::number(v.as_f64().unwrap_or(0.0), "percent", &v.to_string())) }
                                    @else { (number(v)) }
                                }
                            }
                        }
                    }
                }))
            }
        }
        div class="break-words" {
            h2 class="heading" { (m("imagecache")) }
            p class="description" { (crate::i18n::html(lang, &format!("{scope}.imagecacheDescription"), &[("code", code.into()), ("appDataPath", data_path.as_str().into())])) }
        }
        div class="section" {
            (widgets::table(html! {
                thead { tr { (th(m("cachename"))) (th(m("imagecachecount"))) (th(m("imagecachesize"))) } }
                tbody class="divide-y divide-gray-700 bg-gray-800" {
                    tr {
                        td class=(td) { "The Movie Database (tmdb)" }
                        td class=(td) { (number(&cache["imageCache"]["tmdb"]["imageCount"])) }
                        td class=(td) { (format_bytes(cache["imageCache"]["tmdb"]["size"].as_f64().unwrap_or(0.0))) }
                    }
                    tr {
                        td class=(td) { (m("usersavatars")) " (avatar)" }
                        td class=(td) { (number(&cache["imageCache"]["avatar"]["imageCount"])) }
                        td class=(td) { (format_bytes(cache["imageCache"]["avatar"]["size"].as_f64().unwrap_or(0.0))) }
                    }
                }
            }))
        }
    };
    sp::page(&ctx, &mt("jobsandcache"), content)
}

const SPINNER: &str = r#"<svg class="h-5 w-5 animate-spin" viewBox="0 0 24 24" fill="none" aria-hidden="true"><circle cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4" opacity="0.25"></circle><path fill="currentColor" d="M4 12a8 8 0 018-8v4a4 4 0 00-4 4H4z" opacity="0.75"></path></svg>"#;

// ---------------------------------------------------------------- about

/// Release notes from GitHub, as react-markdown shows them, without any
/// HTML of their own
pub fn release_markdown(text: &str) -> Markup {
    use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let mut out = String::new();
    let mut image = 0usize;
    for event in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES) {
        if image > 0 {
            match event {
                Event::Start(Tag::Image { .. }) => image += 1,
                Event::End(TagEnd::Image) => image -= 1,
                Event::Text(t) => out.push_str(&esc(&t)),
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => out.push_str("<p>"),
                Tag::Heading { level, .. } => {
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    out.push_str(&format!("<h{n}>"));
                }
                Tag::BlockQuote(_) => out.push_str("<blockquote>"),
                Tag::CodeBlock(kind) => {
                    out.push_str("<pre><code");
                    if let CodeBlockKind::Fenced(lang) = kind
                        && !lang.is_empty()
                    {
                        out.push_str(&format!(" class=\"language-{}\"", esc(&lang)));
                    }
                    out.push('>');
                }
                Tag::List(None) => out.push_str("<ul>"),
                Tag::List(Some(1)) => out.push_str("<ol>"),
                Tag::List(Some(n)) => out.push_str(&format!("<ol start=\"{n}\">")),
                Tag::Item => out.push_str("<li>"),
                Tag::Emphasis => out.push_str("<em>"),
                Tag::Strong => out.push_str("<strong>"),
                Tag::Strikethrough => out.push_str("<del>"),
                Tag::Link {
                    dest_url, title, ..
                } => {
                    let safe = dest_url.starts_with("http://")
                        || dest_url.starts_with("https://")
                        || dest_url.starts_with('#')
                        || dest_url.starts_with("mailto:");
                    let href = if safe {
                        esc(&dest_url)
                    } else {
                        String::from("#")
                    };
                    out.push_str(&format!(
                        "<a href=\"{href}\" target=\"_blank\" rel=\"noreferrer\""
                    ));
                    if !title.is_empty() {
                        out.push_str(&format!(" title=\"{}\"", esc(&title)));
                    }
                    out.push('>');
                }
                Tag::Image { .. } => image = 1,
                Tag::Table(_) => out.push_str("<table>"),
                Tag::TableHead => out.push_str("<thead><tr>"),
                Tag::TableRow => out.push_str("<tr>"),
                Tag::TableCell => out.push_str("<td>"),
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph => out.push_str("</p>\n"),
                TagEnd::Heading(level) => {
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    out.push_str(&format!("</h{n}>\n"));
                }
                TagEnd::BlockQuote(_) => out.push_str("</blockquote>\n"),
                TagEnd::CodeBlock => out.push_str("</code></pre>\n"),
                TagEnd::List(false) => out.push_str("</ul>\n"),
                TagEnd::List(true) => out.push_str("</ol>\n"),
                TagEnd::Item => out.push_str("</li>\n"),
                TagEnd::Emphasis => out.push_str("</em>"),
                TagEnd::Strong => out.push_str("</strong>"),
                TagEnd::Strikethrough => out.push_str("</del>"),
                TagEnd::Link => out.push_str("</a>"),
                TagEnd::Table => out.push_str("</tbody></table>\n"),
                TagEnd::TableHead => out.push_str("</tr></thead><tbody>"),
                TagEnd::TableRow => out.push_str("</tr>"),
                TagEnd::TableCell => out.push_str("</td>"),
                _ => {}
            },
            Event::Text(t) => out.push_str(&esc(&t)),
            Event::Code(c) => out.push_str(&format!("<code>{}</code>", esc(&c))),
            Event::SoftBreak => out.push('\n'),
            Event::HardBreak => out.push_str("<br>\n"),
            Event::Rule => out.push_str("<hr>\n"),
            _ => {}
        }
    }
    PreEscaped(out)
}

pub async fn about(ctx: Ctx) -> Response {
    if let Err(r) = sp::admin(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.Settings.SettingsAbout";
    let Some(data) = ctx.get("/settings/about").await else {
        return widgets::error_page(&ctx, 500);
    };
    let version_check = ctx.app.settings.bool("/main/versionCheck");
    let status = if version_check {
        ctx.get("/status").await
    } else {
        None
    };
    let releases = crate::update::releases(&ctx.app).await;
    let m = |k: &str| t!(lang, &format!("{scope}.{k}"));
    let version = data["version"].as_str().unwrap_or("");
    let develop = version.starts_with("develop-");
    let repo = "https://github.com/BestYohman/seerr";
    let list = |title: Markup, note: Markup, items: Markup| {
        html! {
            div { h2 class="heading" { (title) } }
            (note)
            div class="section border-t border-gray-800" { dl class="divide-y divide-gray-800" { (items) } }
        }
    };
    let item = |title: Markup, value: Markup, class: &str| {
        html! {
            div class="max-w-6xl py-4 sm:grid sm:grid-cols-3 sm:gap-4" {
                dt class="block text-sm font-bold text-gray-400" { (title) }
                dd class="flex text-sm text-white sm:col-span-2 sm:mt-0" { span class={ "flex-grow " (class) } { (value) } }
            }
        }
    };
    let out_link = |href: &str| html! { a href=(href) target="_blank" rel="noreferrer" class="text-indigo-400 transition duration-300 hover:underline" { (href) } };
    let badge_link = |href: String, kind: BadgeKind, text: Markup| {
        html! {
            a href=(href) target="_blank" rel="noopener noreferrer" { (badges::badge(kind, None, "ml-2 !cursor-pointer transition", text)) }
        }
    };
    let version_badge = if version_check {
        match &status {
            Some(s) if s["commitTag"] != "local" => {
                if s["updateAvailable"] == true {
                    let href = if develop {
                        format!(
                            "{repo}/compare/{}...main",
                            s["commitTag"].as_str().unwrap_or("")
                        )
                    } else {
                        format!("{repo}/releases")
                    };
                    badge_link(href, BadgeKind::Warning, m("outofdate"))
                } else {
                    let href = if develop {
                        format!("{repo}/commits/main")
                    } else {
                        format!("{repo}/releases")
                    };
                    badge_link(href, BadgeKind::Success, m("uptodate"))
                }
            }
            _ => html! {},
        }
    } else {
        let href = if develop {
            format!("{repo}/commits/main")
        } else {
            format!("{repo}/releases")
        };
        badge_link(href, BadgeKind::Primary, m("versionCheckDisabled"))
    };
    let rs = "components.Settings.SettingsAbout.Releases";
    let content = html! {
        div class="section" {
            (list(m("aboutseerr"), html! {
                @if develop {
                    (widgets::alert("info", Some(crate::i18n::html(lang, &format!("{scope}.runningDevelop"), &[("code", PreEscaped("<code class=\"bg-gray-800/50\">".to_string()).into())])), None))
                }
            }, html! {
                (item(m("version"), html! { code class="truncate" { (version.replace("develop-", "")) } (version_badge) }, "flex flex-row items-center truncate"))
                (item(m("totalmedia"), widgets::number(data["totalMediaItems"].as_f64().unwrap_or(0.0), "number", &data["totalMediaItems"].to_string()), ""))
                (item(m("totalrequests"), widgets::number(data["totalRequests"].as_f64().unwrap_or(0.0), "number", &data["totalRequests"].to_string()), ""))
                (item(m("appDataPath"), html! { code { (data["appDataPath"].as_str().unwrap_or("")) } }, ""))
                @if let Some(tz) = data["tz"].as_str().filter(|t| !t.is_empty()) {
                    (item(m("timezone"), html! { code { (tz) } }, ""))
                }
            }))
        }
        div class="section" {
            (list(m("gettingsupport"), html! {}, html! {
                (item(m("documentation"), out_link("https://docs.seerr.dev"), ""))
                (item(m("githubdiscussions"), out_link("https://github.com/seerr-team/seerr/discussions"), ""))
                (item(html! { "Discord" }, out_link("https://discord.gg/seerr"), ""))
            }))
        }
        div class="section" {
            (list(m("supportseerr"), html! {}, html! {
                (item(m("contribute"), out_link("https://opencollective.com/seerr"), ""))
            }))
        }
        div class="section" {
            @match &releases {
                None => div class="text-gray-300" { (t!(lang, &format!("{rs}.releasedataMissing"))) },
                Some(list) => div {
                    h2 class="heading" { (t!(lang, &format!("{rs}.releases"))) }
                    div class="section space-y-3" {
                        @for (i, release) in list.iter().enumerate() {
                            @let name = release["name"].as_str().unwrap_or("");
                            div class="flex w-full flex-col space-y-3 rounded-md bg-gray-800 px-4 py-2 shadow-md ring-1 ring-gray-700 sm:flex-row sm:space-x-3 sm:space-y-0" {
                                div class="flex w-full flex-grow items-center justify-center space-x-2 truncate sm:justify-start" {
                                    span class="truncate text-lg font-bold" {
                                        span class="mr-2 whitespace-nowrap text-xs font-normal" { (badges::time(release["created_at"].as_str().unwrap_or(""), "relative")) }
                                        (name)
                                    }
                                    @if i == 0 { (badges::badge(BadgeKind::Success, None, "", t!(lang, &format!("{rs}.latestversion")))) }
                                    @if !version.is_empty() && name.contains(version) { (badges::badge(BadgeKind::Primary, None, "", t!(lang, &format!("{rs}.currentversion")))) }
                                }
                                details {
                                    summary class=(widgets::button_class(Look::Primary, Size::Md, "list-none cursor-pointer")) {
                                        span class="flex items-center" { (icons::line(outline::DOCUMENT_TEXT, "")) span { (t!(lang, &format!("{rs}.viewchangelog"))) span class="sr-only" { " " (name) } } }
                                    }
                                    div class="fixed inset-0 z-50 flex items-center justify-center bg-gray-800/70 p-4" {
                                        div role="dialog" aria-modal="true" aria-labelledby={ "release-" (i) } class="relative w-full max-w-3xl overflow-auto rounded-lg bg-gray-700 p-6 text-left shadow-xl ring-1 ring-gray-700" style="max-height: 90vh" {
                                            h3 id={ "release-" (i) } class="mb-4 text-xl font-bold text-white" { (t!(lang, &format!("{rs}.versionChangelog"), version = name)) }
                                            div class="prose" { (release_markdown(release["body"].as_str().unwrap_or(""))) }
                                            div class="mt-5 flex flex-row-reverse justify-center gap-3 sm:justify-start" {
                                                (widgets::external_button(release["html_url"].as_str().unwrap_or(repo), Look::Primary, Size::Md, "", t!(lang, &format!("{rs}.viewongithub"))))
                                                button type="button" class=(widgets::button_class(Look::Default, Size::Md, "")) data-close-details { (t!(lang, "i18n.close")) }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
    };
    sp::page(&ctx, &tt!(lang, &format!("{scope}.about")), content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_job_schedules() {
        assert_eq!(describe_cron("0 */5 * * * *"), "Every 5 minutes");
        assert_eq!(describe_cron("0 0 3 * * *"), "At 03:00 AM");
        assert_eq!(describe_cron("0 30 4 * * *"), "At 04:30 AM");
        assert_eq!(describe_cron("0 * * * * *"), "Every minute");
        assert_eq!(describe_cron("0 30 1 */7 * *"), "At 01:30 AM, every 7 days");
        assert_eq!(
            describe_cron("30 */5 * * * *"),
            "At 30 seconds past the minute, every 5 minutes"
        );
        assert_eq!(describe_cron("*/30 * * * * *"), "Every 30 seconds");
        assert_eq!(describe_cron("0 0 */1 * * *"), "Every hour");
        assert_eq!(describe_cron("0 0 */12 * * *"), "Every 12 hours");
        assert_eq!(describe_cron("0 0 1 */1 * *"), "At 01:00 AM, every day");
        assert_eq!(describe_cron("0 0 13 * * *"), "At 01:00 PM");
    }

    #[test]
    fn release_notes_drop_html() {
        let out = release_markdown(
            "## Fixes\n\n* one <script>x</script>\n* [link](javascript:alert(1))\n",
        )
        .0;
        assert!(out.contains("<h2>Fixes</h2>"));
        assert!(!out.contains("<script>"));
        assert!(out.contains("href=\"#\""));
    }

    #[test]
    fn formats_bytes_like_seerr() {
        assert_eq!(format_bytes(0.0), "0 Bytes");
        assert_eq!(format_bytes(1536.0), "1.5 KB");
        assert_eq!(format_bytes(1048576.0), "1 MB");
    }
}
