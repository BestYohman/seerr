//! Seerr's Overseerr merge (overseerrMerge.ts): an Overseerr config folder is
//! taken over once, before anything else. Its settings have no media server
//! type; its database is marked as having Jellyseerr's migrations, gets
//! Seerr's own merge migration and the others it lacks, and has old values fixed.

use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::db;

/// JavaScript's truthiness, for the media server type in settings.json
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Runs the merge when the settings come from Overseerr. Returns whether it ran.
pub async fn check(config: &Path) -> Result<bool> {
    let path = config.join("settings.json");
    let text = match tokio::fs::read_to_string(&path).await {
        Ok(t) => t,
        // A new install: Seerr writes its defaults, which name a media server type
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).context("settings.json could not be read"),
    };
    let mut data: Value = serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON", path.display()))?;
    if truthy(&data["main"]["mediaServerType"]) {
        return Ok(false);
    }

    // Overseerr only ever kept SQLite; with Postgres only the settings change
    let pool = if db::postgres_wanted() {
        None
    } else {
        Some(db::connect(config).await?)
    };
    let result = merge(pool.as_ref(), &mut data, &path).await;
    if let Some(pool) = pool {
        pool.close().await;
    }
    result?;
    tracing::info!(
        label = "Seerr Migration",
        "Yeah! Overseerr to Seerr migration completed successfully!"
    );
    Ok(true)
}

async fn merge(pool: Option<&SqlitePool>, data: &mut Value, path: &Path) -> Result<()> {
    if let Some(pool) = pool {
        database(pool).await?;
    }
    settings(data, path).await
}

async fn database(pool: &SqlitePool) -> Result<()> {
    if db::has_migrations_table(pool).await? {
        // Marked as done so they don't run on Overseerr's tables
        let values: Vec<String> = db::JELLYSEERR_MIGRATIONS
            .iter()
            .map(|(timestamp, name)| format!("({timestamp}, '{name}')"))
            .collect();
        if let Err(e) = sqlx::raw_sql(&format!(
            "INSERT INTO migrations (timestamp,name) VALUES {}",
            values.join(", ")
        ))
        .execute(pool)
        .await
        {
            tracing::error!(
                label = "Seerr Migration",
                error = e.to_string(),
                "Failed to insert migration records"
            );
            return Err(e.into());
        }
        // Seerr's migrations without Jellyseerr's, and the merge migration in
        // place of the last web push one
        let (list, seerr) = db::migrations();
        let jellyseerr: Vec<&str> = db::JELLYSEERR_MIGRATIONS.iter().map(|(_, n)| *n).collect();
        let mut run: Vec<&db::Migration> = list
            .iter()
            .filter(|m| !jellyseerr.contains(&m.name))
            .collect();
        run.push(&seerr);
        db::run_pending(pool, &run).await?;
    }

    // Quota values Overseerr kept as text
    for column in [
        "movieQuotaLimit",
        "movieQuotaDays",
        "tvQuotaLimit",
        "tvQuotaDays",
    ] {
        if let Err(e) = sqlx::raw_sql(&format!(
            "UPDATE user SET {column} = NULL WHERE typeof({column}) = 'text'"
        ))
        .execute(pool)
        .await
        {
            tracing::error!(
                label = "Seerr Migration",
                error = e.to_string(),
                "Failed to clean up corrupted quota values"
            );
            break;
        }
    }

    // Jellyseerr's Blacklisted status (6) came before Deleted, which is 7 now
    for column in ["status", "status4k"] {
        if let Err(e) = sqlx::raw_sql(&format!(
            r#"UPDATE "media" SET "{column}" = 7, "updatedAt" = datetime('now') WHERE "{column}" = 6"#
        ))
        .execute(pool)
        .await
        {
            tracing::error!(
                label = "Seerr Migration",
                error = e.to_string(),
                "Failed to update Media status from Blacklisted to Deleted"
            );
            return Err(e.into());
        }
    }
    Ok(())
}

async fn settings(data: &mut Value, path: &Path) -> Result<()> {
    // Plex, Overseerr's only media server, and Seerr's names for Overseerr's
    data["main"]["mediaServerType"] = json!(1);
    if data["main"]["applicationTitle"] == "Overseerr" {
        data["main"]["applicationTitle"] = json!("Seerr");
    }
    let sender = &mut data["notifications"]["agents"]["email"]["options"]["senderName"];
    if *sender == "Overseerr" {
        *sender = json!("Seerr");
    }
    let tmp = path.with_extension("json.tmp");
    let saved = async {
        tokio::fs::write(&tmp, crate::settings::pretty(data)).await?;
        tokio::fs::rename(&tmp, path).await
    }
    .await;
    if let Err(e) = saved {
        tracing::error!(
            label = "Seerr Migration",
            error = e.to_string(),
            "Failed to save updated settings for Overseerr merge"
        );
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn media_server_type_as_javascript_reads_it() {
        use serde_json::json;
        assert!(!super::truthy(&json!(null)));
        assert!(!super::truthy(&json!(0)));
        assert!(super::truthy(&json!(4)));
        assert!(super::truthy(&json!(1)));
    }
}
