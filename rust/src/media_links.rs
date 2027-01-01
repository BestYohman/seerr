//! The links Seerr adds to a media row when it loads it: to Plex, Jellyfin or
//! Emby, Tautulli, and Radarr or Sonarr.

use serde_json::{Value, json};

use crate::entity::media::Media;
use crate::servers::servarr::build_url;
use crate::settings::{MediaServerType, Settings};

pub fn links(media: &Media, settings: &Settings) -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let server = settings.media_server();
    if server == MediaServerType::Plex {
        let machine = settings.str("/plex/machineId");
        let web = settings.str("/plex/webAppUrl");
        let web = if web.is_empty() {
            "https://app.plex.tv/desktop".to_string()
        } else {
            web
        };
        let tautulli = settings.str("/tautulli/externalUrl");
        for (key, url, ios, taut) in [
            (&media.rating_key, "mediaUrl", "iOSPlexUrl", "tautulliUrl"),
            (
                &media.rating_key4k,
                "mediaUrl4k",
                "iOSPlexUrl4k",
                "tautulliUrl4k",
            ),
        ] {
            if let Some(k) = key.as_deref().filter(|k| !k.is_empty()) {
                out.push((
                    url,
                    json!(format!(
                        "{web}#!/server/{machine}/details?key=%2Flibrary%2Fmetadata%2F{k}"
                    )),
                ));
                out.push((
                    ios,
                    json!(format!(
                        "plex://preplay/?metadataKey=%2Flibrary%2Fmetadata%2F{k}&server={machine}"
                    )),
                ));
                if !tautulli.is_empty() {
                    out.push((taut, json!(format!("{tautulli}/info?rating_key={k}"))));
                }
            }
        }
    } else {
        let page = if server == MediaServerType::Emby {
            "item"
        } else {
            "details"
        };
        let server_id = settings.str("/jellyfin/serverId");
        let external = settings.str("/jellyfin/externalHostname");
        let host = if external.is_empty() {
            settings.jellyfin_host()
        } else {
            external
        };
        for (id, key) in [
            (&media.jellyfin_media_id, "mediaUrl"),
            (&media.jellyfin_media_id4k, "mediaUrl4k"),
        ] {
            if let Some(id) = id.as_deref().filter(|i| !i.is_empty()) {
                out.push((
                    key,
                    json!(format!(
                        "{host}/web/index.html#!/{page}?id={id}&context=home&serverId={server_id}"
                    )),
                ));
            }
        }
    }

    let (list, kind) = if media.is_movie() {
        ("/radarr", "movie")
    } else {
        ("/sonarr", "series")
    };
    let servers = settings.value(list);
    for (service, slug, key) in [
        (media.service_id, &media.external_service_slug, "serviceUrl"),
        (
            media.service_id4k,
            &media.external_service_slug4k,
            "serviceUrl4k",
        ),
    ] {
        let (Some(service), Some(slug)) = (service, slug) else {
            continue;
        };
        if let Some(server) = servers
            .as_array()
            .and_then(|l| l.iter().find(|s| s["id"] == service))
        {
            let external = server["externalUrl"].as_str().unwrap_or("");
            let url = if !external.is_empty() {
                format!("{external}/{kind}/{slug}")
            } else {
                build_url(server, &format!("/{kind}/{slug}"))
            };
            out.push((key, json!(url)));
        }
    }
    out
}
