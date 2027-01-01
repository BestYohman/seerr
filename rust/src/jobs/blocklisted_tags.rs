//! Process Blocklisted Tags: hides every title TMDB tags with a blocklisted
//! keyword (Settings > General > Blocklist Content with Tags).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use serde_json::{Value, json};

use crate::entity::blocklist::{self, Blocklist};
use crate::entity::media::Media;
use crate::entity::{find_one, select};
use crate::state::AppRef;
use crate::tmdb::{DiscoverOptions, Tmdb};

const LABEL: &str = "Blocklisted Tags Processor";
const DELAY: std::time::Duration = std::time::Duration::from_millis(250);

static RUNNING: AtomicBool = AtomicBool::new(false);
static PROGRESS: AtomicI64 = AtomicI64::new(0);
static TOTAL: AtomicI64 = AtomicI64::new(0);
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const COMMON: [&str; 6] = [
    "popularity.desc",
    "popularity.asc",
    "vote_average.desc",
    "vote_average.asc",
    "vote_count.desc",
    "vote_count.asc",
];
const MOVIE_EXTRA: [&str; 8] = [
    "release_date.desc",
    "release_date.asc",
    "revenue.desc",
    "revenue.asc",
    "primary_release_date.desc",
    "primary_release_date.asc",
    "original_title.desc",
    "original_title.asc",
];
const TV_EXTRA: [&str; 4] = [
    "first_air_date.desc",
    "first_air_date.asc",
    "original_name.desc",
    "original_name.asc",
];

pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

pub fn status() -> Value {
    json!({ "running": running(), "progress": PROGRESS.load(Ordering::SeqCst), "total": TOTAL.load(Ordering::SeqCst) })
}

pub fn cancel() {
    RUNNING.store(false, Ordering::SeqCst);
    PROGRESS.store(0, Ordering::SeqCst);
    TOTAL.store(0, Ordering::SeqCst);
}

fn sorts(movie: bool) -> Vec<&'static str> {
    let mut list = COMMON.to_vec();
    list.extend_from_slice(if movie { &MOVIE_EXTRA } else { &TV_EXTRA });
    list
}

struct Aborted;

/// What was found: (media type, tmdb id, title, keyword)
type Found = Mutex<Vec<(String, i64, String, String)>>;

pub async fn run(app: &AppRef) {
    let Ok(_guard) = LOCK.try_lock() else { return };
    RUNNING.store(true, Ordering::SeqCst);
    // Everything is gathered first and written at the end, so a cancelled run changes nothing
    let found: Found = Mutex::new(Vec::new());
    match gather(app, &found).await {
        Ok(()) => {
            if let Err(e) = apply(app, found.into_inner().unwrap()).await {
                tracing::error!(label = LABEL, "Error processing blocklisted tags: {e}");
            }
        }
        Err(Aborted) => tracing::info!(label = LABEL, "Aborting job: Process Blocklisted Tags"),
    }
    cancel();
}

async fn gather(app: &AppRef, found: &Found) -> Result<(), Aborted> {
    let tags_text = app.settings.str("/main/blocklistedTags");
    if tags_text.is_empty() {
        return Ok(());
    }
    let tags: Vec<String> = tags_text.split(',').map(str::to_string).collect();
    let limit = app.settings.i64("/main/blocklistedTagsLimit");
    let tmdb = Tmdb::new(&app.http, "en").with_discover(
        &app.settings.str("/main/blocklistRegion"),
        &app.settings.str("/main/blocklistLanguage"),
    );
    TOTAL.store(
        tags.len() as i64 * limit * (sorts(true).len() + sorts(false).len()) as i64,
        Ordering::SeqCst,
    );
    let mut invalid = Vec::new();
    for tag in &tags {
        let keyword = match tag.trim().parse::<i64>() {
            Ok(id) => tmdb.keyword(id).await.ok().flatten(),
            Err(_) => None,
        };
        if keyword.is_none() {
            tracing::warn!(label = LABEL, "Skipping invalid keyword: {tag}");
            invalid.push(tag.clone());
            continue;
        }
        for movie in [true, false] {
            process_tag(&tmdb, tag, movie, limit, found).await?;
        }
    }
    if !invalid.is_empty() {
        let cleaned = tags
            .iter()
            .filter(|t| !invalid.contains(t))
            .cloned()
            .collect::<Vec<_>>()
            .join(",");
        if cleaned != tags_text {
            let _ = app
                .settings
                .update(|v| v["main"]["blocklistedTags"] = json!(cleaned))
                .await;
            tracing::info!(label = LABEL, "Invalid keywords have been removed");
        }
    }
    Ok(())
}

