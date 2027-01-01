//! /api/v1/media: the titles Seerr knows, changing their status, removing
//! them or their files, and Tautulli watch data.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::Body;
use super::common::Query;
use crate::auth::Viewer;
use crate::entity::media::{Media, MediaStatus};
use crate::entity::season::Season;
use crate::entity::{count, find, select};
use crate::error::{ApiError, ApiResult};
use crate::permissions::Permission;
use crate::requests::{media_json, save_media};
use crate::servers::servarr::Servarr;
use crate::servers::tautulli::Tautulli;
use crate::state::AppRef;
use crate::user::User;

fn id_of(text: &str) -> i64 {
    text.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0)
}

pub async fn list(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let take = q.i64("take").unwrap_or(20);
    let skip = q.i64("skip").unwrap_or(0);
    let status = match q.str("filter").as_deref() {
        Some("available") => Some("= 5"),
        Some("partial") => Some("= 4"),
        Some("allavailable") => Some("IN (5, 4)"),
        Some("processing") => Some("= 3"),
        Some("pending") => Some("= 2"),
        _ => None,
    };
    let sort = q.str("sort");
    let order = match sort.as_deref() {
        Some("modified") => r#""updatedAt" DESC"#,
        Some("mediaAdded") => r#""mediaAddedAt" DESC"#,
        _ => r#""id" DESC"#,
    };
    let mut conditions = Vec::new();
    if let Some(s) = status {
        conditions.push(format!(r#""status" {s}"#));
    }
    if sort.as_deref() == Some("mediaAdded") {
        conditions.push(r#""mediaAddedAt" IS NOT NULL"#.to_string());
    }
    let filter = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };
    let total = count(
        &app.db,
        &format!(r#"SELECT COUNT(*) FROM "media" {filter}"#),
        &[],
    )
    .await
    .map_err(|e| ApiError::message(500, e.to_string()))?;
    let rows: Vec<Media> = select(
        &app.db,
        &format!(r#"SELECT * FROM "media" {filter} ORDER BY {order} LIMIT $1 OFFSET $2"#),
        &[json!(take), json!(skip)],
    )
    .await
    .map_err(|e| ApiError::message(500, e.to_string()))?;
    let mut results = Vec::with_capacity(rows.len());
    for m in &rows {
        results.push(Value::Object(media_json(&app, m).await));
    }
    let pages = if take > 0 {
        (total as f64 / take as f64).ceil() as i64
    } else {
        0
    };
    let page = if take > 0 {
        (skip as f64 / take as f64).ceil() as i64 + 1
    } else {
        1
    };
    Ok(Json(
        json!({ "pageInfo": { "pages": pages, "pageSize": take, "results": total, "page": page }, "results": results }),
    ))
}

fn set(media: &mut Media, is4k: bool, status: MediaStatus) {
    if is4k {
        media.status4k = status as i64;
    } else {
        media.status = status as i64;
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => s == "true",
        _ => false,
    }
}

pub async fn set_status(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path((id, status)): Path<(String, String)>,
    body: Body,
) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::ManageRequests)?;
    let Some(mut media) = find::<Media>(&app.db, id_of(&id)).await? else {
        return Err(ApiError::message(404, "Media does not exist."));
    };
    let is4k = truthy(&body.0["is4k"]);
    let mut seasons = media.seasons(&app.db).await?;
    match status.as_str() {
        "available" => {
            set(&mut media, is4k, MediaStatus::Available);
            if !media.is_movie() {
                for expected in body.0["seasons"].as_array().cloned().unwrap_or_default() {
                    let number = expected["seasonNumber"].as_i64().unwrap_or(0);
                    let index = match seasons.iter().position(|s| s.season_number == number) {
                        Some(i) => i,
                        None => {
                            seasons.push(Season {
                                season_number: number,
                                status: MediaStatus::Unknown as i64,
                                status4k: MediaStatus::Unknown as i64,
                                ..Default::default()
                            });
                            seasons.len() - 1
                        }
                    };
                    if is4k {
                        seasons[index].status4k = MediaStatus::Available as i64;
                    } else {
                        seasons[index].status = MediaStatus::Available as i64;
                    }
                }
            }
        }
        "partial" => {
            if media.is_movie() {
                return Err(ApiError::message(
                    400,
                    "Only series can be set to be partially available",
                ));
            }
            set(&mut media, is4k, MediaStatus::PartiallyAvailable);
        }
        "processing" => set(&mut media, is4k, MediaStatus::Processing),
        "pending" => set(&mut media, is4k, MediaStatus::Pending),
        "unknown" => set(&mut media, is4k, MediaStatus::Unknown),
        _ => {}
    }
    save_media(&app, &mut media, Some(&mut seasons)).await?;
    Ok(Json(Value::Object(media_json(&app, &media).await)))
}

pub async fn remove(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    viewer.needs(Permission::ManageRequests)?;
    let fail = |e: anyhow::Error| {
        tracing::error!(
            label = "API",
            "Something went wrong fetching media in delete request: {e}"
        );
        ApiError::message(500, "Failed to delete media")
    };
    let Some(mut media) = find::<Media>(&app.db, id_of(&id)).await.map_err(fail)? else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    if media.status == MediaStatus::Blocklisted as i64 {
        media.reset_service_data(None);
        save_media(&app, &mut media, None).await.map_err(fail)?;
    } else {
        crate::entity::delete::<Media>(&app.db, media.id)
            .await
            .map_err(fail)?;
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn remove_file(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Response> {
    viewer.needs(Permission::ManageRequests)?;
    let fail = |e: anyhow::Error| {
        tracing::error!(
            label = "API",
            "Something went wrong fetching media in delete request: {e}"
        );
        ApiError::message(500, "Failed to delete media file")
    };
    let Some(mut media) = find::<Media>(&app.db, id_of(&id)).await.map_err(fail)? else {
        return Err(ApiError::message(404, "Media not found"));
    };
    let is4k = q.str("is4k").as_deref() == Some("true");
    let movie = media.is_movie();
    let list = app
        .settings
        .value(if movie { "/radarr" } else { "/sonarr" })
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut server = list
        .iter()
        .find(|s| {
            s["isDefault"].as_bool() == Some(true) && s["is4k"].as_bool().unwrap_or(false) == is4k
        })
        .cloned();
    let specific = if is4k {
        media.service_id4k
    } else {
        media.service_id
    };
    if let Some(sid) = specific.filter(|s| *s >= 0)
        && server.as_ref().and_then(|s| s["id"].as_i64()) != Some(sid)
    {
        server = list.iter().find(|s| s["id"].as_i64() == Some(sid)).cloned();
    }
    let Some(server) = server else {
        let name = format!(
            "{}{}",
            if is4k { "4K " } else { "" },
            if movie { "Radarr" } else { "Sonarr" }
        );
        tracing::warn!(
            label = "Media Request",
            "There is no default {name} server configured"
        );
        return Err(ApiError::message(
            409,
            format!("No {name} server configured to delete media files"),
        ));
    };
    let timeout = app.settings.i64("/network/apiRequestTimeout");
    let mut seasons = media.seasons(&app.db).await.map_err(fail)?;
    if movie {
        Servarr::radarr(&app.http, &server, timeout)
            .remove_movie(media.tmdb_id)
            .await
            .map_err(fail)?;
    } else {
        let show = crate::api::common::tmdb(&app)
            .tv(media.tmdb_id, None)
            .await
            .map_err(fail)?;
        let Some(tvdb) = show["external_ids"]["tvdb_id"].as_i64().or(media.tvdb_id) else {
            return Err(fail(anyhow::anyhow!("TVDB ID not found")));
        };
        Servarr::sonarr(&app.http, &server, timeout)
            .remove_series(tvdb)
            .await
            .map_err(fail)?;
        for s in seasons.iter_mut() {
            if is4k {
                s.status4k = MediaStatus::Deleted as i64;
            } else {
                s.status = MediaStatus::Deleted as i64;
            }
        }
    }
    set(&mut media, is4k, MediaStatus::Deleted);
    media.reset_service_data(Some(is4k));
    save_media(&app, &mut media, Some(&mut seasons))
        .await
        .map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn watch_block(app: &AppRef, tautulli: &Tautulli, key: &str) -> anyhow::Result<Value> {
    let stats = tautulli.media_watch_stats(key).await?;
    let watchers = tautulli.media_watch_users(key).await?;
    let mut ids: Vec<Value> = watchers
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|u| u["user_id"].clone())
        .collect();
    if ids.is_empty() {
        ids.push(json!(-1));
    }
    let users = User::list(
        &app.db,
        &format!(
            r#"WHERE "user"."plexId" IN ({})"#,
            crate::entity::placeholders(1, ids.len())
        ),
        &ids,
    )
    .await?;
    let plays = |days: i64| {
        stats
            .as_array()
            .and_then(|l| l.iter().find(|i| i["query_days"].as_i64() == Some(days)))
            .and_then(|i| i["total_plays"].as_i64())
            .unwrap_or(0)
    };
    Ok(json!({
        "users": users.iter().map(User::json).collect::<Vec<_>>(),
        "playCount": plays(0),
        "playCount7Days": plays(7),
        "playCount30Days": plays(30),
    }))
}

pub async fn watch_data(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::Admin)?;
    let settings = app.settings.value("/tautulli");
    let configured = settings["hostname"].as_str().is_some_and(|h| !h.is_empty())
        && settings["port"].as_i64().unwrap_or(0) != 0
        && settings["apiKey"].as_str().is_some_and(|k| !k.is_empty());
    if !configured {
        return Err(ApiError::message(404, "Tautulli API not configured."));
    }
    let Some(media) = find::<Media>(&app.db, id_of(&id)).await? else {
        return Err(ApiError::message(404, "Media does not exist."));
    };
    let tautulli = Tautulli::new(&app.http, &settings);
    let fail = |e: anyhow::Error| {
        tracing::error!(
            label = "API",
            "Something went wrong fetching media watch data: {e}"
        );
        ApiError::message(500, "Failed to fetch watch data.")
    };
    let mut out = serde_json::Map::new();
    if let Some(key) = media.rating_key.as_deref().filter(|k| !k.is_empty()) {
        out.insert(
            "data".into(),
            watch_block(&app, &tautulli, key).await.map_err(fail)?,
        );
    }
    if let Some(key) = media.rating_key4k.as_deref().filter(|k| !k.is_empty()) {
        out.insert(
            "data4k".into(),
            watch_block(&app, &tautulli, key).await.map_err(fail)?,
        );
    }
    Ok(Json(Value::Object(out)))
}
