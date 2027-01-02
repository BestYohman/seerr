//! Web Push: notifications to browsers that allowed them (RFC 8291 encryption
//! and VAPID, as the web-push package Seerr uses).

use crate::http::SendNode;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use serde_json::{Map, Value, json};
use sha2::Sha256;

use super::agents::{all_users, locale, msg, msg_with, user_wants};
use super::{Kind, Payload, should_send_admin};
use crate::entity::push_subscription::PushSubscription;
use crate::entity::{count, delete, find_where};
use crate::state::AppRef;
use crate::user::User;

/// How long a push service keeps a message for an offline browser (web-push's default)
const TTL: &str = "2419200";

fn b64(text: &str) -> anyhow::Result<Vec<u8>> {
    let clean = text
        .trim()
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_");
    Ok(URL_SAFE_NO_PAD.decode(clean)?)
}

/// Encrypts a message for one browser (aes128gcm)
pub fn encrypt(plain: &[u8], p256dh: &str, auth: &str) -> anyhow::Result<Vec<u8>> {
    let ua_public_bytes = b64(p256dh)?;
    let auth_secret = b64(auth)?;
    let ua_public = PublicKey::from_sec1_bytes(&ua_public_bytes)?;
    let as_secret = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
    let as_public = as_secret.public_key().to_encoded_point(false);
    let shared = p256::ecdh::diffie_hellman(as_secret.to_nonzero_scalar(), ua_public.as_affine());

    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&ua_public_bytes);
    key_info.extend_from_slice(as_public.as_bytes());
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&auth_secret), shared.raw_secret_bytes().as_slice())
        .expand(&key_info, &mut ikm)
        .map_err(|_| anyhow::anyhow!("key derivation failed"))?;

    let mut salt = [0u8; 16];
    {
        use rand::RngCore;
        rand::rng().fill_bytes(&mut salt);
    }
    let prk = Hkdf::<Sha256>::new(Some(&salt), &ikm);
    let mut cek = [0u8; 16];
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|_| anyhow::anyhow!("key derivation failed"))?;
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|_| anyhow::anyhow!("key derivation failed"))?;

    let mut padded = plain.to_vec();
    padded.push(2);
    let cipher = Aes128Gcm::new_from_slice(&cek)?;
    let sealed = cipher
        .encrypt(Nonce::from_slice(&nonce), padded.as_slice())
        .map_err(|_| anyhow::anyhow!("encryption failed"))?;

    let mut out = Vec::with_capacity(86 + sealed.len());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&4096u32.to_be_bytes());
    out.push(as_public.as_bytes().len() as u8);
    out.extend_from_slice(as_public.as_bytes());
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// The VAPID Authorization header for a push service
pub fn vapid_header(
    endpoint: &str,
    subject: &str,
    public: &str,
    private: &str,
) -> anyhow::Result<String> {
    let url = reqwest::Url::parse(endpoint)?;
    let audience = url.origin().ascii_serialization();
    let exp = time::OffsetDateTime::now_utc().unix_timestamp() + 12 * 3600;
    let header = URL_SAFE_NO_PAD.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
    let claims = URL_SAFE_NO_PAD.encode(serde_json::to_vec(
        &json!({ "aud": audience, "exp": exp, "sub": subject }),
    )?);
    let signing_input = format!("{header}.{claims}");
    let key = SigningKey::from_slice(&b64(private)?)?;
    let signature: Signature = key.sign(signing_input.as_bytes());
    let token = format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    );
    Ok(format!("vapid t={token}, k={public}"))
}

fn issue_type_lower(t: i64) -> &'static str {
    match t {
        1 => "video",
        2 => "audio",
        3 => "subtitle",
        _ => "other",
    }
}

