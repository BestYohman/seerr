//! Settings > Network, applied when Seerr starts: an HTTP(S) proxy with its
//! bypass rules, IPv4 first, and the DNS cache (the dns-caching package Seerr
//! uses, with the same statistics for Settings > Jobs & Cache).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::settings::Settings;

/// The HTTP client every outgoing request uses, set up from Settings > Network
pub fn client(settings: &Settings) -> reqwest::Client {
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("Seerr/{}", crate::state::version()))
        .timeout(Duration::from_secs(20));
    let ipv4_first = settings.bool("/network/forceIpv4First");
    if ipv4_first {
        builder = builder.local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    }
    if settings.bool("/network/dnsCache/enabled") {
        let min = settings.value("/network/dnsCache/forceMinTtl").as_f64();
        let max = settings.value("/network/dnsCache/forceMaxTtl").as_f64();
        let cache = DnsCache::initialize(min, max, ipv4_first);
        builder = builder.dns_resolver(cache);
    }
    let proxy = settings.value("/network/proxy");
    if proxy["enabled"] == Value::Bool(true) {
        let scheme = if proxy["useSsl"] == Value::Bool(true) {
            "https"
        } else {
            "http"
        };
        let url = format!(
            "{scheme}://{}:{}",
            proxy["hostname"].as_str().unwrap_or(""),
            crate::gate::js::string_of(&proxy["port"])
        );
        match reqwest::Url::parse(&url) {
            Ok(proxy_url) => {
                let rules = proxy.clone();
                let mut p = reqwest::Proxy::custom(move |target| {
                    let host = target
                        .host_str()
                        .unwrap_or("")
                        .trim_start_matches('[')
                        .trim_end_matches(']');
                    if skip(&rules, host) {
                        None
                    } else {
                        Some(proxy_url.clone())
                    }
                });
                let user = proxy["user"].as_str().unwrap_or("");
                let password = proxy["password"].as_str().unwrap_or("");
                if !user.is_empty() && !password.is_empty() {
                    p = p.basic_auth(user, password);
                }
                builder = builder.proxy(p);
            }
            Err(e) => tracing::error!(label = "Proxy", "Failed to connect to the proxy: {e}"),
        }
    }
    builder.build().expect("the HTTP client starts")
}

/// Seerr then checks the proxy by asking Google for its headers
pub async fn check_proxy(settings: &Settings, http: &reqwest::Client) {
    if settings.value("/network/proxy/enabled") != Value::Bool(true) {
        return;
    }
    use crate::http::SendNode;
    match http.head("https://www.google.com").send_node().await {
        Ok(_) => tracing::debug!(label = "Proxy", "HTTP(S) proxy connected successfully"),
        Err(e) => {
            let cause = std::error::Error::source(&e.inner)
                .map(|c| c.to_string())
                .unwrap_or_else(|| "undefined".into());
            tracing::error!(
                label = "Proxy",
                "Failed to connect to the proxy: {}: {cause}",
                e.message
            )
        }
    }
}

/// Addresses that go around the proxy: local ones (when asked) and the bypass list
fn skip(rules: &Value, host: &str) -> bool {
    if rules["bypassLocalAddresses"] == Value::Bool(true) && is_local(host) {
        return true;
    }
    for address in rules["bypassFilter"].as_str().unwrap_or("").split(',') {
        let a = address.trim();
        if a.is_empty() {
            continue;
        }
        if let Some(domain) = a.strip_prefix('*') {
            if host.ends_with(domain) {
                return true;
            }
        } else if host == a {
            return true;
        }
    }
    false
}

fn is_local(host: &str) -> bool {
    if matches!(host, "localhost" | "127.0.0.1" | "::1") {
        return true;
    }
    static PRIVATE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(10\.|172\.(1[6-9]|2[0-9]|3[0-1])\.|192\.168\.)").unwrap()
    });
    PRIVATE.is_match(host)
}

#[derive(Clone, Debug)]
struct Entry {
    ipv4: Vec<IpAddr>,
    ipv6: Vec<IpAddr>,
    active: IpAddr,
    family: u8,
    stored: Instant,
    /// Milliseconds; can be negative, as dns-caching allows
    ttl: f64,
    hits: u64,
    misses: u64,
    used: u64,
}

#[derive(Default)]
struct Stats {
    hits: u64,
    misses: u64,
    failures: u64,
    ipv4_fallbacks: u64,
}

pub struct DnsCache {
    entries: Mutex<HashMap<String, Entry>>,
    stats: Mutex<Stats>,
    min_ttl: f64,
    max_ttl: f64,
    force_ipv4: bool,
    resolver: Option<hickory_resolver::TokioResolver>,
    counter: std::sync::atomic::AtomicU64,
}

