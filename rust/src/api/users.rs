//! /api/v1/user: the user list, accounts, imports, quotas, watch data and
//! each person's settings (Seerr's routes/user).

use crate::http::SendNode;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use super::Body;
use super::common::Query;
use crate::auth::Viewer;
use crate::entity::media::Media;
use crate::entity::media_request::MediaRequest;
use crate::entity::push_subscription::PushSubscription;
use crate::entity::watchlist::Watchlist;
use crate::entity::{count, delete, find_one, find_where, placeholders, save, select};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{Check, Permission, has};
use crate::requests::{quota, remove_request, request_json};
use crate::servers::jellyfin::{Jellyfin, JellyfinError};
use crate::servers::plextv::PlexTv;
use crate::servers::tautulli::Tautulli;
use crate::settings::MediaServerType;
use crate::state::AppRef;
use crate::user::{User, UserSettings, UserType};

pub const MASKED_TOKEN: &str = "****************";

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

fn opt_str(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

/// Seerr's canMakePermissionsChange: only the owner may hand out Admin
pub fn can_grant(permissions: i64, by: &User) -> bool {
    !(permissions & Permission::Admin as i64 != 0 && by.id != 1)
}

/// Seerr's canModifyUser: admins can only be changed by the owner or themselves
pub fn can_modify(user: &User, by: &User) -> bool {
    !user.has_permission(Permission::Admin) || by.id == 1 || by.id == user.id
}

fn page_info(total: i64, take: i64, skip: i64) -> Value {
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
    json!({ "pages": pages, "pageSize": take, "results": total, "page": page })
}

/// A Jellyfin user id without dashes, in lower case, or None when it is not one
pub fn normalize_jellyfin_guid(value: &str) -> Option<String> {
    let n = value.replace('-', "").to_lowercase();
    (n.len() == 32 && n.chars().all(|c| c.is_ascii_hexdigit())).then_some(n)
}

pub async fn list(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    let me = viewer.user()?;
    let mut include: Vec<String> = Vec::new();
    for id in q
        .str("includeIds")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
    {
        if !include.contains(&id.to_string()) {
            include.push(id.to_string());
        }
    }
    let take = q
        .i64("take")
        .unwrap_or_else(|| (include.len() as i64).max(10));
    let skip = q.i64("skip").unwrap_or(0);
    let search = q.str("q").unwrap_or_default().to_lowercase();
    let sort = q.str("sort");
    let direction = match q.str("sortDirection").map(|d| d.to_lowercase()).as_deref() {
        Some("asc") => "ASC",
        Some("desc") => "DESC",
        _ => match sort.as_deref() {
            Some("requests" | "updated") => "DESC",
            _ => "ASC",
        },
    };
    let mut conditions = Vec::new();
    let mut values = Vec::new();
    if !search.is_empty() {
        values.push(json!(format!("%{search}%")));
        conditions.push(r#"(LOWER("user"."username") LIKE $1 OR LOWER("user"."email") LIKE $1 OR LOWER("user"."plexUsername") LIKE $1 OR LOWER("user"."jellyfinUsername") LIKE $1)"#.to_string());
    }
    if !include.is_empty() {
        let start = values.len() + 1;
        for id in &include {
            values.push(json!(id_of(id)));
        }
        conditions.push(format!(
            r#""user"."id" IN {}"#,
            placeholders(start, include.len())
        ));
    }
    let filter = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };
    let order = match sort.as_deref() {
        Some("created") => format!(r#""user"."createdAt" {direction}"#),
        Some("updated") => format!(r#""user"."updatedAt" {direction}"#),
        Some("displayname") => format!(
            r#"CASE WHEN ("user"."username" IS NULL OR "user"."username" = '') THEN (CASE WHEN ("user"."plexUsername" IS NULL OR "user"."plexUsername" = '') THEN (CASE WHEN ("user"."jellyfinUsername" IS NULL OR "user"."jellyfinUsername" = '') THEN "user"."email" ELSE LOWER("user"."jellyfinUsername") END) ELSE LOWER("user"."plexUsername") END) ELSE LOWER("user"."username") END {direction}"#
        ),
        Some("requests") => format!(
            r#"(SELECT COUNT(r."id") FROM "media_request" r WHERE r."requestedById" = "user"."id") {direction}"#
        ),
        Some("usertype") => format!(r#""user"."userType" {direction}"#),
        Some("role") => format!(
            r#"CASE WHEN "user"."id" = 1 THEN 0 WHEN ("user"."permissions" & 2) != 0 THEN 1 ELSE 2 END {direction}"#
        ),
        _ => format!(r#""user"."id" {direction}"#),
    };
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let total = count(
        &app.db,
        &format!(r#"SELECT COUNT(DISTINCT "user"."id") FROM "user" {filter}"#),
        &values,
    )
    .await
    .map_err(fail)?;
    let mut page = values.clone();
    page.push(json!(take));
    page.push(json!(skip));
    let users = User::list(
        &app.db,
        &format!(
            r#"{filter} ORDER BY {order} LIMIT ${} OFFSET ${}"#,
            values.len() + 1,
            values.len() + 2
        ),
        &page,
    )
    .await
    .map_err(fail)?;
    let show = me.has_permission(Permission::ManageUsers);
    Ok(Json(
        // Seerr's list query does not join the settings
        json!({ "pageInfo": page_info(total, take, skip), "results": users.iter().map(|u| {
            let mut j = u.filter_json(show);
            if let Some(o) = j.as_object_mut() {
                o.shift_remove("settings");
            }
            j
        }).collect::<Vec<_>>() }),
    ))
}

pub async fn create(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult<Response> {
    viewer.needs(Permission::ManageUsers)?;
    let b = &body.0;
    let email = b["email"]
        .as_str()
        .filter(|e| !e.is_empty())
        .or(b["username"].as_str())
        .unwrap_or("")
        .to_string();
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    if User::find_by_email(&app.db, &email)
        .await
        .map_err(fail)?
        .is_some()
    {
        return Err(ApiError::Body(
            StatusCode::CONFLICT,
            json!({ "message": "User already exists with submitted email.", "errors": ["USER_EXISTS"] }),
        ));
    }
    let password = b["password"]
        .as_str()
        .filter(|p| !p.is_empty())
        .map(str::to_string);
    if password.is_none() && !app.settings.bool("/notifications/agents/email/enabled") {
        return Err(ApiError::message(
            500,
            "Email notifications must be enabled",
        ));
    }
    let mut user = User {
        email: email.clone(),
        avatar: b["avatar"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| crate::user::gravatar(&email)),
        username: b["username"].as_str().map(str::to_string),
        permissions: app.settings.i64("/main/defaultPermissions"),
        plex_token: Some(String::new()),
        user_type: UserType::Local as i64,
        ..Default::default()
    };
    let generated = match &password {
        Some(p) => {
            user.set_password(p).map_err(fail)?;
            None
        }
        None => {
            let p = random_password();
            user.set_password(&p).map_err(fail)?;
            Some(p)
        }
    };
    user.save(&app.db).await.map_err(fail)?;
    if let Some(p) = generated {
        crate::notify::email::send_generated_password(&app, &user, &p).await;
    }
    // The new row as saved: Seerr works out the display name and request count
    // only when a user is read
    let mut out = user.filtered();
    if let Some(o) = out.as_object_mut() {
        o.shift_remove("displayName");
        o.shift_remove("requestCount");
    }
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

/// 16 characters like nanoid's
pub fn random_password() -> String {
    use rand::Rng;
    const ALPHABET: &[u8] = b"useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict";
    let mut rng = rand::rng();
    (0..16)
        .map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char)
        .collect()
}

pub async fn register_push(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    let user = viewer.user()?;
    let b = &body.0;
    let endpoint = b["endpoint"].as_str().unwrap_or("").to_string();
    let auth = b["auth"].as_str().unwrap_or("").to_string();
    let fail = |_| ApiError::message(500, "Failed to register subscription.");
    let existing: Option<PushSubscription> = find_one(
        &app.db,
        r#""endpoint" = $1 AND "userId" = $2"#,
        &[json!(endpoint), json!(user.id)],
    )
    .await
    .map_err(fail)?;
    if let Some(mut sub) = existing {
        if sub.endpoint == endpoint && sub.auth != auth {
            sub.auth = auth;
            sub.p256dh = b["p256dh"].as_str().unwrap_or("").to_string();
            sub.user_agent = b["userAgent"].as_str().map(str::to_string);
            save(&app.db, &mut sub).await.map_err(fail)?;
        }
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    if !auth.is_empty() {
        let stale: Vec<PushSubscription> = find_where(
            &app.db,
            r#""userId" = $1 AND "auth" = $2 AND "endpoint" != $3"#,
            &[json!(user.id), json!(auth), json!(endpoint)],
        )
        .await
        .map_err(fail)?;
        for s in stale {
            delete::<PushSubscription>(&app.db, s.id)
                .await
                .map_err(fail)?;
        }
    }
    let mut sub = PushSubscription {
        endpoint,
        auth,
        p256dh: b["p256dh"].as_str().unwrap_or("").to_string(),
        user_agent: b["userAgent"].as_str().map(str::to_string),
        user_id: Some(user.id),
        ..Default::default()
    };
    save(&app.db, &mut sub).await.map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn own_or_admin(viewer: &Viewer, id: i64) -> Result<&User, ApiError> {
    let user = viewer.user()?;
    if !user.has_permission(Permission::ManageUsers) && user.id != id {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this user's settings.",
        ));
    }
    Ok(user)
}

fn own(viewer: &Viewer, id: i64) -> Result<&User, ApiError> {
    let user = viewer.user()?;
    if user.id != id {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this user's settings.",
        ));
    }
    Ok(user)
}

async fn sub_json(app: &AppRef, s: &PushSubscription) -> Value {
    let mut m = s.json();
    let user = match s.user_id {
        Some(id) => User::find(&app.db, id).await.ok().flatten(),
        None => None,
    };
    m.insert("user".into(), user.map(|u| u.json()).unwrap_or(Value::Null));
    Value::Object(m)
}

pub async fn push_subscriptions(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    own_or_admin(&viewer, id)?;
    let subs: Vec<PushSubscription> = find_where(&app.db, r#""userId" = $1"#, &[json!(id)])
        .await
        .map_err(|_| ApiError::message(404, "User subscriptions not found."))?;
    let mut out = Vec::new();
    for s in &subs {
        out.push(sub_json(&app, s).await);
    }
    Ok(Json(Value::Array(out)))
}

pub async fn push_subscription(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path((id, endpoint)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    own_or_admin(&viewer, id)?;
    match find_one::<PushSubscription>(
        &app.db,
        r#""userId" = $1 AND "endpoint" = $2"#,
        &[json!(id), json!(endpoint)],
    )
    .await
    .ok()
    .flatten()
    {
        Some(s) => Ok(Json(sub_json(&app, &s).await)),
        None => Err(ApiError::message(404, "User subscription not found.")),
    }
}

pub async fn delete_push_subscription(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path((id, endpoint)): Path<(String, String)>,
) -> ApiResult<Response> {
    let id = id_of(&id);
    let me = own_or_admin(&viewer, id)?;
    let fail = |_| ApiError::message(500, "User push subcription not found");
    let Some(sub) = find_one::<PushSubscription>(
        &app.db,
        r#""userId" = $1 AND "endpoint" = $2"#,
        &[json!(id), json!(endpoint)],
    )
    .await
    .map_err(fail)?
    else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    if let Some(owner) = User::find(&app.db, id).await.map_err(fail)?
        && !can_modify(&owner, me)
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this user's settings.",
        ));
    }
    delete::<PushSubscription>(&app.db, sub.id)
        .await
        .map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn get_user(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let me = viewer.user()?;
    let Some(user) = User::find(&app.db, id_of(&id)).await.ok().flatten() else {
        return Err(ApiError::message(404, "User not found."));
    };
    Ok(Json(user.filter_json(
        me.id == user.id || me.has_permission(Permission::ManageUsers),
    )))
}

pub async fn by_jellyfin_id(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let me = viewer.user()?;
    let Some(guid) = normalize_jellyfin_guid(&id) else {
        return Err(ApiError::message(400, "Invalid Jellyfin User ID."));
    };
    let Some(user) = User::find_by_jellyfin_id(&app.db, &guid)
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "User not found."));
    };
    Ok(Json(
        user.filter_json(me.has_permission(Permission::ManageUsers)),
    ))
}

pub async fn user_requests(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let me = viewer.user()?;
    let take = q.i64("take").unwrap_or(20);
    let skip = q.i64("skip").unwrap_or(0);
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let Some(user) = User::find(&app.db, id_of(&id)).await.map_err(fail)? else {
        return Err(ApiError::message(404, "User not found."));
    };
    if user.id != me.id && !me.has_any(&[Permission::ManageRequests, Permission::RequestView]) {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this user's requests.",
        ));
    }
    let total = count(
        &app.db,
        r#"SELECT COUNT(*) FROM "media_request" WHERE "requestedById" = $1"#,
        &[json!(user.id)],
    )
    .await
    .map_err(fail)?;
    let rows: Vec<MediaRequest> = find_where(
        &app.db,
        r#""requestedById" = $1 ORDER BY "id" DESC LIMIT $2 OFFSET $3"#,
        &[json!(user.id), json!(take), json!(skip)],
    )
    .await
    .map_err(fail)?;
    let mut results = Vec::new();
    for r in &rows {
        results.push(crate::requests::list_shape(request_json(&app, r).await));
    }
    Ok(Json(
        json!({ "pageInfo": page_info(total, take, skip), "results": results }),
    ))
}

