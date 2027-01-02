//! Running SQL on either database. Queries are written once, with `$1`-style
//! values as both databases take them; rows come back as JSON objects with
//! Seerr's column names, so the rest of the program reads them the same way.

use std::borrow::Cow;
use std::sync::LazyLock;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use regex::Regex;
use serde_json::{Map, Value};
use sqlx::postgres::{PgArgumentBuffer, PgArguments, PgPool, PgRow, PgTypeInfo, Postgres};
use sqlx::sqlite::{SqliteArguments, SqlitePool, SqliteRow};
use sqlx::{Column, Row as _, Sqlite, TypeInfo, ValueRef};

/// The database: SQLite in the config folder, or PostgreSQL with DB_TYPE=postgres
#[derive(Clone, Debug)]
pub enum Db {
    Sqlite(SqlitePool),
    Postgres(PgPool),
}

/// A row as Seerr's columns and their values
pub type Row = Map<String, Value>;

/// A database error, worded as Seerr's drivers word it: node-sqlite3 puts the
/// SQLite code name first (`SQLITE_CONSTRAINT: UNIQUE constraint failed: ...`),
/// node-postgres gives the server's message alone
#[derive(Debug)]
pub struct DbError(pub sqlx::Error);

impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            sqlx::Error::Database(e) => match e.try_downcast_ref::<sqlx::sqlite::SqliteError>() {
                Some(_) => {
                    let code = e.code().and_then(|c| c.parse::<i32>().ok()).unwrap_or(1);
                    write!(f, "{}: {}", sqlite_code_name(code & 0xff), e.message())
                }
                None => f.write_str(e.message()),
            },
            other => write!(f, "{other}"),
        }
    }
}

impl std::error::Error for DbError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

impl From<sqlx::Error> for DbError {
    fn from(e: sqlx::Error) -> Self {
        DbError(e)
    }
}

/// SQLite's primary result codes by name
fn sqlite_code_name(code: i32) -> &'static str {
    const NAMES: [&str; 29] = [
        "SQLITE_OK",
        "SQLITE_ERROR",
        "SQLITE_INTERNAL",
        "SQLITE_PERM",
        "SQLITE_ABORT",
        "SQLITE_BUSY",
        "SQLITE_LOCKED",
        "SQLITE_NOMEM",
        "SQLITE_READONLY",
        "SQLITE_INTERRUPT",
        "SQLITE_IOERR",
        "SQLITE_CORRUPT",
        "SQLITE_NOTFOUND",
        "SQLITE_FULL",
        "SQLITE_CANTOPEN",
        "SQLITE_PROTOCOL",
        "SQLITE_EMPTY",
        "SQLITE_SCHEMA",
        "SQLITE_TOOBIG",
        "SQLITE_CONSTRAINT",
        "SQLITE_MISMATCH",
        "SQLITE_MISUSE",
        "SQLITE_NOLFS",
        "SQLITE_AUTH",
        "SQLITE_FORMAT",
        "SQLITE_RANGE",
        "SQLITE_NOTADB",
        "SQLITE_NOTICE",
        "SQLITE_WARNING",
    ];
    NAMES.get(code as usize).copied().unwrap_or("SQLITE_ERROR")
}

type SqliteQuery<'q> = sqlx::query::Query<'q, Sqlite, SqliteArguments<'q>>;
type PgQuery<'q> = sqlx::query::Query<'q, Postgres, PgArguments>;

/// A NULL whose type Postgres works out from where it goes, as a JavaScript
/// null does in TypeORM (a typed NULL would not fit every column). Queries on
/// Postgres are not kept prepared: the same SQL can come with a NULL one time
/// and a value the next, and a kept statement would hold the first types.
struct UntypedNull;

impl sqlx::Type<Postgres> for UntypedNull {
    fn type_info() -> PgTypeInfo {
        PgTypeInfo::with_oid(sqlx::postgres::types::Oid(0))
    }
}

impl sqlx::Encode<'_, Postgres> for UntypedNull {
    fn encode_by_ref(
        &self,
        _buf: &mut PgArgumentBuffer,
    ) -> Result<sqlx::encode::IsNull, sqlx::error::BoxDynError> {
        Ok(sqlx::encode::IsNull::Yes)
    }
}

/// Times as Seerr keeps them in text: `2026-12-17 21:04:46.000`, or ISO with Z
static DATE_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}(:\d{2}(\.\d{1,9})?)?(Z|[+-]\d{2}(:?\d{2})?)?$")
        .expect("valid")
});

/// A time in text as a UTC time, for Postgres's timestamp columns
pub fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    if !DATE_TIME.is_match(text) {
        return None;
    }
    let t = text.replace('T', " ");
    if let Ok(d) = DateTime::parse_from_rfc3339(&text.replace(' ', "T")) {
        return Some(d.with_timezone(&Utc));
    }
    let naive = t.trim_end_matches('Z');
    for format in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(n) = NaiveDateTime::parse_from_str(naive, format) {
            return Some(n.and_utc());
        }
    }
    None
}

