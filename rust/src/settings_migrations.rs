//! Seerr's changes to older settings files, in the same order. The two that need
//! other servers (0002 and 0007) run later, in `run_online`.

use serde_json::{Value, json};

fn has_run(settings: &Value, name: &str) -> bool {
    settings["migrations"]
        .as_array()
        .is_some_and(|l| l.iter().any(|m| m == name))
}

fn mark(settings: &mut Value, name: &str) {
    if !settings["migrations"].is_array() {
        settings["migrations"] = json!([]);
    }
    settings["migrations"]
        .as_array_mut()
        .unwrap()
        .push(json!(name));
}

fn remove(object: &mut Value, key: &str) -> Option<Value> {
    object.as_object_mut().and_then(|o| o.shift_remove(key))
}

/// 0001: `jellyfin.hostname` became ip, port, useSsl and urlBase
fn hostname(settings: &mut Value) {
    let Some(hostname) = settings["jellyfin"]["hostname"]
        .as_str()
        .map(str::to_string)
    else {
        return;
    };
    remove(&mut settings["jellyfin"], "hostname");
    let lower = hostname.to_ascii_lowercase();
    let use_ssl = lower.starts_with("https://");
    let rest = if lower.starts_with("https://") {
        &hostname[8..]
    } else if lower.starts_with("http://") {
        &hostname[7..]
    } else {
        &hostname[..]
    };
    let (address, url_base) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].trim_end_matches('/')),
        None => (rest, ""),
    };
    let (ip, port) = match address.split_once(':') {
        Some((ip, port)) if port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => {
            (ip, json!(port))
        }
        Some(_) => return,
        None => (address, json!(if use_ssl { 443 } else { 80 })),
    };
    if ip.is_empty() {
        return;
    }
    let jellyfin = &mut settings["jellyfin"];
    jellyfin["ip"] = json!(ip);
    jellyfin["port"] = port;
    jellyfin["useSsl"] = json!(use_ssl);
    jellyfin["urlBase"] = json!(url_base);
}

/// 0003: Emby used to be Jellyfin with JELLYFIN_TYPE=emby
fn emby_type(settings: &mut Value) {
    if settings["main"]["mediaServerType"] == 2
        && std::env::var("JELLYFIN_TYPE").is_ok_and(|v| v == "emby")
    {
        settings["main"]["mediaServerType"] = json!(3);
    }
}

/// 0004: one region became one for discovering and one for streaming
fn region(settings: &mut Value) {
    let main = &mut settings["main"];
    if !main.is_object()
        || (main.get("discoverRegion").is_some() && main.get("streamingRegion").is_some())
    {
        return;
    }
    match main["region"]
        .as_str()
        .filter(|r| !r.is_empty())
        .map(str::to_string)
    {
        Some(region) => {
            main["discoverRegion"] = json!(region);
            main["streamingRegion"] = json!(region);
        }
        None => {
            main["discoverRegion"] = json!("");
            main["streamingRegion"] = json!("US");
        }
    }
    remove(main, "region");
}

/// 0005: network settings got their own section
fn network(settings: &mut Value) {
    if settings.get("network").is_some() || !settings["main"].is_object() {
        return;
    }
    let main = &mut settings["main"];
    let take = |main: &mut Value, key: &str, default: Value| remove(main, key).unwrap_or(default);
    let network = json!({
        "csrfProtection": take(main, "csrfProtection", json!(false)),
        "trustProxy": take(main, "trustProxy", json!(false)),
        "forceIpv4First": take(main, "forceIpv4First", json!(false)),
        "proxy": take(main, "proxy", json!({
            "enabled": false, "hostname": "", "port": 8080, "useSsl": false,
            "user": "", "password": "", "bypassFilter": "", "bypassLocalAddresses": true
        })),
    });
    settings["network"] = network;
}