/// A user as Seerr's bulk change answers: the saved plain object, so with its
/// settings and with the columns it never reads back as null. The settings'
/// tokens are shown masked, as Seerr's other answers do, rather than in full.
fn bulk_json(user: &User) -> Value {
    let mut j = user.json();
    if let Some(o) = j.as_object_mut() {
        let settings = match &user.settings {
            Some(s) => {
                let mut v = s.json(true);
                for k in [
                    "pushbulletAccessToken",
                    "pushoverApplicationToken",
                    "pushoverUserKey",
                ] {
                    if let Some(t) = v.get_mut(k)
                        && t.as_str().is_some_and(|t| !t.is_empty())
                    {
                        *t = json!(MASKED_TOKEN);
                    }
                }
                v
            }
            None => Value::Null,
        };
        o.insert("settings".into(), settings);
        for k in [
            "password",
            "resetPasswordGuid",
            "jellyfinDeviceId",
            "jellyfinAuthToken",
            "plexToken",
        ] {
            o.insert(k.into(), Value::Null);
        }
    }
    j
}

pub async fn bulk_permissions(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    let me = viewer.needs(Permission::ManageUsers)?;
    let b = &body.0;
    let permissions = opt_i64(&b["permissions"]).unwrap_or(0);
    if !can_grant(permissions, me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to grant this level of access",
        ));
    }
    let ids: Vec<i64> = b["ids"]
        .as_array()
        .map(|l| l.iter().filter_map(opt_i64).collect())
        .unwrap_or_default();
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let mut out = Vec::new();
    for id in ids.into_iter().filter(|id| me.id == 1 || *id != 1) {
        let Some(mut user) = User::find(&app.db, id).await.map_err(fail)? else {
            continue;
        };
        if user.id == me.id || !can_modify(&user, me) {
            continue;
        }
        user.permissions = permissions;
        user.updated_at = crate::db::now();
        user.save(&app.db).await.map_err(fail)?;
        out.push(bulk_json(&user));
    }
    Ok(Json(Value::Array(out)))
}

