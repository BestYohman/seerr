use std::sync::atomic::Ordering;

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::Viewer;
use crate::state::{AppRef, commit_tag, version};

pub async fn root() -> Json<Value> {
    Json(json!({ "api": "Seerr API", "version": "1.0" }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusQuery {
    check_update_available: Option<String>,
}

pub async fn status(State(app): State<AppRef>, Query(q): Query<StatusQuery>) -> Json<Value> {
    let check = match q.check_update_available {
        Some(v) => !matches!(v.as_str(), "false" | "0"),
        None => app.settings.bool("/main/versionCheck"),
    };
    let mut out = json!({ "version": version(), "commitTag": commit_tag() });
    if check {
        let (update_available, commits_behind) = crate::update::check(&app).await;
        out["updateAvailable"] = json!(update_available);
        out["commitsBehind"] = json!(commits_behind);
    }
    out["restartRequired"] = json!(app.restart_required.load(Ordering::Relaxed));
    Json(out)
}

pub async fn appdata(State(app): State<AppRef>) -> Json<Value> {
    Json(json!({
        "appData": !app.config.join("DOCKER").exists(),
        "appDataPath": app.config.display().to_string(),
        "appDataPermissions": std::fs::read_dir(&app.config).is_ok(),
    }))
}

pub async fn public_settings(State(app): State<AppRef>, viewer: Viewer) -> Json<Value> {
    let mut settings = app.settings.full_public();
    // Seerr turns push sign-up off for people who turned web push notifications off
    let webpush = viewer
        .user
        .as_ref()
        .and_then(|u| u.settings.as_ref())
        .and_then(|s| s.notification_types.as_deref())
        .and_then(|t| serde_json::from_str::<Value>(t).ok())
        .and_then(|t| t.get("webpush").cloned());
    if webpush.is_some_and(|w| w == json!(0) || w == json!(false)) {
        settings["enablePushRegistration"] = json!(false);
    }
    Json(settings)
}
