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

/// JSON.stringify, to compare the way Seerr's migrator does
fn text(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// Seerr's migration files, in the order it runs them
const STEPS: [&str; 8] = [
    "0001_migrate_hostname.js",
    "0002_migrate_apitokens.js",
    "0003_emby_media_server_type.js",
    "0004_migrate_region_setting.js",
    "0005_migrate_network_settings.js",
    "0006_remove_lunasea.js",
    "0007_migrate_arr_tags.js",
    "0008_migrate_blacklist_to_blocklist.js",
];

/// Runs every change in Seerr's order, with its log lines. A change that fails
/// stops the start, as Seerr does.
pub async fn run_all(
    settings: Value,
    db: &crate::db::Db,
    http: &reqwest::Client,
) -> anyhow::Result<Value> {
    let mut current = settings;
    for name in STEPS {
        tracing::debug!(
            label = "Settings Migrator",
            "Checking migration '{name}'..."
        );
        let mut next = current.clone();
        let result: anyhow::Result<()> = match name {
            "0002_migrate_apitokens.js" => api_tokens(&mut next, db, http).await,
            "0007_migrate_arr_tags.js" => {
                arr_tags(&mut next, db, http).await;
                Ok(())
            }
            other => {
                let step: fn(&mut Value) = match other {
                    "0001_migrate_hostname.js" => hostname,
                    "0003_emby_media_server_type.js" => emby_type,
                    "0004_migrate_region_setting.js" => region,
                    "0005_migrate_network_settings.js" => network,
                    "0006_remove_lunasea.js" => lunasea,
                    _ => blocklist,
                };
                step(&mut next);
                Ok(())
            }
        };
        if let Err(e) = result {
            tracing::error!(
                label = "Settings Migrator",
                "Error while running migration '{name}': {e}"
            );
            tracing::error!(
                label = "Settings Migrator",
                "A common cause for this error is a permission issue with your configuration folder, a network issue or a corrupted database."
            );
            anyhow::bail!("settings migration {name} failed: {e}");
        }
        if text(&current) != text(&next) {
            tracing::debug!(
                label = "Settings Migrator",
                "Migration '{name}' has been applied."
            );
        }
        current = next;
    }
    Ok(current)
}

/// 0002: Jellyfin and Emby got an API key of their own, made with the admin's sign-in
async fn api_tokens(
    settings: &mut Value,
    db: &crate::db::Db,
    http: &reqwest::Client,
) -> anyhow::Result<()> {
    use crate::servers::jellyfin::Jellyfin;
    let server = settings["main"]["mediaServerType"].as_i64().unwrap_or(4);
    let has_key = settings["jellyfin"]["apiKey"]
        .as_str()
        .is_some_and(|k| !k.is_empty());
    if has_key || !(server == 2 || server == 3) {
        return Ok(());
    }
    let Ok(Some(admin)) = crate::user::User::find(db, 1).await else {
        return Ok(());
    };
    let kind = crate::settings::MediaServerType::from(server);
    let mut client = Jellyfin::new(
        http,
        &crate::settings::host_from(&settings["jellyfin"]),
        admin.jellyfin_auth_token.as_deref(),
        admin.jellyfin_device_id.as_deref(),
        kind,
    );
    client.set_user_id(Some(admin.jellyfin_user_id.clone().unwrap_or_default()));
    match client.create_api_token("Seerr").await {
        Ok(key) => {
            settings["jellyfin"]["apiKey"] = json!(key);
            Ok(())
        }
        Err(_) => anyhow::bail!(
            "Failed to create Jellyfin API token from admin account. Please check your network configuration or edit your settings.json by adding an 'apiKey' field inside of the 'jellyfin' section to fix this issue."
        ),
    }
}

/// 0007: user tags in Radarr and Sonarr went from "7 - Jane Doe" to "7-jane-doe"
async fn arr_tags(settings: &mut Value, db: &crate::db::Db, http: &reqwest::Client) {
    const NAME: &str = "0007_migrate_arr_tags";
    if has_run(settings, NAME) {
        return;
    }
    let users = crate::user::User::list(db, "", &[])
        .await
        .unwrap_or_default();
    let mut failed = false;
    for (key, label) in [("radarr", "Radarr"), ("sonarr", "Sonarr")] {
        for server in settings[key].as_array().cloned().unwrap_or_default() {
            if !server["tagRequests"].as_bool().unwrap_or(false) {
                continue;
            }
            let client = crate::servers::servarr::Servarr::at(
                http,
                &crate::servers::servarr::build_url(&server, "/api/v3"),
                server["apiKey"].as_str().unwrap_or(""),
                label,
                0,
            );
            let result: anyhow::Result<()> = async {
                let tags = client.tags().await?;
                for user in &users {
                    let Some(tag) = tags.iter().find(|t| {
                        let l = t["label"].as_str().unwrap_or("");
                        l.starts_with(&format!("{} - ", user.id))
                            || l.starts_with(&format!("{}-", user.id))
                    }) else {
                        continue;
                    };
                    let name = crate::requests::sanitize_display_name(&user.display_name());
                    client
                        .rename_tag(
                            tag["id"].as_i64().unwrap_or(0),
                            &format!("{}-{name}", user.id),
                        )
                        .await?;
                }
                Ok(())
            }
            .await;
            if let Err(e) = result {
                eprintln!(
                    "Unable to rename {label} tags to the new format. Please check your {label} connection settings for the instance \"{}\". {e}",
                    server["name"].as_str().unwrap_or("")
                );
                failed = true;
            }
        }
    }
    if !failed {
        mark(settings, NAME);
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
