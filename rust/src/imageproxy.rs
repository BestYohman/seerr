//! Seerr's image cache, with the same folders and file names in config/cache/images,
//! so both versions share it. Used for avatars and, when turned on, TMDB pictures.

use crate::http::SendNode;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use base64::Engine;
use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;

/// Every entry also costs a directory block and up to a block of file slack
const ENTRY_OVERHEAD: u64 = 8192;

#[derive(Debug, Clone)]
pub struct Meta {
    pub cur_revalidate: u64,
    pub is_stale: bool,
    pub etag: String,
    pub extension: String,
    pub cache_key: String,
    pub cache_miss: bool,
}

#[derive(Debug, Clone)]
pub struct Image {
    pub meta: Meta,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
struct CacheIndex {
    total: u64,
    order: VecDeque<(String, u64)>,
}

impl CacheIndex {
    fn set(&mut self, key: &str, size: u64) {
        self.delete(key);
        self.order.push_back((key.to_string(), size));
        self.total += size;
    }

    fn delete(&mut self, key: &str) {
        if let Some(i) = self.order.iter().position(|(k, _)| k == key) {
            let (_, size) = self.order.remove(i).unwrap();
            self.total -= size;
        }
    }

    fn evict_oldest(&mut self, max: u64) -> Vec<String> {
        let mut evicted = Vec::new();
        while self.total > max {
            let Some((key, size)) = self.order.pop_front() else {
                break;
            };
            self.total -= size;
            evicted.push(key);
        }
        evicted
    }
}

pub struct ImageProxy {
    key: String,
    base_url: String,
    version: u32,
    max_size: Option<u64>,
    directory: PathBuf,
    http: reqwest::Client,
    headers: Vec<(String, String)>,
    index: OnceCell<Mutex<CacheIndex>>,
    pending: tokio::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// axios-rate-limit: at most this many downloads in any second
    per_second: Option<usize>,
    recent: tokio::sync::Mutex<std::collections::VecDeque<std::time::Instant>>,
}

impl ImageProxy {
    pub fn new(config: &Path, http: &reqwest::Client, key: &str, base_url: &str) -> Self {
        ImageProxy {
            key: key.to_string(),
            base_url: base_url.to_string(),
            version: 1,
            max_size: None,
            directory: config.join("cache").join("images").join(key),
            http: http.clone(),
            headers: Vec::new(),
            index: OnceCell::new(),
            pending: Default::default(),
            per_second: None,
            recent: Default::default(),
        }
    }

    /// Seerr's { maxRequests, maxRPS } limit (maxRPS wins: requests per second)
    pub fn with_rate_limit(mut self, per_second: usize) -> Self {
        self.per_second = Some(per_second);
        self
    }

    /// Waits until another download fits in the last second's allowance
    async fn wait_turn(&self) {
        let Some(limit) = self.per_second else { return };
        loop {
            let wait = {
                let mut recent = self.recent.lock().await;
                let now = std::time::Instant::now();
                while recent
                    .front()
                    .is_some_and(|t| now.duration_since(*t).as_millis() >= 1000)
                {
                    recent.pop_front();
                }
                if recent.len() < limit {
                    recent.push_back(now);
                    None
                } else {
                    recent.front().map(|t| {
                        std::time::Duration::from_millis(1000)
                            .saturating_sub(now.duration_since(*t))
                    })
                }
            };
            match wait {
                None => return,
                Some(d) => tokio::time::sleep(d).await,
            }
        }
    }

    pub fn with_max_size(mut self, bytes: u64) -> Self {
        self.max_size = Some(bytes);
        self
    }

    pub fn with_version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Seerr's cache key: sha256 of the cache name, version and address, in base64
    fn cache_key(&self, path: &str) -> String {
        let mut hash = Sha256::new();
        hash.update(self.key.as_bytes());
        hash.update(self.version.to_string().as_bytes());
        hash.update(path.as_bytes());
        base64::engine::general_purpose::STANDARD
            .encode(hash.finalize())
            .replace('/', "-")
    }

