//! Media Availability Sync: marks titles and seasons as deleted when neither the
//! media server nor Radarr/Sonarr has them any more (Seerr's availabilitySync).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::entity::media::{Media, MediaStatus};
use crate::entity::media_request::MediaRequest;
use crate::entity::season::Season;
use crate::entity::{find_one, select};
use crate::requests::save_media;
use crate::servers::jellyfin::Jellyfin;
use crate::servers::plex::Plex;
use crate::servers::servarr::Servarr;
use crate::settings::MediaServerType;
use crate::state::AppRef;
use crate::user::User;

pub static RUNNING: AtomicBool = AtomicBool::new(false);

const PAGE: i64 = 50;
const AVAILABLE: i64 = MediaStatus::Available as i64;
const PARTIAL: i64 = MediaStatus::PartiallyAvailable as i64;
const DELETED: i64 = MediaStatus::Deleted as i64;

pub fn cancel() {
    RUNNING.store(false, Ordering::SeqCst);
}

#[derive(Clone, Copy, PartialEq)]
enum Probe {
    Exists,
    Missing,
    Error,
}

struct Sync {
    app: AppRef,
    kind: MediaServerType,
    plex: Option<Plex>,
    jellyfin: Option<Jellyfin>,
    radarr: Vec<Value>,
    sonarr: Vec<Value>,
    enable4k_movie: bool,
    enable4k_show: bool,
    plex_seasons: HashMap<String, Vec<Value>>,
    plex_episodes: HashMap<String, (bool, bool)>,
    plex_metadata: HashMap<String, Value>,
    plex_probes: HashMap<String, Probe>,
    jellyfin_seasons: HashMap<String, Vec<Value>>,
    jellyfin_episodes: HashMap<String, bool>,
    sonarr_seasons: HashMap<String, Vec<Value>>,
}

fn st(media: &Media, is4k: bool) -> i64 {
    if is4k { media.status4k } else { media.status }
}

fn sst(season: &Season, is4k: bool) -> i64 {
    if is4k { season.status4k } else { season.status }
}

fn shown(status: i64) -> bool {
    status == AVAILABLE || status == PARTIAL
}

fn width(m: &Value) -> i64 {
    m["width"].as_i64().unwrap_or(0)
}

pub async fn run(app: &AppRef) {
    RUNNING.store(true, Ordering::SeqCst);
    let kind = app.settings.media_server();
    let radarr = app
        .settings
        .value("/radarr")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let sonarr = app
        .settings
        .value("/sonarr")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut sync = Sync {
        app: app.clone(),
        kind,
        plex: None,
        jellyfin: None,
        enable4k_movie: radarr.iter().any(|s| s["is4k"].as_bool() == Some(true)),
        enable4k_show: sonarr.iter().any(|s| s["is4k"].as_bool() == Some(true)),
        radarr,
        sonarr,
        plex_seasons: HashMap::new(),
        plex_episodes: HashMap::new(),
        plex_metadata: HashMap::new(),
        plex_probes: HashMap::new(),
        jellyfin_seasons: HashMap::new(),
        jellyfin_episodes: HashMap::new(),
        sonarr_seasons: HashMap::new(),
    };
    tracing::info!(label = "AvailabilitySync", "Starting availability sync...");
    if let Err(e) = sync.run().await {
        tracing::error!(
            label = "AvailabilitySync",
            "Failed to complete availability sync. {e}"
        );
    }
    RUNNING.store(false, Ordering::SeqCst);
}

