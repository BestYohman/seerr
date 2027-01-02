//! Movies, series, people, collections and search (Seerr's movie, tv, person,
//! collection and search routes).

use axum::Json;
use axum::extract::{Path, State};
use regex::Regex;
use serde_json::{Value, json};

use super::common::{Query, api_locale, failed, find_media, paged, related_media, tmdb};
use crate::auth::Viewer;
use crate::entity::issue::Issue;
use crate::entity::media::Media;
use crate::entity::media_request::MediaRequest;
use crate::entity::{count, find_where};
use crate::error::{ApiError, ApiResult};
use crate::models;
use crate::permissions::Permission;
use crate::requests::{media_json, request_json};
use crate::state::AppRef;
use crate::user::User;

fn language(app: &AppRef, viewer: &Viewer, q: &Query) -> String {
    q.str("language").unwrap_or_else(|| api_locale(app, viewer))
}

fn id_of(text: &str) -> i64 {
    text.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0)
}

/// A title's Media row as the detail pages get it: with its requests, and its
/// issues for people who may see them (Seerr's Media.getMedia and filter())
pub async fn media_detail(app: &AppRef, media: &Media, user: Option<&User>) -> Value {
    let mut m = media_json(app, media).await;
    let requests: Vec<MediaRequest> = find_where(
        &app.db,
        r#""mediaId" = $1 ORDER BY "id""#,
        &[json!(media.id)],
    )
    .await
    .unwrap_or_default();
    let mut list = Vec::new();
    for r in &requests {
        // Each request with its media (loaded eagerly, without its seasons)
        let mut j = crate::requests::list_shape(request_json(app, r).await);
        if let Some(o) = j.as_object_mut() {
            for who in ["requestedBy", "modifiedBy"] {
                if let Some(u) = o.get_mut(who).and_then(Value::as_object_mut) {
                    u.shift_remove("email");
                    u.shift_remove("plexId");
                }
            }
        }
        list.push(j);
    }
    m.insert("requests".into(), Value::Array(list));
    let can_view = user.is_some_and(|u| {
        u.has_any(&[
            Permission::ManageIssues,
            Permission::ViewIssues,
            Permission::CreateIssues,
        ])
    });
    let mut issues = Vec::new();
    if can_view {
        let rows: Vec<Issue> = find_where(
            &app.db,
            r#""mediaId" = $1 ORDER BY "id""#,
            &[json!(media.id)],
        )
        .await
        .unwrap_or_default();
        for i in &rows {
            // With its media (without seasons); a missing modifiedBy is left out
            let mut j = crate::issues::issue_json(app, i, false).await;
            if let Some(o) = j.as_object_mut() {
                for key in ["problemSeason", "problemEpisode"] {
                    o.shift_remove(key);
                }
                if let Some(media) = o.get_mut("media").and_then(Value::as_object_mut) {
                    media.shift_remove("seasons");
                }
                if o.get("modifiedBy").is_some_and(Value::is_null) {
                    o.shift_remove("modifiedBy");
                }
                for who in ["createdBy", "modifiedBy"] {
                    if let Some(u) = o.get_mut(who).and_then(Value::as_object_mut) {
                        u.shift_remove("email");
                        u.shift_remove("plexId");
                    }
                }
            }
            issues.push(j);
        }
    }
    m.insert("issues".into(), Value::Array(issues));
    Value::Object(m)
}