    /// The image from the cache, or fetched now. A stale one is refreshed in the background.
    pub async fn get(self: &Arc<Self>, path: &str, fallback: Option<&str>) -> Result<Image> {
        let key = self.cache_key(path);
        if let Some(image) = self.read(&key).await {
            if image.meta.is_stale {
                let this = self.clone();
                let path = path.to_string();
                tokio::spawn(async move {
                    let _ = this.fetch(&path, &key).await;
                });
            }
            return Ok(image);
        }
        match self.fetch(path, &key).await {
            Ok(image) => Ok(image),
            Err(e) => match fallback {
                Some(fallback) => Box::pin(self.get(fallback, None)).await,
                None => Err(e),
            },
        }
    }

    pub async fn clear_image(&self, path: &str) {
        let key = self.cache_key(path);
        if tokio::fs::remove_dir_all(self.directory.join(&key))
            .await
            .is_ok()
            && let Some(index) = self.index.get()
        {
            index.lock().unwrap().delete(&key);
        }
    }

    async fn read(&self, key: &str) -> Option<Image> {
        let folder = self.directory.join(key);
        let mut entries = tokio::fs::read_dir(&folder).await.ok()?;
        let entry = entries.next_entry().await.ok()??;
        let name = entry.file_name().to_string_lossy().to_string();
        let parts: Vec<&str> = name.split('.').collect();
        let max_age: u64 = parts.first()?.parse().ok()?;
        let expire_at: u128 = parts.get(1)?.parse().ok()?;
        let bytes = tokio::fs::read(entry.path()).await.ok()?;
        Some(Image {
            meta: Meta {
                cur_revalidate: max_age,
                is_stale: now_ms() > expire_at,
                etag: parts.get(2).unwrap_or(&"").to_string(),
                extension: parts.get(3).unwrap_or(&"").to_string(),
                cache_key: key.to_string(),
                cache_miss: false,
            },
            bytes,
        })
    }

    async fn fetch(&self, path: &str, key: &str) -> Result<Image> {
        // One download per image at a time
        let lock = self
            .pending
            .lock()
            .await
            .entry(key.to_string())
            .or_default()
            .clone();
        let _guard = lock.lock().await;

        let url = if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else {
            format!("{}{path}", self.base_url)
        };
        self.wait_turn().await;
        let mut request = self.http.get(&url);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let response = request.send_node().await?;
        if !response.status().is_success() {
            bail!("the image answered {}", response.status());
        }
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string()
        };
        let content_type = header("content-type");
        let extension =
            mime_guess::get_mime_extensions_str(content_type.split(';').next().unwrap_or(""))
                .and_then(|list| preferred_extension(&content_type, list))
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>();
        let max_age = header("cache-control")
            .split('=')
            .nth(1)
            .and_then(|v| v.split(',').next())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(86400);
        let etag: String = header("etag")
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let bytes = response.bytes().await?.to_vec();
        let expire_at = now_ms() + max_age as u128 * 1000;

        let folder = self.directory.join(key);
        let _ = tokio::fs::remove_dir_all(&folder).await;
        tokio::fs::create_dir_all(&folder).await?;
        tokio::fs::write(
            folder.join(format!("{max_age}.{expire_at}.{etag}.{extension}")),
            &bytes,
        )
        .await?;
        self.track(key, bytes.len() as u64).await;

        Ok(Image {
            meta: Meta {
                cur_revalidate: max_age,
                is_stale: false,
                etag,
                extension,
                cache_key: key.to_string(),
                cache_miss: true,
            },
            bytes,
        })
    }

