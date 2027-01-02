//! Seerr's watchlist, override rule and service routes.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use super::Body;
use super::common::{Query, tmdb};
use crate::auth::Viewer;
use crate::entity::media::Media;
use crate::entity::media_request::MediaRequest;
use crate::entity::override_rule::OverrideRule;
use crate::entity::watchlist::Watchlist;
use crate::entity::{delete, find, find_one, save, select};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{Check, Permission, has};
use crate::requests::{media_json, override_rules, save_media};
use crate::servers::servarr::Servarr;
use crate::state::AppRef;
use crate::user::User;

fn opt_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

// Watchlist

pub async fn add_to_watchlist(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    let Some(user) = viewer.user.clone() else {
        viewer.user()?;
        return Err(ApiError::message(
            401,
            "You must be logged in to add watchlist.",
        ));
    };
    let b = &body.0;
    // watchlistCreate, checked as zod does
    let mut check = super::zod::Check::default();
    let tmdb_id = check.number(b, "tmdbId");
    let kind = check.one_of(b, "mediaType", &["movie", "tv"], false);
    check.finish()?;
    let (Some(tmdb_id), Some(kind)) = (tmdb_id, kind) else {
        return Err(ApiError::message(500, "Something went wrong."));
    };
    let tmdb_id = tmdb_id as i64;
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    // A database error here is Seerr's QueryFailedError: 409, and a warning
    let db_fail = |_e: anyhow::Error| {
        tracing::warn!(
            label = "Watchlist",
            tmdbId = %b["tmdbId"],
            mediaType = %b["mediaType"],
            "Something wrong with data watchlist"
        );
        ApiError::message(409, "Something wrong")
    };
    let t = tmdb(&app);
    let details = if kind == "movie" {
        t.movie(tmdb_id, None).await
    } else {
        t.tv(tmdb_id, None).await
    }
    .map_err(fail)?;
    let existing: Option<Watchlist> = find_one(
        &app.db,
        r#""requestedById" = $1 AND "tmdbId" = $2 AND "mediaType" = $3"#,
        &[json!(user.id), json!(tmdb_id), json!(kind)],
    )
    .await
    .map_err(db_fail)?;
    if existing.is_some() {
        return Err(ApiError::message(409, ""));
    }
    let mut media = match Media::by_tmdb(&app.db, tmdb_id, &kind)
        .await
        .map_err(db_fail)?
    {
        Some(m) => m,
        None => {
            let mut m = Media::new(&kind, details["id"].as_i64().unwrap_or(tmdb_id));
            m.tvdb_id = details["external_ids"]["tvdb_id"].as_i64();
            m
        }
    };
    save_media(&app, &mut media, None).await.map_err(db_fail)?;
    let mut entry = Watchlist {
        rating_key: text(&b["ratingKey"]).unwrap_or_default(),
        media_type: kind,
        title: text(&b["title"]).unwrap_or_default(),
        tmdb_id,
        requested_by_id: Some(user.id),
        media_id: Some(media.id),
        ..Default::default()
    };
    save(&app.db, &mut entry).await.map_err(db_fail)?;
    let mut out = entry.json();
    out.insert("requestedBy".into(), user.json());
    // The media as saved with it, without its seasons
    let mut media_out = media_json(&app, &media).await;
    media_out.remove("seasons");
    out.insert("media".into(), Value::Object(media_out));
    Ok((StatusCode::CREATED, Json(Value::Object(out))).into_response())
}

pub async fn remove_from_watchlist(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Response> {
    let Some(user) = viewer.user.as_ref() else {
        viewer.user()?;
        return Err(ApiError::message(
            401,
            "You must be logged in to delete watchlist data.",
        ));
    };
    let kind = match q.str("mediaType").as_deref() {
        Some(k @ ("movie" | "tv")) => k.to_string(),
        _ => return Err(ApiError::message(400, "Invalid mediaType query parameter.")),
    };
    let tmdb_id = id.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0);
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let Some(entry) = find_one::<Watchlist>(
        &app.db,
        r#""tmdbId" = $1 AND "mediaType" = $2 AND "requestedById" = $3"#,
        &[json!(tmdb_id), json!(kind), json!(user.id)],
    )
    .await
    .map_err(fail)?
    else {
        return Err(ApiError::message(404, "not Found"));
    };
    delete::<Watchlist>(&app.db, entry.id).await.map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

// Override rules

pub async fn list_rules(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::Admin)?;
    let rules: Vec<OverrideRule> = select(&app.db, r#"SELECT * FROM "override_rule""#, &[])
        .await
        .map_err(|e| ApiError::message(404, e.to_string()))?;
    Ok(Json(Value::Array(
        rules.iter().map(|r| Value::Object(r.json())).collect(),
    )))
}

fn fill_rule(rule: &mut OverrideRule, b: &Value) {
    rule.users = text(&b["users"]);
    rule.genre = text(&b["genre"]);
    rule.language = text(&b["language"]);
    rule.keywords = text(&b["keywords"]);
    rule.profile_id = opt_i64(&b["profileId"]);
    rule.root_folder = text(&b["rootFolder"]);
    rule.tags = text(&b["tags"]);
    rule.radarr_service_id = opt_i64(&b["radarrServiceId"]);
    rule.sonarr_service_id = opt_i64(&b["sonarrServiceId"]);
}

pub async fn create_rule(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::Admin)?;
    let mut rule = OverrideRule::default();
    fill_rule(&mut rule, &body.0);
    save(&app.db, &mut rule)
        .await
        .map_err(|e| ApiError::message(404, e.to_string()))?;
    Ok(Json(Value::Object(rule.json())))
}

