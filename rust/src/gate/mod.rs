//! What Seerr's Express app does to every request before a route sees it, in
//! the same order: read the body (express.json and express.urlencoded), check
//! the CSRF token when that protection is on, and check /api/v1 requests
//! against the API description (express-openapi-validator).

pub mod csrf;
pub mod js;
pub mod jsonerr;
pub mod openapi;

use std::io::Read;

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use crate::error::ApiError;
use crate::state::AppRef;
use openapi::{BASE, Checker, SPEC};

/// The body as Express's parsers left it: None when no parser read one
#[derive(Clone, Debug)]
pub struct ParsedBody(pub Option<Value>);

/// The CSRF token made for this request, for pages that post forms
#[derive(Clone, Debug)]
pub struct CsrfToken(pub String);

/// body-parser's default limit, 100kb
const LIMIT: usize = 100 * 1024;

fn message(status: StatusCode, text: &str) -> Response {
    (status, axum::Json(json!({ "message": text }))).into_response()
}

fn media_type(parts: &Parts) -> Option<(String, Map<String, Value>)> {
    let raw = parts.headers.get(CONTENT_TYPE)?.to_str().ok()?;
    let mut pieces = raw.split(';');
    let mime = pieces.next()?.trim().to_lowercase();
    let mut params = Map::new();
    for p in pieces {
        if let Some((k, v)) = p.split_once('=') {
            let key = k.trim().to_lowercase();
            let mut value = v.trim().trim_matches('"').to_string();
            if key == "charset" {
                value = value.to_lowercase();
            }
            params.insert(key, Value::String(value));
        }
    }
    Some((mime, params))
}

fn has_body(parts: &Parts, body: &Body) -> bool {
    use axum::body::HttpBody;
    body.size_hint().lower() > 0
        || parts.headers.contains_key("transfer-encoding")
        || parts
            .headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| !js::to_number(v).is_nan())
}

fn inflate(parts: &Parts, bytes: Bytes) -> Result<Bytes, Response> {
    let encoding = parts
        .headers
        .get("content-encoding")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("identity")
        .to_lowercase();
    let mut out = Vec::new();
    let result = match encoding.as_str() {
        "identity" => return Ok(bytes),
        "gzip" => flate2::read::GzDecoder::new(&bytes[..])
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut out),
        "deflate" => flate2::read::ZlibDecoder::new(&bytes[..])
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut out),
        "br" => brotli::Decompressor::new(&bytes[..], 4096)
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut out),
        other => {
            return Err(message(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                &format!("unsupported content encoding \"{other}\""),
            ));
        }
    };
    match result {
        Ok(_) if out.len() > LIMIT => Err(message(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request entity too large",
        )),
        Ok(_) => Ok(Bytes::from(out)),
        // zlib's own words, as Node reports them
        Err(_) if encoding == "br" => Err(message(StatusCode::BAD_REQUEST, "Decompression failed")),
        Err(_) => {
            let header_ok = match encoding.as_str() {
                "gzip" => bytes.starts_with(&[0x1f, 0x8b]),
                _ => {
                    bytes.len() >= 2
                        && (bytes[0] & 0x0f) == 8
                        && (u16::from(bytes[0]) << 8 | u16::from(bytes[1])) % 31 == 0
                }
            };
            let text = if header_ok {
                "unexpected end of file"
            } else {
                "incorrect header check"
            };
            Err(message(StatusCode::BAD_REQUEST, text))
        }
    }
}

