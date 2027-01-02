//! /api/v1/settings: everything under Settings, for admins (Seerr's
//! routes/settings and its sub-routers).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use super::Body;
use super::common::{Query, tmdb};
use crate::auth::Viewer;
use crate::books::clients::{Audiobookshelf, Listenarr};
use crate::entity::discover_slider::DiscoverSlider;
use crate::entity::{count, delete, find, save, select};
use crate::error::{ApiError, ApiResult};
use crate::jobs;
use crate::permissions::Permission;
use crate::scanners;
use crate::servers::jellyfin::{Jellyfin, JellyfinError};
use crate::servers::plex::Plex;
use crate::servers::plextv::PlexTv;
use crate::servers::servarr::{Servarr, build_url};
use crate::servers::tautulli::Tautulli;
use crate::settings::host_from;
use crate::state::AppRef;
use crate::user::User;

fn admin(viewer: &Viewer) -> Result<&User, ApiError> {
    viewer.needs(Permission::Admin)
}

fn fail(e: anyhow::Error) -> ApiError {
    ApiError::message(500, e.to_string())
}

/// lodash merge: objects are merged deeply, and so are arrays, item by item
pub fn merge(target: &mut Value, source: &Value) {
    match (target, source) {
        (Value::Object(t), Value::Object(s)) => {
            for (k, v) in s {
                match t.get_mut(k) {
                    Some(existing)
                        if (existing.is_object() && v.is_object())
                            || (existing.is_array() && v.is_array()) =>
                    {
                        merge(existing, v)
                    }
                    _ => {
                        t.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (Value::Array(t), Value::Array(s)) => {
            for (i, v) in s.iter().enumerate() {
                match t.get_mut(i) {
                    Some(existing)
                        if (existing.is_object() && v.is_object())
                            || (existing.is_array() && v.is_array()) =>
                    {
                        merge(existing, v)
                    }
                    Some(existing) => *existing = v.clone(),
                    None => t.push(v.clone()),
                }
            }
        }
        (t, s) => *t = s.clone(),
    }
}

async fn replace(app: &AppRef, key: &str, value: Value) -> Result<(), ApiError> {
    let key = key.to_string();
    app.settings.update(|d| d[&key] = value).await.map_err(fail)
}

// Main and network

fn main_for(user: &User, main: Value) -> Value {
    let mut main = main;
    if !user.has_permission(Permission::Admin)
        && let Some(m) = main.as_object_mut()
    {
        m.shift_remove("apiKey");
    }
    main
}

pub async fn get_main(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    let user = admin(&viewer)?;
    Ok(Json(main_for(user, app.settings.value("/main"))))
}

pub async fn post_main(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    app.settings
        .update(|d| merge(&mut d["main"], &body.0))
        .await
        .map_err(fail)?;
    Ok(Json(app.settings.value("/main")))
}

pub async fn get_network(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/network")))
}

pub async fn post_network(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    app.settings
        .update(|d| merge(&mut d["network"], &body.0))
        .await
        .map_err(fail)?;
    Ok(Json(app.settings.value("/network")))
}

pub async fn regenerate(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    let user = admin(&viewer)?;
    let key = crate::settings::generate_api_key();
    app.settings
        .update(|d| d["main"]["apiKey"] = json!(key))
        .await
        .map_err(fail)?;
    Ok(Json(main_for(user, app.settings.value("/main"))))
}

// Plex

/// The owner, as Seerr's Plex routes look it up
async fn admin_user(app: &AppRef) -> Result<User, ApiError> {
    owner(
        app,
        json!({ "select": { "id": true, "plexToken": true }, "where": { "id": 1 } }),
    )
    .await
}

/// The owner, failing with TypeORM's message for the lookup Seerr makes there
async fn owner(app: &AppRef, criteria: Value) -> Result<User, ApiError> {
    User::find(&app.db, 1)
        .await
        .map_err(fail)?
        .ok_or_else(|| ApiError::message(500, crate::error::entity_not_found("User", &criteria)))
}

fn plex_client(app: &AppRef, plex: &Value, admin: &User) -> Plex {
    Plex::new(
        &app.http,
        plex,
        admin.plex_token.as_deref().unwrap_or(""),
        &app.settings.str("/clientId"),
    )
}

pub async fn get_plex(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/plex")))
}

pub async fn post_plex(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let unable = |_| ApiError::message(500, "Unable to connect to Plex.");
    let owner = admin_user(&app)
        .await
        .map_err(|_| ApiError::message(500, "Unable to connect to Plex."))?;
    let mut plex = app.settings.value("/plex");
    if let (Some(p), Some(b)) = (plex.as_object_mut(), body.0.as_object()) {
        for (k, v) in b {
            p.insert(k.clone(), v.clone());
        }
    }
    // Seerr merges the new values into its settings before checking them
    replace(&app, "plex", plex.clone()).await?;
    let status = plex_client(&app, &plex, &owner)
        .status()
        .await
        .map_err(unable)?;
    let Some(machine) = status["MediaContainer"]["machineIdentifier"]
        .as_str()
        .filter(|m| !m.is_empty())
    else {
        return Err(unable(anyhow::anyhow!("Server not found")));
    };
    plex["machineId"] = json!(machine);
    plex["name"] = status["MediaContainer"]["friendlyName"].clone();
    replace(&app, "plex", plex.clone()).await?;
    Ok(Json(plex))
}

pub async fn plex_servers(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let unable = |_| ApiError::message(500, "Unable to retrieve Plex server list.");
    let owner = admin_user(&app)
        .await
        .map_err(|_| ApiError::message(500, "Unable to retrieve Plex server list."))?;
    let Some(token) = owner.plex_token.clone().filter(|t| !t.is_empty()) else {
        return Ok(Json(Value::Null));
    };
    let devices = PlexTv::new(&app.http, &token)
        .devices()
        .await
        .map_err(unable)?;
    let mut servers: Vec<Value> = devices
        .into_iter()
        .filter(|d| {
            d["owned"].as_bool() == Some(true)
                && d["provides"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|x| x == "server"))
        })
        .collect();
    let plex = app.settings.value("/plex");
    for device in servers.iter_mut() {
        let mut connections = device["connection"].as_array().cloned().unwrap_or_default();
        let mut direct = Vec::new();
        for c in connections.iter_mut() {
            let host = c["uri"]
                .as_str()
                .and_then(|u| reqwest::Url::parse(u).ok())
                .and_then(|u| u.host_str().map(str::to_string));
            if let Some(host) = host.filter(|h| Some(h.as_str()) != c["address"].as_str()) {
                let mut d = c.clone();
                d["address"] = json!(host);
                direct.push(d);
                c["protocol"] = json!("http");
            }
        }
        connections.extend(direct);
        let checks = futures::future::join_all(connections.iter().map(|c| {
            let mut settings = plex.clone();
            settings["ip"] = c["address"].clone();
            settings["port"] = c["port"].clone();
            settings["useSsl"] = json!(c["protocol"] == "https");
            let client = plex_client(&app, &settings, &owner).with_timeout(5000);
            async move { client.status().await }
        }))
        .await;
        for (c, result) in connections.iter_mut().zip(checks) {
            match result {
                Ok(_) => {
                    c["status"] = json!(200);
                    c["message"] = json!("OK");
                }
                Err(e) => {
                    c["status"] = json!(500);
                    c["message"] = json!(e.to_string().split(':').next().unwrap_or("").to_string());
                }
            }
        }
        device["connection"] = Value::Array(connections);
    }
    Ok(Json(Value::Array(servers)))
}

pub async fn plex_libraries(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/plex/libraries")))
}

async fn set_library(app: &AppRef, server: &str, id: &str, body: &Value) -> ApiResult<Json<Value>> {
    let Some(enabled) = body["enabled"].as_bool() else {
        return Err(ApiError::message(400, "Invalid request body."));
    };
    let mut found = None;
    let key = server.to_string();
    let id = id.to_string();
    app.settings
        .update(|d| {
            if let Some(list) = d[&key]["libraries"].as_array_mut()
                && let Some(l) = list
                    .iter_mut()
                    .find(|l| l["id"].as_str() == Some(id.as_str()))
            {
                l["enabled"] = json!(enabled);
                found = Some(l.clone());
            }
        })
        .await
        .map_err(fail)?;
    found
        .map(Json)
        .ok_or_else(|| ApiError::message(404, "Library does not exist."))
}

pub async fn put_plex_library(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    set_library(&app, "plex", &id, &body.0).await
}

pub async fn sync_plex_libraries(
    State(app): State<AppRef>,
    viewer: Viewer,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let owner = admin_user(&app).await?;
    let found = plex_client(&app, &app.settings.value("/plex"), &owner)
        .libraries()
        .await
        .map_err(|e| {
            tracing::error!(label = "Plex API", "Failed to fetch Plex libraries: {e}");
            let text = e.to_string();
            let status = text.rsplit(' ').next().and_then(|s| s.parse::<u16>().ok());
            match status {
                Some(s) => ApiError::message(s, "UNKNOWN"),
                None => ApiError::message(502, "CONNECTION_ERROR"),
            }
        })?;
    let libraries = Plex::settings_libraries(&found, &app.settings.value("/plex/libraries"));
    app.settings
        .update(|d| d["plex"]["libraries"] = libraries.clone())
        .await
        .map_err(fail)?;
    Ok(Json(libraries))
}

fn scan_control(
    app: &AppRef,
    scanner: &'static scanners::Scanner,
    body: &Value,
    start: impl FnOnce(AppRef),
) -> Json<Value> {
    if body["cancel"].as_bool() == Some(true) {
        scanner.cancel();
    } else if body["start"].as_bool() == Some(true) {
        start(app.clone());
    }
    Json(scanner.status_json())
}

pub async fn get_plex_sync(viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(scanners::plex::scanner(false).status_json()))
}

pub async fn post_plex_sync(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(scan_control(
        &app,
        scanners::plex::scanner(false),
        &body.0,
        |app| {
            tokio::spawn(async move { scanners::plex::run(&app, false).await });
        },
    ))
}

pub async fn plex_users(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::ManageUsers)?;
    admin(&viewer)?;
    let unable = |_| ApiError::message(500, "Unable to retrieve unimported Plex users.");
    let owner = admin_user(&app)
        .await
        .map_err(|_| ApiError::message(500, "Unable to retrieve unimported Plex users."))?;
    let plex = PlexTv::new(&app.http, owner.plex_token.as_deref().unwrap_or(""));
    let users: Vec<Value> = plex
        .users()
        .await
        .map_err(unable)?
        .into_iter()
        .map(|u| u["$"].clone())
        .filter(|u| u["email"].as_str().is_some_and(|e| !e.is_empty()))
        .collect();
    let existing = User::list(&app.db, "", &[]).await.map_err(unable)?;
    let machine = app.settings.str("/plex/machineId");
    let mut out = Vec::new();
    for u in users {
        let id = u["id"]
            .as_str()
            .and_then(|i| i.parse::<i64>().ok())
            .unwrap_or(0);
        let email = u["email"].as_str().unwrap_or("").to_lowercase();
        if existing
            .iter()
            .any(|e| e.plex_id == Some(id) || e.email == email)
        {
            continue;
        }
        if plex.check_user_access(id, &machine).await {
            out.push(u);
        }
    }
    out.sort_by(|a, b| {
        a["username"]
            .as_str()
            .unwrap_or("")
            .cmp(b["username"].as_str().unwrap_or(""))
    });
    Ok(Json(Value::Array(out)))
}

// Jellyfin and Emby

fn jellyfin_code(e: &JellyfinError) -> &'static str {
    match e {
        JellyfinError::InvalidUrl => "INVALID_URL",
        JellyfinError::InvalidCredentials => "INVALID_CREDENTIALS",
        JellyfinError::ConnectionError => "CONNECTION_ERROR",
        JellyfinError::InvalidAuthToken => "INVALID_AUTH_TOKEN",
        JellyfinError::Unknown(_) => "UNKNOWN",
    }
}

