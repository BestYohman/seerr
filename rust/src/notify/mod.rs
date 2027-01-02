//! Notifications: what happened, and who hears about it, through every agent
//! Seerr has (server/lib/notifications in the original).

use crate::permissions::Permission;
use crate::state::AppRef;
use crate::user::User;

pub mod agents;
pub mod email;
pub mod pgp;
pub mod webpush;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum Kind {
    None = 0,
    MediaPending = 2,
    MediaApproved = 4,
    MediaAvailable = 8,
    MediaFailed = 16,
    TestNotification = 32,
    MediaDeclined = 64,
    MediaAutoApproved = 128,
    IssueCreated = 256,
    IssueComment = 512,
    IssueResolved = 1024,
    IssueReopened = 2048,
    MediaAutoRequested = 4096,
}

impl Kind {
    pub fn bit(self) -> i64 {
        self as i64
    }

    /// Seerr's names, used by webhooks and in subjects
    pub fn name(self) -> &'static str {
        match self {
            Kind::None => "NONE",
            Kind::MediaPending => "MEDIA_PENDING",
            Kind::MediaApproved => "MEDIA_APPROVED",
            Kind::MediaAvailable => "MEDIA_AVAILABLE",
            Kind::MediaFailed => "MEDIA_FAILED",
            Kind::TestNotification => "TEST_NOTIFICATION",
            Kind::MediaDeclined => "MEDIA_DECLINED",
            Kind::MediaAutoApproved => "MEDIA_AUTO_APPROVED",
            Kind::IssueCreated => "ISSUE_CREATED",
            Kind::IssueComment => "ISSUE_COMMENT",
            Kind::IssueResolved => "ISSUE_RESOLVED",
            Kind::IssueReopened => "ISSUE_REOPENED",
            Kind::MediaAutoRequested => "MEDIA_AUTO_REQUESTED",
        }
    }
}

/// Seerr's hasNotificationType: test notifications always pass
pub fn has_type(kinds: &[Kind], value: i64) -> bool {
    let total: i64 = kinds.iter().map(|k| k.bit()).sum();
    if total == 0 {
        return true;
    }
    let value = if value & Kind::TestNotification.bit() == 0 {
        value + Kind::TestNotification.bit()
    } else {
        value
    };
    value & total != 0
}

pub fn admin_permission(kind: Kind) -> Permission {
    match kind {
        Kind::MediaPending
        | Kind::MediaApproved
        | Kind::MediaAvailable
        | Kind::MediaFailed
        | Kind::MediaDeclined
        | Kind::MediaAutoApproved => Permission::ManageRequests,
        Kind::IssueCreated | Kind::IssueComment | Kind::IssueResolved | Kind::IssueReopened => {
            Permission::ManageIssues
        }
        _ => Permission::Admin,
    }
}

#[derive(Debug, Clone, Default)]
pub struct MediaInfo {
    pub media_type: String,
    /// A number for movies and series, the ASIN for audiobooks
    pub tmdb_id: String,
    pub tvdb_id: Option<i64>,
    pub status: i64,
    pub status4k: i64,
    pub imdb_id: Option<String>,
    pub jellyfin_media_id: Option<String>,
    pub jellyfin_media_id4k: Option<String>,
    pub rating_key: Option<String>,
    pub rating_key4k: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RequestInfo {
    pub id: i64,
    pub is4k: bool,
    pub requested_by: Option<User>,
    pub modified_by: Option<User>,
    pub seasons: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct IssueInfo {
    pub id: i64,
    pub issue_type: i64,
    pub status: i64,
    pub problem_season: i64,
    pub problem_episode: i64,
    pub created_by: Option<User>,
    pub modified_by: Option<User>,
}

#[derive(Debug, Clone, Default)]
pub struct CommentInfo {
    pub message: String,
    pub user: Option<User>,
}

#[derive(Debug, Clone, Default)]
pub struct Payload {
    pub event: Option<String>,
    pub subject: String,
    pub notify_system: bool,
    pub notify_admin: bool,
    pub notify_user: Option<User>,
    pub media: Option<MediaInfo>,
    pub image: Option<String>,
    pub message: Option<String>,
    pub extra: Vec<(String, String)>,
    pub request: Option<RequestInfo>,
    pub issue: Option<IssueInfo>,
    pub comment: Option<CommentInfo>,
    pub pending_requests_count: Option<i64>,
}

impl Payload {
    pub fn is_book(&self) -> bool {
        self.media.as_ref().is_some_and(|m| m.media_type == "book")
    }
}

/// Seerr's shouldSendAdminNotification
pub fn should_send_admin(kind: Kind, user: &User, payload: &Payload) -> bool {
    let id = Some(user.id);
    let uid = |u: &Option<User>| u.as_ref().map(|u| u.id);
    id != uid(&payload.notify_user)
        && user.has_permission(admin_permission(kind))
        && (kind != Kind::MediaAutoApproved
            || id
                != payload.request.as_ref().and_then(|r| {
                    r.modified_by
                        .as_ref()
                        .or(r.requested_by.as_ref())
                        .map(|u| u.id)
                }))
        && (kind != Kind::IssueCreated
            || id != payload.issue.as_ref().and_then(|i| uid(&i.created_by)))
        && (kind != Kind::IssueComment || id != payload.comment.as_ref().and_then(|c| uid(&c.user)))
        && (!matches!(kind, Kind::IssueResolved | Kind::IssueReopened)
            || id != payload.issue.as_ref().and_then(|i| uid(&i.modified_by)))
}

/// Sends a notification through every agent that is turned on, in the background
pub fn send(app: &AppRef, kind: Kind, payload: Payload) {
    let app = app.clone();
    tokio::spawn(async move {
        agents::send_all(&app, kind, &payload).await;
    });
}
