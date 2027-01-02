//! Listenarr (the audiobook manager) and Audiobookshelf (the audiobook player).

use crate::http::SendNode;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

const LISTENARR_TIMEOUT: u64 = 30;
const LISTENARR_ADD_TIMEOUT: u64 = 90;
const AUDIOBOOKSHELF_TIMEOUT: u64 = 60;

fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .map(|l| {
            l.iter()
                .filter_map(|i| i["name"].as_str())
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether Listenarr has the book's files
pub fn has_files(book: &Value) -> bool {
    book["fileCount"].as_i64().unwrap_or(0) > 0
        || book["files"].as_array().is_some_and(|f| !f.is_empty())
        || book["filePath"]
            .as_str()
            .is_some_and(|p| !p.trim().is_empty())
}

#[derive(Clone)]
pub struct Listenarr {
    http: reqwest::Client,
    base: String,
    api_key: String,
    region: String,
}

impl Listenarr {
    pub fn new(http: &reqwest::Client, settings: &Value) -> Self {
        let region = settings["region"]
            .as_str()
            .filter(|r| !r.is_empty())
            .unwrap_or("us");
        Listenarr {
            http: http.clone(),
            base: format!(
                "{}/api/v1",
                settings["url"].as_str().unwrap_or("").trim_end_matches('/')
            ),
            api_key: settings["apiKey"].as_str().unwrap_or("").to_string(),
            region: region.to_string(),
        }
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        timeout: u64,
    ) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .header("X-Api-Key", &self.api_key)
            .timeout(std::time::Duration::from_secs(timeout))
    }

    /// The answer, None for 404, or an error that keeps Listenarr's own message
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Option<Value>> {
        let response = request.send_node().await.map_err(|e| {
            anyhow!(ListenarrFailure {
                status: None,
                message: None,
                code: e.code,
                text: e.to_string()
            })
        })?;
        let status = response.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        let text = response.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["message"].as_str().map(str::to_string));
            bail!(ListenarrFailure {
                status: Some(status),
                message,
                text: format!("Request failed with status code {status}"),
                code: Some("ERR_BAD_REQUEST"),
            });
        }
        Ok(Some(if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text)?
        }))
    }

    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        self.send(
            self.request(reqwest::Method::GET, path, LISTENARR_TIMEOUT)
                .query(query),
        )
        .await
    }

    pub async fn search(&self, query: &str) -> Result<Vec<Value>> {
        Ok(self
            .get(
                "/search/audible",
                &[("query", query), ("region", &self.region)],
            )
            .await?
            .and_then(|v| v["results"].as_array().cloned())
            .unwrap_or_default())
    }

    pub async fn catalog_book(&self, asin: &str) -> Result<Option<Value>> {
        self.get(
            &format!("/metadata/audible/{}", urlencoding::encode(asin)),
            &[("region", &self.region)],
        )
        .await
    }

    pub async fn series_books(&self, series_asin: &str) -> Result<Vec<Value>> {
        Ok(self
            .get(
                &format!(
                    "/search/audible/series/books/{}",
                    urlencoding::encode(series_asin)
                ),
                &[("region", &self.region)],
            )
            .await?
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default())
    }

    pub async fn library(&self) -> Result<Vec<Value>> {
        match self.get("/library", &[]).await? {
            Some(Value::Array(list)) => Ok(list),
            _ => bail!("Listenarr did not answer with a list of books."),
        }
    }

    pub async fn library_book(&self, asin: &str) -> Result<Option<Value>> {
        self.get(
            &format!("/library/by-asin/{}", urlencoding::encode(asin)),
            &[],
        )
        .await
    }

    pub async fn queue(&self) -> Result<Vec<Value>> {
        Ok(self
            .get("/download/queue", &[])
            .await?
            .and_then(|v| v["items"].as_array().cloned())
            .unwrap_or_default())
    }

    pub async fn quality_profiles(&self) -> Result<Vec<Value>> {
        match self.get("/qualityprofile", &[]).await? {
            Some(Value::Array(list)) => Ok(list),
            _ => bail!("Listenarr did not answer with its quality profiles."),
        }
    }

    pub async fn root_folders(&self) -> Result<Vec<Value>> {
        match self.get("/rootfolders", &[]).await? {
            Some(Value::Array(list)) => Ok(list),
            _ => bail!("Listenarr did not answer with its folders."),
        }
    }

    fn metadata(&self, book: &Value) -> Value {
        let date: String = book["releaseDate"]
            .as_str()
            .or(book["publishDate"].as_str())
            .unwrap_or("")
            .chars()
            .take(10)
            .collect();
        let year: Option<String> = (date.len() >= 4
            && date[..4].chars().all(|c| c.is_ascii_digit()))
        .then(|| date[..4].to_string());
        let full_date = date.len() == 10
            && date.chars().enumerate().all(|(i, c)| {
                if i == 4 || i == 7 {
                    c == '-'
                } else {
                    c.is_ascii_digit()
                }
            });
        let series: Vec<&Value> = book["series"]
            .as_array()
            .map(|l| {
                l.iter()
                    .filter(|s| s["name"].as_str().is_some_and(|n| !n.is_empty()))
                    .collect()
            })
            .unwrap_or_default();
        let primary = series.first();
        let abridged = book["bookFormat"].as_str().is_some_and(|f| {
            f.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == "abridged")
        });
        let mut m = json!({
            "asin": book["asin"],
            "source": "Audible",
            "region": book["region"].as_str().filter(|r| !r.is_empty()).unwrap_or(&self.region),
            "title": book["title"],
            "authors": names(&book["authors"]),
            "narrators": names(&book["narrators"]),
            "genres": names(&book["genres"]),
            "isbn": if book["isbn"].as_str().is_some_and(|i| !i.is_empty()) { json!([book["isbn"]]) } else { json!([]) },
            "abridged": abridged,
            "explicit": book["explicit"].as_bool().unwrap_or(false),
            "seriesMemberships": series.iter().enumerate().map(|(i, s)| {
                let mut e = json!({ "seriesName": s["name"], "isPrimary": i == 0, "sortOrder": i });
                if !s["position"].is_null() { e["seriesNumber"] = s["position"].clone(); }
                if !s["asin"].is_null() { e["seriesAsin"] = s["asin"].clone(); }
                e
            }).collect::<Vec<_>>(),
        });
        let mut set = |k: &str, v: &Value| {
            if !v.is_null() && v != &json!(0) && v != &json!("") {
                m[k] = v.clone();
            }
        };
        set("subtitle", &book["subtitle"]);
        set("publisher", &book["publisher"]);
        set("description", &book["description"]);
        set("language", &book["language"]);
        set("imageUrl", &book["imageUrl"]);
        set("runtime", &book["lengthMinutes"]);
        if let Some(y) = year {
            m["publishYear"] = json!(y);
        }
        if full_date {
            m["publishedDate"] = json!(date);
        }
        if let Some(p) = primary {
            m["series"] = p["name"].clone();
            if !p["position"].is_null() {
                m["seriesNumber"] = p["position"].clone();
            }
            if !p["asin"].is_null() {
                m["seriesAsin"] = p["asin"].clone();
            }
        }
        m
    }

    /// Adds the book, or monitors and searches for it when Listenarr has it already
    pub async fn add_book(
        &self,
        book: &Value,
        quality_profile: &Value,
        root_folder: &str,
        search_now: bool,
    ) -> Result<Value> {
        let asin = book["asin"].as_str().unwrap_or("");
        if let Some(existing) = self.library_book(asin).await? {
            return self.resume(existing, search_now).await;
        }
        let mut body = json!({
            "metadata": self.metadata(book),
            "monitored": true,
            "qualityProfileId": quality_profile,
            "autoSearch": search_now,
        });
        if !root_folder.is_empty() {
            body["destinationRoot"] = json!(root_folder);
        }
        match self
            .send(
                self.request(reqwest::Method::POST, "/library/add", LISTENARR_ADD_TIMEOUT)
                    .json(&body),
            )
            .await
        {
            Ok(Some(v)) => Ok(v["audiobook"].clone()),
            Ok(None) => bail!(ListenarrFailure {
                status: Some(404),
                message: None,
                text: "Request failed with status code 404".into(),
                code: Some("ERR_BAD_REQUEST"),
            }),
            Err(e) => {
                if let Ok(Some(added)) = self.library_book(asin).await {
                    return self.resume(added, search_now).await;
                }
                Err(e)
            }
        }
    }

    async fn resume(&self, mut book: Value, search_now: bool) -> Result<Value> {
        if has_files(&book) {
            return Ok(book);
        }
        let id = book["id"].clone();
        if book["monitored"].as_bool() != Some(true) {
            self.send(
                self.request(
                    reqwest::Method::PUT,
                    &format!("/library/{id}"),
                    LISTENARR_TIMEOUT,
                )
                .json(&json!({ "monitored": true })),
            )
            .await?;
        }
        if search_now {
            let request = self
                .request(
                    reqwest::Method::POST,
                    "/download/search-and-download",
                    LISTENARR_ADD_TIMEOUT,
                )
                .json(&json!({ "audiobookId": id }));
            tokio::spawn(async move {
                let _ = request.send_node().await;
            });
        }
        book["monitored"] = json!(true);
        Ok(book)
    }
}

