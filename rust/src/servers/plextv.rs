//! plex.tv: signing in with a Plex account, and who may use the Plex server.

use crate::http::{SendNode, StatusNode};
use serde::Deserialize;
use serde_json::Value;

const PLEX_TV: &str = "https://plex.tv";

#[derive(Debug, Clone, Deserialize)]
pub struct PlexAccount {
    pub id: i64,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub thumb: String,
    #[serde(rename = "authToken", default)]
    pub auth_token: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pin {
    pub id: i64,
    pub code: String,
    #[serde(rename = "authToken")]
    pub auth_token: Option<String>,
}

pub struct PlexTv {
    http: reqwest::Client,
    token: String,
}

/// The headers Seerr's sign-in window sends to plex.tv
fn oauth_headers(client_id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Accept", "application/json".into()),
        ("X-Plex-Product", "Seerr".into()),
        ("X-Plex-Version", "Plex OAuth".into()),
        ("X-Plex-Client-Identifier", client_id.into()),
        ("X-Plex-Model", "Plex OAuth".into()),
        ("X-Plex-Device-Name", "Seerr".into()),
        ("X-Plex-Language", "en".into()),
    ]
}

/// Asks plex.tv for a code to sign in with
pub async fn create_pin(http: &reqwest::Client, client_id: &str) -> anyhow::Result<Pin> {
    let mut request = http.post(format!("{PLEX_TV}/api/v2/pins?strong=true"));
    for (k, v) in oauth_headers(client_id) {
        request = request.header(k, v);
    }
    Ok(request
        .send_node()
        .await?
        .error_for_status_node()?
        .json()
        .await?)
}

/// The token, once the person has signed in on plex.tv
pub async fn check_pin(
    http: &reqwest::Client,
    client_id: &str,
    id: i64,
) -> anyhow::Result<Option<String>> {
    let mut request = http.get(format!("{PLEX_TV}/api/v2/pins/{id}"));
    for (k, v) in oauth_headers(client_id) {
        request = request.header(k, v);
    }
    let pin: Pin = request
        .send_node()
        .await?
        .error_for_status_node()?
        .json()
        .await?;
    Ok(pin.auth_token.filter(|t| !t.is_empty()))
}

/// Where to send the person to sign in, with the way back here
pub fn auth_url(client_id: &str, code: &str, forward_url: &str) -> String {
    let params = [
        ("clientID", client_id),
        ("context[device][product]", "Seerr"),
        ("context[device][version]", "Plex OAuth"),
        ("context[device][platform]", "Web"),
        ("context[device][deviceName]", "Seerr"),
        ("context[device][model]", "Plex OAuth"),
        ("context[device][layout]", "desktop"),
        ("code", code),
        ("forwardUrl", forward_url),
    ];
    let query: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{}={}", urlencoding::encode(k), urlencoding::encode(v)))
        .collect();
    format!("https://app.plex.tv/auth/#!?{}", query.join("&"))
}

impl PlexTv {
    pub fn new(http: &reqwest::Client, token: &str) -> Self {
        PlexTv {
            http: http.clone(),
            token: token.to_string(),
        }
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{PLEX_TV}{path}"))
            .header("X-Plex-Token", &self.token)
            .header("Accept", "application/json")
    }

    pub async fn user(&self) -> anyhow::Result<PlexAccount> {
        let response: Value = self
            .get("/users/account.json")
            .send_node()
            .await?
            .error_for_status_node()?
            .json()
            .await?;
        Ok(serde_json::from_value(response["user"].clone())?)
    }

    /// Whether a Plex user is shared the server Seerr uses (plex.machineId)
    pub async fn check_user_access(&self, user_id: i64, machine_id: &str) -> bool {
        if machine_id.is_empty() {
            return false;
        }
        let Ok(response) = self.get("/api/users").send_node().await else {
            return false;
        };
        let Ok(xml) = response.text().await else {
            return false;
        };
        let Ok(doc) = roxmltree::Document::parse(&xml) else {
            return false;
        };
        doc.descendants()
            .filter(|n| n.has_tag_name("User"))
            .find(|u| u.attribute("id").and_then(|id| id.parse::<i64>().ok()) == Some(user_id))
            .is_some_and(|u| {
                u.children()
                    .filter(|n| n.has_tag_name("Server"))
                    .any(|s| s.attribute("machineIdentifier") == Some(machine_id))
            })
    }

