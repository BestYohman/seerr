//! Library scans: what the media servers, Radarr and Sonarr have. The shared part
//! (Seerr's baseScanner) decides each title's status the same way.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::entity::media::{Media, MediaStatus};
use crate::entity::media_request::{MediaRequest, RequestStatus};
use crate::entity::season::Season;
use crate::entity::{self, find, find_where};
use crate::requests::{save_media, save_request, seasons_of};
use crate::state::AppRef;

pub mod jellyfin;
pub mod plex;
pub mod radarr;
pub mod sonarr;

const UPDATE_RATE: std::time::Duration = std::time::Duration::from_secs(4);

/// What the settings pages show while a scan runs
#[derive(Default)]
pub struct Status {
    pub running: bool,
    pub progress: i64,
    pub total: i64,
    pub current: Value,
    pub list: Value,
    pub session: String,
}

pub struct Scanner {
    pub name: &'static str,
    /// Names of the "current" and "list" fields: currentLibrary/libraries or currentServer/servers
    fields: (&'static str, &'static str),
    status: Mutex<Status>,
}

impl Scanner {
    pub const fn new(name: &'static str, fields: (&'static str, &'static str)) -> Self {
        Scanner {
            name,
            fields,
            status: Mutex::new(Status {
                running: false,
                progress: 0,
                total: 0,
                current: Value::Null,
                list: Value::Null,
                session: String::new(),
            }),
        }
    }

    pub fn status_json(&self) -> Value {
        let s = self.status.lock().unwrap();
        let mut out = json!({ "running": s.running, "progress": s.progress, "total": s.total });
        if !s.current.is_null() {
            out[self.fields.0] = s.current.clone();
        }
        if !s.list.is_null() {
            out[self.fields.1] = s.list.clone();
        }
        out
    }

    pub fn running(&self) -> bool {
        self.status.lock().unwrap().running
    }

    pub fn cancel(&self) {
        self.status.lock().unwrap().running = false;
    }

    fn start(&self) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut s = self.status.lock().unwrap();
        s.running = true;
        s.progress = 0;
        s.session = id.clone();
        id
    }

    fn end(&self, session: &str) {
        let mut s = self.status.lock().unwrap();
        if s.session == session {
            s.running = false;
        }
    }

    fn update(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap());
    }

    /// Stops when the scan was cancelled or a new one started
    fn check(&self, session: &str) -> anyhow::Result<()> {
        let s = self.status.lock().unwrap();
        if !s.running {
            anyhow::bail!("Sync was aborted.");
        }
        if s.session != session {
            anyhow::bail!("New session was started. Old session aborted.");
        }
        Ok(())
    }
}

