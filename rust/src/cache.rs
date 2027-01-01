//! Seerr's caches of other services' answers, with the same names, sizes and
//! lifetimes, and the numbers the Jobs & Cache page shows.

use crate::http::{SendNode, StatusNode};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const DEFAULT_TTL: u64 = 300;
const OBJECT_VALUE_SIZE: usize = 80;
const ARRAY_VALUE_SIZE: usize = 40;

struct Entry {
    value: Value,
    expires: Instant,
    used: u64,
    ksize: usize,
    vsize: usize,
}

pub struct Cache {
    pub id: &'static str,
    pub name: &'static str,
    max: usize,
    ttl: u64,
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<String, Entry>,
    clock: u64,
    hits: u64,
    misses: u64,
}

/// Seerr's estimate of a value's size
fn value_size(value: &Value) -> usize {
    match value {
        Value::String(s) => s.encode_utf16().count(),
        Value::Array(a) => ARRAY_VALUE_SIZE * a.len(),
        Value::Number(_) | Value::Bool(_) => 8,
        Value::Object(o) => OBJECT_VALUE_SIZE * o.len(),
        Value::Null => 0,
    }
}

impl Cache {
    fn new(id: &'static str, name: &'static str, max: usize, ttl: Option<u64>) -> Self {
        Cache {
            id,
            name,
            max,
            ttl: match ttl {
                Some(t) => t,
                None => DEFAULT_TTL,
            },
            inner: Mutex::new(Inner {
                entries: HashMap::new(),
                clock: 0,
                hits: 0,
                misses: 0,
            }),
        }
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        let mut inner = self.inner.lock().unwrap();
        inner.clock += 1;
        let clock = inner.clock;
        let now = Instant::now();
        let found = match inner.entries.get_mut(key) {
            Some(e) if e.expires > now => {
                e.used = clock;
                Some(e.value.clone())
            }
            Some(_) => {
                inner.entries.remove(key);
                None
            }
            None => None,
        };
        match found {
            Some(v) => {
                inner.hits += 1;
                Some(v)
            }
            None => {
                inner.misses += 1;
                None
            }
        }
    }

    pub fn set(&self, key: &str, value: Value) {
        self.set_for(key, value, self.ttl);
    }

    pub fn set_for(&self, key: &str, value: Value, ttl_seconds: u64) {
        let mut inner = self.inner.lock().unwrap();
        inner.clock += 1;
        let used = inner.clock;
        let now = Instant::now();
        inner.entries.retain(|_, e| e.expires > now);
        if !inner.entries.contains_key(key)
            && inner.entries.len() >= self.max
            && let Some(oldest) = inner
                .entries
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone())
        {
            inner.entries.remove(&oldest);
        }
        let entry = Entry {
            ksize: key.encode_utf16().count(),
            vsize: value_size(&value),
            value,
            expires: now + Duration::from_secs(ttl_seconds),
            used,
        };
        inner.entries.insert(key.to_string(), entry);
    }

    pub fn delete(&self, key: &str) {
        self.inner.lock().unwrap().entries.remove(key);
    }

    pub fn flush(&self) {
        let mut inner = self.inner.lock().unwrap();
        *inner = Inner::default();
    }

    pub fn stats(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        let now = Instant::now();
        let live = inner.entries.values().filter(|e| e.expires > now);
        let (keys, ksize, vsize) = live.fold((0, 0, 0), |(k, ks, vs), e| {
            (k + 1, ks + e.ksize, vs + e.vsize)
        });
        json!({
            "hits": inner.hits,
            "misses": inner.misses,
            "keys": keys,
            "ksize": ksize,
            "vsize": vsize,
        })
    }
}

pub fn all() -> &'static [Cache] {
    static CACHES: OnceLock<Vec<Cache>> = OnceLock::new();
    CACHES.get_or_init(|| {
        vec![
            Cache::new("tmdb", "The Movie Database API", 1000, Some(21600)),
            Cache::new(
                "tmdbscan",
                "The Movie Database API (Library Scans)",
                2000,
                Some(900),
            ),
            Cache::new("radarr", "Radarr API", 64, None),
            Cache::new("sonarr", "Sonarr API", 64, None),
            Cache::new("rt", "Rotten Tomatoes API", 500, Some(43200)),
            Cache::new("imdb", "IMDB Radarr Proxy", 500, Some(43200)),
            Cache::new("github", "GitHub API", 16, Some(21600)),
            Cache::new("plextv", "Plex TV", 5000, Some(86400 * 7)),
            Cache::new("plexwatchlist", "Plex Watchlist", 500, None),
            Cache::new("tvdb", "The TVDB API", 500, Some(21600)),
        ]
    })
}

pub fn get(id: &str) -> &'static Cache {
    all().iter().find(|c| c.id == id).expect("a known cache")
}

/// A GET request whose JSON answer is kept in a cache, as Seerr's ExternalAPI does
pub async fn get_json(
    cache: &Cache,
    request: reqwest::RequestBuilder,
    key: &str,
) -> anyhow::Result<Value> {
    if let Some(v) = cache.get(key) {
        return Ok(v);
    }
    let value: Value = request
        .send_node()
        .await?
        .error_for_status_node()?
        .json()
        .await?;
    cache.set(key, value.clone());
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_forgets_the_least_used() {
        let cache = Cache::new("t", "Test", 2, Some(60));
        cache.set("a", json!({"x": 1}));
        cache.set("b", json!("hello"));
        assert!(cache.get("a").is_some());
        cache.set("c", json!([1, 2]));
        assert!(cache.get("b").is_none());
        let stats = cache.stats();
        assert_eq!(stats["keys"], 2);
        assert_eq!(stats["hits"], 1);
        assert_eq!(stats["misses"], 1);
        assert_eq!(stats["vsize"], 80 + 80);
    }
}
