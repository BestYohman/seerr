//! The Movie Database, with Seerr's key, caches and fallbacks. Answers are kept as
//! TMDB sends them; `models` turns them into Seerr's shapes.

use crate::http::SendNode;
use std::sync::Arc;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::cache;

const BASE: &str = "https://api.themoviedb.org/3";

/// TMDB's address. Test builds can point it at a stand-in with TMDB_TEST_URL.
fn base() -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("TMDB_TEST_URL") {
        return url;
    }
    BASE.to_string()
}
const API_KEY: &str = "431a8708161bcd1f1fbe7536137e61ed";
const DEFAULT_TTL: u64 = 21600;
const TV_DETAILS_TTL: u64 = 43200;
const SCAN_TTL: u64 = 900;
const TV_DETAILS_APPEND: &str =
    "aggregate_credits,credits,external_ids,keywords,videos,content_ratings,watch/providers";
const TV_SCAN_APPEND: &str = "keywords,external_ids";

#[derive(Debug, thiserror::Error)]
#[error("TMDB answered {0}")]
pub struct NotFound(pub u16);

#[derive(Clone)]
pub struct Tmdb {
    http: reqwest::Client,
    pub locale: String,
    discover_region: String,
    original_language: String,
    limiter: Arc<Semaphore>,
}

fn limiter() -> Arc<Semaphore> {
    static LIMITER: std::sync::OnceLock<Arc<Semaphore>> = std::sync::OnceLock::new();
    LIMITER.get_or_init(|| Arc::new(Semaphore::new(20))).clone()
}

/// Parameters, leaving out the ones with no value, as axios does
pub type Params<'a> = Vec<(&'a str, Option<String>)>;

fn opt<T: ToString>(v: Option<T>) -> Option<String> {
    v.map(|v| v.to_string())
}

fn some<T: ToString>(v: T) -> Option<String> {
    Some(v.to_string())
}

#[derive(Default, Clone)]
pub struct DiscoverOptions {
    pub page: Option<i64>,
    pub language: Option<String>,
    pub sort_by: Option<String>,
    pub date_gte: Option<String>,
    pub date_lte: Option<String>,
    pub original_language: Option<String>,
    pub genre: Option<String>,
    pub studio: Option<String>,
    pub network: Option<String>,
    pub keywords: Option<String>,
    pub exclude_keywords: Option<String>,
    pub runtime_gte: Option<String>,
    pub runtime_lte: Option<String>,
    pub vote_average_gte: Option<String>,
    pub vote_average_lte: Option<String>,
    pub vote_count_gte: Option<String>,
    pub vote_count_lte: Option<String>,
    pub watch_region: Option<String>,
    pub watch_providers: Option<String>,
    pub with_status: Option<String>,
    pub certification: Option<String>,
    pub certification_gte: Option<String>,
    pub certification_lte: Option<String>,
    pub certification_country: Option<String>,
    pub include_empty_release_date: bool,
}

fn empty_page() -> Value {
    json!({ "page": 1, "results": [], "total_pages": 1, "total_results": 0 })
}

impl Tmdb {
    pub fn new(http: &reqwest::Client, locale: &str) -> Self {
        Tmdb {
            http: http.clone(),
            locale: if locale.is_empty() {
                "en".into()
            } else {
                locale.into()
            },
            discover_region: String::new(),
            original_language: String::new(),
            limiter: limiter(),
        }
    }

    /// For discovering: a region and original language, from the user or the settings
    pub fn with_discover(mut self, region: &str, original_language: &str) -> Self {
        self.discover_region = region.into();
        self.original_language = original_language.into();
        self
    }

    fn lang(&self, language: Option<&str>) -> String {
        language
            .filter(|l| !l.is_empty())
            .unwrap_or(&self.locale)
            .to_string()
    }