impl Sync {
    async fn run(&mut self) -> anyhow::Result<()> {
        let app = self.app.clone();
        let admin = User::find(&app.db, 1).await?;
        match self.kind {
            MediaServerType::Plex => match admin
                .as_ref()
                .and_then(|a| a.plex_token.clone())
                .filter(|t| !t.is_empty())
            {
                Some(token) => {
                    self.plex = Some(Plex::new(
                        &app.http,
                        &app.settings.value("/plex"),
                        &token,
                        &app.settings.str("/clientId"),
                    ))
                }
                None => {
                    tracing::error!(label = "AvailabilitySync", "Plex admin is not configured.")
                }
            },
            MediaServerType::Jellyfin | MediaServerType::Emby => {
                let Some(admin) = admin else {
                    tracing::error!(
                        label = "AvailabilitySync",
                        "Jellyfin admin is not configured."
                    );
                    return Ok(());
                };
                let mut client = Jellyfin::new(
                    &app.http,
                    &app.settings.jellyfin_host(),
                    Some(&app.settings.str("/jellyfin/apiKey")),
                    admin.jellyfin_device_id.as_deref(),
                    self.kind,
                );
                client.set_user_id(Some(admin.jellyfin_user_id.clone().unwrap_or_default()));
                if let Err(e) = client.system_info().await {
                    tracing::error!(label = "AvailabilitySync", "Sync interrupted. {e}");
                    return Ok(());
                }
                self.jellyfin = Some(client);
            }
            MediaServerType::NotConfigured => {
                tracing::error!(label = "AvailabilitySync", "An admin is not configured.");
                return Ok(());
            }
        }
        let mut offset = 0;
        loop {
            let page: Vec<Media> = select(
                &app.db,
                r#"SELECT * FROM "media" WHERE "status" IN (4, 5) OR "status4k" IN (4, 5)
                   OR "id" IN (SELECT "mediaId" FROM "season" WHERE "status" IN (4, 5) OR "status4k" IN (4, 5))
                   ORDER BY "id" LIMIT $1 OFFSET $2"#,
                &[json!(PAGE), json!(offset)],
            )
            .await?;
            if page.is_empty() {
                break;
            }
            for mut media in page {
                if !RUNNING.load(Ordering::SeqCst) {
                    anyhow::bail!("Job aborted");
                }
                let mut seasons = media.seasons(&app.db).await?;
                if media.is_movie() {
                    self.check_movie(&mut media).await;
                } else {
                    self.check_show(&mut media, &mut seasons).await;
                }
            }
            offset += PAGE;
        }
        tracing::info!(label = "AvailabilitySync", "Availability sync complete.");
        Ok(())
    }

    fn jellyfin_like(&self) -> bool {
        self.kind.is_jellyfin_or_emby()
    }

    fn has_tier(media: &Media, seasons: &[Season], is4k: bool) -> bool {
        if media.is_movie() {
            return st(media, is4k) == AVAILABLE;
        }
        shown(st(media, is4k)) || seasons.iter().any(|s| shown(sst(s, is4k)))
    }

    async fn check_movie(&mut self, media: &mut Media) {
        let in_radarr = self.in_radarr(media, false).await;
        let in_radarr4k = self.in_radarr(media, true).await;
        let (mut exists, mut exists4k) = (in_radarr, in_radarr4k);
        if self.kind == MediaServerType::Plex {
            if Self::has_tier(media, &[], false) && self.in_plex(media, &[], false).await.0 {
                exists = true;
            }
            if Self::has_tier(media, &[], true) && self.in_plex(media, &[], true).await.0 {
                exists4k = true;
            }
        }
        if self.jellyfin_like() {
            if self.in_jellyfin(media, &[], false).await.0 {
                exists = true;
            }
            if self.in_jellyfin(media, &[], true).await.0 {
                exists4k = true;
            }
        }
        if !exists && media.status == AVAILABLE {
            self.media_updater(media, false).await;
        }
        if !exists4k && media.status4k == AVAILABLE {
            self.media_updater(media, true).await;
        }
    }

