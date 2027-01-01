//! Problems people report with something in the library (`issue`, `issue_comment`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

pub const OPEN: i64 = 1;
pub const RESOLVED: i64 = 2;

/// Seerr's names for the kinds of problems, used in notifications
pub fn type_name(issue_type: i64) -> &'static str {
    match issue_type {
        1 => "Video",
        2 => "Audio",
        3 => "Subtitle",
        _ => "Other",
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct Issue {
    pub id: i64,
    pub issue_type: i64,
    pub status: i64,
    pub problem_season: i64,
    pub problem_episode: i64,
    pub created_at: String,
    pub updated_at: String,
    pub media_id: Option<i64>,
    pub created_by_id: Option<i64>,
    pub modified_by_id: Option<i64>,
}
entity!(Issue, "issue");

impl Issue {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt", "updatedAt"], &[]);
        for k in ["mediaId", "createdById", "modifiedById"] {
            m.shift_remove(k);
        }
        m
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct IssueComment {
    pub id: i64,
    pub message: String,
    pub created_at: String,
    pub updated_at: String,
    pub user_id: Option<i64>,
    pub issue_id: Option<i64>,
}
entity!(IssueComment, "issue_comment");

impl IssueComment {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt", "updatedAt"], &[]);
        m.shift_remove("userId");
        m.shift_remove("issueId");
        m
    }
}
