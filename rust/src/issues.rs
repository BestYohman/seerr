//! Issues and comments, and the notifications Seerr sends about them.

use serde_json::{Value, json};

use crate::entity::issue::{self, Issue, IssueComment};
use crate::entity::media::Media;
use crate::entity::{find, find_where, save};
use crate::notify::{self, CommentInfo, IssueInfo, Kind, Payload};
use crate::permissions::Permission;
use crate::state::AppRef;
use crate::user::User;

async fn title_and_image(app: &AppRef, media: &Media) -> Option<(String, String)> {
    let tmdb = crate::metadata::tmdb(app);
    let (details, title, date) = if media.is_movie() {
        (
            tmdb.movie(media.tmdb_id, None).await.ok()?,
            "title",
            "release_date",
        )
    } else {
        (
            tmdb.tv(media.tmdb_id, None).await.ok()?,
            "name",
            "first_air_date",
        )
    };
    let year: String = details[date]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(4)
        .collect();
    Some((
        format!(
            "{}{}",
            details[title].as_str().unwrap_or(""),
            if year.is_empty() {
                String::new()
            } else {
                format!(" ({year})")
            }
        ),
        format!(
            "https://image.tmdb.org/t/p/w600_and_h900_bestv2{}",
            details["poster_path"].as_str().unwrap_or("")
        ),
    ))
}

fn type_prefix(issue_type: i64) -> String {
    if issue_type != 4 {
        format!("{} ", issue::type_name(issue_type))
    } else {
        String::new()
    }
}

async fn user(app: &AppRef, id: Option<i64>) -> Option<User> {
    User::find(&app.db, id?).await.ok().flatten()
}

async fn info(app: &AppRef, issue: &Issue) -> IssueInfo {
    IssueInfo {
        id: issue.id,
        issue_type: issue.issue_type,
        status: issue.status,
        problem_season: issue.problem_season,
        problem_episode: issue.problem_episode,
        created_by: user(app, issue.created_by_id).await,
        modified_by: user(app, issue.modified_by_id).await,
    }
}

pub async fn comments(app: &AppRef, issue_id: i64) -> Vec<IssueComment> {
    find_where(
        &app.db,
        r#""issueId" = $1 ORDER BY "id""#,
        &[json!(issue_id)],
    )
    .await
    .unwrap_or_default()
}

/// ISSUE_CREATED, ISSUE_RESOLVED or ISSUE_REOPENED
pub async fn notify_issue(app: &AppRef, issue: &Issue, kind: Kind) {
    let Ok(Some(media)) = find::<Media>(&app.db, issue.media_id.unwrap_or(0)).await else {
        return;
    };
    let Some((title, image)) = title_and_image(app, &media).await else {
        return;
    };
    let first = comments(app, issue.id).await.into_iter().next();
    let mut extra = Vec::new();
    if !media.is_movie() && issue.problem_season > 0 {
        extra.push((
            "Affected Season".to_string(),
            issue.problem_season.to_string(),
        ));
        if issue.problem_episode > 0 {
            extra.push((
                "Affected Episode".to_string(),
                issue.problem_episode.to_string(),
            ));
        }
    }
    let info = info(app, issue).await;
    let prefix = type_prefix(issue.issue_type);
    let event = match kind {
        Kind::IssueCreated => format!("New {prefix}Issue Reported"),
        Kind::IssueResolved => format!("{prefix}Issue Resolved"),
        _ => format!("{prefix}Issue Reopened"),
    };
    let created_by = info.created_by.clone();
    let notify_user = created_by.filter(|c| {
        !c.has_permission(Permission::ManageIssues)
            && info.modified_by.as_ref().map(|m| m.id) != Some(c.id)
            && matches!(kind, Kind::IssueResolved | Kind::IssueReopened)
    });
    notify::send(
        app,
        kind,
        Payload {
            event: Some(event),
            subject: title,
            message: first.map(|c| c.message),
            issue: Some(info),
            media: Some(crate::requests::media_info(&media)),
            image: Some(image),
            extra,
            notify_admin: true,
            notify_system: true,
            notify_user,
            ..Default::default()
        },
    );
}