    async fn check_show(&mut self, media: &mut Media, seasons: &mut Vec<Season>) {
        let (mut in_plex, mut in_plex4k) = (false, false);
        let (mut plex_map, mut plex_map4k) = (BTreeMap::new(), BTreeMap::new());
        if self.kind == MediaServerType::Plex {
            if Self::has_tier(media, seasons, false) {
                (in_plex, plex_map) = self.in_plex(media, seasons, false).await;
            }
            if Self::has_tier(media, seasons, true) {
                (in_plex4k, plex_map4k) = self.in_plex(media, seasons, true).await;
            }
        }
        let (in_jellyfin, jellyfin_map) = self.in_jellyfin(media, seasons, false).await;
        let (in_jellyfin4k, jellyfin_map4k) = self.in_jellyfin(media, seasons, true).await;
        let (in_sonarr, sonarr_map) = self.in_sonarr(media, seasons, false).await;
        let (in_sonarr4k, sonarr_map4k) = self.in_sonarr(media, seasons, true).await;
        let plex = self.kind == MediaServerType::Plex;
        let exists = if plex {
            in_plex || in_sonarr
        } else {
            self.jellyfin_like() && (in_jellyfin || in_sonarr)
        };
        let exists4k = if plex {
            in_plex4k || in_sonarr4k
        } else {
            self.jellyfin_like() && (in_jellyfin4k || in_sonarr4k)
        };
        let mut finals: [BTreeMap<i64, bool>; 2] = [BTreeMap::new(), BTreeMap::new()];
        for (i, is4k) in [false, true].into_iter().enumerate() {
            for s in seasons.iter().filter(|s| shown(sst(s, is4k))) {
                finals[i].insert(s.season_number, false);
            }
            let server_map = if plex {
                if is4k { &plex_map4k } else { &plex_map }
            } else if is4k {
                &jellyfin_map4k
            } else {
                &jellyfin_map
            };
            finals[i].extend(server_map.iter().map(|(k, v)| (*k, *v)));
            finals[i].extend(
                (if is4k { &sonarr_map4k } else { &sonarr_map })
                    .iter()
                    .map(|(k, v)| (*k, *v)),
            );
        }
        let tmdb = crate::metadata::tmdb(&self.app);
        let show = if media.tmdb_id != 0 {
            tmdb.tv_for_scan(media.tmdb_id).await.ok()
        } else if let Some(tvdb) = media.tvdb_id {
            tmdb.show_by_tvdb_for_scan(tvdb).await.ok()
        } else {
            None
        };
        if let Some(show) = show {
            for s in seasons.iter().filter(|s| s.season_number != 0) {
                let episodes = show["seasons"]
                    .as_array()
                    .and_then(|l| {
                        l.iter()
                            .find(|x| x["season_number"].as_i64() == Some(s.season_number))
                    })
                    .and_then(|x| x["episode_count"].as_i64())
                    .unwrap_or(0);
                if episodes > 0 {
                    for f in finals.iter_mut() {
                        f.entry(s.season_number).or_insert(false);
                    }
                }
            }
        } else {
            tracing::debug!(
                label = "AvailabilitySync",
                "Failure retrieving the TMDB show for media {}",
                media.tmdb_id
            );
        }
        for (i, is4k) in [false, true].into_iter().enumerate() {
            let exists = if is4k { exists4k } else { exists };
            if !exists && (shown(st(media, is4k)) || seasons.iter().any(|s| shown(sst(s, is4k)))) {
                self.media_updater(media, is4k).await;
            }
            if finals[i].values().any(|v| !v) {
                self.season_updater(media, seasons, &finals[i], is4k).await;
            }
        }
    }

