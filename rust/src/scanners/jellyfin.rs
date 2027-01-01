//! Jellyfin and Emby scan: every movie and series in the chosen libraries, or
//! only what was added lately.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

use super::{
    Context, JELLYFIN_FULL, JELLYFIN_RECENT, ProcessOptions, ProcessableSeason, Scanner, from_iso,
    run_in_bundles, series_seasons, tv_for_scan,
};
use crate::servers::animelist;
use crate::servers::jellyfin::Jellyfin;
use crate::state::AppRef;
use crate::user::User;

const BUNDLE: usize = 20;

pub fn scanner(recent: bool) -> &'static Scanner {
    if recent {
        &JELLYFIN_RECENT
    } else {
        &JELLYFIN_FULL
    }
}

struct Run<'a> {
    ctx: Context,
    client: Jellyfin,
    scanner: &'a Scanner,
    /// Episodes counted so far per series and TVDB season, for AniDB entries that split a season
    anidb_seasons: Mutex<HashMap<i64, HashMap<i64, i64>>>,
}

pub async fn run(app: &AppRef, recent: bool) {
    if !app.settings.media_server().is_jellyfin_or_emby() {
        return;
    }
    let scanner = scanner(recent);
    let session = scanner.start();
    let ctx = Context::new(app, scanner.name, false);
    if let Err(e) = run_inner(app, scanner, &session, ctx, recent).await {
        tracing::error!(label = scanner.name, "Sync interrupted: {e}");
    }
    scanner.end(&session);
}

async fn run_inner(
    app: &AppRef,
    scanner: &Scanner,
    session: &str,
    ctx: Context,
    recent: bool,
) -> anyhow::Result<()> {
    let Some(admin) = User::find(&app.db, 1).await? else {
        tracing::warn!(
            label = scanner.name,
            "No admin configured. Jellyfin sync skipped."
        );
        return Ok(());
    };
    let mut client = Jellyfin::new(
        &app.http,
        &app.settings.jellyfin_host(),
        Some(&app.settings.str("/jellyfin/apiKey")),
        admin.jellyfin_device_id.as_deref(),
        app.settings.media_server(),
    );
    client.set_user_id(Some(admin.jellyfin_user_id.clone().unwrap_or_default()));
    let libraries: Vec<Value> = app
        .settings
        .value("/jellyfin/libraries")
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|l| l["enabled"].as_bool() == Some(true))
        .collect();
    scanner.update(|s| s.list = Value::Array(libraries.clone()));
    animelist::sync(&app.http, &app.config).await?;
    let run = Run {
        ctx,
        client,
        scanner,
        anidb_seasons: Mutex::new(HashMap::new()),
    };
    for library in &libraries {
        scanner.update(|s| s.current = library.clone());
        *run.anidb_seasons.lock().unwrap() = HashMap::new();
        let id = library["id"].as_str().unwrap_or("");
        let name = library["name"].as_str().unwrap_or("");
        let items = if recent {
            tracing::info!(
                label = scanner.name,
                "Beginning to process recently added for library: {name}"
            );
            unique_items(run.client.recently_added(id).await?)
        } else {
            tracing::info!(label = scanner.name, "Beginning to process library: {name}");
            run.client.library_contents(id).await?
        };
        scanner.update(|s| s.total = items.len() as i64);
        run_in_bundles(scanner, session, &items, BUNDLE, |item| {
            run.process_item(item)
        })
        .await?;
    }
    tracing::info!(
        label = scanner.name,
        "{}",
        if recent {
            "Recently Added Scan Complete"
        } else {
            "Full Scan Complete"
        }
    );
    Ok(())
}

fn unique_items(items: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for item in items {
        let same = out.iter().any(|o| {
            let has = |v: &Value, k: &str| !v[k].is_null();
            if has(o, "SeriesId") && has(&item, "SeriesId") {
                o["SeriesId"] == item["SeriesId"]
            } else if has(o, "SeasonId") && has(&item, "SeasonId") {
                o["SeasonId"] == item["SeasonId"]
            } else {
                o["Id"] == item["Id"]
            }
        });
        if !same {
            out.push(item);
        }
    }
    out
}

/// A provider id as a number, as JavaScript's Number() reads it (0 when missing)
fn provider(metadata: &Value, names: &[&str]) -> i64 {
    names
        .iter()
        .filter_map(|n| match &metadata["ProviderIds"][*n] {
            Value::String(s) if !s.is_empty() => s.trim().parse::<f64>().ok().map(|f| f as i64),
            Value::Number(n) => n.as_i64(),
            _ => None,
        })
        .find(|v| *v != 0)
        .unwrap_or(0)
}

fn widths(item: &Value, f: impl Fn(i64) -> bool) -> bool {
    item["MediaSources"].as_array().is_some_and(|sources| {
        sources.iter().any(|s| {
            s["MediaStreams"].as_array().is_some_and(|streams| {
                streams
                    .iter()
                    .any(|m| m["Type"] == "Video" && f(m["Width"].as_i64().unwrap_or(0)))
            })
        })
    })
}

