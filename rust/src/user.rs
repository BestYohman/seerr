//! People who can sign in, in Seerr's `user` and `user_settings` tables.

use serde_json::{Map, Value, json};

use crate::db::{self, Db};
use crate::permissions::{self, Permission};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserType {
    Plex = 1,
    Local = 2,
    Jellyfin = 3,
    Emby = 4,
}

#[derive(Debug, Clone, Default)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub username: Option<String>,
    pub plex_id: Option<i64>,
    pub plex_token: Option<String>,
    pub permissions: i64,
    pub avatar: String,
    pub created_at: String,
    pub updated_at: String,
    pub password: Option<String>,
    pub user_type: i64,
    pub plex_username: Option<String>,
    pub reset_password_guid: Option<String>,
    pub recovery_link_expiration_date: Option<String>,
    pub movie_quota_limit: Option<i64>,
    pub movie_quota_days: Option<i64>,
    pub tv_quota_limit: Option<i64>,
    pub tv_quota_days: Option<i64>,
    pub jellyfin_username: Option<String>,
    pub jellyfin_auth_token: Option<String>,
    pub jellyfin_user_id: Option<String>,
    pub jellyfin_device_id: Option<String>,
    pub avatar_etag: Option<String>,
    pub avatar_version: Option<String>,
    pub settings: Option<UserSettings>,
    /// How many requests the user has made (Seerr's @RelationCount)
    pub request_count: i64,
}

#[derive(Debug, Clone, Default)]
pub struct UserSettings {
    pub id: i64,
    pub locale: String,
    pub discover_region: Option<String>,
    pub streaming_region: Option<String>,
    pub original_language: Option<String>,
    pub pgp_key: Option<String>,
    pub discord_ids: Option<String>,
    pub pushbullet_access_token: Option<String>,
    pub pushover_application_token: Option<String>,
    pub pushover_user_key: Option<String>,
    pub pushover_sound: Option<String>,
    pub telegram_chat_id: Option<String>,
    pub telegram_message_thread_id: Option<String>,
    pub telegram_send_silently: Option<bool>,
    pub watchlist_sync_movies: Option<bool>,
    pub watchlist_sync_tv: Option<bool>,
    pub notification_types: Option<String>,
}

/// Reading a row's columns by their kind
trait Columns {
    fn text(&self, k: &str) -> String;
    fn opt_text(&self, k: &str) -> Option<String>;
    fn int(&self, k: &str) -> i64;
    fn opt_int(&self, k: &str) -> Option<i64>;
    fn opt_bool(&self, k: &str) -> Option<bool>;
}

impl Columns for db::Row {
    fn text(&self, k: &str) -> String {
        self.opt_text(k).unwrap_or_default()
    }
    fn opt_text(&self, k: &str) -> Option<String> {
        match self.get(k)? {
            Value::String(s) => Some(s.clone()),
            Value::Null => None,
            other => Some(other.to_string()),
        }
    }
    fn int(&self, k: &str) -> i64 {
        self.opt_int(k).unwrap_or(0)
    }
    fn opt_int(&self, k: &str) -> Option<i64> {
        match self.get(k)? {
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Value::String(s) => s.trim().parse().ok(),
            Value::Bool(b) => Some(*b as i64),
            _ => None,
        }
    }
    fn opt_bool(&self, k: &str) -> Option<bool> {
        match self.get(k)? {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => Some(n.as_i64() != Some(0)),
            _ => None,
        }
    }
}

fn from_row(r: &db::Row) -> User {
    User {
        id: r.int("id"),
        email: r.text("email"),
        username: r.opt_text("username"),
        plex_id: r.opt_int("plexId"),
        plex_token: r.opt_text("plexToken"),
        permissions: r.int("permissions"),
        avatar: r.text("avatar"),
        created_at: r.text("createdAt"),
        updated_at: r.text("updatedAt"),
        password: r.opt_text("password"),
        user_type: r.int("userType"),
        plex_username: r.opt_text("plexUsername"),
        reset_password_guid: r.opt_text("resetPasswordGuid"),
        recovery_link_expiration_date: r.opt_text("recoveryLinkExpirationDate"),
        movie_quota_limit: r.opt_int("movieQuotaLimit"),
        movie_quota_days: r.opt_int("movieQuotaDays"),
        tv_quota_limit: r.opt_int("tvQuotaLimit"),
        tv_quota_days: r.opt_int("tvQuotaDays"),
        jellyfin_username: r.opt_text("jellyfinUsername"),
        jellyfin_auth_token: r.opt_text("jellyfinAuthToken"),
        jellyfin_user_id: r.opt_text("jellyfinUserId"),
        jellyfin_device_id: r.opt_text("jellyfinDeviceId"),
        avatar_etag: r.opt_text("avatarETag"),
        avatar_version: r.opt_text("avatarVersion"),
        settings: None,
        request_count: 0,
    }
}