    async fn media_updater(&mut self, media: &mut Media, is4k: bool) {
        let app = self.app.clone();
        let request: Option<MediaRequest> = find_one(
            &app.db,
            r#""mediaId" = $1 AND "is4k" = $2 AND "status" = 2"#,
            &[json!(media.id), json!(is4k)],
        )
        .await
        .unwrap_or(None);
        let processing = request.is_some();
        if is4k {
            media.status4k = DELETED;
        } else {
            media.status = DELETED;
        }
        if !processing {
            if is4k {
                media.service_id4k = None;
                media.external_service_id4k = None;
                media.external_service_slug4k = None;
            } else {
                media.service_id = None;
                media.external_service_id = None;
                media.external_service_slug = None;
            }
            match self.kind {
                MediaServerType::Plex => {
                    if is4k {
                        media.rating_key4k = None
                    } else {
                        media.rating_key = None
                    }
                }
                MediaServerType::Jellyfin | MediaServerType::Emby => {
                    if is4k {
                        media.jellyfin_media_id4k = None
                    } else {
                        media.jellyfin_media_id = None
                    }
                }
                MediaServerType::NotConfigured => {}
            }
        }
        let what = if media.is_movie() { "movie" } else { "show" };
        match save_media(&app, media, None).await {
            Ok(()) => tracing::info!(
                label = "AvailabilitySync",
                "The {}{what} [TMDB ID {}] was not found in any {} and {} instance. Status will be changed to deleted.",
                if is4k { "4K " } else { "non-4K " },
                media.tmdb_id,
                if is4k { "4K" } else { "non-4K" },
                self.kind.name()
            ),
            Err(e) => tracing::debug!(
                label = "AvailabilitySync",
                "Failure updating the {what} [TMDB ID {}]. {e}",
                media.tmdb_id
            ),
        }
    }

    async fn season_updater(
        &mut self,
        media: &mut Media,
        seasons: &mut Vec<Season>,
        map: &BTreeMap<i64, bool>,
        is4k: bool,
    ) {
        let pending: Vec<i64> = map.iter().filter(|(_, v)| !**v).map(|(k, _)| *k).collect();
        let non_special = pending.iter().filter(|k| **k != 0).count();
        for s in seasons.iter_mut() {
            if pending.contains(&s.season_number) && shown(sst(s, is4k)) {
                if is4k {
                    s.status4k = DELETED
                } else {
                    s.status = DELETED
                }
            }
        }
        if non_special > 0 && st(media, is4k) == AVAILABLE {
            if is4k {
                media.status4k = PARTIAL
            } else {
                media.status = PARTIAL
            }
        }
        media.last_season_change = crate::db::now();
        let app = self.app.clone();
        match save_media(&app, media, Some(seasons)).await {
            Ok(()) => tracing::info!(
                label = "AvailabilitySync",
                "The {}season(s) {} [TMDB ID {}] was not found in any {} and {} instance. Status will be changed to deleted.",
                if is4k { "4K " } else { "non-4K " },
                pending
                    .iter()
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                media.tmdb_id,
                if is4k { "4K" } else { "non-4K" },
                self.kind.name()
            ),
            Err(e) => tracing::debug!(
                label = "AvailabilitySync",
                "Failure updating season(s) of [TMDB ID {}]. {e}",
                media.tmdb_id
            ),
        }
    }

    fn servarr(&self, server: &Value, radarr: bool) -> Servarr {
        let timeout = self.app.settings.i64("/network/apiRequestTimeout");
        if radarr {
            Servarr::radarr(&self.app.http, server, timeout)
        } else {
            Servarr::sonarr(&self.app.http, server, timeout)
        }
    }

    async fn in_radarr(&self, media: &Media, is4k: bool) -> bool {
        let same_server_both = self.radarr.iter().any(|a| {
            self.radarr.iter().any(|b| {
                a["is4k"] != b["is4k"] && a["hostname"] == b["hostname"] && a["port"] == b["port"]
            })
        });
        for server in self
            .radarr
            .iter()
            .filter(|s| s["is4k"].as_bool().unwrap_or(false) == is4k)
        {
            let client = self.servarr(server, true);
            let id = if is4k {
                media.external_service_id4k
            } else {
                media.external_service_id
            };
            let movie = match id {
                Some(id) => match client.movie(id).await {
                    Ok(m) => Some(m),
                    Err(e) => {
                        if !e.to_string().contains("404") {
                            return true;
                        }
                        continue;
                    }
                },
                None => None,
            };
            let Some(movie) = movie else { continue };
            if movie["tmdbId"].as_i64() != Some(media.tmdb_id) {
                continue;
            }
            if movie["hasFile"].as_bool() == Some(true) {
                let resolution: Vec<&str> = movie["movieFile"]["mediaInfo"]["resolution"]
                    .as_str()
                    .map(|r| r.split('x').collect())
                    .unwrap_or_default();
                let is4k_movie = resolution.len() == 2
                    && resolution[0].trim().parse::<f64>().unwrap_or(0.0) >= 2000.0;
                let exists = if same_server_both && resolution.len() == 2 {
                    if is4k { is4k_movie } else { !is4k_movie }
                } else {
                    true
                };
                if exists {
                    return true;
                }
            }
        }
        false
    }