async fn jellyfin_client(app: &AppRef) -> Result<Jellyfin, ApiError> {
    let owner = owner(
        app,
        json!({
            "select": ["id", "jellyfinDeviceId", "jellyfinUserId"],
            "where": { "id": 1 },
            "order": { "id": "ASC" },
        }),
    )
    .await?;
    let mut client = Jellyfin::new(
        &app.http,
        &app.settings.jellyfin_host(),
        Some(&app.settings.str("/jellyfin/apiKey")),
        owner.jellyfin_device_id.as_deref(),
        app.settings.media_server(),
    );
    client.set_user_id(Some(owner.jellyfin_user_id.clone().unwrap_or_default()));
    Ok(client)
}

pub async fn get_jellyfin(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/jellyfin")))
}

pub async fn post_jellyfin(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let owner = admin_user(&app)
        .await
        .map_err(|_| ApiError::message(500, "UNKNOWN"))?;
    let mut temp = app.settings.value("/jellyfin");
    if let (Some(t), Some(b)) = (temp.as_object_mut(), body.0.as_object()) {
        for (k, v) in b {
            t.insert(k.clone(), v.clone());
        }
    }
    let client = Jellyfin::new(
        &app.http,
        &host_from(&temp),
        temp["apiKey"].as_str(),
        owner.jellyfin_device_id.as_deref(),
        app.settings.media_server(),
    );
    let info = match client.system_info().await {
        Ok(i) => i,
        Err(e) => {
            tracing::error!(
                label = "API",
                status = e.status(),
                "Something went wrong testing Jellyfin connection"
            );
            return Err(ApiError::message(e.status(), "INVALID_URL"));
        }
    };
    let Some(id) = info["Id"].as_str().filter(|i| !i.is_empty()) else {
        return Err(ApiError::message(500, "INVALID_URL"));
    };
    temp["serverId"] = json!(id);
    temp["name"] = info["ServerName"].clone();
    replace(&app, "jellyfin", temp.clone()).await?;
    Ok(Json(temp))
}