/// 0006: LunaSea notifications were removed
fn lunasea(settings: &mut Value) {
    if settings["notifications"]["agents"].is_object() {
        remove(&mut settings["notifications"]["agents"], "lunasea");
    }
}

/// 0008: "blacklist" became "blocklist"
fn blocklist(settings: &mut Value) {
    const NAME: &str = "0008_migrate_blacklist_to_blocklist";
    if has_run(settings, NAME) {
        return;
    }
    for (old, new) in [
        ("hideBlacklisted", "hideBlocklisted"),
        ("blacklistedTags", "blocklistedTags"),
        ("blacklistedTagsLimit", "blocklistedTagsLimit"),
    ] {
        if settings["main"].is_object()
            && let Some(value) = remove(&mut settings["main"], old)
        {
            settings["main"][new] = value;
        }
    }
    if settings["jobs"].is_object()
        && let Some(job) = remove(&mut settings["jobs"], "process-blacklisted-tags")
    {
        settings["jobs"]["process-blocklisted-tags"] = job;
    }
    mark(settings, NAME);
}

/// Runs the changes that need nothing but the file
pub fn run(mut settings: Value) -> Value {
    for migration in [hostname, emby_type, region, network, lunasea, blocklist] {
        migration(&mut settings);
    }
    settings
}

/// 0002: Jellyfin and Emby got an API key of their own, made with the admin's sign-in.
/// 0007 (Radarr and Sonarr tags) runs once those services are set up.
pub async fn run_online(app: &crate::state::AppRef) {
    use crate::servers::jellyfin::Jellyfin;
    let server = app.settings.media_server();
    if !server.is_jellyfin_or_emby() || !app.settings.str("/jellyfin/apiKey").is_empty() {
        return;
    }
    let Ok(Some(admin)) = crate::user::User::find(&app.db, 1).await else {
        return;
    };
    let client = Jellyfin::new(
        &app.http,
        &app.settings.jellyfin_host(),
        admin.jellyfin_auth_token.as_deref(),
        admin.jellyfin_device_id.as_deref(),
        server,
    );
    match client.create_api_token("Seerr").await {
        Ok(key) => {
            let _ = app
                .settings
                .update(|d| d["jellyfin"]["apiKey"] = json!(key))
                .await;
        }
        Err(_) => tracing::error!(
            "Failed to create Jellyfin API token from admin account. Please check your network configuration or edit your settings.json by adding an 'apiKey' field inside of the 'jellyfin' section to fix this issue."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_are_brought_up_to_date() {
        let old = json!({
            "main": {"region": "GB", "trustProxy": true, "hideBlacklisted": true},
            "jellyfin": {"hostname": "https://media.example.com:8920/emby/"},
            "notifications": {"agents": {"lunasea": {}, "email": {}}},
            "jobs": {"process-blacklisted-tags": {"schedule": "x"}}
        });
        let new = run(old);
        assert_eq!(new["main"]["discoverRegion"], "GB");
        assert_eq!(new["main"]["streamingRegion"], "GB");
        assert_eq!(new["network"]["trustProxy"], true);
        assert_eq!(new["main"]["hideBlocklisted"], true);
        assert!(new["main"].get("hideBlacklisted").is_none());
        assert_eq!(new["jellyfin"]["ip"], "media.example.com");
        assert_eq!(new["jellyfin"]["port"], "8920");
        assert_eq!(new["jellyfin"]["useSsl"], true);
        assert_eq!(new["jellyfin"]["urlBase"], "/emby");
        assert!(new["notifications"]["agents"].get("lunasea").is_none());
        assert_eq!(new["jobs"]["process-blocklisted-tags"]["schedule"], "x");
        assert_eq!(
            new["migrations"],
            json!(["0008_migrate_blacklist_to_blocklist"])
        );
    }

    #[test]
    fn current_files_are_left_alone() {
        let current: Value = serde_json::from_str(include_str!("settings/defaults.json")).unwrap();
        assert_eq!(run(current.clone()), current);
    }
}
