//! /api-docs: the API documentation page (Swagger UI), served as Seerr's
//! swagger-ui-express serves it, with the description from seerr-api.yml.

use std::sync::LazyLock;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use regex::Regex;
use rust_embed::RustEmbed;
use serde_json::Value;

#[derive(RustEmbed)]
#[folder = "swagger"]
struct Swagger;

const SPEC_TEXT: &str = include_str!("../../seerr-api.yml");

/// js-yaml reads unquoted dates as Date objects, which JSON writes as ISO
/// times; serde_yaml keeps them as text, so they are turned into ISO times first
fn js_yaml_dates(text: &str) -> String {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?m)^(\s*(?:- )?[^\s:'][^:]*:\s+)(\d{4}-\d{1,2}-\d{1,2}(?:(?:[Tt]|[ \t]+)\d{1,2}:\d{2}:\d{2}(?:\.\d*)?(?:[ \t]*Z|[-+]\d{1,2}(?::\d{2})?)?)?)[ \t]*$",
        )
        .unwrap()
    });
    LINE.replace_all(text, |c: &regex::Captures| {
        let raw = &c[2];
        let iso = iso_of(raw).unwrap_or_else(|| raw.to_string());
        format!("{}'{}'", &c[1], iso)
    })
    .into_owned()
}

fn iso_of(raw: &str) -> Option<String> {
    use time::format_description::well_known::Rfc3339;
    let fmt = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
    );
    if raw.len() <= 10 {
        let parts: Vec<i32> = raw.split('-').filter_map(|p| p.parse().ok()).collect();
        let date = time::Date::from_calendar_date(
            parts[0],
            time::Month::try_from(parts[1] as u8).ok()?,
            parts[2] as u8,
        )
        .ok()?;
        return date.midnight().assume_utc().format(&fmt).ok();
    }
    let normalized = raw.replace([' ', 't'], "T");
    let with_zone = if normalized.ends_with('Z')
        || normalized[10..].contains('+')
        || normalized[10..].contains('-')
    {
        normalized
    } else {
        format!("{normalized}Z")
    };
    time::OffsetDateTime::parse(&with_zone, &Rfc3339)
        .ok()?
        .to_offset(time::UtcOffset::UTC)
        .format(&fmt)
        .ok()
}

/// JSON.stringify(value, null, 2), with JavaScript's key order: keys that are
/// array indexes come first, smallest first, then the rest as written
pub fn js_pretty(value: &Value, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth + 1);
    let end_pad = "  ".repeat(depth);
    match value {
        Value::Object(map) if map.is_empty() => out.push_str("{}"),
        Value::Object(map) => {
            let mut index_keys: Vec<(&String, u32)> = map
                .keys()
                .filter_map(|k| index_key(k).map(|n| (k, n)))
                .collect();
            index_keys.sort_by_key(|(_, n)| *n);
            let ordered: Vec<&String> = index_keys
                .iter()
                .map(|(k, _)| *k)
                .chain(map.keys().filter(|k| index_key(k).is_none()))
                .collect();
            out.push_str("{\n");
            for (i, k) in ordered.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad);
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push_str(": ");
                js_pretty(&map[k.as_str()], depth + 1, out);
            }
            out.push('\n');
            out.push_str(&end_pad);
            out.push('}');
        }
        Value::Array(list) if list.is_empty() => out.push_str("[]"),
        Value::Array(list) => {
            out.push_str("[\n");
            for (i, v) in list.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                out.push_str(&pad);
                js_pretty(v, depth + 1, out);
            }
            out.push('\n');
            out.push_str(&end_pad);
            out.push(']');
        }
        Value::Number(n) if n.is_f64() => {
            out.push_str(&crate::gate::js::number_string(n.as_f64().unwrap_or(0.0)))
        }
        other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
    }
}

/// A key JavaScript keeps in number order: a canonical array index
fn index_key(k: &str) -> Option<u32> {
    let n: u32 = k.parse().ok()?;
    (n.to_string() == k && n != u32::MAX).then_some(n)
}

static INIT_JS: LazyLock<String> = LazyLock::new(|| {
    let doc: Value = serde_yaml::from_str(&js_yaml_dates(SPEC_TEXT)).unwrap_or(Value::Null);
    let options = serde_json::json!({ "swaggerDoc": doc, "customOptions": {} });
    let mut out = String::new();
    let file = |name: &str| {
        Swagger::get(name)
            .map(|f| String::from_utf8_lossy(&f.data).into_owned())
            .unwrap_or_default()
    };
    out.push_str(&file("init-start.js"));
    js_pretty(&options, 0, &mut out);
    out.push_str(&file("init-end.js"));
    out
});

fn express_redirect(to: &str) -> Response {
    (
        StatusCode::MOVED_PERMANENTLY,
        [
            ("content-type", "text/html; charset=UTF-8".to_string()),
            ("content-security-policy", "default-src 'none'".to_string()),
            ("x-content-type-options", "nosniff".to_string()),
            ("location", to.to_string()),
        ],
        format!(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Redirecting</title>\n</head>\n<body>\n<pre>Redirecting to {to}</pre>\n</body>\n</html>\n"
        ),
    )
        .into_response()
}

/// Everything under /api-docs
pub async fn serve(request: Request) -> Response {
    let path = request.uri().path();
    let rest = path.strip_prefix("/api-docs").unwrap_or("");
    let method = request.method().as_str();
    if rest.is_empty() && matches!(method, "GET" | "HEAD") {
        let query = request
            .uri()
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        return express_redirect(&format!("/api-docs/{query}"));
    }
    if rest.ends_with("/swagger-ui-init.js") {
        return (
            [("content-type", "application/javascript; charset=utf-8")],
            INIT_JS.as_str(),
        )
            .into_response();
    }
    let name = rest.trim_start_matches('/');
    if matches!(method, "GET" | "HEAD")
        && !name.is_empty()
        && !matches!(name, "page.html" | "init-start.js" | "init-end.js")
        && let Some(file) = Swagger::get(name)
    {
        let mime = mime_guess::from_path(name).first_or_octet_stream();
        let mut content_type = mime.to_string();
        if content_type.starts_with("text/") || content_type == "application/javascript" {
            content_type.push_str("; charset=utf-8");
        }
        return (
            [
                ("content-type", content_type),
                ("cache-control", "public, max-age=0".into()),
            ],
            file.data.into_owned(),
        )
            .into_response();
    }
    // Any other address under /api-docs gets the page itself
    let page = Swagger::get("page.html")
        .map(|f| f.data.into_owned())
        .unwrap_or_default();
    ([("content-type", "text/html; charset=utf-8")], page).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn javascript_orders_number_keys_first() {
        let v: Value = serde_json::from_str(r#"{"b":1,"200":2,"a":[1.5,2.0],"10":{}}"#).unwrap();
        let mut out = String::new();
        js_pretty(&v, 0, &mut out);
        assert_eq!(
            out,
            "{\n  \"10\": {},\n  \"200\": 2,\n  \"b\": 1,\n  \"a\": [\n    1.5,\n    2\n  ]\n}"
        );
    }

    #[test]
    fn unquoted_dates_become_iso_times() {
        assert_eq!(
            js_yaml_dates("  example: 2022-01-01\n"),
            "  example: '2022-01-01T00:00:00.000Z'\n"
        );
        assert_eq!(
            js_yaml_dates("    example: 2024-04-21T01:55:44.000Z\n"),
            "    example: '2024-04-21T01:55:44.000Z'\n"
        );
        assert_eq!(
            js_yaml_dates("  example: '2022-01-01'\n"),
            "  example: '2022-01-01'\n"
        );
    }
}