/// Adds an issue and tells people about it
pub async fn create(
    app: &AppRef,
    issue: &mut Issue,
    message: &str,
    author: &User,
) -> anyhow::Result<()> {
    save(&app.db, issue).await?;
    let mut comment = IssueComment {
        message: message.to_string(),
        user_id: Some(author.id),
        issue_id: Some(issue.id),
        ..Default::default()
    };
    save(&app.db, &mut comment).await?;
    notify_issue(app, issue, Kind::IssueCreated).await;
    Ok(())
}

/// Saves a changed issue; a new status is announced as resolved or reopened
pub async fn update(app: &AppRef, issue: &mut Issue) -> anyhow::Result<()> {
    let before = find::<Issue>(&app.db, issue.id).await?;
    if let Some(before) = &before {
        if issue.status == issue::RESOLVED && before.status != issue::RESOLVED {
            notify_issue(app, issue, Kind::IssueResolved).await;
        } else if issue.status == issue::OPEN && before.status != issue::OPEN {
            notify_issue(app, issue, Kind::IssueReopened).await;
        }
    }
    save(&app.db, issue).await
}

/// Adds a comment; every comment after the first is announced
pub async fn add_comment(app: &AppRef, comment: &mut IssueComment) -> anyhow::Result<()> {
    save(&app.db, comment).await?;
    let Some(issue) = find::<Issue>(&app.db, comment.issue_id.unwrap_or(0)).await? else {
        return Ok(());
    };
    let all = comments(app, issue.id).await;
    let Some(first) = all.first() else {
        return Ok(());
    };
    if first.id == comment.id {
        return Ok(());
    }
    let Some(media) = find::<Media>(&app.db, issue.media_id.unwrap_or(0)).await? else {
        return Ok(());
    };
    let Some((title, image)) = title_and_image(app, &media).await else {
        return Ok(());
    };
    let info = info(app, &issue).await;
    let author = user(app, comment.user_id).await;
    let notify_user = info.created_by.clone().filter(|c| {
        !c.has_permission(Permission::ManageIssues) && Some(c.id) != author.as_ref().map(|a| a.id)
    });
    notify::send(
        app,
        Kind::IssueComment,
        Payload {
            event: Some(format!(
                "New Comment on {}Issue",
                type_prefix(issue.issue_type)
            )),
            subject: title,
            message: Some(first.message.clone()),
            comment: Some(CommentInfo {
                message: comment.message.clone(),
                user: author,
            }),
            issue: Some(info),
            media: Some(crate::requests::media_info(&media)),
            image: Some(image),
            notify_admin: true,
            notify_system: true,
            notify_user,
            ..Default::default()
        },
    );
    Ok(())
}

/// An issue as the API sends it, with who made it, its media and comments
pub async fn issue_json(app: &AppRef, issue: &Issue, with_comments: bool) -> Value {
    let mut m = issue.json();
    let user_json = |u: Option<User>| u.map(|u| u.filtered()).unwrap_or(Value::Null);
    m.insert(
        "createdBy".into(),
        user_json(user(app, issue.created_by_id).await),
    );
    m.insert(
        "modifiedBy".into(),
        user_json(user(app, issue.modified_by_id).await),
    );
    if let Ok(Some(media)) = find::<Media>(&app.db, issue.media_id.unwrap_or(0)).await {
        m.insert(
            "media".into(),
            Value::Object(crate::requests::media_json(app, &media).await),
        );
    }
    if with_comments {
        let mut list = Vec::new();
        for c in comments(app, issue.id).await {
            let mut cm = c.json();
            cm.insert("user".into(), user_json(user(app, c.user_id).await));
            list.push(Value::Object(cm));
        }
        m.insert("comments".into(), Value::Array(list));
    }
    Value::Object(m)
}
