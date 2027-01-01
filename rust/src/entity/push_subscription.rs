//! Browsers that get web push notifications (`user_push_subscription`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct PushSubscription {
    pub id: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub user_id: Option<i64>,
    pub user_agent: Option<String>,
    pub created_at: Option<String>,
}
entity!(PushSubscription, "user_push_subscription");

impl PushSubscription {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt"], &[]);
        m.shift_remove("userId");
        m
    }
}