/// A failed Listenarr call, with what it said
#[derive(Debug)]
pub struct ListenarrFailure {
    pub status: Option<u16>,
    pub message: Option<String>,
    pub text: String,
    /// Node's error code when nothing answered, such as ECONNREFUSED
    pub code: Option<&'static str>,
}

impl std::fmt::Display for ListenarrFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for ListenarrFailure {}

pub struct Audiobookshelf {
    http: reqwest::Client,
    base: String,
    api_key: String,
}

impl Audiobookshelf {
    pub fn new(http: &reqwest::Client, settings: &Value) -> Self {
        Audiobookshelf {
            http: http.clone(),
            base: format!(
                "{}/api",
                settings["url"].as_str().unwrap_or("").trim_end_matches('/')
            ),
            api_key: settings["apiKey"].as_str().unwrap_or("").to_string(),
        }
    }

    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let response = self
            .http
            .get(format!("{}{path}", self.base))
            .query(query)
            .bearer_auth(&self.api_key)
            .timeout(std::time::Duration::from_secs(AUDIOBOOKSHELF_TIMEOUT))
            .send_node()
            .await?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            bail!(ListenarrFailure {
                status: Some(status),
                message: None,
                text: format!("Request failed with status code {status}"),
                code: Some("ERR_BAD_REQUEST"),
            });
        }
        Ok(response.json().await?)
    }

    pub async fn libraries(&self) -> Result<Vec<Value>> {
        match self.get("/libraries", &[]).await?["libraries"].as_array() {
            Some(l) => Ok(l.clone()),
            None => bail!("Audiobookshelf did not answer with its libraries."),
        }
    }

    /// Every book with audio in the book libraries
    pub async fn audiobooks(&self) -> Result<Vec<Value>> {
        let mut items = Vec::new();
        for library in self
            .libraries()
            .await?
            .iter()
            .filter(|l| l["mediaType"] == "book")
        {
            let id = library["id"].as_str().unwrap_or("");
            let data = self
                .get(
                    &format!("/libraries/{}/items", urlencoding::encode(id)),
                    &[("limit", "0"), ("minified", "1")],
                )
                .await?;
            match data["results"].as_array() {
                Some(r) => items.extend(r.iter().cloned()),
                None => bail!("Audiobookshelf did not answer with a list of books."),
            }
        }
        Ok(items
            .into_iter()
            .filter(|i| {
                i["isMissing"].as_bool() != Some(true)
                    && i["isInvalid"].as_bool() != Some(true)
                    && i["media"]["numAudioFiles"].as_i64().unwrap_or(0) > 0
            })
            .collect())
    }
}