const MAX_ENTRIES: usize = 500;
const MAX_RETRIES: u32 = 3;

static CACHE: OnceLock<Arc<DnsCache>> = OnceLock::new();

/// The DNS cache, when it is on
pub fn dns_cache() -> Option<&'static Arc<DnsCache>> {
    CACHE.get()
}

impl DnsCache {
    fn initialize(
        min_seconds: Option<f64>,
        max_seconds: Option<f64>,
        force_ipv4: bool,
    ) -> Arc<DnsCache> {
        if let Some(existing) = CACHE.get() {
            tracing::warn!(label = "DNS Cache", "DNS Cache is already initialized");
            return existing.clone();
        }
        tracing::info!(label = "DNS Cache", "Initializing DNS Cache");
        let resolver = hickory_resolver::TokioResolver::builder_tokio()
            .ok()
            .map(|b| b.build());
        let max = max_seconds.map(|s| s * 1000.0).unwrap_or(-1.0);
        let min = min_seconds.map(|s| s * 1000.0).unwrap_or(0.0);
        let cache = Arc::new(DnsCache {
            entries: Mutex::new(HashMap::new()),
            stats: Mutex::new(Stats::default()),
            min_ttl: if min > 0.0 { min } else { 0.0 },
            max_ttl: max,
            force_ipv4,
            resolver,
            counter: Default::default(),
        });
        let _ = CACHE.set(cache.clone());
        cache
    }

    fn age_ms(e: &Entry) -> f64 {
        e.stored.elapsed().as_millis() as f64
    }

    /// The entry, unless the LRU's own limit (forceMaxTtl) has dropped it
    fn get(&self, host: &str) -> Option<Entry> {
        let mut entries = self.entries.lock().unwrap();
        let e = entries.get(host)?.clone();
        if self.max_ttl > 0.0 && Self::age_ms(&e) > self.max_ttl {
            entries.remove(host);
            return None;
        }
        let n = self
            .counter
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(stored) = entries.get_mut(host) {
            stored.used = n;
        }
        Some(e)
    }

