//! /api/v1/request: listing, making, changing, approving and removing requests.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use super::Body;
use super::common::Query;
use crate::auth::Viewer;
use crate::entity::media::{Media, MediaStatus};
use crate::entity::media_request::{MediaRequest, RequestStatus};
use crate::entity::season::SeasonRequest;
use crate::entity::{count, find, find_where, save, select};
use crate::error::{ApiError, ApiResult};
use crate::permissions::Permission;
use crate::requests::{
    self, RequestBody, RequestError, lock_for, quota, remove_request, request_json, save_request,
    seasons_of,
};
use crate::servers::servarr::Servarr;
use crate::state::AppRef;
use crate::user::User;

fn id_of(text: &str) -> i64 {
    text.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0)
}

fn opt_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

fn tags_of(v: &Value) -> Option<Vec<i64>> {
    v.as_array().map(|l| l.iter().filter_map(opt_i64).collect())
}

/// The body of a new request, as Seerr reads it
pub fn body_of(v: &Value) -> RequestBody {
    RequestBody {
        media_type: v["mediaType"].as_str().unwrap_or("").to_string(),
        media_id: opt_i64(&v["mediaId"]).unwrap_or(0),
        tvdb_id: opt_i64(&v["tvdbId"]),
        seasons: match &v["seasons"] {
            Value::Array(l) => Some(l.iter().filter_map(opt_i64).collect()),
            _ => None,
        },
        is4k: v["is4k"].as_bool().unwrap_or(false),
        server_id: opt_i64(&v["serverId"]),
        profile_id: opt_i64(&v["profileId"]),
        root_folder: v["rootFolder"].as_str().map(str::to_string),
        language_profile_id: opt_i64(&v["languageProfileId"]),
        tags: tags_of(&v["tags"]),
        user_id: opt_i64(&v["userId"]),
        ignore_quota: false,
    }
}

/// The profiles of every Radarr or Sonarr server; None for servers that did not answer
async fn profiles(app: &AppRef, radarr: bool) -> Vec<(i64, String, Option<Value>)> {
    let list = app
        .settings
        .value(if radarr { "/radarr" } else { "/sonarr" })
        .as_array()
        .cloned()
        .unwrap_or_default();
    let timeout = app.settings.i64("/network/apiRequestTimeout");
    let found = futures::future::join_all(list.iter().map(|s| async move {
        let client = if radarr {
            Servarr::radarr(&app.http, s, timeout)
        } else {
            Servarr::sonarr(&app.http, s, timeout)
        };
        client.profiles().await.ok()
    }))
    .await;
    list.iter()
        .zip(found)
        .map(|(s, p)| {
            let id = s["id"].as_i64().unwrap_or(0);
            let name = s["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{} {id}", if radarr { "Radarr" } else { "Sonarr" }));
            (id, name, p)
        })
        .collect()
}