pub fn payload_for(app: &AppRef, kind: Kind, p: &Payload, lang: &str) -> Value {
    let embed = app
        .settings
        .bool("/notifications/agents/webpush/embedPoster");
    let media_type = p.media.as_ref().map(|m| {
        if p.is_book() {
            msg(lang, "audiobook")
        } else if m.media_type == "movie" {
            msg(lang, "movie")
        } else {
            msg(lang, "series")
        }
    });
    let quality = if p.request.as_ref().is_some_and(|r| r.is4k) {
        "4K "
    } else {
        ""
    };
    let issue_type = p.issue.as_ref().map(|i| {
        if i.issue_type != 4 {
            msg_with(
                lang,
                "notifications.common.issueTypeName",
                &[("type", issue_type_lower(i.issue_type).into())],
            )
        } else {
            msg(lang, "issue")
        }
    });
    let name = |u: Option<&User>| u.map(User::display_name).unwrap_or_default();
    let requester = name(p.request.as_ref().and_then(|r| r.requested_by.as_ref()));
    let key = |k: &str| format!("notifications.agents.webpush.{k}");
    let media_args = |k: &str, user: Option<String>| {
        let mut args: Vec<(&str, crate::i18n::Value)> = vec![
            ("quality", quality.into()),
            ("mediaType", media_type.clone().unwrap_or_default().into()),
        ];
        if let Some(u) = user {
            args.push(("userName", u.into()));
        }
        msg_with(lang, &key(k), &args)
    };
    let issue_args = |k: &str, user: String| {
        msg_with(
            lang,
            &key(k),
            &[
                ("issueType", issue_type.clone().unwrap_or_default().into()),
                ("userName", user.into()),
            ],
        )
    };
    let message = match kind {
        Kind::TestNotification => p.message.clone(),
        Kind::MediaAutoRequested => Some(media_args("autoRequested", None)),
        Kind::MediaApproved => Some(media_args("approved", None)),
        Kind::MediaAutoApproved => Some(media_args("autoApproved", Some(requester.clone()))),
        Kind::MediaAvailable => Some(media_args("available", None)),
        Kind::MediaDeclined => Some(media_args("declined", None)),
        Kind::MediaFailed => Some(media_args("failed", None)),
        Kind::MediaPending => Some(media_args("pending", Some(requester.clone()))),
        Kind::IssueCreated => Some(issue_args(
            "issueCreated",
            name(p.issue.as_ref().and_then(|i| i.created_by.as_ref())),
        )),
        Kind::IssueComment => Some(issue_args(
            "issueComment",
            name(p.comment.as_ref().and_then(|c| c.user.as_ref())),
        )),
        Kind::IssueResolved => Some(issue_args(
            "issueResolved",
            name(p.issue.as_ref().and_then(|i| i.modified_by.as_ref())),
        )),
        Kind::IssueReopened => Some(issue_args(
            "issueReopened",
            name(p.issue.as_ref().and_then(|i| i.modified_by.as_ref())),
        )),
        Kind::None => return json!({ "notificationType": kind.name(), "subject": "Unknown" }),
    };
    let action_url = match (&p.issue, &p.media) {
        (Some(i), _) => Some(format!("/issues/{}", i.id)),
        (None, Some(m)) => Some(format!("/{}/{}", m.media_type, m.tmdb_id)),
        _ => None,
    };
    let mut out = Map::new();
    out.insert("notificationType".into(), json!(kind.name()));
    out.insert("subject".into(), json!(p.subject));
    if let Some(m) = message {
        out.insert("message".into(), json!(m));
    }
    if embed && let Some(image) = &p.image {
        out.insert("image".into(), json!(image));
    }
    if !p.is_book()
        && let Some(r) = &p.request
    {
        out.insert("requestId".into(), json!(r.id));
    }
    if let Some(url) = action_url {
        out.insert("actionUrl".into(), json!(url));
        out.insert(
            "actionUrlTitle".into(),
            json!(msg_with(
                lang,
                &key(if p.issue.is_some() {
                    "viewIssue"
                } else {
                    "viewMedia"
                }),
                &[]
            )),
        );
    }
    if let Some(n) = p.pending_requests_count {
        out.insert("pendingRequestsCount".into(), json!(n));
    }
    Value::Object(out)
}

/// Sends to one browser; forgets it when the push service says it is gone
async fn push(app: &AppRef, sub: &PushSubscription, body: &Value, subject: &str) -> bool {
    let public = app.settings.str("/vapidPublic");
    let private = app.settings.str("/vapidPrivate");
    let result = async {
        let data = encrypt(&serde_json::to_vec(body)?, &sub.p256dh, &sub.auth)?;
        let auth = vapid_header(&sub.endpoint, subject, &public, &private)?;
        let r = app
            .http
            .post(&sub.endpoint)
            .header("Authorization", auth)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", TTL)
            .body(data)
            .send_node()
            .await?;
        anyhow::Ok(r.status().as_u16())
    }
    .await;
    match result {
        Ok(status) if (200..300).contains(&status) => true,
        Ok(status) => {
            if status == 404 || status == 410 {
                tracing::debug!(
                    label = "Notifications",
                    "Removing expired web push subscription {}",
                    sub.id
                );
                let _ = delete::<PushSubscription>(&app.db, sub.id).await;
            } else {
                tracing::error!(
                    label = "Notifications",
                    "Error sending web push notification: the push service answered {status}"
                );
            }
            false
        }
        Err(e) => {
            tracing::error!(
                label = "Notifications",
                "Error sending web push notification: {e}"
            );
            false
        }
    }
}