fn format_naive(n: NaiveDateTime) -> String {
    n.format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

fn bind_sqlite<'q>(query: SqliteQuery<'q>, value: &Value) -> SqliteQuery<'q> {
    match value {
        Value::Null => query.bind(None::<String>),
        Value::Bool(b) => query.bind(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => query.bind(i),
            None => query.bind(n.as_f64()),
        },
        Value::String(s) => query.bind(s.clone()),
        other => query.bind(other.to_string()),
    }
}

fn bind_pg<'q>(query: PgQuery<'q>, value: &Value) -> PgQuery<'q> {
    match value {
        Value::Null => query.bind(UntypedNull),
        Value::Bool(b) => query.bind(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => query.bind(i),
            None => query.bind(n.as_f64()),
        },
        Value::String(s) => match parse_time(s) {
            Some(t) => query.bind(t),
            None => query.bind(s.clone()),
        },
        other => query.bind(other.to_string()),
    }
}

/// SQLite's SQL as Postgres takes it. Queries are written for SQLite; the few
/// words Postgres spells differently are changed here.
pub fn for_postgres(sql: &str) -> Cow<'_, str> {
    if sql.contains("datetime('now')") {
        Cow::Owned(sql.replace("datetime('now')", "now()"))
    } else {
        Cow::Borrowed(sql)
    }
}

/// A SQLite row: values by their column's declared type, as sqlx read them
/// before (booleans as true/false, text in number columns as numbers)
fn sqlite_row(row: &SqliteRow) -> Row {
    let mut out = Map::new();
    for column in row.columns() {
        let i = column.ordinal();
        let declared = column.type_info().name().to_ascii_uppercase();
        let Ok(raw) = row.try_get_raw(i) else {
            out.insert(column.name().to_string(), Value::Null);
            continue;
        };
        if raw.is_null() {
            out.insert(column.name().to_string(), Value::Null);
            continue;
        }
        let stored = raw.type_info().name().to_ascii_uppercase();
        let as_text = || row.try_get::<String, _>(i).unwrap_or_default();
        let value = match declared.as_str() {
            "BOOLEAN" => Value::Bool(row.try_get::<i64, _>(i).unwrap_or(0) != 0),
            "INTEGER" | "BIGINT" | "INT4" | "INT8" if stored == "TEXT" => {
                let text = as_text();
                let trimmed = text.trim();
                trimmed
                    .parse::<i64>()
                    .map(Value::from)
                    .or_else(|_| trimmed.parse::<f64>().map(|f| Value::from(f as i64)))
                    .unwrap_or(Value::from(0))
            }
            "TEXT" | "DATETIME" | "DATE" | "TIME" if stored == "INTEGER" || stored == "REAL" => {
                match row.try_get::<f64, _>(i) {
                    Ok(f) if f.fract() == 0.0 => Value::from((f as i64).to_string()),
                    Ok(f) => Value::from(f.to_string()),
                    Err(_) => Value::from(as_text()),
                }
            }
            _ => match stored.as_str() {
                "INTEGER" => Value::from(row.try_get::<i64, _>(i).unwrap_or(0)),
                "REAL" => serde_json::Number::from_f64(row.try_get::<f64, _>(i).unwrap_or(0.0))
                    .map(Value::Number)
                    .unwrap_or(Value::Null),
                "BLOB" => Value::from(
                    String::from_utf8_lossy(&row.try_get::<Vec<u8>, _>(i).unwrap_or_default())
                        .into_owned(),
                ),
                _ => Value::from(as_text()),
            },
        };
        out.insert(column.name().to_string(), value);
    }
    out
}

/// A Postgres row: times as Seerr keeps them in SQLite (UTC, with milliseconds)
fn pg_row(row: &PgRow) -> Row {
    let mut out = Map::new();
    for column in row.columns() {
        let i = column.ordinal();
        let null = row.try_get_raw(i).map(|r| r.is_null()).unwrap_or(true);
        if null {
            out.insert(column.name().to_string(), Value::Null);
            continue;
        }
        let value = match column.type_info().name() {
            "BOOL" => row.try_get::<bool, _>(i).map(Value::from).ok(),
            "INT2" => row.try_get::<i16, _>(i).map(Value::from).ok(),
            "INT4" => row.try_get::<i32, _>(i).map(Value::from).ok(),
            "INT8" => row.try_get::<i64, _>(i).map(Value::from).ok(),
            "FLOAT4" => row.try_get::<f32, _>(i).map(|f| Value::from(f as f64)).ok(),
            "FLOAT8" => row.try_get::<f64, _>(i).map(Value::from).ok(),
            "TIMESTAMPTZ" => row
                .try_get::<DateTime<Utc>, _>(i)
                .map(|t| Value::from(format_naive(t.naive_utc())))
                .ok(),
            "TIMESTAMP" => row
                .try_get::<NaiveDateTime, _>(i)
                .map(|t| Value::from(format_naive(t)))
                .ok(),
            "DATE" => row
                .try_get::<NaiveDate, _>(i)
                .map(|d| Value::from(d.format("%Y-%m-%d").to_string()))
                .ok(),
            _ => row.try_get::<String, _>(i).map(Value::from).ok(),
        };
        out.insert(column.name().to_string(), value.unwrap_or(Value::Null));
    }
    out
}

