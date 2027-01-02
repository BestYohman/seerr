//! /api/v1/discover: popular, upcoming and trending titles, and browsing by
//! genre, language, studio, network and keyword.

use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};

use super::common::{
    Query, api_locale, failed, find_media, iso_date, paged, related_media, tmdb, tmdb_for,
};
use crate::auth::Viewer;
use crate::entity::watchlist::Watchlist;
use crate::entity::{count, find_where};
use crate::error::{ApiError, ApiResult};
use crate::models;
use crate::servers::plextv::PlexTv;
use crate::state::AppRef;
use crate::tmdb::{DiscoverOptions, Tmdb};

const MOVIE_SORTS: [&str; 14] = [
    "popularity.desc",
    "popularity.asc",
    "vote_average.desc",
    "vote_average.asc",
    "vote_count.desc",
    "vote_count.asc",
    "release_date.desc",
    "release_date.asc",
    "revenue.desc",
    "revenue.asc",
    "primary_release_date.desc",
    "primary_release_date.asc",
    "original_title.desc",
    "original_title.asc",
];
const TV_SORTS: [&str; 10] = [
    "popularity.desc",
    "popularity.asc",
    "vote_average.desc",
    "vote_average.asc",
    "vote_count.desc",
    "vote_count.asc",
    "first_air_date.desc",
    "first_air_date.asc",
    "original_name.desc",
    "original_name.asc",
];

/// Movie results with their Media rows
async fn movies(app: &AppRef, viewer: &Viewer, data: &Value) -> Vec<Value> {
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let ids: Vec<(i64, &str)> = results
        .iter()
        .map(|r| (r["id"].as_i64().unwrap_or(0), "movie"))
        .collect();
    let media = related_media(app, viewer.user.as_ref(), &ids, true).await;
    results
        .iter()
        .map(|r| models::movie_result(r, find_media(&media, &r["id"], "movie")))
        .collect()
}

async fn series(app: &AppRef, viewer: &Viewer, data: &Value) -> Vec<Value> {
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let ids: Vec<(i64, &str)> = results
        .iter()
        .map(|r| (r["id"].as_i64().unwrap_or(0), "tv"))
        .collect();
    let media = related_media(app, viewer.user.as_ref(), &ids, true).await;
    results
        .iter()
        .map(|r| models::tv_result(r, find_media(&media, &r["id"], "tv")))
        .collect()
}

fn filters(q: &Query) -> DiscoverOptions {
    DiscoverOptions {
        page: Some(q.page()),
        genre: q.str("genre"),
        keywords: q.str("keywords"),
        exclude_keywords: q.str("excludeKeywords"),
        runtime_gte: q.str("withRuntimeGte"),
        runtime_lte: q.str("withRuntimeLte"),
        vote_average_gte: q.str("voteAverageGte"),
        vote_average_lte: q.str("voteAverageLte"),
        vote_count_gte: q.str("voteCountGte"),
        vote_count_lte: q.str("voteCountLte"),
        watch_providers: q.str("watchProviders"),
        watch_region: q.str("watchRegion"),
        certification: q.str("certification"),
        certification_gte: q.str("certificationGte"),
        certification_lte: q.str("certificationLte"),
        certification_country: q.str("certificationCountry"),
        original_language: q.str("language"),
        ..Default::default()
    }
}

async fn keyword_details(tmdb: &Tmdb, keywords: &Option<String>) -> Value {
    let Some(list) = keywords.as_deref().filter(|k| !k.is_empty()) else {
        return json!([]);
    };
    let found = futures::future::join_all(list.split(',').map(|id| async move {
        tmdb.keyword(id.trim().parse().unwrap_or(0))
            .await
            .ok()
            .flatten()
    }))
    .await;
    Value::Array(found.into_iter().flatten().collect())
}

fn date_of(q: &Query, key: &str) -> Option<String> {
    q.text(key).and_then(|d| iso_date(&d))
}