pub async fn jellyfin_libraries(
    State(app): State<AppRef>,
    viewer: Viewer,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/jellyfin/libraries")))
}

pub async fn put_jellyfin_library(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    set_library(&app, "jellyfin", &id, &body.0).await
}

pub async fn sync_jellyfin_libraries(
    State(app): State<AppRef>,
    viewer: Viewer,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let client = jellyfin_client(&app).await?;
    let found = client.libraries().await;
    if found.is_empty() {
        let account = client
            .user()
            .await
            .map_err(|e| ApiError::message(e.status(), jellyfin_code(&e)))?;
        if account["Configuration"]["GroupedFolders"]
            .as_array()
            .is_some_and(|g| !g.is_empty())
        {
            return Err(ApiError::message(501, "SYNC_ERROR_GROUPED_FOLDERS"));
        }
        return Err(ApiError::message(404, "SYNC_ERROR_NO_LIBRARIES"));
    }
    let existing = app.settings.value("/jellyfin/libraries");
    let libraries: Vec<Value> = found
        .iter()
        .map(|l| {
            let old = existing.as_array().and_then(|e| e.iter().find(|o| o["id"] == l["key"]));
            let mut lib = json!({ "id": l["key"], "name": l["title"], "enabled": old.and_then(|o| o["enabled"].as_bool()).unwrap_or(false), "type": l["type"] });
            if let Some(scan) = old.and_then(|o| o.get("lastScan")).filter(|v| !v.is_null()) {
                lib["lastScan"] = scan.clone();
            }
            lib
        })
        .collect();
    let libraries = Value::Array(libraries);
    app.settings
        .update(|d| d["jellyfin"]["libraries"] = libraries.clone())
        .await
        .map_err(fail)?;
    Ok(Json(libraries))
}

pub async fn jellyfin_users(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let client = jellyfin_client(&app).await?;
    let users = client
        .users()
        .await
        .map_err(|e| ApiError::message(e.status(), jellyfin_code(&e)))?;
    Ok(Json(Value::Array(users.iter().map(|u| json!({ "username": u["Name"], "id": u["Id"], "thumb": format!("/avatarproxy/{}", u["Id"].as_str().unwrap_or("")), "email": u["Name"] })).collect())))
}

pub async fn get_jellyfin_sync(viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(scanners::jellyfin::scanner(false).status_json()))
}

pub async fn post_jellyfin_sync(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(scan_control(
        &app,
        scanners::jellyfin::scanner(false),
        &body.0,
        |app| {
            tokio::spawn(async move { scanners::jellyfin::run(&app, false).await });
        },
    ))
}

// Tautulli

/// semver.coerce(version) >= 2.9.0
fn tautulli_supported(version: &str) -> bool {
    let numbers: Vec<u64> = regex::Regex::new(r"(\d+)(?:\.(\d+))?(?:\.(\d+))?")
        .ok()
        .and_then(|r| r.captures(version))
        .map(|c| {
            (1..=3)
                .map(|i| c.get(i).and_then(|m| m.as_str().parse().ok()).unwrap_or(0))
                .collect()
        })
        .unwrap_or_default();
    numbers.len() == 3 && (numbers[0], numbers[1], numbers[2]) >= (2, 9, 0)
}

pub async fn get_tautulli(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/tautulli")))
}

