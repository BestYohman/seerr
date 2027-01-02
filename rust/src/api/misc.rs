//! The smaller routes from Seerr's routes/index.ts: regions, languages, genres,
//! studios, networks, keywords, watch providers, certifications and backdrops.

use crate::http::SendNode;
use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};

use super::common::{Query, api_locale, credentials, failed, tmdb, tmdb_for};
use crate::auth::Viewer;
use crate::entity::discover_slider::DiscoverSlider;
use crate::entity::select;
use crate::error::{ApiError, ApiResult};
use crate::models;
use crate::state::AppRef;

pub async fn discover_sliders(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let list: Vec<DiscoverSlider> = select(
        &app.db,
        r#"SELECT * FROM "discover_slider" ORDER BY "order" ASC"#,
        &[],
    )
    .await?;
    Ok(Json(Value::Array(
        list.iter().map(|s| Value::Object(s.json())).collect(),
    )))
}

pub async fn pushover_sounds(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let fail = || ApiError::message(500, "Unable to retrieve Pushover sounds.");
    let Some(token) = q.text("token") else {
        tracing::debug!(
            label = "API",
            "Something went wrong retrieving Pushover sounds: Pushover application token missing from request"
        );
        return Err(fail());
    };
    let r = app
        .http
        .get("https://api.pushover.net/1/sounds.json")
        .query(&[("token", token)])
        .send_node()
        .await
        .map_err(|_| fail())?;
    if !r.status().is_success() {
        return Err(fail());
    }
    let data: Value = r.json().await.map_err(|_| fail())?;
    let sounds: Vec<Value> = data["sounds"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(name, description)| json!({ "name": name, "description": description }))
                .collect()
        })
        .unwrap_or_default();
    Ok(Json(Value::Array(sounds)))
}

pub async fn regions(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(Value::Array(
        tmdb(&app)
            .regions()
            .await
            .map_err(failed("Unable to retrieve regions."))?,
    )))
}

pub async fn languages(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(Value::Array(
        tmdb(&app)
            .languages()
            .await
            .map_err(failed("Unable to retrieve languages."))?,
    )))
}

pub async fn studio(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    credentials(&viewer)?;
    let data = tmdb(&app)
        .studio(id.trim().parse().unwrap_or(0))
        .await
        .map_err(failed("Unable to retrieve studio."))?;
    Ok(Json(models::production_company(&data)))
}

pub async fn network(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    credentials(&viewer)?;
    let data = tmdb(&app)
        .network(id.trim().parse().unwrap_or(0))
        .await
        .map_err(failed("Unable to retrieve network."))?;
    Ok(Json(models::network(&data)))
}

pub async fn movie_genres(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let language = q
        .str("language")
        .unwrap_or_else(|| api_locale(&app, &viewer));
    Ok(Json(Value::Array(
        tmdb(&app)
            .genres("movie", Some(&language))
            .await
            .map_err(failed("Unable to retrieve movie genres."))?,
    )))
}

pub async fn tv_genres(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    let language = q
        .str("language")
        .unwrap_or_else(|| api_locale(&app, &viewer));
    Ok(Json(Value::Array(
        tmdb(&app)
            .genres("tv", Some(&language))
            .await
            .map_err(failed("Unable to retrieve series genres."))?,
    )))
}

pub async fn backdrops(State(app): State<AppRef>) -> ApiResult<Json<Value>> {
    let data = tmdb_for(&app, None)
        .trending("all", 1, "week", None)
        .await
        .map_err(failed("Unable to retrieve backdrops."))?;
    let list: Vec<Value> = data["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r["media_type"] != "person")
        .filter_map(|r| {
            r["backdrop_path"]
                .as_str()
                .filter(|b| !b.is_empty())
                .map(|b| json!(b))
        })
        .collect();
    Ok(Json(Value::Array(list)))
}

pub async fn keyword(
    State(app): State<AppRef>,
    viewer: Viewer,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    credentials(&viewer)?;
    let data = tmdb_for(&app, None)
        .keyword(id.trim().parse().unwrap_or(0))
        .await
        .map_err(failed("Unable to retrieve keyword data."))?;
    Ok(Json(data.unwrap_or(Value::Null)))
}

pub async fn watch_provider_regions(
    State(app): State<AppRef>,
    viewer: Viewer,
) -> ApiResult<Json<Value>> {
    credentials(&viewer)?;
    Ok(Json(
        tmdb_for(&app, None)
            .watch_provider_regions(None)
            .await
            .map_err(failed("Unable to retrieve watch provider regions."))?,
    ))
}

pub async fn movie_watch_providers(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    credentials(&viewer)?;
    let data = tmdb_for(&app, None)
        .watch_providers("movie", &q.str("watchRegion").unwrap_or_default(), None)
        .await
        .map_err(failed("Unable to retrieve movie watch providers."))?;
    Ok(Json(models::watch_provider_details(&data)))
}

pub async fn tv_watch_providers(
    State(app): State<AppRef>,
    viewer: Viewer,
    q: Query,
) -> ApiResult<Json<Value>> {
    credentials(&viewer)?;
    let data = tmdb_for(&app, None)
        .watch_providers("tv", &q.str("watchRegion").unwrap_or_default(), None)
        .await
        .map_err(failed("Unable to retrieve tv watch providers."))?;
    Ok(Json(models::watch_provider_details(&data)))
}

pub async fn movie_certifications(
    State(app): State<AppRef>,
    viewer: Viewer,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(tmdb(&app).certifications("movie").await.map_err(
        failed("Unable to retrieve movie certifications."),
    )?))
}

pub async fn tv_certifications(
    State(app): State<AppRef>,
    viewer: Viewer,
) -> ApiResult<Json<Value>> {
    viewer.user()?;
    Ok(Json(tmdb(&app).certifications("tv").await.map_err(
        failed("Unable to retrieve TV certifications."),
    )?))
}
