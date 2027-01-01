//! A Plex Media Server: its libraries and what is in them.

use crate::http::SendNode;
use anyhow::{Result, bail};
use serde_json::{Value, json};

pub struct Plex {
    http: reqwest::Client,
    base: String,
    token: String,
    client_id: String,
    timeout: Option<std::time::Duration>,
}

impl Plex {
    /// `plex` is the plex part of the settings, or one being tested
    pub fn new(http: &reqwest::Client, plex: &Value, token: &str, client_id: &str) -> Self {
        Plex {
            http: http.clone(),
            base: format!(
                "{}://{}:{}",
                if plex["useSsl"].as_bool() == Some(true) {
                    "https"
                } else {
                    "http"
                },
                plex["ip"].as_str().unwrap_or(""),
                plex["port"].as_i64().unwrap_or(32400)
            ),
            token: token.to_string(),
            client_id: client_id.to_string(),
            timeout: None,
        }
    }

    pub fn with_timeout(mut self, ms: u64) -> Self {
        self.timeout = Some(std::time::Duration::from_millis(ms));
        self
    }

    async fn get(&self, path: &str, headers: &[(&str, String)]) -> Result<Value> {
        let mut request = self
            .http
            .get(format!("{}{path}", self.base))
            .header("X-Plex-Token", &self.token)
            .header("X-Plex-Client-Identifier", &self.client_id)
            .header("X-Plex-Product", "Seerr")
            .header("X-Plex-Device-Name", "Seerr")
            .header("X-Plex-Platform", "Seerr")
            .header("Accept", "application/json");
        for (k, v) in headers {
            request = request.header(*k, v);
        }
        if let Some(t) = self.timeout {
            request = request.timeout(t);
        }
        let response = request.send_node().await?;
        if !response.status().is_success() {
            bail!("Plex answered {}", response.status().as_u16());
        }
        Ok(response.json().await?)
    }

    pub async fn status(&self) -> Result<Value> {
        self.get("/", &[]).await
    }

    pub async fn libraries(&self) -> Result<Vec<Value>> {
        let data = self.get("/library/sections", &[]).await?;
        Ok(data["MediaContainer"]["Directory"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    /// Movie and show libraries as Seerr keeps them in settings, keeping what was turned on
    pub fn settings_libraries(found: &[Value], existing: &Value) -> Value {
        Value::Array(
            found
                .iter()
                .filter(|l| {
                    (l["type"] == "movie" || l["type"] == "show")
                        && l["agent"] != "com.plexapp.agents.none"
                })
                .map(|l| {
                    let old = existing
                        .as_array()
                        .and_then(|e| e.iter().find(|o| o["id"] == l["key"]));
                    let mut lib = json!({
                        "id": l["key"],
                        "name": l["title"],
                        "enabled": old.and_then(|o| o["enabled"].as_bool()).unwrap_or(false),
                        "type": l["type"],
                    });
                    if let Some(scan) = old.and_then(|o| o.get("lastScan")).filter(|v| !v.is_null())
                    {
                        lib["lastScan"] = scan.clone();
                    }
                    lib
                })
                .collect(),
        )
    }

    pub async fn library_contents(
        &self,
        id: &str,
        offset: i64,
        size: i64,
    ) -> Result<(i64, Vec<Value>)> {
        let data = self
            .get(
                &format!("/library/sections/{id}/all?includeGuids=1"),
                &[
                    ("X-Plex-Container-Start", offset.to_string()),
                    ("X-Plex-Container-Size", size.to_string()),
                ],
            )
            .await?;
        Ok((
            data["MediaContainer"]["totalSize"].as_i64().unwrap_or(0),
            data["MediaContainer"]["Metadata"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
        ))
    }

    pub async fn metadata(&self, key: &str, include_children: bool) -> Result<Value> {
        let data = self
            .get(
                &format!(
                    "/library/metadata/{key}{}",
                    if include_children {
                        "?includeChildren=1"
                    } else {
                        ""
                    }
                ),
                &[],
            )
            .await?;
        Ok(data["MediaContainer"]["Metadata"][0].clone())
    }

    pub async fn children(&self, key: &str) -> Result<Vec<Value>> {
        let data = self
            .get(&format!("/library/metadata/{key}/children"), &[])
            .await?;
        Ok(data["MediaContainer"]["Metadata"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    pub async fn recently_added(
        &self,
        id: &str,
        added_after_ms: i64,
        media_type: &str,
    ) -> Result<Vec<Value>> {
        let data = self
            .get(
                &format!(
                    "/library/sections/{id}/all?type={}{}&sort=addedAt%3Adesc&addedAt>>={}",
                    if media_type == "show" { "4" } else { "1" },
                    if media_type == "movie" {
                        "&includeGuids=1"
                    } else {
                        ""
                    },
                    added_after_ms / 1000
                ),
                &[
                    ("X-Plex-Container-Start", "0".into()),
                    ("X-Plex-Container-Size", "500".into()),
                ],
            )
            .await?;
        Ok(data["MediaContainer"]["Metadata"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }
}
