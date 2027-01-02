//! Audiobook requests: asking, approving, declining, and sending to Listenarr.

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::clients::{Listenarr, ListenarrFailure, has_files};
use super::library;
use crate::entity::book::{Book, BookRequest};
use crate::entity::media::MediaStatus;
use crate::entity::media_request::RequestStatus;
use crate::entity::{self, find, find_where, save};
use crate::notify::{self, Kind, MediaInfo, Payload, RequestInfo};
use crate::permissions::{Check, Permission};
use crate::state::AppRef;
use crate::user::User;

#[derive(Debug)]
pub struct BookRequestError {
    pub message: String,
    pub status: u16,
}

fn err(message: &str, status: u16) -> BookRequestError {
    BookRequestError {
        message: message.into(),
        status,
    }
}

const ACTIVE: [i64; 2] = [
    RequestStatus::Pending as i64,
    RequestStatus::Approved as i64,
];

/// One lock per key, so two requests for the same book or person wait for each other
fn lock_for(kind: &str, key: &str) -> Arc<Mutex<()>> {
    static LOCKS: StdMutex<Option<HashMap<String, Arc<Mutex<()>>>>> = StdMutex::new(None);
    let mut guard = LOCKS.lock().unwrap();
    guard
        .get_or_insert_with(HashMap::new)
        .entry(format!("{kind}:{key}"))
        .or_default()
        .clone()
}

pub fn can_request_books(user: &User) -> bool {
    user.has_any(&[Permission::Request, Permission::RequestBook])
}

pub fn can_manage_requests(user: &User) -> bool {
    user.has_permission(Permission::ManageRequests)
}

fn truncate(text: &str, length: usize) -> String {
    if text.chars().count() <= length {
        return text.to_string();
    }
    let cut: String = text.chars().take(length - 1).collect();
    let cut = match cut.rfind(char::is_whitespace) {
        Some(i) => cut[..i].to_string(),
        None => cut,
    };
    format!("{cut}…")
}

fn send_notification(
    app: &AppRef,
    kind: Kind,
    request: &BookRequest,
    book: &Book,
    requested_by: Option<User>,
    modified_by: Option<User>,
) {
    let (event, notify_admin) = match kind {
        Kind::MediaPending => ("New Audiobook Request", true),
        Kind::MediaApproved => ("Audiobook Request Approved", false),
        Kind::MediaAutoApproved => ("Audiobook Request Automatically Approved", true),
        Kind::MediaDeclined => ("Audiobook Request Declined", false),
        Kind::MediaAvailable => ("Audiobook Now Available", false),
        Kind::MediaFailed => ("Audiobook Request Failed", true),
        _ => ("Audiobook Request", true),
    };
    let year: String = book
        .release_date
        .clone()
        .unwrap_or_default()
        .chars()
        .take(4)
        .collect();
    let list = |s: &str| serde_json::from_str::<Vec<String>>(s).unwrap_or_default();
    let mut extra = Vec::new();
    let authors = list(&book.authors);
    if !authors.is_empty() {
        extra.push(("Author".to_string(), authors.join(", ")));
    }
    let narrators = list(&book.narrators);
    if !narrators.is_empty() {
        extra.push(("Narrator".to_string(), narrators.join(", ")));
    }
    notify::send(
        app,
        kind,
        Payload {
            event: Some(event.into()),
            subject: if year.is_empty() {
                book.title.clone()
            } else {
                format!("{} ({year})", book.title)
            },
            notify_admin,
            notify_system: true,
            notify_user: if notify_admin {
                None
            } else {
                requested_by.clone()
            },
            message: Some(truncate(book.description.as_deref().unwrap_or(""), 500)),
            image: book.image_url.clone(),
            extra,
            media: Some(MediaInfo {
                media_type: "book".into(),
                tmdb_id: book.asin.clone(),
                tvdb_id: None,
                status: book.status,
                status4k: MediaStatus::Unknown as i64,
                ..Default::default()
            }),
            request: Some(RequestInfo {
                id: request.id,
                is4k: false,
                requested_by,
                modified_by,
                seasons: Vec::new(),
            }),
            ..Default::default()
        },
    );
}

