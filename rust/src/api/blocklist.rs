//! /api/v1/blocklist (and the old /blacklist): titles hidden from everyone.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::Body;
use super::common::{Query, api_locale, tmdb};
use crate::auth::Viewer;
use crate::entity::blocklist::{self, Blocklist};
use crate::entity::media::{Media, MediaStatus};
use crate::entity::{count, delete, find_one, save, select};
use crate::error::{ApiError, ApiResult};
use crate::permissions::Permission;
use crate::requests::save_media;
use crate::state::AppRef;
use crate::user::User;

fn not_found(kind: &str, tmdb_id: i64, media_type: &str) -> ApiError {
    let criteria = json!({ "where": { "tmdbId": tmdb_id, "mediaType": media_type } });
    ApiError::message(404, crate::error::entity_not_found(kind, &criteria))
}

pub async fn entry_json(app: &AppRef, b: &Blocklist) -> Value {
    let mut m = b.json();
    let user = match b.user_id {
        Some(id) => User::find(&app.db, id).await.ok().flatten(),
        None => None,
    };
    m.insert("user".into(), user.map(|u| u.json()).unwrap_or(Value::Null));
    Value::Object(m)
}

pub async fn list(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    viewer.needs_any(&[Permission::ManageBlocklist, Permission::ViewBlocklist])?;
    // blocklistGet: take, skip, search and filter, checked as zod does
    let raw = Value::Object(q.0.clone());
    let mut check = super::zod::Check::default();
    let take = check.whole(&raw, "take", 25, 0, false);
    let skip = check.whole(&raw, "skip", 0, 0, true);
    check.one_of(&raw, "filter", &["all", "manual", "blocklistedTags"], true);
    check.finish()?;
    let (take, skip) = (take.unwrap_or(25), skip.unwrap_or(0));
    let mut filter = "1 = 1".to_string();
    let mut values = Vec::new();
    match q.str("filter").as_deref() {
        Some("manual") => filter.push_str(r#" AND "blocklistedTags" IS NULL"#),
        Some("blocklistedTags") => filter.push_str(r#" AND "blocklistedTags" IS NOT NULL"#),
        _ => {}
    }
    if let Some(search) = q.text("search") {
        values.push(json!(format!("%{search}%")));
        filter.push_str(r#" AND "title" LIKE $1"#);
    }
    let fail = |_| ApiError::message(500, "Unable to retrieve blocklisted items.");
    let total = count(
        &app.db,
        &format!(r#"SELECT COUNT(*) FROM "blocklist" WHERE {filter}"#),
        &values,
    )
    .await
    .map_err(fail)?;
    let mut page = values.clone();
    page.push(json!(take));
    page.push(json!(skip));
    let rows: Vec<Blocklist> = select(&app.db, &format!(r#"SELECT * FROM "blocklist" WHERE {filter} ORDER BY "createdAt" DESC LIMIT ${} OFFSET ${}"#, values.len() + 1, values.len() + 2), &page).await.map_err(fail)?;
    let mut results = Vec::new();
    for b in &rows {
        results.push(entry_json(&app, b).await);
    }
    Ok(Json(json!({
        "pageInfo": { "pages": (total as f64 / take as f64).ceil() as i64, "pageSize": take, "results": total, "page": (skip as f64 / take as f64).ceil() as i64 + 1 },
        "results": results,
    })))
}

fn media_type(q: &Query) -> Result<String, ApiError> {
    match q.str("mediaType").as_deref() {
        Some(t @ ("movie" | "tv")) => Ok(t.to_string()),
        _ => Err(ApiError::message(
            400,
            "Invalid or missing mediaType query parameter.",
        )),
    }
}

pub async fn get_one(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::ManageBlocklist)?;
    let kind = media_type(&q)?;
    let tmdb_id = id.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0);
    let found: Option<Blocklist> = find_one(
        &app.db,
        r#""tmdbId" = $1 AND "mediaType" = $2"#,
        &[json!(tmdb_id), json!(kind)],
    )
    .await
    .map_err(|e| ApiError::message(500, e.to_string()))?;
    match found {
        Some(b) => Ok(Json(Value::Object(b.json()))),
        None => Err(not_found("Blocklist", tmdb_id, &kind)),
    }
}

fn number(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_f64().map(|f| f as i64),
        Value::String(s) if !s.trim().is_empty() => s.trim().parse::<f64>().ok().map(|f| f as i64),
        Value::Bool(b) => Some(*b as i64),
        Value::Null => Some(0),
        _ => None,
    }
}

pub async fn add(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult<Response> {
    viewer.needs(Permission::ManageBlocklist)?;
    let b = &body.0;
    // blocklistAdd, checked as zod does
    let mut check = super::zod::Check::default();
    let tmdb_id = check.number(b, "tmdbId");
    let kind = check.one_of(b, "mediaType", &["movie", "tv"], false);
    let user = check.number(b, "user");
    check.finish()?;
    let (Some(tmdb_id), Some(kind), Some(user)) = (tmdb_id, kind, user) else {
        return Err(ApiError::message(500, "Something went wrong."));
    };
    let (tmdb_id, user) = (tmdb_id as i64, user as i64);
    let exists: Option<Blocklist> = find_one(
        &app.db,
        r#""tmdbId" = $1 AND "mediaType" = $2"#,
        &[json!(tmdb_id), json!(kind)],
    )
    .await
    .map_err(|e| ApiError::message(500, e.to_string()))?;
    if exists.is_some() {
        return Err(ApiError::message(412, "Item already blocklisted"));
    }
    let title = match &b["title"] {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    };
    let user_id = if user > 0 { Some(user) } else { None };
    blocklist::add(
        &app,
        &kind,
        title,
        tmdb_id,
        b["blocklistedTags"].as_str().map(str::to_string),
        user_id,
    )
    .await
    .map_err(|e| ApiError::message(500, e.to_string()))?;
    Ok(StatusCode::CREATED.into_response())
}

pub async fn add_collection(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = viewer.needs(Permission::ManageBlocklist)?;
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let collection = tmdb(&app)
        .collection(
            id.trim().parse().unwrap_or(0),
            Some(&api_locale(&app, &viewer)),
        )
        .await
        .map_err(fail)?;
    let mut seen = std::collections::HashSet::new();
    let parts: Vec<Value> = collection["parts"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| seen.insert(p["id"].as_i64().unwrap_or(0)))
        .collect();
    for part in parts {
        let tmdb_id = part["id"].as_i64().unwrap_or(0);
        let existing: Option<Blocklist> = find_one(
            &app.db,
            r#""tmdbId" = $1 AND "mediaType" = 'movie'"#,
            &[json!(tmdb_id)],
        )
        .await
        .map_err(fail)?;
        if existing.is_some() {
            continue;
        }
        let mut entry = Blocklist {
            tmdb_id,
            media_type: "movie".into(),
            title: part["title"].as_str().map(str::to_string),
            user_id: Some(user.id),
            ..Default::default()
        };
        save(&app.db, &mut entry).await.map_err(fail)?;
        let mut media = Media::by_tmdb(&app.db, tmdb_id, "movie")
            .await
            .map_err(fail)?
            .unwrap_or_else(|| Media::new("movie", tmdb_id));
        media.status = MediaStatus::Blocklisted as i64;
        media.status4k = MediaStatus::Blocklisted as i64;
        save_media(&app, &mut media, None).await.map_err(fail)?;
        entry.media_id = Some(media.id);
        save(&app.db, &mut entry).await.map_err(fail)?;
    }
    Ok(StatusCode::CREATED.into_response())
}

pub async fn remove(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Response> {
    viewer.needs(Permission::ManageBlocklist)?;
    let kind = media_type(&q)?;
    let tmdb_id = id.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0);
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let Some(entry) = find_one::<Blocklist>(
        &app.db,
        r#""tmdbId" = $1 AND "mediaType" = $2"#,
        &[json!(tmdb_id), json!(kind)],
    )
    .await
    .map_err(fail)?
    else {
        return Err(not_found("Blocklist", tmdb_id, &kind));
    };
    delete::<Blocklist>(&app.db, entry.id).await.map_err(fail)?;
    let Some(media) = Media::by_tmdb(&app.db, tmdb_id, &kind)
        .await
        .map_err(fail)?
    else {
        return Err(not_found("Media", tmdb_id, &kind));
    };
    delete::<Media>(&app.db, media.id).await.map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn remove_collection(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    viewer.needs(Permission::ManageBlocklist)?;
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let collection = tmdb(&app)
        .collection(
            id.trim().parse().unwrap_or(0),
            Some(&api_locale(&app, &viewer)),
        )
        .await
        .map_err(fail)?;
    for part in collection["parts"].as_array().cloned().unwrap_or_default() {
        let tmdb_id = part["id"].as_i64().unwrap_or(0);
        if let Some(entry) = find_one::<Blocklist>(
            &app.db,
            r#""tmdbId" = $1 AND "mediaType" = 'movie'"#,
            &[json!(tmdb_id)],
        )
        .await
        .map_err(fail)?
        {
            delete::<Blocklist>(&app.db, entry.id).await.map_err(fail)?;
            if let Some(media) = Media::by_tmdb(&app.db, tmdb_id, "movie")
                .await
                .map_err(fail)?
            {
                delete::<Media>(&app.db, media.id).await.map_err(fail)?;
            }
        }
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}