pub async fn update_user(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let me = viewer.needs(Permission::ManageUsers)?;
    let Some(mut user) = User::find(&app.db, id_of(&id)).await.ok().flatten() else {
        return Err(ApiError::message(404, "User not found."));
    };
    if user.id == 1 && me.id != 1 {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this user",
        ));
    }
    let b = &body.0;
    let wanted = opt_i64(&b["permissions"]);
    if !can_modify(&user, me)
        || (me.id == user.id && wanted.is_some() && wanted != Some(user.permissions))
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this user",
        ));
    }
    if !can_grant(wanted.unwrap_or(0), me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to grant this level of access",
        ));
    }
    // Object.assign with what was sent: TypeORM leaves a column alone when its
    // value is undefined; after saving, a nullable one reads null and the others
    // stay undefined. The display name is the one worked out when the user was read.
    // When nothing changes TypeORM writes nothing, and the unsent name stays
    // undefined in the answer too.
    let display_name = user.display_name();
    let username_sent = b.get("username").is_some_and(|v| !v.is_null());
    let (old_username, old_permissions) = (user.username.clone(), user.permissions);
    if username_sent {
        user.username = opt_str(&b["username"]);
    }
    if let Some(p) = wanted {
        user.permissions = p;
    }
    let changed = user.username != old_username || user.permissions != old_permissions;
    if changed {
        user.updated_at = crate::db::now();
        user.save(&app.db)
            .await
            .map_err(|_| ApiError::message(404, "User not found."))?;
    }
    let mut out = user.filtered();
    if let Some(o) = out.as_object_mut() {
        if !username_sent {
            if changed {
                o.insert("username".into(), Value::Null);
            } else {
                o.shift_remove("username");
            }
        }
        if wanted.is_none() {
            o.shift_remove("permissions");
        }
        o.insert("displayName".into(), json!(display_name));
    }
    Ok(Json(out))
}

