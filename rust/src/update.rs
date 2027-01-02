//! Whether a newer version is out, from this fork's own GitHub, as Seerr checks it.

use serde_json::Value;

use crate::cache;
use crate::state::{AppRef, commit_tag, version};

const REPOSITORY: &str = "BestYohman/seerr";

/// The branch this copy was built from
fn branch() -> &'static str {
    option_env!("BUILD_BRANCH").unwrap_or("main")
}

async fn github(app: &AppRef, path: &str, query: &[(&str, &str)]) -> Vec<Value> {
    let key = format!("{path}?{query:?}");
    let request = app
        .http
        .get(format!("https://api.github.com{path}"))
        .query(query)
        .header("Accept", "application/json");
    match cache::get_json(cache::get("github"), request, &key).await {
        Ok(Value::Array(list)) => list,
        Ok(_) => Vec::new(),
        Err(e) => {
            tracing::warn!(error = %e, "Failed to retrieve GitHub data. Seerr can't check if it's on the latest version.");
            Vec::new()
        }
    }
}

static LAST: std::sync::Mutex<(bool, i64)> = std::sync::Mutex::new((false, 0));

/// The last answer, without asking GitHub, for the menu
pub fn last() -> (bool, i64) {
    *LAST.lock().unwrap()
}

/// (update available, commits behind)
pub async fn check(app: &AppRef) -> (bool, i64) {
    let result = ask(app).await;
    *LAST.lock().unwrap() = result;
    result
}

async fn ask(app: &AppRef) -> (bool, i64) {
    let commit = commit_tag();
    if commit == "local" {
        return (false, 0);
    }
    if version().starts_with("develop-") {
        let commits = github(
            app,
            &format!("/repos/{REPOSITORY}/commits"),
            &[("per_page", "20"), ("sha", branch())],
        )
        .await;
        let counted: Vec<&Value> = commits
            .iter()
            .filter(|c| {
                !c["commit"]["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains("[skip ci]")
            })
            .collect();
        let Some(newest) = counted.first() else {
            return (false, 0);
        };
        if newest["sha"] == commit {
            return (false, 0);
        }
        let behind = counted
            .iter()
            .position(|c| c["sha"] == commit)
            .map(|i| i as i64)
            .unwrap_or(-1);
        (true, behind)
    } else {
        let releases = github(
            app,
            &format!("/repos/{REPOSITORY}/releases"),
            &[("per_page", "20")],
        )
        .await;
        let newest = releases
            .first()
            .and_then(|r| r["name"].as_str())
            .unwrap_or("");
        (!newest.is_empty() && !newest.contains(&version()), 0)
    }
}

/// The latest releases of this fork, for the About page (None when GitHub
/// can't be reached)
pub async fn releases(app: &AppRef) -> Option<Vec<Value>> {
    let request = app
        .http
        .get(format!(
            "https://api.github.com/repos/{REPOSITORY}/releases"
        ))
        .query(&[("per_page", "20")])
        .header("Accept", "application/json");
    match cache::get_json(cache::get("github"), request, "releases?per_page=20").await {
        Ok(Value::Array(list)) => Some(list),
        _ => None,
    }
}