fn episode_count(episode: &Value) -> i64 {
    match (
        episode["IndexNumber"].as_i64(),
        episode["IndexNumberEnd"].as_i64(),
    ) {
        (Some(a), Some(b)) => b - a + 1,
        _ => 1,
    }
}

impl Run<'_> {
    async fn process_item(&self, item: &Value) {
        match item["Type"].as_str().unwrap_or("") {
            "Movie" => self.process_movie(item).await,
            "Series" => self.process_show(item).await,
            "Season" | "Episode" if !item["SeriesId"].is_null() => {
                let mut series = item.clone();
                series["Id"] = item["SeriesId"].clone();
                self.process_show(&series).await
            }
            _ => {}
        }
    }

    async fn movie_ids(
        &self,
        item: &Value,
    ) -> anyhow::Result<Option<(i64, Option<String>, Value)>> {
        let id = item["Id"].as_str().unwrap_or("");
        let Some(mut metadata) = self.client.item(id).await?.filter(|m| !m["Id"].is_null()) else {
            tracing::debug!(
                label = self.scanner.name,
                jellyfin_item_id = id,
                "No Id metadata for this title. Skipping"
            );
            return Ok(None);
        };
        let anidb = provider(&metadata, &["AniDB"]);
        let mut tmdb_id = provider(&metadata, &["Tmdb", "TheMovieDb"]);
        let mut imdb_id = metadata["ProviderIds"]["Imdb"].as_str().map(str::to_string);
        if anidb != 0 && imdb_id.is_none() && tmdb_id == 0 {
            let result = animelist::from_anidb(anidb);
            tmdb_id = result.as_ref().and_then(|r| r.tmdb_id).unwrap_or(0);
            imdb_id = result.and_then(|r| r.imdb_id);
        }
        if let (Some(imdb), 0) = (&imdb_id, tmdb_id) {
            tmdb_id = crate::metadata::tmdb(&self.ctx.app)
                .resolve_imdb_for_scan(imdb)
                .await?;
        }
        if tmdb_id == 0 {
            anyhow::bail!("Unable to find TMDb ID");
        }
        if anidb != 0 && metadata["Type"] == "Series" {
            let Some(season) = self
                .client
                .seasons(id)
                .await?
                .into_iter()
                .find(|s| s["IndexNumber"].as_i64() == Some(1))
            else {
                tracing::debug!(label = self.scanner.name, "No season found for anidb movie");
                return Ok(None);
            };
            let episodes = self
                .client
                .episodes(id, season["Id"].as_str().unwrap_or(""), false)
                .await?;
            let Some(first) = episodes.first() else {
                tracing::debug!(
                    label = self.scanner.name,
                    "No episode found for anidb movie"
                );
                return Ok(None);
            };
            match self.client.item(first["Id"].as_str().unwrap_or("")).await? {
                Some(m) => metadata = m,
                None => {
                    tracing::debug!(
                        label = self.scanner.name,
                        "No metadata found for anidb movie"
                    );
                    return Ok(None);
                }
            }
        }
        Ok(Some((tmdb_id, imdb_id, metadata)))
    }

    async fn process_movie(&self, item: &Value) {
        if let Err(e) = self.process_movie_inner(item).await {
            tracing::error!(
                label = self.scanner.name,
                "Failed to process Jellyfin item, id: {}: {e}",
                item["Id"].as_str().unwrap_or("")
            );
        }
    }

    async fn process_movie_inner(&self, item: &Value) -> anyhow::Result<()> {
        let Some((tmdb_id, imdb_id, metadata)) = self.movie_ids(item).await? else {
            return Ok(());
        };
        let has4k = widths(&metadata, |w| w > 2000);
        let other = widths(&metadata, |w| w <= 2000);
        let options = ProcessOptions {
            media_added_at: metadata["DateCreated"].as_str().and_then(from_iso),
            jellyfin_media_id: metadata["Id"].as_str().map(str::to_string),
            imdb_id,
            ..ProcessOptions::titled(metadata["Name"].as_str().unwrap_or("Unknown Title"))
        };
        if other || (!self.ctx.enable4k_movie && has4k) {
            self.ctx
                .process_movie(
                    tmdb_id,
                    ProcessOptions {
                        is4k: false,
                        ..options.clone()
                    },
                )
                .await?;
        }
        if has4k && self.ctx.enable4k_movie {
            self.ctx
                .process_movie(
                    tmdb_id,
                    ProcessOptions {
                        is4k: true,
                        ..options
                    },
                )
                .await?;
        }
        Ok(())
    }

    async fn process_show(&self, item: &Value) {
        if let Err(e) = self.process_show_inner(item).await {
            let id = [&item["SeriesId"], &item["SeasonId"], &item["Id"]]
                .into_iter()
                .find_map(|v| v.as_str())
                .unwrap_or("");
            tracing::error!(
                label = self.scanner.name,
                "Failed to process Jellyfin item. Id: {id}: {e}"
            );
        }
    }

    async fn process_show_inner(&self, item: &Value) -> anyhow::Result<()> {
        let app = &self.ctx.app;
        let id = [&item["SeriesId"], &item["SeasonId"], &item["Id"]]
            .into_iter()
            .find_map(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let Some(metadata) = self.client.item(&id).await?.filter(|m| !m["Id"].is_null()) else {
            tracing::debug!(
                label = self.scanner.name,
                "No Id metadata for this title. Skipping"
            );
            return Ok(());
        };
        let mut show: Option<Value> = None;
        let tmdb = provider(&metadata, &["Tmdb", "TheMovieDb"]);
        if tmdb != 0 {
            show = tv_for_scan(app, Some(tmdb), None).await.ok();
            if show.is_none() {
                tracing::debug!(
                    label = self.scanner.name,
                    "Unable to find TMDb ID for this title."
                );
            }
        }
        let tvdb = provider(&metadata, &["Tvdb"]);
        if show.is_none() && tvdb != 0 {
            show = tv_for_scan(app, None, Some(tvdb)).await.ok();
            if show.is_none() {
                tracing::debug!(
                    label = self.scanner.name,
                    "Unable to find TVDb ID for this title."
                );
            }
        }
        let mut tvdb_season_from_anidb = None;
        let anidb = provider(&metadata, &["AniDB"]);
        if show.is_none() && anidb != 0 {
            let result = animelist::from_anidb(anidb);
            tvdb_season_from_anidb = result
                .as_ref()
                .and_then(|r| r.tvdb_season)
                .filter(|s| *s != 0);
            if let Some(t) = result.as_ref().and_then(|r| r.tvdb_id) {
                show = crate::metadata::tmdb(app)
                    .show_by_tvdb_for_scan(t)
                    .await
                    .ok();
                if show.is_none() {
                    tracing::debug!(
                        label = self.scanner.name,
                        "Unable to find AniDB ID for this title."
                    );
                }
            } else if result
                .as_ref()
                .is_some_and(|r| r.imdb_id.is_some() || r.tmdb_id.is_some())
            {
                self.process_movie(item).await;
                return Ok(());
            }
        }
        let Some(show) = show else {
            tracing::debug!(
                label = self.scanner.name,
                "No information found for the show: {}",
                metadata["Name"].as_str().unwrap_or("")
            );
            return Ok(());
        };
        let show_id = show["id"].as_i64().unwrap_or(0);
        let jellyfin_seasons = self.client.seasons(&id).await?;
        let mut seasons = Vec::new();
        for season in series_seasons(app, &show) {
            let number = season["season_number"].as_i64().unwrap_or(0);
            let total = season["episode_count"].as_i64().unwrap_or(0);
            let matched = jellyfin_seasons
                .iter()
                .find(|s| match tvdb_season_from_anidb {
                    Some(t) => t == number && s["IndexNumber"].as_i64() == Some(1),
                    None => s["IndexNumber"].as_i64() == Some(number),
                });
            let Some(matched) = matched else {
                seasons.push(ProcessableSeason {
                    season_number: number,
                    total_episodes: total,
                    ..Default::default()
                });
                continue;
            };
            let season_id = matched["Id"].as_str().unwrap_or("");
            let (mut standard, mut fourk) = (0, 0);
            if !self.ctx.enable4k_show {
                for e in self.client.episodes(&id, season_id, false).await? {
                    standard += episode_count(&e);
                }
            } else {
                for e in self.client.episodes(&id, season_id, true).await? {
                    let n = episode_count(&e);
                    if widths(&e, |w| w <= 2000) {
                        standard += n;
                    }
                    if widths(&e, |w| w > 2000) {
                        fourk += n;
                    }
                }
            }
            if tvdb_season_from_anidb.is_some() {
                let mut map = self.anidb_seasons.lock().unwrap();
                let show_map = map.entry(show_id).or_default();
                let count = show_map.entry(number).or_insert(0);
                *count += standard;
                standard = *count;
            }
            seasons.push(ProcessableSeason {
                season_number: number,
                total_episodes: total,
                episodes: standard,
                episodes4k: fourk,
                ..Default::default()
            });
        }
        self.ctx
            .process_show(
                show_id,
                show["external_ids"]["tvdb_id"].as_i64(),
                &seasons,
                ProcessOptions {
                    media_added_at: metadata["DateCreated"].as_str().and_then(from_iso),
                    jellyfin_media_id: Some(id),
                    ..ProcessOptions::titled(show["name"].as_str().unwrap_or("Unknown Title"))
                },
            )
            .await
    }
}