    fn set(&self, host: &str, mut e: Entry) {
        let mut entries = self.entries.lock().unwrap();
        e.used = self
            .counter
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        entries.insert(host.to_string(), e);
        if entries.len() > MAX_ENTRIES
            && let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, v)| v.used)
                .map(|(k, _)| k.clone())
        {
            entries.remove(&oldest);
        }
    }

    fn select(ipv4: &[IpAddr], ipv6: &[IpAddr], preferred: u8) -> IpAddr {
        let local = IpAddr::V4(Ipv4Addr::LOCALHOST);
        if preferred == 4 {
            ipv4.first().or(ipv6.first()).copied().unwrap_or(local)
        } else {
            ipv6.first().or(ipv4.first()).copied().unwrap_or(local)
        }
    }

    /// resolve4 and resolve6 with their TTLs
    async fn resolve_with_ttl(
        &self,
        host: &str,
    ) -> Result<(Vec<IpAddr>, Vec<IpAddr>, f64), String> {
        let resolver = self
            .resolver
            .as_ref()
            .ok_or("Resolver is not initialized")?;
        let (v4, v6) = tokio::join!(resolver.ipv4_lookup(host), resolver.ipv6_lookup(host));
        let mut min_ttl = f64::INFINITY;
        let mut ipv4 = Vec::new();
        let mut ipv6 = Vec::new();
        if let Ok(l) = v4 {
            for r in l.as_lookup().records() {
                if let Some(a) = r.data().as_a() {
                    ipv4.push(IpAddr::V4(a.0));
                    min_ttl = min_ttl.min(r.ttl() as f64);
                }
            }
        }
        if let Ok(l) = v6 {
            for r in l.as_lookup().records() {
                if let Some(a) = r.data().as_aaaa() {
                    ipv6.push(IpAddr::V6(a.0));
                    min_ttl = min_ttl.min(r.ttl() as f64);
                }
            }
        }
        if ipv4.is_empty() && ipv6.is_empty() {
            return Err(format!("No DNS records found for {host}"));
        }
        if min_ttl.is_infinite() {
            min_ttl = 300.0;
        }
        Ok((ipv4, ipv6, min_ttl * 1000.0))
    }

    fn fresh(
        &self,
        ipv4: Vec<IpAddr>,
        ipv6: Vec<IpAddr>,
        ttl: f64,
        hits: u64,
        misses: u64,
        force_ipv4: bool,
    ) -> Entry {
        let active = Self::select(&ipv4, &ipv6, if force_ipv4 { 4 } else { 6 });
        Entry {
            family: if active.is_ipv6() { 6 } else { 4 },
            active,
            ipv4,
            ipv6,
            stored: Instant::now(),
            ttl: self.min_ttl.max(ttl),
            hits,
            misses,
            used: 0,
        }
    }

    async fn lookup(self: &Arc<Self>, host: &str, force_ipv4: bool) -> Result<Entry, String> {
        if host == "localhost" {
            return Ok(Entry {
                ipv4: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
                ipv6: vec!["::1".parse().unwrap()],
                active: IpAddr::V4(Ipv4Addr::LOCALHOST),
                family: 4,
                stored: Instant::now(),
                ttl: 0.0,
                hits: 0,
                misses: 0,
                used: 0,
            });
        }
        let mut retry = 0;
        let mut force = force_ipv4;
        loop {
            if let Some(cached) = self.get(host) {
                let age = Self::age_ms(&cached);
                let remaining = (cached.ttl - age).max(0.0);
                if remaining > 0.0 {
                    if force && cached.family == 6 && !cached.ipv4.is_empty() {
                        tracing::debug!(
                            label = "DNSCache",
                            "Switching from IPv6 to IPv4 for {host}"
                        );
                        self.stats.lock().unwrap().ipv4_fallbacks += 1;
                        let mut e = cached.clone();
                        e.active = cached.ipv4[0];
                        e.family = 4;
                        return Ok(e);
                    }
                    if let Some(stored) = self.entries.lock().unwrap().get_mut(host) {
                        stored.hits += 1;
                    }
                    self.stats.lock().unwrap().hits += 1;
                    return Ok(cached);
                }
                if self.max_ttl > 0.0 && age < self.max_ttl {
                    if let Some(stored) = self.entries.lock().unwrap().get_mut(host) {
                        stored.misses += 1;
                    }
                    self.stats.lock().unwrap().misses += 1;
                    let this = self.clone();
                    let name = host.to_string();
                    tokio::spawn(async move {
                        match this.resolve_with_ttl(&name).await {
                            Ok((v4, v6, ttl)) => {
                                let existing = this.get(&name);
                                let hits = existing.as_ref().map(|e| e.hits).unwrap_or(0);
                                let misses = existing.as_ref().map(|e| e.misses).unwrap_or(0) + 1;
                                let e = this.fresh(v4, v6, ttl, hits, misses, force);
                                this.set(&name, e);
                            }
                            Err(e) => tracing::error!("Failed to refresh DNS for {name}: {e}"),
                        }
                    });
                    return Ok(cached);
                }
                self.stats.lock().unwrap().misses += 1;
                self.entries.lock().unwrap().remove(host);
            }
            match self.resolve_with_ttl(host).await {
                Ok((v4, v6, ttl)) => {
                    let misses = self.get(host).map(|e| e.misses).unwrap_or(0) + 1;
                    let e = self.fresh(v4, v6, ttl, 0, misses, force);
                    self.set(host, e.clone());
                    return Ok(e);
                }
                Err(error) => {
                    self.stats.lock().unwrap().failures += 1;
                    if retry < MAX_RETRIES {
                        let backoff = (100u64 * 2u64.pow(retry)).min(2000);
                        tracing::debug!(
                            label = "DNSCache",
                            error = %error,
                            "DNS lookup failed for {host}, retrying ({}/{MAX_RETRIES}) after {backoff}ms",
                            retry + 1
                        );
                        tokio::time::sleep(Duration::from_millis(backoff)).await;
                        force = retry == MAX_RETRIES - 1 && !force_ipv4;
                        retry += 1;
                        continue;
                    }
                    tracing::debug!(
                        label = "DNSCache",
                        "DNS lookup failed for {host} after {MAX_RETRIES} retries"
                    );
                    if let Some(stale) = self.entries.lock().unwrap().get(host).cloned() {
                        let mut e = stale.clone();
                        if force && stale.family == 6 && !stale.ipv4.is_empty() {
                            self.stats.lock().unwrap().ipv4_fallbacks += 1;
                            e.active = stale.ipv4[0];
                            e.family = 4;
                        }
                        e.stored = Instant::now();
                        let ttl = if stale.ttl != 0.0 { stale.ttl } else { 60000.0 };
                        e.ttl = self.min_ttl.max(ttl).min(self.max_ttl);
                        return Ok(e);
                    }
                    return Err(format!(
                        "DNS lookup failed for {host} after {MAX_RETRIES} retries: {error}"
                    ));
                }
            }
        }
    }

    /// The statistics and entries Settings > Jobs & Cache shows
    pub fn stats_json(&self) -> Value {
        let s = self.stats.lock().unwrap();
        let size = self.entries.lock().unwrap().len();
        let total = s.hits + s.misses;
        json!({
            "size": size,
            "cacheMaxEntries": MAX_ENTRIES,
            "hits": s.hits,
            "misses": s.misses,
            "failures": s.failures,
            "ipv4Fallbacks": s.ipv4_fallbacks,
            "hitRate": crate::gate::js::number_value(s.hits as f64 / if total == 0 { 1.0 } else { total as f64 }),
        })
    }

    pub fn entries_json(&self) -> Value {
        let mut out = Map::new();
        let mut list: Vec<(String, Entry)> = self
            .entries
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        // Most recently used first, as lru-cache lists them
        list.sort_by_key(|(_, e)| std::cmp::Reverse(e.used));
        for (host, e) in list {
            let age = Self::age_ms(&e);
            out.insert(
                host,
                json!({
                    "addresses": { "ipv4": e.ipv4.len(), "ipv6": e.ipv6.len() },
                    "activeAddress": e.active.to_string(),
                    "family": e.family,
                    "age": age as u64,
                    "ttl": crate::gate::js::number_value((e.ttl - age).max(0.0)),
                    "hits": e.hits,
                    "misses": e.misses,
                }),
            );
        }
        Value::Object(out)
    }

    /// Forgets one name, or everything (and the statistics) when none is given
    pub fn clear(&self, host: &str) {
        if !host.is_empty() {
            self.entries.lock().unwrap().remove(host);
            return;
        }
        self.entries.lock().unwrap().clear();
        *self.stats.lock().unwrap() = Stats::default();
    }

    /// When the cached lookup fails: the system's own, cached for a minute
    async fn native(&self, host: &str) -> Result<Vec<IpAddr>, String> {
        let found: Vec<IpAddr> = tokio::net::lookup_host((host, 0))
            .await
            .map_err(|e| e.to_string())?
            .map(|a| a.ip())
            .collect();
        if let Some(first) = found.first() {
            let ipv4: Vec<IpAddr> = found.iter().filter(|a| a.is_ipv4()).copied().collect();
            let ipv6: Vec<IpAddr> = found.iter().filter(|a| a.is_ipv6()).copied().collect();
            let mut e = Entry {
                family: if first.is_ipv6() { 6 } else { 4 },
                active: *first,
                ipv4,
                ipv6,
                stored: Instant::now(),
                ttl: self.min_ttl.max(60000.0).min(self.max_ttl),
                hits: 0,
                misses: 0,
                used: 0,
            };
            if let Some(existing) = self.get(host) {
                for a in existing.ipv4 {
                    if !e.ipv4.contains(&a) {
                        e.ipv4.insert(0, a);
                    }
                }
                for a in existing.ipv6 {
                    if !e.ipv6.contains(&a) {
                        e.ipv6.insert(0, a);
                    }
                }
            }
            self.set(host, e);
        }
        Ok(found)
    }
}

