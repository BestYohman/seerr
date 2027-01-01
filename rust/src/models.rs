//! TMDB answers in the shapes Seerr's API sends (server/models in the original).

use serde_json::{Map, Value, json};

/// A field as TMDB sent it; None when it was not sent at all
fn g(v: &Value, key: &str) -> Option<Value> {
    v.get(key).cloned()
}

/// Seerr leaves out what TMDB did not send (JSON.stringify drops undefined) and
/// keeps what it sent as null
fn obj(pairs: Vec<(&str, Option<Value>)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        if let Some(v) = v {
            m.insert(k.to_string(), v);
        }
    }
    Value::Object(m)
}

fn list(v: &Value, f: impl Fn(&Value) -> Value) -> Value {
    Value::Array(
        v.as_array()
            .map(|l| l.iter().map(f).collect())
            .unwrap_or_default(),
    )
}

pub fn cast(p: &Value) -> Value {
    obj(vec![
        ("castId", g(p, "cast_id")),
        ("character", g(p, "character")),
        ("creditId", g(p, "credit_id")),
        ("id", g(p, "id")),
        ("name", g(p, "name")),
        ("order", g(p, "order")),
        ("gender", g(p, "gender")),
        ("profilePath", g(p, "profile_path")),
    ])
}

pub fn aggregate_cast(p: &Value) -> Value {
    obj(vec![
        ("castId", g(p, "cast_id")),
        ("character", g(&p["roles"][0], "character")),
        ("creditId", g(&p["roles"][0], "credit_id")),
        ("id", g(p, "id")),
        ("name", g(p, "name")),
        ("order", g(p, "order")),
        ("gender", g(p, "gender")),
        ("profilePath", g(p, "profile_path")),
    ])
}

pub fn crew(p: &Value) -> Value {
    obj(vec![
        ("creditId", g(p, "credit_id")),
        ("department", g(p, "department")),
        ("id", g(p, "id")),
        ("job", g(p, "job")),
        ("name", g(p, "name")),
        ("gender", g(p, "gender")),
        ("profilePath", g(p, "profile_path")),
    ])
}

pub fn external_ids(e: &Value) -> Value {
    obj(vec![
        ("facebookId", g(e, "facebook_id")),
        ("freebaseId", g(e, "freebase_id")),
        ("freebaseMid", g(e, "freebase_mid")),
        ("imdbId", g(e, "imdb_id")),
        ("instagramId", g(e, "instagram_id")),
        ("tvdbId", g(e, "tvdb_id")),
        ("tvrageId", g(e, "tvrage_id")),
        ("twitterId", g(e, "twitter_id")),
    ])
}

pub fn videos(v: &Value) -> Value {
    list(&v["results"], |video| {
        let site = video["site"].as_str().unwrap_or("");
        let key = video["key"].as_str().unwrap_or("");
        obj(vec![
            ("site", g(video, "site")),
            ("key", g(video, "key")),
            ("name", g(video, "name")),
            ("size", g(video, "size")),
            ("type", g(video, "type")),
            (
                "url",
                if site == "YouTube" {
                    Some(json!(format!("https://www.youtube.com/watch?v={key}")))
                } else {
                    None
                },
            ),
        ])
    })
}

fn provider_details(list_: &Value) -> Value {
    list(list_, |p| {
        obj(vec![
            ("displayPriority", g(p, "display_priority")),
            ("logoPath", g(p, "logo_path")),
            ("id", g(p, "provider_id")),
            ("name", g(p, "provider_name")),
        ])
    })
}

