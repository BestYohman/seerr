//! What Listenarr and Audiobookshelf have, kept for a short while so pages stay quick.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::clients::{Audiobookshelf, Listenarr, has_files};
use super::matching::{Matchable, author_keys, title_keys};
use crate::db::Db;
use crate::entity::book::Book;
use crate::entity::media::MediaStatus;
use crate::state::AppRef;

const LISTENARR_TTL: Duration = Duration::from_secs(30);
const AUDIOBOOKSHELF_TTL: Duration = Duration::from_secs(300);
const RETRY_AFTER: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct AudiobookshelfIndex {
    by_asin: HashMap<String, String>,
    by_title: HashMap<String, Vec<(String, std::collections::HashSet<String>)>>,
}

impl AudiobookshelfIndex {
    pub fn new(items: &[Value]) -> Self {
        let mut index = AudiobookshelfIndex::default();
        for item in items {
            let metadata = &item["media"]["metadata"];
            let id = item["id"].as_str().unwrap_or("").to_string();
            if let Some(asin) = metadata["asin"]
                .as_str()
                .map(|a| a.trim().to_uppercase())
                .filter(|a| !a.is_empty())
            {
                index.by_asin.insert(asin, id.clone());
            }
            let authors = author_keys(
                &metadata["authorName"]
                    .as_str()
                    .unwrap_or("")
                    .split(',')
                    .map(|n| n.trim().to_string())
                    .collect::<Vec<_>>(),
            );
            let series: Vec<String> = metadata["seriesName"]
                .as_str()
                .unwrap_or("")
                .split(',')
                .map(|n| n.split('#').next().unwrap_or("").trim().to_string())
                .filter(|n| !n.is_empty())
                .collect();
            let keys = title_keys(&Matchable {
                title: metadata["title"].as_str().unwrap_or("").to_string(),
                subtitle: metadata["subtitle"].as_str().map(str::to_string),
                authors: Vec::new(),
                series,
            });
            for key in keys {
                index
                    .by_title
                    .entry(key)
                    .or_default()
                    .push((id.clone(), authors.clone()));
            }
        }
        index
    }

    pub fn find_by_asin(&self, asin: &str) -> Option<String> {
        self.by_asin.get(&asin.to_uppercase()).cloned()
    }

    pub fn find_by_title(&self, book: &Matchable) -> Option<String> {
        let authors = author_keys(&book.authors);
        for key in title_keys(book) {
            if let Some(entry) = self.by_title.get(&key).and_then(|l| {
                l.iter()
                    .find(|(_, a)| authors.iter().any(|k| a.contains(k)))
            }) {
                return Some(entry.0.clone());
            }
        }
        None
    }
}

struct Cached<T> {
    value: Option<Arc<T>>,
    loaded_at: Option<Instant>,
    failed_at: Option<Instant>,
}

impl<T> Default for Cached<T> {
    fn default() -> Self {
        Cached {
            value: None,
            loaded_at: None,
            failed_at: None,
        }
    }
}

#[derive(Default)]
struct Store {
    listenarr: Mutex<Cached<HashMap<String, Value>>>,
    queue: Mutex<Cached<Vec<Value>>>,
    audiobookshelf: Mutex<Cached<AudiobookshelfIndex>>,
}

fn store() -> &'static Store {
    static STORE: std::sync::OnceLock<Store> = std::sync::OnceLock::new();
    STORE.get_or_init(Store::default)
}

async fn load<T, F>(
    cached: &Mutex<Cached<T>>,
    ttl: Duration,
    name: &str,
    loader: F,
) -> Option<Arc<T>>
where
    F: std::future::Future<Output = anyhow::Result<T>>,
{
    let mut c = cached.lock().await;
    let now = Instant::now();
    if let (Some(v), Some(at)) = (&c.value, c.loaded_at)
        && now - at < ttl
    {
        return Some(v.clone());
    }
    if !ttl.is_zero() && c.failed_at.is_some_and(|f| now - f < RETRY_AFTER) {
        return None;
    }
    match loader.await {
        Ok(v) => {
            let v = Arc::new(v);
            c.value = Some(v.clone());
            c.loaded_at = Some(Instant::now());
            c.failed_at = None;
            Some(v)
        }
        Err(e) => {
            tracing::warn!(error = %e, "Could not read the books in {name}");
            c.failed_at = Some(Instant::now());
            None
        }
    }
}

pub fn reset() {
    let s = store();
    if let Ok(mut c) = s.listenarr.try_lock() {
        *c = Cached::default();
    }
    if let Ok(mut c) = s.queue.try_lock() {
        *c = Cached::default();
    }
    if let Ok(mut c) = s.audiobookshelf.try_lock() {
        *c = Cached::default();
    }
}

pub async fn expire_listenarr() {
    let s = store();
    let mut c = s.listenarr.lock().await;
    c.loaded_at = None;
    c.failed_at = None;
    let mut q = s.queue.lock().await;
    q.loaded_at = None;
    q.failed_at = None;
}