impl reqwest::dns::Resolve for DnsCache {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        let this = CACHE.get().cloned();
        Box::pin(async move {
            let Some(this) = this else {
                return Err("DNS cache is not running".into());
            };
            let addrs: Vec<IpAddr> = match this.lookup(&host, this.force_ipv4).await {
                Ok(e) => {
                    // Node asks for every address: IPv4 ones, then IPv6
                    let mut all: Vec<IpAddr> =
                        e.ipv4.iter().chain(e.ipv6.iter()).copied().collect();
                    if all.is_empty() {
                        all.push(e.active);
                    }
                    if this.force_ipv4 {
                        all.retain(|a| a.is_ipv4());
                    }
                    all
                }
                Err(error) => {
                    tracing::debug!(
                        label = "DNSCache",
                        "Cached DNS lookup failed for {host}, falling back to native DNS: {error}"
                    );
                    this.native(&host)
                        .await
                        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?
                }
            };
            let iter: reqwest::dns::Addrs =
                Box::new(addrs.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(iter)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_rules_match_seerrs() {
        let rules =
            json!({"bypassLocalAddresses": true, "bypassFilter": "*.example.com, media.lan"});
        assert!(skip(&rules, "192.168.1.5"));
        assert!(skip(&rules, "172.20.0.1"));
        assert!(!skip(&rules, "172.32.0.1"));
        assert!(skip(&rules, "api.example.com"));
        assert!(skip(&rules, "media.lan"));
        assert!(!skip(&rules, "api.themoviedb.org"));
    }
}
