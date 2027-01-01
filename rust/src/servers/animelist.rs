//! The Anime-Lists mapping from AniDB to TVDB, TMDB and IMDb, which Plex's anime
//! agents need. Downloaded once a day to config/anime-list.xml, as Seerr does.

use crate::http::{SendNode, StatusNode};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use anyhow::Result;

const MAPPING_URL: &str =
    "https://raw.githubusercontent.com/Anime-Lists/anime-lists/master/anime-list.xml";
const UPDATE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnidbItem {
    pub tvdb_id: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub tvdb_season: Option<i64>,
}

#[derive(Default)]
struct Mapping {
    items: HashMap<i64, AnidbItem>,
    specials: HashMap<i64, HashMap<i64, AnidbItem>>,
    modified: Option<std::time::SystemTime>,
}

static MAPPING: Mutex<Option<Mapping>> = Mutex::new(None);
static SYNCING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn parse(xml: &str) -> Result<Mapping> {
    let doc = roxmltree::Document::parse(xml)?;
    let mut mapping = Mapping::default();
    for anime in doc.descendants().filter(|n| n.has_tag_name("anime")) {
        let tvdb_id = anime
            .attribute("tvdbid")
            .and_then(|v| v.parse::<i64>().ok());
        let imdb_ids: Vec<Option<String>> = match anime.attribute("imdbid") {
            Some(v) => v.split(',').map(|s| Some(s.to_string())).collect(),
            None => vec![None],
        };
        let tmdb_id = anime
            .attribute("tmdbid")
            .and_then(|v| v.parse::<i64>().ok());
        let Some(anidb_id) = anime
            .attribute("anidbid")
            .and_then(|v| v.parse::<i64>().ok())
        else {
            continue;
        };
        let default_season = anime.attribute("defaulttvdbseason");
        mapping.items.insert(
            anidb_id,
            AnidbItem {
                tvdb_id: if default_season == Some("0") {
                    None
                } else {
                    tvdb_id
                },
                tmdb_id,
                imdb_id: imdb_ids[0].clone(),
                tvdb_season: default_season.and_then(|s| s.parse().ok()),
            },
        );
        let Some(tvdb_id) = tvdb_id else { continue };
        let list = anime.children().find(|c| c.has_tag_name("mapping-list"));
        match list {
            Some(list) if list.children().any(|c| c.has_tag_name("mapping")) => {
                let mut imdb_index = 0;
                for m in list.children().filter(|c| c.has_tag_name("mapping")) {
                    let text = m.text().unwrap_or("");
                    if text.is_empty() || m.attribute("tvdbseason") != Some("0") {
                        continue;
                    }
                    // ";<anidb episode>-<tvdb episode>" pairs
                    for pair in text.split(';').filter(|p| !p.is_empty()) {
                        let Some(after) = pair.split('-').nth(1) else {
                            continue;
                        };
                        let digits: String =
                            after.chars().take_while(char::is_ascii_digit).collect();
                        let Ok(episode) = digits.parse::<i64>() else {
                            continue;
                        };
                        let imdb = if imdb_index > imdb_ids.len() {
                            None
                        } else {
                            imdb_ids.get(imdb_index).cloned().flatten()
                        };
                        if tmdb_id.is_some() || imdb.is_some() {
                            mapping.specials.entry(tvdb_id).or_default().insert(
                                episode,
                                AnidbItem {
                                    tmdb_id,
                                    imdb_id: imdb,
                                    ..Default::default()
                                },
                            );
                            imdb_index += 1;
                        }
                    }
                }
            }
            _ => {
                let has_imdb = imdb_ids.len() > 1 || imdb_ids[0].is_some();
                if (has_imdb || tmdb_id.is_some()) && default_season == Some("0") {
                    let specials = mapping.specials.entry(tvdb_id).or_default();
                    for (i, imdb) in imdb_ids.iter().enumerate() {
                        specials.insert(
                            i as i64 + 1,
                            AnidbItem {
                                tmdb_id,
                                imdb_id: imdb.clone(),
                                ..Default::default()
                            },
                        );
                    }
                }
            }
        }
    }
    Ok(mapping)
}

async fn load(path: &Path) -> Result<()> {
    let text = tokio::fs::read_to_string(path).await?;
    let modified = tokio::fs::metadata(path).await?.modified().ok();
    let mut mapping = tokio::task::spawn_blocking(move || parse(&text)).await??;
    mapping.modified = modified;
    *MAPPING.lock().unwrap() = Some(mapping);
    Ok(())
}

/// Downloads a new list when the old one is a day old, and loads it
pub async fn sync(http: &reqwest::Client, config: &Path) -> Result<()> {
    let Ok(_guard) = SYNCING.try_lock() else {
        return Ok(());
    };
    let path = config.join("anime-list.xml");
    if let Ok(meta) = tokio::fs::metadata(&path).await {
        let modified = meta.modified()?;
        if modified.elapsed().unwrap_or_default() < UPDATE_INTERVAL {
            let (loaded, known) = {
                let guard = MAPPING.lock().unwrap();
                (
                    guard.as_ref().is_some_and(|m| !m.items.is_empty()),
                    guard.as_ref().and_then(|m| m.modified),
                )
            };
            if !loaded || known.is_some_and(|k| modified > k) {
                load(&path).await?;
            }
            return Ok(());
        }
    }
    let bytes = http
        .get(MAPPING_URL)
        .send_node()
        .await?
        .error_for_status_node()?
        .bytes()
        .await?;
    tokio::fs::write(&path, &bytes).await?;
    load(&path).await
}

/// Whether a list has been loaded (only when a library uses the Hama agent)
pub fn is_loaded() -> bool {
    MAPPING
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| !m.items.is_empty())
}

pub fn from_anidb(anidb_id: i64) -> Option<AnidbItem> {
    MAPPING
        .lock()
        .unwrap()
        .as_ref()?
        .items
        .get(&anidb_id)
        .cloned()
}

pub fn special_episode(tvdb_id: i64, episode: i64) -> Option<AnidbItem> {
    MAPPING
        .lock()
        .unwrap()
        .as_ref()?
        .specials
        .get(&tvdb_id)?
        .get(&episode)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list() {
        let xml = r#"<anime-list>
            <anime anidbid="1" tvdbid="100" defaulttvdbseason="1" tmdbid="5" imdbid="tt1"/>
            <anime anidbid="2" tvdbid="200" defaulttvdbseason="0" tmdbid="6" imdbid="tt2,tt3"/>
            <anime anidbid="3" tvdbid="300" defaulttvdbseason="1" tmdbid="7" imdbid="tt4">
              <mapping-list><mapping anidbseason="0" tvdbseason="0">;1-5;2-6;</mapping></mapping-list>
            </anime>
        </anime-list>"#;
        let m = parse(xml).unwrap();
        assert_eq!(m.items[&1].tvdb_id, Some(100));
        assert_eq!(m.items[&2].tvdb_id, None);
        assert_eq!(m.specials[&200][&2].imdb_id.as_deref(), Some("tt3"));
        assert_eq!(m.specials[&300][&5].tmdb_id, Some(7));
        assert_eq!(m.specials[&300][&6].imdb_id, None);
    }
}