async fn on_watchlist(app: &AppRef, user: Option<&User>, tmdb_id: i64, kind: &str) -> bool {
    let Some(u) = user else { return false };
    count(&app.db, r#"SELECT COUNT(*) FROM "watchlist" WHERE "tmdbId" = $1 AND "mediaType" = $2 AND "requestedById" = $3"#, &[json!(tmdb_id), json!(kind), json!(u.id)])
        .await
        .unwrap_or(0)
        > 0
}

// Movies

pub async fn movie(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed("Unable to retrieve movie.");
    let tmdb = tmdb(&app);
    let id = id_of(&id);
    let data = tmdb
        .movie(id, Some(&language(&app, &viewer, &q)))
        .await
        .map_err(fail)?;
    let tmdb_id = data["id"].as_i64().unwrap_or(id);
    let media = match Media::by_tmdb(&app.db, tmdb_id, "movie")
        .await
        .map_err(fail)?
    {
        Some(m) => Some(media_detail(&app, &m, viewer.user.as_ref()).await),
        None => None,
    };
    let watching = on_watchlist(&app, viewer.user.as_ref(), id, "movie").await;
    let mut out = models::movie_details(&data, media, Some(watching));
    if out["overview"].as_str().is_none_or(str::is_empty) {
        let english = tmdb.movie(id, None).await.map_err(fail)?;
        out["overview"] = english["overview"].clone();
    }
    Ok(Json(out))
}

async fn movie_list(app: &AppRef, viewer: &Viewer, data: &Value) -> Value {
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let ids: Vec<(i64, &str)> = results
        .iter()
        .map(|r| (r["id"].as_i64().unwrap_or(0), "movie"))
        .collect();
    let media = related_media(app, viewer.user.as_ref(), &ids, true).await;
    paged(
        data,
        vec![],
        results
            .iter()
            .map(|r| models::movie_result(r, find_media(&media, &r["id"], "movie")))
            .collect(),
    )
}

async fn tv_list(app: &AppRef, viewer: &Viewer, data: &Value) -> Value {
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let ids: Vec<(i64, &str)> = results
        .iter()
        .map(|r| (r["id"].as_i64().unwrap_or(0), "tv"))
        .collect();
    let media = related_media(app, viewer.user.as_ref(), &ids, true).await;
    paged(
        data,
        vec![],
        results
            .iter()
            .map(|r| models::tv_result(r, find_media(&media, &r["id"], "tv")))
            .collect(),
    )
}

pub async fn movie_recommendations(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let data = tmdb(&app)
        .movie_recommendations(id_of(&id), q.page(), Some(&language(&app, &viewer, &q)))
        .await
        .map_err(failed("Unable to retrieve movie recommendations."))?;
    Ok(Json(movie_list(&app, &viewer, &data).await))
}

pub async fn movie_similar(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let data = tmdb(&app)
        .movie_similar(id_of(&id), q.page(), Some(&language(&app, &viewer, &q)))
        .await
        .map_err(failed("Unable to retrieve similar movies."))?;
    Ok(Json(movie_list(&app, &viewer, &data).await))
}

async fn rt_for_movie(app: &AppRef, movie: &Value) -> anyhow::Result<Option<Value>> {
    let year = movie["release_date"]
        .as_str()
        .and_then(|d| d.get(..4))
        .and_then(|y| y.parse().ok())
        .unwrap_or(0);
    crate::servers::ratings::rt_movie(
        &app.http,
        &app.settings.str("/clientId"),
        movie["title"].as_str().unwrap_or(""),
        year,
    )
    .await
}

pub async fn movie_ratings(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed("Unable to retrieve movie ratings.");
    let movie = tmdb(&app).movie(id_of(&id), None).await.map_err(fail)?;
    match rt_for_movie(&app, &movie).await.map_err(fail)? {
        Some(r) => Ok(Json(r)),
        None => Err(ApiError::message(404, "Rotten Tomatoes ratings not found.")),
    }
}

pub async fn movie_ratings_combined(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed("Unable to retrieve movie ratings.");
    let movie = tmdb(&app).movie(id_of(&id), None).await.map_err(fail)?;
    let rt = rt_for_movie(&app, &movie).await.map_err(fail)?;
    let imdb = match movie["imdb_id"].as_str().filter(|i| !i.is_empty()) {
        Some(imdb_id) => crate::servers::ratings::imdb_movie(&app.http, imdb_id)
            .await
            .map_err(fail)?,
        None => None,
    };
    if rt.is_none() && imdb.is_none() {
        return Err(ApiError::message(404, "No ratings found."));
    }
    let mut out = serde_json::Map::new();
    if let Some(r) = rt {
        out.insert("rt".into(), r);
    }
    if let Some(i) = imdb {
        out.insert("imdb".into(), i);
    }
    Ok(Json(Value::Object(out)))
}

// Series

pub async fn tv(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed("Unable to retrieve series.");
    let id = id_of(&id);
    let first = tmdb(&app).tv(id, None).await.map_err(fail)?;
    let anime = crate::metadata::is_anime(&first);
    let data = crate::metadata::tv(&app, id, Some(&language(&app, &viewer, &q)), anime)
        .await
        .map_err(fail)?;
    let tmdb_id = data["id"].as_i64().unwrap_or(id);
    let media = match Media::by_tmdb(&app.db, tmdb_id, "tv").await.map_err(fail)? {
        Some(m) => Some(media_detail(&app, &m, viewer.user.as_ref()).await),
        None => None,
    };
    let watching = on_watchlist(&app, viewer.user.as_ref(), id, "tv").await;
    let mut out = models::tv_details(&data, media, Some(watching));
    if out["overview"].as_str().is_none_or(str::is_empty) {
        let english = crate::metadata::tv(&app, id, None, anime)
            .await
            .map_err(fail)?;
        out["overview"] = english["overview"].clone();
    }
    Ok(Json(out))
}

pub async fn tv_season(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path((id, season)): Path<(String, String)>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed("Unable to retrieve season.");
    let id = id_of(&id);
    let first = tmdb(&app).tv(id, None).await.map_err(fail)?;
    let anime = crate::metadata::is_anime(&first);
    let data = crate::metadata::season(
        &app,
        id,
        id_of(&season),
        Some(&language(&app, &viewer, &q)),
        anime,
    )
    .await
    .map_err(fail)?;
    Ok(Json(models::season_with_episodes(&data)))
}

pub async fn tv_recommendations(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let data = tmdb(&app)
        .tv_recommendations(id_of(&id), q.page(), Some(&language(&app, &viewer, &q)))
        .await
        .map_err(failed("Unable to retrieve series recommendations."))?;
    Ok(Json(tv_list(&app, &viewer, &data).await))
}

pub async fn tv_similar(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let data = tmdb(&app)
        .tv_similar(id_of(&id), q.page(), Some(&language(&app, &viewer, &q)))
        .await
        .map_err(failed("Unable to retrieve similar series."))?;
    Ok(Json(tv_list(&app, &viewer, &data).await))
}

pub async fn tv_ratings(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed("Unable to retrieve series ratings.");
    let show = tmdb(&app).tv(id_of(&id), None).await.map_err(fail)?;
    let year = show["first_air_date"]
        .as_str()
        .and_then(|d| d.get(..4))
        .and_then(|y| y.parse().ok());
    match crate::servers::ratings::rt_tv(
        &app.http,
        &app.settings.str("/clientId"),
        show["name"].as_str().unwrap_or(""),
        year,
    )
    .await
    .map_err(fail)?
    {
        Some(r) => Ok(Json(r)),
        None => Err(ApiError::message(404, "Rotten Tomatoes ratings not found.")),
    }
}

// People and collections

pub async fn person(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let data = tmdb(&app)
        .person(id_of(&id), Some(&language(&app, &viewer, &q)))
        .await
        .map_err(failed("Unable to retrieve person."))?;
    Ok(Json(models::person_details(&data)))
}

pub async fn person_credits(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let data = tmdb(&app)
        .person_credits(id_of(&id), Some(&language(&app, &viewer, &q)))
        .await
        .map_err(failed("Unable to retrieve combined credits."))?;
    let cast = data["cast"].as_array().cloned().unwrap_or_default();
    let crew = data["crew"].as_array().cloned().unwrap_or_default();
    let ids = |list: &[Value]| -> Vec<(i64, String)> {
        list.iter()
            .filter_map(|r| {
                r["media_type"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .map(|t| (r["id"].as_i64().unwrap_or(0), t.to_string()))
            })
            .collect()
    };
    let cast_ids = ids(&cast);
    let crew_ids = ids(&crew);
    let cast_pairs: Vec<(i64, &str)> = cast_ids.iter().map(|(i, t)| (*i, t.as_str())).collect();
    let crew_pairs: Vec<(i64, &str)> = crew_ids.iter().map(|(i, t)| (*i, t.as_str())).collect();
    let cast_media = related_media(&app, viewer.user.as_ref(), &cast_pairs, false).await;
    let crew_media = related_media(&app, viewer.user.as_ref(), &crew_pairs, false).await;
    let cast_out: Vec<Value> = cast
        .iter()
        .map(|r| {
            models::cast_credit(
                r,
                find_media(
                    &cast_media,
                    &r["id"],
                    r["media_type"].as_str().unwrap_or(""),
                ),
            )
        })
        .filter(|c| c["adult"].as_bool() != Some(true) && c["character"] != "Thanks")
        .collect();
    let crew_out: Vec<Value> = crew
        .iter()
        .map(|r| {
            models::crew_credit(
                r,
                find_media(
                    &crew_media,
                    &r["id"],
                    r["media_type"].as_str().unwrap_or(""),
                ),
            )
        })
        .filter(|c| c["adult"].as_bool() != Some(true) && c["job"] != "Thanks")
        .collect();
    Ok(Json(
        json!({ "cast": cast_out, "crew": crew_out, "id": data["id"] }),
    ))
}

pub async fn collection(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let data = tmdb(&app)
        .collection(id_of(&id), Some(&language(&app, &viewer, &q)))
        .await
        .map_err(failed("Unable to retrieve collection."))?;
    // Seerr reads collection.parts.map(...): without a list of parts it fails
    let Some(parts) = data["parts"].as_array().cloned() else {
        return Err(ApiError::message(500, "Unable to retrieve collection."));
    };
    let ids: Vec<(i64, &str)> = parts
        .iter()
        .map(|p| (p["id"].as_i64().unwrap_or(0), "movie"))
        .collect();
    let media = related_media(&app, viewer.user.as_ref(), &ids, true).await;
    Ok(Json(models::collection(&data, &media)))
}

// Search

fn capture(pattern: &str, text: &str) -> Option<String> {
    Regex::new(pattern)
        .ok()?
        .captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn single_page(results: Vec<Value>) -> Value {
    json!({ "page": 1, "total_pages": 1, "total_results": results.len(), "results": results })
}

fn typed(list: &Value, kind: &str) -> Vec<Value> {
    list.as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut v| {
            v["media_type"] = json!(kind);
            v
        })
        .collect()
}

/// Seerr's search shortcuts: tmdb:123, imdb:tt123, tvdb:123 and year:2020
async fn provider_search(
    app: &AppRef,
    query: &str,
    language: &str,
) -> Option<anyhow::Result<Value>> {
    let lower = query.to_lowercase();
    let t = tmdb(app);
    if let Some(id) = capture(r"tmdb:(\d+)", &lower) {
        let id: i64 = id.parse().unwrap_or(0);
        let (movie, show, person) = tokio::join!(
            t.movie(id, Some(language)),
            t.tv(id, Some(language)),
            t.person(id, Some(language))
        );
        let mut results = Vec::new();
        for found in [movie, show, person].into_iter().flatten() {
            results.push(if !found["title"].is_null() {
                models::movie_details_to_result(&found)
            } else if !found["number_of_seasons"].is_null() {
                models::tv_details_to_result(&found)
            } else {
                models::person_details_to_result(&found)
            });
        }
        return Some(Ok(single_page(results)));
    }
    for (pattern, source) in [(r"imdb:((?:tt|nm)\d+)", "imdb"), (r"tvdb:(\d+)", "tvdb")] {
        if let Some(id) = capture(pattern, &lower) {
            return Some(t.find_external(&id, source, false).await.map(|found| {
                let mut results = typed(&found["movie_results"], "movie");
                results.extend(typed(&found["tv_results"], "tv"));
                results.extend(typed(&found["person_results"], "person"));
                single_page(results)
            }));
        }
    }
    if let Some(year) = capture(r"year:(\d{4})", &lower) {
        let year: i64 = year.parse().unwrap_or(0);
        let text = Regex::new(r"year:\d{4}")
            .unwrap()
            .replace(query, "")
            .into_owned();
        let (movies, shows) = tokio::join!(
            t.search_movies(&text, 1, None, Some(year)),
            t.search_tv(&text, 1, None, Some(year))
        );
        let mut results = Vec::new();
        for list in [movies, shows] {
            for mut r in list["results"].as_array().cloned().unwrap_or_default() {
                r["media_type"] = json!(if r["title"].is_null() { "tv" } else { "movie" });
                results.push(r);
            }
        }
        return Some(Ok(single_page(results)));
    }
    None
}

pub async fn search(State(app): State<AppRef>, viewer: Viewer, q: Query) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = failed("Unable to retrieve search results.");
    let query = q.str("query").unwrap_or_default();
    let language = language(&app, &viewer, &q);
    let data = match provider_search(&app, &query, &language).await {
        Some(r) => r.map_err(fail)?,
        None => {
            tmdb(&app)
                .search_multi(&query, q.page(), Some(&language))
                .await
        }
    };
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let pairs: Vec<(i64, String)> = results
        .iter()
        .map(|r| {
            (
                r["id"].as_i64().unwrap_or(0),
                r["media_type"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    let refs: Vec<(i64, &str)> = pairs.iter().map(|(i, t)| (*i, t.as_str())).collect();
    let media = related_media(&app, viewer.user.as_ref(), &refs, false).await;
    Ok(Json(json!({
        "page": data["page"],
        "totalPages": data["total_pages"],
        "totalResults": data["total_results"],
        "results": models::search_results(&data["results"], &media),
    })))
}

pub async fn search_keyword(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(
        tmdb(&app)
            .search_keyword(&q.str("query").unwrap_or_default(), q.page())
            .await
            .map_err(failed("Unable to retrieve keyword search results."))?,
    ))
}

pub async fn search_company(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(
        tmdb(&app)
            .search_company(&q.str("query").unwrap_or_default(), q.page())
            .await
            .map_err(failed("Unable to retrieve company search results."))?,
    ))
}
