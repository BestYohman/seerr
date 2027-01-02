//! Seerr's tables as Rust types. Each type has exactly the table's columns, with
//! their names; reading and writing is shared here.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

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

pub trait Entity: Serialize + DeserializeOwned + Send + Unpin + Clone {
    const TABLE: &'static str;
    fn id(&self) -> i64;
    fn set_id(&mut self, id: i64);
}

/// A row read as `T` (its fields are the table's columns)
pub fn from_row<T: Entity>(row: db::Row) -> anyhow::Result<T> {
    serde_json::from_value(Value::Object(row))
        .map_err(|e| anyhow::anyhow!("A row of {} could not be read: {e}", T::TABLE))
}

/// Runs a query with values and reads rows as `T`
pub async fn select<T: Entity>(db: &Db, sql: &str, values: &[Value]) -> anyhow::Result<Vec<T>> {
    db.rows(sql, values)
        .await?
        .into_iter()
        .map(from_row)
        .collect()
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

/// Writes the columns of a row to its table: an UPDATE when a row with its id
/// exists, otherwise an INSERT (with the id when it has one). Returns the id.
pub async fn write_columns(
    db: &Db,
    table: &str,
    id: i64,
    columns: &Map<String, Value>,
) -> anyhow::Result<i64> {
    let exists = id > 0
        && db
            .row(
                &format!(r#"SELECT 1 FROM "{table}" WHERE "id" = $1"#),
                &[Value::from(id)],
            )
            .await?
            .is_some();
    let names: Vec<&String> = columns.keys().filter(|k| k.as_str() != "id").collect();
    let mut values: Vec<Value> = names.iter().map(|n| columns[n.as_str()].clone()).collect();
    if exists {
        let sets: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(i, c)| format!(r#""{c}" = ${}"#, i + 1))
            .collect();
        values.push(Value::from(id));
        db.execute(
            &format!(
                r#"UPDATE "{table}" SET {} WHERE "id" = ${}"#,
                sets.join(", "),
                names.len() + 1
            ),
            &values,
        )
        .await?;
        return Ok(id);
    }
    let mut cols: Vec<String> = names.iter().map(|c| format!(r#""{c}""#)).collect();
    let mut marks: Vec<String> = (1..=names.len()).map(|i| format!("${i}")).collect();
    if id > 0 {
        cols.push(r#""id""#.into());
        marks.push(format!("${}", names.len() + 1));
        values.push(Value::from(id));
    }
    let new_id = db
        .insert(
            &format!(
                r#"INSERT INTO "{table}" ({}) VALUES ({})"#,
                cols.join(", "),
                marks.join(", ")
            ),
            &values,
        )
        .await?;
    Ok(if id > 0 { id } else { new_id })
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
    if let Some(created) = columns.get_mut("createdAt")
        && created.as_str().is_none_or(str::is_empty)
    {
        *created = now.clone();
    }
    let id = write_columns(db, T::TABLE, row.id(), &columns).await?;
    row.set_id(id);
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
    db.execute(
        &format!(r#"DELETE FROM "{}" WHERE "id" = $1"#, T::TABLE),
        &[Value::from(id)],
    )
    .await?;
    Ok(())
}

pub async fn count(db: &Db, sql: &str, values: &[Value]) -> anyhow::Result<i64> {
    Ok(db.count(sql, values).await?)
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
