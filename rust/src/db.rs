//! Seerr's own SQLite database, in config/db/db.sqlite3. A new one gets exactly the
//! tables Seerr's last migration makes, so the original can open it too.

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use anyhow::{Result, bail};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};

const SCHEMA: &str = include_str!("db/schema.sql");

/// The newest of Seerr's database migrations this version knows
pub const LAST_MIGRATION: &str = "AddBooks1797537600000";

pub type Db = SqlitePool;

pub async fn open(config: &Path) -> Result<Db> {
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
    let db = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    prepare(&db).await?;
    Ok(db)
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
    db
}

async fn prepare(db: &Db) -> Result<()> {
    let has_tables =
        sqlx::query("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'migrations'")
            .fetch_optional(db)
            .await?
            .is_some();
    if !has_tables {
        sqlx::raw_sql(SCHEMA).execute(db).await?;
        tracing::info!("Created a new database");
        return Ok(());
    }

    let applied: Vec<String> = sqlx::query("SELECT name FROM migrations ORDER BY id")
        .fetch_all(db)
        .await?
        .iter()
        .map(|r| r.get("name"))
        .collect();
    let known: Vec<&str> = SCHEMA
        .lines()
        .filter(|l| l.starts_with('(') && l.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
        .filter_map(|l| l.split(", '").nth(1))
        .map(|rest| rest.trim_end_matches([')', ',', ';', '\'']))
        .collect();

    if !applied.iter().any(|m| m == LAST_MIGRATION) {
        let missing: Vec<&&str> = known
            .iter()
            .filter(|k| !applied.iter().any(|a| a == *k))
            .collect();
        bail!(
            "This database is from an older version of Seerr and needs {} changes this version cannot make yet. Start the original Seerr once to update it.",
            missing.len()
        );
    }
    if let Some(newer) = applied.iter().find(|a| !known.contains(&a.as_str())) {
        tracing::warn!(
            migration = newer.as_str(),
            "The database has changes from a newer version of Seerr. Some of them may not be used."
        );
    }
    Ok(())
}

/// Time as Seerr stores it in SQLite: `2026-12-17 21:04:46.000`
pub fn now() -> String {
    format_time(time::OffsetDateTime::now_utc())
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
    iso(&now())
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
        let db = memory().await;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM migrations")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count, 58);
        prepare(&db).await.unwrap();
    }

    #[test]
    fn dates_are_sent_like_seerr() {
        assert_eq!(iso("2026-12-17 21:04:46"), "2026-12-17T21:04:46.000Z");
        assert_eq!(iso("2026-12-17 21:04:46.5"), "2026-12-17T21:04:46.500Z");
        assert_eq!(iso(&now()).len(), 24);
    }
}
