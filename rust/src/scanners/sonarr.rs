//! Sonarr scan: which series and seasons Sonarr has or is still getting.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::{
    Context, ProcessOptions, ProcessableSeason, SONARR, run_in_bundles, series_seasons,
    unique_servers, with_provider,
};
use crate::entity::find_where;
use crate::entity::media::{Media, MediaStatus};
use crate::requests::save_media;
use crate::servers::servarr::Servarr;
use crate::state::AppRef;

const BUNDLE: usize = 50;
const LABEL: &str = "Sonarr Scan";

#[derive(Default)]
struct Seen {
    scanned: HashSet<i64>,
    scanned4k: HashSet<i64>,
    processing: HashMap<i64, HashSet<i64>>,
    processing4k: HashMap<i64, HashSet<i64>>,
    failed: HashSet<i64>,
    failed4k: HashSet<i64>,
    tmdb_by_tvdb: HashMap<i64, i64>,
}

pub async fn run(app: &AppRef) {
    let scanner = &SONARR;
    let session = scanner.start();
    let ctx = Context::new(app, scanner.name, true);
    if let Err(e) = run_inner(app, &session, &ctx).await {
        tracing::error!(label = LABEL, "Scan interrupted: {e}");
    }
    scanner.end(&session);
}

fn client(app: &AppRef, server: &Value) -> Servarr {
    Servarr::sonarr(
        &app.http,
        server,
        app.settings.i64("/network/apiRequestTimeout"),
    )
}

async fn run_inner(app: &AppRef, session: &str, ctx: &Context) -> anyhow::Result<()> {
    let scanner = &SONARR;
    let servers = unique_servers(&app.settings.value("/sonarr"));
    scanner.update(|s| s.list = Value::Array(servers.clone()));
    let seen = Mutex::new(Seen::default());
    let (mut did_standard, mut did4k, mut empty, mut empty4k) = (false, false, false, false);
    for server in &servers {
        scanner.update(|s| s.current = server.clone());
        let name = server["name"].as_str().unwrap_or("");
        if server["syncEnabled"].as_bool() != Some(true) {
            tracing::info!(
                label = LABEL,
                "Sync not enabled. Skipping Sonarr server: {name}"
            );
            continue;
        }
        tracing::info!(label = LABEL, "Beginning to process Sonarr server: {name}");
        let series = client(app, server).series().await?;
        scanner.update(|s| s.total = series.len() as i64);
        let server4k = ctx.enable4k_show && server["is4k"].as_bool() == Some(true);
        if server4k {
            did4k = true
        } else {
            did_standard = true
        }
        if series.is_empty() {
            if server4k {
                empty4k = true
            } else {
                empty = true
            }
            tracing::warn!(
                label = LABEL,
                "Sonarr server {name} returned no series. Orphan cleanup for this profile type will be skipped."
            );
        }
        let service_id = server["id"].as_i64();
        run_in_bundles(scanner, session, &series, BUNDLE, |show| {
            process(app, ctx, &seen, show, server4k, service_id)
        })
        .await?;
    }
    let is4k = |s: &Value| ctx.enable4k_show && s["is4k"].as_bool() == Some(true);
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
    ctx.resolve_status_resets(|media, is4k, season| {
        let complete = if is4k { did4k } else { did_standard };
        let failed = if is4k { &seen.failed4k } else { &seen.failed };
        let failed_to_scan = failed
            .iter()
            .any(|tvdb| seen.tmdb_by_tvdb.get(tvdb) == Some(&media.tmdb_id));
        let processing = if is4k {
            &seen.processing4k
        } else {
            &seen.processing
        };
        complete
            && !failed_to_scan
            && match season {
                None => !processing.contains_key(&media.tmdb_id),
                Some(n) => !processing
                    .get(&media.tmdb_id)
                    .is_some_and(|s| s.contains(&n)),
            }
    })
    .await;
    cleanup(app, ctx, &servers, &seen, did_standard, did4k).await;
    tracing::info!(label = LABEL, "Sonarr scan complete");
    Ok(())
}

async fn process(
    app: &AppRef,
    ctx: &Context,
    seen: &Mutex<Seen>,
    series: &Value,
    server4k: bool,
    service_id: Option<i64>,
) {
    let tvdb_id = series["tvdbId"].as_i64().unwrap_or(0);
    {
        let mut s = seen.lock().unwrap();
        if server4k {
            s.scanned4k.insert(tvdb_id)
        } else {
            s.scanned.insert(tvdb_id)
        };
    }
    let title = series["title"].as_str().unwrap_or("Unknown Title");
    if let Err(e) = process_inner(app, ctx, seen, series, server4k, service_id).await {
        let mut s = seen.lock().unwrap();
        if server4k {
            s.failed4k.insert(tvdb_id)
        } else {
            s.failed.insert(tvdb_id)
        };
        tracing::error!(label = LABEL, title, "Failed to process Sonarr media: {e}");
    }
}

