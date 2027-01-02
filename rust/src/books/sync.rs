//! The "book sync" job: marks requested books available once Listenarr or
//! Audiobookshelf has them, and notices books that were removed.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;

use super::clients::has_files;
use super::library;
use super::requests::{complete_requests, release_book};
use crate::entity::book::{Book, BookRequest};
use crate::entity::media::MediaStatus;
use crate::entity::{find_where, save, select};
use crate::state::AppRef;

pub static RUNNING: AtomicBool = AtomicBool::new(false);

pub async fn run(app: &AppRef) {
    if !app.settings.bool("/books/listenarr/enabled") || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let result: anyhow::Result<()> = async {
        let books: Vec<Book> = select(&app.db, r#"SELECT * FROM "book""#, &[]).await?;
        if books.is_empty() {
            return Ok(());
        }
        let (listenarr, shelf) = tokio::join!(
            library::listenarr_books(app, true),
            library::audiobookshelf(app, true)
        );
        let saw_everything = listenarr.is_some()
            && (!app.settings.bool("/books/audiobookshelf/enabled")
                || (shelf.is_some() && !library::audiobookshelf_failing(app).await));
        for mut book in books {
            let in_listenarr = listenarr.as_ref().and_then(|l| l.get(&book.asin)).cloned();
            let shelf_id = shelf.as_ref().and_then(|s| s.find_by_asin(&book.asin));
            let similar = shelf
                .as_ref()
                .and_then(|s| s.find_by_title(&super::matchable(&super::map_stored_book(&book))));
            let is_there = in_listenarr.as_ref().is_some_and(has_files) || shelf_id.is_some();
            if is_there || similar.is_some() {
                book.audiobookshelf_id = shelf_id.or(similar);
                if let Some(id) = in_listenarr.as_ref().and_then(|l| l["id"].as_i64()) {
                    book.listenarr_id = Some(id);
                }
                complete(app, book, is_there).await;
            } else if book.status == MediaStatus::Available as i64 && saw_everything {
                book.status = MediaStatus::Deleted as i64;
                book.audiobookshelf_id = None;
                save(&app.db, &mut book).await?;
                tracing::info!(asin = book.asin, "An audiobook is no longer in the library");
            } else if book.status == MediaStatus::Pending as i64
                || book.status == MediaStatus::Processing as i64
            {
                release_book(app, &book).await;
            }
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        tracing::error!(error = %e, "The audiobook sync failed");
    }
    RUNNING.store(false, Ordering::SeqCst);
}

async fn complete(app: &AppRef, mut book: Book, this_recording: bool) {
    if !this_recording {
        let requests: Vec<BookRequest> = find_where(&app.db, r#""bookId" = $1"#, &[json!(book.id)])
            .await
            .unwrap_or_default();
        if requests.iter().any(|r| r.another_recording) {
            return;
        }
    }
    let was_available = book.status == MediaStatus::Available as i64;
    book.status = MediaStatus::Available as i64;
    let _ = save(&app.db, &mut book).await;
    if !was_available {
        tracing::info!(
            asin = book.asin,
            title = book.title,
            "An audiobook is now available"
        );
    }
    complete_requests(app, &book).await;
}
