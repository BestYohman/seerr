//! Seasons of a series (`season`) and of a request (`season_request`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct Season {
    pub id: i64,
    pub season_number: i64,
    pub status: i64,
    pub created_at: String,
    pub updated_at: String,
    pub media_id: Option<i64>,
    pub status4k: i64,
}
entity!(Season, "season");

impl Season {
    pub fn new(media_id: i64, season_number: i64, status: i64, status4k: i64) -> Self {
        Season {
            season_number,
            status,
            status4k,
            media_id: Some(media_id),
            ..Default::default()
        }
    }

    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt", "updatedAt"], &[]);
        m.shift_remove("mediaId");
        m
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct SeasonRequest {
    pub id: i64,
    pub season_number: i64,
    pub status: i64,
    pub created_at: String,
    pub updated_at: String,
    pub request_id: Option<i64>,
}
entity!(SeasonRequest, "season_request");

impl SeasonRequest {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt", "updatedAt"], &[]);
        m.shift_remove("requestId");
        m
    }
}