pub async fn discover_movies(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve popular movies.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let mut o = filters(&q);
    o.sort_by = q
        .str("sortBy")
        .filter(|s| MOVIE_SORTS.contains(&s.as_str()));
    o.language = Some(api_locale(&app, &viewer));
    o.studio = q.str("studio");
    o.date_gte = date_of(&q, "primaryReleaseDateGte");
    o.date_lte = date_of(&q, "primaryReleaseDateLte");
    let data = tmdb.discover_movies(&o).await.map_err(fail)?;
    let results = movies(&app, &viewer, &data).await;
    let keywords = keyword_details(&tmdb, &o.keywords).await;
    Ok(Json(paged(&data, vec![("keywords", keywords)], results)))
}

pub async fn discover_tv(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve popular series.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let mut o = filters(&q);
    o.sort_by = q.str("sortBy").filter(|s| TV_SORTS.contains(&s.as_str()));
    o.language = Some(api_locale(&app, &viewer));
    o.network = q.text("network").map(|n| {
        n.trim()
            .parse::<f64>()
            .map(|f| (f as i64).to_string())
            .unwrap_or_else(|_| "NaN".into())
    });
    o.date_gte = date_of(&q, "firstAirDateGte");
    o.date_lte = date_of(&q, "firstAirDateLte");
    o.with_status = q.str("status");
    let data = tmdb.discover_tv(&o).await.map_err(fail)?;
    let results = series(&app, &viewer, &data).await;
    let keywords = keyword_details(&tmdb, &o.keywords).await;
    Ok(Json(paged(&data, vec![("keywords", keywords)], results)))
}

fn language_param(app: &AppRef, viewer: &Viewer, q: &Query) -> String {
    q.str("language").unwrap_or_else(|| api_locale(app, viewer))
}

async fn find_language(
    tmdb: &Tmdb,
    code: &str,
    fail: impl Fn(anyhow::Error) -> ApiError,
) -> Result<Value, ApiError> {
    let languages = tmdb.languages().await.map_err(fail)?;
    languages
        .into_iter()
        .find(|l| l["iso_639_1"] == code)
        .ok_or_else(|| ApiError::message(404, "Language not found."))
}

pub async fn movies_by_language(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(code): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve movies by language.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let language = find_language(&tmdb, &code, fail).await?;
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language_param(&app, &viewer, &q)),
        original_language: Some(code),
        ..Default::default()
    };
    let data = tmdb.discover_movies(&o).await.map_err(fail)?;
    let results = movies(&app, &viewer, &data).await;
    Ok(Json(paged(&data, vec![("language", language)], results)))
}

pub async fn tv_by_language(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(code): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve series by language.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let language = find_language(&tmdb, &code, fail).await?;
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language_param(&app, &viewer, &q)),
        original_language: Some(code),
        ..Default::default()
    };
    let data = tmdb.discover_tv(&o).await.map_err(fail)?;
    let results = series(&app, &viewer, &data).await;
    Ok(Json(paged(&data, vec![("language", language)], results)))
}

async fn find_genre(
    tmdb: &Tmdb,
    kind: &str,
    id: &str,
    language: &str,
    fail: impl Fn(anyhow::Error) -> ApiError,
) -> Result<Value, ApiError> {
    let genres = tmdb.genres(kind, Some(language)).await.map_err(fail)?;
    let wanted = id.trim().parse::<f64>().ok();
    genres
        .into_iter()
        .find(|g| g["id"].as_f64() == wanted)
        .ok_or_else(|| ApiError::message(404, "Genre not found."))
}

pub async fn movies_by_genre(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve movies by genre.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let language = language_param(&app, &viewer, &q);
    let genre = find_genre(&tmdb, "movie", &id, &language, fail).await?;
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language),
        genre: Some(id),
        ..Default::default()
    };
    let data = tmdb.discover_movies(&o).await.map_err(fail)?;
    let results = movies(&app, &viewer, &data).await;
    Ok(Json(paged(&data, vec![("genre", genre)], results)))
}

