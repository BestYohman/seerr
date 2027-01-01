//! Movies and series hidden from everyone (`blocklist`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct Blocklist {
    pub id: i64,
    pub media_type: String,
    pub title: Option<String>,
    pub tmdb_id: i64,
    pub blocklisted_tags: Option<String>,
    pub created_at: String,
    pub user_id: Option<i64>,
    pub media_id: Option<i64>,
}
entity!(Blocklist, "blocklist");

impl Blocklist {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt"], &[]);
        m.shift_remove("userId");
        m.shift_remove("mediaId");
        m
    }
}

/// Seerr's Blocklist.addToBlocklist: hides a title and marks its media blocklisted
pub async fn add(
    app: &crate::state::AppRef,
    media_type: &str,
    title: Option<String>,
    tmdb_id: i64,
    tags: Option<String>,
    user_id: Option<i64>,
) -> anyhow::Result<Blocklist> {
    use super::media::{Media, MediaStatus};
    let mut entry = Blocklist {
        media_type: media_type.into(),
        title,
        tmdb_id,
        blocklisted_tags: tags,
        user_id,
        ..Default::default()
    };
    super::save(&app.db, &mut entry).await?;
    let mut media = match Media::by_tmdb(&app.db, tmdb_id, media_type).await? {
        Some(m) => m,
        None => Media::new(media_type, tmdb_id),
    };
    media.status = MediaStatus::Blocklisted as i64;
    media.status4k = MediaStatus::Blocklisted as i64;
    crate::requests::save_media(app, &mut media, None).await?;
    entry.media_id = Some(media.id);
    super::save(&app.db, &mut entry).await?;
    Ok(entry)
}
