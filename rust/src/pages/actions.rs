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
        "request-retry" => match ctx
            .api("POST", &format!("/request/{id}/retry"), None)
            .await
            .0
        {
            200..=299 => ("", String::new()),
            _ => ("error", plain("components.RequestCard.failedretry")),
        },
        "request-delete" => {
            ctx.api("DELETE", &format!("/request/{id}"), None).await;
            ("", String::new())
        }
        "request-remove-media" => {
            ctx.api("DELETE", &format!("/media/{id}"), None).await;
            ("", String::new())
        }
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
