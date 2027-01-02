//! Scheduled jobs with Seerr's names, ids and schedules (settings.jobs).

use std::sync::Mutex;

use chrono::{DateTime, Local};
use serde_json::{Value, json};

use crate::settings::MediaServerType;
use crate::state::AppRef;

pub mod blocklisted_tags;
pub mod cron;
pub mod watchlist;

use cron::Cron;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JobId {
    PlexRecentlyAddedScan,
    PlexFullScan,
    PlexRefreshToken,
    PlexWatchlistSync,
    JellyfinRecentlyAddedScan,
    JellyfinFullScan,
    RadarrScan,
    SonarrScan,
    AvailabilitySync,
    DownloadSync,
    DownloadSyncReset,
    ImageCacheCleanup,
    ProcessBlocklistedTags,
    BookSync,
}

use JobId::*;

const ALL: [JobId; 14] = [
    PlexRecentlyAddedScan,
    PlexFullScan,
    PlexRefreshToken,
    PlexWatchlistSync,
    JellyfinRecentlyAddedScan,
    JellyfinFullScan,
    RadarrScan,
    SonarrScan,
    AvailabilitySync,
    DownloadSync,
    DownloadSyncReset,
    ImageCacheCleanup,
    ProcessBlocklistedTags,
    BookSync,
];

