//! Seerr's database: SQLite in config/db/db.sqlite3, or PostgreSQL with
//! DB_TYPE=postgres. A new SQLite one gets exactly the tables Seerr's last
//! migration makes, so the original can open it too; older ones get Seerr's
//! migrations, as TypeORM runs them.

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use anyhow::Result;
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};

mod postgres;
mod query;

pub use query::{Db, DbError, Row};

/// DB_TYPE=postgres
pub fn postgres_wanted() -> bool {
    postgres::wanted()
}

const SCHEMA: &str = include_str!("db/schema.sql");

/// Seerr's migrations as TypeORM runs them, for databases from older versions
const MIGRATIONS: &str = include_str!("db/sqlite_migrations.sql");

/// Jellyseerr's migrations, which an Overseerr database is marked as having
/// before the Overseerr merge (overseerrMerge.ts)
pub const JELLYSEERR_MIGRATIONS: [(i64, &str); 12] = [
    (1613379909641, "AddJellyfinUserParams1613379909641"),
    (1613412948344, "ServerTypeEnum1613412948344"),
    (1613670041760, "AddJellyfinDeviceId1613670041760"),
    (1682608634546, "AddWatchlists1682608634546"),
    (1699901142442, "AddBlacklist1699901142442"),
    (1727907530757, "AddUserSettingsStreamingRegion1727907530757"),
    (1734287582736, "AddTelegramMessageThreadId1734287582736"),
    (1734805733535, "AddOverrideRules1734805733535"),
    (1737320080282, "AddBlacklistTagsColumn1737320080282"),
    (1743023610704, "UpdateWebPush1743023610704"),
    (1743107645301, "AddUserAvatarCacheFields1743107645301"),
    (1745492372230, "UpdateWebPush1745492372230"),
];

/// One migration: its name, TypeORM's timestamp (the name's last 13 digits)
/// and its SQL
pub struct Migration {
    pub name: &'static str,
    pub timestamp: i64,
    pub(crate) sql: &'static str,
}

/// Seerr's migrations in order, and the Overseerr merge's own one
pub fn migrations() -> (Vec<Migration>, Migration) {
    let (list, merge) = parse_migrations(MIGRATIONS);
    (list, merge.expect("the merge migration is in the file"))
}

/// The sections of a migrations file: `-- @migration Name` or `-- @merge Name`
fn parse_migrations(text: &'static str) -> (Vec<Migration>, Option<Migration>) {
    let mut list = Vec::new();
    let mut merge = None;
    let mut rest = text;
    while let Some(start) = rest.find("-- @") {
        let after = &rest[start + 4..];
        let line_end = after.find('\n').unwrap_or(after.len());
        let header = &after[..line_end];
        let body_start = (line_end + 1).min(after.len());
        let body_len = after[body_start..]
            .find("\n-- @")
            .map_or(after.len() - body_start, |i| i + 1);
        let sql = &after[body_start..body_start + body_len];
        let (kind, name) = header.split_once(' ').unwrap_or((header, ""));
        let timestamp = name[name.len().saturating_sub(13)..].parse().unwrap_or(0);
        let m = Migration {
            name,
            timestamp,
            sql,
        };
        if kind == "merge" {
            merge = Some(m);
        } else {
            list.push(m);
        }
        rest = &after[body_start + body_len..];
    }
    (list, merge)
}

/// Opens the SQLite file without preparing it, for the Overseerr merge
pub async fn connect(config: &Path) -> Result<SqlitePool> {
    let folder = config.join("db");
    tokio::fs::create_dir_all(&folder).await?;
    let options = SqliteConnectOptions::from_str(&format!(
        "sqlite://{}",
        folder.join("db.sqlite3").display()
    ))?
    .create_if_missing(true)
    .journal_mode(SqliteJournalMode::Wal)
    .foreign_keys(true)
    .busy_timeout(Duration::from_secs(10));
    Ok(SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?)
}

/// Whether the SQLite file has Seerr's migrations table (a new one has nothing)
pub async fn has_migrations_table(db: &SqlitePool) -> Result<bool> {
    Ok(
        sqlx::query("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'migrations'")
            .fetch_optional(db)
            .await?
            .is_some(),
    )
}

