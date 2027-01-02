//! /api/v1/issue and /api/v1/issueComment: problems people report with a title.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::Body;
use super::common::Query;
use crate::auth::Viewer;
use crate::entity::issue::{self, Issue, IssueComment};
use crate::entity::media::Media;
use crate::entity::{count, delete, find, save, select};
use crate::error::{ApiError, ApiResult};
use crate::issues::{comments, issue_json};
use crate::permissions::Permission;
use crate::state::AppRef;
use crate::user::User;

const SEE: [Permission; 3] = [
    Permission::ManageIssues,
    Permission::ViewIssues,
    Permission::CreateIssues,
];
const MAKE: [Permission; 2] = [Permission::ManageIssues, Permission::CreateIssues];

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

pub async fn list(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    let user = viewer.needs_any(&SEE)?;
    let take = q.i64("take").unwrap_or(10);
    let skip = q.i64("skip").unwrap_or(0);
    let created_by = q.i64("createdBy").filter(|id| *id != 0);
    let sort = if q.str("sort").as_deref() == Some("modified") {
        r#""updatedAt""#
    } else {
        r#""createdAt""#
    };
    let statuses = match q.str("filter").as_deref() {
        Some("open") => "1",
        Some("resolved") => "2",
        _ => "1, 2",
    };
    let mut filter = format!(r#""status" IN ({statuses})"#);
    let mut values = Vec::new();
    if !user.has_any(&[Permission::ManageIssues, Permission::ViewIssues]) {
        if created_by.is_some_and(|id| id != user.id) {
            return Err(ApiError::message(
                403,
                "You do not have permission to view issues reported by other users",
            ));
        }
        values.push(json!(user.id));
        filter.push_str(r#" AND "createdById" = $1"#);
    } else if let Some(id) = created_by {
        values.push(json!(id));
        filter.push_str(r#" AND "createdById" = $1"#);
    }
    let total = count(
        &app.db,
        &format!(r#"SELECT COUNT(*) FROM "issue" WHERE {filter}"#),
        &values,
    )
    .await?;
    let mut page_values = values.clone();
    page_values.push(json!(take));
    page_values.push(json!(skip));
    let sql = format!(
        r#"SELECT * FROM "issue" WHERE {filter} ORDER BY {sort} DESC LIMIT ${} OFFSET ${}"#,
        values.len() + 1,
        values.len() + 2
    );
    let rows: Vec<Issue> = select(&app.db, &sql, &page_values).await?;
    let mut results = Vec::new();
    for i in &rows {
        // As Seerr's list query joins them: comments without their people,
        // media without its seasons
        let mut j = issue_json(&app, i, true).await;
        if let Some(o) = j.as_object_mut() {
            if let Some(media) = o.get_mut("media").and_then(Value::as_object_mut) {
                media.shift_remove("seasons");
            }
            if let Some(list) = o.get_mut("comments").and_then(Value::as_array_mut) {
                for c in list.iter_mut().filter_map(Value::as_object_mut) {
                    c.shift_remove("user");
                }
            }
        }
        results.push(j);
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

pub async fn create(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult<Response> {
    let user = viewer.needs_any(&MAKE)?.clone();
    let b = &body.0;
    let Some(media) = find::<Media>(&app.db, opt_i64(&b["mediaId"]).unwrap_or(0)).await? else {
        return Err(ApiError::message(404, "Media does not exist."));
    };
    let mut created_by = user.clone();
    if let Some(uid) = opt_i64(&b["userId"]).filter(|id| *id != user.id) {
        if !user.has_permission(Permission::ManageIssues) {
            return Err(ApiError::message(
                403,
                "You do not have permission to create an issue on behalf of another user.",
            ));
        }
        created_by = User::find(&app.db, uid)
            .await?
            .ok_or_else(|| ApiError::message(404, "Issue user not found"))?;
    }
    let mut new = Issue {
        issue_type: opt_i64(&b["issueType"]).unwrap_or(0),
        status: issue::OPEN,
        problem_season: opt_i64(&b["problemSeason"]).unwrap_or(0),
        problem_episode: opt_i64(&b["problemEpisode"]).unwrap_or(0),
        media_id: Some(media.id),
        created_by_id: Some(created_by.id),
        ..Default::default()
    };
    crate::issues::create(
        &app,
        &mut new,
        b["message"].as_str().unwrap_or(""),
        &created_by,
    )
    .await?;
    // The new issue as Seerr builds it, which has no modifiedBy yet
    let mut out = issue_json(&app, &new, true).await;
    if let Some(o) = out.as_object_mut() {
        o.remove("modifiedBy");
    }
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

pub async fn counts(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let n = |condition: &'static str| {
        let app = app.clone();
        async move {
            let sql = if condition.is_empty() {
                r#"SELECT COUNT(*) FROM "issue""#.to_string()
            } else {
                format!(r#"SELECT COUNT(*) FROM "issue" WHERE {condition}"#)
            };
            count(&app.db, &sql, &[]).await
        }
    };
    let fail = |_| ApiError::message(500, "Unable to retrieve issue counts.");
    Ok(Json(json!({
        "total": n("").await.map_err(fail)?,
        "video": n(r#""issueType" = 1"#).await.map_err(fail)?,
        "audio": n(r#""issueType" = 2"#).await.map_err(fail)?,
        "subtitles": n(r#""issueType" = 3"#).await.map_err(fail)?,
        "others": n(r#""issueType" = 4"#).await.map_err(fail)?,
        "open": n(r#""status" = 1"#).await.map_err(fail)?,
        "closed": n(r#""status" = 2"#).await.map_err(fail)?,
    })))
}

pub async fn get_one(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs_any(&SEE)?;
    let Some(found) = find::<Issue>(&app.db, id_of(&id)).await.ok().flatten() else {
        return Err(ApiError::message(500, "Issue not found."));
    };
    if found.created_by_id != Some(user.id)
        && !user.has_any(&[Permission::ManageIssues, Permission::ViewIssues])
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this issue.",
        ));
    }
    // Seerr's query for one issue joins its comments and their people, its
    // creator and its media (without seasons), but not modifiedBy
    let mut j = issue_json(&app, &found, true).await;
    if let Some(o) = j.as_object_mut() {
        o.shift_remove("modifiedBy");
        if let Some(media) = o.get_mut("media").and_then(Value::as_object_mut) {
            media.shift_remove("seasons");
        }
    }
    Ok(Json(j))
}

pub async fn comment(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs_any(&MAKE)?;
    let Some(mut found) = find::<Issue>(&app.db, id_of(&id)).await.ok().flatten() else {
        return Err(ApiError::message(500, "Issue not found."));
    };
    if found.created_by_id != Some(user.id) && !user.has_permission(Permission::ManageIssues) {
        return Err(ApiError::message(
            403,
            "You do not have permission to comment on this issue.",
        ));
    }
    let mut c = IssueComment {
        message: body.0["message"].as_str().unwrap_or("").to_string(),
        user_id: Some(user.id),
        issue_id: Some(found.id),
        ..Default::default()
    };
    let fail = |_| ApiError::message(500, "Issue not found.");
    crate::issues::add_comment(&app, &mut c)
        .await
        .map_err(fail)?;
    found.updated_at = crate::db::now();
    save(&app.db, &mut found).await.map_err(fail)?;
    Ok(Json(issue_json(&app, &found, true).await))
}

pub async fn set_status(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path((id, status)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs_any(&MAKE)?;
    let Some(mut found) = find::<Issue>(&app.db, id_of(&id)).await.ok().flatten() else {
        return Err(ApiError::message(500, "Issue not found."));
    };
    if !user.has_permission(Permission::ManageIssues) && found.created_by_id != Some(user.id) {
        return Err(ApiError::message(
            401,
            "You do not have permission to modify this issue.",
        ));
    }
    found.status = match status.as_str() {
        "resolved" => issue::RESOLVED,
        "open" => issue::OPEN,
        _ => return Err(ApiError::message(400, "You must provide a valid status")),
    };
    found.modified_by_id = Some(user.id);
    crate::issues::update(&app, &mut found)
        .await
        .map_err(|_| ApiError::message(500, "Issue not found."))?;
    Ok(Json(issue_json(&app, &found, true).await))
}

pub async fn remove(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = viewer.needs_any(&MAKE)?;
    let Some(found) = find::<Issue>(&app.db, id_of(&id)).await.ok().flatten() else {
        return Err(ApiError::message(404, "Issue not found."));
    };
    let count = comments(&app, found.id).await.len();
    if !user.has_permission(Permission::ManageIssues)
        && (found.created_by_id != Some(user.id) || count > 1)
    {
        return Err(ApiError::message(
            401,
            "You do not have permission to delete this issue.",
        ));
    }
    delete::<Issue>(&app.db, found.id)
        .await
        .map_err(|_| ApiError::message(404, "Issue not found."))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

// Comments

async fn comment_json(app: &AppRef, c: &IssueComment) -> Value {
    let mut m = c.json();
    let user = match c.user_id {
        Some(id) => User::find(&app.db, id).await.ok().flatten(),
        None => None,
    };
    m.insert("user".into(), user.map(|u| u.json()).unwrap_or(Value::Null));
    Value::Object(m)
}

pub async fn get_comment(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs_any(&SEE)?;
    let Some(c) = find::<IssueComment>(&app.db, id_of(&id))
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "Issue comment not found."));
    };
    if !user.has_any(&[Permission::ManageIssues, Permission::ViewIssues])
        && c.user_id != Some(user.id)
    {
        return Err(ApiError::message(
            403,
            "You do not have permission to view this comment.",
        ));
    }
    Ok(Json(comment_json(&app, &c).await))
}

pub async fn edit_comment(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let user = viewer.needs_any(&MAKE)?;
    let Some(mut c) = find::<IssueComment>(&app.db, id_of(&id))
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "Issue comment not found."));
    };
    if c.user_id != Some(user.id) {
        return Err(ApiError::message(
            403,
            "You can only edit your own comments.",
        ));
    }
    c.message = body.0["message"].as_str().unwrap_or("").to_string();
    save(&app.db, &mut c)
        .await
        .map_err(|_| ApiError::message(404, "Issue comment not found."))?;
    Ok(Json(comment_json(&app, &c).await))
}

pub async fn remove_comment(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = viewer.needs_any(&MAKE)?;
    let Some(c) = find::<IssueComment>(&app.db, id_of(&id))
        .await
        .ok()
        .flatten()
    else {
        return Err(ApiError::message(404, "Issue comment not found."));
    };
    if !user.has_permission(Permission::ManageIssues) && c.user_id != Some(user.id) {
        return Err(ApiError::message(
            403,
            "You do not have permission to delete this comment.",
        ));
    }
    delete::<IssueComment>(&app.db, c.id)
        .await
        .map_err(|_| ApiError::message(404, "Issue comment not found."))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}
