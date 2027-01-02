//! /api/v1/book: searching Listenarr's catalog and requesting audiobooks.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::Body;
use super::common::Query;
use crate::auth::Viewer;
use crate::books::clients::Listenarr;
use crate::books::requests::{BookRequestError, NewRequest, can_manage_requests};
use crate::books::{self, library};
use crate::entity::book::{Book, BookRequest};
use crate::entity::media::MediaStatus;
use crate::entity::{count, find, find_one, find_where, select};
use crate::error::{ApiError, ApiResult};
use crate::permissions::Permission;
use crate::state::AppRef;
use crate::user::User;

fn unavailable() -> ApiError {
    ApiError::message(
        503,
        "Listenarr is not answering. Try again in a few minutes.",
    )
}

fn fail(e: BookRequestError) -> ApiError {
    ApiError::message(e.status, e.message)
}

fn sees_all(user: &User) -> bool {
    user.has_any(&[Permission::ManageRequests, Permission::RequestView])
}

/// Stops when audiobook requests are turned off, as the router's first check
fn enabled(app: &AppRef, viewer: &Viewer) -> Result<User, ApiError> {
    let user = viewer.user()?.clone();
    if !app.settings.bool("/books/listenarr/enabled") {
        return Err(ApiError::message(404, "Audiobook requests are turned off."));
    }
    Ok(user)
}

async fn map_requests(app: &AppRef, requests: &[BookRequest], user: &User) -> Vec<Value> {
    let mut stored = Vec::new();
    for r in requests {
        let book = find::<Book>(&app.db, r.book_id.unwrap_or(0))
            .await
            .ok()
            .flatten();
        stored.push(
            book.map(|b| books::map_stored_book(&b))
                .unwrap_or(Value::Null),
        );
    }
    let with = library::add_availability(app, &app.db, stored).await;
    let mut out = Vec::new();
    for (r, book) in requests.iter().zip(with) {
        let requested_by = User::find(&app.db, r.requested_by_id.unwrap_or(0))
            .await
            .ok()
            .flatten();
        let modified_by = match r.modified_by_id {
            Some(id) => User::find(&app.db, id).await.ok().flatten(),
            None => None,
        };
        let mut m = serde_json::Map::new();
        m.insert("id".into(), json!(r.id));
        m.insert("status".into(), json!(r.status));
        m.insert("createdAt".into(), json!(crate::db::iso(&r.created_at)));
        m.insert("updatedAt".into(), json!(crate::db::iso(&r.updated_at)));
        // null when there is none, for those who may see it
        if can_manage_requests(user) {
            m.insert("failureReason".into(), json!(r.failure_reason));
        }
        m.insert("book".into(), book);
        m.insert(
            "requestedBy".into(),
            requested_by.map(|u| u.filtered()).unwrap_or(Value::Null),
        );
        if let Some(u) = modified_by {
            m.insert("modifiedBy".into(), u.filtered());
        }
        out.push(Value::Object(m));
    }
    out
}

pub async fn search(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    enabled(&app, &viewer)?;
    let query = q.str("query").unwrap_or_default().trim().to_string();
    if query.is_empty() {
        return Err(ApiError::message(400, "Enter something to search for."));
    }
    let found = Listenarr::new(&app.http, &app.settings.value("/books/listenarr"))
        .search(&query)
        .await
        .map_err(|e| {
            tracing::error!(label = "Books", "Book search failed: {e}");
            unavailable()
        })?;
    let mut seen = std::collections::HashSet::new();
    let results: Vec<Value> = found
        .iter()
        .map(books::map_catalog_book)
        .filter(|b| {
            let asin = b["asin"].as_str().unwrap_or("");
            !asin.is_empty()
                && b["title"].as_str().is_some_and(|t| !t.is_empty())
                && seen.insert(asin.to_string())
        })
        .collect();
    let results = library::add_availability(&app, &app.db, results).await;
    Ok(Json(
        json!({ "results": results, "audiobookshelfUnavailable": library::audiobookshelf_failing(&app).await }),
    ))
}

