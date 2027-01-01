//! Audiobooks and requests for them (`book`, `book_request`), this fork's addition.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{entity, to_json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct Book {
    pub id: i64,
    pub asin: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: String,
    pub narrators: String,
    pub series: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub release_date: Option<String>,
    pub runtime_minutes: Option<i64>,
    pub language: Option<String>,
    pub status: i64,
    pub listenarr_id: Option<i64>,
    pub audiobookshelf_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
entity!(Book, "book");

impl Book {
    pub fn json(&self) -> Map<String, Value> {
        to_json(
            self,
            &["createdAt", "updatedAt"],
            &["authors", "narrators", "series"],
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
#[sqlx(rename_all = "camelCase")]
pub struct BookRequest {
    pub id: i64,
    pub status: i64,
    pub another_recording: bool,
    pub failure_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub book_id: Option<i64>,
    pub requested_by_id: Option<i64>,
    pub modified_by_id: Option<i64>,
}
entity!(BookRequest, "book_request");

impl BookRequest {
    pub fn json(&self) -> Map<String, Value> {
        let mut m = to_json(self, &["createdAt", "updatedAt"], &[]);
        for k in ["bookId", "requestedById", "modifiedById"] {
            m.shift_remove(k);
        }
        m
    }
}
