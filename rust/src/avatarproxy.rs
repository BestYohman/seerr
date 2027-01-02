//! /avatarproxy/<id>: Jellyfin and Emby users' pictures, through Seerr's cache.

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::error::ApiError;
use crate::settings::MediaServerType;
use crate::signin::{avatar_proxy, jellyfin_avatar_url};
use crate::state::AppRef;
use crate::user::{User, gravatar};

#[derive(Deserialize)]
pub struct Version {
    v: Option<String>,
}

pub async fn avatar(
    State(app): State<AppRef>,
    Path(id): Path<String>,
    Query(q): Query<Version>,
    headers: HeaderMap,
) -> Response {
    let valid = id.len() == 32 && id.chars().all(|c| matches!(c, 'a'..='f' | '0'..='9'));
    if !valid {
        let name = if app.settings.media_server() == MediaServerType::Jellyfin {
            "a Jellyfin"
        } else {
            "an Emby"
        };
        return ApiError::message(400, format!("Provided URL is not {name} avatar."))
            .into_response();
    }
    let user = User::find_by_jellyfin_id(&app.db, &id).await.ok().flatten();
    let fallback = gravatar(
        user.as_ref()
            .map(|u| u.email.as_str())
            .filter(|e| !e.is_empty())
            .unwrap_or("none"),
    );
    let proxy = avatar_proxy(&app);
    let image = if user.as_ref().is_some_and(|u| u.avatar_version.is_some()) {
        match proxy
            .get(&jellyfin_avatar_url(&app, &id), Some(&fallback))
            .await
        {
            Ok(image) if image.meta.extension == "json" => proxy.get(&fallback, None).await,
            other => other,
        }
    } else {
        proxy.get(&fallback, None).await
    };
    let Ok(image) = image else {
        return ApiError::message(500, "Failed to proxy avatar image.").into_response();
    };
    let etag = format!("\"{}\"", image.meta.etag);
    if q.v.is_none()
        && headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str())
    {
        return axum::http::StatusCode::NOT_MODIFIED.into_response();
    }
    (
        [
            (CONTENT_TYPE, format!("image/{}", image.meta.extension)),
            (CONTENT_LENGTH, image.bytes.len().to_string()),
            (
                CACHE_CONTROL,
                format!("public, max-age={}", image.meta.cur_revalidate),
            ),
            (ETAG, etag),
            (
                "OS-Cache-Key".parse().unwrap(),
                image.meta.cache_key.clone(),
            ),
            (
                "OS-Cache-Status".parse().unwrap(),
                if image.meta.cache_miss { "MISS" } else { "HIT" }.to_string(),
            ),
        ],
        Body::from(image.bytes),
    )
        .into_response()
}
