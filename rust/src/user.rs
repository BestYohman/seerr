//! People who can sign in, in Seerr's `user` and `user_settings` tables.

use serde_json::{Map, Value, json};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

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

fn from_row(r: &SqliteRow) -> User {
    User {
        id: r.get("id"),
        email: r.get("email"),
        username: r.get("username"),
        plex_id: r.get("plexId"),
        plex_token: r.get("plexToken"),
        permissions: r.get("permissions"),
        avatar: r.get("avatar"),
        created_at: r.get("createdAt"),
        updated_at: r.get("updatedAt"),
        password: r.get("password"),
        user_type: r.get("userType"),
        plex_username: r.get("plexUsername"),
        reset_password_guid: r.get("resetPasswordGuid"),
        recovery_link_expiration_date: r.get("recoveryLinkExpirationDate"),
        movie_quota_limit: r.get("movieQuotaLimit"),
        movie_quota_days: r.get("movieQuotaDays"),
        tv_quota_limit: r.get("tvQuotaLimit"),
        tv_quota_days: r.get("tvQuotaDays"),
        jellyfin_username: r.get("jellyfinUsername"),
        jellyfin_auth_token: r.get("jellyfinAuthToken"),
        jellyfin_user_id: r.get("jellyfinUserId"),
        jellyfin_device_id: r.get("jellyfinDeviceId"),
        avatar_etag: r.get("avatarETag"),
        avatar_version: r.get("avatarVersion"),
        settings: None,
        request_count: 0,
    }
}

