//! Radarr and Sonarr, which share most of their API (version 3).

use crate::http::SendNode;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

use crate::cache;

/// `http(s)://host:port/base/path`, as Seerr builds it
pub fn build_url(server: &Value, path: &str) -> String {
    format!(
        "{}://{}:{}{}{path}",
        if server["useSsl"].as_bool() == Some(true) {
            "https"
        } else {
            "http"
        },
        server["hostname"].as_str().unwrap_or(""),
        server["port"].as_i64().unwrap_or(0),
        server["baseUrl"].as_str().unwrap_or("")
    )
}

#[derive(Clone)]
pub struct Servarr {
    http: reqwest::Client,
    url: String,
    api_key: String,
    pub name: &'static str,
    cache: &'static str,
    timeout: std::time::Duration,
}

impl Servarr {
    fn new(
        http: &reqwest::Client,
        server: &Value,
        name: &'static str,
        cache: &'static str,
        timeout_ms: i64,
    ) -> Self {
        Servarr {
            http: http.clone(),
            url: build_url(server, "/api/v3"),
            api_key: server["apiKey"].as_str().unwrap_or("").to_string(),
            name,
            cache,
            timeout: std::time::Duration::from_millis(timeout_ms.max(1000) as u64),
        }
    }

    pub fn radarr(http: &reqwest::Client, server: &Value, timeout_ms: i64) -> Self {
        Self::new(http, server, "Radarr", "radarr", timeout_ms)
    }

    pub fn sonarr(http: &reqwest::Client, server: &Value, timeout_ms: i64) -> Self {
        Self::new(http, server, "Sonarr", "sonarr", timeout_ms)
    }