impl Db {
    pub fn is_postgres(&self) -> bool {
        matches!(self, Db::Postgres(_))
    }

    /// All rows of a query
    pub async fn rows(&self, sql: &str, values: &[Value]) -> Result<Vec<Row>, DbError> {
        match self {
            Db::Sqlite(pool) => {
                let mut q = sqlx::query(sql);
                for v in values {
                    q = bind_sqlite(q, v);
                }
                Ok(q.fetch_all(pool).await?.iter().map(sqlite_row).collect())
            }
            Db::Postgres(pool) => {
                let sql = for_postgres(sql);
                let mut q = sqlx::query(&sql).persistent(false);
                for v in values {
                    q = bind_pg(q, v);
                }
                Ok(q.fetch_all(pool).await?.iter().map(pg_row).collect())
            }
        }
    }

    /// The first row of a query, if any
    pub async fn row(&self, sql: &str, values: &[Value]) -> Result<Option<Row>, DbError> {
        match self {
            Db::Sqlite(pool) => {
                let mut q = sqlx::query(sql);
                for v in values {
                    q = bind_sqlite(q, v);
                }
                Ok(q.fetch_optional(pool).await?.as_ref().map(sqlite_row))
            }
            Db::Postgres(pool) => {
                let sql = for_postgres(sql);
                let mut q = sqlx::query(&sql).persistent(false);
                for v in values {
                    q = bind_pg(q, v);
                }
                Ok(q.fetch_optional(pool).await?.as_ref().map(pg_row))
            }
        }
    }

    /// The first value of the first row, if any
    pub async fn value(&self, sql: &str, values: &[Value]) -> Result<Option<Value>, DbError> {
        Ok(self
            .row(sql, values)
            .await?
            .and_then(|r| r.into_iter().next().map(|(_, v)| v)))
    }

    /// A count or other whole number from a query (0 when there is none)
    pub async fn count(&self, sql: &str, values: &[Value]) -> Result<i64, DbError> {
        Ok(match self.value(sql, values).await? {
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
            Some(Value::String(s)) => s.parse().unwrap_or(0),
            _ => 0,
        })
    }

    /// Runs a statement; returns how many rows it changed
    pub async fn execute(&self, sql: &str, values: &[Value]) -> Result<u64, DbError> {
        match self {
            Db::Sqlite(pool) => {
                let mut q = sqlx::query(sql);
                for v in values {
                    q = bind_sqlite(q, v);
                }
                Ok(q.execute(pool).await?.rows_affected())
            }
            Db::Postgres(pool) => {
                let sql = for_postgres(sql);
                let mut q = sqlx::query(&sql).persistent(false);
                for v in values {
                    q = bind_pg(q, v);
                }
                Ok(q.execute(pool).await?.rows_affected())
            }
        }
    }

    /// Runs an INSERT and returns the new row's id
    pub async fn insert(&self, sql: &str, values: &[Value]) -> Result<i64, DbError> {
        match self {
            Db::Sqlite(pool) => {
                let mut q = sqlx::query(sql);
                for v in values {
                    q = bind_sqlite(q, v);
                }
                Ok(q.execute(pool).await?.last_insert_rowid())
            }
            Db::Postgres(pool) => {
                let sql = format!(r#"{} RETURNING "id""#, for_postgres(sql));
                let mut q = sqlx::query(&sql).persistent(false);
                for v in values {
                    q = bind_pg(q, v);
                }
                let row = q.fetch_one(pool).await?;
                Ok(match pg_row(&row).get("id") {
                    Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
                    _ => 0,
                })
            }
        }
    }

    /// Runs statements without values, several at once
    pub async fn batch(&self, sql: &str) -> Result<(), DbError> {
        match self {
            Db::Sqlite(pool) => Ok(sqlx::raw_sql(sql).execute(pool).await.map(|_| ())?),
            Db::Postgres(pool) => Ok(sqlx::raw_sql(&for_postgres(sql))
                .execute(pool)
                .await
                .map(|_| ())?),
        }
    }

    pub async fn close(&self) {
        match self {
            Db::Sqlite(pool) => pool.close().await,
            Db::Postgres(pool) => pool.close().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_in_text_become_utc_times() {
        let t = parse_time("2026-12-17 21:04:46.123").unwrap();
        assert_eq!(t.to_rfc3339(), "2026-12-17T21:04:46.123+00:00");
        assert!(parse_time("2026-12-17T21:04:46.000Z").is_some());
        assert!(
            parse_time("2026-12-17T22:04:46+01:00").unwrap()
                == parse_time("2026-12-17 21:04:46").unwrap()
        );
        assert!(parse_time("not a time").is_none());
        assert!(parse_time("2026-12-17").is_none());
    }

    #[test]
    fn postgres_spelling() {
        assert_eq!(
            for_postgres(r#"UPDATE "media" SET "updatedAt" = datetime('now')"#),
            r#"UPDATE "media" SET "updatedAt" = now()"#
        );
    }
}
