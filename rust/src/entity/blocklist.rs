//! Movies and series hidden from everyone (`blocklist`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct Blocklist {
    pub id: i64,
    pub media_type: String,
    pub title: Option<String>,
    pub tmdb_id: i64,
    pub blocklisted_tags: Option<String>,
    pub created_at: String,
    pub user_id: Option<i64>,
    pub media_id: Option<i64>,
}
entity!(Blocklist, "blocklist");

impl Blocklist {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt"], &[]);
        m.shift_remove("userId");
        m.shift_remove("mediaId");
        m
    }
}