pub async fn update_rule(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::Admin)?;
    let Some(mut rule) = find::<OverrideRule>(&app.db, id.trim().parse().unwrap_or(0))
        .await
        .map_err(|e| ApiError::message(404, e.to_string()))?
    else {
        return Err(ApiError::message(404, "Override Rule not found."));
    };
    fill_rule(&mut rule, &body.0);
    save(&app.db, &mut rule)
        .await
        .map_err(|e| ApiError::message(404, e.to_string()))?;
    Ok(Json(Value::Object(rule.json())))
}

pub async fn delete_rule(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::Admin)?;
    let Some(rule) = find::<OverrideRule>(&app.db, id.trim().parse().unwrap_or(0))
        .await
        .map_err(|e| ApiError::message(404, e.to_string()))?
    else {
        return Err(ApiError::message(404, "Override Rule not found."));
    };
    delete::<OverrideRule>(&app.db, rule.id)
        .await
        .map_err(|e| ApiError::message(404, e.to_string()))?;
    let mut out = rule.json();
    out.shift_remove("id");
    Ok(Json(Value::Object(out)))
}

pub async fn advanced_request(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs_any(&[Permission::RequestAdvanced, Permission::ManageRequests])?;
    let b = &body.0;
    let kind = b["mediaType"].as_str().unwrap_or("");
    let tmdb_id = opt_i64(&b["tmdbId"]).unwrap_or(0);
    let t = tmdb(&app);
    let details = if kind == "movie" {
        t.movie(tmdb_id, None).await
    } else {
        t.tv(tmdb_id, None).await
    }
    .map_err(|_| ApiError::message(404, "Media not found"))?;
    let managers = |u: &User| {
        has(
            &[Permission::ManageUsers, Permission::ManageRequests],
            u.permissions,
            Check::And,
        )
    };
    let wanted = opt_i64(&b["requestUser"]).filter(|id| *id != 0);
    let fail = |_: anyhow::Error| ApiError::message(500, "Unable to evaluate override rules.");
    let mut rule_user = Some(user.clone());
    if let Some(request_id) = opt_i64(&b["requestId"]).filter(|id| *id != 0) {
        let Some(request) = find::<MediaRequest>(&app.db, request_id)
            .await
            .map_err(fail)?
        else {
            return Err(ApiError::message(404, "Request not found."));
        };
        if (request.requested_by_id != Some(user.id)
            || (kind != "tv" && !user.has_permission(Permission::RequestAdvanced)))
            && !user.has_permission(Permission::ManageRequests)
        {
            return Err(ApiError::message(
                403,
                "You do not have permission to modify this request.",
            ));
        }
        rule_user = User::find(&app.db, request.requested_by_id.unwrap_or(0))
            .await
            .map_err(fail)?;
        if let Some(uid) = wanted {
            if Some(uid) != request.requested_by_id && !managers(user) {
                return Err(ApiError::message(
                    403,
                    "You do not have permission to modify the request user.",
                ));
            }
            rule_user = Some(
                User::find(&app.db, uid)
                    .await
                    .map_err(fail)?
                    .ok_or_else(|| fail(anyhow::anyhow!("User not found")))?,
            );
        }
    } else if wanted != Some(user.id)
        && let Some(uid) = wanted
    {
        if !managers(user) {
            return Err(ApiError::message(
                403,
                "You do not have permission to modify the request user.",
            ));
        }
        rule_user = Some(
            User::find(&app.db, uid)
                .await
                .map_err(fail)?
                .ok_or_else(|| fail(anyhow::anyhow!("User not found")))?,
        );
    }
    let Some(rule_user) = rule_user else {
        return Err(ApiError::message(404, "User not found."));
    };
    let tags = b["tags"]
        .as_array()
        .map(|l| l.iter().filter_map(opt_i64).collect());
    let result = override_rules(
        &app,
        kind,
        b["is4k"].as_bool().unwrap_or(false),
        &details,
        &rule_user,
        tags,
        opt_i64(&b["serviceId"]),
    )
    .await;
    let mut out = Map::new();
    if let Some(r) = result.root_folder {
        out.insert("rootFolder".into(), json!(r));
    }
    if let Some(p) = result.profile_id {
        out.insert("profileId".into(), json!(p));
    }
    if let Some(t) = result.tags {
        out.insert("tags".into(), json!(t));
    }
    Ok(Json(Value::Object(out)))
}

// Services