    async fn in_sonarr(
        &mut self,
        media: &Media,
        seasons: &[Season],
        is4k: bool,
    ) -> (bool, BTreeMap<i64, bool>) {
        let mut exists = false;
        let mut prevent = false;
        let id = if is4k {
            media.external_service_id4k
        } else {
            media.external_service_id
        };
        let servers: Vec<Value> = self
            .sonarr
            .iter()
            .filter(|s| s["is4k"].as_bool().unwrap_or(false) == is4k)
            .cloned()
            .collect();
        for server in &servers {
            let Some(id) = id else { continue };
            match self.servarr(server, false).series_by_id(id).await {
                Ok(series) => {
                    if media.tvdb_id.is_some() && series["tvdbId"].as_i64() != media.tvdb_id {
                        continue;
                    }
                    self.sonarr_seasons.insert(
                        format!("{}-{id}", server["id"]),
                        series["seasons"].as_array().cloned().unwrap_or_default(),
                    );
                    if series["statistics"]["episodeFileCount"]
                        .as_i64()
                        .unwrap_or(0)
                        > 0
                    {
                        exists = true;
                    }
                }
                Err(e) => {
                    if !e.to_string().contains("404") {
                        exists = true;
                        prevent = true;
                    }
                }
            }
        }
        let mut map = BTreeMap::new();
        if !prevent {
            for s in seasons.iter().filter(|s| shown(sst(s, is4k))) {
                let found = servers.iter().any(|server| {
                    let Some(id) = id else { return false };
                    self.sonarr_seasons
                        .get(&format!("{}-{id}", server["id"]))
                        .is_some_and(|list| {
                            list.iter().any(|x| {
                                x["seasonNumber"].as_i64() == Some(s.season_number)
                                    && x["statistics"]["episodeFileCount"].as_i64().unwrap_or(0) > 0
                            })
                        })
                });
                if found {
                    map.insert(s.season_number, true);
                }
            }
        }
        (exists, map)
    }

    // Plex

    async fn drop_rating_key(&self, media: &mut Media, key: &str) {
        let keys = media.plex_rating_keys();
        if !keys.iter().any(|k| k == key) {
            return;
        }
        let kept: Vec<String> = keys.into_iter().filter(|k| k != key).collect();
        media.plex_rating_keys = Some(serde_json::to_string(&kept).unwrap_or_else(|_| "[]".into()));
        let _ = save_media(&self.app, media, None).await;
    }

    async fn probe(&mut self, media: &Media, key: &str) -> Probe {
        if let Some(p) = self.plex_probes.get(key) {
            return *p;
        }
        let Some(plex) = &self.plex else {
            self.plex_probes.insert(key.into(), Probe::Error);
            return Probe::Error;
        };
        let result = match plex.metadata(key, false).await {
            Ok(m) if !m.is_null() => {
                if !media.is_movie() {
                    let children = plex.children(key).await.unwrap_or_default();
                    self.plex_seasons.insert(key.into(), children);
                }
                self.plex_metadata.insert(key.into(), m);
                Probe::Exists
            }
            Ok(_) => Probe::Error,
            Err(e) if e.to_string().contains("answered 404") => {
                self.plex_seasons.insert(key.into(), Vec::new());
                Probe::Missing
            }
            Err(e) => {
                tracing::debug!(
                    label = "AvailabilitySync",
                    "Plex could not be asked about rating key {key}. {e}"
                );
                Probe::Error
            }
        };
        self.plex_probes.insert(key.into(), result);
        result
    }

