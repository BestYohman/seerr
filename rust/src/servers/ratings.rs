//! Ratings from Rotten Tomatoes (its search service) and IMDb (through Radarr's proxy).

use crate::http::{SendNode, StatusNode};
use anyhow::Result;
use serde_json::{Value, json};

use crate::cache;

const INEXACT_TITLE_FACTOR: f64 = 0.25;
const ALTERNATE_TITLE_FACTOR: f64 = 0.8;
const PER_YEAR_PENALTY: f64 = 0.4;
const MINIMUM_SCORE: f64 = 0.175;

/// Jaro similarity, as wink-jaro-distance works it out
pub fn jaro(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let window = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut a_match = vec![false; a.len()];
    let mut b_match = vec![false; b.len()];
    let mut matches = 0.0;
    for i in 0..a.len() {
        let start = i.saturating_sub(window);
        let end = (i + window + 1).min(b.len());
        for j in start..end {
            if !b_match[j] && a[i] == b[j] {
                a_match[i] = true;
                b_match[j] = true;
                matches += 1.0;
                break;
            }
        }
    }
    if matches == 0.0 {
        return 0.0;
    }
    let mut transpositions = 0.0;
    let mut k = 0;
    for i in 0..a.len() {
        if a_match[i] {
            while !b_match[k] {
                k += 1;
            }
            if a[i] != b[k] {
                transpositions += 1.0;
            }
            k += 1;
        }
    }
    (matches / a.len() as f64
        + matches / b.len() as f64
        + (matches - transpositions / 2.0) / matches)
        / 3.0
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect()
}

fn similarity(a: &str, b: &str) -> f64 {
    if a == b {
        1.0
    } else {
        jaro(a, b) * INEXACT_TITLE_FACTOR
    }
}

fn score(hit: &Value, name: &str, year: Option<i64>) -> f64 {
    let mut titles = vec![hit["title"].as_str().unwrap_or("").to_string()];
    for key in ["aka", "titles"] {
        if let Some(list) = hit[key].as_array() {
            titles.extend(list.iter().filter_map(|t| t.as_str().map(str::to_string)));
        }
    }
    let title_score = titles
        .iter()
        .enumerate()
        .map(|(i, t)| {
            similarity(&norm(t), &norm(name)) * if i > 0 { ALTERNATE_TITLE_FACTOR } else { 1.0 }
        })
        .fold(f64::MIN, f64::max);
    let year_score = match year {
        Some(y) => (1.0
            - (hit["releaseYear"].as_i64().unwrap_or(0) - y).abs() as f64 * PER_YEAR_PENALTY)
            .max(0.0),
        None => 1.0,
    };
    let extra = if hit["rottenTomatoes"].is_object() {
        1.0
    } else {
        0.5
    };
    title_score * year_score * extra
}

fn best<'a>(hits: &'a [Value], name: &str, year: Option<i64>) -> Option<&'a Value> {
    hits.iter()
        .map(|h| (score(h, name, year), h))
        .filter(|(s, _)| *s > MINIMUM_SCORE)
        .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, h)| h)
}

async fn rt_search(
    http: &reqwest::Client,
    client_id: &str,
    query: &str,
    kind: &str,
) -> Result<Vec<Value>> {
    let filters =
        urlencoding::encode(&format!("isEmsSearchable=1 AND type:\"{kind}\"")).into_owned();
    let body = json!({
        "requests": [{ "indexName": "content_rt", "query": query, "params": format!("filters={filters}&hitsPerPage=20") }]
    });
    let key = format!("rt{body}");
    let store = cache::get("rt");
    let data = match store.get(&key) {
        Some(v) => v,
        None => {
            let v: Value = http
                .post("https://79frdp12pn-dsn.algolia.net/1/indexes/*/queries")
                .query(&[
                    (
                        "x-algolia-agent",
                        "Algolia for JavaScript (4.14.3); Browser (lite)",
                    ),
                    ("x-algolia-api-key", "175588f6e5f8319b27702e4cc4013561"),
                    ("x-algolia-application-id", "79FRDP12PN"),
                ])
                .header("x-algolia-usertoken", client_id)
                .json(&body)
                .send_node()
                .await?
                .error_for_status_node()?
                .json()
                .await?;
            store.set(&key, v.clone());
            v
        }
    };
    Ok(data["results"]
        .as_array()
        .and_then(|r| r.iter().find(|r| r["index"] == "content_rt"))
        .and_then(|r| r["hits"].as_array().cloned())
        .unwrap_or_default())
}