fn settings_from_row(r: &SqliteRow) -> UserSettings {
    UserSettings {
        id: r.get("id"),
        locale: r.get("locale"),
        discover_region: r.get("discoverRegion"),
        streaming_region: r.get("streamingRegion"),
        original_language: r.get("originalLanguage"),
        pgp_key: r.get("pgpKey"),
        discord_ids: r.get("discordIds"),
        pushbullet_access_token: r.get("pushbulletAccessToken"),
        pushover_application_token: r.get("pushoverApplicationToken"),
        pushover_user_key: r.get("pushoverUserKey"),
        pushover_sound: r.get("pushoverSound"),
        telegram_chat_id: r.get("telegramChatId"),
        telegram_message_thread_id: r.get("telegramMessageThreadId"),
        telegram_send_silently: r.get("telegramSendSilently"),
        watchlist_sync_movies: r.get("watchlistSyncMovies"),
        watchlist_sync_tv: r.get("watchlistSyncTv"),
        notification_types: r.get("notificationTypes"),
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
        let row =
            sqlx::query(r#"SELECT * FROM "user" WHERE "plexId" = $1 OR "email" = $2 LIMIT 1"#)
                .bind(plex_id)
                .bind(email.to_lowercase())
                .fetch_optional(db)
                .await?;
        Ok(match row {
            Some(r) => Some(Self::with_settings(db, from_row(&r)).await?),
            None => None,
        })
    }

    /// Users matching `rest` (what follows `FROM "user"`: WHERE, ORDER BY, LIMIT), with their settings
    pub async fn list(db: &Db, rest: &str, values: &[Value]) -> anyhow::Result<Vec<User>> {
        let sql = format!(r#"SELECT "user".* FROM "user" {rest}"#);
        let mut query = sqlx::query(&sql);
        for v in values {
            query = crate::entity::bind(query, v);
        }
        let rows = query.fetch_all(db).await?;
        let mut users = Vec::with_capacity(rows.len());
        for r in rows {
            users.push(Self::with_settings(db, from_row(&r)).await?);
        }
        Ok(users)
    }

    async fn find_where(db: &Db, condition: &str, value: Value) -> anyhow::Result<Option<User>> {
        let sql = format!(r#"SELECT * FROM "user" WHERE {condition} LIMIT 1"#);
        let query = sqlx::query(&sql);
        let query = match value {
            Value::Number(n) => query.bind(n.as_i64()),
            Value::String(s) => query.bind(s),
            _ => query.bind(None::<String>),
        };
        Ok(match query.fetch_optional(db).await? {
            Some(r) => Some(Self::with_settings(db, from_row(&r)).await?),
            None => None,
        })
    }

    async fn with_settings(db: &Db, mut user: User) -> anyhow::Result<User> {
        user.request_count = sqlx::query_scalar(
            r#"SELECT COUNT(*) FROM "media_request" WHERE "requestedById" = $1"#,
        )
        .bind(user.id)
        .fetch_one(db)
        .await
        .unwrap_or(0);
        user.settings = sqlx::query(r#"SELECT * FROM "user_settings" WHERE "userId" = $1"#)
            .bind(user.id)
            .fetch_optional(db)
            .await?
            .map(|r| settings_from_row(&r));
        Ok(user)
    }

    pub async fn count(db: &Db) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(r#"SELECT COUNT(*) FROM "user""#)
            .fetch_one(db)
            .await?)
    }

    /// Adds the user, or writes every column of an existing one
    pub async fn save(&mut self, db: &Db) -> anyhow::Result<()> {
        let now = db::now();
        if self.created_at.is_empty() {
            self.created_at = now.clone();
        }
        self.updated_at = now;
        self.email = self.email.to_lowercase();
        let exists = self.id > 0
            && sqlx::query(r#"SELECT 1 FROM "user" WHERE "id" = $1"#)
                .bind(self.id)
                .fetch_optional(db)
                .await?
                .is_some();
        let columns = r#""email", "username", "plexId", "plexToken", "permissions", "avatar", "createdAt", "updatedAt", "password", "userType", "plexUsername", "resetPasswordGuid", "recoveryLinkExpirationDate", "movieQuotaLimit", "movieQuotaDays", "tvQuotaLimit", "tvQuotaDays", "jellyfinUsername", "jellyfinAuthToken", "jellyfinUserId", "jellyfinDeviceId", "avatarETag", "avatarVersion""#;
        let sql = if exists {
            let sets: Vec<String> = columns
                .split(", ")
                .enumerate()
                .map(|(i, c)| format!("{c} = ${}", i + 1))
                .collect();
            format!(r#"UPDATE "user" SET {} WHERE "id" = $24"#, sets.join(", "))
        } else if self.id > 0 {
            format!(
                r#"INSERT INTO "user" ({columns}, "id") VALUES ({}, $24)"#,
                placeholders(23)
            )
        } else {
            format!(
                r#"INSERT INTO "user" ({columns}) VALUES ({})"#,
                placeholders(23)
            )
        };
        let mut query = sqlx::query(&sql)
            .bind(&self.email)
            .bind(&self.username)
            .bind(self.plex_id)
            .bind(&self.plex_token)
            .bind(self.permissions)
            .bind(&self.avatar)
            .bind(&self.created_at)
            .bind(&self.updated_at)
            .bind(&self.password)
            .bind(self.user_type)
            .bind(&self.plex_username)
            .bind(&self.reset_password_guid)
            .bind(&self.recovery_link_expiration_date)
            .bind(self.movie_quota_limit)
            .bind(self.movie_quota_days)
            .bind(self.tv_quota_limit)
            .bind(self.tv_quota_days)
            .bind(&self.jellyfin_username)
            .bind(&self.jellyfin_auth_token)
            .bind(&self.jellyfin_user_id)
            .bind(&self.jellyfin_device_id)
            .bind(&self.avatar_etag)
            .bind(&self.avatar_version);
        if exists || self.id > 0 {
            query = query.bind(self.id);
        }
        let result = query.execute(db).await?;
        if !exists && self.id == 0 {
            self.id = result.last_insert_rowid();
        }
        Ok(())
    }

    /// Saves the settings row, making it when the user has none yet
    pub async fn save_settings(&mut self, db: &Db) -> anyhow::Result<()> {
        let Some(s) = self.settings.as_mut() else {
            return Ok(());
        };
        let values = (
            &s.locale,
            &s.discover_region,
            &s.streaming_region,
            &s.original_language,
            &s.pgp_key,
            &s.discord_ids,
            &s.pushbullet_access_token,
            &s.pushover_application_token,
            &s.pushover_user_key,
            &s.pushover_sound,
            &s.telegram_chat_id,
            &s.telegram_message_thread_id,
        );
        let sql = if s.id > 0 {
            r#"UPDATE "user_settings" SET "locale" = $1, "discoverRegion" = $2, "streamingRegion" = $3, "originalLanguage" = $4, "pgpKey" = $5, "discordIds" = $6, "pushbulletAccessToken" = $7, "pushoverApplicationToken" = $8, "pushoverUserKey" = $9, "pushoverSound" = $10, "telegramChatId" = $11, "telegramMessageThreadId" = $12, "telegramSendSilently" = $13, "watchlistSyncMovies" = $14, "watchlistSyncTv" = $15, "notificationTypes" = $16, "userId" = $17 WHERE "id" = $18"#
        } else {
            r#"INSERT INTO "user_settings" ("locale", "discoverRegion", "streamingRegion", "originalLanguage", "pgpKey", "discordIds", "pushbulletAccessToken", "pushoverApplicationToken", "pushoverUserKey", "pushoverSound", "telegramChatId", "telegramMessageThreadId", "telegramSendSilently", "watchlistSyncMovies", "watchlistSyncTv", "notificationTypes", "userId") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)"#
        };
        let mut q = sqlx::query(sql)
            .bind(values.0)
            .bind(values.1)
            .bind(values.2)
            .bind(values.3)
            .bind(values.4)
            .bind(values.5)
            .bind(values.6)
            .bind(values.7)
            .bind(values.8)
            .bind(values.9)
            .bind(values.10)
            .bind(values.11)
            .bind(s.telegram_send_silently)
            .bind(s.watchlist_sync_movies)
            .bind(s.watchlist_sync_tv)
            .bind(&s.notification_types)
            .bind(self.id);
        if s.id > 0 {
            q = q.bind(s.id);
        }
        let result = q.execute(db).await?;
        if s.id == 0 {
            s.id = result.last_insert_rowid();
        }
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
        if let Some(s) = &self.settings {
            m.insert("settings".into(), s.json(false));
        }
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
