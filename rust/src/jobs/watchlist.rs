//! Plex Watchlist Sync: requests what people put on their Plex watchlist, for
//! those allowed to auto-request.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::entity::media::{Media, MediaStatus};
use crate::entity::{placeholders, select};
use crate::permissions::{Check, Permission, has};
use crate::requests::{RequestBody, RequestError, request};
use crate::servers::plextv::PlexTv;
use crate::state::AppRef;
use crate::user::User;

const LABEL: &str = "Plex Watchlist Sync";

pub async fn sync(app: &AppRef) {
    let users = match User::list(&app.db, r#"WHERE "plexToken" != ''"#, &[]).await {
        Ok(u) => u,
        Err(e) => {
            tracing::error!(label = LABEL, "Failed to sync watchlists: {e}");
            return;
        }
    };
    for user in users {
        sync_user(app, &user).await;
    }
}

/// Media rows for these titles, as Seerr's Media.getRelatedMedia
pub async fn related_media(app: &AppRef, items: &[(i64, String)]) -> Vec<Media> {
    if items.is_empty() {
        return Vec::new();
    }
    let ids: Vec<Value> = items
        .iter()
        .map(|(id, _)| json!(id))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let sql = format!(
        r#"SELECT * FROM "media" WHERE "tmdbId" IN ({})"#,
        placeholders(1, ids.len())
    );
    let found: Vec<Media> = select(&app.db, &sql, &ids).await.unwrap_or_default();
    found
        .into_iter()
        .filter(|m| {
            items
                .iter()
                .any(|(id, kind)| *id == m.tmdb_id && *kind == m.media_type)
        })
        .collect()
}

async fn sync_user(app: &AppRef, user: &User) {
    if user.plex_token.as_deref().unwrap_or("").is_empty() {
        tracing::warn!(
            label = LABEL,
            "Skipping user {} without a Plex token",
            user.id
        );
        return;
    }
    let p = user.permissions;
    if !has(
        &[
            Permission::AutoRequest,
            Permission::AutoRequestMovie,
            Permission::AutoRequestTv,
        ],
        p,
        Check::Or,
    ) {
        return;
    }
    let settings = user.settings.as_ref();
    let sync_movies = settings
        .and_then(|s| s.watchlist_sync_movies)
        .unwrap_or(false);
    let sync_tv = settings.and_then(|s| s.watchlist_sync_tv).unwrap_or(false);
    if !sync_movies && !sync_tv {
        return;
    }
    let client = PlexTv::new(&app.http, user.plex_token.as_deref().unwrap_or(""));
    let response = client.watchlist(0, 20).await;
    let items = response["items"].as_array().cloned().unwrap_or_default();
    let kind_of = |i: &Value| {
        if i["type"] == "show" {
            "tv".to_string()
        } else {
            "movie".to_string()
        }
    };
    let pairs: Vec<(i64, String)> = items
        .iter()
        .map(|i| (i["tmdbId"].as_i64().unwrap_or(0), kind_of(i)))
        .collect();
    let media = related_media(app, &pairs).await;

    let tmdb_ids: Vec<Value> = pairs.iter().map(|(id, _)| json!(id)).collect();
    let mut auto_requested = HashSet::new();
    if !tmdb_ids.is_empty() {
        let sql = format!(
            r#"SELECT "media".* FROM "media_request" JOIN "media" ON "media"."id" = "media_request"."mediaId"
               WHERE "media_request"."requestedById" = $1 AND "media_request"."isAutoRequest" = true AND "media"."tmdbId" IN ({})"#,
            placeholders(2, tmdb_ids.len())
        );
        let mut values = vec![json!(user.id)];
        values.extend(tmdb_ids);
        let rows: Vec<Media> = select(&app.db, &sql, &values).await.unwrap_or_default();
        for m in rows
            .iter()
            .filter(|m| m.status != MediaStatus::Deleted as i64)
        {
            auto_requested.insert(format!("{}:{}", m.media_type, m.tmdb_id));
        }
    }

    let unavailable = items.iter().filter(|i| {
        let kind = kind_of(i);
        let tmdb = i["tmdbId"].as_i64().unwrap_or(0);
        !auto_requested.contains(&format!("{kind}:{tmdb}"))
            && !media.iter().any(|m| {
                m.tmdb_id == tmdb
                    && m.media_type == kind
                    && (m.status == MediaStatus::Blocklisted as i64
                        || (kind == "movie"
                            && m.status != MediaStatus::Unknown as i64
                            && m.status != MediaStatus::Deleted as i64)
                        || (kind == "tv" && m.status == MediaStatus::Available as i64))
            })
    });

    for item in unavailable {
        let is_show = item["type"] == "show";
        let title = item["title"].as_str().unwrap_or("");
        if is_show && item["tvdbId"].as_i64().is_none() {
            tracing::error!(
                label = LABEL,
                "Failed to create media request from watchlist: Missing TVDB ID from Plex Metadata ({title})"
            );
            continue;
        }
        let may_movies = has(
            &[Permission::AutoRequest, Permission::AutoRequestMovie],
            p,
            Check::Or,
        ) && sync_movies;
        let may_tv = has(
            &[Permission::AutoRequest, Permission::AutoRequestTv],
            p,
            Check::Or,
        ) && sync_tv;
        if (!is_show && !may_movies) || (is_show && !may_tv) {
            continue;
        }
        let body = RequestBody {
            media_type: if is_show { "tv".into() } else { "movie".into() },
            media_id: item["tmdbId"].as_i64().unwrap_or(0),
            tvdb_id: item["tvdbId"].as_i64(),
            seasons: None,
            is4k: false,
            ..Default::default()
        };
        match request(app, body, user, true).await {
            Ok(_) => tracing::info!(
                label = LABEL,
                "Auto requested {} from watchlist: {title}",
                if is_show { "series" } else { "movie" }
            ),
            Err(
                RequestError::Permission(_)
                | RequestError::Duplicate(_)
                | RequestError::Quota(_)
                | RequestError::NoSeasons(_),
            ) => {
                tracing::debug!(
                    label = LABEL,
                    "Failed to create media request from watchlist: {title}"
                )
            }
            Err(RequestError::Blocklisted(_)) => {
                tracing::info!(
                    label = LABEL,
                    "Failed to create media request from watchlist because the title is blocklisted: {title}"
                )
            }
            Err(e) => tracing::error!(
                label = LABEL,
                "Failed to create media request from watchlist: {}",
                e.message()
            ),
        }
    }
}
