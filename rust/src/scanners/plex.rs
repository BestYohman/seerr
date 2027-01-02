//! Plex scan: every movie and show in the chosen Plex libraries, or only what
//! was added since the last scan.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::{
    Context, PLEX_FULL, PLEX_RECENT, ProcessOptions, ProcessableSeason, Scanner, from_unix,
    run_in_bundles, series_seasons, tv_for_scan,
};
use crate::servers::animelist;
use crate::servers::plex::Plex;
use crate::state::AppRef;
use crate::user::User;

const BUNDLE: usize = 50;
const HAMA_AGENT: &str = "com.plexapp.agents.hama";

static IMDB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"imdb://(tt[0-9]+)").unwrap());
static TMDB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"tmdb://([0-9]+)").unwrap());
static TVDB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"tvdb://([0-9]+)").unwrap());
static TMDB_SHOW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"themoviedb://([0-9]+)").unwrap());
static PLEX_GUID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"plex://").unwrap());
static PLEX_CUSTOM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"tv\.plex\.agents\.custom(\.[a-zA-Z0-9]+)+://").unwrap());
static HAMA_TVDB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"hama://tvdb[0-9]?-([0-9]+)").unwrap());
static HAMA_ANIDB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"hama://anidb[0-9]?-([0-9]+)").unwrap());

#[derive(Debug, Default)]
struct MediaIds {
    tmdb_id: Option<i64>,
    imdb_id: Option<String>,
    tvdb_id: Option<i64>,
    is_hama: bool,
}

fn capture(re: &Regex, text: &str) -> Option<String> {
    re.captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn number(text: &str) -> Option<i64> {
    text.parse().ok()
}

struct Run<'a> {
    ctx: Context,
    plex: Plex,
    scanner: &'a Scanner,
}

pub fn scanner(recent: bool) -> &'static Scanner {
    if recent { &PLEX_RECENT } else { &PLEX_FULL }
}

