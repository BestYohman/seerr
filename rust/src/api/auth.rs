use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderValue;
use axum::http::header::SET_COOKIE;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::Body;
use crate::auth::Viewer;
use crate::error::{ApiError, ApiResult};
use crate::servers::jellyfin::Jellyfin;
use crate::session;
use crate::settings::MediaServerType;
use crate::signin::{self, JellyfinSignIn};
use crate::state::AppRef;
use crate::user::User;

/// Signs the user in and answers with them, as Seerr's filter() shows them
pub async fn respond_signed_in(
    app: &AppRef,
    viewer: &Viewer,
    user: &User,
    body: Value,
) -> ApiResult {
    let strict = crate::state::csrf_protection(app);
    let id = session::create(&app.db, user.id, viewer.secure, strict).await?;
    let cookie = session::set_cookie(
        &app.settings.str("/sessionSecret"),
        &id,
        viewer.secure,
        strict,
    );
    let mut response = Json(body).into_response();
    response.headers_mut().insert(
        SET_COOKIE,
        HeaderValue::from_str(&cookie).map_err(anyhow::Error::from)?,
    );
    Ok(response)
}

pub async fn me(State(app): State<AppRef>, viewer: Viewer) -> ApiResult<Json<Value>> {
    let user = viewer.signed_in("/api/v1/auth/me")?;
    let email_required = app
        .settings
        .bool("/notifications/agents/email/options/userEmailRequired");
    if email_required && !crate::user::looks_like_email(&user.email) {
        tracing::warn!("User {} has no valid email address", user.display_name());
    }
    Ok(Json(user.me(email_required)))
}