impl JobId {
    pub fn id(self) -> &'static str {
        match self {
            PlexRecentlyAddedScan => "plex-recently-added-scan",
            PlexFullScan => "plex-full-scan",
            PlexRefreshToken => "plex-refresh-token",
            PlexWatchlistSync => "plex-watchlist-sync",
            JellyfinRecentlyAddedScan => "jellyfin-recently-added-scan",
            JellyfinFullScan => "jellyfin-full-scan",
            RadarrScan => "radarr-scan",
            SonarrScan => "sonarr-scan",
            AvailabilitySync => "availability-sync",
            DownloadSync => "download-sync",
            DownloadSyncReset => "download-sync-reset",
            ImageCacheCleanup => "image-cache-cleanup",
            ProcessBlocklistedTags => "process-blocklisted-tags",
            BookSync => "book-sync",
        }
    }

    pub fn from_id(id: &str) -> Option<JobId> {
        ALL.into_iter().find(|j| j.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            PlexRecentlyAddedScan => "Plex Recently Added Scan",
            PlexFullScan => "Plex Full Library Scan",
            PlexRefreshToken => "Plex Refresh Token",
            PlexWatchlistSync => "Plex Watchlist Sync",
            JellyfinRecentlyAddedScan => "Jellyfin Recently Added Scan",
            JellyfinFullScan => "Jellyfin Full Library Scan",
            RadarrScan => "Radarr Scan",
            SonarrScan => "Sonarr Scan",
            AvailabilitySync => "Media Availability Sync",
            DownloadSync => "Download Sync",
            DownloadSyncReset => "Download Sync Reset",
            ImageCacheCleanup => "Image Cache Cleanup",
            ProcessBlocklistedTags => "Process Blocklisted Tags",
            BookSync => "Audiobook Request Sync",
        }
    }

    fn kind(self) -> &'static str {
        match self {
            DownloadSync | DownloadSyncReset => "command",
            _ => "process",
        }
    }

    fn interval(self) -> &'static str {
        match self {
            PlexRecentlyAddedScan | PlexWatchlistSync | JellyfinRecentlyAddedScan | BookSync => {
                "minutes"
            }
            PlexRefreshToken => "fixed",
            DownloadSync => "seconds",
            ProcessBlocklistedTags => "days",
            _ => "hours",
        }
    }

    pub fn running(self) -> bool {
        use std::sync::atomic::Ordering;
        match self {
            PlexRecentlyAddedScan => crate::scanners::plex::scanner(true).running(),
            PlexFullScan => crate::scanners::plex::scanner(false).running(),
            JellyfinRecentlyAddedScan => crate::scanners::jellyfin::scanner(true).running(),
            JellyfinFullScan => crate::scanners::jellyfin::scanner(false).running(),
            RadarrScan => crate::scanners::RADARR.running(),
            SonarrScan => crate::scanners::SONARR.running(),
            AvailabilitySync => crate::availability::RUNNING.load(Ordering::SeqCst),
            ProcessBlocklistedTags => blocklisted_tags::running(),
            BookSync => crate::books::sync::RUNNING.load(Ordering::SeqCst),
            _ => false,
        }
    }

    /// Stops the job if it can be stopped; returns whether it has a way to stop
    pub fn cancel(self) {
        match self {
            PlexRecentlyAddedScan => crate::scanners::plex::scanner(true).cancel(),
            PlexFullScan => crate::scanners::plex::scanner(false).cancel(),
            JellyfinRecentlyAddedScan => crate::scanners::jellyfin::scanner(true).cancel(),
            JellyfinFullScan => crate::scanners::jellyfin::scanner(false).cancel(),
            RadarrScan => crate::scanners::RADARR.cancel(),
            SonarrScan => crate::scanners::SONARR.cancel(),
            AvailabilitySync => crate::availability::cancel(),
            ProcessBlocklistedTags => blocklisted_tags::cancel(),
            _ => {}
        }
    }

    /// Starts the job's work in the background, as node-schedule does
    pub fn invoke(self, app: &AppRef) {
        let app = app.clone();
        let label = "Jobs";
        tokio::spawn(async move {
            match self {
                PlexRecentlyAddedScan => {
                    tracing::info!(label, "Starting scheduled job: Plex Recently Added Scan");
                    crate::scanners::plex::run(&app, true).await
                }
                PlexFullScan => {
                    tracing::info!(label, "Starting scheduled job: Plex Full Library Scan");
                    crate::scanners::plex::run(&app, false).await
                }
                PlexRefreshToken => {
                    tracing::info!(label, "Starting scheduled job: Plex Refresh Token");
                    refresh_tokens(&app).await
                }
                PlexWatchlistSync => {
                    tracing::info!(label, "Starting scheduled job: Plex Watchlist Sync");
                    watchlist::sync(&app).await
                }
                JellyfinRecentlyAddedScan => {
                    tracing::info!(
                        label,
                        "Starting scheduled job: Jellyfin Recently Added Scan"
                    );
                    crate::scanners::jellyfin::run(&app, true).await
                }
                JellyfinFullScan => {
                    tracing::info!(label, "Starting scheduled job: Jellyfin Full Scan");
                    crate::scanners::jellyfin::run(&app, false).await
                }
                RadarrScan => {
                    tracing::info!(label, "Starting scheduled job: Radarr Scan");
                    crate::scanners::radarr::run(&app).await
                }
                SonarrScan => {
                    tracing::info!(label, "Starting scheduled job: Sonarr Scan");
                    crate::scanners::sonarr::run(&app).await
                }
                AvailabilitySync => {
                    tracing::info!(label, "Starting scheduled job: Media Availability Sync");
                    crate::availability::run(&app).await
                }
                DownloadSync => {
                    tracing::debug!(label, "Starting scheduled job: Download Sync");
                    crate::downloads::update(&app).await
                }
                DownloadSyncReset => {
                    tracing::info!(label, "Starting scheduled job: Download Sync Reset");
                    crate::downloads::reset()
                }
                ImageCacheCleanup => {
                    tracing::info!(label, "Starting scheduled job: Image Cache Cleanup");
                    for key in ["tmdb", "tvdb", "avatar"] {
                        let deleted =
                            crate::imageproxy::ImageProxy::clear_expired(&app.config, key).await;
                        tracing::info!(
                            label = "Image Cache",
                            "Cleared {deleted} stale image(s) from cache '{key}'"
                        );
                    }
                }
                ProcessBlocklistedTags => {
                    tracing::info!(label, "Starting scheduled job: Process Blocklisted Tags");
                    blocklisted_tags::run(&app).await
                }
                BookSync => {
                    tracing::debug!(label, "Starting scheduled job: Audiobook Request Sync");
                    crate::books::sync::run(&app).await
                }
            }
        });
    }
}

struct Scheduled {
    job: JobId,
    schedule: String,
    next: Option<DateTime<Local>>,
    timer: Option<tokio::task::JoinHandle<()>>,
}

static JOBS: Mutex<Vec<Scheduled>> = Mutex::new(Vec::new());

/// Which jobs exist for this media server, in Seerr's order
fn jobs_for(server: MediaServerType) -> Vec<JobId> {
    let mut list = match server {
        MediaServerType::Plex => vec![
            PlexRecentlyAddedScan,
            PlexFullScan,
            PlexRefreshToken,
            PlexWatchlistSync,
        ],
        MediaServerType::Jellyfin | MediaServerType::Emby => {
            vec![JellyfinRecentlyAddedScan, JellyfinFullScan]
        }
        MediaServerType::NotConfigured => vec![],
    };
    list.extend([
        RadarrScan,
        SonarrScan,
        AvailabilitySync,
        DownloadSync,
        DownloadSyncReset,
        ImageCacheCleanup,
        ProcessBlocklistedTags,
        BookSync,
    ]);
    list
}