/// Runs `process` over items in bundles, a few seconds apart, as Seerr's loop
pub async fn run_in_bundles<'a, T, F, Fut>(
    scanner: &Scanner,
    session: &str,
    items: &'a [T],
    bundle: usize,
    process: F,
) -> anyhow::Result<()>
where
    F: Fn(&'a T) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let mut start = 0;
    loop {
        scanner.check(session)?;
        if start >= items.len() {
            return Ok(());
        }
        scanner.update(|s| s.progress = start as i64);
        let end = (start + bundle).min(items.len());
        futures::future::join_all(items[start..end].iter().map(&process)).await;
        start += bundle;
        tokio::time::sleep(UPDATE_RATE).await;
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProcessableSeason {
    pub season_number: i64,
    pub total_episodes: i64,
    pub episodes: i64,
    pub episodes4k: i64,
    pub is4k_override: bool,
    pub processing: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessOptions {
    pub is4k: bool,
    pub media_added_at: Option<String>,
    pub rating_key: Option<String>,
    pub jellyfin_media_id: Option<String>,
    pub imdb_id: Option<String>,
    pub service_id: Option<i64>,
    pub external_service_id: Option<i64>,
    pub external_service_slug: Option<String>,
    pub title: String,
    pub processing: bool,
    pub has_file: bool,
}

impl ProcessOptions {
    pub fn titled(title: &str) -> Self {
        ProcessOptions {
            title: title.into(),
            has_file: true,
            ..Default::default()
        }
    }
}

const AVAILABLE: i64 = MediaStatus::Available as i64;
const PARTIAL: i64 = MediaStatus::PartiallyAvailable as i64;
const PROCESSING: i64 = MediaStatus::Processing as i64;
const UNKNOWN: i64 = MediaStatus::Unknown as i64;
const DELETED: i64 = MediaStatus::Deleted as i64;

/// Seasons that may have been given up on, with what the scan saw of the series
type SeasonReset = (HashSet<i64>, Vec<ProcessableSeason>);

/// One scan's shared state
pub struct Context {
    pub app: AppRef,
    pub name: &'static str,
    pub enable4k_movie: bool,
    pub enable4k_show: bool,
    decline_on_reset: bool,
    status_resets: Mutex<HashSet<(i64, bool)>>,
    season_resets: Mutex<HashMap<(i64, bool), SeasonReset>>,
}

fn key_lock(tmdb_id: i64) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    static LOCKS: Mutex<Option<HashMap<i64, std::sync::Arc<tokio::sync::Mutex<()>>>>> =
        Mutex::new(None);
    LOCKS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .entry(tmdb_id)
        .or_default()
        .clone()
}

fn st(m: &Media, is4k: bool) -> i64 {
    if is4k { m.status4k } else { m.status }
}

fn sst(s: &Season, is4k: bool) -> i64 {
    if is4k { s.status4k } else { s.status }
}

impl Context {
    pub fn new(app: &AppRef, name: &'static str, decline_on_reset: bool) -> Self {
        let has4k = |list: &str| {
            app.settings
                .value(list)
                .as_array()
                .is_some_and(|l| l.iter().any(|s| s["is4k"].as_bool() == Some(true)))
        };
        let enable4k_movie = has4k("/radarr");
        let enable4k_show = has4k("/sonarr");
        tracing::info!(scanner = name, "Scan starting");
        if enable4k_movie {
            tracing::info!(
                scanner = name,
                "At least one 4K Radarr server was detected. 4K movie detection is now enabled"
            );
        }
        if enable4k_show {
            tracing::info!(
                scanner = name,
                "At least one 4K Sonarr server was detected. 4K series detection is now enabled"
            );
        }
        Context {
            app: app.clone(),
            name,
            enable4k_movie,
            enable4k_show,
            decline_on_reset,
            status_resets: Mutex::new(HashSet::new()),
            season_resets: Mutex::new(HashMap::new()),
        }
    }

    fn record_status_reset(&self, media_id: i64, is4k: bool) {
        if self.decline_on_reset {
            self.status_resets.lock().unwrap().insert((media_id, is4k));
        }
    }

    pub async fn process_movie(&self, tmdb_id: i64, o: ProcessOptions) -> anyhow::Result<()> {
        let lock = key_lock(tmdb_id);
        let _g = lock.lock().await;
        let app = &self.app;
        let is4k = o.is4k;
        if let Some(mut existing) = Media::by_tmdb(&app.db, tmdb_id, "movie").await? {
            let mut changed = false;
            let previous = st(&existing, is4k);
            let abandoned = !o.processing && !o.has_file;
            let deferred = self.decline_on_reset && abandoned && previous == PROCESSING;
            if deferred {
                self.record_status_reset(existing.id, is4k);
            }
            if previous != AVAILABLE && !deferred {
                let new = if !o.processing && o.has_file {
                    AVAILABLE
                } else if abandoned && previous == PROCESSING {
                    UNKNOWN
                } else if o.processing {
                    if previous == DELETED {
                        DELETED
                    } else {
                        PROCESSING
                    }
                } else {
                    previous
                };
                if new != previous {
                    if is4k {
                        existing.status4k = new
                    } else {
                        existing.status = new
                    }
                    if o.media_added_at.is_some() {
                        existing.media_added_at = o.media_added_at.clone();
                    }
                    changed = true;
                }
            }
            if !changed && existing.media_added_at.is_none() && o.media_added_at.is_some() {
                existing.media_added_at = o.media_added_at.clone();
                changed = true;
            }
            if let Some(key) = o.rating_key.as_deref() {
                let current = if is4k {
                    existing.rating_key4k.clone()
                } else {
                    existing.rating_key.clone()
                };
                if current.as_deref() != Some(key) {
                    existing.add_plex_rating_key(current.as_deref());
                    if is4k {
                        existing.rating_key4k = Some(key.into())
                    } else {
                        existing.rating_key = Some(key.into())
                    }
                    changed = true;
                }
            }
            if existing.add_plex_rating_key(o.rating_key.as_deref()) {
                changed = true;
            }
            if let Some(id) = o.jellyfin_media_id.as_deref() {
                let current = if is4k {
                    &existing.jellyfin_media_id4k
                } else {
                    &existing.jellyfin_media_id
                };
                if current.as_deref() != Some(id) {
                    if is4k {
                        existing.jellyfin_media_id4k = Some(id.into())
                    } else {
                        existing.jellyfin_media_id = Some(id.into())
                    }
                    changed = true;
                }
            }
            if o.imdb_id.is_some() && existing.imdb_id.is_none() {
                existing.imdb_id = o.imdb_id.clone();
                changed = true;
            }
            if !deferred {
                if let Some(s) = o.service_id {
                    let cur = if is4k {
                        &mut existing.service_id4k
                    } else {
                        &mut existing.service_id
                    };
                    if *cur != Some(s) {
                        *cur = Some(s);
                        changed = true;
                    }
                }
                if let Some(s) = o.external_service_id {
                    let cur = if is4k {
                        &mut existing.external_service_id4k
                    } else {
                        &mut existing.external_service_id
                    };
                    if *cur != Some(s) {
                        *cur = Some(s);
                        changed = true;
                    }
                }
                if let Some(s) = &o.external_service_slug {
                    let cur = if is4k {
                        &mut existing.external_service_slug4k
                    } else {
                        &mut existing.external_service_slug
                    };
                    if cur.as_ref() != Some(s) {
                        *cur = Some(s.clone());
                        changed = true;
                    }
                }
            }
            if changed {
                save_media(app, &mut existing, None).await?;
                tracing::info!(
                    scanner = self.name,
                    "Media for {} exists. Changes were detected and the title will be updated.",
                    o.title
                );
            } else {
                tracing::debug!(
                    scanner = self.name,
                    "Title already exists and no changes detected for {}",
                    o.title
                );
            }
        } else {
            if !o.processing && !o.has_file {
                return Ok(());
            }
            let mut m = Media::new("movie", tmdb_id);
            m.imdb_id = o.imdb_id.clone();
            m.status = if !is4k && !o.processing {
                AVAILABLE
            } else if !is4k {
                PROCESSING
            } else {
                UNKNOWN
            };
            m.status4k = if is4k && self.enable4k_movie && !o.processing {
                AVAILABLE
            } else if is4k && self.enable4k_movie {
                PROCESSING
            } else {
                UNKNOWN
            };
            if is4k {
                m.service_id4k = o.service_id;
                m.external_service_id4k = o.external_service_id;
                m.external_service_slug4k = o.external_service_slug.clone();
            } else {
                m.service_id = o.service_id;
                m.external_service_id = o.external_service_id;
                m.external_service_slug = o.external_service_slug.clone();
            }
            if o.media_added_at.is_some() {
                m.media_added_at = o.media_added_at.clone();
            }
            if let Some(key) = &o.rating_key {
                if !is4k {
                    m.rating_key = Some(key.clone());
                } else if self.enable4k_movie {
                    m.rating_key4k = Some(key.clone());
                }
                m.add_plex_rating_key(Some(key));
            }
            if let Some(id) = &o.jellyfin_media_id {
                if !is4k {
                    m.jellyfin_media_id = Some(id.clone());
                } else if self.enable4k_movie {
                    m.jellyfin_media_id4k = Some(id.clone());
                }
            }
            save_media(app, &mut m, None).await?;
            tracing::debug!(scanner = self.name, "Saved new media: {}", o.title);
        }
        Ok(())
    }

    pub async fn process_show(
        &self,
        tmdb_id: i64,
        tvdb_id: Option<i64>,
        seasons: &[ProcessableSeason],
        o: ProcessOptions,
    ) -> anyhow::Result<()> {
        let lock = key_lock(tmdb_id);
        let _g = lock.lock().await;
        let app = &self.app;
        let is4k = o.is4k;
        let existing = Media::by_tmdb(&app.db, tmdb_id, "tv").await?;
        let mut media_seasons = match &existing {
            Some(m) => m.seasons(&app.db).await?,
            None => Vec::new(),
        };
        let standard_before = media_seasons
            .iter()
            .filter(|s| s.status == AVAILABLE)
            .count();
        let fourk_before = media_seasons
            .iter()
            .filter(|s| s.status4k == AVAILABLE)
            .count();
        let mut media = existing.clone();
        let mut new_seasons: Vec<Season> = Vec::new();

        for raw in seasons {
            let season = if raw.total_episodes > 0 {
                raw.clone()
            } else {
                ProcessableSeason {
                    episodes: 0,
                    episodes4k: 0,
                    ..raw.clone()
                }
            };
            if let Some(m) = media.as_mut() {
                if season.episodes > 0 && m.rating_key != o.rating_key {
                    let old = m.rating_key.clone();
                    m.add_plex_rating_key(old.as_deref());
                    m.rating_key = o.rating_key.clone();
                }
                if season.episodes4k > 0 && self.enable4k_show && m.rating_key4k != o.rating_key {
                    let old = m.rating_key4k.clone();
                    m.add_plex_rating_key(old.as_deref());
                    m.rating_key4k = o.rating_key.clone();
                }
                if season.episodes > 0 && m.jellyfin_media_id != o.jellyfin_media_id {
                    m.jellyfin_media_id = o.jellyfin_media_id.clone();
                }
                if season.episodes4k > 0
                    && self.enable4k_show
                    && m.jellyfin_media_id4k != o.jellyfin_media_id
                {
                    m.jellyfin_media_id4k = o.jellyfin_media_id.clone();
                }
            }
            if let Some(existing_season) = media_seasons
                .iter_mut()
                .find(|s| s.season_number == season.season_number)
            {
                let defer_standard = self.decline_on_reset
                    && !season.is4k_override
                    && !season.processing
                    && season.episodes == 0
                    && existing_season.status == PROCESSING;
                let defer4k = self.decline_on_reset
                    && season.is4k_override
                    && !season.processing
                    && season.episodes4k == 0
                    && existing_season.status4k == PROCESSING;
                if let Some(m) = &media
                    && (defer_standard || defer4k)
                {
                    let mut resets = self.season_resets.lock().unwrap();
                    let entry = resets
                        .entry((m.id, defer4k))
                        .or_insert_with(|| (HashSet::new(), seasons.to_vec()));
                    entry.0.insert(season.season_number);
                    entry.1 = seasons.to_vec();
                }
                existing_season.status = if (season.total_episodes == season.episodes
                    && season.episodes > 0)
                    || existing_season.status == AVAILABLE
                {
                    AVAILABLE
                } else if season.episodes > 0 {
                    PARTIAL
                } else if !season.is4k_override
                    && season.processing
                    && existing_season.status != DELETED
                {
                    PROCESSING
                } else if !season.is4k_override
                    && !defer_standard
                    && !season.processing
                    && season.episodes == 0
                    && existing_season.status == PROCESSING
                {
                    UNKNOWN
                } else {
                    existing_season.status
                };
                existing_season.status4k = if (self.enable4k_show
                    && season.episodes4k == season.total_episodes
                    && season.episodes4k > 0)
                    || existing_season.status4k == AVAILABLE
                {
                    AVAILABLE
                } else if self.enable4k_show && season.episodes4k > 0 {
                    PARTIAL
                } else if season.is4k_override
                    && season.processing
                    && existing_season.status4k != DELETED
                {
                    PROCESSING
                } else if season.is4k_override
                    && !defer4k
                    && !season.processing
                    && season.episodes4k == 0
                    && existing_season.status4k == PROCESSING
                {
                    UNKNOWN
                } else {
                    existing_season.status4k
                };
            } else {
                new_seasons.push(Season {
                    season_number: season.season_number,
                    status: if season.total_episodes == season.episodes && season.episodes > 0 {
                        AVAILABLE
                    } else if season.episodes > 0 {
                        PARTIAL
                    } else if !season.is4k_override && season.processing {
                        PROCESSING
                    } else {
                        UNKNOWN
                    },
                    status4k: if self.enable4k_show
                        && season.total_episodes == season.episodes4k
                        && season.episodes4k > 0
                    {
                        AVAILABLE
                    } else if self.enable4k_show && season.episodes4k > 0 {
                        PARTIAL
                    } else if season.is4k_override && season.processing {
                        PROCESSING
                    } else {
                        UNKNOWN
                    },
                    ..Default::default()
                });
            }
        }

        if let Some(mut m) = media {
            m.add_plex_rating_key(o.rating_key.as_deref());
            let mut all: Vec<Season> = media_seasons.clone();
            all.extend(new_seasons.iter().cloned());
            let standard_now = all.iter().filter(|s| s.status == AVAILABLE).count();
            let fourk_now = all.iter().filter(|s| s.status4k == AVAILABLE).count();
            if standard_now > standard_before {
                tracing::debug!(
                    scanner = self.name,
                    "Detected {} new standard season(s) for {}",
                    standard_now - standard_before,
                    o.title
                );
                m.last_season_change = crate::db::now();
                if o.media_added_at.is_some() {
                    m.media_added_at = o.media_added_at.clone();
                }
            }
            if fourk_now > fourk_before {
                tracing::debug!(
                    scanner = self.name,
                    "Detected {} new 4K season(s) for {}",
                    fourk_now - fourk_before,
                    o.title
                );
                m.last_season_change = crate::db::now();
            }
            if m.media_added_at.is_none() && o.media_added_at.is_some() {
                m.media_added_at = o.media_added_at.clone();
            }
            let abandoned = self.decline_on_reset
                && st(&m, is4k) == PROCESSING
                && !seasons.iter().any(|s| {
                    s.processing
                        || if is4k {
                            s.episodes4k > 0
                        } else {
                            s.episodes > 0
                        }
                });
            if !abandoned {
                if let Some(s) = o.service_id {
                    if is4k {
                        m.service_id4k = Some(s)
                    } else {
                        m.service_id = Some(s)
                    }
                }
                if let Some(s) = o.external_service_id {
                    if is4k {
                        m.external_service_id4k = Some(s)
                    } else {
                        m.external_service_id = Some(s)
                    }
                }
                if let Some(s) = &o.external_service_slug {
                    if is4k {
                        m.external_service_slug4k = Some(s.clone())
                    } else {
                        m.external_service_slug = Some(s.clone())
                    }
                }
            }
            let (prev, prev4k) = (m.status, m.status4k);
            m.status = self.roll_up(&m, &all, seasons, false);
            m.status4k = self.roll_up(&m, &all, seasons, true);
            save_media(app, &mut m, Some(&mut all)).await?;
            tracing::debug!(scanner = self.name, "Updating existing title: {}", o.title);
            if prev == PROCESSING && m.status == UNKNOWN {
                self.record_status_reset(m.id, false);
            }
            if prev4k == PROCESSING && m.status4k == UNKNOWN {
                self.record_status_reset(m.id, true);
            }
        } else {
            let for_rollup: Vec<&Season> = new_seasons
                .iter()
                .filter(|s| s.season_number != 0)
                .filter(|s| {
                    seasons
                        .iter()
                        .find(|p| p.season_number == s.season_number)
                        .map(|p| p.total_episodes)
                        .unwrap_or(0)
                        > 0
                })
                .collect();
            let all_standard =
                !for_rollup.is_empty() && for_rollup.iter().all(|s| s.status == AVAILABLE);
            let all4k =
                !for_rollup.is_empty() && for_rollup.iter().all(|s| s.status4k == AVAILABLE);
            let shows = |f: fn(&Season) -> i64| {
                new_seasons
                    .iter()
                    .any(|s| f(s) == PARTIAL || f(s) == AVAILABLE)
            };
            let processing = |f: fn(&Season) -> i64| new_seasons.iter().any(|s| f(s) == PROCESSING);
            let mut m = Media::new("tv", tmdb_id);
            m.tvdb_id = tvdb_id;
            m.media_added_at = o.media_added_at.clone();
            if is4k {
                m.service_id4k = o.service_id;
                m.external_service_id4k = o.external_service_id;
                m.external_service_slug4k = o.external_service_slug.clone();
            } else {
                m.service_id = o.service_id;
                m.external_service_id = o.external_service_id;
                m.external_service_slug = o.external_service_slug.clone();
            }
            if shows(|s| s.status) {
                m.rating_key = o.rating_key.clone();
                m.jellyfin_media_id = o.jellyfin_media_id.clone();
            }
            if self.enable4k_show && shows(|s| s.status4k) {
                m.rating_key4k = o.rating_key.clone();
                m.jellyfin_media_id4k = o.jellyfin_media_id.clone();
            }
            m.status = if all_standard {
                AVAILABLE
            } else if shows(|s| s.status) {
                PARTIAL
            } else if processing(|s| s.status) {
                PROCESSING
            } else {
                UNKNOWN
            };
            m.status4k = if all4k && self.enable4k_show {
                AVAILABLE
            } else if self.enable4k_show && shows(|s| s.status4k) {
                PARTIAL
            } else if processing(|s| s.status4k) {
                PROCESSING
            } else {
                UNKNOWN
            };
            m.add_plex_rating_key(o.rating_key.as_deref());
            save_media(app, &mut m, Some(&mut new_seasons)).await?;
            tracing::debug!(scanner = self.name, "Saved {}", o.title);
        }
        Ok(())
    }

    fn roll_up(
        &self,
        media: &Media,
        media_seasons: &[Season],
        scanned: &[ProcessableSeason],
        is4k: bool,
    ) -> i64 {
        let enabled = !is4k || self.enable4k_show;
        let counts = |s: &Season| match scanned.iter().find(|p| p.season_number == s.season_number)
        {
            Some(p) => p.total_episodes > 0,
            None => sst(s, is4k) != UNKNOWN,
        };
        let for_rollup: Vec<&Season> = media_seasons
            .iter()
            .filter(|s| s.season_number != 0)
            .filter(|s| counts(s))
            .collect();
        let all = !for_rollup.is_empty() && for_rollup.iter().all(|s| sst(s, is4k) == AVAILABLE);
        if all && enabled {
            AVAILABLE
        } else if enabled
            && media_seasons
                .iter()
                .any(|s| sst(s, is4k) == PARTIAL || sst(s, is4k) == AVAILABLE)
        {
            PARTIAL
        } else if (scanned.is_empty() && st(media, is4k) != DELETED)
            || media_seasons.iter().any(|s| sst(s, is4k) == PROCESSING)
        {
            PROCESSING
        } else if st(media, is4k) == DELETED {
            DELETED
        } else {
            UNKNOWN
        }
    }

    /// Declines approved requests for media that Radarr or Sonarr no longer has
    pub async fn decline_orphaned(&self, media: &Media, is4k: bool, reason: &str) {
        let requests: Vec<MediaRequest> = find_where(
            &self.app.db,
            r#""mediaId" = $1 AND "is4k" = $2 AND "status" = 2"#,
            &[json!(media.id), json!(is4k)],
        )
        .await
        .unwrap_or_default();
        for mut r in requests {
            r.status = RequestStatus::Declined as i64;
            let _ = save_request(&self.app, &mut r).await;
            tracing::info!(
                scanner = self.name,
                "Declined orphaned {} request {} for {} {reason}.",
                if media.is_movie() { "movie" } else { "series" },
                r.id,
                media.tmdb_id
            );
        }
    }

    /// Seerr's resolveStatusResets: decides, after a whole scan, which resets stand
    pub async fn resolve_status_resets(
        &self,
        abandoned: impl Fn(&Media, bool, Option<i64>) -> bool,
    ) {
        let app = &self.app;
        let resets: Vec<(i64, bool)> = self.status_resets.lock().unwrap().iter().cloned().collect();
        for (media_id, is4k) in resets {
            let Ok(Some(mut media)) = find::<Media>(&app.db, media_id).await else {
                continue;
            };
            if !abandoned(&media, is4k, None) {
                continue;
            }
            if media.is_movie() && st(&media, is4k) == PROCESSING {
                if is4k {
                    media.status4k = UNKNOWN
                } else {
                    media.status = UNKNOWN
                }
                let _ = save_media(app, &mut media, None).await;
            } else if st(&media, is4k) != UNKNOWN {
                continue;
            }
            self.decline_orphaned(&media, is4k, "reset to UNKNOWN after the Sonarr/Radarr entry went unmonitored with nothing downloaded").await;
        }
        let season_resets: Vec<((i64, bool), SeasonReset)> = self
            .season_resets
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for ((media_id, is4k), (numbers, scanned)) in season_resets {
            let Ok(Some(mut media)) = find::<Media>(&app.db, media_id).await else {
                continue;
            };
            let mut media_seasons = media.seasons(&app.db).await.unwrap_or_default();
            let mut abandoned_set = HashSet::new();
            let mut reset_season = false;
            for season in media_seasons.iter_mut() {
                if !numbers.contains(&season.season_number)
                    || !abandoned(&media, is4k, Some(season.season_number))
                {
                    continue;
                }
                if sst(season, is4k) == PROCESSING {
                    if is4k {
                        season.status4k = UNKNOWN
                    } else {
                        season.status = UNKNOWN
                    }
                    reset_season = true;
                } else if sst(season, is4k) != UNKNOWN {
                    continue;
                }
                abandoned_set.insert(season.season_number);
            }
            if abandoned_set.is_empty() {
                continue;
            }
            if reset_season {
                let rolled = self.roll_up(&media, &media_seasons, &scanned, is4k);
                if is4k {
                    media.status4k = rolled
                } else {
                    media.status = rolled
                }
            }
            let requests: Vec<MediaRequest> = find_where(
                &app.db,
                r#""mediaId" = $1 AND "is4k" = $2 AND "status" = 2"#,
                &[json!(media_id), json!(is4k)],
            )
            .await
            .unwrap_or_default();
            let mut with_seasons = Vec::new();
            for r in requests {
                let s = seasons_of(app, r.id).await;
                with_seasons.push((r, s));
            }
            let affected: Vec<usize> = with_seasons
                .iter()
                .enumerate()
                .filter(|(_, (_, s))| s.iter().any(|s| abandoned_set.contains(&s.season_number)))
                .map(|(i, _)| i)
                .collect();
            let to_decline: Vec<usize> = if st(&media, is4k) == UNKNOWN {
                (0..with_seasons.len()).collect()
            } else {
                affected
                    .iter()
                    .copied()
                    .filter(|i| {
                        with_seasons[*i]
                            .1
                            .iter()
                            .all(|s| abandoned_set.contains(&s.season_number))
                    })
                    .collect()
            };
            for i in &affected {
                if to_decline.contains(i) {
                    continue;
                }
                let (request, seasons) = &with_seasons[*i];
                let (removed, remaining): (Vec<_>, Vec<_>) = seasons
                    .iter()
                    .partition(|s| abandoned_set.contains(&s.season_number));
                for s in &removed {
                    let _ =
                        entity::delete::<crate::entity::season::SeasonRequest>(&app.db, s.id).await;
                }
                tracing::info!(
                    scanner = self.name,
                    "Removed season(s) {} from series request {} for {} after Sonarr stopped pursuing them.",
                    removed
                        .iter()
                        .map(|s| s.season_number.to_string())
                        .collect::<Vec<_>>()
                        .join(", "),
                    request.id,
                    media.tmdb_id
                );
                if remaining
                    .iter()
                    .all(|s| s.status == RequestStatus::Completed as i64)
                {
                    let mut r = request.clone();
                    r.status = RequestStatus::Completed as i64;
                    let _ = save_request(app, &mut r).await;
                }
            }
            if reset_season {
                let _ = save_media(app, &mut media, Some(&mut media_seasons)).await;
            }
            for i in to_decline {
                let mut r = with_seasons[i].0.clone();
                r.status = RequestStatus::Declined as i64;
                let _ = save_request(app, &mut r).await;
                tracing::info!(
                    scanner = self.name,
                    "Declined orphaned series request {} for {} after Sonarr stopped pursuing its requested seasons.",
                    r.id,
                    media.tmdb_id
                );
            }
        }
    }
}

/// A series from TMDB for a scan, switched to TVDB when that is chosen
pub async fn tv_for_scan(
    app: &AppRef,
    tmdb_id: Option<i64>,
    tvdb_id: Option<i64>,
) -> anyhow::Result<Value> {
    let tmdb = crate::metadata::tmdb(app);
    let show = match (tmdb_id, tvdb_id) {
        (Some(id), _) => tmdb.tv_for_scan(id).await?,
        (None, Some(id)) => tmdb.show_by_tvdb_for_scan(id).await?,
        _ => anyhow::bail!("No ID provided"),
    };
    with_provider(app, show).await
}

/// The same series from TVDB when that is chosen for this kind of series
pub async fn with_provider(app: &AppRef, show: Value) -> anyhow::Result<Value> {
    let kind = if crate::metadata::is_anime(&show) {
        "anime"
    } else {
        "tv"
    };
    if app.settings.str(&format!("/metadataSettings/{kind}")) == "tvdb" {
        let id = show["id"].as_i64().unwrap_or(0);
        return crate::servers::tvdb::Tvdb::new(&app.http, crate::metadata::tmdb(app))
            .tv(id, None)
            .await;
    }
    Ok(show)
}

/// Seasons a series has, leaving out specials unless they are turned on
pub fn series_seasons(app: &AppRef, show: &Value) -> Vec<Value> {
    let specials = app.settings.bool("/main/enableSpecialEpisodes");
    show["seasons"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter(|s| specials || s["season_number"].as_i64() != Some(0))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// A time from seconds since 1970, as stored
pub fn from_unix(seconds: i64) -> Option<String> {
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()
        .map(crate::db::format_time)
}

/// A time from an ISO text, as stored
pub fn from_iso(text: &str) -> Option<String> {
    time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(crate::db::format_time)
}

pub static PLEX_FULL: Scanner = Scanner::new("Plex Scan", ("currentLibrary", "libraries"));
pub static PLEX_RECENT: Scanner = Scanner::new("Plex Scan", ("currentLibrary", "libraries"));
pub static JELLYFIN_FULL: Scanner = Scanner::new("Jellyfin Sync", ("currentLibrary", "libraries"));
pub static JELLYFIN_RECENT: Scanner =
    Scanner::new("Jellyfin Sync", ("currentLibrary", "libraries"));
pub static RADARR: Scanner = Scanner::new("Radarr Scan", ("currentServer", "servers"));
pub static SONARR: Scanner = Scanner::new("Sonarr Scan", ("currentServer", "servers"));

/// Radarr or Sonarr servers once each, as Seerr's uniqWith
pub fn unique_servers(list: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for s in list.as_array().cloned().unwrap_or_default() {
        if !out.iter().any(|o| {
            o["hostname"] == s["hostname"] && o["port"] == s["port"] && o["baseUrl"] == s["baseUrl"]
        }) {
            out.push(s);
        }
    }
    out
}