async fn process_inner(
    app: &AppRef,
    ctx: &Context,
    seen: &Mutex<Seen>,
    series: &Value,
    server4k: bool,
    service_id: Option<i64>,
) -> anyhow::Result<()> {
    let tvdb_id = series["tvdbId"].as_i64().unwrap_or(0);
    let known: Option<Media> =
        crate::entity::find_one(&app.db, r#""tvdbId" = $1"#, &[json!(tvdb_id)]).await?;
    let tmdb = crate::metadata::tmdb(app);
    let first = match known.as_ref().filter(|m| m.tmdb_id != 0) {
        Some(m) => tmdb.tv_for_scan(m.tmdb_id).await?,
        None => tmdb.show_by_tvdb_for_scan(tvdb_id).await?,
    };
    let tmdb_id = first["id"].as_i64().unwrap_or(0);
    seen.lock().unwrap().tmdb_by_tvdb.insert(tvdb_id, tmdb_id);
    let show = with_provider(app, first).await?;
    let sonarr_seasons = series["seasons"].as_array().cloned().unwrap_or_default();
    let mut seasons = Vec::new();
    for season in series_seasons(app, &show) {
        let number = season["season_number"].as_i64().unwrap_or(0);
        let (files, total, monitored) = match sonarr_seasons
            .iter()
            .find(|s| s["seasonNumber"].as_i64() == Some(number))
        {
            Some(s) => (
                s["statistics"]["episodeFileCount"].as_i64().unwrap_or(0),
                s["statistics"]["totalEpisodeCount"].as_i64().unwrap_or(0),
                s["monitored"].as_bool() == Some(true),
            ),
            None => (0, season["episode_count"].as_i64().unwrap_or(0), false),
        };
        seasons.push(ProcessableSeason {
            season_number: number,
            episodes: if server4k { 0 } else { files },
            episodes4k: if server4k { files } else { 0 },
            total_episodes: total,
            processing: monitored && files == 0,
            is4k_override: server4k,
        });
    }
    {
        let mut s = seen.lock().unwrap();
        let processing = if server4k {
            &mut s.processing4k
        } else {
            &mut s.processing
        };
        for season in seasons.iter().filter(|s| s.processing) {
            processing
                .entry(tmdb_id)
                .or_default()
                .insert(season.season_number);
        }
    }
    ctx.process_show(
        tmdb_id,
        Some(tvdb_id),
        &seasons,
        ProcessOptions {
            service_id,
            external_service_id: series["id"].as_i64(),
            external_service_slug: series["titleSlug"].as_str().map(str::to_string),
            is4k: server4k,
            ..ProcessOptions::titled(series["title"].as_str().unwrap_or("Unknown Title"))
        },
    )
    .await
}

async fn exists_in_any(
    app: &AppRef,
    ctx: &Context,
    servers: &[Value],
    tvdb_id: i64,
    is4k: bool,
) -> bool {
    for server in servers.iter().filter(|s| {
        s["syncEnabled"].as_bool() == Some(true)
            && (ctx.enable4k_show && s["is4k"].as_bool() == Some(true)) == is4k
    }) {
        match client(app, server).library_series_by_tvdb(tvdb_id).await {
            Ok(list) if list.iter().any(|m| m["tvdbId"].as_i64() == Some(tvdb_id)) => return true,
            Ok(_) => {}
            Err(e) => {
                tracing::warn!(
                    label = LABEL,
                    "Could not confirm series {tvdb_id} against Sonarr server {}. Skipping cleanup for it. {e}",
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
    let processing = MediaStatus::Processing as i64;
    let unknown = MediaStatus::Unknown as i64;
    for (is4k, did, scanned) in [
        (false, did_standard, &seen.scanned),
        (true, did4k, &seen.scanned4k),
    ] {
        if !did {
            if !is4k {
                tracing::info!(
                    label = LABEL,
                    "Skipping orphaned show cleanup: no standard Sonarr servers were scanned."
                );
            } else if ctx.enable4k_show {
                tracing::info!(
                    label = LABEL,
                    "Skipping orphaned 4K show cleanup: no 4K Sonarr servers were scanned."
                );
            }
            continue;
        }
        let column = if is4k { "status4k" } else { "status" };
        let list: Vec<Media> = find_where(
            &app.db,
            &format!(r#""mediaType" = 'tv' AND "{column}" = $1"#),
            &[json!(processing)],
        )
        .await
        .unwrap_or_default();
        for mut media in list {
            let Some(tvdb) = media.tvdb_id else { continue };
            if scanned.contains(&tvdb) || exists_in_any(app, ctx, servers, tvdb, is4k).await {
                continue;
            }
            let mut seasons = media.seasons(&app.db).await.unwrap_or_default();
            if is4k {
                media.status4k = unknown;
                seasons
                    .iter_mut()
                    .filter(|s| s.status4k == processing)
                    .for_each(|s| s.status4k = unknown);
            } else {
                media.status = unknown;
                seasons
                    .iter_mut()
                    .filter(|s| s.status == processing)
                    .for_each(|s| s.status = unknown);
            }
            if save_media(app, &mut media, Some(&mut seasons))
                .await
                .is_ok()
            {
                ctx.decline_orphaned(&media, is4k, "not found in any Sonarr/Radarr server")
                    .await;
                tracing::info!(
                    label = LABEL,
                    "Show {} (tvdb: {tvdb}) not found in any {}Sonarr server. {}tatus reset to UNKNOWN.",
                    media.tmdb_id,
                    if is4k { "4K " } else { "" },
                    if is4k { "4K s" } else { "S" }
                );
            }
        }
    }
}