pub async fn local(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult {
    let Some(email) = body.str("email") else {
        return Err(ApiError::required("body", "email"));
    };
    let Some(password) = body.str("password") else {
        return Err(ApiError::required("body", "password"));
    };
    let user = signin::local(&app, &email, &password, &viewer.ip)
        .await
        .map_err(|e| e.api())?;
    // Seerr selects only a few columns here, so the answer is short
    let reply = json!({
        "permissions": 0,
        "warnings": [],
        "id": user.id,
        "requestCount": 0,
        "displayName": user.email,
    });
    respond_signed_in(&app, &viewer, &user, reply).await
}

pub async fn jellyfin(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult {
    if body.str("username").is_none() {
        return Err(ApiError::required("body", "username"));
    }
    let request: JellyfinSignIn = serde_json::from_value(body.0).unwrap_or_default();
    let user = signin::jellyfin(&app, request, &viewer.ip)
        .await
        .map_err(|e| e.api())?;
    respond_signed_in(&app, &viewer, &user, user.filtered()).await
}

pub async fn plex(State(app): State<AppRef>, viewer: Viewer, body: Body) -> ApiResult {
    let token = body.str("authToken").unwrap_or_default();
    let user = signin::plex(&app, &token, &viewer.ip)
        .await
        .map_err(|e| e.api())?;
    respond_signed_in(&app, &viewer, &user, user.filtered()).await
}

fn quick_connect_client(app: &AppRef) -> Result<Jellyfin, ApiError> {
    if app.settings.media_server() != MediaServerType::Jellyfin {
        return Err(ApiError::message(
            403,
            "Quick Connect is only supported by Jellyfin.",
        ));
    }
    Ok(Jellyfin::new(
        &app.http,
        &app.settings.jellyfin_host(),
        None,
        None,
        MediaServerType::Jellyfin,
    ))
}

fn valid_secret(secret: &str) -> bool {
    (8..=128).contains(&secret.len())
}

pub async fn quick_connect_initiate(State(app): State<AppRef>) -> ApiResult<Json<Value>> {
    let client = quick_connect_client(&app)?;
    let response = client
        .quick_connect_initiate()
        .await
        .map_err(|_| ApiError::message(500, "Failed to initiate quick connect."))?;
    Ok(Json(
        json!({ "code": response["Code"], "secret": response["Secret"] }),
    ))
}

#[derive(Deserialize)]
pub struct SecretQuery {
    secret: Option<String>,
}

pub async fn quick_connect_check(
    State(app): State<AppRef>,
    Query(q): Query<SecretQuery>,
) -> ApiResult<Json<Value>> {
    let client = quick_connect_client(&app)?;
    let secret = q
        .secret
        .filter(|s| valid_secret(s))
        .ok_or(ApiError::message(400, "Invalid secret format"))?;
    let response = client
        .quick_connect_check(&secret)
        .await
        .map_err(|e| ApiError::message(e.status(), "Failed to check Quick Connect status"))?;
    Ok(Json(json!({ "authenticated": response["Authenticated"] })))
}

pub async fn quick_connect_authenticate(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult {
    let secret = body
        .str("secret")
        .filter(|s| valid_secret(s))
        .ok_or(ApiError::message(400, "Secret required"))?;
    let user = signin::quick_connect(&app, &secret, &viewer.ip)
        .await
        .map_err(|e| e.api())?;
    respond_signed_in(&app, &viewer, &user, user.filtered()).await
}

/// Ends the session and, for Jellyfin and Emby, forgets the device
pub async fn end_session(app: &AppRef, viewer: &Viewer) {
    let Some(id) = &viewer.session else { return };
    if let Some(user) = &viewer.user {
        let server = app.settings.media_server();
        if server.is_jellyfin_or_emby()
            && let (Some(_), Some(device)) = (&user.jellyfin_user_id, &user.jellyfin_device_id)
        {
            let client = Jellyfin::new(
                &app.http,
                &app.settings.jellyfin_host(),
                Some(&app.settings.str("/jellyfin/apiKey")),
                Some("seerr"),
                server,
            );
            if let Err(e) = client.delete_device(device).await {
                tracing::error!(error = %e, user_id = user.id, "Failed to delete Jellyfin device");
            }
        }
    }
    if let Err(e) = session::destroy(&app.db, id).await {
        tracing::error!(error = %e, "Failed to destroy session");
    }
}

pub async fn logout(State(app): State<AppRef>, viewer: Viewer) -> Response {
    if !viewer.sent_credentials {
        return ApiError::no_session("/api/v1/auth/logout").into_response();
    }
    end_session(&app, &viewer).await;
    let mut response = Json(json!({ "status": "ok" })).into_response();
    if let Ok(v) = HeaderValue::from_str(&session::clear_cookie()) {
        response.headers_mut().insert(SET_COOKIE, v);
    }
    response
}

pub async fn reset_password(
    State(app): State<AppRef>,
    viewer: Viewer,
    body: Body,
) -> ApiResult<Json<Value>> {
    let Some(email) = body.str("email").filter(|e| !e.is_empty()) else {
        return Err(ApiError::message(500, "Email address required."));
    };
    match User::find_by_email(&app.db, &email).await? {
        Some(mut user) => {
            let guid = uuid::Uuid::new_v4().to_string();
            user.reset_password_guid = Some(guid.clone());
            user.recovery_link_expiration_date = Some(crate::db::format_time(
                time::OffsetDateTime::now_utc() + time::Duration::days(1),
            ));
            let link = format!(
                "{}/resetpassword/{guid}",
                app.settings.str("/main/applicationUrl")
            );
            crate::notify::email::send_reset_password(&app, &user, &link).await;
            user.save(&app.db).await?;
            tracing::info!(
                label = "API",
                ip = viewer.ip,
                email,
                "Successfully sent password reset link"
            );
        }
        None => tracing::error!(
            label = "API",
            ip = viewer.ip,
            email,
            "Something went wrong sending password reset link"
        ),
    }
    Ok(Json(json!({ "status": "ok" })))
}

pub async fn reset_password_confirm(
    State(app): State<AppRef>,
    viewer: Viewer,
    axum::extract::Path(guid): axum::extract::Path<String>,
    body: Body,
) -> ApiResult<Json<Value>> {
    let password = body.str("password").unwrap_or_default();
    if password.chars().count() < 8 {
        tracing::warn!(
            label = "API",
            ip = viewer.ip,
            guid,
            "Failed password reset attempt using invalid new password"
        );
        return Err(ApiError::message(
            500,
            "Password must be at least 8 characters long.",
        ));
    }
    let row = app
        .db
        .value(
            r#"SELECT "id" FROM "user" WHERE "resetPasswordGuid" = $1 LIMIT 1"#,
            &[json!(guid)],
        )
        .await?
        .and_then(|v| v.as_i64());
    let Some(mut user) = (match row {
        Some(id) => User::find(&app.db, id).await?,
        None => None,
    }) else {
        tracing::warn!(
            label = "API",
            ip = viewer.ip,
            guid,
            "Failed password reset attempt using invalid recovery link"
        );
        return Err(ApiError::message(500, "Invalid password reset link."));
    };
    if user
        .recovery_link_expiration_date
        .as_deref()
        .is_none_or(|d| d <= crate::db::now().as_str())
    {
        tracing::warn!(
            label = "API",
            ip = viewer.ip,
            guid,
            email = user.email,
            "Failed password reset attempt using expired recovery link"
        );
        return Err(ApiError::message(500, "Invalid password reset link."));
    }
    user.recovery_link_expiration_date = None;
    user.set_password(&password)?;
    user.save(&app.db).await?;
    tracing::info!(
        label = "API",
        ip = viewer.ip,
        guid,
        email = user.email,
        "Successfully reset password"
    );
    Ok(Json(json!({ "status": "ok" })))
}
