//! The same settings.json as Seerr, read and written the same way, so either
//! version can use it. Everything is kept, including parts this version has not
//! needed yet.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use rand::RngCore;
use serde::Serialize;
use serde_json::{Map, Value, json};

const DEFAULTS: &str = include_str!("settings/defaults.json");

pub struct Settings {
    path: PathBuf,
    data: RwLock<Value>,
    save_lock: tokio::sync::Mutex<()>,
}

/// Seerr's merge: objects are merged, everything else, arrays too, is replaced.
fn merge(base: &mut Value, incoming: Value) {
    match (base, incoming) {
        (Value::Object(base), Value::Object(incoming)) => {
            for (key, value) in incoming {
                match base.get_mut(&key) {
                    Some(existing) if existing.is_object() && value.is_object() => {
                        merge(existing, value)
                    }
                    _ => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (base, incoming) => *base = incoming,
    }
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    rand::rng().fill_bytes(&mut bytes);
    bytes
}

/// Like Seerr: the time and a random id, in base64
pub fn generate_api_key() -> String {
    let now = time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
    STANDARD.encode(format!("{now}{}", uuid::Uuid::new_v4()))
}

/// The key pair web push uses, in the form the web-push module writes it
fn generate_vapid_keys() -> (String, String) {
    let secret = p256::SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
    let public = secret.public_key();
    let point = p256::EncodedPoint::from(public);
    (
        URL_SAFE_NO_PAD.encode(point.as_bytes()),
        URL_SAFE_NO_PAD.encode(secret.to_bytes()),
    )
}

/// Seerr's migrator: keeps the file from before in settings.old.json and
/// saves the changed file straight away
async fn migrate(
    config: &Path,
    file: Value,
    db: &crate::db::Db,
    http: &reqwest::Client,
) -> Result<Value> {
    let backup = config.join("settings.old.json");
    let old_backup = tokio::fs::read_to_string(&backup).await.ok();
    tokio::fs::write(&backup, pretty(&file)).await?;
    let text = |v: &Value| serde_json::to_string(v).unwrap_or_default();
    let before = text(&file);
    let migrated = crate::settings_migrations::run_all(file, db, http).await?;
    if text(&migrated) != before {
        let path = config.join("settings.json");
        tokio::fs::write(&path, pretty(&migrated)).await?;
        let saved: Value = serde_json::from_str(&tokio::fs::read_to_string(&path).await?)?;
        if text(&saved) != text(&migrated) {
            anyhow::bail!("Unable to save settings after migration.");
        }
    } else if let Some(old) = old_backup {
        tokio::fs::write(&backup, old).await?;
    }
    Ok(migrated)
}

/// JSON.stringify(value, undefined, ' ')
pub fn pretty(value: &Value) -> String {
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut ser = serde_json::Serializer::with_formatter(&mut out, formatter);
    let _ = serde::Serialize::serialize(value, &mut ser);
    String::from_utf8(out).unwrap_or_default()
}

impl Settings {
    pub async fn load(
        config: &Path,
        db: &crate::db::Db,
        http: &reqwest::Client,
    ) -> Result<Arc<Self>> {
        let path = config.join("settings.json");
        let mut data: Value = serde_json::from_str(DEFAULTS)?;
        let mut change = false;

        match tokio::fs::read_to_string(&path).await {
            Ok(text) => {
                let file: Value = serde_json::from_str(&text)
                    .with_context(|| format!("{} is not valid JSON", path.display()))?;
                let migrated = migrate(config, file, db, http).await?;
                merge(&mut data, migrated.clone());
                change |=
                    serde_json::to_string(&data).ok() != serde_json::to_string(&migrated).ok();
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => change = true,
            Err(e) => return Err(e).context("settings.json could not be read"),
        }

        if data["main"]["apiKey"].as_str().unwrap_or("").is_empty() {
            data["main"]["apiKey"] = json!(generate_api_key());
            change = true;
        } else if let Ok(key) = std::env::var("API_KEY") {
            data["main"]["apiKey"] = json!(key);
        }
        if data["clientId"].as_str().unwrap_or("").is_empty() {
            data["clientId"] = json!(uuid::Uuid::new_v4().to_string());
            change = true;
        }
        if data["sessionSecret"].as_str().unwrap_or("").is_empty() {
            data["sessionSecret"] = json!(hex(&random_bytes::<32>()));
            change = true;
        }
        if data["vapidPublic"].as_str().unwrap_or("").is_empty()
            || data["vapidPrivate"].as_str().unwrap_or("").is_empty()
        {
            let (public, private) = generate_vapid_keys();
            data["vapidPublic"] = json!(public);
            data["vapidPrivate"] = json!(private);
            change = true;
        }

        let settings = Arc::new(Settings {
            path,
            data: RwLock::new(data),
            save_lock: tokio::sync::Mutex::new(()),
        });
        if change {
            settings.save().await?;
        }
        Ok(settings)
    }

    /// Settings that live only in memory, for tests
    #[cfg(test)]
    pub fn in_memory(changes: Value) -> Arc<Self> {
        let mut data: Value = serde_json::from_str(DEFAULTS).unwrap();
        merge(&mut data, changes);
        Arc::new(Settings {
            path: std::env::temp_dir().join(format!("seerr-test-{}.json", uuid::Uuid::new_v4())),
            data: RwLock::new(data),
            save_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// Writes the settings the way Seerr does: to a temporary file, then in place
    pub async fn save(&self) -> Result<()> {
        let _guard = self.save_lock.lock().await;
        let text = {
            let data = self.data.read().unwrap();
            let mut out = Vec::new();
            let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
            let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
            data.serialize(&mut serializer)?;
            out
        };
        let tmp = self.path.with_extension("json.tmp");
        tokio::fs::write(&tmp, text).await?;
        tokio::fs::rename(&tmp, &self.path).await?;
        Ok(())
    }

    /// Reads something from the settings
    pub fn read<T>(&self, f: impl FnOnce(&Value) -> T) -> T {
        f(&self.data.read().unwrap())
    }

    /// Changes the settings and saves them
    pub async fn update(&self, f: impl FnOnce(&mut Value)) -> Result<()> {
        f(&mut self.data.write().unwrap());
        self.save().await
    }

    pub fn value(&self, pointer: &str) -> Value {
        self.read(|d| d.pointer(pointer).cloned().unwrap_or(Value::Null))
    }

    pub fn str(&self, pointer: &str) -> String {
        self.read(|d| {
            d.pointer(pointer)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
    }

    pub fn bool(&self, pointer: &str) -> bool {
        self.read(|d| d.pointer(pointer).and_then(Value::as_bool).unwrap_or(false))
    }

    pub fn i64(&self, pointer: &str) -> i64 {
        self.read(|d| d.pointer(pointer).and_then(Value::as_i64).unwrap_or(0))
    }

    pub fn media_server(&self) -> MediaServerType {
        MediaServerType::from(self.i64("/main/mediaServerType"))
    }

    pub fn application_title(&self) -> String {
        self.str("/main/applicationTitle")
    }

    pub fn locale(&self) -> String {
        self.str("/main/locale")
    }

    /// The address of the Jellyfin or Emby server, as Seerr builds it
    pub fn jellyfin_host(&self) -> String {
        self.read(|d| host_from(&d["jellyfin"]))
    }

    /// The settings every page and app may see, with the same names as Seerr
    pub fn full_public(&self) -> Value {
        self.read(|d| {
            let main = &d["main"];
            let mut out = d["public"].as_object().cloned().unwrap_or_default();
            let default_4k = |list: &Value| {
                list.as_array().is_some_and(|l| {
                    l.iter().any(|s| {
                        s["is4k"].as_bool() == Some(true) && s["isDefault"].as_bool() == Some(true)
                    })
                })
            };
            let fields: Map<String, Value> = [
                ("applicationTitle", main["applicationTitle"].clone()),
                ("applicationUrl", main["applicationUrl"].clone()),
                ("hideAvailable", main["hideAvailable"].clone()),
                ("hideBlocklisted", main["hideBlocklisted"].clone()),
                ("hideRequested", main["hideRequested"].clone()),
                ("localLogin", main["localLogin"].clone()),
                ("mediaServerLogin", main["mediaServerLogin"].clone()),
                (
                    "jellyfinExternalHost",
                    d["jellyfin"]["externalHostname"].clone(),
                ),
                (
                    "jellyfinForgotPasswordUrl",
                    d["jellyfin"]["jellyfinForgotPasswordUrl"].clone(),
                ),
                ("movie4kEnabled", json!(default_4k(&d["radarr"]))),
                ("series4kEnabled", json!(default_4k(&d["sonarr"]))),
                ("discoverRegion", main["discoverRegion"].clone()),
                ("streamingRegion", main["streamingRegion"].clone()),
                ("originalLanguage", main["originalLanguage"].clone()),
                ("mediaServerType", main["mediaServerType"].clone()),
                (
                    "partialRequestsEnabled",
                    main["partialRequestsEnabled"].clone(),
                ),
                (
                    "enableSpecialEpisodes",
                    main["enableSpecialEpisodes"].clone(),
                ),
                ("cacheImages", main["cacheImages"].clone()),
                ("booksEnabled", d["books"]["listenarr"]["enabled"].clone()),
                ("vapidPublic", d["vapidPublic"].clone()),
                (
                    "enablePushRegistration",
                    d["notifications"]["agents"]["webpush"]["enabled"].clone(),
                ),
                ("locale", main["locale"].clone()),
                (
                    "emailEnabled",
                    d["notifications"]["agents"]["email"]["enabled"].clone(),
                ),
                (
                    "userEmailRequired",
                    d["notifications"]["agents"]["email"]["options"]["userEmailRequired"].clone(),
                ),
                ("newPlexLogin", main["newPlexLogin"].clone()),
                ("youtubeUrl", main["youtubeUrl"].clone()),
                ("versionCheck", main["versionCheck"].clone()),
                ("plexClientIdentifier", d["clientId"].clone()),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
            out.extend(fields);
            Value::Object(out)
        })
    }
}

/// `http://ip:port/base` from a server's settings, as Seerr's getHostname does
pub fn host_from(server: &Value) -> String {
    format!(
        "{}://{}:{}{}",
        if server["useSsl"].as_bool() == Some(true) {
            "https"
        } else {
            "http"
        },
        server["ip"].as_str().unwrap_or(""),
        server["port"].as_i64().unwrap_or(0),
        server["urlBase"].as_str().unwrap_or("")
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaServerType {
    Plex = 1,
    Jellyfin = 2,
    Emby = 3,
    NotConfigured = 4,
}

impl From<i64> for MediaServerType {
    fn from(v: i64) -> Self {
        match v {
            1 => Self::Plex,
            2 => Self::Jellyfin,
            3 => Self::Emby,
            _ => Self::NotConfigured,
        }
    }
}

impl MediaServerType {
    pub fn is_jellyfin_or_emby(self) -> bool {
        matches!(self, Self::Jellyfin | Self::Emby)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Plex => "Plex",
            Self::Jellyfin => "Jellyfin",
            Self::Emby => "Emby",
            Self::NotConfigured => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_like_seerr() {
        let mut base = json!({"a": {"b": 1, "c": [1, 2]}, "d": 1});
        merge(&mut base, json!({"a": {"c": [3]}, "e": null}));
        assert_eq!(base, json!({"a": {"b": 1, "c": [3]}, "d": 1, "e": null}));
    }

    #[tokio::test]
    async fn keeps_what_it_does_not_know_and_fills_in_keys() {
        let dir = std::env::temp_dir().join(format!("seerr-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"main": {"applicationTitle": "Home"}, "somethingNew": {"x": 1}}"#,
        )
        .unwrap();
        let db = crate::db::open(&dir).await.unwrap();
        let settings = Settings::load(&dir, &db, &reqwest::Client::new())
            .await
            .unwrap();
        assert_eq!(settings.application_title(), "Home");
        assert!(settings.bool("/main/localLogin"));
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(saved["somethingNew"]["x"], 1);
        assert_eq!(saved["sessionSecret"].as_str().unwrap().len(), 64);
        assert_eq!(saved["vapidPublic"].as_str().unwrap().len(), 87);
        assert!(!saved["main"]["apiKey"].as_str().unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
