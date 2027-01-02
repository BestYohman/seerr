//! Sign-in sessions, stored and signed exactly as Seerr's express-session does,
//! so a session from either version works in the other.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde_json::{Value, json};
use sha2::Sha256;

use crate::db::Db;

pub const COOKIE: &str = "connect.sid";
/// 30 days, as Seerr keeps them
pub const MAX_AGE_MS: i64 = 1000 * 60 * 60 * 24 * 30;

fn now_ms() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

fn signature(secret: &str, id: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length works");
    mac.update(id.as_bytes());
    STANDARD_NO_PAD.encode(mac.finalize().into_bytes())
}

/// The cookie's value, before it is encoded for the header: `s:<id>.<signature>`
pub fn sign(secret: &str, id: &str) -> String {
    format!("s:{id}.{}", signature(secret, id))
}

/// The session id from a cookie value, if its signature is right
pub fn unsign(secret: &str, value: &str) -> Option<String> {
    let value = urlencoding::decode(value).ok()?;
    let signed = value.strip_prefix("s:")?;
    let (id, sig) = signed.rsplit_once('.')?;
    let expected = signature(secret, id);
    // Compared in constant time
    let same = expected.len() == sig.len()
        && expected
            .bytes()
            .zip(sig.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    same.then(|| id.to_string())
}

/// The whole cookie header, as express-session writes it
pub fn set_cookie(secret: &str, id: &str, secure: bool, strict: bool) -> String {
    let expires = time::OffsetDateTime::now_utc() + time::Duration::milliseconds(MAX_AGE_MS);
    format!(
        "{COOKIE}={}; Path=/; Expires={}; HttpOnly{}; SameSite={}",
        urlencoding::encode(&sign(secret, id)),
        expires
            .format(&time::format_description::well_known::Rfc2822)
            .unwrap_or_default()
            .replace("+0000", "GMT"),
        if secure { "; Secure" } else { "" },
        if strict { "Strict" } else { "Lax" },
    )
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT; HttpOnly; SameSite=Lax")
}

fn session_json(user_id: i64, expires_ms: i64, secure: bool, strict: bool) -> Value {
    let expires = time::OffsetDateTime::from_unix_timestamp_nanos(expires_ms as i128 * 1_000_000)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    json!({
        "cookie": {
            "originalMaxAge": MAX_AGE_MS,
            "expires": crate::db::iso(&format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
                expires.year(), expires.month() as u8, expires.day(),
                expires.hour(), expires.minute(), expires.second(), expires.millisecond()
            )),
            "secure": secure,
            "httpOnly": true,
            "path": "/",
            "sameSite": if strict { "strict" } else { "lax" },
        },
        "userId": user_id,
    })
}

/// A new session for a user. Returns its id.
pub async fn create(db: &Db, user_id: i64, secure: bool, strict: bool) -> anyhow::Result<String> {
    let mut bytes = [0u8; 24];
    rand::rng().fill_bytes(&mut bytes);
    let id = URL_SAFE_NO_PAD.encode(bytes);
    let expires = now_ms() + MAX_AGE_MS;
    db.execute(
        r#"INSERT INTO "session" ("expiredAt", "id", "json") VALUES ($1, $2, $3)"#,
        &[
            json!(expires),
            json!(id),
            json!(session_json(user_id, expires, secure, strict).to_string()),
        ],
    )
    .await?;
    Ok(id)
}

/// The user a session belongs to, if it is still valid
pub async fn user_id(db: &Db, id: &str) -> Option<i64> {
    let json = db
        .value(
            r#"SELECT "json" FROM "session" WHERE "id" = $1 AND "expiredAt" > $2 AND "destroyedAt" IS NULL"#,
            &[json!(id), json!(now_ms())],
        )
        .await
        .ok()??;
    serde_json::from_str::<Value>(json.as_str()?).ok()?["userId"].as_i64()
}

/// Keeps a session going for another 30 days, as Seerr's rolling sessions do.
/// Written at most once an hour.
pub async fn touch(db: &Db, id: &str, user_id: i64, secure: bool, strict: bool) -> bool {
    let expires = now_ms() + MAX_AGE_MS;
    db.execute(
        r#"UPDATE "session" SET "expiredAt" = $1, "json" = $2 WHERE "id" = $3 AND "expiredAt" < $4"#,
        &[
            json!(expires),
            json!(session_json(user_id, expires, secure, strict).to_string()),
            json!(id),
            json!(expires - 60 * 60 * 1000),
        ],
    )
    .await
    .is_ok_and(|changed| changed > 0)
}

pub async fn destroy(db: &Db, id: &str) -> anyhow::Result<()> {
    db.execute(r#"DELETE FROM "session" WHERE "id" = $1"#, &[json!(id)])
        .await?;
    Ok(())
}

/// Ends every session of a user, for example when their password changes
pub async fn destroy_for_user(db: &Db, user_id: i64) -> anyhow::Result<()> {
    let sql = if db.is_postgres() {
        r#"DELETE FROM "session" WHERE ("json"::jsonb ->> 'userId') = $1::text"#
    } else {
        r#"DELETE FROM "session" WHERE json_extract("json", '$.userId') = $1"#
    };
    db.execute(sql, &[json!(user_id)]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_express_session() {
        // A cookie made by the original, with its secret
        let secret = "s3cr3t";
        let id = "1LSZGy4k0EhrfLDbME15fTVefuuDzZgx";
        let cookie = urlencoding::encode(&sign(secret, id)).into_owned();
        assert!(cookie.starts_with("s%3A1LSZGy4k0EhrfLDbME15fTVefuuDzZgx."));
        assert_eq!(unsign(secret, &cookie).as_deref(), Some(id));
        assert_eq!(unsign("other", &cookie), None);
        assert_eq!(unsign(secret, "s%3Aid.wrong"), None);
    }

    #[tokio::test]
    async fn sessions_last_until_destroyed() {
        let db = crate::db::memory().await;
        let id = create(&db, 7, false, false).await.unwrap();
        assert_eq!(user_id(&db, &id).await, Some(7));
        destroy(&db, &id).await.unwrap();
        assert_eq!(user_id(&db, &id).await, None);
    }
}