    async fn track(&self, key: &str, size: u64) {
        let Some(max) = self.max_size else { return };
        let index = self
            .index
            .get_or_init(|| async { Mutex::new(self.load_index().await) })
            .await;
        let evicted = {
            let mut index = index.lock().unwrap();
            index.set(key, size + ENTRY_OVERHEAD);
            index.evict_oldest(max)
        };
        for key in evicted {
            let _ = tokio::fs::remove_dir_all(self.directory.join(key)).await;
        }
    }

    async fn load_index(&self) -> CacheIndex {
        let mut entries = Vec::new();
        if let Ok(mut folders) = tokio::fs::read_dir(&self.directory).await {
            while let Ok(Some(folder)) = folders.next_entry().await {
                let mut size = ENTRY_OVERHEAD;
                let mut written = std::time::SystemTime::UNIX_EPOCH;
                if let Ok(mut files) = tokio::fs::read_dir(folder.path()).await {
                    while let Ok(Some(file)) = files.next_entry().await {
                        if let Ok(meta) = file.metadata().await {
                            size += meta.len();
                            written = written.max(meta.modified().unwrap_or(written));
                        }
                    }
                }
                entries.push((
                    folder.file_name().to_string_lossy().to_string(),
                    size,
                    written,
                ));
            }
        }
        entries.sort_by_key(|e| e.2);
        let mut index = CacheIndex::default();
        for (key, size, _) in entries {
            index.set(&key, size);
        }
        index
    }

    /// Removes images past their date, as the "image cache cleanup" job does
    pub async fn clear_expired(config: &Path, key: &str) -> usize {
        let directory = config.join("cache").join("images").join(key);
        let mut removed = 0;
        let Ok(mut folders) = tokio::fs::read_dir(&directory).await else {
            return 0;
        };
        while let Ok(Some(folder)) = folders.next_entry().await {
            let Ok(mut files) = tokio::fs::read_dir(folder.path()).await else {
                continue;
            };
            while let Ok(Some(file)) = files.next_entry().await {
                let name = file.file_name().to_string_lossy().to_string();
                let expired = name
                    .split('.')
                    .nth(1)
                    .and_then(|v| v.parse::<u128>().ok())
                    .is_some_and(|at| now_ms() > at);
                if expired && tokio::fs::remove_dir_all(folder.path()).await.is_ok() {
                    removed += 1;
                    break;
                }
            }
        }
        removed
    }

    /// Size and number of images, for the Jobs & Cache page
    pub async fn stats(config: &Path, key: &str) -> (u64, usize) {
        fn size(dir: &Path) -> u64 {
            std::fs::read_dir(dir)
                .map(|entries| {
                    entries
                        .flatten()
                        .map(|e| match e.file_type() {
                            Ok(t) if t.is_dir() => size(&e.path()),
                            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
                            _ => 0,
                        })
                        .sum()
                })
                .unwrap_or(0)
        }
        let directory = config.join("cache").join("images").join(key);
        let count = std::fs::read_dir(&directory)
            .map(|e| e.count())
            .unwrap_or(0);
        (size(&directory), count)
    }
}

/// The extension the mime module would pick first
fn preferred_extension(content_type: &str, list: &'static [&'static str]) -> Option<&'static str> {
    let base = content_type.split(';').next().unwrap_or("").trim();
    match base {
        "image/jpeg" => Some("jpeg"),
        "image/svg+xml" => Some("svg"),
        "application/json" => Some("json"),
        _ => list.first().copied(),
    }
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

const MAX_CACHE_SIZE: u64 = 1024 * 1024 * 1024;

fn tmdb_proxy(app: &crate::state::AppState) -> &'static Arc<ImageProxy> {
    static PROXY: std::sync::OnceLock<Arc<ImageProxy>> = std::sync::OnceLock::new();
    PROXY.get_or_init(|| {
        Arc::new(
            ImageProxy::new(&app.config, &app.http, "tmdb", "https://image.tmdb.org")
                .with_rate_limit(50)
                .with_max_size(MAX_CACHE_SIZE),
        )
    })
}