fn settings_from_row(r: &db::Row) -> UserSettings {
    UserSettings {
        id: r.int("id"),
        locale: r.text("locale"),
        discover_region: r.opt_text("discoverRegion"),
        streaming_region: r.opt_text("streamingRegion"),
        original_language: r.opt_text("originalLanguage"),
        pgp_key: r.opt_text("pgpKey"),
        discord_ids: r.opt_text("discordIds"),
        pushbullet_access_token: r.opt_text("pushbulletAccessToken"),
        pushover_application_token: r.opt_text("pushoverApplicationToken"),
        pushover_user_key: r.opt_text("pushoverUserKey"),
        pushover_sound: r.opt_text("pushoverSound"),
        telegram_chat_id: r.opt_text("telegramChatId"),
        telegram_message_thread_id: r.opt_text("telegramMessageThreadId"),
        telegram_send_silently: r.opt_bool("telegramSendSilently"),
        watchlist_sync_movies: r.opt_bool("watchlistSyncMovies"),
        watchlist_sync_tv: r.opt_bool("watchlistSyncTv"),
        notification_types: r.opt_text("notificationTypes"),
    }
}

/// `text` columns Seerr fills with JSON, such as notificationTypes
fn json_column(v: &Option<String>) -> Value {
    v.as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null)
}

fn opt<T: Into<Value> + Clone>(v: &Option<T>) -> Value {
    v.clone().map(Into::into).unwrap_or(Value::Null)
}

