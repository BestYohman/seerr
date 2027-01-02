//! PostgreSQL, as Seerr connects to it with DB_TYPE=postgres: the same DB_*
//! settings, and Seerr's Postgres migrations run as TypeORM runs them.

use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions, PgSslMode};
use sqlx::{ConnectOptions, Connection};

use super::{Migration, parse_migrations};

/// Seerr's Postgres migrations as TypeORM runs them
const MIGRATIONS: &str = include_str!("postgres_migrations.sql");

/// DB_TYPE=postgres (isPgsql)
pub fn wanted() -> bool {
    std::env::var("DB_TYPE").is_ok_and(|v| v == "postgres")
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// boolFromEnv: "true" in any case when set, otherwise the default
pub(super) fn bool_env(name: &str, default: bool) -> bool {
    match env(name) {
        Some(v) => v.eq_ignore_ascii_case("true"),
        None => default,
    }
}

/// intFromEnv: a whole number when set and readable, otherwise the default
fn int_env(name: &str, default: Option<u64>) -> Option<u64> {
    match env(name) {
        Some(v) => v.trim().parse().ok().or(default),
        None => default,
    }
}

/// stringOrReadFileFromEnv: the value itself, or the file NAME_FILE points to
fn string_or_file(name: &str) -> Result<Option<Vec<u8>>> {
    if let Some(v) = env(name) {
        return Ok(Some(v.into_bytes()));
    }
    match env(&format!("{name}_FILE")) {
        Some(path) => {
            Ok(Some(std::fs::read(&path).with_context(|| {
                format!("{name}_FILE {path} could not be read")
            })?))
        }
        None => Ok(None),
    }
}

/// The connection Seerr's postgresProdConfig describes
pub fn options() -> Result<PgConnectOptions> {
    let mut o = PgConnectOptions::new_without_pgpass();
    if let Some(socket) = env("DB_SOCKET_PATH") {
        o = o.socket(socket);
    } else {
        o = o.host(&env("DB_HOST").unwrap_or_else(|| "localhost".into()));
        let port = env("DB_PORT")
            .and_then(|p| p.trim().parse::<u16>().ok())
            .unwrap_or(5432);
        o = o.port(port);
    }
    if let Some(user) = env("DB_USER") {
        o = o.username(&user);
    }
    if let Some(pass) = env("DB_PASS") {
        o = o.password(&pass);
    }
    o = o.database(&env("DB_NAME").unwrap_or_else(|| "seerr".into()));
    // buildSslConfig: only with DB_USE_SSL=true; checked unless told not to
    if env("DB_USE_SSL").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
        let verify = bool_env("DB_SSL_REJECT_UNAUTHORIZED", true);
        o = o.ssl_mode(if verify {
            PgSslMode::VerifyFull
        } else {
            PgSslMode::Require
        });
        if let Some(ca) = string_or_file("DB_SSL_CA")? {
            o = o.ssl_root_cert_from_pem(ca);
        }
        if let Some(key) = string_or_file("DB_SSL_KEY")? {
            o = o.ssl_client_key_from_pem(key);
        }
        if let Some(cert) = string_or_file("DB_SSL_CERT")? {
            o = o.ssl_client_cert_from_pem(cert);
        }
    } else {
        o = o.ssl_mode(PgSslMode::Disable);
    }
    o = if bool_env("DB_LOG_QUERIES", false) {
        o.log_statements(log::LevelFilter::Info)
    } else {
        o.log_statements(log::LevelFilter::Off)
    };
    Ok(o)
}

pub async fn connect() -> Result<PgPool> {
    let pool = PgPoolOptions::new()
        // node-postgres keeps 10 connections unless DB_POOL_SIZE says otherwise
        .max_connections(int_env("DB_POOL_SIZE", Some(10)).unwrap_or(10) as u32)
        .acquire_timeout(Duration::from_millis(
            int_env("DB_CONNECT_TIMEOUT_MS", Some(30000)).unwrap_or(30000),
        ))
        .connect_with(options()?)
        .await
        .context("Could not connect to the PostgreSQL database")?;
    Ok(pool)
}

/// Seerr's Postgres migrations in order
pub fn migrations() -> Vec<Migration> {
    parse_migrations(MIGRATIONS).0
}

