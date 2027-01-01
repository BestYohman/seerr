//! Audiobooks: searching Audible through Listenarr, what is already in Listenarr or
//! Audiobookshelf, and requests. This fork's addition to Seerr.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::entity::book::Book;
use crate::entity::media::MediaStatus;

pub mod clients;
pub mod library;
pub mod matching;
pub mod requests;
pub mod sync;

static ENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)&(?:#(\d+)|#x([\da-f]+)|([a-z]+));").unwrap());

fn decode_entities(text: &str) -> String {
    ENTITY
        .replace_all(text, |c: &regex::Captures| {
            if let Some(name) = c.get(3) {
                let v = match name.as_str().to_lowercase().as_str() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    "nbsp" => " ",
                    "rsquo" => "’",
                    "lsquo" => "‘",
                    "rdquo" => "”",
                    "ldquo" => "“",
                    "mdash" => "—",
                    "ndash" => "–",
                    "hellip" => "…",
                    "eacute" => "é",
                    "trade" => "™",
                    "reg" => "®",
                    "copy" => "©",
                    "bull" => "•",
                    _ => return c[0].to_string(),
                };
                return v.to_string();
            }
            let code = match (c.get(1), c.get(2)) {
                (Some(d), _) => d.as_str().parse::<u32>().ok(),
                (_, Some(h)) => u32::from_str_radix(h.as_str(), 16).ok(),
                _ => None,
            };
            code.filter(|c| *c > 0 && *c <= 0x10ffff)
                .and_then(char::from_u32)
                .map(String::from)
                .unwrap_or_default()
        })
        .into_owned()
}

/// Audible's description, which is HTML, as plain text with paragraphs
pub fn to_plain_text(html: Option<&str>) -> Option<String> {
    static BR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<\s*br\s*/?>").unwrap());
    static BLOCK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)</\s*(?:p|div|li|h\d)\s*>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
    static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\S\n]+").unwrap());
    static AROUND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" ?\n ?").unwrap());
    static MANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
    let html = html.unwrap_or("");
    let text = BR.replace_all(html, "\n");
    let text = BLOCK.replace_all(&text, "\n\n");
    let text = TAG.replace_all(&text, "");
    let text = decode_entities(&text);
    let text = SPACE.replace_all(&text, " ");
    let text = AROUND.replace_all(&text, "\n");
    let text = MANY.replace_all(&text, "\n\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn unique_names(list: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i["name"].as_str())
        .map(str::trim)
    {
        if !n.is_empty() && !out.iter().any(|o| o == n) {
            out.push(n.to_string());
        }
    }
    out
}

fn insert_some(m: &mut Value, key: &str, v: Value) {
    if !v.is_null() {
        m[key] = v;
    }
}

/// A book from Audible (through Listenarr) in the shape the API sends
pub fn map_catalog_book(book: &Value) -> Value {
    let date: String = book["releaseDate"]
        .as_str()
        .or(book["publishDate"].as_str())
        .unwrap_or("")
        .chars()
        .take(10)
        .collect();
    let runtime = [
        &book["lengthMinutes"],
        &book["runtimeLengthMin"],
        &book["runtimeMinutes"],
    ]
    .into_iter()
    .find(|v| {
        v.as_f64().is_some_and(|n| n != 0.0)
            || v.as_str().is_some_and(|s| !s.is_empty() && s != "0")
    })
    .and_then(|v| {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    });
    let mut m = json!({
        "asin": book["asin"].as_str().unwrap_or("").to_uppercase(),
        "title": book["title"].as_str().unwrap_or(""),
        "authors": unique_names(&book["authors"]),
        "narrators": unique_names(&book["narrators"]),
        "series": book["series"].as_array().map(|l| l.iter().filter(|s| s["name"].as_str().is_some_and(|n| !n.is_empty())).map(|s| {
            let mut e = json!({ "name": s["name"] });
            if s["asin"].as_str().is_some_and(|a| !a.is_empty()) { e["asin"] = s["asin"].clone(); }
            if !s["position"].is_null() && s["position"] != "" { e["position"] = s["position"].clone(); }
            e
        }).collect::<Vec<_>>()).unwrap_or_default(),
        "status": MediaStatus::Unknown as i64,
    });
    insert_some(
        &mut m,
        "subtitle",
        book["subtitle"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    insert_some(
        &mut m,
        "description",
        to_plain_text(book["description"].as_str())
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    insert_some(
        &mut m,
        "imageUrl",
        book["imageUrl"]
            .as_str()
            .filter(|u| u.starts_with("https://"))
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    insert_some(
        &mut m,
        "releaseDate",
        if date.len() >= 4 && date[..4].chars().all(|c| c.is_ascii_digit()) {
            json!(date)
        } else {
            Value::Null
        },
    );
    insert_some(
        &mut m,
        "runtimeMinutes",
        runtime
            .map(|r| {
                if r.fract() == 0.0 {
                    json!(r as i64)
                } else {
                    json!(r)
                }
            })
            .unwrap_or(Value::Null),
    );
    insert_some(
        &mut m,
        "language",
        book["language"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    let abridged = book["bookFormat"].as_str().is_some_and(|f| {
        f.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == "abridged")
    });
    if abridged {
        m["abridged"] = json!(true);
    }
    m
}

/// A stored book in the same shape
pub fn map_stored_book(book: &Book) -> Value {
    let parse = |s: &str| serde_json::from_str::<Value>(s).unwrap_or(json!([]));
    let mut m = json!({
        "asin": book.asin,
        "title": book.title,
        "authors": parse(&book.authors),
        "narrators": parse(&book.narrators),
        "series": parse(&book.series),
        "status": book.status,
    });
    let opt = |v: &Option<String>| {
        v.clone()
            .filter(|s| !s.is_empty())
            .map(Value::from)
            .unwrap_or(Value::Null)
    };
    insert_some(&mut m, "subtitle", opt(&book.subtitle));
    insert_some(&mut m, "description", opt(&book.description));
    insert_some(&mut m, "imageUrl", opt(&book.image_url));
    insert_some(&mut m, "releaseDate", opt(&book.release_date));
    insert_some(
        &mut m,
        "runtimeMinutes",
        book.runtime_minutes
            .filter(|r| *r != 0)
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    insert_some(&mut m, "language", opt(&book.language));
    m
}

pub fn matchable(book: &Value) -> matching::Matchable {
    let list = |v: &Value| {
        v.as_array()
            .map(|l| {
                l.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    matching::Matchable {
        title: book["title"].as_str().unwrap_or("").to_string(),
        subtitle: book["subtitle"].as_str().map(str::to_string),
        authors: list(&book["authors"]),
        series: book["series"]
            .as_array()
            .map(|l| {
                l.iter()
                    .filter_map(|s| s["name"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    }
}