pub async fn listenarr_books(app: &AppRef, fresh: bool) -> Option<Arc<HashMap<String, Value>>> {
    let settings = app.settings.value("/books/listenarr");
    if settings["enabled"].as_bool() != Some(true) {
        return None;
    }
    let client = Listenarr::new(&app.http, &settings);
    load(
        &store().listenarr,
        if fresh { Duration::ZERO } else { LISTENARR_TTL },
        "Listenarr",
        async move {
            let books = client.library().await?;
            Ok(books
                .into_iter()
                .filter_map(|b| b["asin"].as_str().map(|a| (a.to_uppercase(), b.clone())))
                .collect())
        },
    )
    .await
}

pub async fn queue(app: &AppRef) -> Arc<Vec<Value>> {
    let settings = app.settings.value("/books/listenarr");
    if settings["enabled"].as_bool() != Some(true) {
        return Arc::new(Vec::new());
    }
    let client = Listenarr::new(&app.http, &settings);
    load(&store().queue, LISTENARR_TTL, "Listenarr", async move {
        client.queue().await
    })
    .await
    .unwrap_or_default()
}

pub async fn audiobookshelf(app: &AppRef, fresh: bool) -> Option<Arc<AudiobookshelfIndex>> {
    let settings = app.settings.value("/books/audiobookshelf");
    if settings["enabled"].as_bool() != Some(true) {
        return None;
    }
    let client = Audiobookshelf::new(&app.http, &settings);
    let loaded = load(
        &store().audiobookshelf,
        if fresh {
            Duration::ZERO
        } else {
            AUDIOBOOKSHELF_TTL
        },
        "Audiobookshelf",
        async move { Ok(AudiobookshelfIndex::new(&client.audiobooks().await?)) },
    )
    .await;
    match loaded {
        Some(v) => Some(v),
        None => store().audiobookshelf.lock().await.value.clone(),
    }
}

pub async fn audiobookshelf_failing(app: &AppRef) -> bool {
    if !app.settings.bool("/books/audiobookshelf/enabled") {
        return false;
    }
    let c = store().audiobookshelf.lock().await;
    match (c.failed_at, c.loaded_at) {
        (Some(f), Some(l)) => f > l,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Seerr's addAvailability: marks books that are already there or on their way
pub async fn add_availability(app: &AppRef, db: &Db, books: Vec<Value>) -> Vec<Value> {
    if books.is_empty() {
        return books;
    }
    let asins: Vec<Value> = books.iter().map(|b| b["asin"].clone()).collect();
    let (listenarr, queue, shelf) = tokio::join!(
        listenarr_books(app, false),
        queue(app),
        audiobookshelf(app, false)
    );
    let stored: Vec<Book> = crate::entity::find_where(
        db,
        &format!(
            r#""asin" IN {}"#,
            crate::entity::placeholders(1, asins.len())
        ),
        &asins,
    )
    .await
    .unwrap_or_default();
    books
        .into_iter()
        .map(|mut book| {
            let asin = book["asin"].as_str().unwrap_or("").to_string();
            let known = stored.iter().find(|s| s.asin == asin);
            let in_listenarr = listenarr.as_ref().and_then(|l| l.get(&asin));
            book["status"] = json!(
                known
                    .map(|k| k.status)
                    .unwrap_or(MediaStatus::Unknown as i64)
            );
            if in_listenarr.is_some_and(has_files) {
                book["status"] = json!(MediaStatus::Available as i64);
                book["foundIn"] = json!("listenarr");
                return book;
            }
            if shelf.as_ref().and_then(|s| s.find_by_asin(&asin)).is_some() {
                book["status"] = json!(MediaStatus::Available as i64);
                book["foundIn"] = json!("audiobookshelf");
                return book;
            }
            let status = book["status"].as_i64().unwrap_or(1);
            let wanted =
                status == MediaStatus::Pending as i64 || status == MediaStatus::Processing as i64;
            if let Some(entry) = in_listenarr {
                if let Some(download) = queue.iter().find(|q| q["audiobookId"] == entry["id"]) {
                    let progress = download["progress"]
                        .as_f64()
                        .unwrap_or(0.0)
                        .clamp(0.0, 100.0)
                        .round() as i64;
                    book["download"] = json!({
                        "status": download["status"].as_str().unwrap_or("").to_lowercase(),
                        "progress": progress,
                    });
                }
                if !wanted && entry["monitored"].as_bool() == Some(true) {
                    book["status"] = json!(MediaStatus::Processing as i64);
                    return book;
                }
            }
            if !wanted
                && book["status"].as_i64() != Some(MediaStatus::Available as i64)
                && shelf
                    .as_ref()
                    .and_then(|s| s.find_by_title(&super::matchable(&book)))
                    .is_some()
            {
                book["status"] = json!(MediaStatus::Available as i64);
                book["foundIn"] = json!("audiobookshelf");
                book["similarCopyOnly"] = json!(true);
            }
            book
        })
        .collect()
}
