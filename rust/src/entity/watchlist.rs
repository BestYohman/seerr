//! Seerr's own watchlist (`watchlist`), for people without Plex.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct Watchlist {
    pub id: i64,
    pub rating_key: String,
    pub media_type: String,
    pub title: String,
    pub tmdb_id: i64,
    pub created_at: String,
    pub updated_at: String,
    pub requested_by_id: Option<i64>,
    pub media_id: Option<i64>,
}
entity!(Watchlist, "watchlist");

impl Watchlist {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt", "updatedAt"], &[]);
        m.shift_remove("requestedById");
        m.shift_remove("mediaId");
        m
    }
}
