//! TheTVDB, used instead of TMDB for series seasons when chosen in the settings.
//! Details still come from TMDB; TVDB gives the seasons and episodes.

use crate::http::{SendNode, StatusNode};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::cache;
use crate::tmdb::Tmdb;

const BASE: &str = "https://api4.thetvdb.com/v4";
const API_KEY: &str = "d00d9ecb-a9d0-4860-958a-74b14a041405";
const DEFAULT_LANGUAGE: &str = "eng";
const TTL: u64 = 43200;

static TOKEN: Mutex<Option<String>> = Mutex::const_new(None);

fn tvdb_language(tmdb: &str) -> &'static str {
    match tmdb {
        "ar" => "ara",
        "bg" => "bul",
        "ca" => "cat",
        "cs" => "ces",
        "da" => "dan",
        "de" => "deu",
        "el" => "ell",
        "en" => "eng",
        "es" => "spa",
        "et" => "est",
        "fi" => "fin",
        "fr" => "fra",
        "he" => "heb",
        "hi" => "hin",
        "hr" => "hrv",
        "hu" => "hun",
        "it" => "ita",
        "ja" => "jpn",
        "ko" => "kor",
        "lb" => "ltz",
        "lt" => "lit",
        "nl" => "nld",
        "pl" => "pol",
        "ro" => "ron",
        "ru" => "rus",
        "sq" => "sqi",
        "sr" => "srp",
        "sv" => "swe",
        "tr" => "tur",
        "uk" => "ukr",
        "vi" => "vie",
        "es-MX" | "es-mx" => "spa",
        "nb-NO" | "nb-no" => "nor",
        "pt-BR" | "pt-br" => "pt",
        "pt-PT" | "pt-pt" => "por",
        "zh-CN" | "zh-cn" => "zho",
        "zh-TW" | "zh-tw" => "zhtw",
        _ => DEFAULT_LANGUAGE,
    }
}

pub struct Tvdb {
    http: reqwest::Client,
    tmdb: Tmdb,
}

/// Signs in to TVDB; with a PIN for a subscriber's key
pub async fn login(http: &reqwest::Client, pin: Option<&str>) -> Result<String> {
    let mut body = json!({ "apiKey": API_KEY });
    if let Some(pin) = pin {
        body["pin"] = json!(pin);
    }
    let response: Value = http
        .post(format!("{BASE}/login"))
        .json(&body)
        .send_node()
        .await?
        .error_for_status_node()?
        .json()
        .await?;
    response["data"]["token"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| anyhow!("[TVDB] Login failed"))
}

impl Tvdb {
    pub fn new(http: &reqwest::Client, tmdb: Tmdb) -> Self {
        Tvdb {
            http: http.clone(),
            tmdb,
        }
    }

    /// Signs in again when the token expires within a week
    async fn token(&self) -> Result<String> {
        let mut guard = TOKEN.lock().await;
        let fresh = guard.as_ref().is_some_and(|t| {
            let exp = t
                .split('.')
                .nth(1)
                .and_then(|p| {
                    use base64::Engine;
                    base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .decode(p.trim_end_matches('='))
                        .ok()
                })
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .and_then(|v| v["exp"].as_i64());
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            exp.is_some_and(|e| e - now >= 604800)
        });
        if !fresh {
            *guard = Some(login(&self.http, None).await?);
        }
        Ok(guard.clone().unwrap_or_default())
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        let key = format!("tvdb{path}{query:?}");
        let store = cache::get("tvdb");
        if let Some(v) = store.get(&key) {
            return Ok(v);
        }
        let token = self.token().await?;
        let v: Value = self
            .http
            .get(format!("{BASE}{path}"))
            .query(query)
            .bearer_auth(token)
            .send_node()
            .await?
            .error_for_status_node()?
            .json()
            .await?;
        store.set_for(&key, v.clone(), TTL);
        Ok(v)
    }

    async fn show_data(&self, tvdb_id: i64) -> Result<Value> {
        Ok(self
            .get(
                &format!("/series/{tvdb_id}/extended?meta=episodes&short=true"),
                &[],
            )
            .await?["data"]
            .clone())
    }