fn tvdb_proxy(app: &crate::state::AppState) -> &'static Arc<ImageProxy> {
    static PROXY: std::sync::OnceLock<Arc<ImageProxy>> = std::sync::OnceLock::new();
    PROXY.get_or_init(|| {
        Arc::new(
            ImageProxy::new(
                &app.config,
                &app.http,
                "tvdb",
                "https://artworks.thetvdb.com",
            )
            .with_rate_limit(50)
            .with_max_size(MAX_CACHE_SIZE),
        )
    })
}

fn allowed_segment(segment: &str) -> bool {
    static PLAIN: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^[\w.-]+$").unwrap());
    static DUOTONE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^w\d+_filter\(duotone,[\da-f]{6},[\da-f]{6}\)$").unwrap()
    });
    segment != "." && segment != ".." && (PLAIN.is_match(segment) || DUOTONE.is_match(segment))
}

/// GET /imageproxy/{type}/{*path}: TMDB and TVDB pictures from the image cache
pub async fn route(
    axum::extract::State(app): axum::extract::State<crate::state::AppRef>,
    axum::extract::Path((kind, path)): axum::extract::Path<(String, String)>,
) -> axum::response::Response {
    use crate::error::ApiError;
    use axum::response::IntoResponse;
    if !app.settings.bool("/main/cacheImages") {
        return ApiError::message(404, "Image caching is disabled.").into_response();
    }
    // Express hands over the path split at "/", decoded; Seerr joins it again
    let decoded: Vec<String> = path
        .split('/')
        .map(|s| crate::gate::js::decode_uri_component(s).unwrap_or_else(|| s.to_string()))
        .collect();
    let joined = format!("/{}", decoded.join("/"));
    if joined.starts_with("//") || joined.contains("://") {
        tracing::error!(imagePath = %joined, "Invalid URL for image proxy");
        return ApiError::message(403, "Invalid URL for image proxy.").into_response();
    }
    let segments: Vec<&str> = joined.split('/').filter(|s| !s.is_empty()).collect();
    if !segments.iter().all(|s| allowed_segment(s)) {
        return ApiError::message(400, "Invalid image path.").into_response();
    }
    let image_path = format!("/{}", segments.join("/"));
    let proxy = match kind.as_str() {
        "tmdb" => tmdb_proxy(&app),
        "tvdb" => tvdb_proxy(&app),
        _ => {
            tracing::error!(imagePath = %image_path, r#type = %kind, "Unsupported image type");
            return ApiError::message(400, "Unsupported image type.").into_response();
        }
    };
    match proxy.get(&image_path, None).await {
        Ok(image) => (
            [
                ("content-type", format!("image/{}", image.meta.extension)),
                (
                    "cache-control",
                    format!("public, max-age={}", image.meta.cur_revalidate),
                ),
                ("os-cache-key", image.meta.cache_key.clone()),
                (
                    "os-cache-status",
                    if image.meta.cache_miss { "MISS" } else { "HIT" }.to_string(),
                ),
            ],
            image.bytes,
        )
            .into_response(),
        Err(e) => {
            tracing::error!(imagePath = %image_path, errorMessage = %e, "Failed to proxy image");
            ApiError::message(500, "Failed to proxy image.").into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_seerr() {
        // sha256("avatar" + "1" + path) in base64 with / as -
        let proxy = ImageProxy::new(Path::new("/tmp"), &reqwest::Client::new(), "avatar", "");
        let key = proxy.cache_key("https://gravatar.com/avatar/x");
        assert_eq!(key, "l4Ch6EeXhZa-jjRZcNsYNB3wNU71NvwFzOpPywKNl5I=");
        assert!(!key.contains('/'));
    }

    #[test]
    fn oldest_go_first() {
        let mut index = CacheIndex::default();
        index.set("a", 10);
        index.set("b", 10);
        index.set("a", 10);
        assert_eq!(index.evict_oldest(10), vec!["b".to_string()]);
        assert_eq!(index.total, 10);
    }
}