pub async fn delete_user(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let me = viewer.needs(Permission::ManageUsers)?;
    let fail = |_| ApiError::message(500, "Something went wrong deleting the user");
    let Some(user) = User::find(&app.db, id_of(&id)).await.map_err(fail)? else {
        return Err(ApiError::message(404, "User not found."));
    };
    if user.id == 1 {
        return Err(ApiError::message(405, "This account cannot be deleted."));
    }
    if user.has_permission(Permission::Admin) && me.id != 1 {
        return Err(ApiError::message(
            405,
            "You cannot delete users with administrative privileges.",
        ));
    }
    let requests: Vec<MediaRequest> =
        find_where(&app.db, r#""requestedById" = $1"#, &[json!(user.id)])
            .await
            .map_err(fail)?;
    // Seerr loads the user with their requests and answers with them as removed
    // (TypeORM takes the ids off removed rows); each has its media without seasons
    let mut removed = Vec::with_capacity(requests.len());
    for r in &requests {
        let mut j = crate::requests::list_shape(request_json(&app, r).await);
        if let Some(o) = j.as_object_mut() {
            o.shift_remove("id");
        }
        removed.push(j);
    }
    for r in &requests {
        remove_request(&app, r).await.map_err(fail)?;
    }
    app.db
        .execute(r#"DELETE FROM "user" WHERE "id" = $1"#, &[json!(user.id)])
        .await
        .map_err(|e| fail(e.into()))?;
    let mut out = user.filtered();
    if let Some(o) = out.as_object_mut() {
        o.insert("requests".into(), Value::Array(removed));
    }
    Ok(Json(out))
}

pub async fn import_from_plex(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    viewer.needs(Permission::ManageUsers)?;
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let main = User::find(&app.db, 1).await.map_err(fail)?.ok_or_else(|| {
        ApiError::message(
            500,
            crate::error::entity_not_found(
                "User",
                &json!({ "select": { "id": true, "plexToken": true }, "where": { "id": 1 } }),
            ),
        )
    })?;
    let plex = PlexTv::new(&app.http, main.plex_token.as_deref().unwrap_or(""));
    let wanted: Option<Vec<String>> = body.0["plexIds"]
        .as_array()
        .map(|l| l.iter().map(|v| opt_str(v).unwrap_or_default()).collect());
    let machine = app.settings.str("/plex/machineId");
    let mut created = Vec::new();
    let mut refreshed = 0;
    for raw in plex.users().await.map_err(fail)? {
        let account = &raw["$"];
        let Some(email) = account["email"].as_str().filter(|e| !e.is_empty()) else {
            continue;
        };
        let plex_id = account["id"]
            .as_str()
            .and_then(|i| i.parse::<i64>().ok())
            .unwrap_or(0);
        let account_id = account["id"].as_str().unwrap_or("").to_string();
        if let Some(mut user) = User::find_by_plex(&app.db, plex_id, email)
            .await
            .map_err(fail)?
        {
            user.avatar = account["thumb"].as_str().unwrap_or("").to_string();
            user.email = email.to_string();
            user.plex_username = account["username"].as_str().map(str::to_string);
            if user.user_type == UserType::Local as i64 {
                user.user_type = UserType::Plex as i64;
                user.plex_id = Some(plex_id);
            }
            user.updated_at = crate::db::now();
            user.save(&app.db).await.map_err(fail)?;
            refreshed += 1;
        } else if wanted.as_ref().is_none_or(|w| w.contains(&account_id))
            && plex.check_user_access(plex_id, &machine).await
        {
            let mut user = User {
                plex_username: account["username"].as_str().map(str::to_string),
                email: email.to_string(),
                permissions: app.settings.i64("/main/defaultPermissions"),
                plex_id: Some(plex_id),
                plex_token: Some(String::new()),
                avatar: account["thumb"].as_str().unwrap_or("").to_string(),
                user_type: UserType::Plex as i64,
                ..Default::default()
            };
            user.save(&app.db).await.map_err(fail)?;
            created.push(user.filtered());
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(json!({ "createdUsers": created, "refreshedUsers": refreshed })),
    )
        .into_response())
}

pub async fn import_from_jellyfin(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Response> {
    viewer.needs(Permission::ManageUsers)?;
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let admin = User::find(&app.db, 1).await.map_err(fail)?.ok_or_else(|| {
        ApiError::message(
            500,
            crate::error::entity_not_found(
                "User",
                &json!({
                    "where": { "id": 1 },
                    "select": ["id", "jellyfinDeviceId", "jellyfinUserId"],
                    "order": { "id": "ASC" },
                }),
            ),
        )
    })?;
    let mut client = Jellyfin::new(
        &app.http,
        &app.settings.jellyfin_host(),
        Some(&app.settings.str("/jellyfin/apiKey")),
        admin.jellyfin_device_id.as_deref(),
        app.settings.media_server(),
    );
    client.set_user_id(Some(admin.jellyfin_user_id.clone().unwrap_or_default()));
    let found = client.users().await.map_err(|e| fail(e.into()))?;
    let by_id: Vec<(String, Value)> = found
        .into_iter()
        .filter_map(|u| {
            u["Id"]
                .as_str()
                .and_then(normalize_jellyfin_guid)
                .map(|g| (g, u.clone()))
        })
        .collect();
    let kind = if app.settings.media_server() == MediaServerType::Jellyfin {
        UserType::Jellyfin
    } else {
        UserType::Emby
    };
    let mut created = Vec::new();
    for raw in body.0["jellyfinUserIds"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let Some(guid) = raw.as_str().and_then(normalize_jellyfin_guid) else {
            continue;
        };
        let jf = by_id
            .iter()
            .find(|(g, _)| *g == guid)
            .map(|(_, u)| u.clone())
            .unwrap_or(Value::Null);
        if User::find_by_jellyfin_id(&app.db, &guid)
            .await
            .map_err(fail)?
            .is_some()
        {
            continue;
        }
        use base64::Engine;
        let name = jf["Name"].as_str().map(str::to_string);
        let jf_id = jf["Id"].as_str().map(str::to_string);
        let mut user = User {
            jellyfin_username: name.clone(),
            jellyfin_user_id: jf_id.clone(),
            jellyfin_device_id: Some(
                base64::engine::general_purpose::STANDARD
                    .encode(format!("BOT_seerr_{}", name.clone().unwrap_or_default())),
            ),
            email: name.clone().unwrap_or_default(),
            permissions: app.settings.i64("/main/defaultPermissions"),
            avatar: format!(
                "/avatarproxy/{}",
                jf_id.clone().unwrap_or_else(|| "undefined".into())
            ),
            user_type: kind as i64,
            ..Default::default()
        };
        user.save(&app.db).await.map_err(fail)?;
        created.push(user.filtered());
    }
    Ok((StatusCode::CREATED, Json(Value::Array(created))).into_response())
}

pub async fn user_quota(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let me = viewer.user()?;
    let id = id_of(&id);
    if id != me.id
        && !has(
            &[Permission::ManageUsers, Permission::ManageRequests],
            me.permissions,
            Check::And,
        )
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this user's request limits.",
        ));
    }
    let Some(user) = User::find(&app.db, id).await.ok().flatten() else {
        return Err(ApiError::message(
            404,
            crate::error::entity_not_found("User", &json!({ "where": { "id": id } })),
        ));
    };
    Ok(Json(quota(&app, &user).await))
}