pub async fn post_tautulli(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let mut t = app.settings.value("/tautulli");
    if let (Some(m), Some(b)) = (t.as_object_mut(), body.0.as_object()) {
        for (k, v) in b {
            m.insert(k.clone(), v.clone());
        }
    }
    // Seerr merges the new values into its settings before checking them
    replace(&app, "tautulli", t.clone()).await?;
    if t["hostname"].as_str().is_some_and(|h| !h.is_empty()) {
        let info = Tautulli::new(&app.http, &t)
            .info()
            .await
            .map_err(|_| ApiError::message(500, "Unable to connect to Tautulli."))?;
        if !tautulli_supported(info["tautulli_version"].as_str().unwrap_or("")) {
            return Err(ApiError::message(500, "Unable to connect to Tautulli."));
        }
    }
    Ok(Json(t))
}

// Logs

fn deep_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Number(n) => out.push(n.to_string()),
        Value::Object(m) => m.values().for_each(|x| deep_strings(x, out)),
        Value::Array(l) => l.iter().for_each(|x| deep_strings(x, out)),
        _ => {}
    }
}

pub async fn logs(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let take = q.i64("take").unwrap_or(25);
    let skip = q.i64("skip").unwrap_or(0);
    let search = q.str("search").unwrap_or_default().to_lowercase();
    let levels: &[&str] = match q.str("filter").as_deref() {
        Some("debug") => &["debug", "info", "warn", "error"],
        Some("info") => &["info", "warn", "error"],
        Some("warn") => &["warn", "error"],
        Some("error") => &["error"],
        _ => &["debug", "info", "warn", "error"],
    };
    let file = crate::logging::machine_log_file(&app.config);
    let text = tokio::fs::read_to_string(&file)
        .await
        .map_err(|_| ApiError::message(500, "Unable to retrieve logs."))?;
    const KNOWN: [&str; 5] = ["timestamp", "level", "label", "message", "data"];
    let mut found = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let Ok(Value::Object(mut entry)) = serde_json::from_str::<Value>(line) else {
            return Err(ApiError::message(500, "Unable to retrieve logs."));
        };
        if !levels.contains(&entry.get("level").and_then(Value::as_str).unwrap_or("")) {
            continue;
        }
        let extra: Vec<String> = entry
            .keys()
            .filter(|k| !KNOWN.contains(&k.as_str()))
            .cloned()
            .collect();
        for k in extra {
            let v = entry.shift_remove(&k).unwrap_or(Value::Null);
            let data = entry.entry("data").or_insert_with(|| json!({}));
            if let Some(d) = data.as_object_mut() {
                d.insert(k, v);
            }
        }
        if !search.is_empty() {
            let hit = |s: &str| s.to_lowercase().contains(&search);
            let mut values = Vec::new();
            deep_strings(entry.get("data").unwrap_or(&Value::Null), &mut values);
            if !hit(entry.get("label").and_then(Value::as_str).unwrap_or(""))
                && !hit(entry.get("message").and_then(Value::as_str).unwrap_or(""))
                && !values.iter().any(|v| hit(v))
            {
                continue;
            }
        }
        found.push(Value::Object(entry));
    }
    let total = found.len() as i64;
    found.reverse();
    let shown: Vec<Value> = found
        .into_iter()
        .skip(skip.max(0) as usize)
        .take(take.max(0) as usize)
        .collect();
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
        json!({ "pageInfo": { "pages": pages, "pageSize": take, "results": total, "page": page }, "results": shown }),
    ))
}

// Jobs

pub async fn list_jobs(viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(Value::Array(jobs::list())))
}

pub async fn run_job(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    jobs::run_now(&app, &id)
        .map(Json)
        .ok_or_else(|| ApiError::message(404, "Job not found."))
}

pub async fn cancel_job(viewer: Viewer, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    jobs::cancel(&id)
        .map(Json)
        .ok_or_else(|| ApiError::message(404, "Job not found."))
}

pub async fn schedule_job(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    match jobs::reschedule(&app, &id, body.0["schedule"].as_str().unwrap_or("")).await {
        jobs::Reschedule::Done(v) => Ok(Json(v)),
        jobs::Reschedule::NotFound => Err(ApiError::message(404, "Job not found.")),
        jobs::Reschedule::Invalid => Err(ApiError::message(400, "Invalid job schedule.")),
    }
}

// Caches

pub async fn caches(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let api: Vec<Value> = crate::cache::all()
        .iter()
        .map(|c| json!({ "id": c.id, "name": c.name, "stats": c.stats() }))
        .collect();
    let mut images = Map::new();
    for key in ["tmdb", "tvdb", "avatar"] {
        let (size, count) = crate::imageproxy::ImageProxy::stats(&app.config, key).await;
        images.insert(key.into(), json!({ "size": size, "imageCount": count }));
    }
    let mut out = json!({ "apiCaches": api, "imageCache": images });
    if let Some(dns) = crate::network::dns_cache() {
        out["dnsCache"] = json!({ "stats": dns.stats_json(), "entries": dns.entries_json() });
    }
    Ok(Json(out))
}