/// Runs the migrations the database hasn't had, in one transaction as TypeORM
/// does, making the migrations table first on a new database
pub async fn prepare(pool: &PgPool) -> Result<()> {
    let list = migrations();
    let mut conn = pool.acquire().await?;
    let exists: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM information_schema.tables WHERE table_schema = current_schema() AND table_name = 'migrations'",
    )
    .fetch_optional(&mut *conn)
    .await?;
    if exists.is_none() {
        sqlx::raw_sql(r#"CREATE TABLE "migrations" ("id" SERIAL NOT NULL, "timestamp" bigint NOT NULL, "name" character varying NOT NULL, CONSTRAINT "PK_8c82d7f526340ab734260ea46be" PRIMARY KEY ("id"))"#)
            .execute(&mut *conn)
            .await?;
    }
    let applied: Vec<String> =
        sqlx::query_scalar(r#"SELECT "name" FROM "migrations" ORDER BY "id""#)
            .fetch_all(&mut *conn)
            .await?;
    let mut pending: Vec<&Migration> = list
        .iter()
        .filter(|m| !applied.iter().any(|a| a == m.name))
        .collect();
    pending.sort_by_key(|m| m.timestamp);
    if !pending.is_empty() {
        let mut tx = conn.begin().await?;
        for m in &pending {
            let in_31_days =
                (chrono::Utc::now().timestamp_millis() + 31 * 24 * 60 * 60 * 1000).to_string();
            let sql = m.sql.replace("{NOW_PLUS_31_DAYS_MS}", &in_31_days);
            sqlx::raw_sql(&sql)
                .execute(&mut *tx)
                .await
                .with_context(|| format!("Migration {} failed", m.name))?;
            sqlx::query(r#"INSERT INTO "migrations"("timestamp", "name") VALUES ($1, $2)"#)
                .bind(m.timestamp)
                .bind(m.name)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        if exists.is_some() {
            tracing::info!(
                "Updated the database from an older version ({} {})",
                pending.len(),
                if pending.len() == 1 {
                    "change"
                } else {
                    "changes"
                }
            );
        } else {
            tracing::info!("Created a new database");
        }
    }
    let applied: Vec<String> =
        sqlx::query_scalar(r#"SELECT "name" FROM "migrations" ORDER BY "id""#)
            .fetch_all(&mut *conn)
            .await?;
    super::warn_if_newer(&applied, &list);
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::db::Db;

    /// Runs against a real server when SEERR_TEST_POSTGRES is set, with the DB_*
    /// settings pointing at an empty database (CI has one)
    #[tokio::test]
    async fn postgres_round_trip() {
        if std::env::var("SEERR_TEST_POSTGRES").is_err() {
            return;
        }
        let pool = super::connect().await.unwrap();
        sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public;")
            .execute(&pool)
            .await
            .unwrap();
        super::prepare(&pool).await.unwrap();
        let n: i64 = sqlx::query_scalar(r#"SELECT COUNT(*) FROM "migrations""#)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n as usize, super::migrations().len());
        // Nothing runs a second time
        super::prepare(&pool).await.unwrap();
        let db = Db::Postgres(pool);

        crate::entity::discover_slider::DiscoverSlider::bootstrap(&db)
            .await
            .unwrap();
        let built_in = db
            .count(
                r#"SELECT COUNT(*) FROM "discover_slider" WHERE "isBuiltIn" = true AND "enabled" = true"#,
                &[],
            )
            .await
            .unwrap();
        assert_eq!(built_in, 12);

        let mut media = crate::entity::media::Media::new("movie", 550);
        crate::entity::save(&db, &mut media).await.unwrap();
        assert!(media.id > 0);
        let found: crate::entity::media::Media =
            crate::entity::find(&db, media.id).await.unwrap().unwrap();
        assert_eq!(found.tmdb_id, 550);
        assert_eq!(found.tvdb_id, None);
        assert_eq!(found.created_at.len(), 23);
        // A value where a NULL was before, in the same statement
        media.tvdb_id = Some(81189);
        crate::entity::save(&db, &mut media).await.unwrap();
        let found: crate::entity::media::Media =
            crate::entity::find(&db, media.id).await.unwrap().unwrap();
        assert_eq!(found.tvdb_id, Some(81189));

        let mut user = crate::user::User {
            email: "Someone@Example.com".into(),
            avatar: "/avatar".into(),
            user_type: 2,
            permissions: 2,
            ..Default::default()
        };
        user.save(&db).await.unwrap();
        let again = crate::user::User::find_by_email(&db, "someone@example.com")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again.id, user.id);
        let session = crate::session::create(&db, user.id, false, false)
            .await
            .unwrap();
        assert_eq!(crate::session::user_id(&db, &session).await, Some(user.id));
        crate::session::destroy_for_user(&db, user.id)
            .await
            .unwrap();
        assert_eq!(crate::session::user_id(&db, &session).await, None);
        assert_eq!(
            db.count(
                r#"SELECT COUNT(*) FROM "media" WHERE "createdAt" <= $1"#,
                &[json!(crate::db::now())],
            )
            .await
            .unwrap(),
            1
        );
    }
}