pub async fn user_watch_data(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    own_or_admin(&viewer, id)?;
    let settings = app.settings.value("/tautulli");
    let configured = settings["hostname"].as_str().is_some_and(|h| !h.is_empty())
        && settings["port"].as_i64().unwrap_or(0) != 0
        && settings["apiKey"].as_str().is_some_and(|k| !k.is_empty());
    if !configured {
        return Err(ApiError::message(404, "Tautulli API not configured."));
    }
    let fail = |_| ApiError::message(500, "Failed to fetch user watch data.");
    let Some(user) = User::find(&app.db, id).await.map_err(fail)? else {
        return Err(fail(anyhow::anyhow!("no user")));
    };
    let tautulli = Tautulli::new(&app.http, &settings);
    let plex_id = user.plex_id.unwrap_or(0);
    let stats = tautulli.user_watch_stats(plex_id).await.map_err(fail)?;
    let history = tautulli.user_watch_history(plex_id).await.map_err(fail)?;
    let key_of = |r: &Value, k: &str| {
        r[k].as_i64()
            .or_else(|| r[k].as_str().and_then(|s| s.parse().ok()))
    };
    let movie_keys: Vec<i64> = history
        .iter()
        .filter(|r| r["media_type"] == "movie")
        .filter_map(|r| key_of(r, "rating_key"))
        .collect();
    let show_keys: Vec<i64> = history
        .iter()
        .filter(|r| r["media_type"] == "episode")
        .filter_map(|r| key_of(r, "grandparent_rating_key"))
        .collect();
    let mut found: Vec<Media> = Vec::new();
    for (kind, keys) in [("movie", &movie_keys), ("tv", &show_keys)] {
        if keys.is_empty() {
            continue;
        }
        let values: Vec<Value> = keys.iter().map(|k| json!(k.to_string())).collect();
        let list = placeholders(2, values.len());
        let mut all = vec![json!(kind)];
        all.extend(values);
        let rows: Vec<Media> = select(&app.db, &format!(r#"SELECT * FROM "media" WHERE "mediaType" = $1 AND ("ratingKey" IN {list} OR "ratingKey4k" IN {list})"#), &all).await.map_err(fail)?;
        found.extend(rows);
    }
    let position = |m: &Media| {
        history
            .iter()
            .position(|r| {
                let wanted = if r["media_type"] == "movie" {
                    key_of(r, "rating_key")
                } else {
                    key_of(r, "grandparent_rating_key")
                };
                let matches = |k: &Option<String>| {
                    k.as_deref()
                        .and_then(|k| k.parse::<i64>().ok())
                        .is_some_and(|k| Some(k) == wanted)
                };
                matches(&m.rating_key) || matches(&m.rating_key4k)
            })
            .map(|p| p as i64)
            .unwrap_or(-1)
    };
    found.sort_by_key(|m| position(m));
    let mut recent = Vec::new();
    for m in &found {
        recent.push(Value::Object(crate::requests::media_json(&app, m).await));
    }
    Ok(Json(
        json!({ "recentlyWatched": recent, "playCount": stats["total_plays"] }),
    ))
}

pub async fn user_watchlist(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let me = viewer.user()?;
    let id = id_of(&id);
    if id != me.id && !me.has_any(&[Permission::ManageRequests, Permission::WatchlistView]) {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this user's Watchlist.",
        ));
    }
    const PER_PAGE: i64 = 20;
    let page = q.i64("page").unwrap_or(1);
    let offset = (page - 1) * PER_PAGE;
    let Some(user) = User::find(&app.db, id).await? else {
        return Err(ApiError::message(
            500,
            crate::error::entity_not_found(
                "User",
                &json!({ "where": { "id": id }, "select": ["id", "plexToken"] }),
            ),
        ));
    };
    let total = count(
        &app.db,
        r#"SELECT COUNT(*) FROM "watchlist" WHERE "requestedById" = $1"#,
        &[json!(user.id)],
    )
    .await?;
    if total > 0 {
        let rows: Vec<Watchlist> = find_where(
            &app.db,
            r#""requestedById" = $1 ORDER BY "id" LIMIT $2 OFFSET $3"#,
            &[json!(user.id), json!(PER_PAGE), json!(offset)],
        )
        .await?;
        // The rows with their person and media, which Seerr loads eagerly
        let mut results = Vec::with_capacity(rows.len());
        for w in &rows {
            let mut j = w.json();
            let requested_by = match w.requested_by_id {
                Some(uid) => User::find(&app.db, uid).await.ok().flatten(),
                None => None,
            };
            j.insert(
                "requestedBy".into(),
                requested_by.map(|u| u.json()).unwrap_or(Value::Null),
            );
            let media = match w.media_id {
                Some(mid) => crate::entity::find::<crate::entity::media::Media>(&app.db, mid)
                    .await
                    .ok()
                    .flatten(),
                None => None,
            };
            j.insert(
                "media".into(),
                match media {
                    Some(m) => Value::Object(crate::requests::media_json(&app, &m).await),
                    None => Value::Null,
                },
            );
            results.push(Value::Object(j));
        }
        return Ok(Json(json!({
            "page": page,
            "totalPages": (total as f64 / PER_PAGE as f64).ceil() as i64,
            "totalResults": total,
            "results": results,
        })));
    }
    let Some(token) = user.plex_token.clone().filter(|t| !t.is_empty()) else {
        return Ok(Json(
            json!({ "page": 1, "totalPages": 1, "totalResults": 0, "results": [] }),
        ));
    };
    let list = PlexTv::new(&app.http, &token)
        .watchlist(offset, PER_PAGE)
        .await;
    let total = list["totalSize"].as_i64().unwrap_or(0);
    let results: Vec<Value> = list["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|i| json!({ "id": i["tmdbId"], "ratingKey": i["ratingKey"], "title": i["title"], "mediaType": if i["type"] == "show" { "tv" } else { "movie" }, "tmdbId": i["tmdbId"] }))
        .collect();
    Ok(Json(
        json!({ "page": page, "totalPages": (total as f64 / PER_PAGE as f64).ceil() as i64, "totalResults": total, "results": results }),
    ))
}

// Each person's settings

async fn target(app: &AppRef, id: i64) -> Result<User, ApiError> {
    User::find(&app.db, id)
        .await
        .map_err(|e| ApiError::message(500, e.to_string()))?
        .ok_or_else(|| ApiError::message(404, "User not found."))
}

fn settings_or_new(user: &mut User) -> &mut UserSettings {
    user.settings.get_or_insert_with(|| UserSettings {
        locale: String::new(),
        ..Default::default()
    })
}

pub async fn get_main(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    own_or_admin(&viewer, id)?;
    let user = target(&app, id).await?;
    let q = app.settings.value("/main/defaultQuotas");
    let s = user.settings.as_ref();
    let mut m = Map::new();
    m.insert("username".into(), json!(user.username));
    m.insert("email".into(), json!(user.email));
    let put = |m: &mut Map<String, Value>, k: &str, v: Option<Value>| {
        if let Some(v) = v {
            m.insert(k.into(), v);
        }
    };
    put(&mut m, "locale", s.map(|s| json!(s.locale)));
    put(
        &mut m,
        "discoverRegion",
        s.map(|s| json!(s.discover_region)),
    );
    put(
        &mut m,
        "streamingRegion",
        s.map(|s| json!(s.streaming_region)),
    );
    put(
        &mut m,
        "originalLanguage",
        s.map(|s| json!(s.original_language)),
    );
    m.insert("movieQuotaLimit".into(), json!(user.movie_quota_limit));
    m.insert("movieQuotaDays".into(), json!(user.movie_quota_days));
    m.insert("tvQuotaLimit".into(), json!(user.tv_quota_limit));
    m.insert("tvQuotaDays".into(), json!(user.tv_quota_days));
    // Left out when the settings have no such default (undefined)
    for (k, v) in [
        ("globalMovieQuotaDays", &q["movie"]["quotaDays"]),
        ("globalMovieQuotaLimit", &q["movie"]["quotaLimit"]),
        ("globalTvQuotaDays", &q["tv"]["quotaDays"]),
        ("globalTvQuotaLimit", &q["tv"]["quotaLimit"]),
    ] {
        if !v.is_null() {
            m.insert(k.into(), v.clone());
        }
    }
    put(
        &mut m,
        "watchlistSyncMovies",
        s.map(|s| json!(s.watchlist_sync_movies)),
    );
    put(
        &mut m,
        "watchlistSyncTv",
        s.map(|s| json!(s.watchlist_sync_tv)),
    );
    Ok(Json(Value::Object(m)))
}

pub async fn post_main(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    let me = own_or_admin(&viewer, id)?;
    let mut user = target(&app, id).await?;
    if (user.id == 1 && me.id != 1) || !can_modify(&user, me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this user's settings.",
        ));
    }
    let b = &body.0;
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    let old_email = user.email.clone();
    user.username = opt_str(&b["username"]);
    if user.user_type != UserType::Plex as i64 {
        user.email = b["email"]
            .as_str()
            .filter(|e| !e.is_empty())
            .map(str::to_string)
            .or(user.jellyfin_username.clone().filter(|j| !j.is_empty()))
            .unwrap_or(user.email.clone());
    }
    let taken = count(
        &app.db,
        r#"SELECT COUNT(*) FROM "user" WHERE "email" = $1 AND "id" != $2"#,
        &[json!(user.email), json!(user.id)],
    )
    .await
    .map_err(fail)?
        > 0;
    if old_email != user.email && taken {
        return Err(ApiError::message(400, "INVALID_EMAIL"));
    }
    if !user.has_permission(Permission::ManageUsers) && me.id != user.id {
        user.movie_quota_days = opt_i64(&b["movieQuotaDays"]);
        user.movie_quota_limit = opt_i64(&b["movieQuotaLimit"]);
        user.tv_quota_days = opt_i64(&b["tvQuotaDays"]);
        user.tv_quota_limit = opt_i64(&b["tvQuotaLimit"]);
    }
    {
        let s = settings_or_new(&mut user);
        s.locale = b["locale"].as_str().unwrap_or("").to_string();
        s.discover_region = opt_str(&b["discoverRegion"]);
        s.streaming_region = opt_str(&b["streamingRegion"]);
        s.original_language = opt_str(&b["originalLanguage"]);
        s.watchlist_sync_movies = b["watchlistSyncMovies"].as_bool();
        s.watchlist_sync_tv = b["watchlistSyncTv"].as_bool();
    }
    user.updated_at = crate::db::now();
    user.save(&app.db).await.map_err(fail)?;
    user.save_settings(&app.db).await.map_err(fail)?;
    let s = user.settings.as_ref();
    Ok(Json(json!({
        "username": user.username,
        "locale": s.map(|s| s.locale.clone()),
        "discoverRegion": s.and_then(|s| s.discover_region.clone()),
        "streamingRegion": s.and_then(|s| s.streaming_region.clone()),
        "originalLanguage": s.and_then(|s| s.original_language.clone()),
        "watchlistSyncMovies": s.and_then(|s| s.watchlist_sync_movies),
        "watchlistSyncTv": s.and_then(|s| s.watchlist_sync_tv),
        "email": user.email,
    })))
}