pub async fn run(app: &AppRef, recent: bool) {
    let scanner = scanner(recent);
    let session = scanner.start();
    let ctx = Context::new(app, scanner.name, false);
    if let Err(e) = run_inner(app, scanner, &session, ctx, recent).await {
        tracing::error!(label = scanner.name, "Scan interrupted: {e}");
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
            "No admin configured. Plex scan skipped."
        );
        return Ok(());
    };
    let plex = Plex::new(
        &app.http,
        &app.settings.value("/plex"),
        admin.plex_token.as_deref().unwrap_or(""),
        &app.settings.str("/clientId"),
    );
    let libraries: Vec<Value> = app
        .settings
        .value("/plex/libraries")
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|l| l["enabled"].as_bool() == Some(true))
        .collect();
    scanner.update(|s| s.list = Value::Array(libraries.clone()));
    let run = Run { ctx, plex, scanner };
    let found = run.plex.libraries().await?;
    let has_hama = libraries.iter().any(|l| {
        found
            .iter()
            .any(|p| p["agent"] == HAMA_AGENT && p["key"] == l["id"])
    });
    if has_hama {
        animelist::sync(&app.http, &app.config).await?;
    }
    for library in &libraries {
        scanner.update(|s| s.current = library.clone());
        let id = library["id"].as_str().unwrap_or("");
        if recent {
            tracing::info!(
                label = scanner.name,
                "Beginning to process recently added for library: {}",
                library["name"].as_str().unwrap_or("")
            );
            let after = library["lastScan"]
                .as_i64()
                .map(|t| t - 1000 * 60 * 10)
                .unwrap_or_else(|| now_ms() - 1000 * 60 * 60);
            let items = run
                .plex
                .recently_added(id, after, library["type"].as_str().unwrap_or("movie"))
                .await?;
            let items = unique_items(items);
            run_in_bundles(scanner, session, &items, BUNDLE, |item| {
                run.process_item(item)
            })
            .await?;
            let now = now_ms();
            app.settings
                .update(|v| {
                    if let Some(list) = v["plex"]["libraries"].as_array_mut() {
                        for lib in list.iter_mut().filter(|l| l["id"] == library["id"]) {
                            lib["lastScan"] = json!(now);
                        }
                    }
                })
                .await?;
        } else {
            tracing::info!(
                label = scanner.name,
                "Beginning to process library: {}",
                library["name"].as_str().unwrap_or("")
            );
            let mut start = 0;
            loop {
                scanner.check(session)?;
                let (total, items) = run.plex.library_contents(id, start, BUNDLE as i64).await?;
                scanner.update(|s| {
                    s.progress = start;
                    s.total = total;
                });
                if items.is_empty() {
                    break;
                }
                futures::future::join_all(items.iter().map(|i| run.process_item(i))).await;
                if items.len() < BUNDLE {
                    break;
                }
                start += BUNDLE as i64;
                tokio::time::sleep(super::UPDATE_RATE).await;
            }
        }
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

fn now_ms() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

/// One item per show: episodes of the same show or season count once
fn unique_items(items: Vec<Value>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for item in items {
        let same = out.iter().any(|o| {
            let has = |v: &Value, k: &str| !v[k].is_null();
            if has(o, "grandparentRatingKey") && has(&item, "grandparentRatingKey") {
                o["grandparentRatingKey"] == item["grandparentRatingKey"]
            } else if has(o, "parentRatingKey") && has(&item, "parentRatingKey") {
                o["parentRatingKey"] == item["parentRatingKey"]
            } else {
                o["ratingKey"] == item["ratingKey"]
            }
        });
        if !same {
            out.push(item);
        }
    }
    out
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn has_4k(item: &Value) -> bool {
    item["Media"]
        .as_array()
        .is_some_and(|m| m.iter().any(|m| m["videoResolution"] == "4k"))
}

impl Run<'_> {
    async fn process_item(&self, item: &Value) {
        let kind = item["type"].as_str().unwrap_or("");
        let result = match kind {
            "movie" => self.process_movie(item).await,
            "show" | "episode" | "season" => self.process_show(item).await,
            _ => Ok(()),
        };
        if let Err(e) = result {
            tracing::error!(
                label = self.scanner.name,
                title = item["title"].as_str().unwrap_or(""),
                "Failed to process Plex media: {e}"
            );
        }
    }

    async fn process_movie(&self, item: &Value) -> anyhow::Result<()> {
        let ids = self.media_ids(item).await?;
        self.movie_by_tmdb(item, ids.tmdb_id.unwrap_or(0)).await
    }

    async fn movie_by_tmdb(&self, item: &Value, tmdb_id: i64) -> anyhow::Result<()> {
        self.ctx
            .process_movie(
                tmdb_id,
                ProcessOptions {
                    is4k: has_4k(item) && self.ctx.enable4k_movie,
                    media_added_at: item["addedAt"].as_i64().and_then(from_unix),
                    rating_key: Some(text(&item["ratingKey"])),
                    ..ProcessOptions::titled(item["title"].as_str().unwrap_or("Unknown Title"))
                },
            )
            .await
    }

    async fn process_show(&self, item: &Value) -> anyhow::Result<()> {
        let key = [
            &item["grandparentRatingKey"],
            &item["parentRatingKey"],
            &item["ratingKey"],
        ]
        .into_iter()
        .find(|v| !v.is_null())
        .map(text)
        .unwrap_or_default();
        let metadata = self.plex.metadata(&key, true).await?;
        let ids = self.media_ids(&metadata).await?;
        if let (Some(tmdb_id), None, true) = (ids.tmdb_id, ids.tvdb_id, ids.is_hama) {
            return self.hama_movie(&metadata, tmdb_id).await;
        }
        if let (Some(tvdb), true) = (ids.tvdb_id, ids.is_hama) {
            self.hama_specials(&metadata, tvdb).await?;
        }
        let show = tv_for_scan(&self.ctx.app, ids.tmdb_id, None).await?;
        let children = metadata["Children"]["Metadata"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut seasons = Vec::new();
        for season in series_seasons(&self.ctx.app, &show) {
            let number = season["season_number"].as_i64().unwrap_or(0);
            let total = season["episode_count"].as_i64().unwrap_or(0);
            let matched = children
                .iter()
                .find(|c| text(&c["index"]).parse::<i64>().ok() == Some(number));
            if let Some(m) = matched {
                let episodes = self.plex.children(&text(&m["ratingKey"])).await?;
                let standard = episodes
                    .iter()
                    .filter(|e| {
                        !self.ctx.enable4k_show
                            || e["Media"]
                                .as_array()
                                .is_some_and(|m| m.iter().any(|m| m["videoResolution"] != "4k"))
                    })
                    .count() as i64;
                let fourk = if self.ctx.enable4k_show {
                    episodes.iter().filter(|e| has_4k(e)).count() as i64
                } else {
                    0
                };
                seasons.push(ProcessableSeason {
                    season_number: number,
                    total_episodes: total,
                    episodes: standard,
                    episodes4k: fourk,
                    ..Default::default()
                });
            } else {
                seasons.push(ProcessableSeason {
                    season_number: number,
                    total_episodes: total,
                    ..Default::default()
                });
            }
        }
        let tvdb = ids.tvdb_id.or(show["external_ids"]["tvdb_id"].as_i64());
        self.ctx
            .process_show(
                ids.tmdb_id.unwrap_or(0),
                tvdb,
                &seasons,
                ProcessOptions {
                    media_added_at: metadata["addedAt"].as_i64().and_then(from_unix),
                    rating_key: Some(key),
                    ..ProcessOptions::titled(metadata["title"].as_str().unwrap_or("Unknown Title"))
                },
            )
            .await
    }

    async fn media_ids(&self, item: &Value) -> anyhow::Result<MediaIds> {
        let tmdb = crate::metadata::tmdb(&self.ctx.app);
        let guid = item["guid"].as_str().unwrap_or("");
        let mut ids = MediaIds::default();
        if PLEX_GUID.is_match(guid) || PLEX_CUSTOM.is_match(guid) {
            let metadata = if item["Guid"].as_array().is_some_and(|g| !g.is_empty()) {
                item.clone()
            } else {
                self.plex.metadata(&text(&item["ratingKey"]), false).await?
            };
            let Some(refs) = metadata["Guid"].as_array() else {
                anyhow::bail!(
                    "No Guid metadata for this title. Skipping. (Try refreshing the metadata in Plex for this media!)"
                );
            };
            for r in refs {
                let id = r["id"].as_str().unwrap_or("");
                if let Some(m) = capture(&IMDB, id) {
                    ids.imdb_id = Some(m);
                } else if let Some(m) = capture(&TMDB, id) {
                    ids.tmdb_id = number(&m);
                } else if let Some(m) = capture(&TVDB, id) {
                    ids.tvdb_id = number(&m);
                }
            }
            if let (Some(imdb), None) = (&ids.imdb_id, ids.tmdb_id) {
                ids.tmdb_id = Some(tmdb.resolve_imdb_for_scan(imdb).await?);
            }
            if let (Some(tvdb), None) = (ids.tvdb_id, ids.tmdb_id) {
                ids.tmdb_id = tmdb.show_by_tvdb_for_scan(tvdb).await?["id"].as_i64();
            }
        } else if let Some(m) = capture(&IMDB, guid) {
            ids.tmdb_id = Some(tmdb.resolve_imdb_for_scan(&m).await?);
            ids.imdb_id = Some(m);
        } else if let Some(m) = capture(&TMDB, guid) {
            ids.tmdb_id = number(&m);
        } else if let Some(m) = capture(&TVDB, guid) {
            let tvdb = number(&m).unwrap_or(0);
            ids.tmdb_id = tmdb.show_by_tvdb_for_scan(tvdb).await?["id"].as_i64();
            ids.tvdb_id = Some(tvdb);
        } else if let Some(m) = capture(&TMDB_SHOW, guid) {
            ids.tmdb_id = number(&m);
        } else if let Some(m) = capture(&HAMA_TVDB, guid) {
            let tvdb = number(&m).unwrap_or(0);
            ids.tmdb_id = tmdb.show_by_tvdb_for_scan(tvdb).await?["id"].as_i64();
            ids.tvdb_id = Some(tvdb);
            ids.is_hama = true;
        } else if let Some(m) = capture(&HAMA_ANIDB, guid) {
            if !animelist::is_loaded() {
                tracing::warn!(
                    label = self.scanner.name,
                    title = item["title"].as_str().unwrap_or(""),
                    "Hama ID {guid} detected, but library agent is not set to Hama"
                );
            } else {
                let anidb = number(&m).unwrap_or(0);
                let result = animelist::from_anidb(anidb);
                ids.is_hama = true;
                let mut found_show = false;
                if let Some(tvdb) = result.as_ref().and_then(|r| r.tvdb_id) {
                    let ext = tmdb.find_external(&tvdb.to_string(), "tvdb", true).await?;
                    if let Some(id) = ext["tv_results"][0]["id"].as_i64() {
                        let show = tmdb.tv_for_scan(id).await?;
                        ids.tvdb_id = Some(tvdb);
                        ids.tmdb_id = show["id"].as_i64();
                        found_show = true;
                    } else {
                        tracing::debug!(
                            label = self.scanner.name,
                            "Missing TVDB {tvdb} entry in TMDB for AniDB {anidb}"
                        );
                    }
                }
                if !found_show && let Some(r) = &result {
                    if let Some(t) = r.tmdb_id {
                        ids.tmdb_id = Some(t);
                        ids.imdb_id = r.imdb_id.clone();
                    } else if let Some(imdb) = &r.imdb_id {
                        ids.tmdb_id = Some(tmdb.resolve_imdb_for_scan(imdb).await?);
                        ids.imdb_id = Some(imdb.clone());
                    }
                }
            }
        }
        if ids.tmdb_id.unwrap_or(0) == 0 {
            anyhow::bail!("Unable to find TMDB ID");
        }
        Ok(ids)
    }

    async fn hama_movie(&self, metadata: &Value, tmdb_id: i64) -> anyhow::Result<()> {
        if let Some(season) = metadata["Children"]["Metadata"].get(0) {
            let episodes = self.plex.children(&text(&season["ratingKey"])).await?;
            if let Some(first) = episodes.first() {
                self.movie_by_tmdb(first, tmdb_id).await?;
            }
        }
        Ok(())
    }

    async fn hama_specials(&self, metadata: &Value, tvdb_id: i64) -> anyhow::Result<()> {
        let children = metadata["Children"]["Metadata"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let Some(specials) = children
            .iter()
            .find(|c| text(&c["index"]).parse::<i64>().ok() == Some(0))
        else {
            return Ok(());
        };
        let tmdb = crate::metadata::tmdb(&self.ctx.app);
        for episode in self.plex.children(&text(&specials["ratingKey"])).await? {
            let Some(index) = text(&episode["index"]).parse::<i64>().ok() else {
                continue;
            };
            let Some(special) = animelist::special_episode(tvdb_id, index) else {
                continue;
            };
            if let Some(t) = special.tmdb_id {
                self.movie_by_tmdb(&episode, t).await?;
            } else if let Some(imdb) = &special.imdb_id {
                let t = tmdb.resolve_imdb_for_scan(imdb).await?;
                self.movie_by_tmdb(&episode, t).await?;
            }
        }
        Ok(())
    }
}