pub async fn list(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    let user = viewer.user()?;
    let take = q.i64("take").unwrap_or(10);
    let skip = q.i64("skip").unwrap_or(0);
    let requested_by = q.i64("requestedBy").filter(|id| *id != 0);
    let media_type = q.text("mediaType").unwrap_or_else(|| "all".into());
    let filter = q.str("filter").unwrap_or_default();
    let statuses = match filter.as_str() {
        "approved" | "processing" => "2",
        "pending" => "1",
        "unavailable" => "1, 2",
        "failed" => "4",
        "completed" | "available" | "deleted" => "5",
        _ => "1, 2, 3, 4, 5",
    };
    let media_statuses = match filter.as_str() {
        "available" => "5",
        "processing" | "unavailable" => "1, 2, 3, 4",
        "deleted" => "7",
        _ => "1, 2, 3, 4, 5, 7",
    };
    let sort = match q.str("sort").as_deref() {
        Some("modified") => r#"r."updatedAt""#,
        Some("added") => r#"r."createdAt""#,
        _ => r#"r."id""#,
    };
    let direction = if q.str("sortDirection").as_deref() == Some("asc") {
        "ASC"
    } else {
        "DESC"
    };
    let mut conditions = vec![
        format!(r#"r."status" IN ({statuses})"#),
        format!(
            r#"((r."is4k" = false AND m."status" IN ({media_statuses})) OR (r."is4k" = true AND m."status4k" IN ({media_statuses})))"#
        ),
    ];
    let mut values = Vec::new();
    if !user.has_any(&[Permission::ManageRequests, Permission::RequestView]) {
        if requested_by.is_some_and(|id| id != user.id) {
            return Err(ApiError::message(
                403,
                "You do not have permission to view this user's requests.",
            ));
        }
        values.push(json!(user.id));
        conditions.push(format!(r#"r."requestedById" = ${}"#, values.len()));
    } else if let Some(id) = requested_by {
        values.push(json!(id));
        conditions.push(format!(r#"r."requestedById" = ${}"#, values.len()));
    }
    if media_type == "movie" || media_type == "tv" {
        values.push(json!(media_type));
        conditions.push(format!(r#"r."type" = ${}"#, values.len()));
    }
    let filter_sql = conditions.join(" AND ");
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let total = count(&app.db, &format!(r#"SELECT COUNT(*) FROM "media_request" r LEFT JOIN "media" m ON m."id" = r."mediaId" WHERE {filter_sql}"#), &values).await.map_err(fail)?;
    let mut page_values = values.clone();
    page_values.push(json!(take));
    page_values.push(json!(skip));
    let sql = format!(
        r#"SELECT r.* FROM "media_request" r LEFT JOIN "media" m ON m."id" = r."mediaId" WHERE {filter_sql} ORDER BY {sort} {direction}, r."id" {direction} LIMIT ${} OFFSET ${}"#,
        values.len() + 1,
        values.len() + 2
    );
    let rows: Vec<MediaRequest> = select(&app.db, &sql, &page_values).await.map_err(fail)?;
    let (sonarr, radarr) = tokio::join!(profiles(&app, false), profiles(&app, true));
    let manage = user.has_permission(Permission::ManageRequests);
    let mut results = Vec::with_capacity(rows.len());
    for r in &rows {
        let mut j = requests::list_shape(request_json(&app, r).await);
        let servers = if r.kind == "movie" { &radarr } else { &sonarr };
        let profile = servers
            .iter()
            .find(|(id, _, _)| Some(*id) == r.server_id)
            .and_then(|(_, _, p)| p.as_ref())
            .and_then(|p| {
                p.as_array()
                    .and_then(|l| l.iter().find(|x| x["id"].as_i64() == r.profile_id))
            })
            .and_then(|p| p["name"].as_str().map(str::to_string));
        if let Some(o) = j.as_object_mut() {
            if let Some(name) = profile {
                o.insert("profileName".into(), json!(name));
            }
            if manage {
                let service = if r.is4k {
                    j_media(o, "serviceId4k")
                } else {
                    j_media(o, "serviceId")
                };
                o.insert(
                    "canRemove".into(),
                    json!(
                        service.is_some() && servers.iter().any(|(id, _, _)| Some(*id) == service)
                    ),
                );
            }
        }
        results.push(j);
    }
    let errors = |list: &[(i64, String, Option<Value>)]| -> Vec<Value> {
        list.iter()
            .filter(|(_, _, p)| p.is_none())
            .map(|(id, name, _)| json!({ "id": id, "name": name }))
            .collect()
    };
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
    Ok(Json(json!({
        "pageInfo": { "pages": pages, "pageSize": take, "results": total, "page": page },
        "results": results,
        "serviceErrors": { "radarr": errors(&radarr), "sonarr": errors(&sonarr) },
    })))
}

fn j_media(o: &Map<String, Value>, key: &str) -> Option<i64> {
    o.get("media").and_then(|m| m[key].as_i64())
}

/// The HTTP answer for a request that could not be made
pub fn request_error(e: RequestError) -> ApiError {
    match e {
        RequestError::Permission(m) | RequestError::Quota(m) | RequestError::Blocklisted(m) => {
            ApiError::message(403, m)
        }
        RequestError::Duplicate(m) => ApiError::message(409, m),
        RequestError::NoSeasons(m) => ApiError::message(202, m),
        RequestError::NotFound(m) | RequestError::Other(m) => ApiError::message(500, m),
    }
}

pub async fn create(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult<Response> {
    let Some(user) = viewer.user.as_ref() else {
        viewer.user()?;
        return Err(ApiError::message(
            401,
            "You must be logged in to request media.",
        ));
    };
    let (request, media) = requests::request_and_media(&app, body_of(&body.0), user, false)
        .await
        .map_err(request_error)?;
    let media = requests::media_json(&app, &media).await;
    Ok((
        StatusCode::CREATED,
        Json(requests::created_shape(
            request_json(&app, &request).await,
            Some(media),
        )),
    )
        .into_response())
}

pub async fn counts(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let base =
        r#"SELECT COUNT(*) FROM "media_request" r INNER JOIN "media" m ON m."id" = r."mediaId""#;
    let n = |condition: &str| {
        let sql = if condition.is_empty() {
            base.to_string()
        } else {
            format!("{base} WHERE {condition}")
        };
        let app = app.clone();
        async move { count(&app.db, &sql, &[]).await }
    };
    let fail = |_| ApiError::message(500, "Unable to retrieve request counts.");
    Ok(Json(json!({
        "total": n("").await.map_err(fail)?,
        "movie": n(r#"r."type" = 'movie'"#).await.map_err(fail)?,
        "tv": n(r#"r."type" = 'tv'"#).await.map_err(fail)?,
        "pending": n(r#"r."status" = 1"#).await.map_err(fail)?,
        "approved": n(r#"r."status" = 2"#).await.map_err(fail)?,
        "declined": n(r#"r."status" = 3"#).await.map_err(fail)?,
        "processing": n(r#"r."status" = 2 AND ((r."is4k" = false AND m."status" != 5) OR (r."is4k" = true AND m."status4k" != 5))"#).await.map_err(fail)?,
        "available": n(r#"r."status" = 2 AND ((r."is4k" = false AND m."status" = 5) OR (r."is4k" = true AND m."status4k" = 5))"#).await.map_err(fail)?,
        "completed": n(r#"r."status" = 5"#).await.map_err(fail)?,
    })))
}

pub async fn get_one(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = viewer.user()?;
    let Some(request) = find::<MediaRequest>(&app.db, id_of(&id))
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "Request not found."));
    };
    if request.requested_by_id != Some(user.id)
        && !user.has_any(&[Permission::ManageRequests, Permission::RequestView])
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this request.",
        ));
    }
    Ok(Json(request_json(&app, &request).await))
}

pub async fn update(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let user = viewer.user()?.clone();
    let request_id = id_of(&id);
    let lock = lock_for(format!("request:{request_id}"));
    let _g = lock.lock().await;
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let Some(mut request) = find::<MediaRequest>(&app.db, request_id)
        .await
        .map_err(fail)?
    else {
        return Err(ApiError::message(404, "Request not found."));
    };
    let owner = request.requested_by_id;
    if (owner != Some(user.id)
        || (request.kind != "tv" && !user.has_permission(Permission::RequestAdvanced)))
        && !user.has_permission(Permission::ManageRequests)
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this request.",
        ));
    }
    if request.status != RequestStatus::Pending as i64 {
        return Err(ApiError::message(
            409,
            "Only pending requests can be modified.",
        ));
    }
    let b = &body.0;
    let wanted_user = opt_i64(&b["userId"]).filter(|id| *id != 0);
    let mut request_user = User::find(&app.db, owner.unwrap_or(0))
        .await
        .map_err(fail)?
        .ok_or_else(|| ApiError::message(500, "User not found."))?;
    if let Some(uid) = wanted_user {
        if Some(uid) != owner
            && !crate::permissions::has(
                &[Permission::ManageUsers, Permission::ManageRequests],
                user.permissions,
                crate::permissions::Check::And,
            )
        {
            return Err(ApiError::message(
                403,
                "You do not have permission to modify the request user.",
            ));
        }
        request_user = User::find(&app.db, uid)
            .await
            .map_err(fail)?
            .ok_or_else(|| {
                ApiError::message(
                    500,
                    "Could not find any entity of type \"User\" matching the given criteria.",
                )
            })?;
    }
    let owner_changing = Some(request_user.id) != owner;
    let user_lock = lock_for(format!("user:{}", request_user.id));
    let _u = user_lock.lock().await;
    if request.kind == "movie" {
        if owner_changing
            && !request.ignore_quota
            && quota(&app, &request_user).await["movie"]["restricted"].as_bool() == Some(true)
        {
            return Err(ApiError::message(403, "Movie Quota exceeded."));
        }
        request.server_id = opt_i64(&b["serverId"]);
        request.profile_id = opt_i64(&b["profileId"]);
        request.root_folder = b["rootFolder"].as_str().map(str::to_string);
        request.tags = requests::tags_text(&tags_of(&b["tags"]));
        request.requested_by_id = Some(request_user.id);
        save_request(&app, &mut request).await.map_err(fail)?;
        return Ok(Json(request_json(&app, &request).await));
    }
    if user.has_any(&[Permission::ManageRequests, Permission::RequestAdvanced]) {
        request.server_id = opt_i64(&b["serverId"]);
        request.profile_id = opt_i64(&b["profileId"]);
        request.root_folder = b["rootFolder"].as_str().map(str::to_string);
        request.language_profile_id = opt_i64(&b["languageProfileId"]);
        request.tags = requests::tags_text(&tags_of(&b["tags"]));
    }
    request.requested_by_id = Some(request_user.id);
    let wanted: Vec<i64> = b["seasons"]
        .as_array()
        .map(|l| l.iter().filter_map(opt_i64).collect())
        .unwrap_or_default();
    if wanted.is_empty() {
        return Err(ApiError::message(
            400,
            "Missing seasons. If you want to cancel a series request, use the DELETE method.",
        ));
    }
    let Some(media) = find::<Media>(&app.db, request.media_id.unwrap_or(0))
        .await
        .map_err(fail)?
    else {
        return Err(ApiError::message(500, "Media not found"));
    };
    let media_lock = lock_for(format!("media:tv:{}", media.tmdb_id));
    let _m = media_lock.lock().await;
    let others: Vec<MediaRequest> = find_where(
        &app.db,
        r#""mediaId" = $1 AND "is4k" = $2 AND "id" != $3 AND "status" NOT IN (3, 5)"#,
        &[json!(media.id), json!(request.is4k), json!(request.id)],
    )
    .await
    .map_err(fail)?;
    let mut existing = Vec::new();
    for r in &others {
        existing.extend(seasons_of(&app, r.id).await.iter().map(|s| s.season_number));
    }
    let current_rows = seasons_of(&app, request.id).await;
    // Seerr counts the seasons when it loads the request, so its answer keeps
    // the count from before the change
    let count_before = current_rows.len();
    let current: Vec<i64> = current_rows.iter().map(|s| s.season_number).collect();
    let covered: Vec<i64> = media
        .seasons(&app.db)
        .await
        .map_err(fail)?
        .iter()
        .filter(|s| {
            let st = if request.is4k { s.status4k } else { s.status };
            st != MediaStatus::Unknown as i64 && st != MediaStatus::Deleted as i64
        })
        .map(|s| s.season_number)
        .filter(|n| !current.contains(n))
        .collect();
    let filtered: Vec<i64> = wanted
        .iter()
        .copied()
        .filter(|n| !existing.contains(n))
        .collect();
    let kept: Vec<i64> = filtered
        .iter()
        .copied()
        .filter(|n| current.contains(n))
        .collect();
    let new: Vec<i64> = filtered
        .iter()
        .copied()
        .filter(|n| !current.contains(n) && !covered.contains(n))
        .collect();
    let resulting = (kept.len() + new.len()) as i64;
    if resulting == 0 {
        return Err(ApiError::message(202, "No seasons available to request"));
    }
    if !request.ignore_quota {
        let q = quota(&app, &request_user).await;
        let days = q["tv"]["days"].as_i64().unwrap_or(0);
        let window =
            crate::db::format_time(time::OffsetDateTime::now_utc() - time::Duration::days(days));
        let counted = !owner_changing && (days == 0 || request.created_at > window);
        let prior = if counted { current.len() as i64 } else { 0 };
        let required = resulting - prior;
        if q["tv"]["limit"].as_i64().unwrap_or(0) != 0
            && required > q["tv"]["remaining"].as_i64().unwrap_or(0)
        {
            return Err(ApiError::message(403, "Series Quota exceeded."));
        }
    }
    for s in current_rows
        .iter()
        .filter(|s| !kept.contains(&s.season_number))
    {
        crate::entity::delete::<SeasonRequest>(&app.db, s.id)
            .await
            .map_err(fail)?;
    }
    for n in &new {
        let mut s = SeasonRequest {
            season_number: *n,
            status: RequestStatus::Pending as i64,
            request_id: Some(request.id),
            ..Default::default()
        };
        save(&app.db, &mut s).await.map_err(fail)?;
    }
    save_request(&app, &mut request).await.map_err(fail)?;
    let mut out = request_json(&app, &request).await;
    if let Some(o) = out.as_object_mut() {
        o.insert("seasonCount".into(), json!(count_before));
    }
    Ok(Json(out))
}

pub async fn remove(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = viewer.user()?;
    let request_id = id_of(&id);
    let lock = lock_for(format!("request:{request_id}"));
    let _g = lock.lock().await;
    let Some(request) = find::<MediaRequest>(&app.db, request_id)
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "Request not found."));
    };
    if !user.has_permission(Permission::ManageRequests)
        && (request.requested_by_id != Some(user.id)
            || request.status != RequestStatus::Pending as i64)
    {
        return Err(ApiError::message(
            401,
            "You do not have permission to delete this request.",
        ));
    }
    remove_request(&app, &request)
        .await
        .map_err(|_| ApiError::message(404, "Request not found."))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn retry(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs(Permission::ManageRequests)?;
    let request_id = id_of(&id);
    let lock = lock_for(format!("request:{request_id}"));
    let _g = lock.lock().await;
    let Some(mut request) = find::<MediaRequest>(&app.db, request_id)
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "Request not found."));
    };
    if request.status != RequestStatus::Failed as i64 {
        return Err(ApiError::message(
            409,
            "Only failed requests can be retried.",
        ));
    }
    request.status = RequestStatus::Approved as i64;
    request.modified_by_id = Some(user.id);
    save_request(&app, &mut request)
        .await
        .map_err(|_| ApiError::message(404, "Request not found."))?;
    Ok(Json(request_json(&app, &request).await))
}

pub async fn set_status(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path((id, status)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs(Permission::ManageRequests)?;
    let request_id = id_of(&id);
    let lock = lock_for(format!("request:{request_id}"));
    let _g = lock.lock().await;
    let Some(mut request) = find::<MediaRequest>(&app.db, request_id)
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "Request not found."));
    };
    let new = match status.as_str() {
        "approve" => RequestStatus::Approved,
        "decline" => RequestStatus::Declined,
        _ => return Err(ApiError::message(400, "Status must be approve or decline.")),
    };
    if request.status != RequestStatus::Pending as i64 {
        return Err(ApiError::message(
            409,
            "Only pending requests can be approved or declined.",
        ));
    }
    // The media in the answer is the one loaded with the request, before the
    // change moved its status on
    let media_before = request_json(&app, &request).await.get("media").cloned();
    request.status = new as i64;
    request.modified_by_id = Some(user.id);
    save_request(&app, &mut request)
        .await
        .map_err(|_| ApiError::message(404, "Request not found."))?;
    let mut out = request_json(&app, &request).await;
    if let (Some(o), Some(media)) = (out.as_object_mut(), media_before) {
        o.insert("media".into(), media);
    }
    Ok(Json(out))
}