    async fn get_with(
        &self,
        path: &str,
        params: Params<'_>,
        ttl: u64,
        scan: bool,
    ) -> Result<Value> {
        let mut params: Vec<(&str, String)> = params
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k, v)))
            .collect();
        params.sort_by(|a, b| a.0.cmp(b.0));
        let key = format!("{}{path}{}", base(), serde_json::to_string(&params)?);
        let store = cache::get(if scan { "tmdbscan" } else { "tmdb" });
        if let Some(v) = store.get(&key) {
            return Ok(v);
        }
        let _permit = self.limiter.acquire().await?;
        let mut query: Vec<(&str, String)> = vec![("api_key", API_KEY.into())];
        query.extend(params.iter().cloned());
        let response = self
            .http
            .get(format!("{}{path}", base()))
            .query(&query)
            .send_node()
            .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(NotFound(status.as_u16()).into());
        }
        let value: Value = response.json().await?;
        store.set_for(&key, value.clone(), ttl);
        Ok(value)
    }

    async fn get(&self, path: &str, params: Params<'_>) -> Result<Value> {
        self.get_with(path, params, DEFAULT_TTL, false).await
    }

    async fn search(
        &self,
        path: &str,
        query: &str,
        page: i64,
        language: Option<&str>,
        year: Option<(&str, i64)>,
    ) -> Value {
        let mut params: Params = vec![
            ("query", some(query)),
            ("page", some(page)),
            ("include_adult", some(false)),
            ("language", some(self.lang(language))),
        ];
        if let Some((name, y)) = year {
            params.push((name, some(y)));
        }
        self.get(path, params)
            .await
            .unwrap_or_else(|_| empty_page())
    }

    pub async fn search_multi(&self, query: &str, page: i64, language: Option<&str>) -> Value {
        self.search("/search/multi", query, page, language, None)
            .await
    }

    pub async fn search_movies(
        &self,
        query: &str,
        page: i64,
        language: Option<&str>,
        year: Option<i64>,
    ) -> Value {
        self.search(
            "/search/movie",
            query,
            page,
            language,
            year.map(|y| ("primary_release_year", y)),
        )
        .await
    }

    pub async fn search_tv(
        &self,
        query: &str,
        page: i64,
        language: Option<&str>,
        year: Option<i64>,
    ) -> Value {
        self.search(
            "/search/tv",
            query,
            page,
            language,
            year.map(|y| ("first_air_date_year", y)),
        )
        .await
    }

    pub async fn person(&self, id: i64, language: Option<&str>) -> Result<Value> {
        self.get(
            &format!("/person/{id}"),
            vec![("language", some(self.lang(language)))],
        )
        .await
    }

    pub async fn person_credits(&self, id: i64, language: Option<&str>) -> Result<Value> {
        self.get(
            &format!("/person/{id}/combined_credits"),
            vec![("language", some(self.lang(language)))],
        )
        .await
    }

    /// Adds English trailers when there are none in the language, as Seerr does
    async fn with_english_trailers(
        &self,
        mut data: Value,
        path: &str,
        language: &str,
        extra: Params<'_>,
        ttl: u64,
    ) -> Value {
        let has_trailer = data["videos"]["results"]
            .as_array()
            .is_some_and(|v| v.iter().any(|v| v["type"] == "Trailer"));
        if language.starts_with("en") || has_trailer {
            return data;
        }
        let mut params: Params = vec![
            ("language", some(language)),
            ("append_to_response", some("videos")),
            ("include_video_language", some("en")),
        ];
        params.extend(extra);
        let Ok(fallback) = self.get_with(path, params, ttl, false).await else {
            return data;
        };
        let local: Vec<Value> = data["videos"]["results"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let keys: Vec<&Value> = local.iter().map(|v| &v["key"]).collect();
        let english: Vec<Value> = fallback["videos"]["results"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter(|v| v["type"] == "Trailer" && !keys.contains(&&v["key"]))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if !english.is_empty() {
            let mut all = local.clone();
            all.extend(english);
            if !data["videos"].is_object() {
                data["videos"] = json!({});
            }
            data["videos"]["results"] = Value::Array(all);
        }
        data
    }

    pub async fn movie(&self, id: i64, language: Option<&str>) -> Result<Value> {
        let language = self.lang(language);
        let path = format!("/movie/{id}");
        let data = self
            .get_with(
                &path,
                vec![
                    ("language", some(&language)),
                    (
                        "append_to_response",
                        some("credits,external_ids,videos,keywords,release_dates,watch/providers"),
                    ),
                    ("include_video_language", some(&language)),
                ],
                43200,
                false,
            )
            .await?;
        Ok(self
            .with_english_trailers(data, &path, &language, vec![], 43200)
            .await)
    }

    /// Seerr drops crew from aggregate credits and the plain cast, which it never shows
    fn strip_tv_credits(mut data: Value) -> Value {
        if let Some(o) = data["aggregate_credits"].as_object_mut() {
            o.shift_remove("crew");
        }
        if let Some(o) = data["credits"].as_object_mut() {
            o.shift_remove("cast");
        }
        data
    }

    pub async fn tv(&self, id: i64, language: Option<&str>) -> Result<Value> {
        let language = self.lang(language);
        let path = format!("/tv/{id}");
        let data = self
            .get_with(
                &path,
                vec![
                    ("language", some(&language)),
                    ("append_to_response", some(TV_DETAILS_APPEND)),
                    ("include_video_language", some(&language)),
                ],
                TV_DETAILS_TTL,
                false,
            )
            .await?;
        let data = Self::strip_tv_credits(data);
        Ok(self
            .with_english_trailers(data, &path, &language, vec![], TV_DETAILS_TTL)
            .await)
    }

    pub async fn tv_for_scan(&self, id: i64) -> Result<Value> {
        let data = self
            .get_with(
                &format!("/tv/{id}"),
                vec![
                    ("language", some(&self.locale)),
                    ("append_to_response", some(TV_SCAN_APPEND)),
                ],
                SCAN_TTL,
                true,
            )
            .await?;
        Ok(Self::strip_tv_credits(data))
    }

    pub async fn season(&self, tv_id: i64, season: i64, language: Option<&str>) -> Result<Value> {
        let mut data = self
            .get(
                &format!("/tv/{tv_id}/season/{season}"),
                vec![
                    ("language", opt(language)),
                    ("append_to_response", some("external_ids")),
                ],
            )
            .await?;
        if let Some(episodes) = data["episodes"].as_array_mut() {
            for e in episodes {
                if let Some(still) = e["still_path"].as_str().filter(|s| !s.is_empty()) {
                    e["still_path"] = json!(format!("https://image.tmdb.org/t/p/original/{still}"));
                }
            }
        }
        Ok(data)
    }

    async fn page(&self, path: String, page: i64, language: Option<&str>) -> Result<Value> {
        self.get(
            &path,
            vec![
                ("page", some(page)),
                ("language", some(self.lang(language))),
            ],
        )
        .await
    }

    pub async fn movie_recommendations(
        &self,
        id: i64,
        page: i64,
        language: Option<&str>,
    ) -> Result<Value> {
        self.page(format!("/movie/{id}/recommendations"), page, language)
            .await
    }
    pub async fn movie_similar(&self, id: i64, page: i64, language: Option<&str>) -> Result<Value> {
        self.page(format!("/movie/{id}/similar"), page, language)
            .await
    }
    pub async fn movies_by_keyword(
        &self,
        id: i64,
        page: i64,
        language: Option<&str>,
    ) -> Result<Value> {
        self.page(format!("/keyword/{id}/movies"), page, language)
            .await
    }
    pub async fn tv_recommendations(
        &self,
        id: i64,
        page: i64,
        language: Option<&str>,
    ) -> Result<Value> {
        self.page(format!("/tv/{id}/recommendations"), page, language)
            .await
    }
    pub async fn tv_similar(&self, id: i64, page: i64, language: Option<&str>) -> Result<Value> {
        self.page(format!("/tv/{id}/similar"), page, language).await
    }

    fn original_language(&self, requested: &Option<String>) -> Option<String> {
        match requested.as_deref() {
            Some("all") => None,
            Some(l) if !l.is_empty() => Some(l.to_string()),
            _ => Some(self.original_language.clone()).filter(|l| !l.is_empty()),
        }
    }

    fn date_range(gte: &Option<String>, lte: &Option<String>) -> (Option<String>, Option<String>) {
        let future = (time::OffsetDateTime::now_utc() + time::Duration::days(547))
            .date()
            .to_string();
        let past = "1900-01-01".to_string();
        let gte_out = match (gte, lte) {
            (None, Some(_)) => Some(past),
            _ => gte.clone(),
        };
        let lte_out = match (gte, lte) {
            (Some(_), None) => Some(future),
            _ => lte.clone(),
        };
        (gte_out, lte_out)
    }

    pub async fn discover_movies(&self, o: &DiscoverOptions) -> Result<Value> {
        let (gte, lte) = Self::date_range(&o.date_gte, &o.date_lte);
        self.get(
            "/discover/movie",
            vec![
                (
                    "sort_by",
                    some(
                        o.sort_by
                            .clone()
                            .unwrap_or_else(|| "popularity.desc".into()),
                    ),
                ),
                ("page", some(o.page.unwrap_or(1))),
                ("include_adult", some(false)),
                ("include_video", some(true)),
                ("language", some(self.lang(o.language.as_deref()))),
                ("region", some(&self.discover_region)),
                (
                    "with_original_language",
                    self.original_language(&o.original_language),
                ),
                ("primary_release_date.gte", gte),
                ("primary_release_date.lte", lte),
                ("with_genres", o.genre.clone()),
                ("with_companies", o.studio.clone()),
                ("with_keywords", o.keywords.clone()),
                ("without_keywords", o.exclude_keywords.clone()),
                ("with_runtime.gte", o.runtime_gte.clone()),
                ("with_runtime.lte", o.runtime_lte.clone()),
                ("vote_average.gte", o.vote_average_gte.clone()),
                ("vote_average.lte", o.vote_average_lte.clone()),
                ("vote_count.gte", o.vote_count_gte.clone()),
                ("vote_count.lte", o.vote_count_lte.clone()),
                ("watch_region", o.watch_region.clone()),
                ("with_watch_providers", o.watch_providers.clone()),
                ("certification", o.certification.clone()),
                ("certification.gte", o.certification_gte.clone()),
                ("certification.lte", o.certification_lte.clone()),
                ("certification_country", o.certification_country.clone()),
            ],
        )
        .await
    }

    pub async fn discover_tv(&self, o: &DiscoverOptions) -> Result<Value> {
        let (gte, lte) = Self::date_range(&o.date_gte, &o.date_lte);
        self.get(
            "/discover/tv",
            vec![
                (
                    "sort_by",
                    some(
                        o.sort_by
                            .clone()
                            .unwrap_or_else(|| "popularity.desc".into()),
                    ),
                ),
                ("page", some(o.page.unwrap_or(1))),
                ("language", some(self.lang(o.language.as_deref()))),
                ("region", some(&self.discover_region)),
                ("first_air_date.gte", gte),
                ("first_air_date.lte", lte),
                (
                    "with_original_language",
                    self.original_language(&o.original_language),
                ),
                (
                    "include_null_first_air_dates",
                    some(o.include_empty_release_date),
                ),
                ("with_genres", o.genre.clone()),
                ("with_networks", o.network.clone()),
                ("with_keywords", o.keywords.clone()),
                ("without_keywords", o.exclude_keywords.clone()),
                ("with_runtime.gte", o.runtime_gte.clone()),
                ("with_runtime.lte", o.runtime_lte.clone()),
                ("vote_average.gte", o.vote_average_gte.clone()),
                ("vote_average.lte", o.vote_average_lte.clone()),
                ("vote_count.gte", o.vote_count_gte.clone()),
                ("vote_count.lte", o.vote_count_lte.clone()),
                ("with_watch_providers", o.watch_providers.clone()),
                ("watch_region", o.watch_region.clone()),
                ("with_status", o.with_status.clone()),
                ("certification", o.certification.clone()),
                ("certification.gte", o.certification_gte.clone()),
                ("certification.lte", o.certification_lte.clone()),
                ("certification_country", o.certification_country.clone()),
            ],
        )
        .await
    }

    pub async fn upcoming_movies(&self, page: i64, language: Option<&str>) -> Result<Value> {
        self.get(
            "/movie/upcoming",
            vec![
                ("page", some(page)),
                ("language", some(self.lang(language))),
                (
                    "region",
                    Some(self.discover_region.clone()).filter(|r| !r.is_empty()),
                ),
                (
                    "originalLanguage",
                    Some(self.original_language.clone()).filter(|r| !r.is_empty()),
                ),
            ],
        )
        .await
    }

    pub async fn trending(
        &self,
        kind: &str,
        page: i64,
        window: &str,
        language: Option<&str>,
    ) -> Result<Value> {
        let mut params: Params = vec![
            ("page", some(page)),
            ("language", some(self.lang(language))),
        ];
        if kind == "all" {
            params.push((
                "region",
                Some(self.discover_region.clone()).filter(|r| !r.is_empty()),
            ));
        }
        self.get(&format!("/trending/{kind}/{window}"), params)
            .await
    }

    pub async fn find_external(&self, id: &str, source: &str, scan: bool) -> Result<Value> {
        self.get_with(
            &format!("/find/{id}"),
            vec![
                (
                    "external_source",
                    some(if source == "imdb" {
                        "imdb_id"
                    } else {
                        "tvdb_id"
                    }),
                ),
                ("language", some(&self.locale)),
            ],
            if scan { SCAN_TTL } else { DEFAULT_TTL },
            scan,
        )
        .await
    }

    /// The TMDB id for an IMDb id, movie first, as library scans need it
    pub async fn resolve_imdb_for_scan(&self, imdb_id: &str) -> Result<i64> {
        let found = self.find_external(imdb_id, "imdb", true).await?;
        if let Some(id) = found["movie_results"][0]["id"].as_i64() {
            let movie = self
                .get_with(&format!("/movie/{id}"), vec![], SCAN_TTL, true)
                .await?;
            return movie["id"].as_i64().ok_or_else(|| anyhow::anyhow!("no id"));
        }
        if let Some(id) = found["tv_results"][0]["id"].as_i64() {
            return self.tv_for_scan(id).await?["id"]
                .as_i64()
                .ok_or_else(|| anyhow::anyhow!("no id"));
        }
        bail!("[TMDB] Failed to find a title with the provided IMDB id")
    }

    async fn resolve_tvdb(&self, tvdb_id: i64, scan: bool) -> Result<i64> {
        let found = self
            .find_external(&tvdb_id.to_string(), "tvdb", scan)
            .await?;
        found["tv_results"][0]["id"].as_i64().ok_or_else(|| {
            anyhow::anyhow!("[TMDB] Failed to find a TV show with the provided TVDB id: {tvdb_id}")
        })
    }

    pub async fn show_by_tvdb(&self, tvdb_id: i64, language: Option<&str>) -> Result<Value> {
        let id = self.resolve_tvdb(tvdb_id, false).await?;
        self.tv(id, language).await
    }

    pub async fn show_by_tvdb_for_scan(&self, tvdb_id: i64) -> Result<Value> {
        let id = self.resolve_tvdb(tvdb_id, true).await?;
        self.tv_for_scan(id).await
    }

    pub async fn collection(&self, id: i64, language: Option<&str>) -> Result<Value> {
        self.get(
            &format!("/collection/{id}"),
            vec![("language", some(self.lang(language)))],
        )
        .await
    }

    fn sorted_by(mut list: Vec<Value>, key: &str) -> Vec<Value> {
        list.sort_by(|a, b| {
            a[key]
                .as_str()
                .unwrap_or("")
                .cmp(b[key].as_str().unwrap_or(""))
        });
        list
    }

    pub async fn regions(&self) -> Result<Vec<Value>> {
        let data = self
            .get_with("/configuration/countries", vec![], 86400, false)
            .await?;
        Ok(Self::sorted_by(
            data.as_array().cloned().unwrap_or_default(),
            "english_name",
        ))
    }

    pub async fn languages(&self) -> Result<Vec<Value>> {
        let data = self
            .get_with("/configuration/languages", vec![], 86400, false)
            .await?;
        Ok(Self::sorted_by(
            data.as_array().cloned().unwrap_or_default(),
            "english_name",
        ))
    }

    pub async fn studio(&self, id: i64) -> Result<Value> {
        self.get(&format!("/company/{id}"), vec![]).await
    }

    pub async fn network(&self, id: i64) -> Result<Value> {
        self.get(&format!("/network/{id}"), vec![]).await
    }

    /// Genres, with English names where the language has none, sorted by name
    pub async fn genres(&self, kind: &str, language: Option<&str>) -> Result<Vec<Value>> {
        let language = self.lang(language);
        let path = format!("/genre/{kind}/list");
        let data = self
            .get_with(&path, vec![("language", some(&language))], 86400, false)
            .await?;
        let mut genres = data["genres"].as_array().cloned().unwrap_or_default();
        let missing = genres
            .iter()
            .any(|g| g["name"].as_str().is_none_or(str::is_empty));
        if !language.starts_with("en") && missing {
            let english = self
                .get_with(&path, vec![("language", some("en"))], 86400, false)
                .await?;
            for g in genres
                .iter_mut()
                .filter(|g| g["name"].as_str().is_none_or(str::is_empty))
            {
                let name = english["genres"]
                    .as_array()
                    .and_then(|l| l.iter().find(|e| e["id"] == g["id"]))
                    .and_then(|e| e["name"].as_str())
                    .unwrap_or("");
                g["name"] = json!(name);
            }
        }
        genres.retain(|g| g["name"].as_str().is_some_and(|n| !n.is_empty()));
        Ok(Self::sorted_by(genres, "name"))
    }

    pub async fn certifications(&self, kind: &str) -> Result<Value> {
        self.get_with(
            &format!("/certification/{kind}/list"),
            vec![],
            604800,
            false,
        )
        .await
    }

    pub async fn keyword(&self, id: i64) -> Result<Option<Value>> {
        match self
            .get_with(&format!("/keyword/{id}"), vec![], 604800, false)
            .await
        {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.downcast_ref::<NotFound>().is_some_and(|n| n.0 == 404) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn search_keyword(&self, query: &str, page: i64) -> Result<Value> {
        self.get_with(
            "/search/keyword",
            vec![("query", some(query)), ("page", some(page))],
            86400,
            false,
        )
        .await
    }

    pub async fn search_company(&self, query: &str, page: i64) -> Result<Value> {
        self.get_with(
            "/search/company",
            vec![("query", some(query)), ("page", some(page))],
            86400,
            false,
        )
        .await
    }

    pub async fn watch_provider_regions(&self, language: Option<&str>) -> Result<Value> {
        let language = language
            .map(str::to_string)
            .or(Some(self.original_language.clone()).filter(|l| !l.is_empty()));
        let data = self
            .get_with(
                "/watch/providers/regions",
                vec![("language", language)],
                86400,
                false,
            )
            .await?;
        Ok(data["results"].clone())
    }

    pub async fn watch_providers(
        &self,
        kind: &str,
        region: &str,
        language: Option<&str>,
    ) -> Result<Value> {
        let language = language
            .map(str::to_string)
            .or(Some(self.original_language.clone()).filter(|l| !l.is_empty()));
        let data = self
            .get_with(
                &format!("/watch/providers/{kind}"),
                vec![("language", language), ("watch_region", some(region))],
                86400,
                false,
            )
            .await?;
        Ok(data["results"].clone())
    }
}

/// Whether an error is TMDB saying the thing does not exist
pub fn is_not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NotFound>().is_some_and(|n| n.0 == 404)
}