fn timer(app: &AppRef, job: JobId, cron: Cron) -> tokio::task::JoinHandle<()> {
    let app = app.clone();
    tokio::spawn(async move {
        loop {
            let Some(next) = cron.next() else { return };
            set_next(job, Some(next));
            let wait = (next - Local::now()).to_std().unwrap_or_default();
            tokio::time::sleep(wait).await;
            // The clock may have been changed while waiting
            if Local::now() + chrono::Duration::milliseconds(500) < next {
                continue;
            }
            job.invoke(&app);
        }
    })
}

fn set_next(job: JobId, next: Option<DateTime<Local>>) {
    if let Some(s) = JOBS.lock().unwrap().iter_mut().find(|s| s.job == job) {
        s.next = next;
    }
}

/// (Re)starts every job from the settings, as Seerr's startJobs
pub fn start(app: &AppRef) {
    let mut jobs = JOBS.lock().unwrap();
    for s in jobs.drain(..) {
        if let Some(t) = s.timer {
            t.abort();
        }
    }
    for job in jobs_for(app.settings.media_server()) {
        let schedule = app.settings.str(&format!("/jobs/{}/schedule", job.id()));
        let cron = Cron::parse(&schedule);
        if cron.is_none() {
            tracing::error!(
                label = "Jobs",
                "The schedule of {} is not valid: {schedule}",
                job.name()
            );
        }
        let next = cron.as_ref().and_then(Cron::next);
        let timer = cron.map(|c| timer(app, job, c));
        jobs.push(Scheduled {
            job,
            schedule,
            next,
            timer,
        });
    }
    tracing::info!(label = "Jobs", "Scheduled jobs loaded");
}

fn job_json(s: &Scheduled) -> Value {
    json!({
        "id": s.job.id(),
        "name": s.job.name(),
        "type": s.job.kind(),
        "interval": s.job.interval(),
        "cronSchedule": s.schedule,
        "nextExecutionTime": s.next.map(|n| n.with_timezone(&chrono::Local).format("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string()),
        "running": s.job.running(),
    })
}

pub fn list() -> Vec<Value> {
    JOBS.lock().unwrap().iter().map(job_json).collect()
}

pub fn get(id: &str) -> Option<Value> {
    JOBS.lock()
        .unwrap()
        .iter()
        .find(|s| s.job.id() == id)
        .map(job_json)
}

/// Runs a job now; None when there is no such job
pub fn run_now(app: &AppRef, id: &str) -> Option<Value> {
    let job = JOBS
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.job.id() == id)
        .map(|s| s.job)?;
    job.invoke(app);
    get(id)
}

pub fn cancel(id: &str) -> Option<Value> {
    let job = JOBS
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.job.id() == id)
        .map(|s| s.job)?;
    job.cancel();
    get(id)
}

pub enum Reschedule {
    NotFound,
    Invalid,
    Done(Value),
}

/// Changes a job's schedule and saves it in the settings
pub async fn reschedule(app: &AppRef, id: &str, schedule: &str) -> Reschedule {
    let Some(job) = JOBS
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.job.id() == id)
        .map(|s| s.job)
    else {
        return Reschedule::NotFound;
    };
    let Some(cron) = Cron::parse(schedule) else {
        return Reschedule::Invalid;
    };
    let key = job.id().to_string();
    let text = schedule.to_string();
    if app
        .settings
        .update(|v| v["jobs"][&key]["schedule"] = json!(text))
        .await
        .is_err()
    {
        return Reschedule::Invalid;
    }
    {
        let mut jobs = JOBS.lock().unwrap();
        if let Some(s) = jobs.iter_mut().find(|s| s.job == job) {
            if let Some(t) = s.timer.take() {
                t.abort();
            }
            s.schedule = schedule.to_string();
            s.next = cron.next();
            s.timer = Some(timer(app, job, cron));
        }
    }
    match get(id) {
        Some(v) => Reschedule::Done(v),
        None => Reschedule::NotFound,
    }
}

/// Plex Refresh Token: asks plex.tv about every saved Plex token so they stay valid
pub async fn refresh_tokens(app: &AppRef) {
    let users = crate::user::User::list(&app.db, r#"WHERE "plexToken" != ''"#, &[])
        .await
        .unwrap_or_default();
    for user in users {
        let Some(token) = user.plex_token.as_deref().filter(|t| !t.is_empty()) else {
            tracing::error!(
                label = "Plex Refresh Token",
                "Plex token not found for user {}",
                user.id
            );
            continue;
        };
        let client = crate::servers::plextv::PlexTv::new(&app.http, token);
        tokio::spawn(async move {
            let _ = client.ping().await;
        });
    }
}