pub async fn tv_by_genre(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve series by genre.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let language = language_param(&app, &viewer, &q);
    let genre = find_genre(&tmdb, "tv", &id, &language, fail).await?;
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language),
        genre: Some(id),
        ..Default::default()
    };
    let data = tmdb.discover_tv(&o).await.map_err(fail)?;
    let results = series(&app, &viewer, &data).await;
    Ok(Json(paged(&data, vec![("genre", genre)], results)))
}

pub async fn movies_by_studio(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve movies by studio.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let studio = tmdb
        .studio(id.trim().parse().unwrap_or(0))
        .await
        .map_err(fail)?;
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language_param(&app, &viewer, &q)),
        studio: Some(id),
        ..Default::default()
    };
    let data = tmdb.discover_movies(&o).await.map_err(fail)?;
    let results = movies(&app, &viewer, &data).await;
    Ok(Json(paged(
        &data,
        vec![("studio", models::production_company(&studio))],
        results,
    )))
}

pub async fn tv_by_network(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve series by network.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let number = id.trim().parse::<i64>().unwrap_or(0);
    let network = tmdb.network(number).await.map_err(fail)?;
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language_param(&app, &viewer, &q)),
        network: Some(number.to_string()),
        ..Default::default()
    };
    let data = tmdb.discover_tv(&o).await.map_err(fail)?;
    let results = series(&app, &viewer, &data).await;
    Ok(Json(paged(
        &data,
        vec![("network", models::network(&network))],
        results,
    )))
}

/// Today in the server's own time zone, as Seerr works it out
fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

pub async fn upcoming_movies(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve upcoming movies.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language_param(&app, &viewer, &q)),
        date_gte: Some(today()),
        ..Default::default()
    };
    let data = tmdb.discover_movies(&o).await.map_err(fail)?;
    let results = movies(&app, &viewer, &data).await;
    Ok(Json(paged(&data, vec![], results)))
}

pub async fn upcoming_tv(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve upcoming series.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let o = DiscoverOptions {
        page: Some(q.page()),
        language: Some(language_param(&app, &viewer, &q)),
        date_gte: Some(today()),
        ..Default::default()
    };
    let data = tmdb.discover_tv(&o).await.map_err(fail)?;
    let results = series(&app, &viewer, &data).await;
    Ok(Json(paged(&data, vec![], results)))
}

pub async fn trending(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve trending items.");
    viewer.user()?;
    let tmdb = tmdb_for(&app, viewer.user.as_ref());
    let kind = match q.str("mediaType").as_deref() {
        Some("movie") => "movie",
        Some("tv") => "tv",
        _ => "all",
    };
    let window = if q.str("timeWindow").as_deref() == Some("week") {
        "week"
    } else {
        "day"
    };
    let language = language_param(&app, &viewer, &q);
    let data = tmdb
        .trending(kind, q.page(), window, Some(&language))
        .await
        .map_err(fail)?;
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let is_movie = |r: &Value| {
        r["media_type"] == "movie"
            || (kind == "movie")
            || (r["media_type"].is_null() && r["title"].is_string())
    };
    let ids: Vec<(i64, &str)> = results
        .iter()
        .map(|r| {
            (
                r["id"].as_i64().unwrap_or(0),
                if is_movie(r) { "movie" } else { "tv" },
            )
        })
        .collect();
    let media = related_media(&app, viewer.user.as_ref(), &ids, true).await;
    let mapped = results
        .iter()
        .map(|r| {
            let found = media
                .iter()
                .find(|m| m["tmdbId"] == r["id"] && (kind == "all" || m["mediaType"] == kind))
                .cloned();
            match kind {
                "movie" => models::movie_result(r, found),
                "tv" => models::tv_result(r, found),
                _ => match r["media_type"].as_str() {
                    Some("movie") => models::movie_result(r, found),
                    Some("person") => models::person_result(r),
                    Some("collection") => models::collection_result(r),
                    _ => models::tv_result(r, found),
                },
            }
        })
        .collect();
    Ok(Json(paged(&data, vec![], mapped)))
}