impl User {
    pub async fn find(db: &Db, id: i64) -> anyhow::Result<Option<User>> {
        Self::find_where(db, r#""user"."id" = $1"#, Value::from(id)).await
    }

    pub async fn find_by_email(db: &Db, email: &str) -> anyhow::Result<Option<User>> {
        Self::find_where(
            db,
            r#""user"."email" = $1"#,
            Value::from(email.to_lowercase()),
        )
        .await
    }

    pub async fn find_by_jellyfin_id(db: &Db, id: &str) -> anyhow::Result<Option<User>> {
        Self::find_where(db, r#""user"."jellyfinUserId" = $1"#, Value::from(id)).await
    }

    pub async fn find_by_jellyfin_username(db: &Db, name: &str) -> anyhow::Result<Option<User>> {
        Self::find_where(db, r#""user"."jellyfinUsername" = $1"#, Value::from(name)).await
    }

    /// Seerr looks for a Plex user by id or email
    pub async fn find_by_plex(db: &Db, plex_id: i64, email: &str) -> anyhow::Result<Option<User>> {
        let row = db
            .row(
                r#"SELECT * FROM "user" WHERE "plexId" = $1 OR "email" = $2 LIMIT 1"#,
                &[json!(plex_id), json!(email.to_lowercase())],
            )
            .await?;
        Ok(match row {
            Some(r) => Some(Self::with_settings(db, from_row(&r)).await?),
            None => None,
        })
    }

    /// Users matching `rest` (what follows `FROM "user"`: WHERE, ORDER BY, LIMIT), with their settings
    pub async fn list(db: &Db, rest: &str, values: &[Value]) -> anyhow::Result<Vec<User>> {
        let sql = format!(r#"SELECT "user".* FROM "user" {rest}"#);
        let rows = db.rows(&sql, values).await?;
        let mut users = Vec::with_capacity(rows.len());
        for r in rows {
            users.push(Self::with_settings(db, from_row(&r)).await?);
        }
        Ok(users)
    }

    async fn find_where(db: &Db, condition: &str, value: Value) -> anyhow::Result<Option<User>> {
        let sql = format!(r#"SELECT * FROM "user" WHERE {condition} LIMIT 1"#);
        Ok(match db.row(&sql, &[value]).await? {
            Some(r) => Some(Self::with_settings(db, from_row(&r)).await?),
            None => None,
        })
    }

    async fn with_settings(db: &Db, mut user: User) -> anyhow::Result<User> {
        user.request_count = db
            .count(
                r#"SELECT COUNT(*) FROM "media_request" WHERE "requestedById" = $1"#,
                &[json!(user.id)],
            )
            .await
            .unwrap_or(0);
        user.settings = db
            .row(
                r#"SELECT * FROM "user_settings" WHERE "userId" = $1"#,
                &[json!(user.id)],
            )
            .await?
            .map(|r| settings_from_row(&r));
        Ok(user)
    }

    pub async fn count(db: &Db) -> anyhow::Result<i64> {
        Ok(db.count(r#"SELECT COUNT(*) FROM "user""#, &[]).await?)
    }

    /// Adds the user, or writes every column of an existing one
    pub async fn save(&mut self, db: &Db) -> anyhow::Result<()> {
        let now = db::now();
        if self.created_at.is_empty() {
            self.created_at = now.clone();
        }
        self.updated_at = now;
        self.email = self.email.to_lowercase();
        let columns: Map<String, Value> = [
            ("email", json!(self.email)),
            ("username", opt(&self.username)),
            ("plexId", opt(&self.plex_id)),
            ("plexToken", opt(&self.plex_token)),
            ("permissions", json!(self.permissions)),
            ("avatar", json!(self.avatar)),
            ("createdAt", json!(self.created_at)),
            ("updatedAt", json!(self.updated_at)),
            ("password", opt(&self.password)),
            ("userType", json!(self.user_type)),
            ("plexUsername", opt(&self.plex_username)),
            ("resetPasswordGuid", opt(&self.reset_password_guid)),
            (
                "recoveryLinkExpirationDate",
                opt(&self.recovery_link_expiration_date),
            ),
            ("movieQuotaLimit", opt(&self.movie_quota_limit)),
            ("movieQuotaDays", opt(&self.movie_quota_days)),
            ("tvQuotaLimit", opt(&self.tv_quota_limit)),
            ("tvQuotaDays", opt(&self.tv_quota_days)),
            ("jellyfinUsername", opt(&self.jellyfin_username)),
            ("jellyfinAuthToken", opt(&self.jellyfin_auth_token)),
            ("jellyfinUserId", opt(&self.jellyfin_user_id)),
            ("jellyfinDeviceId", opt(&self.jellyfin_device_id)),
            ("avatarETag", opt(&self.avatar_etag)),
            ("avatarVersion", opt(&self.avatar_version)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        self.id = crate::entity::write_columns(db, "user", self.id, &columns).await?;
        Ok(())
    }

    /// Saves the settings row, making it when the user has none yet
    pub async fn save_settings(&mut self, db: &Db) -> anyhow::Result<()> {
        let Some(s) = self.settings.as_mut() else {
            return Ok(());
        };
        let columns: Map<String, Value> = [
            ("locale", json!(s.locale)),
            ("discoverRegion", opt(&s.discover_region)),
            ("streamingRegion", opt(&s.streaming_region)),
            ("originalLanguage", opt(&s.original_language)),
            ("pgpKey", opt(&s.pgp_key)),
            ("discordIds", opt(&s.discord_ids)),
            ("pushbulletAccessToken", opt(&s.pushbullet_access_token)),
            (
                "pushoverApplicationToken",
                opt(&s.pushover_application_token),
            ),
            ("pushoverUserKey", opt(&s.pushover_user_key)),
            ("pushoverSound", opt(&s.pushover_sound)),
            ("telegramChatId", opt(&s.telegram_chat_id)),
            (
                "telegramMessageThreadId",
                opt(&s.telegram_message_thread_id),
            ),
            ("telegramSendSilently", opt(&s.telegram_send_silently)),
            ("watchlistSyncMovies", opt(&s.watchlist_sync_movies)),
            ("watchlistSyncTv", opt(&s.watchlist_sync_tv)),
            ("notificationTypes", opt(&s.notification_types)),
            ("userId", json!(self.id)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        s.id = crate::entity::write_columns(db, "user_settings", s.id, &columns).await?;
        Ok(())
    }

    pub fn display_name(&self) -> String {
        [&self.username, &self.plex_username, &self.jellyfin_username]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| self.email.clone())
    }

    pub fn has_permission(&self, permission: Permission) -> bool {
        permissions::has(&[permission], self.permissions, permissions::Check::And)
    }

    pub fn has_any(&self, list: &[Permission]) -> bool {
        permissions::has(list, self.permissions, permissions::Check::Or)
    }

    pub fn password_matches(&self, password: &str) -> bool {
        self.password
            .as_deref()
            .is_some_and(|hash| bcrypt::verify(password, hash).unwrap_or(false))
    }

    /// Seerr hashes passwords with bcrypt, cost 12
    pub fn set_password(&mut self, password: &str) -> anyhow::Result<()> {
        self.password = Some(bcrypt::hash(password, 12)?);
        Ok(())
    }

    pub fn locale(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .map(|s| s.locale.as_str())
            .filter(|l| !l.is_empty())
    }

    /// Every column Seerr selects by default, in its order
    fn columns(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("permissions".into(), json!(self.permissions));
        m.insert("warnings".into(), json!([]));
        m.insert("id".into(), json!(self.id));
        m.insert("email".into(), json!(self.email));
        m.insert("plexUsername".into(), opt(&self.plex_username));
        m.insert("jellyfinUsername".into(), opt(&self.jellyfin_username));
        m.insert("username".into(), opt(&self.username));
        m.insert(
            "recoveryLinkExpirationDate".into(),
            self.recovery_link_expiration_date
                .as_deref()
                .map(|d| json!(db::iso(d)))
                .unwrap_or(Value::Null),
        );
        m.insert("userType".into(), json!(self.user_type));
        m.insert("plexId".into(), opt(&self.plex_id));
        m.insert("jellyfinUserId".into(), opt(&self.jellyfin_user_id));
        m.insert("avatar".into(), json!(self.avatar));
        m.insert("avatarETag".into(), opt(&self.avatar_etag));
        m.insert("avatarVersion".into(), opt(&self.avatar_version));
        m.insert("movieQuotaLimit".into(), opt(&self.movie_quota_limit));
        m.insert("movieQuotaDays".into(), opt(&self.movie_quota_days));
        m.insert("tvQuotaLimit".into(), opt(&self.tv_quota_limit));
        m.insert("tvQuotaDays".into(), opt(&self.tv_quota_days));
        m.insert("createdAt".into(), json!(db::iso(&self.created_at)));
        m.insert("updatedAt".into(), json!(db::iso(&self.updated_at)));
        m.insert("requestCount".into(), json!(self.request_count));
        m.insert("displayName".into(), json!(self.display_name()));
        m
    }

    /// Seerr's user.filter(showFiltered): with the email and settings for the
    /// person themselves and for managers, without them for everyone else
    pub fn filter_json(&self, show: bool) -> Value {
        if !show {
            return self.filtered();
        }
        let mut m = self.columns();
        // Loaded eagerly: null when the user has no settings row
        m.insert(
            "settings".into(),
            self.settings
                .as_ref()
                .map(|s| s.json(false))
                .unwrap_or(Value::Null),
        );
        Value::Object(m)
    }

    /// The user as Seerr's toJSON sends it (everything loaded but the settings)
    pub fn json(&self) -> Value {
        Value::Object(self.columns())
    }

    /// The user as Seerr's `filter()` sends it: without email, tokens and passwords
    pub fn filtered(&self) -> Value {
        let mut m = self.columns();
        for hidden in ["email", "plexId"] {
            m.shift_remove(hidden);
        }
        Value::Object(m)
    }

    /// The user as /auth/me sends it
    pub fn me(&self, email_required: bool) -> Value {
        let mut m = self.columns();
        if email_required && !looks_like_email(&self.email) {
            m.insert("warnings".into(), json!(["userEmailRequired"]));
        }
        m.insert(
            "settings".into(),
            match &self.settings {
                Some(s) => json!({
                    "locale": s.locale,
                    "discoverRegion": s.discover_region,
                    "streamingRegion": s.streaming_region,
                    "originalLanguage": s.original_language,
                    "notificationTypes": json_column(&s.notification_types),
                    "watchlistSyncMovies": s.watchlist_sync_movies,
                    "watchlistSyncTv": s.watchlist_sync_tv,
                }),
                None => Value::Null,
            },
        );
        Value::Object(m)
    }
}

impl UserSettings {
    /// The settings row as Seerr sends it; `with_tokens` keeps the Pushbullet and Pushover keys
    pub fn json(&self, with_tokens: bool) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        m.insert("locale".into(), json!(self.locale));
        m.insert("discoverRegion".into(), opt(&self.discover_region));
        m.insert("streamingRegion".into(), opt(&self.streaming_region));
        m.insert("originalLanguage".into(), opt(&self.original_language));
        m.insert("pgpKey".into(), opt(&self.pgp_key));
        let discord: Vec<String> = self
            .discord_ids
            .as_deref()
            .and_then(|t| serde_json::from_str(t).ok())
            .unwrap_or_default();
        m.insert("discordIds".into(), json!(discord));
        if with_tokens {
            m.insert(
                "pushbulletAccessToken".into(),
                opt(&self.pushbullet_access_token),
            );
            m.insert(
                "pushoverApplicationToken".into(),
                opt(&self.pushover_application_token),
            );
            m.insert("pushoverUserKey".into(), opt(&self.pushover_user_key));
        }
        m.insert("pushoverSound".into(), opt(&self.pushover_sound));
        m.insert("telegramChatId".into(), opt(&self.telegram_chat_id));
        m.insert(
            "telegramMessageThreadId".into(),
            opt(&self.telegram_message_thread_id),
        );
        m.insert(
            "telegramSendSilently".into(),
            opt(&self.telegram_send_silently),
        );
        m.insert(
            "watchlistSyncMovies".into(),
            opt(&self.watchlist_sync_movies),
        );
        m.insert("watchlistSyncTv".into(), opt(&self.watchlist_sync_tv));
        m.insert("notificationTypes".into(), self.notification_types_json());
        Value::Object(m)
    }

    /// notificationTypes with Seerr's defaults filled in
    pub fn notification_types_json(&self) -> Value {
        const ALL: i64 = 8190;
        let defaults = json!({ "email": ALL, "discord": 0, "pushbullet": 0, "pushover": 0, "slack": 0, "telegram": 0, "webhook": 0, "webpush": ALL });
        match self
            .notification_types
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(serde_json::from_str::<Value>)
        {
            Some(Ok(Value::Object(mut v))) => {
                for key in ["email", "webpush"] {
                    if v.get(key).is_none_or(Value::is_null) {
                        v.insert(key.into(), json!(ALL));
                    }
                }
                Value::Object(v)
            }
            _ => defaults,
        }
    }
}

fn placeholders(n: usize) -> String {
    (1..=n)
        .map(|i| format!("${i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Like validator's isEmail with require_tld false: something@something
pub fn looks_like_email(email: &str) -> bool {
    match email.split_once('@') {
        Some((name, domain)) => {
            !name.is_empty()
                && !domain.is_empty()
                && !email.chars().any(char::is_whitespace)
                && !domain.contains('@')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        }
        None => false,
    }
}

/// The picture Seerr gives people without one: from Gravatar
pub fn gravatar(email: &str) -> String {
    use md5::{Digest, Md5};
    let hash = Md5::digest(email.trim().to_lowercase().as_bytes());
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    format!("https://gravatar.com/avatar/{hex}?default=mm&size=200")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gravatar_matches_seerr() {
        assert_eq!(
            gravatar("admin@seerr.dev"),
            "https://gravatar.com/avatar/abe004981d8c301dd39ae36ee1d5d18d?default=mm&size=200"
        );
    }

    #[test]
    fn checks_passwords_made_by_seerr() {
        let user = User {
            password: Some("$2b$12$Z5V2P5HZgmx4/AnWFMZN1.aD5AM1NucNi.mhNTSQ9oVtmdzu7Le/a".into()),
            ..Default::default()
        };
        assert!(user.password_matches("test1234"));
        assert!(!user.password_matches("test12345"));
    }

    #[tokio::test]
    async fn saves_and_finds() {
        let db = crate::db::memory().await;
        let mut user = User {
            email: "Someone@Example.com".into(),
            avatar: gravatar("someone@example.com"),
            user_type: UserType::Local as i64,
            permissions: 32,
            ..Default::default()
        };
        user.save(&db).await.unwrap();
        assert_eq!(user.id, 1);
        let found = User::find_by_email(&db, "SOMEONE@example.com")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.display_name(), "someone@example.com");
        assert_eq!(User::count(&db).await.unwrap(), 1);
    }
}
