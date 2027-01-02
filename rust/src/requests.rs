//! Movie and series requests: making them, quotas, override rules, sending them to
//! Radarr or Sonarr, and keeping media status in step. In the original this is
//! spread over MediaRequest, its subscribers and the Media subscriber; here the
//! same steps run after each save, in the same order.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as StdMutex};

use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;

use crate::entity::media::{Media, MediaStatus};
use crate::entity::media_request::{MediaRequest, RequestStatus};
use crate::entity::override_rule::OverrideRule;
use crate::entity::season::{Season, SeasonRequest};
use crate::entity::{self, find, find_where, save};
use crate::notify::{self, Kind, MediaInfo, Payload, RequestInfo};
use crate::permissions::{Check, Permission, has};
use crate::servers::servarr::Servarr;
use crate::state::AppRef;
use crate::user::User;

#[derive(Debug)]
pub enum RequestError {
    Permission(String),
    Quota(String),
    Duplicate(String),
    NoSeasons(String),
    Blocklisted(String),
    NotFound(String),
    Other(String),
}

impl RequestError {
    pub fn message(&self) -> &str {
        match self {
            Self::Permission(m)
            | Self::Quota(m)
            | Self::Duplicate(m)
            | Self::NoSeasons(m)
            | Self::Blocklisted(m)
            | Self::NotFound(m)
            | Self::Other(m) => m,
        }
    }
}

const ANIME_KEYWORD: i64 = 210024;

pub fn lock_for(key: String) -> Arc<Mutex<()>> {
    static LOCKS: StdMutex<Option<HashMap<String, Arc<Mutex<()>>>>> = StdMutex::new(None);
    LOCKS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .entry(key)
        .or_default()
        .clone()
}

fn status_of(media: &Media, is4k: bool) -> i64 {
    if is4k { media.status4k } else { media.status }
}

fn set_status(media: &mut Media, is4k: bool, status: i64) {
    if is4k {
        media.status4k = status;
    } else {
        media.status = status;
    }
}

fn season_status(season: &Season, is4k: bool) -> i64 {
    if is4k { season.status4k } else { season.status }
}

// Quotas