/// How many books someone may still ask for
pub async fn quota(app: &AppRef, user: &User) -> Value {
    let days = app.settings.i64("/books/quota/quotaDays");
    let limit = if user.has_any(&[Permission::ManageUsers, Permission::ManageRequests]) {
        0
    } else {
        app.settings.i64("/books/quota/quotaLimit")
    };
    let used = if limit > 0 {
        let mut sql =
            r#"SELECT COUNT(*) FROM "book_request" WHERE "requestedById" = $1 AND "status" != $2"#
                .to_string();
        let mut values = vec![json!(user.id), json!(RequestStatus::Declined as i64)];
        if days > 0 {
            let since = time::OffsetDateTime::now_utc() - time::Duration::days(days);
            sql.push_str(r#" AND "createdAt" > $3"#);
            values.push(json!(crate::db::format_time(since)));
        }
        entity::count(&app.db, &sql, &values).await.unwrap_or(0)
    } else {
        0
    };
    let mut out = json!({ "days": days, "limit": limit, "used": used, "restricted": limit > 0 && used >= limit });
    if limit > 0 {
        out["remaining"] = json!((limit - used).max(0));
    }
    out
}

fn listenarr(app: &AppRef) -> Result<Listenarr, BookRequestError> {
    let settings = app.settings.value("/books/listenarr");
    if settings["enabled"].as_bool() != Some(true) {
        return Err(err("Audiobook requests are turned off.", 503));
    }
    Ok(Listenarr::new(&app.http, &settings))
}

async fn read_catalog(app: &AppRef, asin: &str) -> Result<Value, BookRequestError> {
    let book = listenarr(app)?.catalog_book(asin).await.map_err(|e| {
        tracing::error!(error = %e, asin, "Could not read the book from Listenarr");
        err(
            "Listenarr is not answering. Try again in a few minutes.",
            503,
        )
    })?;
    match book {
        Some(b)
            if b["asin"].as_str().is_some_and(|a| !a.is_empty())
                && b["title"].as_str().is_some_and(|t| !t.is_empty()) =>
        {
            Ok(b)
        }
        _ => Err(err("This book was not found.", 404)),
    }
}

fn describe_failure(e: &anyhow::Error) -> String {
    if let Some(f) = e.downcast_ref::<ListenarrFailure>() {
        if let Some(m) = f.message.as_deref().filter(|m| !m.is_empty()) {
            return m.to_string();
        }
        return match f.status {
            Some(401 | 403) => "Listenarr did not accept the API key.".into(),
            None => "Listenarr did not answer.".into(),
            _ => f.text.clone(),
        };
    }
    e.to_string()
}

pub async fn requests_for_book(app: &AppRef, book_id: i64, statuses: &[i64]) -> Vec<BookRequest> {
    let mut values = vec![json!(book_id)];
    values.extend(statuses.iter().map(|s| json!(s)));
    find_where(
        &app.db,
        &format!(
            r#""bookId" = $1 AND "status" IN {}"#,
            entity::placeholders(2, statuses.len())
        ),
        &values,
    )
    .await
    .unwrap_or_default()
}

async fn user(app: &AppRef, id: Option<i64>) -> Option<User> {
    User::find(&app.db, id?).await.ok().flatten()
}

pub async fn complete_requests(app: &AppRef, book: &Book) {
    let mut statuses = ACTIVE.to_vec();
    statuses.push(RequestStatus::Failed as i64);
    for mut request in requests_for_book(app, book.id, &statuses).await {
        request.status = RequestStatus::Completed as i64;
        request.failure_reason = None;
        let _ = save(&app.db, &mut request).await;
        let requested_by = user(app, request.requested_by_id).await;
        let modified_by = user(app, request.modified_by_id).await;
        send_notification(
            app,
            Kind::MediaAvailable,
            &request,
            book,
            requested_by,
            modified_by,
        );
    }
}

async fn reset_unwanted_book(app: &AppRef, book: &mut Book) {
    let active = requests_for_book(app, book.id, &ACTIVE).await.len();
    if active == 0
        && (book.status == MediaStatus::Pending as i64
            || book.status == MediaStatus::Processing as i64)
    {
        book.status = MediaStatus::Unknown as i64;
        let _ = save(&app.db, book).await;
    }
}

pub async fn release_book(app: &AppRef, book: &Book) {
    let lock = lock_for("book", &book.asin);
    let _g = lock.lock().await;
    if let Ok(Some(mut current)) = find::<Book>(&app.db, book.id).await {
        reset_unwanted_book(app, &mut current).await;
    }
}

/// Adds the book of an approved request to Listenarr; on failure the request fails
pub async fn send_to_listenarr(app: &AppRef, request_id: i64) {
    let Ok(Some(request)) = find::<BookRequest>(&app.db, request_id).await else {
        return;
    };
    if request.status != RequestStatus::Approved as i64 {
        return;
    }
    let Ok(Some(mut book)) = find::<Book>(&app.db, request.book_id.unwrap_or(0)).await else {
        return;
    };
    let result: anyhow::Result<()> = async {
        let settings = app.settings.value("/books/listenarr");
        let catalog = read_catalog(app, &book.asin)
            .await
            .map_err(|e| anyhow::anyhow!(e.message))?;
        let client = listenarr(app).map_err(|e| anyhow::anyhow!(e.message))?;
        let added = client
            .add_book(
                &catalog,
                &settings["qualityProfileId"],
                settings["rootFolder"].as_str().unwrap_or(""),
                settings["searchNow"].as_bool().unwrap_or(false),
            )
            .await?;
        library::expire_listenarr().await;
        book.listenarr_id = added["id"].as_i64();
        book.status = if has_files(&added) {
            MediaStatus::Available as i64
        } else {
            MediaStatus::Processing as i64
        };
        save(&app.db, &mut book).await?;
        if book.status == MediaStatus::Available as i64 {
            complete_requests(app, &book).await;
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        let reason = describe_failure(&e);
        tracing::error!(error = %reason, request_id, "Could not send the audiobook request to Listenarr");
        let updated = app
            .db
            .execute(
                r#"UPDATE "book_request" SET "status" = $1, "failureReason" = $2, "updatedAt" = $3 WHERE "id" = $4 AND "status" = $5"#,
                &[
                    json!(RequestStatus::Failed as i64),
                    json!(reason),
                    json!(crate::db::now()),
                    json!(request.id),
                    json!(RequestStatus::Approved as i64),
                ],
            )
            .await
            .unwrap_or(0);
        if updated > 0 {
            reset_unwanted_book(app, &mut book).await;
            let requested_by = user(app, request.requested_by_id).await;
            let modified_by = user(app, request.modified_by_id).await;
            send_notification(
                app,
                Kind::MediaFailed,
                &request,
                &book,
                requested_by,
                modified_by,
            );
        }
    }
}

fn in_background(app: &AppRef, request_id: i64) {
    let app = app.clone();
    tokio::spawn(async move { send_to_listenarr(&app, request_id).await });
}

pub struct NewRequest {
    pub asin: String,
    pub user_id: Option<i64>,
    pub another_recording: bool,
}

pub async fn request_book(
    app: &AppRef,
    body: NewRequest,
    user: &User,
) -> Result<BookRequest, BookRequestError> {
    let mut request_user = user.clone();
    if let Some(id) = body.user_id.filter(|id| *id != user.id) {
        if !crate::permissions::has(
            &[Permission::ManageUsers, Permission::ManageRequests],
            user.permissions,
            Check::And,
        ) {
            return Err(err(
                "You do not have permission to request books for somebody else.",
                403,
            ));
        }
        request_user = User::find(&app.db, id)
            .await
            .ok()
            .flatten()
            .ok_or(err("User not found.", 404))?;
    }
    if !can_request_books(&request_user) {
        return Err(err(
            "You do not have permission to request audiobooks.",
            403,
        ));
    }
    let user_lock = lock_for("user", &request_user.id.to_string());
    let _u = user_lock.lock().await;
    let book_lock = lock_for("book", &body.asin.to_uppercase());
    let _b = book_lock.lock().await;

    if !can_manage_requests(user)
        && quota(app, &request_user).await["restricted"].as_bool() == Some(true)
    {
        return Err(err(
            "You have reached your limit for audiobook requests.",
            403,
        ));
    }
    let catalog = super::map_catalog_book(&read_catalog(app, &body.asin).await?);
    let current = library::add_availability(app, &app.db, vec![catalog.clone()])
        .await
        .remove(0);
    let similar_only = current["similarCopyOnly"].as_bool() == Some(true);
    if current["status"].as_i64() == Some(MediaStatus::Available as i64)
        && !(similar_only && body.another_recording)
    {
        return Err(err("This book is already in your library.", 409));
    }
    let asin = catalog["asin"].as_str().unwrap_or("").to_string();
    let existing: Option<Book> = entity::find_one(&app.db, r#""asin" = $1"#, &[json!(asin)])
        .await
        .ok()
        .flatten();
    if let Some(b) = &existing
        && !requests_for_book(app, b.id, &ACTIVE).await.is_empty()
    {
        return Err(err("This book has already been requested.", 409));
    }
    let mut book = existing.unwrap_or_default();
    let text = |v: &Value| v.as_str().map(str::to_string);
    book.asin = asin;
    book.title = catalog["title"].as_str().unwrap_or("").to_string();
    book.subtitle = text(&catalog["subtitle"]);
    book.authors = catalog["authors"].to_string();
    book.narrators = catalog["narrators"].to_string();
    book.series = catalog["series"].to_string();
    book.description = text(&catalog["description"]);
    book.image_url = text(&catalog["imageUrl"]);
    book.release_date = text(&catalog["releaseDate"]);
    book.runtime_minutes = catalog["runtimeMinutes"].as_f64().map(|r| r as i64);
    book.language = text(&catalog["language"]);
    book.status = MediaStatus::Pending as i64;
    save(&app.db, &mut book)
        .await
        .map_err(|_| err("Something went wrong.", 500))?;

    let approved = app.settings.bool("/books/autoApprove")
        || user.has_any(&[Permission::AutoApprove, Permission::ManageRequests]);
    let mut request = BookRequest {
        book_id: Some(book.id),
        requested_by_id: Some(request_user.id),
        modified_by_id: approved.then_some(user.id),
        status: if approved {
            RequestStatus::Approved as i64
        } else {
            RequestStatus::Pending as i64
        },
        another_recording: similar_only,
        ..Default::default()
    };
    save(&app.db, &mut request)
        .await
        .map_err(|_| err("Something went wrong.", 500))?;
    send_notification(
        app,
        if approved {
            Kind::MediaAutoApproved
        } else {
            Kind::MediaPending
        },
        &request,
        &book,
        Some(request_user.clone()),
        approved.then(|| user.clone()),
    );
    if approved {
        in_background(app, request.id);
    }
    Ok(request)
}

async fn locked_request(
    app: &AppRef,
    id: i64,
) -> Result<(BookRequest, Book, Arc<Mutex<()>>), BookRequestError> {
    let found: BookRequest = find(&app.db, id)
        .await
        .ok()
        .flatten()
        .ok_or(err("Request not found.", 404))?;
    let book: Book = find(&app.db, found.book_id.unwrap_or(0))
        .await
        .ok()
        .flatten()
        .ok_or(err("Request not found.", 404))?;
    Ok((found, book.clone(), lock_for("book", &book.asin)))
}

pub async fn approve(app: &AppRef, id: i64, user: &User) -> Result<BookRequest, BookRequestError> {
    let (_, _, lock) = locked_request(app, id).await?;
    let _g = lock.lock().await;
    let (mut request, mut book, _) = locked_request(app, id).await?;
    if request.status == RequestStatus::Completed as i64 {
        return Err(err("This request is already complete.", 409));
    }
    let others = requests_for_book(app, book.id, &ACTIVE)
        .await
        .into_iter()
        .filter(|r| r.id != request.id)
        .count();
    if others > 0 {
        return Err(err("There is a newer request for this book.", 409));
    }
    let is_news = request.status == RequestStatus::Pending as i64
        || request.status == RequestStatus::Declined as i64;
    request.status = RequestStatus::Approved as i64;
    request.modified_by_id = Some(user.id);
    request.failure_reason = None;
    save(&app.db, &mut request)
        .await
        .map_err(|_| err("Something went wrong.", 500))?;
    if book.status != MediaStatus::Processing as i64 {
        book.status = MediaStatus::Pending as i64;
        let _ = save(&app.db, &mut book).await;
    }
    if is_news {
        let requested_by = User::find(&app.db, request.requested_by_id.unwrap_or(0))
            .await
            .ok()
            .flatten();
        send_notification(
            app,
            Kind::MediaApproved,
            &request,
            &book,
            requested_by,
            Some(user.clone()),
        );
    }
    in_background(app, request.id);
    Ok(request)
}

pub async fn decline(app: &AppRef, id: i64, user: &User) -> Result<BookRequest, BookRequestError> {
    let (_, _, lock) = locked_request(app, id).await?;
    let _g = lock.lock().await;
    let (mut request, mut book, _) = locked_request(app, id).await?;
    if request.status != RequestStatus::Pending as i64 {
        return Err(err(
            "Only a request that is waiting for approval can be declined.",
            409,
        ));
    }
    request.status = RequestStatus::Declined as i64;
    request.modified_by_id = Some(user.id);
    save(&app.db, &mut request)
        .await
        .map_err(|_| err("Something went wrong.", 500))?;
    reset_unwanted_book(app, &mut book).await;
    let requested_by = User::find(&app.db, request.requested_by_id.unwrap_or(0))
        .await
        .ok()
        .flatten();
    send_notification(
        app,
        Kind::MediaDeclined,
        &request,
        &book,
        requested_by,
        Some(user.clone()),
    );
    Ok(request)
}

pub async fn delete(app: &AppRef, id: i64, user: &User) -> Result<(), BookRequestError> {
    let (_, _, lock) = locked_request(app, id).await?;
    let _g = lock.lock().await;
    let (request, mut book, _) = locked_request(app, id).await?;
    let own_pending =
        request.requested_by_id == Some(user.id) && request.status == RequestStatus::Pending as i64;
    if !can_manage_requests(user) && !own_pending {
        return Err(err(
            "You do not have permission to delete this request.",
            403,
        ));
    }
    entity::delete::<BookRequest>(&app.db, request.id)
        .await
        .map_err(|_| err("Something went wrong.", 500))?;
    reset_unwanted_book(app, &mut book).await;
    Ok(())
}