pub async fn series(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(asin): Path<String>,
) -> ApiResult<Json<Value>> {
    enabled(&app, &viewer)?;
    let found = Listenarr::new(&app.http, &app.settings.value("/books/listenarr"))
        .series_books(&asin)
        .await
        .map_err(|_| unavailable())?;
    let list: Vec<Value> = found
        .iter()
        .map(books::map_catalog_book)
        .filter(|b| {
            b["asin"].as_str().is_some_and(|a| !a.is_empty())
                && b["title"].as_str().is_some_and(|t| !t.is_empty())
        })
        .collect();
    Ok(Json(
        json!({ "results": library::add_availability(&app, &app.db, list).await }),
    ))
}

pub async fn quota(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    let user = enabled(&app, &viewer)?;
    Ok(Json(books::requests::quota(&app, &user).await))
}

pub async fn list(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    let user = enabled(&app, &viewer)?;
    let take = q
        .i64("take")
        .filter(|t| *t != 0)
        .unwrap_or(10)
        .clamp(1, 100);
    let skip = q.i64("skip").unwrap_or(0).max(0);
    let statuses = match q.str("filter").as_deref() {
        Some("pending") => Some("1"),
        Some("processing") => Some("2"),
        Some("available") => Some("5"),
        Some("failed") => Some("4"),
        Some("declined") => Some("3"),
        _ => None,
    };
    let only_mine = !sees_all(&user) || q.str("mine").as_deref() == Some("true");
    let mut conditions = Vec::new();
    let mut values = Vec::new();
    if let Some(s) = statuses {
        conditions.push(format!(r#""status" IN ({s})"#));
    }
    if only_mine {
        values.push(json!(user.id));
        conditions.push(r#""requestedById" = $1"#.to_string());
    }
    let filter = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };
    let error = |_| ApiError::message(500, "Something went wrong.");
    let total = count(
        &app.db,
        &format!(r#"SELECT COUNT(*) FROM "book_request" {filter}"#),
        &values,
    )
    .await
    .map_err(error)?;
    let mut page = values.clone();
    page.push(json!(take));
    page.push(json!(skip));
    let rows: Vec<BookRequest> = select(
        &app.db,
        &format!(
            r#"SELECT * FROM "book_request" {filter} ORDER BY "id" DESC LIMIT ${} OFFSET ${}"#,
            values.len() + 1,
            values.len() + 2
        ),
        &page,
    )
    .await
    .map_err(error)?;
    Ok(Json(json!({
        "pageInfo": { "pages": (total as f64 / take as f64).ceil() as i64, "pageSize": take, "results": total, "page": skip / take + 1 },
        "results": map_requests(&app, &rows, &user).await,
    })))
}

pub async fn counts(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    let user = enabled(&app, &viewer)?;
    let error = |_| ApiError::message(500, "Something went wrong.");
    let pending = if sees_all(&user) {
        count(
            &app.db,
            r#"SELECT COUNT(*) FROM "book_request" WHERE "status" = 1"#,
            &[],
        )
        .await
    } else {
        count(
            &app.db,
            r#"SELECT COUNT(*) FROM "book_request" WHERE "status" = 1 AND "requestedById" = $1"#,
            &[json!(user.id)],
        )
        .await
    }
    .map_err(error)?;
    Ok(Json(json!({ "pending": pending })))
}

pub async fn create(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult<Response> {
    let user = enabled(&app, &viewer)?;
    let b = &body.0;
    let new = NewRequest {
        asin: b["asin"].as_str().unwrap_or("").to_string(),
        user_id: b["userId"].as_i64(),
        another_recording: b["anotherRecording"].as_bool().unwrap_or(false),
    };
    let request = books::requests::request_book(&app, new, &user)
        .await
        .map_err(fail)?;
    let result = map_requests(&app, &[request], &user)
        .await
        .into_iter()
        .next()
        .unwrap_or(Value::Null);
    Ok((StatusCode::CREATED, Json(result)).into_response())
}

pub async fn approve(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = enabled(&app, &viewer)?;
    viewer.needs(Permission::ManageRequests)?;
    let request = books::requests::approve(&app, id.trim().parse().unwrap_or(0), &user)
        .await
        .map_err(fail)?;
    Ok(Json(
        map_requests(&app, &[request], &user)
            .await
            .into_iter()
            .next()
            .unwrap_or(Value::Null),
    ))
}

pub async fn decline(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = enabled(&app, &viewer)?;
    viewer.needs(Permission::ManageRequests)?;
    let request = books::requests::decline(&app, id.trim().parse().unwrap_or(0), &user)
        .await
        .map_err(fail)?;
    Ok(Json(
        map_requests(&app, &[request], &user)
            .await
            .into_iter()
            .next()
            .unwrap_or(Value::Null),
    ))
}

pub async fn remove(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let user = enabled(&app, &viewer)?;
    books::requests::delete(&app, id.trim().parse().unwrap_or(0), &user)
        .await
        .map_err(fail)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn details(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(asin): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = enabled(&app, &viewer)?;
    let settings = app.settings.value("/books");
    let asin = asin.to_uppercase();
    let error = |_| ApiError::message(500, "Something went wrong.");
    let stored: Option<Book> = find_one(&app.db, r#""asin" = $1"#, &[json!(asin)])
        .await
        .map_err(error)?;
    let book = match Listenarr::new(&app.http, &settings["listenarr"])
        .catalog_book(&asin)
        .await
    {
        Ok(found) => found
            .filter(|f| {
                f["asin"].as_str().is_some_and(|a| !a.is_empty())
                    && f["title"].as_str().is_some_and(|t| !t.is_empty())
            })
            .map(|f| books::map_catalog_book(&f)),
        Err(_) if stored.is_none() => return Err(unavailable()),
        Err(_) => None,
    };
    let base = match (book, &stored) {
        (Some(b), _) => b,
        (None, Some(s)) => books::map_stored_book(s),
        (None, None) => return Err(ApiError::message(404, "This book was not found.")),
    };
    let result = library::add_availability(&app, &app.db, vec![base])
        .await
        .into_iter()
        .next()
        .unwrap_or(Value::Null);
    let requests: Vec<BookRequest> = match &stored {
        Some(s) if sees_all(&user) => find_where(
            &app.db,
            r#""bookId" = $1 ORDER BY "id" DESC"#,
            &[json!(s.id)],
        )
        .await
        .map_err(error)?,
        Some(s) => find_where(
            &app.db,
            r#""bookId" = $1 AND "requestedById" = $2 ORDER BY "id" DESC"#,
            &[json!(s.id), json!(user.id)],
        )
        .await
        .map_err(error)?,
        None => Vec::new(),
    };
    let shelf = library::audiobookshelf(&app, false).await;
    let item = shelf.as_ref().and_then(|idx| {
        idx.find_by_asin(&asin)
            .or_else(|| idx.find_by_title(&books::matchable(&result)))
    });
    let listenarr_id = library::listenarr_books(&app, false)
        .await
        .and_then(|m| m.get(&asin).and_then(|b| b["id"].as_i64()));
    let mut out = result.as_object().cloned().unwrap_or_default();
    out.insert(
        "requests".into(),
        Value::Array(map_requests(&app, &requests, &user).await),
    );
    if let (Some(id), true) = (
        item,
        result["status"].as_i64() == Some(MediaStatus::Available as i64),
    ) {
        let base = settings["audiobookshelf"]["externalUrl"]
            .as_str()
            .filter(|u| !u.is_empty())
            .or(settings["audiobookshelf"]["url"].as_str())
            .unwrap_or("");
        out.insert(
            "audiobookshelfUrl".into(),
            json!(format!("{base}/item/{id}")),
        );
    }
    if let (Some(id), true) = (listenarr_id, can_manage_requests(&user)) {
        let base = settings["listenarr"]["externalUrl"]
            .as_str()
            .filter(|u| !u.is_empty())
            .or(settings["listenarr"]["url"].as_str())
            .unwrap_or("");
        out.insert(
            "listenarrUrl".into(),
            json!(format!("{base}/audiobooks/{id}")),
        );
    }
    out.insert(
        "audiobookshelfUnavailable".into(),
        json!(library::audiobookshelf_failing(&app).await),
    );
    Ok(Json(Value::Object(out)))
}
