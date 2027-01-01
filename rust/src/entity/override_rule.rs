//! Rules that change where a request goes in Radarr or Sonarr (`override_rule`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct OverrideRule {
    pub id: i64,
    pub radarr_service_id: Option<i64>,
    pub sonarr_service_id: Option<i64>,
    pub users: Option<String>,
    pub genre: Option<String>,
    pub language: Option<String>,
    pub keywords: Option<String>,
    pub profile_id: Option<i64>,
    pub root_folder: Option<String>,
    pub tags: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
entity!(OverrideRule, "override_rule");

impl OverrideRule {
    pub fn json(&self) -> Map<String, Value> {
        to_json(self, &["createdAt", "updatedAt"], &[])
    }
}