    fn seasons(data: &Value) -> Vec<Value> {
        let (Some(seasons), Some(episodes)) =
            (data["seasons"].as_array(), data["episodes"].as_array())
        else {
            return Vec::new();
        };
        let mut official: Vec<&Value> = seasons
            .iter()
            .filter(|s| s["type"]["type"] == "official")
            .collect();
        official.sort_by_key(|s| s["number"].as_i64().unwrap_or(-1));
        official
            .into_iter()
            .filter_map(|s| {
                let number = s["number"].as_i64().unwrap_or(-1);
                if number < 0 {
                    return None;
                }
                let count = episodes.iter().filter(|e| e["seasonNumber"].as_i64() == Some(number)).count();
                Some(json!({
                    "id": data["id"], "episode_count": count, "name": number.to_string(), "overview": "",
                    "season_number": number, "poster_path": "", "air_date": "",
                }))
            })
            .collect()
    }

    /// TMDB's details with TVDB's seasons
    pub async fn tv(&self, tv_id: i64, language: Option<&str>) -> Result<Value> {
        let mut show = self.tmdb.tv(tv_id, language).await?;
        if let Some(tvdb_id) = show["external_ids"]["tvdb_id"].as_i64() {
            match self.show_data(tvdb_id).await {
                Ok(data) => {
                    let seasons = Self::seasons(&data);
                    if !seasons.is_empty() {
                        show["seasons"] = Value::Array(seasons);
                    }
                }
                Err(e) => tracing::warn!(error = %e, "[TVDB] Failed to fetch TV show details"),
            }
        }
        Ok(show)
    }

    pub async fn show_by_tvdb(&self, tvdb_id: i64, language: Option<&str>) -> Result<Value> {
        let show = self.tmdb.show_by_tvdb(tvdb_id, language).await?;
        let id = show["id"].as_i64().unwrap_or(0);
        self.tv(id, language).await
    }

    fn empty_season(tv_id: i64) -> Value {
        json!({ "episodes": [], "external_ids": { "tvdb_id": tv_id }, "name": "", "overview": "", "id": 0, "air_date": "", "season_number": 0 })
    }

    fn episode(e: &Value, index: usize, tv_id: i64) -> Value {
        let image = e["image"].as_str().unwrap_or("");
        json!({
            "id": e["id"],
            "air_date": e["aired"],
            "episode_number": e["number"],
            "name": e["name"].as_str().filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| format!("Episode {}", index + 1)),
            "overview": e["overview"].as_str().unwrap_or(""),
            "season_number": e["seasonNumber"],
            "production_code": "",
            "show_id": tv_id,
            "still_path": if !image.is_empty() && !image.starts_with("https://") { format!("https://artworks.thetvdb.com{image}") } else { String::new() },
            "vote_average": 1,
            "vote_count": 1,
        })
    }

    pub async fn season(
        &self,
        tv_id: i64,
        season_number: i64,
        language: Option<&str>,
    ) -> Result<Value> {
        let language = language.unwrap_or(DEFAULT_LANGUAGE);
        let show = self.tmdb.tv(tv_id, Some(language)).await?;
        let Some(tvdb_id) = show["external_ids"]["tvdb_id"].as_i64() else {
            return self.tmdb.season(tv_id, season_number, Some(language)).await;
        };
        let result: Result<Value> = async {
            let data = self.show_data(tvdb_id).await?;
            let Some(season) = data["seasons"].as_array().and_then(|l| {
                l.iter().find(|s| {
                    s["number"].as_i64() == Some(season_number) && s["type"]["type"] == "official"
                })
            }) else {
                return Ok(Self::empty_season(tv_id));
            };
            let wanted = tvdb_language(language);
            let mut episodes: Vec<Value> = Vec::new();
            for page in 0..50 {
                let resp = self
                    .get(
                        &format!("/series/{tvdb_id}/episodes/default/{wanted}"),
                        &[("page", page.to_string())],
                    )
                    .await?;
                let Some(list) = resp["data"]["episodes"].as_array() else {
                    break;
                };
                episodes.extend(list.iter().cloned());
                if resp["links"]["next"].is_null() || list.is_empty() {
                    break;
                }
            }
            let mapped: Vec<Value> = episodes
                .iter()
                .filter(|e| e["seasonNumber"].as_i64() == Some(season_number))
                .enumerate()
                .map(|(i, e)| Self::episode(e, i, tv_id))
                .collect();
            Ok(json!({
                "episodes": mapped,
                "external_ids": { "tvdb_id": tvdb_id },
                "name": "", "overview": "",
                "id": season["id"],
                "air_date": season["firstAired"],
                "season_number": mapped.len(),
            }))
        }
        .await;
        match result {
            Ok(v) => Ok(v),
            Err(e) => {
                tracing::warn!(error = %e, "[TVDB] Failed to fetch TV season details");
                self.tmdb.season(tv_id, season_number, Some(language)).await
            }
        }
    }
}