    fn season_has_tier(&self, versions: &[Value], is4k: bool) -> bool {
        if is4k {
            versions.iter().any(|m| width(m) >= 2000)
        } else if self.enable4k_show {
            versions.iter().any(|m| width(m) < 2000)
        } else {
            !versions.is_empty()
        }
    }

    /// Checks a season's episodes and remembers the answer for both tiers
    async fn season_episodes(&mut self, season_key: &str, is4k: bool) -> Option<(bool, bool)> {
        let episodes = match &self.plex {
            Some(plex) => plex.children(season_key).await.ok()?,
            None => Vec::new(),
        };
        let verified = episodes.is_empty()
            || episodes
                .iter()
                .all(|e| e["Media"].as_array().is_some_and(|m| !m.is_empty()));
        let versions: Vec<Value> = episodes
            .iter()
            .flat_map(|e| e["Media"].as_array().cloned().unwrap_or_default())
            .collect();
        let exists = self.season_has_tier(&versions, is4k);
        let (this, other) = (
            format!("{}-{season_key}", if is4k { "4k" } else { "std" }),
            format!("{}-{season_key}", if is4k { "std" } else { "4k" }),
        );
        self.plex_episodes.insert(this, (exists, verified));
        if !self.plex_episodes.contains_key(&other) {
            let other_exists = self.season_has_tier(&versions, !is4k);
            self.plex_episodes.insert(other, (other_exists, verified));
        }
        Some((exists, verified))
    }

    async fn key_has_tier(&mut self, key: &str, is4k: bool) -> (bool, bool) {
        let seasons = self.plex_seasons.get(key).cloned().unwrap_or_default();
        if seasons.is_empty() {
            return (false, false);
        }
        let mut verified = true;
        for season in seasons {
            let season_key = season["ratingKey"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| season["ratingKey"].to_string());
            let cache_key = format!("{}-{season_key}", if is4k { "4k" } else { "std" });
            if let Some((exists, ok)) = self.plex_episodes.get(&cache_key).copied() {
                if !ok {
                    verified = false;
                }
                if exists {
                    return (true, verified);
                }
                continue;
            }
            match self.season_episodes(&season_key, is4k).await {
                Some((exists, ok)) => {
                    if !ok {
                        verified = false;
                    }
                    if exists {
                        return (true, verified);
                    }
                }
                None => verified = false,
            }
        }
        (false, verified)
    }

    async fn in_plex(
        &mut self,
        media: &mut Media,
        seasons: &[Season],
        is4k: bool,
    ) -> (bool, BTreeMap<i64, bool>) {
        let mut exists = false;
        for key in media.plex_rating_keys() {
            match self.probe(media, &key).await {
                Probe::Missing => {
                    self.drop_rating_key(media, &key).await;
                    continue;
                }
                Probe::Error => {
                    exists = true;
                    continue;
                }
                Probe::Exists => {}
            }
            if media.is_movie() {
                if !exists {
                    let versions = self
                        .plex_metadata
                        .get(&key)
                        .and_then(|m| m["Media"].as_array().cloned())
                        .unwrap_or_default();
                    let found = if is4k {
                        versions.is_empty() || versions.iter().any(|m| width(m) >= 2000)
                    } else {
                        !self.enable4k_movie
                            || versions.is_empty()
                            || versions.iter().any(|m| width(m) < 2000)
                    };
                    if found {
                        exists = true;
                    }
                }
                continue;
            }
            if !is4k && !self.enable4k_show {
                exists = true;
                continue;
            }
            if exists {
                continue;
            }
            let (has, verified) = self.key_has_tier(&key, is4k).await;
            if has || !verified {
                exists = true;
            }
        }
        let mut map = BTreeMap::new();
        if !media.is_movie() {
            for s in seasons.iter().filter(|s| shown(sst(s, is4k))) {
                if self.season_in_plex(media, s.season_number, is4k).await {
                    map.insert(s.season_number, true);
                }
            }
        }
        (exists, map)
    }