pub async fn get_password(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    own_or_admin(&viewer, id)?;
    let user = target(&app, id).await?;
    Ok(Json(
        json!({ "hasPassword": user.password.as_deref().is_some_and(|p| !p.is_empty()) }),
    ))
}

pub async fn post_password(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Response> {
    let id = id_of(&id);
    let me = own_or_admin(&viewer, id)?;
    let mut user = target(&app, id).await?;
    let b = &body.0;
    let new = b["newPassword"].as_str().unwrap_or("");
    if new.chars().count() < 8 {
        return Err(ApiError::message(
            400,
            "Password must be at least 8 characters.",
        ));
    }
    if (user.id == 1 && me.id != 1)
        || (user.has_permission(Permission::Admin) && user.id != me.id && me.id != 1)
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this user's password.",
        ));
    }
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    if me.has_permission(Permission::ManageUsers) && me.id != user.id {
        user.set_password(new).map_err(fail)?;
        user.save(&app.db).await.map_err(fail)?;
        tracing::debug!(label = "User Settings", "Password overriden by user.");
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    if user.password.as_deref().is_some_and(|p| !p.is_empty())
        && !b["currentPassword"]
            .as_str()
            .is_some_and(|c| user.password_matches(c))
    {
        return Err(ApiError::message(403, "Current password is invalid."));
    }
    user.set_password(new).map_err(fail)?;
    user.save(&app.db).await.map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn json_error(status: u16, body: Value) -> ApiError {
    ApiError::Body(
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        body,
    )
}

pub async fn link_plex(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Response> {
    let me = own(&viewer, id_of(&id))?;
    if app.settings.media_server() != MediaServerType::Plex {
        return Err(json_error(
            500,
            json!({ "message": "Plex login is disabled" }),
        ));
    }
    let account = PlexTv::new(&app.http, body.0["authToken"].as_str().unwrap_or(""))
        .user()
        .await
        .map_err(|e| ApiError::message(500, e.to_string()))?;
    if count(
        &app.db,
        r#"SELECT COUNT(*) FROM "user" WHERE "plexId" = $1"#,
        &[json!(account.id)],
    )
    .await?
        > 0
    {
        return Err(json_error(
            422,
            json!({ "message": "This Plex account is already linked to a Seerr user" }),
        ));
    }
    let mut user = target(&app, me.id).await?;
    if user.email != account.email {
        return Err(json_error(
            422,
            json!({ "message": "This Plex account is registered under a different email address." }),
        ));
    }
    user.user_type = UserType::Plex as i64;
    user.plex_id = Some(account.id);
    user.plex_username = Some(account.username.clone());
    user.plex_token = Some(account.auth_token.clone());
    user.save(&app.db).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn unlink_checks(app: &AppRef, viewer: &Viewer, id: i64) -> Result<User, ApiError> {
    let me = own_or_admin(viewer, id)?;
    let Some(user) = User::find(&app.db, id)
        .await
        .map_err(|e| json_error(500, json!({ "message": e.to_string() })))?
    else {
        return Err(json_error(404, json!({ "message": "User not found." })));
    };
    if user.id == 1 {
        return Err(json_error(
            400,
            json!({ "message": "Cannot unlink media server accounts for the primary administrator." }),
        ));
    }
    if !can_modify(&user, me) {
        return Err(json_error(
            403,
            json!({ "message": "You do not have permission to modify this user's settings." }),
        ));
    }
    if user.email.is_empty() || user.password.as_deref().is_none_or(str::is_empty) {
        return Err(json_error(
            400,
            json!({ "message": "User does not have a local email or password set." }),
        ));
    }
    Ok(user)
}

pub async fn unlink_plex(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let id = id_of(&id);
    own_or_admin(&viewer, id)?;
    if app.settings.media_server() != MediaServerType::Plex {
        return Err(json_error(
            500,
            json!({ "message": "Plex login is disabled" }),
        ));
    }
    let mut user = unlink_checks(&app, &viewer, id).await?;
    user.user_type = UserType::Local as i64;
    user.plex_id = None;
    user.plex_username = None;
    user.plex_token = None;
    user.save(&app.db)
        .await
        .map_err(|e| json_error(500, json!({ "message": e.to_string() })))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn bot_device(user: &User) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(if user.id == 1 {
        "BOT_seerr".to_string()
    } else {
        format!("BOT_seerr_{}", user.username.clone().unwrap_or_default())
    })
}

fn client_ip(ip: &str) -> Option<String> {
    match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(_)) => Some(ip.to_string()),
        Ok(std::net::IpAddr::V6(_)) => Some(ip.strip_prefix("::ffff:").unwrap_or(ip).to_string()),
        Err(_) => None,
    }
}

pub async fn link_jellyfin(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Response> {
    let me = own(&viewer, id_of(&id))?;
    if !app.settings.media_server().is_jellyfin_or_emby() {
        return Err(json_error(
            500,
            json!({ "message": "Jellyfin/Emby login is disabled" }),
        ));
    }
    let b = &body.0;
    let username = b["username"].as_str().unwrap_or("");
    if count(
        &app.db,
        r#"SELECT COUNT(*) FROM "user" WHERE "jellyfinUsername" = $1"#,
        &[json!(username)],
    )
    .await?
        > 0
    {
        return Err(json_error(
            422,
            json!({ "message": "The specified account is already linked to a Seerr user" }),
        ));
    }
    let device = bot_device(me);
    let client = Jellyfin::new(
        &app.http,
        &app.settings.jellyfin_host(),
        None,
        Some(&device),
        app.settings.media_server(),
    );
    let account = match client
        .login(
            username,
            b["password"].as_str().unwrap_or(""),
            client_ip(&viewer.ip).as_deref(),
        )
        .await
    {
        Ok(a) => a,
        Err(JellyfinError::InvalidCredentials) => {
            return Err(json_error(401, json!({ "code": "INVALID_CREDENTIALS" })));
        }
        Err(_) => return Ok(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
    };
    if count(
        &app.db,
        r#"SELECT COUNT(*) FROM "user" WHERE "jellyfinUserId" = $1"#,
        &[json!(account.user.id)],
    )
    .await?
        > 0
    {
        return Err(json_error(
            422,
            json!({ "message": "The specified account is already linked to a Seerr user" }),
        ));
    }
    let mut user = target(&app, me.id).await?;
    user.user_type = if app.settings.media_server() == MediaServerType::Emby {
        UserType::Emby
    } else {
        UserType::Jellyfin
    } as i64;
    user.jellyfin_user_id = Some(account.user.id.clone());
    user.jellyfin_username = Some(account.user.name.clone());
    user.jellyfin_auth_token = Some(account.access_token.clone());
    user.jellyfin_device_id = Some(device);
    user.save(&app.db).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn unlink_jellyfin(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let id = id_of(&id);
    own_or_admin(&viewer, id)?;
    if !app.settings.media_server().is_jellyfin_or_emby() {
        return Err(json_error(
            500,
            json!({ "message": "Jellyfin/Emby login is disabled" }),
        ));
    }
    let mut user = unlink_checks(&app, &viewer, id).await?;
    user.user_type = UserType::Local as i64;
    user.jellyfin_user_id = None;
    user.jellyfin_username = None;
    user.jellyfin_auth_token = None;
    user.jellyfin_device_id = None;
    user.save(&app.db)
        .await
        .map_err(|e| json_error(500, json!({ "message": e.to_string() })))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn link_quick_connect(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Response> {
    let me = own(&viewer, id_of(&id))?;
    let secret = body.0["secret"].as_str().unwrap_or("");
    if !(8..=128).contains(&secret.len()) || !secret.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(json_error(
            400,
            json!({ "message": "Invalid secret format" }),
        ));
    }
    if !app.settings.media_server().is_jellyfin_or_emby() {
        return Err(json_error(
            500,
            json!({ "message": "Jellyfin/Emby login is disabled" }),
        ));
    }
    if app.settings.media_server() != MediaServerType::Jellyfin {
        return Err(json_error(
            403,
            json!({ "message": "Quick Connect is only supported by Jellyfin." }),
        ));
    }
    let client = Jellyfin::new(
        &app.http,
        &app.settings.jellyfin_host(),
        None,
        None,
        MediaServerType::Jellyfin,
    );
    let account = match client.quick_connect_authenticate(secret).await {
        Ok(a) => a,
        Err(e) => {
            return Ok(StatusCode::from_u16(e.status())
                .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
                .into_response());
        }
    };
    if count(
        &app.db,
        r#"SELECT COUNT(*) FROM "user" WHERE "jellyfinUserId" = $1"#,
        &[json!(account.user.id)],
    )
    .await?
        > 0
    {
        return Err(json_error(
            422,
            json!({ "message": "The specified account is already linked to a Seerr user" }),
        ));
    }
    let mut user = target(&app, me.id).await?;
    user.user_type = UserType::Jellyfin as i64;
    user.jellyfin_user_id = Some(account.user.id.clone());
    user.jellyfin_username = Some(account.user.name.clone());
    user.jellyfin_auth_token = Some(account.access_token.clone());
    user.jellyfin_device_id = Some(bot_device(&user));
    user.save(&app.db).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn masked(v: &Option<String>) -> Option<&'static str> {
    v.as_deref().filter(|t| !t.is_empty()).map(|_| MASKED_TOKEN)
}

fn put(m: &mut Map<String, Value>, k: &str, v: Value) {
    if !v.is_null() {
        m.insert(k.into(), v);
    }
}

/// A settings column as Seerr's answer has it: null when the row has it empty,
/// left out when the user has no settings row at all (undefined)
fn column(m: &mut Map<String, Value>, k: &str, has_row: bool, v: Value) {
    if has_row {
        m.insert(k.into(), v);
    }
}

pub async fn get_notifications(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    let me = own_or_admin(&viewer, id)?;
    let user = target(&app, id).await?;
    if (user.id == 1 && me.id != 1) || !can_modify(&user, me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this user's settings.",
        ));
    }
    let a = app.settings.value("/notifications/agents");
    let s = user.settings.as_ref();
    let row = s.is_some();
    let discord = a["discord"]["enabled"].as_bool() == Some(true)
        && a["discord"]["options"]["enableMentions"].as_bool() == Some(true);
    let mut m = Map::new();
    m.insert("emailEnabled".into(), a["email"]["enabled"].clone());
    column(
        &mut m,
        "pgpKey",
        row,
        json!(s.and_then(|s| s.pgp_key.clone())),
    );
    m.insert("discordEnabled".into(), json!(discord));
    m.insert(
        "discordEnabledTypes".into(),
        if discord {
            a["discord"]["types"].clone()
        } else {
            json!(0)
        },
    );
    let discord_ids: Vec<String> = s
        .and_then(|s| s.discord_ids.as_deref())
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    m.insert("discordIds".into(), json!(discord_ids));
    put(
        &mut m,
        "pushbulletAccessToken",
        json!(s.and_then(|s| masked(&s.pushbullet_access_token))),
    );
    put(
        &mut m,
        "pushoverApplicationToken",
        json!(s.and_then(|s| masked(&s.pushover_application_token))),
    );
    put(
        &mut m,
        "pushoverUserKey",
        json!(s.and_then(|s| masked(&s.pushover_user_key))),
    );
    column(
        &mut m,
        "pushoverSound",
        row,
        json!(s.and_then(|s| s.pushover_sound.clone())),
    );
    m.insert("telegramEnabled".into(), a["telegram"]["enabled"].clone());
    put(
        &mut m,
        "telegramBotUsername",
        a["telegram"]["options"]["botUsername"].clone(),
    );
    column(
        &mut m,
        "telegramChatId",
        row,
        json!(s.and_then(|s| s.telegram_chat_id.clone())),
    );
    column(
        &mut m,
        "telegramMessageThreadId",
        row,
        json!(s.and_then(|s| s.telegram_message_thread_id.clone())),
    );
    column(
        &mut m,
        "telegramSendSilently",
        row,
        json!(s.and_then(|s| s.telegram_send_silently)),
    );
    m.insert("webPushEnabled".into(), a["webpush"]["enabled"].clone());
    m.insert(
        "notificationTypes".into(),
        s.map(|s| s.notification_types_json())
            .unwrap_or_else(|| json!({})),
    );
    Ok(Json(Value::Object(m)))
}

/// The notification agents Seerr keeps types for; others are dropped on saving
const AGENT_KEYS: [&str; 10] = [
    "discord",
    "email",
    "gotify",
    "ntfy",
    "pushbullet",
    "pushover",
    "slack",
    "telegram",
    "webhook",
    "webpush",
];

pub async fn post_notifications(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    let me = own_or_admin(&viewer, id)?;
    let mut user = target(&app, id).await?;
    if (user.id == 1 && me.id != 1) || !can_modify(&user, me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this user's settings.",
        ));
    }
    let b = &body.0;
    let discord: Vec<String> = b["discordIds"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let had_settings = user.settings.is_some();
    // As TypeORM saves what Seerr assigns: a field that was not sent is left as
    // it is in an existing row (and answered as null); a new row gets NULL
    let sent = |k: &str| b.get(k).is_some();
    // A token sent as the mask keeps the old one; one not sent stays undefined
    let token = |k: &str, old: &Option<String>| -> (bool, Option<String>) {
        match b.get(k) {
            Some(Value::String(t)) if t == MASKED_TOKEN => (had_settings, old.clone()),
            Some(v) => (true, opt_str(v)),
            None => (false, None),
        }
    };
    let mut answered_tokens: Vec<(&str, Option<String>)> = Vec::new();
    let types_answer;
    {
        let s = settings_or_new(&mut user);
        if sent("pgpKey") || !had_settings {
            s.pgp_key = opt_str(&b["pgpKey"]);
        }
        s.discord_ids = if discord.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&discord).unwrap_or_default())
        };
        for (k, field) in [
            ("pushbulletAccessToken", &mut s.pushbullet_access_token),
            (
                "pushoverApplicationToken",
                &mut s.pushover_application_token,
            ),
            ("pushoverUserKey", &mut s.pushover_user_key),
        ] {
            let (assigned, value) = token(k, field);
            if assigned || !had_settings {
                *field = value.clone();
            }
            answered_tokens.push((k, if assigned { value } else { None }));
        }
        // A new row is made without the sound (Seerr's constructor leaves it out)
        if had_settings && sent("pushoverSound") {
            s.pushover_sound = opt_str(&b["pushoverSound"]);
        }
        if sent("telegramChatId") || !had_settings {
            s.telegram_chat_id = opt_str(&b["telegramChatId"]);
        }
        if sent("telegramMessageThreadId") || !had_settings {
            s.telegram_message_thread_id = opt_str(&b["telegramMessageThreadId"]);
        }
        if sent("telegramSendSilently") || !had_settings {
            s.telegram_send_silently = b["telegramSendSilently"].as_bool();
        }
        let mut merged = if had_settings {
            let mut current = s.notification_types_json();
            if let (Some(c), Some(n)) =
                (current.as_object_mut(), b["notificationTypes"].as_object())
            {
                for (k, v) in n {
                    c.insert(k.clone(), v.clone());
                }
            }
            current
        } else {
            b["notificationTypes"].clone()
        };
        // Stored without unknown agents; answered as assigned
        types_answer = if merged.is_object() {
            merged.clone()
        } else {
            Value::Null
        };
        if let Some(o) = merged.as_object_mut() {
            o.retain(|k, _| AGENT_KEYS.contains(&k.as_str()));
        }
        s.notification_types = if merged.is_object() {
            Some(merged.to_string())
        } else {
            None
        };
    }
    let fail = |e: anyhow::Error| ApiError::message(500, e.to_string());
    user.save_settings(&app.db).await.map_err(fail)?;
    let s = user.settings.as_ref();
    let answer = |k: &str, stored: Value| -> Value {
        if had_settings && !sent(k) {
            Value::Null
        } else {
            stored
        }
    };
    let mut m = Map::new();
    m.insert(
        "pgpKey".into(),
        answer("pgpKey", json!(s.and_then(|s| s.pgp_key.clone()))),
    );
    m.insert("discordIds".into(), json!(discord));
    for (k, value) in answered_tokens {
        put(&mut m, k, json!(masked(&value)));
    }
    m.insert(
        "pushoverSound".into(),
        answer(
            "pushoverSound",
            json!(s.and_then(|s| s.pushover_sound.clone())),
        ),
    );
    m.insert(
        "telegramChatId".into(),
        answer(
            "telegramChatId",
            json!(s.and_then(|s| s.telegram_chat_id.clone())),
        ),
    );
    m.insert(
        "telegramMessageThreadId".into(),
        answer(
            "telegramMessageThreadId",
            json!(s.and_then(|s| s.telegram_message_thread_id.clone())),
        ),
    );
    m.insert(
        "telegramSendSilently".into(),
        answer(
            "telegramSendSilently",
            json!(s.and_then(|s| s.telegram_send_silently)),
        ),
    );
    m.insert("notificationTypes".into(), types_answer);
    Ok(Json(Value::Object(m)))
}

