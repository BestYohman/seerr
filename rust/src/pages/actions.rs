//! The buttons on cards and lists: each is a small form posted here. The
//! action asks the API, as Seerr's pages do, then goes back with the same
//! message Seerr shows. With JavaScript, seerr.js sends the form itself and
//! shows the message without leaving the page.

use axum::Form;
use axum::extract::Path;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::collections::HashMap;

use super::{Ctx, flash_cookie, safe_next, see_other};
use crate::t;

fn done(headers: &HeaderMap, back: &str, appearance: &str, message: &str) -> Response {
    let wants_json = headers.get("x-seerr-async").is_some();
    if wants_json {
        return axum::Json(json!({ "appearance": appearance, "message": message })).into_response();
    }
    see_other(back, &[flash_cookie(appearance, message)])
}

pub async fn action(
    ctx: Ctx,
    Path(name): Path<String>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let back = safe_next(form.get("back").map(String::as_str));
    if ctx.viewer.user.is_none() {
        return see_other(&format!("/login?next={}", urlencoding::encode(&back)), &[]);
    }
    if !ctx.same_origin() {
        return see_other(&back, &[]);
    }
    let lang = ctx.lang().to_string();
    let lang = lang.as_str();
    let field = |k: &str| form.get(k).cloned().unwrap_or_default();
    let title = field("title");
    let tmdb_id = field("tmdbId");
    let media_type = field("mediaType");
    let id = field("id");
    let strong = |key: &str| t!(lang, key, title = title.as_str()).into_string();
    let plain = |key: &str| t!(lang, key).into_string();
    let (appearance, message) = match name.as_str() {
        "watchlist-add" => {
            let body = json!({ "tmdbId": tmdb_id.parse::<i64>().unwrap_or(0), "mediaType": media_type, "title": title });
            match ctx.api("POST", "/watchlist", Some(&body)).await {
                (200..=299, v) if !v.is_null() => {
                    ("success", strong("components.TitleCard.watchlistSuccess"))
                }
                (200..=299, _) => ("success", String::new()),
                _ => ("error", plain("components.TitleCard.watchlistError")),
            }
        }
        "watchlist-remove" => {
            let path = format!(
                "/watchlist/{tmdb_id}?mediaType={}",
                urlencoding::encode(&media_type)
            );
            match ctx.api("DELETE", &path, None).await {
                (204, _) => ("info", strong("components.TitleCard.watchlistDeleted")),
                (200..=299, _) => ("info", String::new()),
                _ => ("error", plain("components.TitleCard.watchlistError")),
            }
        }
        "blocklist-add" => {
            let result = if media_type == "collection" {
                ctx.api("POST", &format!("/blocklist/collection/{tmdb_id}"), None)
                    .await
            } else {
                let body = json!({
                    "tmdbId": tmdb_id.parse::<i64>().unwrap_or(0),
                    "mediaType": media_type,
                    "title": title,
                    "user": ctx.viewer.user.as_ref().map(|u| u.id),
                });
                ctx.api("POST", "/blocklist", Some(&body)).await
            };
            match result.0 {
                200..=299 => ("success", strong("i18n.blocklistSuccess")),
                412 => ("info", strong("i18n.blocklistDuplicateError")),
                _ => ("error", plain("i18n.blocklistError")),
            }
        }
        "blocklist-remove" => {
            let path = if media_type == "collection" {
                format!("/blocklist/collection/{tmdb_id}")
            } else {
                format!(
                    "/blocklist/{tmdb_id}?mediaType={}",
                    urlencoding::encode(&media_type)
                )
            };
            match ctx.api("DELETE", &path, None).await.0 {
                204 => ("success", strong("i18n.removeFromBlocklistSuccess")),
                _ => ("error", plain("i18n.blocklistError")),
            }
        }
        "request-approve" | "request-decline" => {
            let verb = name.trim_start_matches("request-");
            match ctx
                .api("POST", &format!("/request/{id}/{verb}"), None)
                .await
                .0
            {
                200..=299 => ("", String::new()),
                _ => ("error", plain("components.RequestCard.failedmodify")),
            }
        }
        "requests-approve" | "requests-decline" => {
            let verb = name.trim_start_matches("requests-");
            let calls = field("ids")
                .split(',')
                .filter(|i| i.parse::<i64>().is_ok())
                .map(|i| {
                    let path = format!("/request/{i}/{verb}");
                    let ctx = &ctx;
                    async move { ctx.api("POST", &path, None).await }
                })
                .collect::<Vec<_>>();
            let results = futures::future::join_all(calls).await;
            if results.iter().all(|(c, _)| (200..300).contains(c)) {
                ("", String::new())
            } else {
                ("error", plain("components.RequestCard.failedmodify"))
            }
        }
        "media-available" => {
            let is4k = field("is4k") == "true";
            let mut body = json!({ "is4k": is4k });
            // A series sends its seasons, leaving out the specials
            let seasons = field("seasons");
            if !seasons.is_empty() {
                let list: Vec<Value> = seasons
                    .split(',')
                    .filter_map(|n| n.parse::<i64>().ok())
                    .filter(|n| *n != 0)
                    .map(|n| json!({ "seasonNumber": n }))
                    .collect();
                body["seasons"] = json!(list);
            }
            ctx.api("POST", &format!("/media/{id}/available"), Some(&body))
                .await;
            ("", String::new())
        }
        "media-remove-file" => {
            let is4k = field("is4k") == "true";
            match ctx
                .api("DELETE", &format!("/media/{id}/file?is4k={is4k}"), None)
                .await
                .0
            {
                200..=299 | 404 => ("", String::new()),
                _ => (
                    "error",
                    plain("components.ManageSlideOver.removemediaerror"),
                ),
            }
        }
        "issue-comment" => {
            let message = field("message");
            let status = field("status");
            let mut result = ("", String::new());
            if status == "open" || status == "resolved" {
                result = match ctx
                    .api("POST", &format!("/issue/{id}/{status}"), None)
                    .await
                    .0
                {
                    200..=299 => (
                        "success",
                        plain("components.IssueDetails.toaststatusupdated"),
                    ),
                    _ => (
                        "error",
                        plain("components.IssueDetails.toaststatusupdatefailed"),
                    ),
                };
            }
            if !message.trim().is_empty() {
                ctx.api(
                    "POST",
                    &format!("/issue/{id}/comment"),
                    Some(&json!({ "message": message })),
                )
                .await;
            }
            result
        }
        "comment-edit" => {
            let body = json!({ "message": field("message") });
            let ok = (200..300).contains(
                &ctx.api("PUT", &format!("/issueComment/{id}"), Some(&body))
                    .await
                    .0,
            );
            match (field("description") == "1", ok) {
                (true, true) => (
                    "success",
                    plain("components.IssueDetails.toasteditdescriptionsuccess"),
                ),
                (true, false) => (
                    "error",
                    plain("components.IssueDetails.toasteditdescriptionfailed"),
                ),
                _ => ("", String::new()),
            }
        }
        "unlink-account" => {
            let account = field("account");
            let account = if account == "plex" {
                "plex"
            } else {
                "jellyfin"
            };
            match ctx
                .api(
                    "DELETE",
                    &format!("/user/{id}/settings/linked-accounts/{account}"),
                    None,
                )
                .await
                .0
            {
                200..=299 => ("", String::new()),
                _ => (
                    "error",
                    plain(
                        "components.UserProfile.UserSettings.UserLinkedAccountsSettings.deleteFailed",
                    ),
                ),
            }
        }
        "request-retry" => match ctx
            .api("POST", &format!("/request/{id}/retry"), None)
            .await
            .0
        {
            200..=299 => ("", String::new()),
            _ => ("error", plain("components.RequestCard.failedretry")),
        },
        "book-request" => {
            let body = json!({ "asin": field("asin"), "anotherRecording": field("anotherRecording") == "true" });
            match ctx.api("POST", "/book/request", Some(&body)).await {
                (200..=299, v) => {
                    let key = if v["status"] == 1 {
                        "pending"
                    } else {
                        "approved"
                    };
                    (
                        "success",
                        strong(&format!("components.Books.BookRequestButton.{key}")),
                    )
                }
                (_, v) => {
                    let reason = v["message"].as_str().unwrap_or("");
                    (
                        "error",
                        format!(
                            "{} {}",
                            strong("components.Books.BookRequestButton.failed"),
                            maud::html! { (reason) }.into_string()
                        )
                        .trim()
                        .to_string(),
                    )
                }
            }
        }
        "book-approve" | "book-decline" | "book-send-again" | "book-delete" => {
            let (method, path, key) = match name.as_str() {
                "book-approve" => ("POST", format!("/book/request/{id}/approve"), "approved"),
                "book-decline" => ("POST", format!("/book/request/{id}/decline"), "declined"),
                "book-send-again" => ("POST", format!("/book/request/{id}/approve"), "sent"),
                _ => ("DELETE", format!("/book/request/{id}"), "deleted"),
            };
            match ctx.api(method, &path, None).await {
                (200..=299, _) => (
                    "success",
                    strong(&format!("components.Books.BookRequestItem.{key}")),
                ),
                (_, v) => (
                    "error",
                    v["message"]
                        .as_str()
                        .map(|m| maud::html! { (m) }.into_string())
                        .unwrap_or_else(|| plain("components.Books.BookRequestItem.error")),
                ),
            }
        }
        "request-delete" => {
            ctx.api("DELETE", &format!("/request/{id}"), None).await;
            ("", String::new())
        }
        "request-remove-media" => match ctx.api("DELETE", &format!("/media/{id}"), None).await.0 {
            200..=299 => ("", String::new()),
            _ => (
                "error",
                plain("components.ManageSlideOver.clearmediadataerror"),
            ),
        },
        _ => ("error", String::new()),
    };
    if message.is_empty() {
        if ctx.headers.get("x-seerr-async").is_some() {
            return axum::Json(json!({ "appearance": appearance, "message": Value::Null }))
                .into_response();
        }
        return see_other(&back, &[]);
    }
    done(&ctx.headers, &back, appearance, &message)
}
