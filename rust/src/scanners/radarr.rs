//! Radarr scan: which movies Radarr has or is still getting.

use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::{Value, json};

use super::{Context, ProcessOptions, RADARR, run_in_bundles, unique_servers};
use crate::entity::find_where;
use crate::entity::media::{Media, MediaStatus};
use crate::requests::save_media;
use crate::servers::servarr::Servarr;
use crate::state::AppRef;

const BUNDLE: usize = 50;

#[derive(Default)]
struct Seen {
    scanned: HashSet<i64>,
    scanned4k: HashSet<i64>,
    processing: HashSet<i64>,
    processing4k: HashSet<i64>,
}

pub async fn run(app: &AppRef) {
    let scanner = &RADARR;
    let session = scanner.start();
    let ctx = Context::new(app, scanner.name, true);
    if let Err(e) = run_inner(app, &session, &ctx).await {
        tracing::error!(label = scanner.name, "Scan interrupted: {e}");
    }
    scanner.end(&session);
}

fn client(app: &AppRef, server: &Value) -> Servarr {
    Servarr::radarr(
        &app.http,
        server,
        app.settings.i64("/network/apiRequestTimeout"),
    )
}

async fn run_inner(app: &AppRef, session: &str, ctx: &Context) -> anyhow::Result<()> {
    let scanner = &RADARR;
    let servers = unique_servers(&app.settings.value("/radarr"));
    scanner.update(|s| s.list = Value::Array(servers.clone()));
    let seen = Mutex::new(Seen::default());
    let (mut did_standard, mut did4k, mut empty, mut empty4k) = (false, false, false, false);
    for server in &servers {
        scanner.update(|s| s.current = server.clone());
        let name = server["name"].as_str().unwrap_or("");
        if server["syncEnabled"].as_bool() != Some(true) {
            tracing::info!(
                label = scanner.name,
                "Sync not enabled. Skipping Radarr server: {name}"
            );
            continue;
        }
        tracing::info!(
            label = scanner.name,
            "Beginning to process Radarr server: {name}"
        );
        let movies = client(app, server).movies().await?;
        scanner.update(|s| s.total = movies.len() as i64);
        let server4k = ctx.enable4k_movie && server["is4k"].as_bool() == Some(true);
        if server4k {
            did4k = true
        } else {
            did_standard = true
        }
        if movies.is_empty() {
            if server4k {
                empty4k = true
            } else {
                empty = true
            }
            tracing::warn!(
                label = scanner.name,
                "Radarr server {name} returned no movies. Orphan cleanup for this profile type will be skipped."
            );
        }
        let service_id = server["id"].as_i64();
        run_in_bundles(scanner, session, &movies, BUNDLE, |movie| {
            let seen = &seen;
            async move {
                let tmdb_id = movie["tmdbId"].as_i64().unwrap_or(0);
                let has_file = movie["hasFile"].as_bool() == Some(true);
                let processing = !has_file && movie["monitored"].as_bool() == Some(true);
                {
                    let mut s = seen.lock().unwrap();
                    if server4k {
                        s.scanned4k.insert(tmdb_id)
                    } else {
                        s.scanned.insert(tmdb_id)
                    };
                    if processing {
                        if server4k {
                            s.processing4k.insert(tmdb_id)
                        } else {
                            s.processing.insert(tmdb_id)
                        };
                    }
                }
                let title = movie["title"].as_str().unwrap_or("Unknown Title");
                let options = ProcessOptions {
                    is4k: server4k,
                    service_id,
                    external_service_id: movie["id"].as_i64(),
                    external_service_slug: movie["titleSlug"].as_str().map(str::to_string),
                    processing,
                    has_file,
                    ..ProcessOptions::titled(title)
                };
                if let Err(e) = ctx.process_movie(tmdb_id, options).await {
                    tracing::error!(
                        label = "Radarr Scan",
                        title,
                        "Failed to process Radarr media: {e}"
                    );
                }
            }
        })
        .await?;
    }
    let is4k = |s: &Value| ctx.enable4k_movie && s["is4k"].as_bool() == Some(true);
    if !servers
        .iter()
        .filter(|s| !is4k(s))
        .all(|s| s["syncEnabled"].as_bool() == Some(true))
        || empty
    {
        did_standard = false;
    }
    if !servers
        .iter()
        .filter(|s| is4k(s))
        .all(|s| s["syncEnabled"].as_bool() == Some(true))
        || empty4k
    {
        did4k = false;
    }
    let seen = seen.into_inner().unwrap();
    ctx.resolve_status_resets(|media, is4k, _| {
        let complete = if is4k { did4k } else { did_standard };
        let processing = if is4k {
            &seen.processing4k
        } else {
            &seen.processing
        };
        complete && !processing.contains(&media.tmdb_id)
    })
    .await;
    cleanup(app, ctx, &servers, &seen, did_standard, did4k).await;
    tracing::info!(label = scanner.name, "Radarr scan complete");
    Ok(())
}

async fn exists_in_any(
    app: &AppRef,
    ctx: &Context,
    servers: &[Value],
    tmdb_id: i64,
    is4k: bool,
) -> bool {
    for server in servers.iter().filter(|s| {
        s["syncEnabled"].as_bool() == Some(true)
            && (ctx.enable4k_movie && s["is4k"].as_bool() == Some(true)) == is4k
    }) {
        match client(app, server).library_movies_by_tmdb(tmdb_id).await {
            Ok(movies) if movies.iter().any(|m| m["tmdbId"].as_i64() == Some(tmdb_id)) => {
                return true;
            }
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(
                    label = "Radarr Scan",
                    "Could not confirm movie {tmdb_id} against Radarr server {}. Skipping cleanup for it. {e}",
                    server["name"].as_str().unwrap_or("")
                );
                return true;
            }
        }
    }
    false
}

async fn cleanup(
    app: &AppRef,
    ctx: &Context,
    servers: &[Value],
    seen: &Seen,
    did_standard: bool,
    did4k: bool,
) {
    for (is4k, did, scanned) in [
        (false, did_standard, &seen.scanned),
        (true, did4k, &seen.scanned4k),
    ] {
        if !did {
            if !is4k {
                tracing::info!(
                    label = "Radarr Scan",
                    "Skipping orphaned movie cleanup: no standard Radarr servers were scanned."
                );
            } else if ctx.enable4k_movie {
                tracing::info!(
                    label = "Radarr Scan",
                    "Skipping orphaned 4K movie cleanup: no 4K Radarr servers were scanned."
                );
            }
            continue;
        }
        let column = if is4k { "status4k" } else { "status" };
        let list: Vec<Media> = find_where(
            &app.db,
            &format!(r#""mediaType" = 'movie' AND "{column}" = $1"#),
            &[json!(MediaStatus::Processing as i64)],
        )
        .await
        .unwrap_or_default();
        for mut media in list {
            if scanned.contains(&media.tmdb_id)
                || exists_in_any(app, ctx, servers, media.tmdb_id, is4k).await
            {
                continue;
            }
            if is4k {
                media.status4k = MediaStatus::Unknown as i64
            } else {
                media.status = MediaStatus::Unknown as i64
            }
            if save_media(app, &mut media, None).await.is_ok() {
                ctx.decline_orphaned(&media, is4k, "not found in any Sonarr/Radarr server")
                    .await;
                tracing::info!(
                    label = "Radarr Scan",
                    "Movie {} not found in any {}Radarr server. {}tatus reset to UNKNOWN.",
                    media.tmdb_id,
                    if is4k { "4K " } else { "" },
                    if is4k { "4K s" } else { "S" }
                );
            }
        }
    }
}