pub async fn flush_cache(viewer: Viewer, Path(id): Path<String>) -> ApiResult<Response> {
    admin(&viewer)?;
    match crate::cache::all().iter().find(|c| c.id == id) {
        Some(c) => {
            c.flush();
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        None => Err(ApiError::message(404, "Cache not found.")),
    }
}

pub async fn flush_dns(viewer: Viewer, Path(entry): Path<String>) -> ApiResult<Response> {
    admin(&viewer)?;
    match crate::network::dns_cache() {
        Some(cache) => {
            cache.clear(&entry);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        None => Err(ApiError::message(404, "Cache not found.")),
    }
}

pub async fn initialize(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    app.settings
        .update(|d| d["public"]["initialized"] = json!(true))
        .await
        .map_err(fail)?;
    Ok(Json(app.settings.value("/public")))
}

pub async fn about(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let media = count(&app.db, r#"SELECT COUNT(*) FROM "media""#, &[])
        .await
        .map_err(fail)?;
    let requests = count(&app.db, r#"SELECT COUNT(*) FROM "media_request""#, &[])
        .await
        .map_err(fail)?;
    let mut out = json!({ "version": crate::state::version(), "totalMediaItems": media, "totalRequests": requests });
    if let Ok(tz) = std::env::var("TZ") {
        out["tz"] = json!(tz);
    }
    out["appDataPath"] = json!(
        std::fs::canonicalize(&app.config)
            .unwrap_or(app.config.clone())
            .to_string_lossy()
    );
    Ok(Json(out))
}

// Radarr and Sonarr

fn arr_key(radarr: bool) -> &'static str {
    if radarr { "radarr" } else { "sonarr" }
}

async fn add_arr(app: &AppRef, radarr: bool, body: Value) -> ApiResult<Response> {
    let key = arr_key(radarr);
    let mut new = body;
    let list = app.settings.value(&format!("/{key}"));
    let id = list
        .as_array()
        .and_then(|l| l.last())
        .and_then(|l| l["id"].as_i64())
        .map(|i| i + 1)
        .unwrap_or(0);
    new["id"] = json!(id);
    let added = new.clone();
    app.settings
        .update(|d| {
            if let Some(l) = d[key].as_array_mut() {
                if added["isDefault"].as_bool() == Some(true) {
                    for s in l.iter_mut().filter(|s| s["is4k"] == added["is4k"]) {
                        s["isDefault"] = json!(false);
                    }
                }
                l.push(added.clone());
            }
        })
        .await
        .map_err(fail)?;
    Ok((StatusCode::CREATED, Json(new)).into_response())
}

async fn update_arr(app: &AppRef, radarr: bool, id: &str, body: Value) -> ApiResult<Json<Value>> {
    let key = arr_key(radarr);
    let wanted = id.trim().parse::<f64>().map(|f| f as i64).unwrap_or(-1);
    let mut new = body;
    new["id"] = json!(wanted);
    let mut found = false;
    let saved = new.clone();
    app.settings
        .update(|d| {
            if let Some(l) = d[key].as_array_mut()
                && let Some(i) = l.iter().position(|s| s["id"].as_i64() == Some(wanted))
            {
                found = true;
                if saved["isDefault"].as_bool() == Some(true) {
                    for s in l.iter_mut().filter(|s| s["is4k"] == saved["is4k"]) {
                        s["isDefault"] = json!(false);
                    }
                }
                l[i] = saved.clone();
            }
        })
        .await
        .map_err(fail)?;
    if !found && radarr {
        // Seerr passes { status: '404' } on to Express, which cannot send it
        return Err(ApiError::ExpressPage);
    }
    if !found {
        return Err(ApiError::Body(
            StatusCode::NOT_FOUND,
            json!({ "status": "404", "message": "Settings instance not found" }),
        ));
    }
    Ok(Json(new))
}

async fn delete_arr(app: &AppRef, radarr: bool, id: &str) -> ApiResult<Json<Value>> {
    let key = arr_key(radarr);
    let wanted = id.trim().parse::<f64>().map(|f| f as i64).unwrap_or(-1);
    let mut removed = None;
    app.settings
        .update(|d| {
            if let Some(l) = d[key].as_array_mut()
                && let Some(i) = l.iter().position(|s| s["id"].as_i64() == Some(wanted))
            {
                removed = Some(l.remove(i));
            }
        })
        .await
        .map_err(fail)?;
    removed.map(Json).ok_or_else(|| {
        if radarr {
            ApiError::ExpressPage
        } else {
            ApiError::Body(
                StatusCode::NOT_FOUND,
                json!({ "status": "404", "message": "Settings instance not found" }),
            )
        }
    })
}

fn folder_list(v: &Value) -> Value {
    Value::Array(
        v.as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|f| json!({ "id": f["id"], "path": f["path"] }))
            .collect(),
    )
}

pub async fn list_radarr(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/radarr")))
}

pub async fn create_radarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    admin(&viewer)?;
    add_arr(&app, true, body.0).await
}

pub async fn test_radarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let b = &body.0;
    let client = Servarr::at(
        &app.http,
        &build_url(b, "/api/v3"),
        b["apiKey"].as_str().unwrap_or(""),
        "Radarr",
        app.settings.i64("/network/apiRequestTimeout"),
    );
    let unable = |_| ApiError::message(500, "Failed to connect to Radarr");
    let url_base = match client.system_status().await {
        Ok(s) => s["urlBase"].clone(),
        Err(_) => b["baseUrl"].clone(),
    };
    let profiles = client.profiles().await.map_err(unable)?;
    let folders = client.root_folders().await.map_err(unable)?;
    let tags = client.tags().await.map_err(unable)?;
    Ok(Json(
        json!({ "profiles": profiles, "rootFolders": folder_list(&folders), "tags": tags, "urlBase": url_base }),
    ))
}

pub async fn update_radarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    update_arr(&app, true, &id, body.0).await
}

pub async fn radarr_profiles(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let wanted = id.trim().parse::<f64>().map(|f| f as i64).unwrap_or(-1);
    let Some(server) = app
        .settings
        .value("/radarr")
        .as_array()
        .and_then(|l| l.iter().find(|s| s["id"].as_i64() == Some(wanted)).cloned())
    else {
        return Err(ApiError::ExpressPage);
    };
    let profiles = Servarr::radarr(
        &app.http,
        &server,
        app.settings.i64("/network/apiRequestTimeout"),
    )
    .profiles()
    .await
    .map_err(fail)?;
    Ok(Json(Value::Array(
        profiles
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|p| json!({ "id": p["id"], "name": p["name"] }))
            .collect(),
    )))
}

pub async fn delete_radarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    delete_arr(&app, true, &id).await
}

pub async fn list_sonarr(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/sonarr")))
}

pub async fn create_sonarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    admin(&viewer)?;
    add_arr(&app, false, body.0).await
}