async fn process_tag(
    tmdb: &Tmdb,
    tag: &str,
    movie: bool,
    limit: i64,
    found: &Found,
) -> Result<(), Aborted> {
    let sort_list = sorts(movie);
    let mut max = limit * sort_list.len() as i64;
    let mut fixed = false;
    let mut query = 0;
    while query < max {
        let page = if fixed {
            query + 1
        } else {
            query / sort_list.len() as i64 + 1
        };
        let sort_by = if fixed {
            None
        } else {
            Some(sort_list[(query as usize) % sort_list.len()].to_string())
        };
        if !running() {
            return Err(Aborted);
        }
        let options = DiscoverOptions {
            page: Some(page),
            sort_by,
            keywords: Some(tag.to_string()),
            ..Default::default()
        };
        let response = if movie {
            tmdb.discover_movies(&options).await
        } else {
            tmdb.discover_tv(&options).await
        };
        match response {
            Ok(r) => {
                let kind = if movie { "movie" } else { "tv" };
                {
                    let mut list = found.lock().unwrap();
                    for entry in r["results"].as_array().cloned().unwrap_or_default() {
                        let title = entry["title"]
                            .as_str()
                            .or(entry["name"].as_str())
                            .unwrap_or("")
                            .to_string();
                        list.push((
                            kind.into(),
                            entry["id"].as_i64().unwrap_or(0),
                            title,
                            tag.to_string(),
                        ));
                    }
                }
                tokio::time::sleep(DELAY).await;
                PROGRESS.fetch_add(1, Ordering::SeqCst);
                let total_pages = r["total_pages"].as_i64().unwrap_or(0);
                if page == 1 && total_pages <= max {
                    PROGRESS.fetch_add(max - total_pages, Ordering::SeqCst);
                    fixed = true;
                    max = total_pages;
                    query = 0;
                }
            }
            Err(e) => tracing::error!(label = LABEL, "Error processing keyword: {e}"),
        }
        query += 1;
    }
    Ok(())
}

async fn apply(app: &AppRef, found: Vec<(String, i64, String, String)>) -> anyhow::Result<()> {
    // Titles hidden by tags before are shown again unless a tag still hides them
    let old: Vec<Media> = select(
        &app.db,
        r#"SELECT "media".* FROM "media" JOIN "blocklist" ON "blocklist"."tmdbId" = "media"."tmdbId" AND "blocklist"."mediaType" = "media"."mediaType"
           WHERE "blocklist"."blocklistedTags" IS NOT NULL"#,
        &[],
    )
    .await?;
    for chunk in old.chunks(500) {
        let ids: Vec<Value> = chunk.iter().map(|m| json!(m.id)).collect();
        let sql = format!(
            r#"DELETE FROM "media" WHERE "id" IN ({})"#,
            crate::entity::placeholders(1, ids.len())
        );
        let mut q = sqlx::query(&sql);
        for v in &ids {
            q = crate::entity::bind(q, v);
        }
        q.execute(&app.db).await?;
    }
    for (kind, tmdb_id, title, tag) in found {
        let existing: Option<Blocklist> = find_one(
            &app.db,
            r#""tmdbId" = $1 AND "mediaType" = $2"#,
            &[json!(tmdb_id), json!(kind)],
        )
        .await?;
        match existing {
            Some(entry) => {
                if let Some(tags) = entry
                    .blocklisted_tags
                    .as_deref()
                    .filter(|t| !t.contains(&format!(",{tag},")))
                {
                    sqlx::query(r#"UPDATE "blocklist" SET "blocklistedTags" = $1 WHERE "id" = $2"#)
                        .bind(format!("{tags}{tag},"))
                        .bind(entry.id)
                        .execute(&app.db)
                        .await?;
                }
            }
            None => {
                blocklist::add(
                    app,
                    &kind,
                    Some(title),
                    tmdb_id,
                    Some(format!(",{tag},")),
                    None,
                )
                .await?;
            }
        }
    }
    Ok(())
}