/// Runs the migrations of `list` the database hasn't had, as Seerr does at
/// startup: foreign keys off, all of them in one transaction (TypeORM's
/// default), each recorded in the migrations table. Returns how many ran.
pub async fn run_pending(db: &SqlitePool, list: &[&Migration]) -> Result<usize> {
    let mut conn = db.acquire().await?;
    sqlx::raw_sql(r#"CREATE TABLE IF NOT EXISTS "migrations" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "timestamp" bigint NOT NULL, "name" varchar NOT NULL)"#)
        .execute(&mut *conn)
        .await?;
    let applied: Vec<String> = sqlx::query_scalar("SELECT name FROM migrations")
        .fetch_all(&mut *conn)
        .await?;
    let mut pending: Vec<&&Migration> = list
        .iter()
        .filter(|m| !applied.iter().any(|a| a == m.name))
        .collect();
    if pending.is_empty() {
        return Ok(0);
    }
    pending.sort_by_key(|m| m.timestamp);
    sqlx::raw_sql("PRAGMA foreign_keys = OFF")
        .execute(&mut *conn)
        .await?;
    sqlx::raw_sql("BEGIN TRANSACTION")
        .execute(&mut *conn)
        .await?;
    let mut result = Ok(());
    for m in &pending {
        let in_31_days = (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000
            + 31 * 24 * 60 * 60 * 1000)
            .to_string();
        let sql = m.sql.replace("{NOW_PLUS_31_DAYS_MS}", &in_31_days);
        let ran = async {
            sqlx::raw_sql(&sql).execute(&mut *conn).await?;
            sqlx::query(r#"INSERT INTO "migrations"("timestamp", "name") VALUES ($1, $2)"#)
                .bind(m.timestamp)
                .bind(m.name)
                .execute(&mut *conn)
                .await?;
            Ok::<_, sqlx::Error>(())
        }
        .await;
        if let Err(e) = ran {
            result = Err(anyhow::anyhow!("Migration {} failed: {e}", m.name));
            break;
        }
    }
    let end = if result.is_ok() { "COMMIT" } else { "ROLLBACK" };
    let finished = sqlx::raw_sql(end).execute(&mut *conn).await;
    sqlx::raw_sql("PRAGMA foreign_keys = ON")
        .execute(&mut *conn)
        .await?;
    result?;
    finished?;
    Ok(pending.len())
}

/// The newest of Seerr's database migrations this version knows
pub const LAST_MIGRATION: &str = "AddBooks1797537600000";

/// Opens the database Seerr is set to use and brings it up to date
pub async fn open(config: &Path) -> Result<Db> {
    if postgres::wanted() {
        WHOLE_SECONDS.store(false, std::sync::atomic::Ordering::Relaxed);
        let pool = postgres::connect().await?;
        postgres::prepare(&pool).await?;
        return Ok(Db::Postgres(pool));
    }
    let folder = config.join("db");
    tokio::fs::create_dir_all(&folder).await?;
    let options = SqliteConnectOptions::from_str(&format!(
        "sqlite://{}",
        folder.join("db.sqlite3").display()
    ))?
    .create_if_missing(true)
    .journal_mode(SqliteJournalMode::Wal)
    .foreign_keys(true)
    .busy_timeout(Duration::from_secs(10));
    let options = if postgres::bool_env("DB_LOG_QUERIES", false) {
        sqlx::ConnectOptions::log_statements(options, log::LevelFilter::Info)
    } else {
        sqlx::ConnectOptions::log_statements(options, log::LevelFilter::Off)
    };
    let db = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    prepare(&db).await?;
    Ok(Db::Sqlite(db))
}

/// A database that lives in memory, for tests
#[cfg(test)]
pub async fn memory() -> Db {
    let options = SqliteConnectOptions::from_str("sqlite::memory:")
        .unwrap()
        .foreign_keys(true);
    let db = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    prepare(&db).await.unwrap();
    Db::Sqlite(db)
}

async fn prepare(db: &SqlitePool) -> Result<()> {
    if !has_migrations_table(db).await? {
        sqlx::raw_sql(SCHEMA).execute(db).await?;
        tracing::info!("Created a new database");
        return Ok(());
    }

    let (list, _) = migrations();
    let all: Vec<&Migration> = list.iter().collect();
    let ran = run_pending(db, &all).await?;
    if ran > 0 {
        tracing::info!(
            "Updated the database from an older version ({ran} {})",
            if ran == 1 { "change" } else { "changes" }
        );
    }

    let applied: Vec<String> = sqlx::query_scalar("SELECT name FROM migrations ORDER BY id")
        .fetch_all(db)
        .await?;
    warn_if_newer(&applied, &list);
    Ok(())
}

/// A database from a newer version of Seerr: it works, but may have more than
/// this version reads
fn warn_if_newer(applied: &[String], list: &[Migration]) {
    // Only those after the last one this version knows: Overseerr's own and the
    // merge's are older and expected
    let last = list.iter().map(|m| m.timestamp).max().unwrap_or(0);
    if let Some(newer) = applied.iter().find(|a| {
        !list.iter().any(|m| m.name == a.as_str())
            && a[a.len().saturating_sub(13)..]
                .parse::<i64>()
                .is_ok_and(|t| t > last)
    }) {
        tracing::warn!(
            migration = newer.as_str(),
            "The database has changes from a newer version of Seerr. Some of them may not be used."
        );
    }
}

/// Whether times stamped now have whole seconds: SQLite's datetime('now'),
/// which Seerr's created and updated times come from there. Postgres keeps
/// the fraction (its now()), so it is turned off for Postgres.
static WHOLE_SECONDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Time now as Seerr stores it: `2026-12-17 21:04:46` in SQLite, with
/// milliseconds in Postgres
pub fn now() -> String {
    let t = time::OffsetDateTime::now_utc();
    if WHOLE_SECONDS.load(std::sync::atomic::Ordering::Relaxed) {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            t.year(),
            t.month() as u8,
            t.day(),
            t.hour(),
            t.minute(),
            t.second()
        )
    } else {
        format_time(t)
    }
}

pub fn format_time(now: time::OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        now.year(),
        now.month() as u8,
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond()
    )
}

