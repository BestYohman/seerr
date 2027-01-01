//! Seerr's tables as Rust types. Each type has exactly the table's columns, with
//! their names; reading and writing is shared here.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use sqlx::sqlite::{SqliteArguments, SqliteRow};
use sqlx::{FromRow, Sqlite};

use crate::db::{self, Db};

pub mod blocklist;
pub mod book;
pub mod discover_slider;
pub mod issue;
pub mod media;
pub mod media_request;
pub mod override_rule;
pub mod push_subscription;
pub mod season;
pub mod watchlist;

pub trait Entity:
    for<'r> FromRow<'r, SqliteRow> + Serialize + DeserializeOwned + Send + Unpin + Clone
{
    const TABLE: &'static str;
    fn id(&self) -> i64;
    fn set_id(&mut self, id: i64);
}

type Query<'q> = sqlx::query::Query<'q, Sqlite, SqliteArguments<'q>>;

pub fn bind<'q>(query: Query<'q>, value: &Value) -> Query<'q> {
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

/// Runs a query with values and reads rows as `T`
pub async fn select<T: Entity>(db: &Db, sql: &str, values: &[Value]) -> anyhow::Result<Vec<T>> {
    let mut query = sqlx::query(sql);
    for v in values {
        query = bind(query, v);
    }
    let rows = query.fetch_all(db).await?;
    Ok(rows.iter().map(T::from_row).collect::<Result<_, _>>()?)
}

pub async fn find<T: Entity>(db: &Db, id: i64) -> anyhow::Result<Option<T>> {
    let sql = format!(r#"SELECT * FROM "{}" WHERE "id" = $1"#, T::TABLE);
    Ok(select::<T>(db, &sql, &[Value::from(id)])
        .await?
        .into_iter()
        .next())
}

/// Rows where the condition holds, e.g. `r#""mediaId" = $1"#`
pub async fn find_where<T: Entity>(
    db: &Db,
    condition: &str,
    values: &[Value],
) -> anyhow::Result<Vec<T>> {
    let sql = format!(r#"SELECT * FROM "{}" WHERE {condition}"#, T::TABLE);
    select(db, &sql, values).await
}

pub async fn find_one<T: Entity>(
    db: &Db,
    condition: &str,
    values: &[Value],
) -> anyhow::Result<Option<T>> {
    let sql = format!(r#"SELECT * FROM "{}" WHERE {condition} LIMIT 1"#, T::TABLE);
    Ok(select::<T>(db, &sql, values).await?.into_iter().next())
}

/// Adds the row, or writes every column of an existing one. Keeps createdAt and
/// sets updatedAt, as TypeORM does.
pub async fn save<T: Entity>(db: &Db, row: &mut T) -> anyhow::Result<()> {
    let Value::Object(mut columns) = serde_json::to_value(&*row)? else {
        anyhow::bail!("{} is not a row", T::TABLE);
    };
    let now = Value::String(db::now());
    if columns.contains_key("updatedAt") {
        columns.insert("updatedAt".into(), now.clone());
    }
    if let Some(created) = columns.get_mut("createdAt") {
        if created.as_str().is_none_or(str::is_empty) {
            *created = now.clone();
        }
    }
    let id = row.id();
    columns.shift_remove("id");
    let exists = id > 0
        && sqlx::query(&format!(r#"SELECT 1 FROM "{}" WHERE "id" = $1"#, T::TABLE))
            .bind(id)
            .fetch_optional(db)
            .await?
            .is_some();
    let names: Vec<&String> = columns.keys().collect();
    let sql = if exists {
        let sets: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(i, c)| format!(r#""{c}" = ${}"#, i + 1))
            .collect();
        format!(
            r#"UPDATE "{}" SET {} WHERE "id" = ${}"#,
            T::TABLE,
            sets.join(", "),
            names.len() + 1
        )
    } else {
        let mut cols: Vec<String> = names.iter().map(|c| format!(r#""{c}""#)).collect();
        let mut marks: Vec<String> = (1..=names.len()).map(|i| format!("${i}")).collect();
        if id > 0 {
            cols.push(r#""id""#.into());
            marks.push(format!("${}", names.len() + 1));
        }
        format!(
            r#"INSERT INTO "{}" ({}) VALUES ({})"#,
            T::TABLE,
            cols.join(", "),
            marks.join(", ")
        )
    };
    let mut query = sqlx::query(&sql);
    for v in columns.values() {
        query = bind(query, v);
    }
    if id > 0 {
        query = query.bind(id);
    }
    let result = query.execute(db).await?;
    if !exists && id <= 0 {
        row.set_id(result.last_insert_rowid());
    }
    // Keep the times in the value too
    let mut written = serde_json::to_value(&*row)?;
    if let Some(u) = columns.get("updatedAt") {
        written["updatedAt"] = u.clone();
    }
    if let Some(c) = columns.get("createdAt") {
        written["createdAt"] = c.clone();
    }
    written["id"] = Value::from(row.id());
    *row = serde_json::from_value(written)?;
    Ok(())
}

pub async fn delete<T: Entity>(db: &Db, id: i64) -> anyhow::Result<()> {
    sqlx::query(&format!(r#"DELETE FROM "{}" WHERE "id" = $1"#, T::TABLE))
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn count(db: &Db, sql: &str, values: &[Value]) -> anyhow::Result<i64> {
    let mut query = sqlx::query_scalar::<_, i64>(sql);
    for v in values {
        query = match v {
            Value::Null => query.bind(None::<String>),
            Value::Bool(b) => query.bind(*b),
            Value::Number(n) => match n.as_i64() {
                Some(i) => query.bind(i),
                None => query.bind(n.as_f64()),
            },
            Value::String(s) => query.bind(s.clone()),
            other => query.bind(other.to_string()),
        };
    }
    Ok(query.fetch_one(db).await?)
}

/// A row as JSON the way Seerr sends it: dates in ISO form, JSON columns parsed
pub fn to_json<T: Serialize>(row: &T, dates: &[&str], json_columns: &[&str]) -> Map<String, Value> {
    let Ok(Value::Object(mut m)) = serde_json::to_value(row) else {
        return Map::new();
    };
    for d in dates {
        if let Some(Value::String(s)) = m.get(*d) {
            let iso = db::iso(s);
            m.insert(d.to_string(), Value::String(iso));
        }
    }
    for j in json_columns {
        if let Some(Value::String(s)) = m.get(*j) {
            let parsed = serde_json::from_str(s).unwrap_or(Value::Null);
            m.insert(j.to_string(), parsed);
        }
    }
    m
}

/// `($1, $2, ...)` for a list, starting at `first`
pub fn placeholders(first: usize, count: usize) -> String {
    let list: Vec<String> = (first..first + count).map(|i| format!("${i}")).collect();
    format!("({})", list.join(", "))
}

macro_rules! entity {
    ($type:ty, $table:literal) => {
        impl $crate::entity::Entity for $type {
            const TABLE: &'static str = $table;
            fn id(&self) -> i64 {
                self.id
            }
            fn set_id(&mut self, id: i64) {
                self.id = id;
            }
        }
    };
}
pub(crate) use entity;
