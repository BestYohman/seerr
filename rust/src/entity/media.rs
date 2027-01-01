//! The `media` table: one row per movie or series Seerr knows, with its status.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::season::Season;
use super::{Entity, entity, find_one, find_where, to_json};
use crate::db::Db;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MediaStatus {
    Unknown = 1,
    Pending = 2,
    Processing = 3,
    PartiallyAvailable = 4,
    Available = 5,
    Blocklisted = 6,
    Deleted = 7,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct Media {
    pub id: i64,
    pub media_type: String,
    pub tmdb_id: i64,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub status: i64,
    pub status4k: i64,
    pub created_at: String,
    pub updated_at: String,
    pub last_season_change: String,
    pub media_added_at: Option<String>,
    pub service_id: Option<i64>,
    pub service_id4k: Option<i64>,
    pub external_service_id: Option<i64>,
    pub external_service_id4k: Option<i64>,
    pub external_service_slug: Option<String>,
    pub external_service_slug4k: Option<String>,
    pub rating_key: Option<String>,
    pub rating_key4k: Option<String>,
    pub jellyfin_media_id: Option<String>,
    pub jellyfin_media_id4k: Option<String>,
    pub plex_rating_keys: Option<String>,
}
entity!(Media, "media");

impl Media {
    pub fn new(media_type: &str, tmdb_id: i64) -> Self {
        let now = crate::db::now();
        Media {
            media_type: media_type.into(),
            tmdb_id,
            status: MediaStatus::Unknown as i64,
            status4k: MediaStatus::Unknown as i64,
            last_season_change: now.clone(),
            media_added_at: Some(now),
            ..Default::default()
        }
    }

    pub fn is_movie(&self) -> bool {
        self.media_type == "movie"
    }

    pub async fn by_tmdb(db: &Db, tmdb_id: i64, media_type: &str) -> anyhow::Result<Option<Media>> {
        find_one(
            db,
            r#""tmdbId" = $1 AND "mediaType" = $2"#,
            &[json!(tmdb_id), json!(media_type)],
        )
        .await
    }

    pub async fn seasons(&self, db: &Db) -> anyhow::Result<Vec<Season>> {
        find_where(
            db,
            r#""mediaId" = $1 ORDER BY "seasonNumber""#,
            &[json!(self.id)],
        )
        .await
    }

    /// Seerr's list of Plex rating keys, old columns included
    pub fn plex_rating_keys(&self) -> Vec<String> {
        if let Some(keys) = self
            .plex_rating_keys
            .as_deref()
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        {
            return keys;
        }
        let mut keys = Vec::new();
        for key in [&self.rating_key, &self.rating_key4k].into_iter().flatten() {
            if !key.is_empty() && !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        keys
    }

    pub fn add_plex_rating_key(&mut self, key: Option<&str>) -> bool {
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return false;
        };
        let mut keys = self.plex_rating_keys();
        if keys.iter().any(|k| k == key) {
            if self.plex_rating_keys.is_some() {
                return false;
            }
            self.plex_rating_keys = Some(serde_json::to_string(&keys).unwrap_or_default());
            return true;
        }
        keys.push(key.to_string());
        self.plex_rating_keys = Some(serde_json::to_string(&keys).unwrap_or_default());
        true
    }

    /// Forgets where the media is in Radarr, Sonarr and the media server
    pub fn reset_service_data(&mut self, is4k: Option<bool>) {
        if is4k != Some(true) {
            self.service_id = None;
            self.external_service_id = None;
            self.external_service_slug = None;
            self.rating_key = None;
            self.jellyfin_media_id = None;
        }
        if is4k != Some(false) {
            self.service_id4k = None;
            self.external_service_id4k = None;
            self.external_service_slug4k = None;
            self.rating_key4k = None;
            self.jellyfin_media_id4k = None;
        }
        if is4k.is_none() {
            self.plex_rating_keys = None;
        }
    }

    /// The columns, as Seerr sends them, with the links it works out when loading
    pub fn json(&self, settings: &crate::settings::Settings) -> Map<String, Value> {
        let mut m = to_json(
            self,
            &["createdAt", "updatedAt", "lastSeasonChange", "mediaAddedAt"],
            &["plexRatingKeys"],
        );
        for (key, value) in crate::media_links::links(self, settings) {
            m.insert(key.into(), value);
        }
        let (download, download4k) = crate::downloads::for_media(self);
        m.insert("downloadStatus".into(), download);
        m.insert("downloadStatus4k".into(), download4k);
        m
    }
}
