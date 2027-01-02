//! The rows on the Discover page (`discover_slider`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{entity, to_json};
use crate::db::Db;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct DiscoverSlider {
    pub id: i64,
    #[serde(rename = "type")]
    #[sqlx(rename = "type")]
    pub kind: i64,
    pub order: i64,
    pub is_built_in: bool,
    pub enabled: bool,
    pub title: Option<String>,
    pub data: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
entity!(DiscoverSlider, "discover_slider");

impl DiscoverSlider {
    pub fn json(&self) -> Map<String, Value> {
        to_json(self, &["createdAt", "updatedAt"], &[])
    }

    /// Seerr's built-in rows (types 1 to 12), added when no row has their type
    pub async fn bootstrap(db: &Db) -> anyhow::Result<()> {
        for (order, kind) in (1..=12).enumerate() {
            let existing: Vec<DiscoverSlider> =
                super::find_where(db, r#""type" = $1"#, &[json!(kind)]).await?;
            if existing.is_empty() {
                tracing::info!(
                    label = "Discover Slider",
                    slider.r#type = kind,
                    slider.enabled = true,
                    slider.isBuiltIn = true,
                    slider.order = order as i64,
                    "Creating built-in discovery slider"
                );
                let mut slider = DiscoverSlider {
                    kind,
                    order: order as i64,
                    is_built_in: true,
                    enabled: true,
                    ..Default::default()
                };
                super::save(db, &mut slider).await?;
            }
        }
        Ok(())
    }
}