/// A movie's Rotten Tomatoes scores, or None when it cannot be found
pub async fn rt_movie(
    http: &reqwest::Client,
    client_id: &str,
    name: &str,
    year: i64,
) -> Result<Option<Value>> {
    let query = regex_lite_the(name);
    let hits = rt_search(http, client_id, &query, "movie").await?;
    let Some(movie) = best(&hits, name, Some(year)) else {
        return Ok(None);
    };
    let rt = &movie["rottenTomatoes"];
    if !rt.is_object() {
        return Ok(None);
    }
    let critics = rt["criticsScore"].as_i64().unwrap_or(0);
    let audience = rt["audienceScore"].as_i64().unwrap_or(0);
    Ok(Some(json!({
        "title": movie["title"],
        "url": format!("https://www.rottentomatoes.com/m/{}", movie["vanity"].as_str().unwrap_or("")),
        "criticsRating": if rt["certifiedFresh"].as_bool() == Some(true) { "Certified Fresh" } else if critics >= 60 { "Fresh" } else { "Rotten" },
        "criticsScore": rt["criticsScore"],
        "audienceRating": if audience >= 60 { "Upright" } else { "Spilled" },
        "audienceScore": rt["audienceScore"],
        "year": movie["releaseYear"].as_i64().or_else(|| movie["releaseYear"].as_str().and_then(|y| y.parse().ok())),
    })))
}

pub async fn rt_tv(
    http: &reqwest::Client,
    client_id: &str,
    name: &str,
    year: Option<i64>,
) -> Result<Option<Value>> {
    let hits = rt_search(http, client_id, name, "tv").await?;
    let Some(show) = best(&hits, name, year) else {
        return Ok(None);
    };
    let rt = &show["rottenTomatoes"];
    if !rt.is_object() {
        return Ok(None);
    }
    let critics = rt["criticsScore"].as_i64().unwrap_or(0);
    let audience = rt["audienceScore"].as_i64().unwrap_or(0);
    Ok(Some(json!({
        "title": show["title"],
        "url": format!("https://www.rottentomatoes.com/tv/{}", show["vanity"].as_str().unwrap_or("")),
        "criticsRating": if critics >= 60 { "Fresh" } else { "Rotten" },
        "criticsScore": rt["criticsScore"],
        "audienceRating": if audience >= 60 { "Upright" } else { "Spilled" },
        "audienceScore": rt["audienceScore"],
        "year": show["releaseYear"].as_i64().or_else(|| show["releaseYear"].as_str().and_then(|y| y.parse().ok())),
    })))
}

/// Seerr leaves out "the" when searching for movies
fn regex_lite_the(name: &str) -> String {
    let mut out = String::new();
    let words: Vec<&str> = name.split(' ').collect();
    for (i, w) in words.iter().enumerate() {
        if w.eq_ignore_ascii_case("the") {
            continue;
        }
        out.push_str(w);
        if i + 1 < words.len() {
            out.push(' ');
        }
    }
    out
}

/// A movie's IMDb rating, through Radarr's service
pub async fn imdb_movie(http: &reqwest::Client, imdb_id: &str) -> Result<Option<Value>> {
    let request = http
        .get(format!("https://api.radarr.video/v1/movie/imdb/{imdb_id}"))
        .header("Accept", "application/json");
    let data = cache::get_json(cache::get("imdb"), request, &format!("imdb/{imdb_id}")).await?;
    let first = &data[0];
    if first.is_null() || first["ImdbId"] != imdb_id || first["MovieRatings"]["Imdb"].is_null() {
        return Ok(None);
    }
    Ok(Some(json!({
        "title": first["Title"],
        "url": format!("https://www.imdb.com/title/{}", first["ImdbId"].as_str().unwrap_or("")),
        "criticsScore": first["MovieRatings"]["Imdb"]["Value"],
        "criticsScoreCount": first["MovieRatings"]["Imdb"]["Count"],
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jaro_like_wink() {
        assert!((jaro("martha", "marhta") - 0.9444).abs() < 0.001);
        assert_eq!(jaro("same", "same"), 1.0);
        assert_eq!(regex_lite_the("The Matrix"), "Matrix");
    }
}
