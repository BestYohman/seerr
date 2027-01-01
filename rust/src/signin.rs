//! Signing in, shared by the pages and the API, with the same rules as Seerr.

use crate::http::SendNode;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::error::ApiError;
use crate::imageproxy::ImageProxy;
use crate::permissions::Permission;
use crate::servers::jellyfin::{Jellyfin, JellyfinError};
use crate::servers::plextv::PlexTv;
use crate::settings::MediaServerType;
use crate::state::AppRef;
use crate::user::{User, UserType, gravatar};

#[derive(Debug)]
pub enum SignInError {
    LocalDisabled,
    MissingEmailOrPassword,
    AccessDenied,
    MediaServerDisabled(&'static str),
    NoUsername,
    HostnameConfigured,
    NoHostname,
    /// Seerr's error codes: INVALID_URL, CONNECTION_ERROR, INVALID_CREDENTIALS, NOT_ADMIN, NO_ADMIN_USER
    Code(u16, &'static str),
    NoToken,
    QuickConnectUnavailable(&'static str),
    Failed,
}

impl SignInError {
    pub fn api(self) -> ApiError {
        match self {
            Self::LocalDisabled => ApiError::error(500, "Password sign-in is disabled."),
            Self::MissingEmailOrPassword => ApiError::error(
                500,
                "You must provide both an email address and a password.",
            ),
            Self::AccessDenied => ApiError::message(403, "Access denied."),
            Self::MediaServerDisabled(m) => ApiError::error(500, m),
            Self::NoUsername => ApiError::error(500, "You must provide an username"),
            Self::HostnameConfigured => {
                ApiError::error(500, "Jellyfin hostname already configured")
            }
            Self::NoHostname => ApiError::error(500, "No hostname provided."),
            Self::Code(status, code) => ApiError::message(status, code),
            Self::NoToken => ApiError::message(500, "Authentication token required."),
            Self::QuickConnectUnavailable(m) => ApiError::message(403, m),
            Self::Failed => ApiError::message(500, "Unable to authenticate."),
        }
    }

    /// The message a sign-in page shows, by Seerr's message name
    pub fn message_id(&self) -> &'static str {
        match self {
            Self::MissingEmailOrPassword | Self::AccessDenied => "components.Login.credentialerror",
            Self::Code(_, "INVALID_CREDENTIALS") => "components.Login.credentialerror",
            Self::Code(_, "INVALID_URL" | "CONNECTION_ERROR") => "components.Login.invalidurlerror",
            Self::Code(_, "NOT_ADMIN") => "components.Login.adminerror",
            Self::Code(_, "NO_ADMIN_USER") => "components.Login.noadminerror",
            Self::QuickConnectUnavailable(_) => "components.Login.quickconnecterror",
            _ => "components.Login.loginerror",
        }
    }
}

fn jellyfin_error(e: JellyfinError) -> SignInError {
    let code = match e {
        JellyfinError::InvalidUrl => "INVALID_URL",
        JellyfinError::ConnectionError => "CONNECTION_ERROR",
        JellyfinError::InvalidCredentials => "INVALID_CREDENTIALS",
        _ => return SignInError::Failed,
    };
    SignInError::Code(e.status(), code)
}

pub async fn local(
    app: &AppRef,
    email: &str,
    password: &str,
    ip: &str,
) -> Result<User, SignInError> {
    if !app.settings.bool("/main/localLogin") {
        return Err(SignInError::LocalDisabled);
    }
    if email.is_empty() || password.is_empty() {
        return Err(SignInError::MissingEmailOrPassword);
    }
    let user = User::find_by_email(&app.db, email)
        .await
        .map_err(|_| SignInError::Failed)?;
    match user {
        Some(user) if user.password_matches(password) => Ok(user),
        other => {
            tracing::warn!(
                ip,
                email,
                user_id = other.map(|u| u.id),
                "Failed sign-in attempt using invalid Seerr password"
            );
            Err(SignInError::AccessDenied)
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JellyfinSignIn {
    pub username: Option<String>,
    pub password: Option<String>,
    pub hostname: Option<String>,
    pub port: Option<i64>,
    pub url_base: Option<String>,
    pub use_ssl: Option<bool>,
    pub email: Option<String>,
    pub server_type: Option<i64>,
}

fn avatar_url(user: &User) -> String {
    format!(
        "/avatarproxy/{}?v={}",
        user.jellyfin_user_id.clone().unwrap_or_default(),
        user.avatar_version
            .clone()
            .unwrap_or_else(|| "undefined".into())
    )
}

fn server_user_type(server: MediaServerType) -> i64 {
    if server == MediaServerType::Jellyfin {
        UserType::Jellyfin as i64
    } else {
        UserType::Emby as i64
    }
}

/// Signing in with Jellyfin or Emby. During setup, the first admin also connects the server.
pub async fn jellyfin(app: &AppRef, body: JellyfinSignIn, ip: &str) -> Result<User, SignInError> {
    let settings = &app.settings;
    let server = settings.media_server();
    if server != MediaServerType::NotConfigured
        && (!settings.bool("/main/mediaServerLogin") || !server.is_jellyfin_or_emby())
    {
        return Err(SignInError::MediaServerDisabled(
            "Jellyfin login is disabled",
        ));
    }
    let username = body.username.clone().unwrap_or_default();
    let configured = !settings.str("/jellyfin/ip").is_empty();
    if username.is_empty() {
        return Err(SignInError::NoUsername);
    }
    if configured && body.hostname.is_some() {
        return Err(SignInError::HostnameConfigured);
    }
    if !configured && body.hostname.is_none() {
        return Err(SignInError::NoHostname);
    }
    let host = if configured {
        settings.jellyfin_host()
    } else {
        crate::settings::host_from(&json!({
            "useSsl": body.use_ssl.unwrap_or(false),
            "ip": body.hostname,
            "port": body.port,
            "urlBase": body.url_base.clone().unwrap_or_default(),
        }))
    };

    let known = User::find_by_jellyfin_username(&app.db, &username)
        .await
        .ok()
        .flatten();
    let device_id = match &known {
        Some(u) if u.id == 1 => "BOT_seerr".to_string(),
        Some(u)
            if u.jellyfin_device_id
                .as_deref()
                .is_some_and(|d| !d.is_empty()) =>
        {
            u.jellyfin_device_id.clone().unwrap()
        }
        _ => STANDARD.encode(format!("BOT_seerr_{username}")),
    };
    let client_ip = ip.strip_prefix("::ffff:").unwrap_or(ip);
    let client = Jellyfin::new(&app.http, &host, None, Some(&device_id), server);
    let account = client
        .login(
            &username,
            body.password.as_deref().unwrap_or(""),
            Some(client_ip).filter(|i| !i.is_empty()),
        )
        .await
        .map_err(jellyfin_error)?;

    let mut user = User::find_by_jellyfin_id(&app.db, &account.user.id)
        .await
        .ok()
        .flatten();
    let missing_admin = user.is_none() && User::count(&app.db).await.unwrap_or(0) == 0;

    if missing_admin || server == MediaServerType::NotConfigured {
        if !account.user.policy.is_administrator {
            return Err(SignInError::Code(403, "NOT_ADMIN"));
        }
        let chosen = body.server_type.map(MediaServerType::from);
        let Some(chosen) = chosen.filter(|s| s.is_jellyfin_or_emby()) else {
            return Err(SignInError::Code(500, "NO_ADMIN_USER"));
        };
        let mut admin = if missing_admin {
            User {
                id: 1,
                ..Default::default()
            }
        } else {
            User::find(&app.db, 1)
                .await
                .ok()
                .flatten()
                .ok_or(SignInError::Failed)?
        };
        admin.email = body
            .email
            .clone()
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| account.user.name.clone());
        admin.jellyfin_username = Some(account.user.name.clone());
        admin.jellyfin_user_id = Some(account.user.id.clone());
        admin.jellyfin_device_id = Some(device_id.clone());
        admin.jellyfin_auth_token = Some(account.access_token.clone());
        admin.permissions = Permission::Admin as i64;
        admin.user_type = server_user_type(chosen);
        admin.avatar = avatar_url(&admin);
        admin.save(&app.db).await.map_err(|_| SignInError::Failed)?;

        // Seerr makes its own API key on the server with the admin's sign-in
        let signed_in = Jellyfin::new(
            &app.http,
            &host,
            Some(&account.access_token),
            Some(&device_id),
            chosen,
        );
        let api_key = signed_in
            .create_api_token("Seerr")
            .await
            .map_err(|_| SignInError::Failed)?;
        let server_name = client.server_name().await.unwrap_or_default();
        settings
            .update(|d| {
                d["main"]["mediaServerType"] = json!(chosen as i64);
                d["jellyfin"]["name"] = json!(server_name);
                d["jellyfin"]["serverId"] = json!(account.user.server_id);
                if !configured {
                    d["jellyfin"]["ip"] = json!(body.hostname.clone().unwrap_or_default());
                    d["jellyfin"]["port"] = json!(body.port.unwrap_or(8096));
                    d["jellyfin"]["urlBase"] = json!(body.url_base.clone().unwrap_or_default());
                    d["jellyfin"]["useSsl"] = json!(body.use_ssl.unwrap_or(false));
                }
                d["jellyfin"]["apiKey"] = json!(api_key);
            })
            .await
            .map_err(|_| SignInError::Failed)?;
        crate::jobs::start(app);
        user = Some(admin);
    } else if let Some(existing) = user.as_mut() {
        existing.avatar = avatar_url(existing);
        existing.jellyfin_username = Some(account.user.name.clone());
        if existing.username.as_deref() == Some(account.user.name.as_str()) {
            existing.username = Some(String::new());
        }
        existing
            .save(&app.db)
            .await
            .map_err(|_| SignInError::Failed)?;
    } else if !settings.bool("/main/newPlexLogin") {
        tracing::warn!(
            ip,
            jellyfin_username = account.user.name,
            "Failed sign-in attempt by unimported Jellyfin user with access to the media server"
        );
        return Err(SignInError::AccessDenied);
    } else {
        let mut new = User {
            email: body.email.clone().unwrap_or_default(),
            jellyfin_username: Some(account.user.name.clone()),
            jellyfin_user_id: Some(account.user.id.clone()),
            jellyfin_device_id: Some(device_id.clone()),
            permissions: settings.i64("/main/defaultPermissions"),
            user_type: server_user_type(server),
            ..Default::default()
        };
        new.avatar = avatar_url(&new);
        if let Some(password) = body.password.as_deref().filter(|p| !p.is_empty()) {
            new.set_password(password)
                .map_err(|_| SignInError::Failed)?;
        }
        new.save(&app.db).await.map_err(|_| SignInError::Failed)?;
        user = Some(new);
    }

    let mut user = user.ok_or(SignInError::Failed)?;
    if check_avatar_changed(app, &mut user).await {
        user.avatar = avatar_url(&user);
        let _ = user.save(&app.db).await;
    }
    Ok(user)
}

/// Quick Connect: signing in on another device where Jellyfin is already open
pub async fn quick_connect(app: &AppRef, secret: &str, ip: &str) -> Result<User, SignInError> {
    let server = app.settings.media_server();
    if server == MediaServerType::NotConfigured || User::count(&app.db).await.unwrap_or(0) == 0 {
        return Err(SignInError::QuickConnectUnavailable(
            "Quick Connect is not available during initial setup.",
        ));
    }
    if server != MediaServerType::Jellyfin {
        return Err(SignInError::QuickConnectUnavailable(
            "Quick Connect is only supported by Jellyfin.",
        ));
    }
    let client = Jellyfin::new(&app.http, &app.settings.jellyfin_host(), None, None, server);
    let account = client
        .quick_connect_authenticate(secret)
        .await
        .map_err(jellyfin_error)?;
    let device_id = STANDARD.encode(format!("BOT_seerr_{}", account.user.name));
    let mut user = match User::find_by_jellyfin_id(&app.db, &account.user.id)
        .await
        .ok()
        .flatten()
    {
        Some(mut user) => {
            user.jellyfin_auth_token = Some(account.access_token.clone());
            user.jellyfin_device_id = Some(device_id);
            user.avatar = avatar_url(&user);
            user.save(&app.db).await.map_err(|_| SignInError::Failed)?;
            user
        }
        None if !app.settings.bool("/main/newPlexLogin") => {
            tracing::warn!(
                ip,
                jellyfin_username = account.user.name,
                "Failed Quick Connect sign-in attempt by unimported Jellyfin user"
            );
            return Err(SignInError::AccessDenied);
        }
        None => {
            let mut user = User {
                email: account.user.name.clone(),
                jellyfin_username: Some(account.user.name.clone()),
                jellyfin_user_id: Some(account.user.id.clone()),
                jellyfin_device_id: Some(device_id),
                permissions: app.settings.i64("/main/defaultPermissions"),
                user_type: UserType::Jellyfin as i64,
                ..Default::default()
            };
            user.avatar = avatar_url(&user);
            user.save(&app.db).await.map_err(|_| SignInError::Failed)?;
            user
        }
    };
    if check_avatar_changed(app, &mut user).await {
        user.avatar = avatar_url(&user);
        let _ = user.save(&app.db).await;
    }
    Ok(user)
}

/// Signing in with a Plex account. The first person to sign in becomes the admin.
pub async fn plex(app: &AppRef, token: &str, ip: &str) -> Result<User, SignInError> {
    let settings = &app.settings;
    if token.is_empty() {
        return Err(SignInError::NoToken);
    }
    let server = settings.media_server();
    if server != MediaServerType::NotConfigured
        && (!settings.bool("/main/mediaServerLogin") || server != MediaServerType::Plex)
    {
        return Err(SignInError::MediaServerDisabled("Plex login is disabled"));
    }
    let account = PlexTv::new(&app.http, token)
        .user()
        .await
        .map_err(|_| SignInError::Failed)?;
    let existing = User::find_by_plex(&app.db, account.id, &account.email)
        .await
        .map_err(|_| SignInError::Failed)?;

    if existing.is_none() && User::count(&app.db).await.unwrap_or(0) == 0 {
        let mut user = User {
            email: account.email.clone(),
            plex_username: Some(account.username.clone()),
            plex_id: Some(account.id),
            plex_token: Some(account.auth_token.clone()),
            permissions: Permission::Admin as i64,
            avatar: account.thumb.clone(),
            user_type: UserType::Plex as i64,
            ..Default::default()
        };
        settings
            .update(|d| d["main"]["mediaServerType"] = json!(MediaServerType::Plex as i64))
            .await
            .map_err(|_| SignInError::Failed)?;
        crate::jobs::start(app);
        user.save(&app.db).await.map_err(|_| SignInError::Failed)?;
        return Ok(user);
    }

    let main = User::find(&app.db, 1)
        .await
        .ok()
        .flatten()
        .ok_or(SignInError::Failed)?;
    let machine_id = settings.str("/plex/machineId");
    let allowed = account.id == main.plex_id.unwrap_or(-1)
        || (account.email == main.email && main.plex_id.is_none())
        || PlexTv::new(&app.http, main.plex_token.as_deref().unwrap_or(""))
            .check_user_access(account.id, &machine_id)
            .await;
    if !allowed {
        tracing::warn!(
            ip,
            email = account.email,
            plex_id = account.id,
            "Failed sign-in attempt by Plex user without access to the media server"
        );
        return Err(SignInError::AccessDenied);
    }

    let user = match existing {
        Some(mut user) => {
            user.plex_token = Some(token.to_string());
            user.plex_id = Some(account.id);
            user.avatar = account.thumb.clone();
            user.email = account.email.clone();
            user.plex_username = Some(account.username.clone());
            user.user_type = UserType::Plex as i64;
            user.save(&app.db).await.map_err(|_| SignInError::Failed)?;
            user
        }
        None if !settings.bool("/main/newPlexLogin") => {
            tracing::warn!(
                ip,
                email = account.email,
                "Failed sign-in attempt by unimported Plex user with access to the media server"
            );
            return Err(SignInError::AccessDenied);
        }
        None => {
            let mut user = User {
                email: account.email.clone(),
                plex_username: Some(account.username.clone()),
                plex_id: Some(account.id),
                plex_token: Some(account.auth_token.clone()),
                permissions: settings.i64("/main/defaultPermissions"),
                avatar: account.thumb.clone(),
                user_type: UserType::Plex as i64,
                ..Default::default()
            };
            user.save(&app.db).await.map_err(|_| SignInError::Failed)?;
            user
        }
    };

    if server == MediaServerType::NotConfigured && user.id == main.id {
        settings
            .update(|d| d["main"]["mediaServerType"] = json!(MediaServerType::Plex as i64))
            .await
            .map_err(|_| SignInError::Failed)?;
        crate::jobs::start(app);
    }
    Ok(user)
}

pub fn avatar_proxy(app: &AppRef) -> Arc<ImageProxy> {
    static PROXY: std::sync::OnceLock<Arc<ImageProxy>> = std::sync::OnceLock::new();
    PROXY
        .get_or_init(|| Arc::new(ImageProxy::new(&app.config, &app.http, "avatar", "")))
        .clone()
}

/// Where a Jellyfin or Emby user's picture is on their server
pub fn jellyfin_avatar_url(app: &AppRef, jellyfin_user_id: &str) -> String {
    let host = app.settings.jellyfin_host();
    if app.settings.media_server() == MediaServerType::Jellyfin {
        format!("{host}/UserImage?UserId={jellyfin_user_id}")
    } else {
        format!("{host}/Users/{jellyfin_user_id}/Images/Primary?quality=90")
    }
}

/// Seerr's checkAvatarChanged: notices a new picture on the media server
pub async fn check_avatar_changed(app: &AppRef, user: &mut User) -> bool {
    let Some(jellyfin_id) = user.jellyfin_user_id.clone() else {
        return false;
    };
    let url = jellyfin_avatar_url(app, &jellyfin_id);
    let Ok(head) = app.http.head(&url).send_node().await else {
        return false;
    };
    if head.status().as_u16() != 200 {
        return false;
    }
    let header = |name: &str| {
        head.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let now = (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000).to_string();
    let remote_version = match app.settings.media_server() {
        MediaServerType::Jellyfin => time::OffsetDateTime::parse(
            &header("last-modified"),
            &time::format_description::well_known::Rfc2822,
        )
        .map(|t| (t.unix_timestamp() * 1000).to_string())
        .unwrap_or(now),
        MediaServerType::Emby => Some(header("etag").replace('"', ""))
            .filter(|e| !e.is_empty())
            .unwrap_or(now),
        _ => now,
    };
    if user.avatar_version.as_deref() == Some(remote_version.as_str()) {
        return false;
    }
    let proxy = avatar_proxy(app);
    proxy.clear_image(&url).await;
    let fallback = gravatar(if user.email.is_empty() {
        "none"
    } else {
        &user.email
    });
    let Ok(image) = proxy.get(&url, Some(&fallback)).await else {
        return false;
    };
    let hash: String = Sha256::digest(&image.bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let changed = user.avatar_etag.as_deref() != Some(hash.as_str());
    user.avatar_version = Some(remote_version);
    if changed {
        user.avatar_etag = Some(hash);
    }
    let _ = user.save(&app.db).await;
    changed
}