pub async fn user_pushover_sounds(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let id = id_of(&id);
    let me = own_or_admin(&viewer, id)?;
    let user = target(&app, id).await?;
    if !can_modify(&user, me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this user's settings.",
        ));
    }
    let Some(token) = user
        .settings
        .as_ref()
        .and_then(|s| s.pushover_application_token.clone())
        .filter(|t| !t.is_empty())
    else {
        return Ok(Json(json!([])));
    };
    let fail = || ApiError::message(500, "Unable to retrieve Pushover sounds.");
    let r = app
        .http
        .get("https://api.pushover.net/1/sounds.json")
        .query(&[("token", token)])
        .send_node()
        .await
        .map_err(|_| fail())?;
    if !r.status().is_success() {
        return Err(fail());
    }
    let data: Value = r.json().await.map_err(|_| fail())?;
    let sounds: Vec<Value> = data["sounds"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(n, d)| json!({ "name": n, "description": d }))
                .collect()
        })
        .unwrap_or_default();
    Ok(Json(Value::Array(sounds)))
}

pub async fn get_permissions(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.needs(Permission::ManageUsers)?;
    let user = target(&app, id_of(&id)).await?;
    Ok(Json(json!({ "permissions": user.permissions })))
}

pub async fn post_permissions(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let me = viewer.needs(Permission::ManageUsers)?;
    let mut user = target(&app, id_of(&id)).await?;
    if user.id == 1 || me.id == user.id || !can_modify(&user, me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to modify this user",
        ));
    }
    let permissions = opt_i64(&body.0["permissions"]).unwrap_or(0);
    if !can_grant(permissions, me) {
        return Err(ApiError::message(
            403,
            "You do not have permission to grant this level of access",
        ));
    }
    user.permissions = permissions;
    user.updated_at = crate::db::now();
    user.save(&app.db)
        .await
        .map_err(|e| ApiError::message(500, e.to_string()))?;
    Ok(Json(json!({ "permissions": user.permissions })))
}
