//! Tautulli: who watched what on Plex.

use crate::http::{SendNode, StatusNode};
use anyhow::{Result, anyhow};
use serde_json::Value;

pub struct Tautulli {
    http: reqwest::Client,
    base: String,
    api_key: String,
}

impl Tautulli {
    pub fn new(http: &reqwest::Client, settings: &Value) -> Self {
        Tautulli {
            http: http.clone(),
            base: format!(
                "{}://{}:{}{}",
                if settings["useSsl"].as_bool() == Some(true) {
                    "https"
                } else {
                    "http"
                },
                settings["hostname"].as_str().unwrap_or(""),
                settings["port"].as_i64().unwrap_or(0),
                settings["urlBase"].as_str().unwrap_or("")
            ),
            api_key: settings["apiKey"].as_str().unwrap_or("").to_string(),
        }
    }

    async fn call(&self, cmd: &str, params: &[(&str, String)], what: &str) -> Result<Value> {
        let mut query: Vec<(&str, String)> =
            vec![("apikey", self.api_key.clone()), ("cmd", cmd.to_string())];
        query.extend(params.iter().cloned());
        let response = self
            .http
            .get(format!("{}/api/v2", self.base))
            .query(&query)
            .send_node()
            .await
            .map_err(|e| anyhow!("[Tautulli] Failed to fetch {what}: {e}"))?;
        let body: Value = response
            .error_for_status_node()
            .map_err(|e| anyhow!("[Tautulli] Failed to fetch {what}: {e}"))?
            .json()
            .await?;
        Ok(body["response"]["data"].clone())
    }

    pub async fn info(&self) -> Result<Value> {
        self.call("get_tautulli_info", &[], "Tautulli server info")
            .await
    }

    pub async fn media_watch_stats(&self, rating_key: &str) -> Result<Value> {
        self.call(
            "get_item_watch_time_stats",
            &[("rating_key", rating_key.into()), ("grouping", "1".into())],
            "media watch stats",
        )
        .await
    }

    pub async fn media_watch_users(&self, rating_key: &str) -> Result<Value> {
        self.call(
            "get_item_user_stats",
            &[("rating_key", rating_key.into()), ("grouping", "1".into())],
            "media watch users",
        )
        .await
    }

    pub async fn user_watch_stats(&self, plex_id: i64) -> Result<Value> {
        let data = self
            .call(
                "get_user_watch_time_stats",
                &[
                    ("user_id", plex_id.to_string()),
                    ("query_days", "0".into()),
                    ("grouping", "1".into()),
                ],
                "user watch stats",
            )
            .await?;
        Ok(data[0].clone())
    }

    /// The 20 latest different things a user watched
    pub async fn user_watch_history(&self, plex_id: i64) -> Result<Vec<Value>> {
        let take = 100;
        let mut start = 0;
        let mut results: Vec<Value> = Vec::new();
        let same = |a: &Value, b: &Value| {
            let key = |r: &Value, k: &str| {
                r[k].as_str()
                    .map(str::to_string)
                    .or_else(|| r[k].as_i64().map(|i| i.to_string()))
                    .filter(|s| !s.is_empty())
            };
            match (
                key(a, "grandparent_rating_key"),
                key(b, "grandparent_rating_key"),
            ) {
                (Some(x), Some(y)) => x == y,
                _ => match (key(a, "parent_rating_key"), key(b, "parent_rating_key")) {
                    (Some(x), Some(y)) => x == y,
                    _ => key(a, "rating_key") == key(b, "rating_key"),
                },
            }
        };
        while results.len() < 20 {
            let data = self
                .call(
                    "get_history",
                    &[
                        ("grouping", "1".into()),
                        ("order_column", "date".into()),
                        ("order_dir", "desc".into()),
                        ("user_id", plex_id.to_string()),
                        ("media_type", "movie,episode".into()),
                        ("length", take.to_string()),
                        ("start", start.to_string()),
                    ],
                    "user watch history",
                )
                .await?;
            let page = data["data"].as_array().cloned().unwrap_or_default();
            if page.is_empty() {
                return Ok(results);
            }
            for r in page {
                if !results.iter().any(|e| same(e, &r)) {
                    results.push(r);
                }
            }
            start += take;
        }
        results.truncate(20);
        Ok(results)
    }
}
