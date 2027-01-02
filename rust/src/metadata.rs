//! Where series details come from: TMDB, or TVDB when chosen under Settings > Metadata.

use anyhow::Result;
use serde_json::Value;

use crate::servers::tvdb::Tvdb;
use crate::state::AppRef;
use crate::tmdb::Tmdb;

pub fn tmdb(app: &AppRef) -> Tmdb {
    Tmdb::new(&app.http, &app.settings.locale())
}

fn uses_tvdb(app: &AppRef, kind: &str) -> bool {
    app.settings.str(&format!("/metadataSettings/{kind}")) == "tvdb"
}

/// Series details. `anime` picks the anime setting, as Seerr does for anime.
pub async fn tv(app: &AppRef, tv_id: i64, language: Option<&str>, anime: bool) -> Result<Value> {
    if uses_tvdb(app, if anime { "anime" } else { "tv" }) {
        Tvdb::new(&app.http, tmdb(app)).tv(tv_id, language).await
    } else {
        tmdb(app).tv(tv_id, language).await
    }
}

pub async fn season(
    app: &AppRef,
    tv_id: i64,
    season: i64,
    language: Option<&str>,
    anime: bool,
) -> Result<Value> {
    if uses_tvdb(app, if anime { "anime" } else { "tv" }) {
        Tvdb::new(&app.http, tmdb(app))
            .season(tv_id, season, language)
            .await
    } else {
        tmdb(app).season(tv_id, season, language).await
    }
}

pub async fn show_by_tvdb(app: &AppRef, tvdb_id: i64, language: Option<&str>) -> Result<Value> {
    if uses_tvdb(app, "tv") {
        Tvdb::new(&app.http, tmdb(app))
            .show_by_tvdb(tvdb_id, language)
            .await
    } else {
        tmdb(app).show_by_tvdb(tvdb_id, language).await
    }
}

/// Seerr treats a series as anime when it is Japanese animation (keyword 210024)
pub fn is_anime(show: &Value) -> bool {
    show["keywords"]["results"]
        .as_array()
        .is_some_and(|k| k.iter().any(|k| k["id"] == 210024))
}
