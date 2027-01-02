//! Seerr's CSRF protection (@dr.pogodin/csurf with a cookie secret), used
//! when Settings > Network > CSRF Protection is on. Every request gets an
//! XSRF-TOKEN cookie; requests that change things must send it back.

use axum::http::request::Parts;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::auth::cookie;

fn hash(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(text.as_bytes()))
}

fn tokenize(secret: &str, salt: &str) -> String {
    format!("{salt}-{}", hash(&format!("{salt}-{secret}")))
}

fn random(n: usize) -> Vec<u8> {
    (0..n).map(|_| rand::random::<u8>()).collect()
}

pub fn new_secret() -> String {
    URL_SAFE_NO_PAD.encode(random(18))
}

pub fn new_token(secret: &str) -> String {
    let salt: String = URL_SAFE_NO_PAD
        .encode(random(6))
        .replace('-', "_")
        .chars()
        .take(8)
        .collect();
    tokenize(secret, &salt)
}

pub fn verify(secret: &str, token: &str) -> bool {
    if secret.is_empty() || token.is_empty() {
        return false;
    }
    let Some(index) = token.find('-') else {
        return false;
    };
    let expected = tokenize(secret, &token[..index]);
    expected.len() == token.len()
        && expected
            .bytes()
            .zip(token.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// What the check decided
pub struct Outcome {
    /// Set-Cookie lines to add to the answer
    pub cookies: Vec<String>,
    /// False when the request must be refused with 403 "invalid csrf token"
    pub allowed: bool,
    /// The token for pages to put in their forms
    pub token: Option<String>,
}

/// Runs csurf and then Seerr's XSRF-TOKEN cookie step
pub fn check(
    parts: &Parts,
    body: Option<&Value>,
    query: &serde_json::Map<String, Value>,
    secure: bool,
) -> Outcome {
    let secure_attr = if secure { "; Secure" } else { "" };
    let mut cookies = Vec::new();
    let secret = match cookie(&parts.headers, "_csrf")
        .map(|v| crate::gate::js::decode_uri_component(&v).unwrap_or(v))
        .filter(|v| !v.is_empty())
    {
        Some(s) => s,
        None => {
            let s = new_secret();
            cookies.push(format!(
                "_csrf={}; Path=/; HttpOnly{secure_attr}; SameSite=Strict",
                crate::gate::js::encode_uri_component(&s)
            ));
            s
        }
    };
    let method = parts.method.as_str();
    if !matches!(method, "GET" | "HEAD" | "OPTIONS") {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let truthy = |v: Option<&Value>| match v {
            Some(Value::String(s)) if !s.is_empty() => Some(Value::String(s.clone())),
            Some(Value::Null) | Some(Value::Bool(false)) | None => None,
            Some(Value::String(_)) => None,
            Some(Value::Number(n)) if n.as_f64() == Some(0.0) => None,
            Some(other) => Some(other.clone()),
        };
        let token = truthy(body.and_then(|b| b.get("_csrf")))
            .or_else(|| truthy(query.get("_csrf")))
            .or_else(|| {
                header("csrf-token")
                    .filter(|s| !s.is_empty())
                    .map(Value::String)
            })
            .or_else(|| {
                header("xsrf-token")
                    .filter(|s| !s.is_empty())
                    .map(Value::String)
            })
            .or_else(|| {
                header("x-csrf-token")
                    .filter(|s| !s.is_empty())
                    .map(Value::String)
            })
            .or_else(|| {
                header("x-xsrf-token")
                    .filter(|s| !s.is_empty())
                    .map(Value::String)
            });
        let ok = matches!(&token, Some(Value::String(t)) if verify(&secret, t));
        if !ok {
            return Outcome {
                cookies,
                allowed: false,
                token: None,
            };
        }
    }
    let token = new_token(&secret);
    cookies.push(format!(
        "XSRF-TOKEN={}; Path=/{secure_attr}; SameSite=Strict",
        crate::gate::js::encode_uri_component(&token)
    ));
    Outcome {
        cookies,
        allowed: true,
        token: Some(token),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_check_out() {
        let secret = new_secret();
        assert_eq!(secret.len(), 24);
        let token = new_token(&secret);
        assert!(verify(&secret, &token));
        assert!(!verify(&secret, "nope"));
        assert!(!verify(&new_secret(), &token));
        // Made with Node's crypto: salt "abcdefgh", secret "s3cret"
        assert_eq!(
            tokenize("s3cret", "abcdefgh")
                .split('-')
                .nth(1)
                .unwrap()
                .len(),
            43
        );
    }
}