pub async fn agent(app: &AppRef, kind: Kind, p: &Payload) -> bool {
    let mut subs: Vec<(PushSubscription, String)> = Vec::new();
    if let Some(user) = &p.notify_user
        && user_wants(user, "webpush", kind).unwrap_or(true)
    {
        let lang = locale(app, user.settings.as_ref().map(|s| s.locale.as_str()));
        for s in find_where::<PushSubscription>(&app.db, r#""userId" = $1"#, &[json!(user.id)])
            .await
            .unwrap_or_default()
        {
            subs.push((s, lang.clone()));
        }
    }
    if p.notify_admin {
        for user in all_users(app).await {
            if user_wants(&user, "webpush", kind).unwrap_or(true)
                && should_send_admin(kind, &user, p)
            {
                let lang = locale(app, user.settings.as_ref().map(|s| s.locale.as_str()));
                for s in
                    find_where::<PushSubscription>(&app.db, r#""userId" = $1"#, &[json!(user.id)])
                        .await
                        .unwrap_or_default()
                {
                    subs.push((s, lang.clone()));
                }
            }
        }
    }
    let Ok(Some(main)) = User::find(&app.db, 1).await else {
        return true;
    };
    if subs.is_empty() {
        return true;
    }
    let mut payload = p.clone();
    if kind == Kind::MediaPending {
        payload.pending_requests_count = Some(
            count(
                &app.db,
                r#"SELECT COUNT(*) FROM "media_request" WHERE "status" = 1"#,
                &[],
            )
            .await
            .unwrap_or(0),
        );
    }
    let subject = format!("mailto:{}", main.email);
    let sends = subs.iter().map(|(sub, lang)| {
        let body = payload_for(app, kind, &payload, lang);
        let subject = subject.clone();
        async move { push(app, sub, &body, &subject).await }
    });
    futures::future::join_all(sends).await;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypts_for_a_browser_and_signs() {
        let browser = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let public =
            URL_SAFE_NO_PAD.encode(browser.public_key().to_encoded_point(false).as_bytes());
        let auth = URL_SAFE_NO_PAD.encode([7u8; 16]);
        let sealed = encrypt(b"hello", &public, &auth).unwrap();
        // salt, record size, key length, key, then 5 bytes + delimiter + 16-byte tag
        assert_eq!(sealed.len(), 16 + 4 + 1 + 65 + 6 + 16);
        assert_eq!(sealed[20], 65);

        let vapid = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let header = vapid_header(
            "https://push.example.com/abc",
            "mailto:a@b.c",
            "PUBLIC",
            &URL_SAFE_NO_PAD.encode(vapid.to_bytes()),
        )
        .unwrap();
        assert!(header.starts_with("vapid t=ey"));
        assert!(header.ends_with(", k=PUBLIC"));
    }
}

#[cfg(test)]
mod reference {
    use super::*;

    /// Writes an encrypted message and the browser's keys for checking with
    /// the http_ece package Seerr's web-push uses (set WEBPUSH_TEST_FILE)
    #[test]
    fn writes_a_sample_for_http_ece() {
        let Ok(file) = std::env::var("WEBPUSH_TEST_FILE") else {
            return;
        };
        let browser = SecretKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let public =
            URL_SAFE_NO_PAD.encode(browser.public_key().to_encoded_point(false).as_bytes());
        let auth = URL_SAFE_NO_PAD.encode([9u8; 16]);
        let sealed = encrypt(br#"{"subject":"Dune"}"#, &public, &auth).unwrap();
        let out = json!({
            "private": URL_SAFE_NO_PAD.encode(browser.to_bytes()),
            "public": public,
            "auth": auth,
            "body": URL_SAFE_NO_PAD.encode(&sealed),
        });
        std::fs::write(file, out.to_string()).unwrap();
    }
}