pub async fn movies_by_keyword(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    let fail = failed("Unable to retrieve movies by keyword.");
    viewer.user()?;
    let data = tmdb(&app)
        .movies_by_keyword(
            id.trim().parse().unwrap_or(0),
            q.page(),
            Some(&language_param(&app, &viewer, &q)),
        )
        .await
        .map_err(fail)?;
    let results = movies(&app, &viewer, &data).await;
    Ok(Json(paged(&data, vec![], results)))
}

async fn genre_slider(
    app: &AppRef,
    viewer: &Viewer,
    q: &Query,
    kind: &str,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed(if kind == "movie" {
        "Unable to retrieve movie genre slider."
    } else {
        "Unable to retrieve series genre slider."
    });
    let tmdb = tmdb(app);
    let genres = tmdb
        .genres(kind, Some(&language_param(app, viewer, q)))
        .await
        .map_err(fail)?;
    let found = futures::future::join_all(genres.iter().map(|g| {
        let tmdb = &tmdb;
        async move {
            let o = DiscoverOptions {
                genre: Some(g["id"].to_string()),
                ..Default::default()
            };
            let data = if kind == "movie" {
                tmdb.discover_movies(&o).await
            } else {
                tmdb.discover_tv(&o).await
            }?;
            let backdrops: Vec<Value> = data["results"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|r| {
                    r["backdrop_path"]
                        .as_str()
                        .filter(|b| !b.is_empty())
                        .map(|b| json!(b))
                })
                .collect();
            anyhow::Ok(json!({ "id": g["id"], "name": g["name"], "backdrops": backdrops }))
        }
    }))
    .await;
    let mut list = Vec::new();
    for f in found {
        list.push(f.map_err(fail)?);
    }
    list.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .cmp(b["name"].as_str().unwrap_or(""))
    });
    Ok(Json(Value::Array(list)))
}

pub async fn genre_slider_movie(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    genre_slider(&app, &viewer, &q, "movie").await
}

pub async fn genre_slider_tv(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    genre_slider(&app, &viewer, &q, "tv").await
}

pub async fn watchlist(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    let user = viewer.user()?;
    const PER_PAGE: i64 = 20;
    let page = q.i64("page").unwrap_or(1);
    let offset = (page - 1) * PER_PAGE;
    let token = user.plex_token.clone().filter(|t| !t.is_empty());
    if token.is_none() {
        let total = count(
            &app.db,
            r#"SELECT COUNT(*) FROM "watchlist" WHERE "requestedById" = $1"#,
            &[json!(user.id)],
        )
        .await?;
        if total > 0 {
            let rows: Vec<Watchlist> = find_where(
                &app.db,
                r#""requestedById" = $1 ORDER BY "id" LIMIT $2 OFFSET $3"#,
                &[json!(user.id), json!(PER_PAGE), json!(offset)],
            )
            .await?;
            return Ok(Json(json!({
                "page": page,
                "totalPages": (total as f64 / PER_PAGE as f64).ceil() as i64,
                "totalResults": total,
                "results": rows.iter().map(|w| Value::Object(w.json())).collect::<Vec<_>>(),
            })));
        }
        return Ok(Json(
            json!({ "page": 1, "totalPages": 1, "totalResults": 0, "results": [] }),
        ));
    }
    let list = PlexTv::new(&app.http, token.as_deref().unwrap_or(""))
        .watchlist(offset, PER_PAGE)
        .await;
    let total = list["totalSize"].as_i64().unwrap_or(0);
    let results: Vec<Value> = list["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|i| json!({ "id": i["tmdbId"], "ratingKey": i["ratingKey"], "title": i["title"], "mediaType": if i["type"] == "show" { "tv" } else { "movie" }, "tmdbId": i["tmdbId"] }))
        .collect();
    Ok(Json(
        json!({ "page": page, "totalPages": (total as f64 / PER_PAGE as f64).ceil() as i64, "totalResults": total, "results": results }),
    ))
}