    async fn season_in_plex(&mut self, media: &mut Media, number: i64, is4k: bool) -> bool {
        let mut saw_error = false;
        for key in media.plex_rating_keys() {
            if !self.plex_seasons.contains_key(&key) {
                match self.probe(media, &key).await {
                    Probe::Missing => {
                        self.drop_rating_key(media, &key).await;
                        continue;
                    }
                    Probe::Error => {
                        saw_error = true;
                        continue;
                    }
                    Probe::Exists => {}
                }
            }
            let Some(meta) = self.plex_seasons.get(&key).and_then(|l| {
                l.iter()
                    .find(|s| s["index"].as_i64() == Some(number))
                    .cloned()
            }) else {
                continue;
            };
            let season_key = meta["ratingKey"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| meta["ratingKey"].to_string());
            let cache_key = format!("{}-{season_key}", if is4k { "4k" } else { "std" });
            if let Some((exists, verified)) = self.plex_episodes.get(&cache_key).copied() {
                if exists || !verified {
                    return true;
                }
                continue;
            }
            match self.season_episodes(&season_key, is4k).await {
                Some((exists, verified)) => {
                    if exists || !verified {
                        return true;
                    }
                }
                None => {
                    self.plex_episodes.insert(cache_key, (true, true));
                    return true;
                }
            }
        }
        saw_error
    }

    // Jellyfin and Emby

    async fn in_jellyfin(
        &mut self,
        media: &Media,
        seasons: &[Season],
        is4k: bool,
    ) -> (bool, BTreeMap<i64, bool>) {
        let mut exists = false;
        let mut prevent = false;
        let key = if is4k {
            media.jellyfin_media_id4k.clone()
        } else {
            media.jellyfin_media_id.clone()
        };
        if let (Some(key), Some(client)) = (key.as_deref(), &self.jellyfin) {
            let result = async {
                let item = match client.item(key).await {
                    Ok(i) => i,
                    Err(e) if e.status() == 500 => None,
                    Err(e) => return Err(e),
                };
                if !media.is_movie() && item.is_some() {
                    let list = client.seasons(key).await?;
                    self.jellyfin_seasons.insert(key.to_string(), list);
                }
                Ok(item.is_some())
            }
            .await;
            match result {
                Ok(found) => exists = found,
                Err(_) => {
                    exists = true;
                    prevent = true;
                }
            }
        }
        let mut map = BTreeMap::new();
        if !media.is_movie() && !prevent {
            for s in seasons.iter().filter(|s| shown(sst(s, is4k))) {
                if self
                    .season_in_jellyfin(key.as_deref(), s.season_number)
                    .await
                {
                    map.insert(s.season_number, true);
                }
            }
        }
        (exists, map)
    }

    async fn season_in_jellyfin(&mut self, series: Option<&str>, number: i64) -> bool {
        let Some(series) = series else { return false };
        let Some(meta) = self.jellyfin_seasons.get(series).and_then(|l| {
            l.iter()
                .find(|s| s["IndexNumber"].as_i64() == Some(number))
                .cloned()
        }) else {
            return false;
        };
        let season_id = meta["Id"].as_str().unwrap_or("");
        let cache_key = format!("{series}-{season_id}");
        if let Some(v) = self.jellyfin_episodes.get(&cache_key) {
            return *v;
        }
        let exists = match &self.jellyfin {
            Some(client) => client
                .episodes(series, season_id, false)
                .await
                .map(|e| !e.is_empty())
                .unwrap_or(true),
            None => false,
        };
        self.jellyfin_episodes.insert(cache_key, exists);
        exists
    }
}