    /// For testing a connection before it is saved
    pub fn at(
        http: &reqwest::Client,
        url: &str,
        api_key: &str,
        name: &'static str,
        timeout_ms: i64,
    ) -> Self {
        Servarr {
            http: http.clone(),
            url: url.to_string(),
            api_key: api_key.to_string(),
            name,
            cache: if name == "Radarr" { "radarr" } else { "sonarr" },
            timeout: std::time::Duration::from_millis(timeout_ms.max(1000) as u64),
        }
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.url))
            .query(&[("apikey", &self.api_key)])
            .timeout(self.timeout)
    }

    async fn send(&self, request: reqwest::RequestBuilder, what: &str) -> Result<Value> {
        let response = request
            .send_node()
            .await
            .map_err(|e| anyhow!("[{}] Failed to {what}: {e}", self.name))?;
        let status = response.status();
        if !status.is_success() {
            bail!(
                "[{}] Failed to {what}: Request failed with status code {}",
                self.name,
                status.as_u16()
            );
        }
        let text = response.text().await?;
        Ok(if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text)?
        })
    }

    pub async fn get(&self, path: &str, query: &[(&str, String)], what: &str) -> Result<Value> {
        self.send(self.request(reqwest::Method::GET, path).query(query), what)
            .await
    }

    async fn get_cached(&self, path: &str, what: &str) -> Result<Value> {
        let key = format!("{}{path}", self.url);
        let store = cache::get(self.cache);
        if let Some(v) = store.get(&key) {
            return Ok(v);
        }
        let v = self.get(path, &[], what).await?;
        store.set_for(&key, v.clone(), 3600);
        Ok(v)
    }

    pub async fn system_status(&self) -> Result<Value> {
        self.get("/system/status", &[], "retrieve system status")
            .await
    }

    pub async fn profiles(&self) -> Result<Value> {
        self.get_cached("/qualityProfile", "retrieve profiles")
            .await
    }

    pub async fn root_folders(&self) -> Result<Value> {
        self.get_cached("/rootfolder", "retrieve root folders")
            .await
    }

    pub async fn language_profiles(&self) -> Result<Value> {
        self.get_cached("/languageprofile", "retrieve language profiles")
            .await
    }

    pub async fn queue(&self) -> Result<Vec<Value>> {
        let data = self
            .get(
                "/queue",
                &[
                    ("includeEpisode", "true".into()),
                    ("pageSize", "1000".into()),
                ],
                "retrieve queue",
            )
            .await?;
        Ok(data["records"].as_array().cloned().unwrap_or_default())
    }

    pub async fn tags(&self) -> Result<Vec<Value>> {
        Ok(self
            .get("/tag", &[], "retrieve tags")
            .await?
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    pub async fn create_tag(&self, label: &str) -> Result<Value> {
        self.send(
            self.request(reqwest::Method::POST, "/tag")
                .json(&json!({ "label": label })),
            "create tag",
        )
        .await
    }

    pub async fn rename_tag(&self, id: i64, label: &str) -> Result<Value> {
        self.send(
            self.request(reqwest::Method::PUT, &format!("/tag/{id}"))
                .json(&json!({ "id": id, "label": label })),
            "rename tag",
        )
        .await
    }

    pub async fn command(&self, name: &str, options: Value) -> Result<()> {
        let mut body = json!({ "name": name });
        if let (Some(b), Some(o)) = (body.as_object_mut(), options.as_object()) {
            for (k, v) in o {
                b.insert(k.clone(), v.clone());
            }
        }
        self.send(
            self.request(reqwest::Method::POST, "/command").json(&body),
            "run command",
        )
        .await?;
        Ok(())
    }

    pub async fn refresh_monitored_downloads(&self) -> Result<()> {
        self.command("RefreshMonitoredDownloads", json!({})).await
    }

    // Radarr

    pub async fn movies(&self) -> Result<Vec<Value>> {
        Ok(self
            .get("/movie", &[], "retrieve movies")
            .await?
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    pub async fn library_movies_by_tmdb(&self, tmdb_id: i64) -> Result<Vec<Value>> {
        let data = self
            .get(
                "/movie",
                &[("tmdbId", tmdb_id.to_string())],
                "retrieve movies by TMDB ID",
            )
            .await?;
        Ok(data.as_array().cloned().unwrap_or_default())
    }

    pub async fn movie(&self, id: i64) -> Result<Value> {
        self.get(&format!("/movie/{id}"), &[], "retrieve movie")
            .await
    }

    pub async fn movie_by_tmdb(&self, tmdb_id: i64) -> Result<Value> {
        let data = self
            .get(
                "/movie/lookup",
                &[("term", format!("tmdb:{tmdb_id}"))],
                "retrieve movie by TMDB ID",
            )
            .await?;
        data.get(0)
            .cloned()
            .ok_or_else(|| anyhow!("Movie not found"))
    }

    /// Seerr's addMovie: adds the movie, or monitors it if Radarr already has it
    pub async fn add_movie(&self, options: &Value) -> Result<Value> {
        let tmdb_id = options["tmdbId"].as_i64().unwrap_or(0);
        let movie = self.movie_by_tmdb(tmdb_id).await?;
        if movie["hasFile"].as_bool() == Some(true) {
            tracing::info!(
                tmdb_id,
                "Title already exists and is available. Skipping add and returning success"
            );
            return Ok(movie);
        }
        let search_now = options["searchNow"].as_bool().unwrap_or(false);
        let body = |base: Value| {
            let mut b = base;
            for (k, v) in [
                ("title", options["title"].clone()),
                ("qualityProfileId", options["qualityProfileId"].clone()),
                ("profileId", options["profileId"].clone()),
                ("titleSlug", json!(tmdb_id.to_string())),
                (
                    "minimumAvailability",
                    options["minimumAvailability"].clone(),
                ),
                ("tmdbId", json!(tmdb_id)),
                ("year", options["year"].clone()),
                ("rootFolderPath", options["rootFolderPath"].clone()),
                ("monitored", options["monitored"].clone()),
                ("addOptions", json!({ "searchForMovie": search_now })),
            ] {
                b[k] = v;
            }
            b
        };
        if movie["id"].as_i64().is_some() && movie["monitored"].as_bool() != Some(true) {
            let mut tags: Vec<Value> = movie["tags"].as_array().cloned().unwrap_or_default();
            for t in options["tags"].as_array().cloned().unwrap_or_default() {
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
            let mut updated = body(movie.clone());
            updated["tags"] = Value::Array(tags);
            let response = self
                .send(
                    self.request(reqwest::Method::PUT, "/movie").json(&updated),
                    "update movie",
                )
                .await?;
            if response["monitored"].as_bool() != Some(true) {
                bail!("Failed to update existing movie in Radarr");
            }
            if search_now
                && response["isAvailable"].as_bool() == Some(true)
                && let Some(id) = response["id"].as_i64()
            {
                let _ = self.search_movie(id).await;
            }
            return Ok(response);
        }
        if let Some(id) = movie["id"].as_i64() {
            if search_now
                && movie["hasFile"].as_bool() != Some(true)
                && movie["isAvailable"].as_bool() == Some(true)
            {
                let _ = self.search_movie(id).await;
            }
            return Ok(movie);
        }
        let mut new = body(json!({}));
        new["tags"] = options["tags"].clone();
        let response = self
            .send(
                self.request(reqwest::Method::POST, "/movie").json(&new),
                "add movie",
            )
            .await
            .map_err(|e| anyhow!("Failed to add movie to Radarr: {e}"))?;
        if response["id"].as_i64().is_none() {
            bail!("Failed to add movie to Radarr");
        }
        Ok(response)
    }

    pub async fn search_movie(&self, id: i64) -> Result<()> {
        self.command("MoviesSearch", json!({ "movieIds": [id] }))
            .await
    }

    pub async fn remove_movie(&self, tmdb_id: i64) -> Result<()> {
        let movie = self.movie_by_tmdb(tmdb_id).await?;
        let Some(id) = movie["id"].as_i64() else {
            return Ok(());
        };
        let response = self
            .request(reqwest::Method::DELETE, &format!("/movie/{id}"))
            .query(&[("deleteFiles", "true"), ("addImportExclusion", "false")])
            .send_node()
            .await?;
        if !response.status().is_success() && response.status().as_u16() != 404 {
            bail!("[Radarr] Failed to remove movie: {}", response.status());
        }
        Ok(())
    }

    // Sonarr

    pub async fn series(&self) -> Result<Vec<Value>> {
        Ok(self
            .get("/series", &[], "retrieve series")
            .await?
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    pub async fn library_series_by_tvdb(&self, tvdb_id: i64) -> Result<Vec<Value>> {
        let data = self
            .get(
                "/series",
                &[("tvdbId", tvdb_id.to_string())],
                "retrieve series by TVDB ID",
            )
            .await?;
        Ok(data.as_array().cloned().unwrap_or_default())
    }

    pub async fn series_by_id(&self, id: i64) -> Result<Value> {
        self.get(&format!("/series/{id}"), &[], "retrieve series by ID")
            .await
    }

    pub async fn series_by_title(&self, title: &str) -> Result<Vec<Value>> {
        let data = self
            .get(
                "/series/lookup",
                &[("term", title.to_string())],
                "retrieve series by series title",
            )
            .await?;
        let list = data.as_array().cloned().unwrap_or_default();
        if list.is_empty() {
            bail!("No series found");
        }
        Ok(list)
    }

    pub async fn series_by_tvdb(&self, tvdb_id: i64) -> Result<Value> {
        let data = self
            .get(
                "/series/lookup",
                &[("term", format!("tvdb:{tvdb_id}"))],
                "retrieve series by tvdb ID",
            )
            .await?;
        data.get(0)
            .cloned()
            .ok_or_else(|| anyhow!("Series not found"))
    }

    fn season_list(seasons: &[i64], existing: Option<&Vec<Value>>) -> Value {
        match existing {
            Some(list) => Value::Array(
                list.iter()
                    .map(|s| {
                        let mut s = s.clone();
                        if s["seasonNumber"]
                            .as_i64()
                            .is_some_and(|n| seasons.contains(&n))
                        {
                            s["monitored"] = json!(true);
                        }
                        s
                    })
                    .collect(),
            ),
            None => Value::Array(
                seasons
                    .iter()
                    .map(|n| json!({ "seasonNumber": n, "monitored": true }))
                    .collect(),
            ),
        }
    }

    /// Seerr's addSeries: adds the series with the asked seasons monitored
    pub async fn add_series(&self, options: &Value) -> Result<Value> {
        let tvdb_id = options["tvdbid"].as_i64().unwrap_or(0);
        let seasons: Vec<i64> = options["seasons"]
            .as_array()
            .map(|l| l.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let search_now = options["searchNow"].as_bool().unwrap_or(false);
        let mut series = self.series_by_tvdb(tvdb_id).await?;
        if let Some(id) = series["id"].as_i64().filter(|i| *i > 0) {
            if let Some(m) = options["monitored"].as_bool() {
                series["monitored"] = json!(m);
            }
            if let Some(new_tags) = options["tags"].as_array() {
                let mut tags: Vec<Value> = series["tags"].as_array().cloned().unwrap_or_default();
                for t in new_tags {
                    if !tags.contains(t) {
                        tags.push(t.clone());
                    }
                }
                series["tags"] = Value::Array(tags);
            }
            series["seasons"] = Self::season_list(&seasons, series["seasons"].as_array());
            let updated = self
                .send(
                    self.request(reqwest::Method::PUT, "/series").json(&series),
                    "update series",
                )
                .await?;
            let Some(new_id) = updated["id"].as_i64() else {
                bail!("Failed to update series")
            };
            let episodes = self.episodes(new_id).await.unwrap_or_default();
            let monitor: Vec<i64> = episodes
                .iter()
                .filter(|e| {
                    e["seasonNumber"]
                        .as_i64()
                        .is_some_and(|n| seasons.contains(&n))
                        && e["monitored"].as_bool() != Some(true)
                })
                .filter_map(|e| e["id"].as_i64())
                .collect();
            if !monitor.is_empty() {
                let _ = self.monitor_episodes(&monitor).await;
            }
            if search_now {
                let _ = self.search_series(new_id).await;
            }
            let _ = id;
            return Ok(updated);
        }
        let all: Vec<Value> = series["seasons"]
            .as_array()
            .map(|l| {
                l.iter()
                    .map(|s| json!({ "seasonNumber": s["seasonNumber"], "monitored": false }))
                    .collect()
            })
            .unwrap_or_default();
        let body = json!({
            "tvdbId": tvdb_id,
            "title": options["title"],
            "qualityProfileId": options["profileId"],
            "languageProfileId": options["languageProfileId"],
            "seasons": Self::season_list(&seasons, Some(&all)),
            "tags": options["tags"],
            "seasonFolder": options["seasonFolder"],
            "monitored": options["monitored"],
            "monitorNewItems": options["monitorNewItems"],
            "rootFolderPath": options["rootFolderPath"],
            "seriesType": options["seriesType"],
            "addOptions": { "ignoreEpisodesWithFiles": true, "searchForMissingEpisodes": search_now },
        });
        let created = self
            .send(
                self.request(reqwest::Method::POST, "/series").json(&body),
                "add series",
            )
            .await?;
        if created["id"].as_i64().is_none() {
            bail!("Failed to add series to Sonarr");
        }
        Ok(created)
    }

    pub async fn search_series(&self, id: i64) -> Result<()> {
        self.command("MissingEpisodeSearch", json!({ "seriesId": id }))
            .await
    }

    pub async fn episodes(&self, series_id: i64) -> Result<Vec<Value>> {
        let data = self
            .get(
                "/episode",
                &[("seriesId", series_id.to_string())],
                "retrieve episodes",
            )
            .await?;
        Ok(data.as_array().cloned().unwrap_or_default())
    }

    pub async fn monitor_episodes(&self, ids: &[i64]) -> Result<()> {
        self.send(
            self.request(reqwest::Method::PUT, "/episode/monitor")
                .json(&json!({ "episodeIds": ids, "monitored": true })),
            "monitor episodes",
        )
        .await?;
        Ok(())
    }

    pub async fn remove_series(&self, tvdb_id: i64) -> Result<()> {
        let series = self.series_by_tvdb(tvdb_id).await?;
        let Some(id) = series["id"].as_i64() else {
            return Ok(());
        };
        let response = self
            .request(reqwest::Method::DELETE, &format!("/series/{id}"))
            .query(&[("deleteFiles", "true"), ("addImportExclusion", "false")])
            .send_node()
            .await?;
        if !response.status().is_success() && response.status().as_u16() != 404 {
            bail!("[Sonarr] Failed to remove series: {}", response.status());
        }
        Ok(())
    }
}
