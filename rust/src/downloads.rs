//! What Radarr and Sonarr are downloading right now, refreshed by the
//! "download sync" job, as Seerr's downloadTracker.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::entity::media::Media;
use crate::servers::servarr::Servarr;
use crate::state::AppRef;

#[derive(Default)]
struct Tracker {
    radarr: HashMap<i64, Vec<Value>>,
    sonarr: HashMap<i64, Vec<Value>>,
}

static TRACKER: Mutex<Option<Tracker>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Tracker) -> T) -> T {
    let mut guard = TRACKER.lock().unwrap();
    f(guard.get_or_insert_with(Tracker::default))
}

fn progress(list: Option<&Vec<Value>>, external_id: i64) -> Value {
    Value::Array(
        list.map(|l| {
            l.iter()
                .filter(|i| i["externalId"] == external_id)
                .cloned()
                .collect()
        })
        .unwrap_or_default(),
    )
}

/// (downloadStatus, downloadStatus4k) for a media row
pub fn for_media(media: &Media) -> (Value, Value) {
    with(|t| {
        let store = if media.is_movie() {
            &t.radarr
        } else {
            &t.sonarr
        };
        let one = |service: Option<i64>, external: Option<i64>| match (service, external) {
            (Some(s), Some(e)) => progress(store.get(&s), e),
            _ => json!([]),
        };
        (
            one(media.service_id, media.external_service_id),
            one(media.service_id4k, media.external_service_id4k),
        )
    })
}

pub fn reset() {
    with(|t| *t = Tracker::default());
}

fn same_server(a: &Value, b: &Value) -> bool {
    a["hostname"] == b["hostname"] && a["port"] == b["port"] && a["baseUrl"] == b["baseUrl"]
}

/// Asks every Radarr and Sonarr with syncing on what it is downloading
pub async fn update(app: &AppRef) {
    let timeout = app.settings.i64("/network/apiRequestTimeout");
    for kind in ["radarr", "sonarr"] {
        let servers: Vec<Value> = app
            .settings
            .value(&format!("/{kind}"))
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut seen: Vec<&Value> = Vec::new();
        for server in &servers {
            if seen.iter().any(|s| same_server(s, server)) {
                continue;
            }
            seen.push(server);
            if server["syncEnabled"].as_bool() != Some(true) {
                continue;
            }
            let client = if kind == "radarr" {
                Servarr::radarr(&app.http, server, timeout)
            } else {
                Servarr::sonarr(&app.http, server, timeout)
            };
            let _ = client.refresh_monitored_downloads().await;
            let items = match client.queue().await {
                Ok(items) => items,
                Err(e) => {
                    tracing::error!(error = %e, "Unable to get queue from {} server: {}", client.name, server["name"]);
                    continue;
                }
            };
            let mapped: Vec<Value> = items
                .iter()
                .map(|i| {
                    let mut m = json!({
                        "externalId": if kind == "radarr" { &i["movieId"] } else { &i["seriesId"] },
                        "estimatedCompletionTime": i["estimatedCompletionTime"],
                        "mediaType": if kind == "radarr" { "movie" } else { "tv" },
                        "size": i["size"],
                        "sizeLeft": i["sizeleft"],
                        "status": i["status"],
                        "timeLeft": i["timeleft"],
                        "title": i["title"],
                        "downloadId": i["downloadId"],
                    });
                    if kind == "sonarr" {
                        m["episode"] = i["episode"].clone();
                    }
                    m
                })
                .collect();
            let id = server["id"].as_i64().unwrap_or(0);
            with(|t| {
                let store = if kind == "radarr" {
                    &mut t.radarr
                } else {
                    &mut t.sonarr
                };
                store.insert(id, mapped.clone());
                // Other entries for the same server share the list
                for other in servers
                    .iter()
                    .filter(|o| same_server(o, server) && o["id"] != server["id"])
                {
                    if other["syncEnabled"].as_bool() == Some(true) {
                        store.insert(other["id"].as_i64().unwrap_or(0), mapped.clone());
                    }
                }
            });
        }
    }
}