pub fn watch_providers(results: &Value) -> Value {
    Value::Array(
        results
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(country, p)| {
                        obj(vec![
                            ("iso_3166_1", Some(json!(country))),
                            ("link", g(p, "link")),
                            ("buy", Some(provider_details(&p["buy"]))),
                            ("flatrate", Some(provider_details(&p["flatrate"]))),
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default(),
    )
}

pub fn watch_provider_details(list_: &Value) -> Value {
    provider_details(list_)
}

pub fn production_company(c: &Value) -> Value {
    obj(vec![
        ("id", g(c, "id")),
        ("name", g(c, "name")),
        ("originCountry", g(c, "origin_country")),
        ("description", g(c, "description")),
        ("headquarters", g(c, "headquarters")),
        ("homepage", g(c, "homepage")),
        ("logoPath", g(c, "logo_path")),
    ])
}

pub fn network(n: &Value) -> Value {
    obj(vec![
        ("id", g(n, "id")),
        ("name", g(n, "name")),
        ("originCountry", g(n, "origin_country")),
        ("headquarters", g(n, "headquarters")),
        ("homepage", g(n, "homepage")),
        ("logoPath", g(n, "logo_path")),
    ])
}

fn keywords(list_: &Value) -> Value {
    list(list_, |k| json!({ "id": k["id"], "name": k["name"] }))
}

pub fn movie_details(m: &Value, media: Option<Value>, on_watchlist: Option<bool>) -> Value {
    let collection = &m["belongs_to_collection"];
    obj(vec![
        ("id", g(m, "id")),
        ("adult", g(m, "adult")),
        ("budget", g(m, "budget")),
        ("genres", g(m, "genres")),
        ("relatedVideos", Some(videos(&m["videos"]))),
        ("originalLanguage", g(m, "original_language")),
        ("originalTitle", g(m, "original_title")),
        ("popularity", g(m, "popularity")),
        (
            "productionCompanies",
            Some(list(&m["production_companies"], production_company)),
        ),
        ("productionCountries", g(m, "production_countries")),
        ("releaseDate", g(m, "release_date")),
        ("releases", g(m, "release_dates")),
        ("revenue", g(m, "revenue")),
        ("spokenLanguages", g(m, "spoken_languages")),
        ("status", g(m, "status")),
        ("title", g(m, "title")),
        ("video", g(m, "video")),
        ("voteAverage", g(m, "vote_average")),
        ("voteCount", g(m, "vote_count")),
        ("backdropPath", g(m, "backdrop_path")),
        ("homepage", g(m, "homepage")),
        ("imdbId", g(m, "imdb_id")),
        ("overview", g(m, "overview")),
        ("posterPath", g(m, "poster_path")),
        ("runtime", g(m, "runtime")),
        ("tagline", g(m, "tagline")),
        (
            "credits",
            Some(
                json!({ "cast": list(&m["credits"]["cast"], cast), "crew": list(&m["credits"]["crew"], crew) }),
            ),
        ),
        (
            "collection",
            if collection.is_object() {
                Some(json!({
                    "id": collection["id"], "name": collection["name"],
                    "posterPath": collection["poster_path"], "backdropPath": collection["backdrop_path"],
                }))
            } else {
                None
            },
        ),
        ("externalIds", Some(external_ids(&m["external_ids"]))),
        ("mediaInfo", media),
        (
            "watchProviders",
            Some(watch_providers(&m["watch/providers"]["results"])),
        ),
        ("keywords", Some(keywords(&m["keywords"]["keywords"]))),
        ("onUserWatchlist", on_watchlist.map(Value::from)),
    ])
}

pub fn episode(e: &Value) -> Value {
    obj(vec![
        ("id", g(e, "id")),
        ("airDate", g(e, "air_date")),
        ("episodeNumber", g(e, "episode_number")),
        ("name", g(e, "name")),
        ("overview", g(e, "overview")),
        ("productionCode", g(e, "production_code")),
        ("seasonNumber", g(e, "season_number")),
        ("showId", g(e, "show_id")),
        ("voteAverage", g(e, "vote_average")),
        ("voteCount", g(e, "vote_count")),
        ("stillPath", g(e, "still_path")),
    ])
}

fn season_result(s: &Value) -> Value {
    obj(vec![
        ("airDate", g(s, "air_date")),
        ("episodeCount", g(s, "episode_count")),
        ("id", g(s, "id")),
        ("name", g(s, "name")),
        ("overview", g(s, "overview")),
        ("seasonNumber", g(s, "season_number")),
        ("posterPath", g(s, "poster_path")),
    ])
}

pub fn season_with_episodes(s: &Value) -> Value {
    obj(vec![
        ("airDate", g(s, "air_date")),
        ("episodes", Some(list(&s["episodes"], episode))),
        ("externalIds", Some(external_ids(&s["external_ids"]))),
        ("id", g(s, "id")),
        ("name", g(s, "name")),
        ("overview", g(s, "overview")),
        ("seasonNumber", g(s, "season_number")),
        ("posterPath", g(s, "poster_path")),
    ])
}

pub fn tv_details(s: &Value, media: Option<Value>, on_watchlist: Option<bool>) -> Value {
    obj(vec![
        ("createdBy", g(s, "created_by")),
        ("episodeRunTime", g(s, "episode_run_time")),
        ("firstAirDate", g(s, "first_air_date")),
        (
            "genres",
            Some(list(
                &s["genres"],
                |g| json!({ "id": g["id"], "name": g["name"] }),
            )),
        ),
        ("relatedVideos", Some(videos(&s["videos"]))),
        ("homepage", g(s, "homepage")),
        ("id", g(s, "id")),
        ("inProduction", g(s, "in_production")),
        ("languages", g(s, "languages")),
        ("lastAirDate", g(s, "last_air_date")),
        ("name", g(s, "name")),
        ("networks", Some(list(&s["networks"], network))),
        ("numberOfEpisodes", g(s, "number_of_episodes")),
        ("numberOfSeasons", g(s, "number_of_seasons")),
        ("originCountry", g(s, "origin_country")),
        ("originalLanguage", g(s, "original_language")),
        ("originalName", g(s, "original_name")),
        ("tagline", g(s, "tagline")),
        ("overview", g(s, "overview")),
        ("popularity", g(s, "popularity")),
        (
            "productionCompanies",
            Some(list(&s["production_companies"], |c| {
                obj(vec![
                    ("id", g(c, "id")),
                    ("name", g(c, "name")),
                    ("originCountry", g(c, "origin_country")),
                    ("logoPath", g(c, "logo_path")),
                ])
            })),
        ),
        ("productionCountries", g(s, "production_countries")),
        ("contentRatings", g(s, "content_ratings")),
        (
            "spokenLanguages",
            Some(list(
                &s["spoken_languages"],
                |l| json!({ "englishName": l["english_name"], "iso_639_1": l["iso_639_1"], "name": l["name"] }),
            )),
        ),
        ("seasons", Some(list(&s["seasons"], season_result))),
        ("status", g(s, "status")),
        ("type", g(s, "type")),
        ("voteAverage", g(s, "vote_average")),
        ("voteCount", g(s, "vote_count")),
        ("backdropPath", g(s, "backdrop_path")),
        (
            "lastEpisodeToAir",
            Some(if s["last_episode_to_air"].is_object() {
                episode(&s["last_episode_to_air"])
            } else {
                Value::Null
            }),
        ),
        (
            "nextEpisodeToAir",
            Some(if s["next_episode_to_air"].is_object() {
                episode(&s["next_episode_to_air"])
            } else {
                Value::Null
            }),
        ),
        ("posterPath", g(s, "poster_path")),
        (
            "credits",
            Some(json!({
                "cast": list(&s["aggregate_credits"]["cast"], aggregate_cast),
                "crew": list(&s["credits"]["crew"], crew),
            })),
        ),
        ("externalIds", Some(external_ids(&s["external_ids"]))),
        ("keywords", Some(keywords(&s["keywords"]["results"]))),
        ("mediaInfo", media),
        (
            "watchProviders",
            Some(watch_providers(&s["watch/providers"]["results"])),
        ),
        ("onUserWatchlist", on_watchlist.map(Value::from)),
    ])
}

pub fn person_details(p: &Value) -> Value {
    obj(vec![
        ("id", g(p, "id")),
        ("name", g(p, "name")),
        ("birthday", g(p, "birthday")),
        ("deathday", g(p, "deathday")),
        ("knownForDepartment", g(p, "known_for_department")),
        ("alsoKnownAs", g(p, "also_known_as")),
        ("gender", g(p, "gender")),
        ("biography", g(p, "biography")),
        ("popularity", g(p, "popularity")),
        ("placeOfBirth", g(p, "place_of_birth")),
        ("profilePath", g(p, "profile_path")),
        ("adult", g(p, "adult")),
        ("imdbId", g(p, "imdb_id")),
        ("homepage", g(p, "homepage")),
    ])
}

fn credit_common(c: &Value) -> Vec<(&'static str, Option<Value>)> {
    vec![
        ("id", g(c, "id")),
        ("originalLanguage", g(c, "original_language")),
        ("episodeCount", g(c, "episode_count")),
        ("overview", g(c, "overview")),
        ("originCountry", g(c, "origin_country")),
        ("originalName", g(c, "original_name")),
        ("voteCount", g(c, "vote_count")),
        ("name", g(c, "name")),
        ("mediaType", g(c, "media_type")),
        ("popularity", g(c, "popularity")),
        ("creditId", g(c, "credit_id")),
        ("backdropPath", g(c, "backdrop_path")),
        ("firstAirDate", g(c, "first_air_date")),
        ("voteAverage", g(c, "vote_average")),
        ("genreIds", g(c, "genre_ids")),
        ("posterPath", g(c, "poster_path")),
        ("originalTitle", g(c, "original_title")),
        ("video", g(c, "video")),
        ("title", g(c, "title")),
        ("adult", g(c, "adult")),
        ("releaseDate", g(c, "release_date")),
    ]
}

pub fn cast_credit(c: &Value, media: Option<Value>) -> Value {
    let mut pairs = credit_common(c);
    pairs.push(("character", g(c, "character")));
    pairs.push(("mediaInfo", media));
    obj(pairs)
}

pub fn crew_credit(c: &Value, media: Option<Value>) -> Value {
    let mut pairs = credit_common(c);
    pairs.push(("department", g(c, "department")));
    pairs.push(("job", g(c, "job")));
    pairs.push(("mediaInfo", media));
    obj(pairs)
}

pub fn movie_result(m: &Value, media: Option<Value>) -> Value {
    obj(vec![
        ("id", g(m, "id")),
        ("mediaType", Some(json!("movie"))),
        ("adult", g(m, "adult")),
        ("genreIds", g(m, "genre_ids")),
        ("originalLanguage", g(m, "original_language")),
        ("originalTitle", g(m, "original_title")),
        ("overview", g(m, "overview")),
        ("popularity", g(m, "popularity")),
        ("releaseDate", g(m, "release_date")),
        ("title", g(m, "title")),
        ("video", g(m, "video")),
        ("voteAverage", g(m, "vote_average")),
        ("voteCount", g(m, "vote_count")),
        ("backdropPath", g(m, "backdrop_path")),
        ("posterPath", g(m, "poster_path")),
        ("mediaInfo", media),
    ])
}

pub fn tv_result(t: &Value, media: Option<Value>) -> Value {
    obj(vec![
        ("id", g(t, "id")),
        ("firstAirDate", g(t, "first_air_date")),
        ("genreIds", g(t, "genre_ids")),
        (
            "mediaType",
            Some(if t["media_type"].is_string() {
                t["media_type"].clone()
            } else {
                json!("tv")
            }),
        ),
        ("name", g(t, "name")),
        ("originCountry", g(t, "origin_country")),
        ("originalLanguage", g(t, "original_language")),
        ("originalName", g(t, "original_name")),
        ("overview", g(t, "overview")),
        ("popularity", g(t, "popularity")),
        ("voteAverage", g(t, "vote_average")),
        ("voteCount", g(t, "vote_count")),
        ("backdropPath", g(t, "backdrop_path")),
        ("posterPath", g(t, "poster_path")),
        ("mediaInfo", media),
    ])
}

pub fn collection_result(c: &Value) -> Value {
    obj(vec![
        ("id", g(c, "id")),
        (
            "mediaType",
            Some(if c["media_type"].is_string() {
                c["media_type"].clone()
            } else {
                json!("collection")
            }),
        ),
        ("adult", g(c, "adult")),
        ("originalLanguage", g(c, "original_language")),
        ("originalTitle", g(c, "original_title")),
        ("title", g(c, "title")),
        ("overview", g(c, "overview")),
        ("backdropPath", g(c, "backdrop_path")),
        ("posterPath", g(c, "poster_path")),
    ])
}

pub fn person_result(p: &Value) -> Value {
    obj(vec![
        ("id", g(p, "id")),
        ("name", g(p, "name")),
        ("popularity", g(p, "popularity")),
        ("adult", g(p, "adult")),
        ("mediaType", g(p, "media_type")),
        ("profilePath", g(p, "profile_path")),
        (
            "knownFor",
            Some(list(&p["known_for"], |r| {
                if r["media_type"] == "movie" {
                    movie_result(r, None)
                } else {
                    tv_result(r, None)
                }
            })),
        ),
    ])
}

/// Mixed results, each with the Media row Seerr has for it
pub fn search_results(results: &Value, media: &[Value]) -> Value {
    let find = |id: &Value, kind: &str| {
        media
            .iter()
            .find(|m| m["tmdbId"] == *id && m["mediaType"] == kind)
            .cloned()
    };
    list(results, |r| match r["media_type"].as_str() {
        Some("movie") => movie_result(r, find(&r["id"], "movie")),
        Some("tv") => tv_result(r, find(&r["id"], "tv")),
        Some("collection") => collection_result(r),
        _ => person_result(r),
    })
}

pub fn movie_details_to_result(m: &Value) -> Value {
    json!({
        "id": m["id"], "media_type": "movie", "adult": m["adult"],
        "genre_ids": list(&m["genres"], |x| x["id"].clone()),
        "original_language": m["original_language"], "original_title": m["original_title"],
        "overview": m["overview"].as_str().unwrap_or(""), "popularity": m["popularity"],
        "release_date": m["release_date"], "title": m["title"], "video": m["video"],
        "vote_average": m["vote_average"], "vote_count": m["vote_count"],
        "backdrop_path": m["backdrop_path"], "poster_path": m["poster_path"],
    })
}

pub fn tv_details_to_result(t: &Value) -> Value {
    json!({
        "id": t["id"], "media_type": "tv", "first_air_date": t["first_air_date"],
        "genre_ids": list(&t["genres"], |x| x["id"].clone()), "name": t["name"],
        "origin_country": t["origin_country"], "original_language": t["original_language"],
        "original_name": t["original_name"], "overview": t["overview"], "popularity": t["popularity"],
        "vote_average": t["vote_average"], "vote_count": t["vote_count"],
        "backdrop_path": t["backdrop_path"], "poster_path": t["poster_path"],
    })
}

pub fn person_details_to_result(p: &Value) -> Value {
    json!({
        "id": p["id"], "media_type": "person", "name": p["name"], "popularity": p["popularity"],
        "adult": p["adult"], "profile_path": p["profile_path"], "known_for": [],
    })
}

pub fn collection(c: &Value, media: &[Value]) -> Value {
    let mut parts: Vec<Value> = c["parts"].as_array().cloned().unwrap_or_default();
    parts.sort_by(|a, b| {
        a["release_date"]
            .as_str()
            .unwrap_or("")
            .cmp(b["release_date"].as_str().unwrap_or(""))
    });
    obj(vec![
        ("id", g(c, "id")),
        ("name", g(c, "name")),
        ("overview", g(c, "overview")),
        ("posterPath", g(c, "poster_path")),
        ("backdropPath", g(c, "backdrop_path")),
        (
            "parts",
            Some(Value::Array(
                parts
                    .iter()
                    .map(|p| {
                        let m = media
                            .iter()
                            .find(|m| m["tmdbId"] == p["id"] && m["mediaType"] == "movie")
                            .cloned();
                        movie_result(p, m)
                    })
                    .collect(),
            )),
        ),
    ])
}