fn servers(app: &AppRef, list: &str) -> Vec<Value> {
    app.settings
        .value(list)
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn radarr_summary(s: &Value, tags: Value) -> Value {
    json!({
        "id": s["id"], "name": s["name"], "is4k": s["is4k"], "isDefault": s["isDefault"],
        "activeDirectory": s["activeDirectory"], "activeProfileId": s["activeProfileId"], "activeTags": tags,
    })
}

fn sonarr_summary(s: &Value, tags: Value, anime_tags: Option<Value>) -> Value {
    let mut v = json!({
        "id": s["id"], "name": s["name"], "is4k": s["is4k"], "isDefault": s["isDefault"],
        "activeDirectory": s["activeDirectory"], "activeProfileId": s["activeProfileId"],
        "activeAnimeProfileId": s["activeAnimeProfileId"], "activeAnimeDirectory": s["activeAnimeDirectory"],
        "activeLanguageProfileId": s["activeLanguageProfileId"], "activeAnimeLanguageProfileId": s["activeAnimeLanguageProfileId"],
        "activeTags": tags,
    });
    if let Some(a) = anime_tags {
        v["activeAnimeTags"] = a;
    }
    v
}

pub async fn radarr_servers(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(Value::Array(
        servers(&app, "/radarr")
            .iter()
            .map(|s| {
                radarr_summary(
                    s,
                    if s["tags"].is_array() {
                        s["tags"].clone()
                    } else {
                        json!([])
                    },
                )
            })
            .collect(),
    )))
}

fn folders(list: &Value) -> Value {
    Value::Array(list.as_array().cloned().unwrap_or_default().iter().map(|f| json!({ "id": f["id"], "freeSpace": f["freeSpace"], "path": f["path"], "totalSpace": f["totalSpace"] })).collect())
}

fn profile_list(list: &Value) -> Value {
    Value::Array(
        list.as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|p| json!({ "id": p["id"], "name": p["name"] }))
            .collect(),
    )
}

pub async fn radarr_server(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let wanted = id.trim().parse::<f64>().ok();
    let Some(s) = servers(&app, "/radarr")
        .into_iter()
        .find(|s| s["id"].as_f64() == wanted)
    else {
        return Err(ApiError::message(
            404,
            "Radarr server with provided ID  does not exist.",
        ));
    };
    let client = Servarr::radarr(
        &app.http,
        &s,
        app.settings.i64("/network/apiRequestTimeout"),
    );
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let profiles = client.profiles().await.map_err(fail)?;
    let roots = client.root_folders().await.map_err(fail)?;
    let tags = client.tags().await.map_err(fail)?;
    Ok(Json(
        json!({ "server": radarr_summary(&s, s["tags"].clone()), "profiles": profile_list(&profiles), "rootFolders": folders(&roots), "tags": tags }),
    ))
}

pub async fn sonarr_servers(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(Value::Array(
        servers(&app, "/sonarr")
            .iter()
            .map(|s| sonarr_summary(s, json!([]), None))
            .collect(),
    )))
}

pub async fn sonarr_server(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let wanted = id.trim().parse::<f64>().ok();
    let Some(s) = servers(&app, "/sonarr")
        .into_iter()
        .find(|s| s["id"].as_f64() == wanted)
    else {
        return Err(ApiError::message(
            404,
            "Sonarr server with provided ID does not exist.",
        ));
    };
    let client = Servarr::sonarr(
        &app.http,
        &s,
        app.settings.i64("/network/apiRequestTimeout"),
    );
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let status = client.system_status().await.map_err(fail)?;
    let major = status["version"]
        .as_str()
        .and_then(|v| v.split('.').next())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let profiles = client.profiles().await.map_err(fail)?;
    let roots = client.root_folders().await.map_err(fail)?;
    let languages = if major <= 3 {
        client.language_profiles().await.map_err(fail)?
    } else {
        Value::Null
    };
    let tags = client.tags().await.map_err(fail)?;
    Ok(Json(json!({
        "server": sonarr_summary(&s, s["tags"].clone(), Some(s["animeTags"].clone())),
        "profiles": profile_list(&profiles),
        "rootFolders": folders(&roots),
        "languageProfiles": languages,
        "tags": tags,
    })))
}

pub async fn sonarr_lookup(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let Some(s) = servers(&app, "/sonarr").into_iter().next() else {
        tracing::error!(label = "Media Request", "No sonarr server has been setup");
        return Err(ApiError::message(404, "No sonarr server has been setup"));
    };
    let client = Servarr::sonarr(
        &app.http,
        &s,
        app.settings.i64("/network/apiRequestTimeout"),
    );
    let fail = |_| {
        ApiError::message(
            500,
            "Something went wrong trying to fetch series information",
        )
    };
    let show = tmdb(&app)
        .tv(id.trim().parse().unwrap_or(0), Some("en"))
        .await
        .map_err(fail)?;
    let found = client
        .series_by_title(show["name"].as_str().unwrap_or(""))
        .await
        .map_err(fail)?;
    Ok(Json(Value::Array(found)))
}