pub async fn test_sonarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let b = &body.0;
    let client = Servarr::at(
        &app.http,
        &build_url(b, "/api/v3"),
        b["apiKey"].as_str().unwrap_or(""),
        "Sonarr",
        app.settings.i64("/network/apiRequestTimeout"),
    );
    let unable = |_| ApiError::message(500, "Failed to connect to Sonarr");
    let status = client.system_status().await.map_err(unable)?;
    let major = status["version"]
        .as_str()
        .and_then(|v| v.split('.').next())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let profiles = client.profiles().await.map_err(unable)?;
    let folders = client.root_folders().await.map_err(unable)?;
    let languages = if major <= 3 {
        client.language_profiles().await.map_err(unable)?
    } else {
        Value::Null
    };
    let tags = client.tags().await.map_err(unable)?;
    Ok(Json(
        json!({ "profiles": profiles, "rootFolders": folder_list(&folders), "languageProfiles": languages, "tags": tags, "urlBase": status["urlBase"] }),
    ))
}

pub async fn update_sonarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    update_arr(&app, false, &id, body.0).await
}

pub async fn delete_sonarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    delete_arr(&app, false, &id).await
}

// Notification agents

const AGENT_NAMES: [(&str, &str); 10] = [
    ("discord", "Discord"),
    ("slack", "Slack"),
    ("telegram", "Telegram"),
    ("pushbullet", "Pushbullet"),
    ("pushover", "Pushover"),
    ("email", "email"),
    ("webpush", "web push"),
    ("webhook", "webhook"),
    ("gotify", "Gotify"),
    ("ntfy", "ntfy"),
];

fn agent_name(viewer: &Viewer, agent: &str) -> Result<&'static str, ApiError> {
    AGENT_NAMES
        .iter()
        .find(|(k, _)| *k == agent)
        .map(|(_, n)| *n)
        .ok_or_else(|| ApiError::no_such_path(&viewer.path))
}