/// express.json() and express.urlencoded({ extended: true })
async fn read_body(parts: &Parts, body: Body) -> Result<(Body, Option<Value>), Response> {
    if !has_body(parts, &body) {
        return Ok((body, None));
    }
    let kind = media_type(parts);
    let json = kind.as_ref().is_some_and(|(m, _)| m == "application/json");
    let form = kind
        .as_ref()
        .is_some_and(|(m, _)| m == "application/x-www-form-urlencoded");
    let declared = parts
        .headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<usize>().ok());
    if (json || form) && declared.is_some_and(|n| n > LIMIT) {
        return Err(message(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request entity too large",
        ));
    }
    let bytes = match axum::body::to_bytes(
        body,
        if json || form {
            LIMIT
        } else {
            64 * 1024 * 1024
        },
    )
    .await
    {
        Ok(b) => b,
        Err(_) if json || form => {
            return Err(message(
                StatusCode::PAYLOAD_TOO_LARGE,
                "request entity too large",
            ));
        }
        Err(_) => {
            return Err(message(
                StatusCode::PAYLOAD_TOO_LARGE,
                "request entity too large",
            ));
        }
    };
    if !json && !form {
        return Ok((Body::from(bytes), None));
    }
    let charset = kind
        .as_ref()
        .and_then(|(_, p)| p.get("charset"))
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    if json {
        let cs = charset.clone().unwrap_or_else(|| "utf-8".into());
        if !cs.starts_with("utf-")
            || !matches!(cs.as_str(), "utf-8" | "utf-16le" | "utf-16be" | "utf-16")
        {
            return Err(message(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                &format!("unsupported charset \"{}\"", cs.to_uppercase()),
            ));
        }
    } else if let Some(cs) = &charset
        && cs != "utf-8"
        && cs != "iso-8859-1"
    {
        return Err(message(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            &format!("unsupported charset \"{}\"", cs.to_uppercase()),
        ));
    }
    let inflated = inflate(parts, bytes.clone())?;
    let text = match charset.as_deref() {
        Some("utf-16le") | Some("utf-16") => {
            let units: Vec<u16> = inflated
                .chunks(2)
                .map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        Some("utf-16be") => {
            let units: Vec<u16> = inflated
                .chunks(2)
                .map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)]))
                .collect();
            String::from_utf16_lossy(&units)
        }
        Some("iso-8859-1") => inflated.iter().map(|b| *b as char).collect(),
        _ => String::from_utf8_lossy(&inflated).into_owned(),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_string();
    if json {
        if text.is_empty() {
            return Ok((Body::from(bytes), Some(Value::Object(Map::new()))));
        }
        if let Some(problem) = jsonerr::strict_body_error(&text) {
            return Err(message(StatusCode::BAD_REQUEST, &problem));
        }
        let value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok((Body::from(bytes), Some(value)))
    } else {
        if text.split('&').filter(|p| !p.is_empty()).count() > 1000 {
            return Err(message(
                StatusCode::PAYLOAD_TOO_LARGE,
                "too many parameters",
            ));
        }
        Ok((Body::from(bytes), Some(Value::Object(js::parse_qs(&text)))))
    }
}

fn raw_query(uri: &Uri) -> &str {
    uri.query().unwrap_or("")
}

/// Runs before routing: every request passes through here first
pub async fn gate(State(app): State<AppRef>, request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let (body, mut parsed) = match read_body(&parts, body).await {
        Ok(v) => v,
        Err(r) => return r,
    };

    let mut cookies = Vec::new();
    // A page asking the API from inside the program has passed the check already
    let internal = parts.extensions.get::<crate::pages::Internal>().is_some();
    if crate::state::csrf_protection(&app) && !internal {
        let query = js::parse_query(raw_query(&parts.uri));
        let outcome = csrf::check(&parts, parsed.as_ref(), &query, crate::state::production());
        cookies = outcome.cookies;
        if !outcome.allowed {
            let mut r = message(StatusCode::FORBIDDEN, "invalid csrf token");
            add_cookies(&mut r, &cookies);
            return r;
        }
        if let Some(t) = outcome.token {
            parts.extensions.insert(CsrfToken(t));
        }
    }

    let path = parts.uri.path().to_string();
    // The validator looks after everything under "/api/v1/" (not "/api/v1" itself)
    if path.starts_with(&format!("{BASE}/")) {
        match check_api(&parts, &path, parsed.take()) {
            Ok((uri, body)) => {
                parsed = body;
                if let Ok(u) = uri.parse::<Uri>() {
                    parts.uri = u;
                }
            }
            Err(e) => {
                let mut r = e.into_response();
                add_cookies(&mut r, &cookies);
                return r;
            }
        }
    }

    parts.extensions.insert(ParsedBody(parsed));
    // Seerr's clearCookies: image answers carry no cookies, so they can be cached
    let images = path.starts_with("/imageproxy");
    let mut response = next.run(Request::from_parts(parts, body)).await;
    if images {
        response.headers_mut().remove(SET_COOKIE);
    } else {
        add_cookies(&mut response, &cookies);
    }
    response
}

fn add_cookies(response: &mut Response, cookies: &[String]) {
    for c in cookies {
        if let Ok(v) = HeaderValue::from_str(c) {
            response.headers_mut().append(SET_COOKIE, v);
        }
    }
}

fn bad_request(path: &str, msg: &str) -> ApiError {
    ApiError::Body(
        StatusCode::BAD_REQUEST,
        json!({ "message": msg, "errors": [{ "path": path, "message": msg }] }),
    )
}

