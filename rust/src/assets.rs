//! Files that are part of the program: Seerr's public folder (logos, icons, the
//! web app manifest) and this version's styles and script. All built in, so the
//! program is one file.

use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

use crate::state::AppRef;

#[derive(RustEmbed)]
#[folder = "assets"]
struct Assets;

#[derive(RustEmbed)]
#[folder = "../public"]
struct Public;

/// Seerr's own pictures, such as the logos of other sites
#[derive(RustEmbed)]
#[folder = "../src/assets"]
#[include = "*.svg"]
#[include = "**/*.svg"]
struct AppAssets;

fn serve(file: rust_embed::EmbeddedFile, name: &str, headers: &HeaderMap, cache: &str) -> Response {
    let etag = format!(
        "\"{}\"",
        file.metadata
            .sha256_hash()
            .iter()
            .take(12)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    if headers.get(IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        return StatusCode::NOT_MODIFIED.into_response();
    }
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    (
        [
            (CONTENT_TYPE, mime.to_string()),
            (CACHE_CONTROL, cache.to_string()),
            (ETAG, etag),
        ],
        Body::from(file.data.into_owned()),
    )
        .into_response()
}

pub async fn asset(Path(name): Path<String>, headers: HeaderMap) -> Response {
    if let Some(inner) = name.strip_prefix("app/") {
        return match AppAssets::get(inner) {
            Some(file) => serve(file, inner, &headers, "public, max-age=86400"),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    match Assets::get(&name) {
        // The pages ask for them with the version, so they can be kept a long time
        Some(file) => serve(file, &name, &headers, "public, max-age=31536000, immutable"),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Files of Seerr's public folder, at the top of the site like Seerr has them
pub async fn public_or_not_found(State(_app): State<AppRef>, request: Request) -> Response {
    let name = request.uri().path().trim_start_matches('/');
    if let Some(file) = Public::get(name) {
        let cache = if name == "sw.js" || name == "site.webmanifest" {
            "no-cache"
        } else {
            "public, max-age=86400"
        };
        return serve(file, name, request.headers(), cache);
    }
    (StatusCode::NOT_FOUND, "Not found").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_built_in() {
        assert!(Assets::get("seerr.css").is_some(), "run tools/css.sh");
        assert!(Assets::get("seerr.js").is_some());
        assert!(Public::get("logo_full.svg").is_some());
        assert!(Public::get("site.webmanifest").is_some());
        assert!(AppAssets::get("services/imdb.svg").is_some());
        assert!(AppAssets::get("rt_fresh.svg").is_some());
    }
}