    /// The servers on the account, for choosing one in the Plex settings
    pub async fn devices(&self) -> anyhow::Result<Vec<Value>> {
        let response = self
            .http
            .get(format!("{PLEX_TV}/api/resources?includeHttps=1"))
            .header("X-Plex-Token", &self.token)
            .send_node()
            .await?;
        let xml = response.error_for_status_node()?.text().await?;
        let doc = roxmltree::Document::parse(&xml)?;
        let flag = |n: &roxmltree::Node, a: &str| n.attribute(a) == Some("1");
        let date = |n: &roxmltree::Node, a: &str| {
            n.attribute(a)
                .and_then(|v| v.parse::<i64>().ok())
                .and_then(|s| time::OffsetDateTime::from_unix_timestamp(s).ok())
                .map(|t| {
                    serde_json::json!(crate::db::iso(&format!(
                        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                        t.year(),
                        t.month() as u8,
                        t.day(),
                        t.hour(),
                        t.minute(),
                        t.second()
                    )))
                })
                .unwrap_or(Value::Null)
        };
        Ok(doc
            .descendants()
            .filter(|n| n.has_tag_name("Device"))
            .map(|d| {
                serde_json::json!({
                    "name": d.attribute("name"),
                    "product": d.attribute("product"),
                    "productVersion": d.attribute("productVersion"),
                    "platform": d.attribute("platform"),
                    "platformVersion": d.attribute("platformVersion"),
                    "device": d.attribute("device"),
                    "clientIdentifier": d.attribute("clientIdentifier"),
                    "createdAt": date(&d, "createdAt"),
                    "lastSeenAt": date(&d, "lastSeenAt"),
                    "provides": d.attribute("provides").unwrap_or("").split(',').collect::<Vec<_>>(),
                    "owned": flag(&d, "owned"),
                    "accessToken": d.attribute("accessToken"),
                    "publicAddress": d.attribute("publicAddress"),
                    "publicAddressMatches": flag(&d, "publicAddressMatches"),
                    "httpsRequired": flag(&d, "httpsRequired"),
                    "synced": flag(&d, "synced"),
                    "relay": flag(&d, "relay"),
                    "dnsRebindingProtection": flag(&d, "dnsRebindingProtection"),
                    "natLoopbackSupported": flag(&d, "natLoopbackSupported"),
                    "presence": flag(&d, "presence"),
                    "ownerID": d.attribute("ownerID"),
                    "home": flag(&d, "home"),
                    "sourceTitle": d.attribute("sourceTitle"),
                    "connection": d.children().filter(|c| c.has_tag_name("Connection")).map(|c| serde_json::json!({
                        "protocol": c.attribute("protocol"),
                        "address": c.attribute("address"),
                        "port": c.attribute("port").and_then(|p| p.parse::<i64>().ok()),
                        "uri": c.attribute("uri"),
                        "local": flag(&c, "local"),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect())
    }

    /// Plex users shared on the main account, for importing them
    pub async fn users(&self) -> anyhow::Result<Vec<Value>> {
        let xml = self
            .http
            .get(format!("{PLEX_TV}/api/users"))
            .header("X-Plex-Token", &self.token)
            .send_node()
            .await?
            .error_for_status_node()?
            .text()
            .await?;
        let doc = roxmltree::Document::parse(&xml)?;
        Ok(doc
            .descendants()
            .filter(|n| n.has_tag_name("User"))
            .map(|u| {
                let attrs: serde_json::Map<String, Value> = u
                    .attributes()
                    .map(|a| (a.name().to_string(), Value::from(a.value())))
                    .collect();
                let servers: Vec<Value> = u
                    .children()
                    .filter(|c| c.has_tag_name("Server"))
                    .map(|s| {
                        Value::Object(
                            s.attributes()
                                .map(|a| (a.name().to_string(), Value::from(a.value())))
                                .collect(),
                        )
                    })
                    .collect();
                serde_json::json!({ "$": attrs, "Server": servers })
            })
            .collect())
    }

    async fn watchlist_item(&self, item: &Value) -> Option<Value> {
        let key = item["ratingKey"].as_str()?;
        let store = crate::cache::get("plextv");
        let cache_key = format!("discover/library/metadata/{key}");
        let detail = match store.get(&cache_key) {
            Some(v) => v,
            None => {
                let r = self
                    .http
                    .get(format!(
                        "https://discover.provider.plex.tv/library/metadata/{key}"
                    ))
                    .header("X-Plex-Token", &self.token)
                    .header("Accept", "application/json")
                    .send_node()
                    .await
                    .ok()?;
                if !r.status().is_success() {
                    return None;
                }
                let v: Value = r.json().await.ok()?;
                store.set(&cache_key, v.clone());
                v
            }
        };
        let metadata = detail["MediaContainer"]["Metadata"]
            .get(0)
            .or_else(|| detail["MediaContainer"]["Video"].get(0))?;
        let guid = |prefix: &str| {
            metadata["Guid"].as_array().and_then(|l| {
                l.iter()
                    .filter_map(|g| g["id"].as_str())
                    .find(|id| id.starts_with(prefix))
                    .and_then(|id| id.split("//").nth(1))
                    .and_then(|n| n.parse::<i64>().ok())
            })
        };
        let tmdb = guid("tmdb").unwrap_or(0);
        if tmdb == 0 {
            return None;
        }
        Some(serde_json::json!({
            "ratingKey": metadata["ratingKey"],
            "tmdbId": tmdb,
            "tvdbId": guid("tvdb"),
            "title": metadata["title"],
            "type": metadata["type"],
        }))
    }

    /// The Plex watchlist, with TMDB ids
    pub async fn watchlist(&self, offset: i64, size: i64) -> Value {
        let store = crate::cache::get("plexwatchlist");
        let mut cached = store.get(&self.token);
        let mut request = self
            .http
            .get("https://discover.provider.plex.tv/library/sections/watchlist/all")
            .query(&[
                ("X-Plex-Container-Start", offset.to_string()),
                ("X-Plex-Container-Size", size.to_string()),
            ])
            .header("X-Plex-Token", &self.token)
            .header("Accept", "application/json");
        if let Some(etag) = cached.as_ref().and_then(|c| c["etag"].as_str()) {
            request = request.header("If-None-Match", etag);
        }
        match request.send_node().await {
            Ok(r) if r.status().is_success() => {
                let etag = r
                    .headers()
                    .get("etag")
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string);
                if let Ok(body) = r.json::<Value>().await
                    && body["MediaContainer"].is_object()
                {
                    let c = serde_json::json!({ "etag": etag, "response": body });
                    store.set(&self.token, c.clone());
                    cached = Some(c);
                }
            }
            Ok(r) if r.status().as_u16() == 304 => {}
            _ => {
                return serde_json::json!({ "offset": offset, "size": size, "totalSize": 0, "items": [] });
            }
        }
        let container = cached
            .as_ref()
            .map(|c| c["response"]["MediaContainer"].clone())
            .unwrap_or(Value::Null);
        let items = container["Metadata"]
            .as_array()
            .or(container["Video"].as_array())
            .cloned()
            .unwrap_or_default();
        let mut details = Vec::new();
        for chunk in items.chunks(5) {
            let found = futures_join(chunk.iter().map(|i| self.watchlist_item(i)).collect()).await;
            details.extend(found.into_iter().flatten());
        }
        serde_json::json!({
            "offset": offset,
            "size": size,
            "totalSize": container["totalSize"].as_i64().unwrap_or(0),
            "items": details,
        })
    }

    /// Whether the token still works
    pub async fn ping(&self) -> anyhow::Result<()> {
        let v: Value = self
            .http
            .get(format!("{PLEX_TV}/api/v2/ping"))
            .header("X-Plex-Token", &self.token)
            .header("X-Plex-Client-Identifier", uuid::Uuid::new_v4().to_string())
            .header("Accept", "application/json")
            .send_node()
            .await?
            .json()
            .await?;
        if v["pong"].as_bool() != Some(true) {
            anyhow::bail!("No pong response");
        }
        Ok(())
    }
}

/// Runs futures at the same time and waits for all of them
pub async fn futures_join<T>(futures: Vec<impl std::future::Future<Output = T>>) -> Vec<T> {
    let mut handles = Vec::new();
    for f in futures {
        handles.push(f);
    }
    let mut out = Vec::new();
    // Polled together
    let joined = futures_util_join_all(handles).await;
    out.extend(joined);
    out
}

async fn futures_util_join_all<T>(futures: Vec<impl std::future::Future<Output = T>>) -> Vec<T> {
    futures::future::join_all(futures).await
}