/// express-openapi-validator's checks, in its order. Gives back the address
/// to route (parameters and query as the validator left them) and the body.
fn check_api(
    parts: &Parts,
    path: &str,
    body: Option<Value>,
) -> Result<(String, Option<Value>), ApiError> {
    let spec = &*SPEC;
    let (route, raw_params) = match spec.find(path) {
        Ok(Some(found)) => found,
        Ok(None) => return Err(ApiError::no_such_path(path)),
        Err(()) => return Err(bad_request(path, "malformed uri'")),
    };
    let method = parts.method.as_str();
    let Some(op) = spec.operation(route, method) else {
        return Err(ApiError::wrong_method(method, path));
    };

    // Security: a session cookie or an API key, unless the operation needs none
    let security = op.get("security").unwrap_or(&spec.doc["security"]);
    if security.as_array().is_some_and(|l| !l.is_empty()) {
        let has_cookie =
            crate::auth::cookie(&parts.headers, "connect.sid").is_some_and(|v| !v.is_empty());
        let has_key = parts
            .headers
            .get("x-api-key")
            .is_some_and(|v| !v.is_empty());
        let passes = security.as_array().unwrap().iter().any(|req| {
            req.as_object().is_some_and(|schemes| {
                schemes.keys().all(|k| match k.as_str() {
                    "cookieAuth" => has_cookie,
                    "apiKey" => has_key,
                    _ => false,
                })
            })
        });
        if !passes {
            let open_api_route = format!("{BASE}{}", route.template);
            let first = security.as_array().unwrap()[0]
                .as_object()
                .and_then(|o| o.keys().next().cloned());
            let msg = match first.as_deref() {
                Some("apiKey") => "'X-Api-Key' header required".to_string(),
                _ => "cookie 'connect.sid' required".to_string(),
            };
            return Err(ApiError::Body(
                StatusCode::UNAUTHORIZED,
                json!({ "message": msg, "errors": [{ "path": open_api_route, "message": msg }] }),
            ));
        }
    }

    // The body's schema for this content type, or 415
    let body_schema = match op
        .get("requestBody")
        .and_then(|b| b.get("content"))
        .and_then(Value::as_object)
    {
        None => Value::Object(Map::new()),
        Some(content) => {
            let kind = media_type(parts);
            let normalized = kind.as_ref().map(|(m, p)| {
                let mut keys: Vec<&String> = p.keys().filter(|k| *k != "boundary").collect();
                keys.sort();
                let mut s = m.clone();
                for k in keys {
                    s.push_str(&format!("; {k}={}", p[k].as_str().unwrap_or("")));
                }
                s
            });
            let found = kind.as_ref().and_then(|(m, p)| {
                content.iter().find_map(|(t, v)| {
                    let t = t.to_lowercase();
                    let plain = t.split(';').next().unwrap_or("").trim().to_string();
                    let exact = Some(&t) == normalized.as_ref();
                    let equivalent =
                        plain == *m && (p.is_empty() || p.get("charset").is_some() || exact);
                    let wildcard =
                        t == "*/*" || (t.ends_with("/*") && m.starts_with(&t[..t.len() - 1]));
                    (exact || equivalent || wildcard).then_some(v)
                })
            });
            match found {
                Some(v) => spec.resolve(&v["schema"]).clone(),
                None => {
                    let required_false = op["requestBody"]["required"] == Value::Bool(false);
                    if kind.is_none() && required_false {
                        Value::Object(Map::new())
                    } else {
                        let msg = format!(
                            "unsupported media type {}",
                            normalized.as_deref().unwrap_or("undefined")
                        );
                        return Err(ApiError::Body(
                            StatusCode::UNSUPPORTED_MEDIA_TYPE,
                            json!({ "message": msg, "errors": [{ "path": route.express, "message": msg }] }),
                        ));
                    }
                }
            }
        }
    };

    let schemas = openapi::parameter_schemas(spec, op);
    let query_schema = schemas["query"].clone();
    let raw = raw_query(&parts.uri).to_string();

    // Query values may not hold reserved characters unencoded
    let mut undecoded: Vec<(String, Option<String>)> = Vec::new();
    if !raw.is_empty() {
        for p in raw.replacen('?', "", 1).split('&') {
            let mut it = p.split('=');
            undecoded.push((
                it.next().unwrap_or("").to_string(),
                it.next().map(str::to_string),
            ));
        }
    }
    for p in op["parameters"].as_array().into_iter().flatten() {
        let p = spec.resolve(p);
        if p["in"] != "query" || p["allowReserved"] == Value::Bool(true) {
            continue;
        }
        let name = p["name"].as_str().unwrap_or("");
        let explode = p.get("explode").and_then(Value::as_bool).unwrap_or(true);
        for (k, v) in &undecoded {
            if k != name {
                continue;
            }
            let Some(v) = v else { continue };
            let pieces: Vec<&str> = if explode {
                vec![v.as_str()]
            } else {
                v.split(',').collect()
            };
            if pieces
                .iter()
                .any(|sv| sv.chars().any(|c| ":/?#[]@!$&'()*+,;=".contains(c)))
            {
                return Err(bad_request(
                    &format!("/query/{name}"),
                    &format!(
                        "Parameter '{name}' must be url encoded. Its value may not contain reserved characters."
                    ),
                ));
            }
        }
    }

    // Express's query, with bracket names turned into lists and objects
    let mut query = Map::new();
    for (k, v) in js::parse_query(&raw) {
        if k.contains('[') {
            let base = k.split('[').next().unwrap_or("").to_string();
            let joined = js::string_of(&v);
            let parsed = js::parse_qs(&format!("{k}={}", js::encode_uri_component(&joined)));
            if let Some(value) = parsed.get(&base) {
                match (query.get_mut(&base), value) {
                    (Some(Value::Object(existing)), Value::Object(new)) => {
                        existing.extend(new.clone());
                    }
                    _ => {
                        query.insert(base, value.clone());
                    }
                }
            }
        } else {
            query.insert(k, v);
        }
    }

    // Unknown and empty query parameters
    let known: Vec<String> = query_schema["properties"]
        .as_object()
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default();
    let open_query = query_schema["properties"].as_object().is_some_and(|p| {
        p.values().any(|s| {
            s["type"] == "object"
                && s.get("additionalProperties")
                    .is_some_and(|a| a != &Value::Bool(false) && !a.is_null())
        })
    });
    if !open_query {
        for (k, v) in &query {
            if !known.contains(k) {
                return Err(bad_request(
                    &format!("/query/{k}"),
                    &format!("Unknown query parameter '{k}'"),
                ));
            }
            if v == &Value::String(String::new()) {
                return Err(bad_request(
                    &format!("/query/{k}"),
                    &format!("Empty value found for query parameter '{k}'"),
                ));
            }
        }
    }

    // Ajv: parameters (turned into their types), then the body
    let mut params = Map::new();
    for (k, v) in &raw_params {
        params.insert(k.clone(), Value::String(v.clone()));
    }
    let mut general = json!({
        "query": Value::Object(query),
        "headers": {},
        "params": Value::Object(params),
    });
    let general_schema = json!({
        "required": ["query", "headers", "params"],
        "properties": {
            "query": schemas["query"],
            "headers": {},
            "params": schemas["params"],
            "cookies": schemas["cookies"],
            "body": {},
        }
    });
    let mut first = Checker::new(spec, true);
    first.check(&general_schema, &mut general, "", false);

    let mut body_data = Map::new();
    if let Some(b) = &body {
        body_data.insert("body".into(), b.clone());
    }
    let mut body_data = Value::Object(body_data);
    let mut body_root = json!({ "properties": { "query": {}, "headers": {}, "params": {}, "cookies": {}, "body": body_schema } });
    if body_schema.get("required").is_some_and(|r| {
        r.as_array().is_some_and(|l| !l.is_empty()) || r.is_boolean() && r == &Value::Bool(true)
    }) {
        body_root["required"] = json!(["body"]);
    }
    let mut second = Checker::new(spec, false);
    second.check(&body_root, &mut body_data, "", false);

    let issues: Vec<openapi::Issue> = first.issues.into_iter().chain(second.issues).collect();
    if !issues.is_empty() {
        let errors: Vec<Value> = issues
            .iter()
            .map(|i| json!({ "path": i.path, "message": i.message, "errorCode": format!("{}.openapi.validation", i.keyword) }))
            .collect();
        return Err(ApiError::Body(
            StatusCode::BAD_REQUEST,
            json!({ "message": openapi::issues_text(&issues), "errors": errors }),
        ));
    }

    // The address as the routes will see it: the description's own spelling,
    // parameters and query as the validator left them
    let params = general["params"].as_object().cloned().unwrap_or_default();
    let mut new_path = String::from(BASE);
    for part in route.template.split('/').skip(1) {
        new_path.push('/');
        match part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
            Some(name) => {
                new_path.push_str(&js::encode_uri_component(&js::string_of(&params[name])))
            }
            None => new_path.push_str(part),
        }
    }
    let mut pairs = Vec::new();
    if let Some(q) = general["query"].as_object() {
        for (k, v) in q {
            let values = match v {
                Value::Array(list) => list.clone(),
                other => vec![other.clone()],
            };
            for item in values {
                pairs.push(format!(
                    "{}={}",
                    js::encode_uri_component(k),
                    js::encode_uri_component(&js::string_of(&item))
                ));
            }
        }
    }
    let uri = if pairs.is_empty() {
        new_path
    } else {
        format!("{new_path}?{}", pairs.join("&"))
    };
    let body = body_data.get("body").cloned();
    Ok((uri, body))
}