fn webhook_for_answer(s: &Value) -> Result<Value, ApiError> {
    use base64::Engine;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(s["options"]["jsonPayload"].as_str().unwrap_or(""))
        .map_err(|e| fail(e.into()))?;
    let payload: Value = serde_json::from_slice(&decoded).map_err(|e| fail(e.into()))?;
    let mut out = Map::new();
    for key in ["enabled", "embedPoster", "types"] {
        if let Some(v) = s.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    let mut options = s["options"].as_object().cloned().unwrap_or_default();
    options.insert("jsonPayload".into(), payload);
    let headers = s["options"]
        .get("customHeaders")
        .filter(|h| !h.is_null())
        .cloned()
        .unwrap_or(json!([]));
    options.insert("customHeaders".into(), headers);
    let support = s["options"]
        .get("supportVariables")
        .filter(|h| !h.is_null())
        .cloned()
        .unwrap_or(json!(false));
    options.insert("supportVariables".into(), support);
    out.insert("options".into(), Value::Object(options));
    let out = Value::Object(out);
    Ok(out)
}

fn webhook_from_body(b: &Value) -> Result<Value, ApiError> {
    use base64::Engine;
    // JSON.parse(req.body.options.jsonPayload), with Node's messages
    let Some(options) = b.get("options").filter(|o| !o.is_null()) else {
        return Err(ApiError::message(
            500,
            "Cannot read properties of undefined (reading 'jsonPayload')",
        ));
    };
    let payload = options.get("jsonPayload");
    let problem = match payload {
        None => Some("\"undefined\" is not valid JSON".to_string()),
        Some(v) => crate::gate::jsonerr::parse_error(&crate::gate::js::string_of(v)),
    };
    if let Some(p) = problem {
        return Err(ApiError::message(500, p));
    }
    let payload = payload.cloned().unwrap_or(Value::Null);
    // Keys JavaScript leaves undefined are not saved at all
    let mut new_options = Map::new();
    new_options.insert(
        "jsonPayload".into(),
        json!(
            base64::engine::general_purpose::STANDARD
                .encode(serde_json::to_string(&payload).unwrap_or_default())
        ),
    );
    for key in ["webhookUrl", "authHeader"] {
        if let Some(v) = options.get(key) {
            new_options.insert(key.into(), v.clone());
        }
    }
    let headers = options
        .get("customHeaders")
        .filter(|h| !h.is_null())
        .cloned()
        .unwrap_or(json!([]));
    new_options.insert("customHeaders".into(), headers);
    let support = options
        .get("supportVariables")
        .filter(|h| !h.is_null())
        .cloned()
        .unwrap_or(json!(false));
    new_options.insert("supportVariables".into(), support);
    let mut out = Map::new();
    for key in ["enabled", "embedPoster", "types"] {
        if let Some(v) = b.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    out.insert("options".into(), Value::Object(new_options));
    Ok(Value::Object(out))
}

pub async fn get_agent(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(agent): Path<String>,
) -> ApiResult<Json<Value>> {
    agent_name(&viewer, &agent)?;
    admin(&viewer)?;
    let s = app
        .settings
        .value(&format!("/notifications/agents/{agent}"));
    if agent == "webhook" {
        return Ok(Json(webhook_for_answer(&s)?));
    }
    Ok(Json(s))
}

pub async fn post_agent(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(agent): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    agent_name(&viewer, &agent)?;
    admin(&viewer)?;
    let value = if agent == "webhook" {
        webhook_from_body(&body.0)?
    } else {
        body.0.clone()
    };
    let key = agent.clone();
    app.settings
        .update(|d| d["notifications"]["agents"][&key] = value.clone())
        .await
        .map_err(fail)?;
    Ok(Json(value))
}

pub async fn test_agent(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(agent): Path<String>,
    body: Body,
) -> ApiResult<Response> {
    let name = agent_name(&viewer, &agent)?;
    let user = admin(&viewer)?.clone();
    let settings = if agent == "webhook" {
        webhook_from_body(&body.0)?
    } else {
        body.0.clone()
    };
    if crate::notify::agents::test(&app, &agent, &settings, &user).await {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(ApiError::message(
            500,
            format!("Failed to send {name} notification."),
        ))
    }
}

// Audiobooks

fn address(v: &Value) -> Result<String, String> {
    let s = v
        .as_str()
        .ok_or("Expected string")?
        .trim()
        .trim_end_matches('/')
        .to_string();
    let ok = s.is_empty()
        || regex::Regex::new(r"(?i)^https?://[^\s/]+")
            .unwrap()
            .is_match(&s);
    if ok {
        Ok(s)
    } else {
        Err("An address starts with http:// or https://".into())
    }
}

fn book_settings(b: &Value) -> Result<Value, String> {
    let l = &b["listenarr"];
    let a = &b["audiobookshelf"];
    let bool_of = |v: &Value| v.as_bool().ok_or_else(|| "Expected boolean".to_string());
    let str_of = |v: &Value| {
        v.as_str()
            .map(|s| s.trim().to_string())
            .ok_or_else(|| "Expected string".to_string())
    };
    let int_of = |v: &Value| {
        v.as_i64()
            .filter(|n| *n >= 0)
            .ok_or_else(|| "Number must be greater than or equal to 0".to_string())
    };
    let profile = match &l["qualityProfileId"] {
        Value::Null => None,
        v => Some(
            v.as_i64()
                .filter(|n| *n > 0)
                .ok_or("Number must be greater than 0")?,
        ),
    };
    let mut listenarr = json!({
        "enabled": bool_of(&l["enabled"])?,
        "url": address(&l["url"])?,
        "apiKey": str_of(&l["apiKey"])?,
        "externalUrl": address(&l["externalUrl"])?,
        "region": l["region"].as_str().map(|r| r.trim().to_string()).unwrap_or_else(|| "us".into()),
        "rootFolder": l["rootFolder"].as_str().ok_or("Expected string")?,
        "searchNow": bool_of(&l["searchNow"])?,
    });
    if let Some(p) = profile {
        listenarr["qualityProfileId"] = json!(p);
    }
    let shelf = json!({
        "enabled": bool_of(&a["enabled"])?,
        "url": address(&a["url"])?,
        "apiKey": str_of(&a["apiKey"])?,
        "externalUrl": address(&a["externalUrl"])?,
    });
    let out = json!({
        "audiobookshelf": shelf,
        "autoApprove": bool_of(&b["autoApprove"])?,
        "quota": { "quotaLimit": int_of(&b["quota"]["quotaLimit"])?, "quotaDays": int_of(&b["quota"]["quotaDays"])? },
        "listenarr": listenarr,
    });
    if out["listenarr"]["enabled"] == true
        && (out["listenarr"]["url"] == "" || out["listenarr"]["apiKey"] == "")
    {
        return Err("Listenarr needs an address and an API key.".into());
    }
    if out["audiobookshelf"]["enabled"] == true
        && (out["audiobookshelf"]["url"] == "" || out["audiobookshelf"]["apiKey"] == "")
    {
        return Err("Audiobookshelf needs an address and an API key.".into());
    }
    Ok(out)
}

pub async fn get_books(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(app.settings.value("/books")))
}

pub async fn post_books(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let value = book_settings(&body.0).map_err(|m| ApiError::message(400, m))?;
    replace(&app, "books", value).await?;
    crate::books::library::reset();
    let a = app.clone();
    tokio::spawn(async move { crate::books::sync::run(&a).await });
    Ok(Json(app.settings.value("/books")))
}

fn connection(b: &Value) -> Result<(String, String), String> {
    let url = address(&b["url"])?;
    if url.is_empty() {
        return Err("The address is missing.".into());
    }
    let key = b["apiKey"]
        .as_str()
        .ok_or("Expected string")?
        .trim()
        .to_string();
    if key.is_empty() {
        return Err("The API key is missing.".into());
    }
    Ok((url, key))
}

fn describe(name: &str, e: &anyhow::Error) -> String {
    // Seerr's describeProblem: what the server said, or why nothing answered
    let (status, code) =
        if let Some(f) = e.downcast_ref::<crate::books::clients::ListenarrFailure>() {
            (f.status, f.code)
        } else if let Some(n) = e.downcast_ref::<crate::http::NodeError>() {
            (n.status, n.code)
        } else {
            return e.to_string();
        };
    match status {
        Some(401) | Some(403) => format!("{name} answered, but did not accept the API key."),
        Some(s) => format!("{name} answered with error {s}. Check the address."),
        None => format!(
            "Nothing answered at that address ({}).",
            code.map(str::to_string).unwrap_or_else(|| e.to_string())
        ),
    }
}

pub async fn test_listenarr(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let (url, key) = connection(&body.0).map_err(|m| ApiError::message(400, m))?;
    let client = Listenarr::new(
        &app.http,
        &json!({ "url": url, "apiKey": key, "region": "us" }),
    );
    let (profiles, folders) = tokio::join!(client.quality_profiles(), client.root_folders());
    let unable = |e: anyhow::Error| ApiError::message(500, describe("Listenarr", &e));
    let profiles = profiles.map_err(unable)?;
    let folders = folders.map_err(unable)?;
    Ok(Json(json!({
        "qualityProfiles": profiles.iter().map(|p| json!({ "id": p["id"], "name": p["name"], "isDefault": p["isDefault"].as_bool().unwrap_or(false) })).collect::<Vec<_>>(),
        "rootFolders": folders.iter().map(|f| json!({ "id": f["id"], "name": if f["name"].is_null() { f["path"].clone() } else { f["name"].clone() }, "path": f["path"], "isDefault": f["isDefault"].as_bool().unwrap_or(false) })).collect::<Vec<_>>(),
    })))
}

pub async fn test_audiobookshelf(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let (url, key) = connection(&body.0).map_err(|m| ApiError::message(400, m))?;
    let books = Audiobookshelf::new(&app.http, &json!({ "url": url, "apiKey": key }))
        .audiobooks()
        .await
        .map_err(|e| ApiError::message(500, describe("Audiobookshelf", &e)))?;
    Ok(Json(json!({ "bookCount": books.len() })))
}

// Discover sliders

fn slider_data(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

pub async fn save_sliders(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    admin(&viewer)?;
    let Some(list) = body.0.as_array() else {
        return Err(ApiError::Body(
            StatusCode::BAD_REQUEST,
            json!({ "message": "Invalid request body." }),
        ));
    };
    for (i, s) in list.iter().enumerate() {
        let id = s["id"].as_i64().unwrap_or(0);
        let existing = if id != 0 {
            find::<DiscoverSlider>(&app.db, id).await.map_err(fail)?
        } else {
            None
        };
        match existing {
            Some(mut e) => {
                e.enabled = s["enabled"].as_bool().unwrap_or(false);
                e.order = i as i64;
                if !e.is_built_in {
                    e.title = slider_data(&s["title"]);
                    e.data = slider_data(&s["data"]);
                    e.kind = s["type"].as_i64().unwrap_or(e.kind);
                }
                save(&app.db, &mut e).await.map_err(fail)?;
            }
            None => {
                let mut n = DiscoverSlider {
                    is_built_in: false,
                    data: slider_data(&s["data"]),
                    title: slider_data(&s["title"]),
                    enabled: s["enabled"].as_bool().unwrap_or(false),
                    order: i as i64,
                    kind: s["type"].as_i64().unwrap_or(0),
                    ..Default::default()
                };
                save(&app.db, &mut n).await.map_err(fail)?;
            }
        }
    }
    Ok(Json(body.0.clone()).into_response())
}

pub async fn add_slider(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let b = &body.0;
    let mut n = DiscoverSlider {
        is_built_in: false,
        data: slider_data(&b["data"]),
        title: slider_data(&b["title"]),
        enabled: false,
        order: -1,
        kind: b["type"].as_i64().unwrap_or(0),
        ..Default::default()
    };
    save(&app.db, &mut n).await.map_err(fail)?;
    Ok(Json(Value::Object(n.json())))
}

pub async fn reset_sliders(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Response> {
    admin(&viewer)?;
    app.db
        .execute(r#"DELETE FROM "discover_slider""#, &[])
        .await?;
    DiscoverSlider::bootstrap(&app.db).await.map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn update_slider(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    let not_found = || ApiError::message(404, "Slider not found or cannot be updated.");
    let Some(mut e) = find::<DiscoverSlider>(&app.db, id.trim().parse().unwrap_or(0))
        .await
        .map_err(|_| not_found())?
    else {
        return Err(not_found());
    };
    let b = &body.0;
    if !e.is_built_in {
        e.title = slider_data(&b["title"]);
        e.data = slider_data(&b["data"]);
        e.kind = b["type"].as_i64().unwrap_or(e.kind);
    }
    save(&app.db, &mut e).await.map_err(|_| not_found())?;
    Ok(Json(Value::Object(e.json())))
}

pub async fn delete_slider(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    admin(&viewer)?;
    let not_found = || ApiError::message(404, "Slider not found or cannot be deleted.");
    match find::<DiscoverSlider>(&app.db, id.trim().parse().unwrap_or(0))
        .await
        .map_err(|_| not_found())?
    {
        Some(s) if !s.is_built_in => {
            delete::<DiscoverSlider>(&app.db, s.id)
                .await
                .map_err(|_| not_found())?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        _ => Err(not_found()),
    }
}

// Metadata providers

fn result_text(v: i32) -> &'static str {
    match v {
        -1 => "not tested",
        0 => "failed",
        _ => "ok",
    }
}

async fn test_providers(app: &AppRef, tmdb_wanted: bool, tvdb_wanted: bool) -> (i32, i32) {
    let mut tmdb_result = -1;
    let mut tvdb_result = -1;
    if tmdb_wanted {
        tmdb_result = if tmdb(app).tv(1054, None).await.is_ok() {
            1
        } else {
            0
        };
    }
    if tvdb_wanted {
        tvdb_result = if crate::servers::tvdb::login(&app.http, None).await.is_ok() {
            1
        } else {
            0
        };
    }
    (tmdb_result, tvdb_result)
}

pub async fn get_metadata(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    admin(&viewer)?;
    Ok(Json(
        json!({ "tv": app.settings.value("/metadataSettings/tv"), "anime": app.settings.value("/metadataSettings/anime") }),
    ))
}

pub async fn put_metadata(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    admin(&viewer)?;
    let b = &body.0;
    let uses = |p: &str| b["tv"] == p || b["anime"] == p;
    let (tmdb_result, tvdb_result) = test_providers(&app, uses("tmdb"), uses("tvdb")).await;
    let tests = json!({ "tvdb": result_text(tvdb_result), "tmdb": result_text(tmdb_result) });
    if tvdb_result == 0 || tmdb_result == 0 {
        return Ok((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "tests": tests })),
        )
            .into_response());
    }
    replace(
        &app,
        "metadataSettings",
        json!({ "tv": b["tv"], "anime": b["anime"] }),
    )
    .await?;
    Ok(
        Json(json!({ "success": true, "tv": b["tv"], "anime": b["anime"], "tests": tests }))
            .into_response(),
    )
}

pub async fn test_metadata(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    admin(&viewer)?;
    let b = &body.0;
    let (tmdb_result, tvdb_result) = test_providers(
        &app,
        b["tmdb"].as_bool() == Some(true),
        b["tvdb"].as_bool() == Some(true),
    )
    .await;
    let success = !(tvdb_result == 0 || tmdb_result == 0);
    let body = json!({ "success": success, "tests": { "tmdb": result_text(tmdb_result), "tvdb": result_text(tvdb_result) } });
    Ok((
        if success {
            StatusCode::OK
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        },
        Json(body),
    )
        .into_response())
}

/// Lists every slider (used after changes)
pub async fn all_sliders(app: &AppRef) -> Vec<DiscoverSlider> {
    select(
        &app.db,
        r#"SELECT * FROM "discover_slider" ORDER BY "order" ASC"#,
        &[],
    )
    .await
    .unwrap_or_default()
}
