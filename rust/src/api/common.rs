//! Pieces many API routes share: the request language, TMDB with a person's
//! region, and the Media rows that go with TMDB results.

use std::collections::HashSet;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use serde_json::{Map, Value, json};

use crate::auth::Viewer;
use crate::entity::media::Media;
use crate::entity::watchlist::Watchlist;
use crate::entity::{find_where, placeholders, select};
use crate::error::ApiError;
use crate::requests::media_json;
use crate::state::AppRef;
use crate::tmdb::Tmdb;
use crate::user::User;

/// The language for API answers: the person's, else the server's (Seerr's req.locale)
pub fn api_locale(app: &AppRef, viewer: &Viewer) -> String {
    viewer
        .user
        .as_ref()
        .and_then(|u| u.settings.as_ref())
        .map(|s| s.locale.clone())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| app.settings.locale())
}

/// TMDB with the person's streaming region and original language (createTmdbWithRegionLanguage)
pub fn tmdb_for(app: &AppRef, user: Option<&User>) -> Tmdb {
    let settings = user.and_then(|u| u.settings.as_ref());
    let pick = |mine: Option<&String>, main: &str| match mine.map(String::as_str) {
        Some("all") => String::new(),
        Some(v) if !v.is_empty() => v.to_string(),
        _ => app.settings.str(main),
    };
    let region = pick(
        settings.and_then(|s| s.streaming_region.as_ref()),
        "/main/discoverRegion",
    );
    let language = pick(
        settings.and_then(|s| s.original_language.as_ref()),
        "/main/originalLanguage",
    );
    Tmdb::new(&app.http, "en").with_discover(&region, &language)
}

/// TMDB as Seerr's plain `new TheMovieDb()`
pub fn tmdb(app: &AppRef) -> Tmdb {
    Tmdb::new(&app.http, "en")
}

/// The query string as text values, as Express parses simple queries
pub struct Query(pub Map<String, Value>);

impl<S: Send + Sync> FromRequestParts<S> for Query {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let mut map = Map::new();
        if let Some(q) = parts.uri.query() {
            for pair in q.split('&').filter(|p| !p.is_empty()) {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                let k = urlencoding::decode(&k.replace('+', " "))
                    .map(|c| c.into_owned())
                    .unwrap_or_default();
                let v = urlencoding::decode(&v.replace('+', " "))
                    .map(|c| c.into_owned())
                    .unwrap_or_default();
                let key = k.trim_end_matches("[]").to_string();
                match map.get_mut(&key) {
                    Some(Value::Array(list)) => list.push(json!(v)),
                    Some(existing) => {
                        let first = existing.take();
                        *existing = json!([first, v]);
                    }
                    None => {
                        map.insert(key, json!(v));
                    }
                }
            }
        }
        Ok(Query(map))
    }
}

impl Query {
    pub fn str(&self, key: &str) -> Option<String> {
        match self.0.get(key)? {
            Value::String(s) => Some(s.clone()),
            Value::Array(list) => list.first().and_then(Value::as_str).map(str::to_string),
            _ => None,
        }
    }

    /// A value given and not empty
    pub fn text(&self, key: &str) -> Option<String> {
        self.str(key).filter(|s| !s.is_empty())
    }

    pub fn i64(&self, key: &str) -> Option<i64> {
        self.str(key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|f| f.is_finite())
            .map(|f| f as i64)
    }

    pub fn page(&self) -> i64 {
        self.i64("page").filter(|p| *p > 0).unwrap_or(1)
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
}

/// `new Date(text).toISOString().split('T')[0]`
pub fn iso_date(text: &str) -> Option<String> {
    let t = text.trim();
    if let Ok(d) = time::Date::parse(
        t.get(..10).unwrap_or(t),
        &time::macros::format_description!("[year]-[month]-[day]"),
    ) {
        return Some(d.to_string());
    }
    time::OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|d| d.date().to_string())
}