/// The time now as JavaScript's toISOString: `2026-12-17T21:04:46.000Z`
pub fn iso_now() -> String {
    iso(&format_time(time::OffsetDateTime::now_utc()))
}

/// Time from the database, as Seerr sends it: `2026-12-17T21:04:46.000Z`
pub fn iso(stored: &str) -> String {
    let (date, time) = stored
        .split_once([' ', 'T'])
        .unwrap_or((stored, "00:00:00"));
    let time = time.trim_end_matches('Z');
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "000"));
    let fraction: String = fraction.chars().chain("000".chars()).take(3).collect();
    format!("{date}T{clock}.{fraction}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn new_database_matches_seerr() {
        let db = pool(memory().await);
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM migrations")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, 58);
        prepare(&db).await.unwrap();
    }

    fn pool(db: Db) -> SqlitePool {
        match db {
            Db::Sqlite(p) => p,
            Db::Postgres(_) => unreachable!("tests use SQLite"),
        }
    }

    async fn tables(db: &SqlitePool) -> Vec<(String, String)> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .fetch_all(db)
        .await
        .unwrap();
        rows.into_iter()
            .map(|(n, sql)| {
                let sql = sql.unwrap_or_default();
                (n, sql.split_whitespace().collect::<Vec<_>>().join(" "))
            })
            .collect()
    }

    #[tokio::test]
    async fn migrations_make_the_tables_of_a_new_database() {
        let options = SqliteConnectOptions::from_str("sqlite::memory:").unwrap();
        let old = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        let (list, merge) = migrations();
        assert_eq!(list.len(), 58);
        assert_eq!(merge.name, "SeerrMigration1759769291608");
        assert_eq!(list.last().map(|m| m.name), Some(LAST_MIGRATION));
        let all: Vec<&Migration> = list.iter().collect();
        assert_eq!(run_pending(&old, &all).await.unwrap(), 58);
        assert_eq!(run_pending(&old, &all).await.unwrap(), 0);
        assert_eq!(tables(&old).await, tables(&pool(memory().await)).await);
    }

    #[test]
    fn dates_are_sent_like_seerr() {
        assert_eq!(iso("2026-12-17 21:04:46"), "2026-12-17T21:04:46.000Z");
        assert_eq!(iso("2026-12-17 21:04:46.5"), "2026-12-17T21:04:46.500Z");
        assert_eq!(iso(&now()).len(), 24);
    }
}