/// Seerr's getQuota for a user: movie and series limits, used and remaining
pub async fn quota(app: &AppRef, user: &User) -> Value {
    let defaults = app.settings.value("/main/defaultQuotas");
    let bypass = user.has_any(&[Permission::ManageUsers]);
    // user ?? default, which can be undefined (and then left out of the answer)
    let limit = |own: Option<i64>, default: &Value| {
        if bypass {
            Some(0)
        } else {
            own.or(default.as_i64())
        }
    };
    let days = |own: Option<i64>, default: &Value| own.or(default.as_i64());
    let movie_limit = limit(user.movie_quota_limit, &defaults["movie"]["quotaLimit"]);
    let movie_days = days(user.movie_quota_days, &defaults["movie"]["quotaDays"]);
    let tv_limit = limit(user.tv_quota_limit, &defaults["tv"]["quotaLimit"]);
    let tv_days = days(user.tv_quota_days, &defaults["tv"]["quotaDays"]);
    let since =
        |d: i64| crate::db::format_time(time::OffsetDateTime::now_utc() - time::Duration::days(d));

    let movie_used = if movie_limit.unwrap_or(0) != 0 {
        let mut sql = r#"SELECT COUNT(*) FROM "media_request" WHERE "requestedById" = $1 AND "type" = 'movie' AND "status" != 3 AND "ignoreQuota" = false"#.to_string();
        let mut values = vec![json!(user.id)];
        if let Some(d) = movie_days.filter(|d| *d != 0) {
            sql.push_str(r#" AND "createdAt" > $2"#);
            values.push(json!(since(d)));
        }
        entity::count(&app.db, &sql, &values).await.unwrap_or(0)
    } else {
        0
    };
    let tv_used = if tv_limit.unwrap_or(0) != 0 {
        let mut sql = r#"SELECT COUNT(s."id") FROM "season_request" s JOIN "media_request" r ON s."requestId" = r."id" WHERE r."requestedById" = $1 AND r."type" = 'tv' AND r."status" != 3 AND r."ignoreQuota" = false"#.to_string();
        let mut values = vec![json!(user.id)];
        if let Some(d) = tv_days.filter(|d| *d != 0) {
            sql.push_str(r#" AND r."createdAt" > $2"#);
            values.push(json!(since(d)));
        }
        entity::count(&app.db, &sql, &values).await.unwrap_or(0)
    } else {
        0
    };
    let part = |limit: Option<i64>, days: Option<i64>, used: i64| {
        let mut p = serde_json::Map::new();
        if let Some(d) = days {
            p.insert("days".into(), json!(d));
        }
        if let Some(l) = limit {
            p.insert("limit".into(), json!(l));
        }
        p.insert("used".into(), json!(used));
        let l = limit.unwrap_or(0);
        if l != 0 {
            p.insert("remaining".into(), json!((l - used).max(0)));
        }
        p.insert("restricted".into(), json!(l != 0 && l - used <= 0));
        Value::Object(p)
    };
    json!({ "movie": part(movie_limit, movie_days, movie_used), "tv": part(tv_limit, tv_days, tv_used) })
}

// Override rules

pub struct OverrideResult {
    pub root_folder: Option<String>,
    pub profile_id: Option<i64>,
    pub tags: Option<Vec<i64>>,
}

pub async fn override_rules(
    app: &AppRef,
    media_type: &str,
    is4k: bool,
    tmdb_media: &Value,
    request_user: &User,
    tags: Option<Vec<i64>>,
    service_id: Option<i64>,
) -> OverrideResult {
    let list = if media_type == "movie" {
        "/radarr"
    } else {
        "/sonarr"
    };
    let service_id = service_id.or_else(|| {
        app.settings
            .value(list)
            .as_array()
            .and_then(|l| {
                l.iter().find(|s| {
                    s["is4k"].as_bool() == Some(is4k) && s["isDefault"].as_bool() == Some(true)
                })
            })
            .and_then(|s| s["id"].as_i64())
    });
    let field = if media_type == "movie" {
        "radarrServiceId"
    } else {
        "sonarrServiceId"
    };
    let rules: Vec<OverrideRule> = match service_id {
        Some(id) => find_where(&app.db, &format!(r#""{field}" = $1"#), &[json!(id)])
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let keywords: Vec<i64> = tmdb_media["keywords"]["keywords"]
        .as_array()
        .or(tmdb_media["keywords"]["results"].as_array())
        .map(|l| l.iter().filter_map(|k| k["id"].as_i64()).collect())
        .unwrap_or_default();
    let has_anime = tmdb_media["keywords"]["results"]
        .as_array()
        .is_some_and(|l| l.iter().any(|k| k["id"] == ANIME_KEYWORD));
    let genres: Vec<i64> = tmdb_media["genres"]
        .as_array()
        .map(|l| l.iter().filter_map(|g| g["id"].as_i64()).collect())
        .unwrap_or_default();
    let language = tmdb_media["original_language"].as_str().unwrap_or("");
    let numbers = |s: &str| {
        s.split(',')
            .filter_map(|v| v.trim().parse::<i64>().ok())
            .collect::<Vec<_>>()
    };
    let filled = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());

    let mut applied: Vec<&OverrideRule> = rules
        .iter()
        .filter(|rule| {
            if media_type == "tv"
                && has_anime
                && !rule
                    .keywords
                    .as_deref()
                    .is_some_and(|k| numbers(k).contains(&ANIME_KEYWORD))
            {
                return false;
            }
            if let Some(users) = rule.users.as_deref().filter(|u| !u.is_empty())
                && !numbers(users).contains(&request_user.id)
            {
                return false;
            }
            if let Some(genre) = rule.genre.as_deref().filter(|g| !g.is_empty())
                && !numbers(genre).iter().any(|g| genres.contains(g))
            {
                return false;
            }
            if let Some(lang) = rule.language.as_deref().filter(|l| !l.is_empty())
                && !lang.split('|').any(|l| l == language)
            {
                return false;
            }
            if let Some(kw) = rule.keywords.as_deref().filter(|k| !k.is_empty())
                && !numbers(kw).iter().any(|k| keywords.contains(k))
            {
                return false;
            }
            true
        })
        .collect();
    // The most specific rule wins; ties keep their order
    applied.sort_by_key(|r| {
        std::cmp::Reverse(
            [filled(&r.genre), filled(&r.language), filled(&r.keywords)]
                .iter()
                .filter(|b| **b)
                .count(),
        )
    });
    let mut result = OverrideResult {
        root_folder: None,
        profile_id: None,
        tags,
    };
    if let Some(rule) = applied.first() {
        if let Some(root) = rule.root_folder.clone().filter(|r| !r.is_empty()) {
            result.root_folder = Some(root);
        }
        if let Some(p) = rule.profile_id.filter(|p| *p != 0) {
            result.profile_id = Some(p);
        }
        if let Some(t) = rule.tags.as_deref().filter(|t| !t.is_empty()) {
            let mut all = result.tags.clone().unwrap_or_default();
            for n in t.split(',').filter_map(|v| v.trim().parse::<i64>().ok()) {
                if !all.contains(&n) {
                    all.push(n);
                }
            }
            result.tags = Some(all);
        }
    }
    result
}

// Making a request

#[derive(Debug, Default, Clone)]
pub struct RequestBody {
    pub media_type: String,
    pub media_id: i64,
    pub tvdb_id: Option<i64>,
    /// None for "all"
    pub seasons: Option<Vec<i64>>,
    pub is4k: bool,
    pub server_id: Option<i64>,
    pub profile_id: Option<i64>,
    pub root_folder: Option<String>,
    pub language_profile_id: Option<i64>,
    pub tags: Option<Vec<i64>>,
    pub user_id: Option<i64>,
    pub ignore_quota: bool,
}

pub fn tags_text(tags: &Option<Vec<i64>>) -> Option<String> {
    tags.as_ref().map(|t| {
        let joined = t
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        if joined.is_empty() {
            "none".to_string()
        } else {
            joined
        }
    })
}

pub async fn request(
    app: &AppRef,
    body: RequestBody,
    user: &User,
    auto: bool,
) -> Result<MediaRequest, RequestError> {
    request_and_media(app, body, user, auto)
        .await
        .map(|(request, _)| request)
}

/// A new request, and its media as it was saved with it (before the request
/// was sent on), which is what Seerr answers with
pub async fn request_and_media(
    app: &AppRef,
    body: RequestBody,
    user: &User,
    auto: bool,
) -> Result<(MediaRequest, Media), RequestError> {
    let lock_user = match body.user_id {
        Some(id)
            if has(
                &[Permission::ManageUsers, Permission::ManageRequests],
                user.permissions,
                Check::And,
            ) =>
        {
            id
        }
        _ => user.id,
    };
    let user_lock = lock_for(format!("user:{lock_user}"));
    let _u = user_lock.lock().await;
    let media_lock = lock_for(format!("media:{}:{}", body.media_type, body.media_id));
    let _m = media_lock.lock().await;
    create(app, body, user, auto).await
}

async fn create(
    app: &AppRef,
    body: RequestBody,
    user: &User,
    auto: bool,
) -> Result<(MediaRequest, Media), RequestError> {
    let managers = [Permission::ManageUsers, Permission::ManageRequests];
    let request_user = match body.user_id {
        Some(_) if !has(&managers, user.permissions, Check::And) => {
            return Err(RequestError::Permission(
                "You do not have permission to modify the request user.".into(),
            ));
        }
        Some(id) => User::find(&app.db, id)
            .await
            .ok()
            .flatten()
            .ok_or(RequestError::NotFound("User not found.".into()))?,
        None => user.clone(),
    };
    let movie = body.media_type == "movie";
    let needed: &[Permission] = match (movie, body.is4k) {
        (true, true) => &[Permission::Request4k, Permission::Request4kMovie],
        (true, false) => &[Permission::Request, Permission::RequestMovie],
        (false, true) => &[Permission::Request4k, Permission::Request4kTv],
        (false, false) => &[Permission::Request, Permission::RequestTv],
    };
    if !request_user.has_any(needed) {
        return Err(RequestError::Permission(format!(
            "You do not have permission to make {}{} requests.",
            if body.is4k { "4K " } else { "" },
            if movie { "movie" } else { "series" }
        )));
    }
    let quotas = quota(app, &request_user).await;
    let can_bypass = user.has_permission(Permission::ManageRequests);
    let kind_quota = &quotas[if movie { "movie" } else { "tv" }];
    let ignore_quota =
        body.ignore_quota && can_bypass && kind_quota["limit"].as_i64().unwrap_or(0) > 0;
    if !ignore_quota {
        if body.ignore_quota && !can_bypass {
            return Err(RequestError::Permission(
                "You do not have permission to bypass user quota limits.".into(),
            ));
        }
        if kind_quota["restricted"].as_bool() == Some(true) {
            return Err(RequestError::Quota(
                if movie {
                    "Movie Quota exceeded."
                } else {
                    "Series Quota exceeded."
                }
                .into(),
            ));
        }
    }

    let tmdb = crate::metadata::tmdb(app);
    let tmdb_media = if movie {
        tmdb.movie(body.media_id, None).await
    } else {
        tmdb.tv(body.media_id, None).await
    }
    .map_err(|e| RequestError::NotFound(e.to_string()))?;
    let tmdb_id = tmdb_media["id"].as_i64().unwrap_or(body.media_id);

    let mut media = match Media::by_tmdb(&app.db, body.media_id, &body.media_type)
        .await
        .ok()
        .flatten()
    {
        None => {
            let mut m = Media::new(&body.media_type, tmdb_id);
            m.tvdb_id = body
                .tvdb_id
                .or(tmdb_media["external_ids"]["tvdb_id"].as_i64());
            m.status = if body.is4k {
                MediaStatus::Unknown
            } else {
                MediaStatus::Pending
            } as i64;
            m.status4k = if body.is4k {
                MediaStatus::Pending
            } else {
                MediaStatus::Unknown
            } as i64;
            m
        }
        Some(mut m) => {
            if m.status == MediaStatus::Blocklisted as i64 {
                return Err(RequestError::Blocklisted(
                    "This media is blocklisted.".into(),
                ));
            }
            let reopen =
                |s: i64| s == MediaStatus::Unknown as i64 || s == MediaStatus::Deleted as i64;
            if reopen(m.status) && !body.is4k {
                m.status = MediaStatus::Pending as i64;
            }
            if reopen(m.status4k) && body.is4k {
                m.status4k = MediaStatus::Pending as i64;
            }
            m
        }
    };

    let existing: Vec<MediaRequest> = entity::select(
        &app.db,
        r#"SELECT r.* FROM "media_request" r JOIN "media" m ON r."mediaId" = m."id" WHERE r."is4k" = $1 AND m."tmdbId" = $2 AND m."mediaType" = $3"#,
        &[json!(body.is4k), json!(tmdb_id), json!(body.media_type)],
    )
    .await
    .unwrap_or_default();
    if let Some(first) = existing.first() {
        if movie
            && first.status != RequestStatus::Declined as i64
            && first.status != RequestStatus::Completed as i64
        {
            return Err(RequestError::Duplicate(
                "Request for this media already exists.".into(),
            ));
        }
        if existing.iter().any(|r| {
            r.requested_by_id == Some(request_user.id)
                && r.is_auto_request
                && status_of(&media, body.is4k) != MediaStatus::Deleted as i64
        }) {
            return Err(RequestError::Duplicate(
                "Auto-request for this media and user already exists.".into(),
            ));
        }
    }

    let advanced = user.has_any(&[Permission::ManageRequests, Permission::RequestAdvanced]);
    let asks_server = advanced && body.server_id.is_some_and(|s| s >= 0);
    let list = if movie { "/radarr" } else { "/sonarr" };
    let requested_service = if asks_server
        && app.settings.value(list).as_array().is_some_and(|l| {
            l.iter().any(|s| {
                s["id"].as_i64() == body.server_id && s["is4k"].as_bool() == Some(body.is4k)
            })
        }) {
        body.server_id
    } else {
        None
    };
    let use_requested = advanced && (!asks_server || requested_service.is_some());
    let mut root_folder = if use_requested {
        body.root_folder.clone()
    } else {
        None
    };
    let mut profile_id = if use_requested { body.profile_id } else { None };
    let mut tags = if use_requested {
        body.tags.clone()
    } else {
        None
    };
    let language_profile_id = if use_requested {
        body.language_profile_id
    } else {
        None
    };
    let rules = override_rules(
        app,
        &body.media_type,
        body.is4k,
        &tmdb_media,
        &request_user,
        tags.clone(),
        requested_service,
    )
    .await;
    let (rule_root, rule_profile, rule_tags) = if advanced {
        (
            if root_folder.as_deref().is_some_and(|r| !r.is_empty()) {
                None
            } else {
                rules.root_folder
            },
            if profile_id.is_some_and(|p| p != 0) {
                None
            } else {
                rules.profile_id
            },
            if tags.is_some() { None } else { rules.tags },
        )
    } else {
        (rules.root_folder, rules.profile_id, rules.tags)
    };
    if let Some(r) = rule_root {
        root_folder = Some(r);
    }
    if let Some(p) = rule_profile {
        profile_id = Some(p);
    }
    if rule_tags.is_some() {
        tags = rule_tags;
    }

    let auto_approve: &[Permission] = match (movie, body.is4k) {
        (true, true) => &[
            Permission::AutoApprove4k,
            Permission::AutoApprove4kMovie,
            Permission::ManageRequests,
        ],
        (true, false) => &[
            Permission::AutoApprove,
            Permission::AutoApproveMovie,
            Permission::ManageRequests,
        ],
        (false, true) => &[
            Permission::AutoApprove4k,
            Permission::AutoApprove4kTv,
            Permission::ManageRequests,
        ],
        (false, false) => &[
            Permission::AutoApprove,
            Permission::AutoApproveTv,
            Permission::ManageRequests,
        ],
    };
    let approved = user.has_any(auto_approve);
    let status = if approved {
        RequestStatus::Approved
    } else {
        RequestStatus::Pending
    } as i64;

    let mut final_seasons: Vec<i64> = Vec::new();
    if !movie {
        let mut requested: Vec<i64> = match &body.seasons {
            None => tmdb_media["seasons"]
                .as_array()
                .map(|l| {
                    l.iter()
                        .filter(|s| {
                            s["season_number"].as_i64() != Some(0)
                                && s["episode_count"].as_i64().unwrap_or(0) > 0
                        })
                        .filter_map(|s| s["season_number"].as_i64())
                        .collect()
                })
                .unwrap_or_default(),
            Some(s) => s.clone(),
        };
        if !app.settings.bool("/main/enableSpecialEpisodes") {
            requested.retain(|s| *s > 0);
        }
        let mut taken: Vec<i64> = Vec::new();
        if media.id > 0 {
            let requests: Vec<MediaRequest> =
                find_where(&app.db, r#""mediaId" = $1"#, &[json!(media.id)])
                    .await
                    .unwrap_or_default();
            for r in requests.iter().filter(|r| {
                r.is4k == body.is4k
                    && r.status != RequestStatus::Declined as i64
                    && r.status != RequestStatus::Completed as i64
            }) {
                let seasons: Vec<SeasonRequest> =
                    find_where(&app.db, r#""requestId" = $1"#, &[json!(r.id)])
                        .await
                        .unwrap_or_default();
                taken.extend(seasons.iter().map(|s| s.season_number));
            }
            for s in media.seasons(&app.db).await.unwrap_or_default() {
                let st = season_status(&s, body.is4k);
                if st != MediaStatus::Unknown as i64 && st != MediaStatus::Deleted as i64 {
                    taken.push(s.season_number);
                }
            }
        }
        final_seasons = requested
            .into_iter()
            .filter(|s| !taken.contains(s))
            .collect();
        if final_seasons.is_empty() {
            return Err(RequestError::NoSeasons(
                "No seasons available to request".into(),
            ));
        }
        if !ignore_quota
            && quotas["tv"]["limit"].as_i64().unwrap_or(0) > 0
            && final_seasons.len() as i64 > quotas["tv"]["remaining"].as_i64().unwrap_or(0)
        {
            return Err(RequestError::Quota("Series Quota exceeded.".into()));
        }
    }

    save_media(app, &mut media, None)
        .await
        .map_err(|e| RequestError::Other(e.to_string()))?;
    let mut request = MediaRequest {
        kind: body.media_type.clone(),
        media_id: Some(media.id),
        requested_by_id: Some(request_user.id),
        modified_by_id: approved.then_some(user.id),
        status,
        is4k: body.is4k,
        server_id: requested_service,
        profile_id,
        root_folder,
        language_profile_id: if movie { None } else { language_profile_id },
        tags: tags_text(&tags),
        is_auto_request: auto,
        ignore_quota,
        ..Default::default()
    };
    save(&app.db, &mut request)
        .await
        .map_err(|e| RequestError::Other(e.to_string()))?;
    for number in &final_seasons {
        let mut season = SeasonRequest {
            season_number: *number,
            status,
            request_id: Some(request.id),
            ..Default::default()
        };
        save(&app.db, &mut season)
            .await
            .map_err(|e| RequestError::Other(e.to_string()))?;
    }
    let request = after_insert(app, &request).await;
    Ok((request, media))
}

// Notifications

fn truncate(text: &str, length: usize) -> String {
    if text.chars().count() <= length {
        return text.to_string();
    }
    let cut: String = text.chars().take(length - 1).collect();
    let cut = match cut.rfind(char::is_whitespace) {
        Some(i) => cut[..i].to_string(),
        None => cut,
    };
    format!("{cut}…")
}

pub async fn seasons_of(app: &AppRef, request_id: i64) -> Vec<SeasonRequest> {
    find_where(
        &app.db,
        r#""requestId" = $1 ORDER BY "id""#,
        &[json!(request_id)],
    )
    .await
    .unwrap_or_default()
}

pub fn media_info(media: &Media) -> MediaInfo {
    MediaInfo {
        media_type: media.media_type.clone(),
        tmdb_id: media.tmdb_id.to_string(),
        tvdb_id: media.tvdb_id,
        status: media.status,
        status4k: media.status4k,
        imdb_id: media.imdb_id.clone(),
        jellyfin_media_id: media.jellyfin_media_id.clone(),
        jellyfin_media_id4k: media.jellyfin_media_id4k.clone(),
        rating_key: media.rating_key.clone(),
        rating_key4k: media.rating_key4k.clone(),
    }
}

pub async fn request_info(app: &AppRef, request: &MediaRequest) -> RequestInfo {
    RequestInfo {
        id: request.id,
        is4k: request.is4k,
        requested_by: User::find(&app.db, request.requested_by_id.unwrap_or(0))
            .await
            .ok()
            .flatten(),
        modified_by: match request.modified_by_id {
            Some(id) => User::find(&app.db, id).await.ok().flatten(),
            None => None,
        },
        seasons: seasons_of(app, request.id)
            .await
            .iter()
            .map(|s| s.season_number)
            .collect(),
    }
}

/// Seerr's MediaRequest.sendNotification
pub async fn send_notification(app: &AppRef, request: &MediaRequest, media: &Media, kind: Kind) {
    let movie = request.kind == "movie";
    let noun = if movie { "Movie" } else { "Series" };
    let tier = if request.is4k { "4K " } else { "" };
    let (event, notify_admin, notify_system) = match kind {
        Kind::MediaAvailable => (format!("{tier}{noun} Now Available"), false, true),
        Kind::MediaApproved => (format!("{tier}{noun} Request Approved"), false, true),
        Kind::MediaDeclined => (format!("{tier}{noun} Request Declined"), false, true),
        Kind::MediaPending => (format!("New {tier}{noun} Request"), true, true),
        Kind::MediaAutoRequested => (
            format!("{tier}{noun} Request Automatically Submitted"),
            false,
            false,
        ),
        Kind::MediaAutoApproved => (
            format!("{tier}{noun} Request Automatically Approved"),
            true,
            true,
        ),
        Kind::MediaFailed => (format!("{tier}{noun} Request Failed"), true, true),
        _ => (String::new(), true, true),
    };
    notify_about(
        app,
        request,
        media,
        kind,
        Some(event),
        notify_admin,
        notify_system,
    )
    .await;
}

async fn notify_about(
    app: &AppRef,
    request: &MediaRequest,
    media: &Media,
    kind: Kind,
    event: Option<String>,
    notify_admin: bool,
    notify_system: bool,
) {
    let tmdb = crate::metadata::tmdb(app);
    let movie = request.kind == "movie";
    let details = if movie {
        tmdb.movie(media.tmdb_id, None).await
    } else {
        tmdb.tv(media.tmdb_id, None).await
    };
    let Ok(details) = details else { return };
    let info = request_info(app, request).await;
    let (title, date) = if movie {
        ("title", "release_date")
    } else {
        ("name", "first_air_date")
    };
    let year: String = details[date]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(4)
        .collect();
    let mut extra = Vec::new();
    if !movie {
        extra.push((
            "Requested Seasons".to_string(),
            info.seasons
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(", "),
        ));
    }
    notify::send(
        app,
        kind,
        Payload {
            event,
            subject: format!(
                "{}{}",
                details[title].as_str().unwrap_or(""),
                if year.is_empty() {
                    String::new()
                } else {
                    format!(" ({year})")
                }
            ),
            notify_admin,
            notify_system,
            notify_user: if notify_admin {
                None
            } else {
                info.requested_by.clone()
            },
            message: Some(truncate(details["overview"].as_str().unwrap_or(""), 500)),
            image: Some(format!(
                "https://image.tmdb.org/t/p/w600_and_h900_bestv2{}",
                details["poster_path"].as_str().unwrap_or("")
            )),
            media: Some(media_info(media)),
            request: Some(info),
            extra,
            ..Default::default()
        },
    );
}

// What happens after a request is saved

/// After a new request: send it on, set the media status and tell people
pub async fn after_insert(app: &AppRef, request: &MediaRequest) -> MediaRequest {
    let mut r = request.clone();
    send_to_radarr(app, &mut r).await;
    send_to_sonarr(app, &mut r).await;
    update_parent_status(app, &r).await;
    // The entity's own hooks
    if let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await {
        if request.status == RequestStatus::Pending as i64 {
            send_notification(app, request, &media, Kind::MediaPending).await;
            if request.is_auto_request {
                send_notification(app, request, &media, Kind::MediaAutoRequested).await;
            }
        }
        if request.status == RequestStatus::Approved as i64 {
            notify_approved_or_declined(app, request, &media, true).await;
        }
    }
    r
}

/// Saves a changed request and runs what Seerr runs after an update
pub fn save_request<'a>(
    app: &'a AppRef,
    request: &'a mut MediaRequest,
) -> BoxFuture<'a, anyhow::Result<()>> {
    Box::pin(async move {
        save(&app.db, request).await?;
        after_update(app, request).await;
        Ok(())
    })
}

async fn notify_approved_or_declined(
    app: &AppRef,
    request: &MediaRequest,
    media: &Media,
    auto: bool,
) {
    if request.status != RequestStatus::Approved as i64
        && request.status != RequestStatus::Declined as i64
    {
        return;
    }
    if request.status == RequestStatus::Approved as i64
        && status_of(media, request.is4k) == MediaStatus::Available as i64
    {
        send_notification(app, request, media, Kind::MediaAvailable).await;
        return;
    }
    let kind = if request.status == RequestStatus::Approved as i64 {
        if auto {
            Kind::MediaAutoApproved
        } else {
            Kind::MediaApproved
        }
    } else {
        Kind::MediaDeclined
    };
    send_notification(app, request, media, kind).await;
    if request.status == RequestStatus::Approved as i64 && auto && request.is_auto_request {
        send_notification(app, request, media, Kind::MediaAutoRequested).await;
    }
}

pub async fn after_update(app: &AppRef, request: &MediaRequest) {
    let mut r = request.clone();
    let mut notified = send_to_radarr(app, &mut r).await;
    notified |= send_to_sonarr(app, &mut r).await;
    update_parent_status(app, &r).await;
    if !notified && r.status == RequestStatus::Completed as i64 {
        if r.kind == "movie" {
            notify_available_movie(app, &r).await;
        } else {
            notify_available_series(app, &r).await;
        }
    }
    if let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await {
        notify_approved_or_declined(app, request, &media, false).await;
    }
}

async fn notify_available_movie(app: &AppRef, request: &MediaRequest) {
    let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await else {
        return;
    };
    if status_of(&media, request.is4k) != MediaStatus::Available as i64 {
        return;
    }
    let event = format!(
        "{}Movie Request Now Available",
        if request.is4k { "4K " } else { "" }
    );
    notify_about(
        app,
        request,
        &media,
        Kind::MediaAvailable,
        Some(event),
        false,
        true,
    )
    .await;
}

async fn notify_available_series(app: &AppRef, request: &MediaRequest) {
    let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await else {
        return;
    };
    let requested: Vec<i64> = seasons_of(app, request.id)
        .await
        .iter()
        .map(|s| s.season_number)
        .collect();
    let seasons = media.seasons(&app.db).await.unwrap_or_default();
    let available = seasons
        .iter()
        .filter(|s| {
            season_status(s, request.is4k) == MediaStatus::Available as i64
                && requested.contains(&s.season_number)
        })
        .count();
    if available == 0 || available != requested.len() {
        return;
    }
    let event = format!(
        "{}Series Request Now Available",
        if request.is4k { "4K " } else { "" }
    );
    notify_about(
        app,
        request,
        &media,
        Kind::MediaAvailable,
        Some(event),
        false,
        true,
    )
    .await;
}

/// Seerr's removal of "." and other marks in a user tag: "7-jane-doe"
pub fn sanitize_display_name(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let plain: String = name
        .nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect();
    let mut out = String::new();
    for c in plain.chars() {
        if c.is_whitespace() {
            out.push('-');
        } else if c.is_ascii_alphanumeric() || c == '-' {
            out.push(c);
        }
    }
    let mut collapsed = String::new();
    for c in out.chars() {
        if c == '-' && collapsed.ends_with('-') {
            continue;
        }
        collapsed.push(c);
    }
    collapsed.trim_matches('-').to_string()
}

async fn user_tag(client: &Servarr, requester: &User) -> Option<i64> {
    let tags = client.tags().await.ok()?;
    let id = requester.id;
    let found = tags
        .iter()
        .find(|t| {
            t["label"]
                .as_str()
                .is_some_and(|l| l.starts_with(&format!("{id} - ")))
        })
        .or_else(|| {
            tags.iter().find(|t| {
                t["label"]
                    .as_str()
                    .is_some_and(|l| l.starts_with(&format!("{id}-")))
            })
        });
    match found {
        Some(t) => t["id"].as_i64(),
        None => {
            let label = format!("{id}-{}", sanitize_display_name(&requester.display_name()));
            client.create_tag(&label).await.ok()?["id"].as_i64()
        }
    }
}

/// When no Radarr or Sonarr fits: complete the request if it is there already, else it fails
async fn unresolved_server(app: &AppRef, request: &mut MediaRequest, service: &str) -> bool {
    let explicit = request.server_id.is_some_and(|s| s >= 0);
    if !explicit {
        let tier = if request.is4k { "4K " } else { "" };
        let list = if service == "Radarr" {
            "/radarr"
        } else {
            "/sonarr"
        };
        let none = app
            .settings
            .value(list)
            .as_array()
            .is_none_or(|l| l.is_empty());
        let message = if none {
            format!("No {service} server configured, skipping request processing")
        } else {
            format!(
                "There is no default {tier}{service} server configured. Did you set any of your {tier}{service} servers as default?"
            )
        };
        tracing::warn!(
            label = "Media Request",
            requestId = request.id,
            mediaId = request.media_id,
            "{message}"
        );
        return false;
    }
    let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await else {
        return false;
    };
    let seasons = seasons_of(app, request.id).await;
    let available = if request.kind == "tv" {
        let media_seasons = media.seasons(&app.db).await.unwrap_or_default();
        !seasons.is_empty()
            && seasons.iter().all(|rs| {
                media_seasons.iter().any(|s| {
                    s.season_number == rs.season_number
                        && season_status(s, request.is4k) == MediaStatus::Available as i64
                })
            })
    } else {
        status_of(&media, request.is4k) == MediaStatus::Available as i64
    };
    if available {
        request.status = RequestStatus::Completed as i64;
        complete_seasons(app, request.id).await;
        let _ = save_request(app, request).await;
        return true;
    }
    if request.status != RequestStatus::Failed as i64 {
        request.status = RequestStatus::Failed as i64;
        let _ = save_request(app, request).await;
        send_notification(app, request, &media, Kind::MediaFailed).await;
    }
    false
}

async fn complete_seasons(app: &AppRef, request_id: i64) {
    for mut s in seasons_of(app, request_id).await {
        s.status = RequestStatus::Completed as i64;
        let _ = save(&app.db, &mut s).await;
    }
}

fn pick_server(app: &AppRef, list: &str, request: &MediaRequest) -> (Option<Value>, bool) {
    let servers = app.settings.value(list);
    let servers = servers.as_array().cloned().unwrap_or_default();
    let mut chosen = servers
        .iter()
        .find(|s| {
            s["isDefault"].as_bool() == Some(true) && s["is4k"].as_bool() == Some(request.is4k)
        })
        .cloned();
    let mut use_overrides = true;
    if let Some(wanted) = request.server_id.filter(|s| *s >= 0)
        && chosen.as_ref().and_then(|c| c["id"].as_i64()) != Some(wanted)
    {
        match servers
            .iter()
            .find(|s| s["id"].as_i64() == Some(wanted) && s["is4k"].as_bool() == Some(request.is4k))
        {
            Some(s) => chosen = Some(s.clone()),
            None => use_overrides = false,
        }
    }
    (chosen, use_overrides)
}

fn int_list(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|l| l.iter().filter_map(|t| t.as_i64()).collect())
        .unwrap_or_default()
}

async fn fail_request(app: &AppRef, request: &mut MediaRequest) {
    if let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await {
        if request.status != RequestStatus::Failed as i64 {
            request.status = RequestStatus::Failed as i64;
            let _ = save_request(app, request).await;
        }
        send_notification(app, request, &media, Kind::MediaFailed).await;
    }
}

/// Sends an approved movie request to Radarr. True when it already notified.
pub async fn send_to_radarr(app: &AppRef, request: &mut MediaRequest) -> bool {
    if request.status != RequestStatus::Approved as i64 || request.kind != "movie" {
        return false;
    }
    let (server, use_overrides) = pick_server(app, "/radarr", request);
    let Some(server) = server else {
        return unresolved_server(app, request, "Radarr").await;
    };
    let mut root = server["activeDirectory"].as_str().unwrap_or("").to_string();
    let mut profile = server["activeProfileId"].as_i64().unwrap_or(0);
    let mut tags = int_list(&server["tags"]);
    if use_overrides {
        if let Some(r) = request
            .root_folder
            .clone()
            .filter(|r| !r.is_empty() && *r != root)
        {
            root = r;
        }
        if let Some(p) = request.profile_id.filter(|p| *p != 0 && *p != profile) {
            profile = p;
        }
        if request.tags.is_some() && request.tag_list() != tags {
            tags = request.tag_list();
        }
    }
    let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await else {
        return false;
    };
    if status_of(&media, request.is4k) == MediaStatus::Available as i64 {
        request.status = RequestStatus::Completed as i64;
        let _ = save_request(app, request).await;
        return true;
    }
    let client = Servarr::radarr(
        &app.http,
        &server,
        app.settings.i64("/network/apiRequestTimeout"),
    );
    let Ok(movie) = crate::metadata::tmdb(app).movie(media.tmdb_id, None).await else {
        fail_request(app, request).await;
        return false;
    };
    if server["tagRequests"].as_bool() == Some(true)
        && let Some(requester) = User::find(&app.db, request.requested_by_id.unwrap_or(0))
            .await
            .ok()
            .flatten()
        && let Some(tag) = user_tag(&client, &requester).await
        && !tags.contains(&tag)
    {
        tags.push(tag);
    }
    let options = json!({
        "profileId": profile,
        "qualityProfileId": profile,
        "rootFolderPath": root,
        "minimumAvailability": server["minimumAvailability"],
        "title": movie["title"],
        "tmdbId": movie["id"],
        "year": movie["release_date"].as_str().unwrap_or("").get(..4).and_then(|y| y.parse::<i64>().ok()),
        "monitored": true,
        "tags": tags,
        "searchNow": server["preventSearch"].as_bool() != Some(true),
    });
    let app2 = app.clone();
    let mut r = request.clone();
    let server_id = server["id"].as_i64();
    tokio::spawn(async move {
        match client.add_movie(&options).await {
            Ok(added) => {
                if let Ok(Some(mut media)) = find::<Media>(&app2.db, r.media_id.unwrap_or(0)).await
                {
                    if r.is4k {
                        media.external_service_id4k = added["id"].as_i64();
                        media.external_service_slug4k =
                            added["titleSlug"].as_str().map(str::to_string);
                        media.service_id4k = server_id;
                    } else {
                        media.external_service_id = added["id"].as_i64();
                        media.external_service_slug =
                            added["titleSlug"].as_str().map(str::to_string);
                        media.service_id = server_id;
                    }
                    let _ = save_media(&app2, &mut media, None).await;
                }
            }
            Err(e) => {
                tracing::error!(error = %e, request_id = r.id, "Failed to send movie request to Radarr");
                fail_request(&app2, &mut r).await;
            }
        }
    });
    false
}

/// Sends an approved series request to Sonarr. True when it already notified.
pub async fn send_to_sonarr(app: &AppRef, request: &mut MediaRequest) -> bool {
    if request.status != RequestStatus::Approved as i64 || request.kind != "tv" {
        return false;
    }
    let (server, use_overrides) = pick_server(app, "/sonarr", request);
    let Some(server) = server else {
        return unresolved_server(app, request, "Sonarr").await;
    };
    let Ok(Some(media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await else {
        return false;
    };
    if status_of(&media, request.is4k) == MediaStatus::Available as i64 {
        request.status = RequestStatus::Completed as i64;
        complete_seasons(app, request.id).await;
        let _ = save_request(app, request).await;
        return true;
    }
    let client = Servarr::sonarr(
        &app.http,
        &server,
        app.settings.i64("/network/apiRequestTimeout"),
    );
    let Ok(series) = crate::metadata::tmdb(app).tv(media.tmdb_id, None).await else {
        fail_request(app, request).await;
        return false;
    };
    let Some(tvdb_id) = series["external_ids"]["tvdb_id"].as_i64().or(media.tvdb_id) else {
        // As Seerr does, a series without a TVDB id cannot be requested at all
        tracing::warn!(request_id = request.id, "TVDB ID not found");
        let _ = entity::delete::<MediaRequest>(&app.db, request.id).await;
        let _ = entity::delete::<Media>(&app.db, media.id).await;
        return false;
    };
    let anime = series["keywords"]["results"]
        .as_array()
        .is_some_and(|l| l.iter().any(|k| k["id"] == ANIME_KEYWORD));
    let pick = |anime_key: &str, key: &str| {
        if anime
            && !server[anime_key].is_null()
            && server[anime_key] != ""
            && server[anime_key] != 0
        {
            server[anime_key].clone()
        } else {
            server[key].clone()
        }
    };
    let series_type = if anime {
        server["animeSeriesType"]
            .as_str()
            .unwrap_or("anime")
            .to_string()
    } else {
        server["seriesType"]
            .as_str()
            .unwrap_or("standard")
            .to_string()
    };
    let mut root = pick("activeAnimeDirectory", "activeDirectory")
        .as_str()
        .unwrap_or("")
        .to_string();
    let mut profile = pick("activeAnimeProfileId", "activeProfileId")
        .as_i64()
        .unwrap_or(0);
    let mut language = pick("activeAnimeLanguageProfileId", "activeLanguageProfileId").as_i64();
    let mut tags = int_list(if anime {
        &server["animeTags"]
    } else {
        &server["tags"]
    });
    if use_overrides {
        if let Some(r) = request
            .root_folder
            .clone()
            .filter(|r| !r.is_empty() && *r != root)
        {
            root = r;
        }
        if let Some(p) = request.profile_id.filter(|p| *p != 0 && *p != profile) {
            profile = p;
        }
        if let Some(l) = request
            .language_profile_id
            .filter(|l| *l != 0 && Some(*l) != language)
        {
            language = Some(l);
        }
        if request.tags.is_some() && request.tag_list() != tags {
            tags = request.tag_list();
        }
    }
    if server["tagRequests"].as_bool() == Some(true)
        && let Some(requester) = User::find(&app.db, request.requested_by_id.unwrap_or(0))
            .await
            .ok()
            .flatten()
        && let Some(tag) = user_tag(&client, &requester).await
        && !tags.contains(&tag)
    {
        tags.push(tag);
    }
    let seasons: Vec<i64> = seasons_of(app, request.id)
        .await
        .iter()
        .map(|s| s.season_number)
        .collect();
    let options = json!({
        "profileId": profile,
        "languageProfileId": language,
        "rootFolderPath": root,
        "title": series["name"],
        "tvdbid": tvdb_id,
        "seasons": seasons,
        "seasonFolder": server["enableSeasonFolders"],
        "seriesType": series_type,
        "tags": tags,
        "monitored": true,
        "monitorNewItems": server["monitorNewItems"],
        "searchNow": server["preventSearch"].as_bool() != Some(true),
    });
    let app2 = app.clone();
    let mut r = request.clone();
    let server_id = server["id"].as_i64();
    tokio::spawn(async move {
        match client.add_series(&options).await {
            Ok(added) => {
                if let Ok(Some(mut media)) = find::<Media>(&app2.db, r.media_id.unwrap_or(0)).await
                {
                    if r.is4k {
                        media.external_service_id4k = added["id"].as_i64();
                        media.external_service_slug4k =
                            added["titleSlug"].as_str().map(str::to_string);
                        media.service_id4k = server_id;
                    } else {
                        media.external_service_id = added["id"].as_i64();
                        media.external_service_slug =
                            added["titleSlug"].as_str().map(str::to_string);
                        media.service_id = server_id;
                    }
                    let _ = save_media(&app2, &mut media, None).await;
                }
            }
            Err(e) => {
                tracing::error!(error = %e, request_id = r.id, "Failed to send series request to Sonarr");
                fail_request(&app2, &mut r).await;
            }
        }
    });
    false
}

/// Keeps the media's status in step with the request
pub async fn update_parent_status(app: &AppRef, request: &MediaRequest) {
    let Ok(Some(mut media)) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await else {
        return;
    };
    let is4k = request.is4k;
    let current = status_of(&media, is4k);
    if request.status == RequestStatus::Approved as i64
        && ![
            MediaStatus::Available,
            MediaStatus::PartiallyAvailable,
            MediaStatus::Processing,
        ]
        .iter()
        .any(|s| *s as i64 == current)
    {
        set_status(&mut media, is4k, MediaStatus::Processing as i64);
        let _ = save_media(app, &mut media, None).await;
    }
    let current = status_of(&media, is4k);
    if media.is_movie()
        && request.status == RequestStatus::Declined as i64
        && current != MediaStatus::Deleted as i64
    {
        set_status(&mut media, is4k, MediaStatus::Unknown as i64);
        let _ = save_media(app, &mut media, None).await;
    }
    if !media.is_movie()
        && request.status == RequestStatus::Declined as i64
        && current == MediaStatus::Pending as i64
    {
        let pending = entity::count(
            &app.db,
            r#"SELECT COUNT(*) FROM "media_request" WHERE "mediaId" = $1 AND "status" = 1 AND "is4k" = $2 AND "id" != $3"#,
            &[json!(media.id), json!(is4k), json!(request.id)],
        )
        .await
        .unwrap_or(1);
        if pending == 0
            && let Ok(Some(mut fresh)) = find::<Media>(&app.db, media.id).await
        {
            set_status(&mut fresh, is4k, MediaStatus::Unknown as i64);
            let _ = save_media(app, &mut fresh, None).await;
        }
    }
    if !media.is_movie() && request.status == RequestStatus::Declined as i64 {
        let actual = media.seasons(&app.db).await.unwrap_or_default();
        for mut sr in seasons_of(app, request.id).await {
            sr.status = RequestStatus::Declined as i64;
            let _ = save(&app.db, &mut sr).await;
            if let Some(mut season) = actual
                .iter()
                .find(|s| s.season_number == sr.season_number)
                .cloned()
                && season_status(&season, is4k) == MediaStatus::Pending as i64
            {
                let others = entity::count(
                        &app.db,
                        r#"SELECT COUNT(*) FROM "media_request" r JOIN "season_request" s ON s."requestId" = r."id" WHERE r."mediaId" = $1 AND r."id" != $2 AND r."is4k" = $3 AND r."status" NOT IN (3, 5) AND s."seasonNumber" = $4"#,
                        &[json!(media.id), json!(request.id), json!(is4k), json!(season.season_number)],
                    )
                    .await
                    .unwrap_or(1);
                if others == 0 {
                    if is4k {
                        season.status4k = MediaStatus::Unknown as i64;
                    } else {
                        season.status = MediaStatus::Unknown as i64;
                    }
                    let _ = save(&app.db, &mut season).await;
                }
            }
        }
    }
    if !media.is_movie() && request.status == RequestStatus::Approved as i64 {
        for mut sr in seasons_of(app, request.id).await {
            sr.status = RequestStatus::Approved as i64;
            let _ = save(&app.db, &mut sr).await;
        }
    }
}

/// Deletes a request and puts the media back as Seerr does when one is removed
pub async fn remove_request(app: &AppRef, request: &MediaRequest) -> anyhow::Result<()> {
    let seasons = seasons_of(app, request.id).await;
    entity::delete::<MediaRequest>(&app.db, request.id).await?;
    let Some(mut media) = find::<Media>(&app.db, request.media_id.unwrap_or(0)).await? else {
        return Ok(());
    };
    let requests: Vec<MediaRequest> =
        find_where(&app.db, r#""mediaId" = $1"#, &[json!(media.id)]).await?;
    let active = |four: bool| {
        requests.iter().any(|r| {
            r.is4k == four
                && r.status != RequestStatus::Completed as i64
                && r.status != RequestStatus::Declined as i64
        })
    };
    let shown =
        |s: i64| s == MediaStatus::Available as i64 || s == MediaStatus::PartiallyAvailable as i64;
    let needs = !active(false) && !shown(media.status);
    let needs4k = !active(true) && !shown(media.status4k);
    if needs || needs4k {
        let completed = |four: bool| {
            requests
                .iter()
                .any(|r| r.is4k == four && r.status == RequestStatus::Completed as i64)
        };
        if needs {
            media.status = if completed(false) {
                MediaStatus::Deleted
            } else {
                MediaStatus::Unknown
            } as i64;
        }
        if needs4k {
            media.status4k = if completed(true) {
                MediaStatus::Deleted
            } else {
                MediaStatus::Unknown
            } as i64;
        }
        save_media(app, &mut media, None).await?;
    }
    if !media.is_movie() {
        let removed: HashSet<i64> = seasons.iter().map(|s| s.season_number).collect();
        let mut active_seasons = HashSet::new();
        for r in requests.iter().filter(|r| {
            r.is4k == request.is4k
                && r.status != RequestStatus::Completed as i64
                && r.status != RequestStatus::Declined as i64
        }) {
            for s in seasons_of(app, r.id).await {
                active_seasons.insert(s.season_number);
            }
        }
        for mut season in media.seasons(&app.db).await? {
            let st = season_status(&season, request.is4k);
            if (st == MediaStatus::Pending as i64 || st == MediaStatus::Processing as i64)
                && removed.contains(&season.season_number)
                && !active_seasons.contains(&season.season_number)
            {
                if request.is4k {
                    season.status4k = MediaStatus::Unknown as i64;
                } else {
                    season.status = MediaStatus::Unknown as i64;
                }
                save(&app.db, &mut season).await?;
            }
        }
    }
    Ok(())
}

// What happens after media is saved

/// Saves media (and, when given, its seasons) and then completes requests whose
/// media became available, as Seerr's Media subscriber does
pub fn save_media<'a>(
    app: &'a AppRef,
    media: &'a mut Media,
    seasons: Option<&'a mut Vec<Season>>,
) -> BoxFuture<'a, anyhow::Result<()>> {
    Box::pin(save_media_now(app, media, seasons))
}

async fn save_media_now(
    app: &AppRef,
    media: &mut Media,
    seasons: Option<&mut Vec<Season>>,
) -> anyhow::Result<()> {
    let before = if media.id > 0 {
        find::<Media>(&app.db, media.id).await?
    } else {
        None
    };
    let old_seasons = match &before {
        Some(b) => b.seasons(&app.db).await?,
        None => Vec::new(),
    };
    save(&app.db, media).await?;
    if let Some(seasons) = seasons {
        for s in seasons.iter_mut() {
            s.media_id = Some(media.id);
            save(&app.db, s).await?;
        }
    }
    let Some(before) = before else { return Ok(()) };
    let new_seasons = media.seasons(&app.db).await?;
    for is4k in [false, true] {
        if status_of(media, is4k) == MediaStatus::Available as i64
            && status_of(&before, is4k) == MediaStatus::Pending as i64
        {
            let pending: Vec<MediaRequest> = find_where(
                &app.db,
                r#""mediaId" = $1 AND "status" = 1 AND "is4k" = $2"#,
                &[json!(media.id), json!(is4k)],
            )
            .await?;
            for mut r in pending {
                r.status = RequestStatus::Completed as i64;
                complete_seasons(app, r.id).await;
                save_request(app, &mut r).await?;
            }
        }
        let valid = [
            MediaStatus::PartiallyAvailable as i64,
            MediaStatus::Available as i64,
            MediaStatus::Deleted as i64,
        ];
        let seasons_changed = !media.is_movie()
            && new_seasons.iter().enumerate().any(|(i, s)| {
                Some(season_status(s, is4k)) != old_seasons.get(i).map(|o| season_status(o, is4k))
            });
        if (status_of(media, is4k) != status_of(&before, is4k) || seasons_changed)
            && valid.contains(&status_of(media, is4k))
        {
            update_related_requests(app, media, &new_seasons, &old_seasons, is4k).await?;
        }
    }
    Ok(())
}

async fn update_related_requests(
    app: &AppRef,
    media: &Media,
    seasons: &[Season],
    old: &[Season],
    is4k: bool,
) -> anyhow::Result<()> {
    let related: Vec<MediaRequest> = find_where(
        &app.db,
        r#""mediaId" = $1 AND "status" IN (2, 4) AND "is4k" = $2"#,
        &[json!(media.id), json!(is4k)],
    )
    .await?;
    let done = |s: i64| s == MediaStatus::Available as i64 || s == MediaStatus::Deleted as i64;
    let mut completed = Vec::new();
    for request in related {
        let complete = if media.is_movie() {
            done(status_of(media, is4k))
        } else {
            let mut all = true;
            for mut rs in seasons_of(app, request.id).await {
                let Some(current) = seasons.iter().find(|s| s.season_number == rs.season_number)
                else {
                    all = false;
                    continue;
                };
                let now = season_status(current, is4k);
                let was = old
                    .iter()
                    .find(|s| s.season_number == rs.season_number)
                    .map(|s| season_status(s, is4k));
                if (Some(now) != was || rs.status == RequestStatus::Completed as i64) && done(now) {
                    rs.status = RequestStatus::Completed as i64;
                    save(&app.db, &mut rs).await?;
                } else {
                    all = false;
                }
            }
            all
        };
        if complete {
            completed.push(request);
        }
    }
    for mut r in completed {
        r.status = RequestStatus::Completed as i64;
        save_request(app, &mut r).await?;
    }
    Ok(())
}

/// A request as Seerr's API sends it, with its media, users and seasons
pub async fn request_json(app: &AppRef, request: &MediaRequest) -> Value {
    let mut m = request.json();
    let media = find::<Media>(&app.db, request.media_id.unwrap_or(0))
        .await
        .ok()
        .flatten();
    let seasons = seasons_of(app, request.id).await;
    m.insert(
        "seasons".into(),
        Value::Array(seasons.iter().map(|s| Value::Object(s.json())).collect()),
    );
    m.insert("seasonCount".into(), json!(seasons.len()));
    if let Some(media) = media {
        m.insert("media".into(), Value::Object(media_json(app, &media).await));
    }
    let user_json = |u: Option<User>| u.map(|u| u.json()).unwrap_or(Value::Null);
    m.insert(
        "requestedBy".into(),
        user_json(
            User::find(&app.db, request.requested_by_id.unwrap_or(0))
                .await
                .ok()
                .flatten(),
        ),
    );
    m.insert(
        "modifiedBy".into(),
        match request.modified_by_id {
            Some(id) => user_json(User::find(&app.db, id).await.ok().flatten()),
            None => Value::Null,
        },
    );
    Value::Object(m)
}

/// A request as Seerr's lists send it: their queries join the media without its
/// seasons
pub fn list_shape(mut j: Value) -> Value {
    if let Some(media) = j.get_mut("media").and_then(Value::as_object_mut) {
        media.remove("seasons");
    }
    j
}

/// A new request as Seerr answers with the row it just saved: the media as it
/// was joined (no seasons), no season count, seasons only on a series request,
/// and the people's request counts from before this one
pub fn created_shape(mut j: Value, media: Option<Map<String, Value>>) -> Value {
    let Some(o) = j.as_object_mut() else {
        return j;
    };
    if let Some(media) = media {
        o.insert("media".into(), Value::Object(media));
    }
    o.remove("seasonCount");
    if o.get("type").and_then(Value::as_str) == Some("movie") {
        o.remove("seasons");
    }
    if let Some(media) = o.get_mut("media").and_then(Value::as_object_mut) {
        media.remove("seasons");
    }
    // A request that was not approved has no modifiedBy (it stays undefined)
    if o.get("modifiedBy").is_some_and(Value::is_null) {
        o.remove("modifiedBy");
    }
    let requested_by = o.get("requestedBy").and_then(|u| u["id"].as_i64());
    for who in ["requestedBy", "modifiedBy"] {
        if let Some(user) = o.get_mut(who).and_then(Value::as_object_mut)
            && user.get("id").and_then(Value::as_i64) == requested_by
            && let Some(n) = user.get("requestCount").and_then(Value::as_i64)
        {
            user.insert("requestCount".into(), json!((n - 1).max(0)));
        }
    }
    j
}

/// Media with its seasons, as Seerr loads it eagerly
pub async fn media_json(app: &AppRef, media: &Media) -> serde_json::Map<String, Value> {
    let mut m = media.json(&app.settings);
    let seasons = media.seasons(&app.db).await.unwrap_or_default();
    m.insert(
        "seasons".into(),
        Value::Array(seasons.iter().map(|s| Value::Object(s.json())).collect()),
    );
    m
}