/// Seerr's Media.getRelatedMedia: the Media rows for these results, with the
/// person's watchlist entries and, when requests are hidden, hasActiveRequest
pub async fn related_media(
    app: &AppRef,
    user: Option<&User>,
    items: &[(i64, &str)],
    include_active: bool,
) -> Vec<Value> {
    if items.is_empty() {
        return Vec::new();
    }
    let ids: Vec<Value> = items
        .iter()
        .map(|(id, _)| *id)
        .collect::<HashSet<_>>()
        .into_iter()
        .map(|id| json!(id))
        .collect();
    let sql = format!(
        r#"SELECT * FROM "media" WHERE "tmdbId" IN {}"#,
        placeholders(1, ids.len())
    );
    let found: Vec<Media> = select(&app.db, &sql, &ids).await.unwrap_or_else(|e| {
        tracing::error!(error = %e, "Could not read the media of these titles");
        Vec::new()
    });
    let found: Vec<Media> = found
        .into_iter()
        .filter(|m| {
            items
                .iter()
                .any(|(id, kind)| *id == m.tmdb_id && *kind == m.media_type)
        })
        .collect();
    let active: HashSet<i64> = if include_active
        && app.settings.bool("/main/hideRequested")
        && !found.is_empty()
    {
        let ids: Vec<Value> = found.iter().map(|m| json!(m.id)).collect();
        let sql = format!(
            r#"SELECT DISTINCT "mediaId" FROM "media_request" WHERE "mediaId" IN {} AND "status" IN (1, 2)"#,
            placeholders(1, ids.len())
        );
        app.db
            .rows(&sql, &ids)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|r| r.get("mediaId").and_then(Value::as_i64))
            .collect()
    } else {
        HashSet::new()
    };
    let mut out = Vec::with_capacity(found.len());
    for m in &found {
        // Seerr's query joins the watchlists, not the seasons
        let mut json = media_json(app, m).await;
        json.shift_remove("seasons");
        let watchlists: Vec<Watchlist> = match user {
            Some(u) => find_where(
                &app.db,
                r#""mediaId" = $1 AND "requestedById" = $2"#,
                &[json!(m.id), json!(u.id)],
            )
            .await
            .unwrap_or_default(),
            None => Vec::new(),
        };
        json.insert(
            "watchlists".into(),
            Value::Array(watchlists.iter().map(|w| Value::Object(w.json())).collect()),
        );
        if include_active && app.settings.bool("/main/hideRequested") {
            json.insert("hasActiveRequest".into(), json!(active.contains(&m.id)));
        }
        out.push(Value::Object(json));
    }
    out
}

pub fn find_media(media: &[Value], id: &Value, kind: &str) -> Option<Value> {
    media
        .iter()
        .find(|m| m["tmdbId"] == *id && m["mediaType"] == kind)
        .cloned()
}

/// Seerr's usual answer when a route fails: `{ "message": ... }` with 500
pub fn failed(message: &str) -> impl Fn(anyhow::Error) -> ApiError + Copy + '_ {
    move |e| {
        tracing::debug!(label = "API", "{message} {e}");
        ApiError::message(500, message)
    }
}

/// Only requires that a cookie or API key was sent, as the API check does for
/// routes without a sign-in check of their own
pub fn credentials(viewer: &Viewer) -> Result<(), ApiError> {
    if viewer.sent_credentials {
        Ok(())
    } else {
        Err(ApiError::no_session(&viewer.path))
    }
}

/// A TMDB page answer: page numbers, anything extra, then the mapped results
pub fn paged(data: &Value, extra: Vec<(&str, Value)>, results: Vec<Value>) -> Value {
    let mut m = Map::new();
    m.insert("page".into(), data["page"].clone());
    m.insert("totalPages".into(), data["total_pages"].clone());
    m.insert("totalResults".into(), data["total_results"].clone());
    for (k, v) in extra {
        m.insert(k.into(), v);
    }
    m.insert("results".into(), Value::Array(results));
    Value::Object(m)
}
