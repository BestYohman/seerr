//! The `media_request` table: someone asking for a movie or series.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestStatus {
    Pending = 1,
    Approved = 2,
    Declined = 3,
    Failed = 4,
    Completed = 5,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct MediaRequest {
    pub id: i64,
    pub status: i64,
    pub created_at: String,
    pub updated_at: String,
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    pub kind: String,
    pub media_id: Option<i64>,
    pub requested_by_id: Option<i64>,
    pub modified_by_id: Option<i64>,
    pub is4k: bool,
    pub server_id: Option<i64>,
    pub profile_id: Option<i64>,
    pub root_folder: Option<String>,
    pub language_profile_id: Option<i64>,
    pub tags: Option<String>,
    pub is_auto_request: bool,
    pub ignore_quota: bool,
}
entity!(MediaRequest, "media_request");

impl MediaRequest {
    /// The columns as Seerr sends them. `tags` is a comma list in the table and a
    /// list of numbers in answers.
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt", "updatedAt"], &[]);
        for k in ["mediaId", "requestedById", "modifiedById"] {
            m.shift_remove(k);
        }
        m.insert("tags".into(), tags_json(self.tags.as_deref()));
        m
    }

    pub fn tag_list(&self) -> Vec<i64> {
        self.tags
            .as_deref()
            .filter(|t| *t != "none")
            .unwrap_or("")
            .split(',')
            .filter_map(|t| t.trim().parse().ok())
            .collect()
    }
}

/// TypeORM's simple-array: "1,2,3" becomes [1, 2, 3]
pub fn tags_json(tags: Option<&str>) -> Value {
    match tags {
        None => Value::Null,
        Some("") | Some("none") => Value::Array(Vec::new()),
        Some(t) => Value::Array(
            t.split(',')
                .map(|v| {
                    v.trim()
                        .parse::<i64>()
                        .map(Value::from)
                        .unwrap_or(Value::from(v))
                })
                .collect(),
        ),
    }
}
