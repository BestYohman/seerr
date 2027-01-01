//! The dialogs and panels that open from a title page: adding to the
//! blocklist (BlocklistModal), reporting an issue (CreateIssueModal) and
//! managing the title (ManageSlideOver with RequestBlock, IssueBlock and
//! BlocklistBlock). Each is a page of its own.

use axum::extract::Path;
use axum::response::Response;
use maud::{Markup, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind};
use super::cards::status;
use super::discover::request_status;
use super::widgets::{self, Dialog, DialogButton, Look, Size};
use super::{Ctx, flash_cookie, form_urlencoded_pairs, layout, safe_next, see_other};
use crate::icons::{self, outline, solid};
use crate::permissions::Permission;
use crate::{t, tt};

fn back_or(ctx: &Ctx, default: String) -> String {
    ctx.query_param("back")
        .map(|b| safe_next(Some(&b)))
        .filter(|b| b != "/")
        .unwrap_or(default)
}

fn name_of(data: &Value) -> String {
    data["title"]
        .as_str()
        .or(data["name"].as_str())
        .unwrap_or("")
        .to_string()
}

fn has(ctx: &Ctx, list: &[Permission]) -> bool {
    ctx.viewer.user.as_ref().is_some_and(|u| u.has_any(list))
}

// ---------------------------------------------------------------- blocklist

async fn blocklist_dialog(ctx: Ctx, kind: &'static str, id: String) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/{kind}/{id}"), None).await;
    if code != 200 {
        return widgets::error_page(&ctx, 404);
    }
    let back = back_or(&ctx, format!("/{kind}/{id}"));
    let name = name_of(&data);
    let what = tt!(
        lang,
        match kind {
            "collection" => "i18n.collection",
            "movie" => "i18n.movie",
            _ => "i18n.tvshow",
        }
    );
    let dialog = Dialog {
        title: Some(format!("{} {what}", tt!(lang, "i18n.blocklist"))),
        subtitle: Some(name.clone()),
        backdrop: Some(ctx.tmdb_image(
            "w1920_and_h800_multi_faces/",
            data["backdropPath"].as_str().unwrap_or("undefined"),
        )),
        action: "/actions/blocklist-add".into(),
        body: html! {
            input type="hidden" name="back" value=(back);
            input type="hidden" name="tmdbId" value=(data["id"]);
            input type="hidden" name="mediaType" value=(kind);
            input type="hidden" name="title" value=(name);
        },
        ok: Some(DialogButton {
            text: tt!(lang, "i18n.blocklist"),
            look: Look::Danger,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: None,
        tertiary: None,
        cancel: Some(DialogButton {
            text: tt!(lang, "i18n.cancel"),
            look: Look::Default,
            op: None,
            href: Some(back.clone()),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(&ctx, &name, widgets::dialog(&ctx, dialog)))
}

pub async fn movie_blocklist(ctx: Ctx, Path(id): Path<String>) -> Response {
    blocklist_dialog(ctx, "movie", id).await
}
pub async fn tv_blocklist(ctx: Ctx, Path(id): Path<String>) -> Response {
    blocklist_dialog(ctx, "tv", id).await
}
pub async fn collection_blocklist(ctx: Ctx, Path(id): Path<String>) -> Response {
    blocklist_dialog(ctx, "collection", id).await
}

// ---------------------------------------------------------------- issues

/// issueOptions, in Seerr's order
pub const ISSUE_TYPES: [(i64, &str); 4] = [
    (1, "components.IssueModal.issueVideo"),
    (2, "components.IssueModal.issueAudio"),
    (3, "components.IssueModal.issueSubtitles"),
    (4, "components.IssueModal.issueOther"),
];

async fn issue_dialog(ctx: Ctx, kind: &'static str, id: String, body: Option<String>) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    let (code, data) = ctx.api("GET", &format!("/{kind}/{id}"), None).await;
    if code != 200 {
        return widgets::error_page(&ctx, 404);
    }
    let scope = "components.IssueModal.CreateIssueModal";
    let back = back_or(&ctx, format!("/{kind}/{id}"));
    let name = name_of(&data);
    let four_tv = super::titles::four_k_enabled(&ctx, "tv")
        && has(&ctx, &[Permission::Request4k, Permission::Request4kTv]);
    let available: Vec<i64> = data["mediaInfo"]["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            let st = s["status"].as_i64().unwrap_or(0);
            let st4k = s["status4k"].as_i64().unwrap_or(0);
            st == status::AVAILABLE
                || st == status::PARTIALLY_AVAILABLE
                || (four_tv && (st4k == status::AVAILABLE || st4k == status::PARTIALLY_AVAILABLE))
        })
        .filter_map(|s| s["seasonNumber"].as_i64())
        .collect();
    let form = body
        .as_deref()
        .map(form_urlencoded_pairs)
        .unwrap_or_default();
    let field = |k: &str| form.iter().find(|(fk, _)| fk == k).map(|(_, v)| v.clone());
    let issue_type = field("issueType")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(1);
    let message = field("message").unwrap_or_default();
    let mut season = field("problemSeason")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(if available.len() == 1 {
            available[0]
        } else {
            0
        });
    if available.len() == 1 {
        season = available[0];
    }
    let episode = field("problemEpisode")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let mut error = None;
    if body.is_some() && field("op").as_deref() == Some("ok") {
        if message.trim().is_empty() {
            error = Some(tt!(lang, &format!("{scope}.validationMessageRequired")));
        } else {
            let payload = json!({
                "issueType": issue_type,
                "message": message,
                "mediaId": data["mediaInfo"]["id"],
                "problemSeason": season,
                "problemEpisode": if season > 0 { episode } else { 0 },
            });
            return match ctx.api("POST", "/issue", Some(&payload)).await {
                (200..=299, issue) => {
                    let toast = html! {
                        div { (t!(lang, &format!("{scope}.toastSuccessCreate"), title = name.as_str())) }
                        a href={ "/issues/" (issue["id"]) } class=(widgets::button_class(Look::Default, Size::Md, "mt-4")) {
                            span class="flex items-center" {
                                span { (t!(lang, &format!("{scope}.toastviewissue"))) }
                                (icons::line(outline::ARROW_RIGHT_CIRCLE, ""))
                            }
                        }
                    };
                    see_other(&back, &[flash_cookie("success", &toast.into_string())])
                }
                _ => see_other(
                    &ctx.here(),
                    &[flash_cookie(
                        "error",
                        &tt!(lang, &format!("{scope}.toastFailedCreate")),
                    )],
                ),
            };
        }
    }
    let episodes = data["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["seasonNumber"] == season)
        .and_then(|s| s["episodeCount"].as_i64())
        .unwrap_or(0);
    let body = html! {
        input type="hidden" name="back" value=(back);
        @if kind == "tv" {
            div class="form-row" {
                label for="problemSeason" class="text-label" {
                    (t!(lang, &format!("{scope}.problemseason")))
                    span class="label-required" { "*" }
                }
                div class="form-input-area" {
                    div class="form-input-field" {
                        @if available.len() == 1 { input type="hidden" name="problemSeason" value=(season); }
                        select id="problemSeason" name="problemSeason" disabled[available.len() == 1] data-dialog-refresh {
                            @if available.len() > 1 {
                                option value="0" selected[season == 0] { (t!(lang, &format!("{scope}.allseasons"))) }
                            }
                            @for s in &available {
                                option value=(s) selected[*s == season] {
                                    @if *s == 0 { (t!(lang, &format!("{scope}.extras"))) }
                                    @else { (t!(lang, &format!("{scope}.season"), seasonNumber = *s)) }
                                }
                            }
                        }
                    }
                }
            }
            @if season > 0 {
                div class="form-row mb-2" {
                    label for="problemEpisode" class="text-label" {
                        (t!(lang, &format!("{scope}.problemepisode")))
                        span class="label-required" { "*" }
                    }
                    div class="form-input-area" {
                        div class="form-input-field" {
                            select id="problemEpisode" name="problemEpisode" {
                                option value="0" { (t!(lang, &format!("{scope}.allepisodes"))) }
                                @for e in 1..=episodes {
                                    option value=(e) selected[e == episode] { (t!(lang, &format!("{scope}.episode"), episodeNumber = e)) }
                                }
                            }
                        }
                    }
                }
            }
            noscript {
                button type="submit" name="op" value="refresh" class=(widgets::button_class(Look::Default, Size::Sm, "mb-2")) { (t!(lang, "rust.dialog.update")) }
            }
        }
        fieldset class="mt-4" {
            legend class="sr-only" { "Select an Issue" }
            div class="-space-y-px overflow-hidden rounded-md bg-gray-800/30" {
                @for (i, (value, key)) in ISSUE_TYPES.iter().enumerate() {
                    label class={ "relative flex cursor-pointer border border-gray-500 p-4 focus-within:outline-none has-[:checked]:z-10 has-[:checked]:border-indigo-500 has-[:checked]:bg-indigo-400/20 "
                        (if i == 0 { "rounded-tl-md rounded-tr-md" } else { "" }) " "
                        (if i == ISSUE_TYPES.len() - 1 { "rounded-bl-md rounded-br-md" } else { "" }) } {
                        input type="radio" name="issueType" value=(value) checked[*value == issue_type] class="peer sr-only";
                        span class="mt-0.5 flex h-4 w-4 cursor-pointer items-center justify-center rounded-full border border-gray-300 bg-white peer-checked:border-transparent peer-checked:bg-indigo-600 peer-focus-visible:ring-2 peer-focus-visible:ring-indigo-300 peer-focus-visible:ring-offset-2" aria-hidden="true" {
                            span class="h-1.5 w-1.5 rounded-full bg-white" {}
                        }
                        div class="ml-3 flex flex-col" {
                            span class="block text-sm font-medium text-gray-100" { (t!(lang, key)) }
                        }
                    }
                }
            }
        }
        div class="mt-4 flex-col space-y-2" {
            label for="message" {
                (t!(lang, &format!("{scope}.whatswrong")))
                span class="label-required" { "*" }
            }
            textarea name="message" id="message" class="h-28" required
                placeholder=(tt!(lang, &format!("{scope}.providedetail")))
                aria-invalid=[error.is_some().then_some("true")]
                aria-describedby=[error.is_some().then_some("message-error")] { (message) }
            @if let Some(e) = &error {
                div class="error" role="alert" id="message-error" { (e) }
            }
        }
    };
    let dialog = Dialog {
        title: Some(tt!(lang, &format!("{scope}.reportissue"))),
        subtitle: Some(name.clone()),
        backdrop: Some(ctx.tmdb_image(
            "w1920_and_h800_multi_faces/",
            data["backdropPath"].as_str().unwrap_or("undefined"),
        )),
        action: ctx.here(),
        body,
        ok: Some(DialogButton {
            text: tt!(lang, &format!("{scope}.submitissue")),
            look: Look::Primary,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: None,
        tertiary: None,
        cancel: Some(DialogButton {
            text: tt!(lang, "i18n.close"),
            look: Look::Default,
            op: None,
            href: Some(back.clone()),
            disabled: false,
        }),
        multipart: false,
    };
    ctx.render(layout::page(&ctx, &name, widgets::dialog(&ctx, dialog)))
}

pub async fn movie_issue(ctx: Ctx, Path(id): Path<String>) -> Response {
    issue_dialog(ctx, "movie", id, None).await
}
pub async fn movie_issue_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    issue_dialog(ctx, "movie", id, Some(body)).await
}
pub async fn tv_issue(ctx: Ctx, Path(id): Path<String>) -> Response {
    issue_dialog(ctx, "tv", id, None).await
}
pub async fn tv_issue_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    issue_dialog(ctx, "tv", id, Some(body)).await
}

// ---------------------------------------------------------------- manage

/// ConfirmButton: the first press asks "Are you sure?", the second does it.
/// A details element, so it works without JavaScript.
pub fn confirm_button(
    ctx: &Ctx,
    action: &str,
    fields: &[(&str, String)],
    back: &str,
    content: Markup,
    extra: &str,
) -> Markup {
    let lang = ctx.lang();
    html! {
        details class={ "group relative " (extra) } data-confirm {
            summary class=(widgets::button_class(Look::Danger, Size::Md, "relative w-full list-none overflow-hidden group-open:hidden")) {
                span class="flex items-center" { (content) }
            }
            form method="post" action={ "/actions/" (action) } class="hidden group-open:block" {
                (ctx.csrf_field())
                input type="hidden" name="back" value=(back);
                @for (k, v) in fields { input type="hidden" name=(k) value=(v); }
                button type="submit" class=(widgets::button_class(Look::Danger, Size::Md, "w-full")) {
                    span class="flex items-center" { (t!(lang, "i18n.areyousure")) }
                }
            }
        }
    }
}

fn user_link(ctx: &Ctx, u: &Value) -> String {
    if u["id"].as_i64() == ctx.viewer.user.as_ref().map(|me| me.id) {
        "/profile".into()
    } else {
        format!("/users/{}", u["id"])
    }
}

fn avatar(ctx: &Ctx, src: &str, class: &str) -> Markup {
    let _ = ctx;
    html! { img src=(src) alt="" class=(class) width="20" height="20"; }
}

/// useRequestOverride: what a request chose that differs from the defaults
async fn request_overrides(ctx: &Ctx, request: &Value) -> Vec<(&'static str, String)> {
    let service = if request["type"] == "movie" {
        "radarr"
    } else {
        "sonarr"
    };
    let Some(server_id) = request["serverId"].as_i64() else {
        return Vec::new();
    };
    let (all, data) = futures::join!(
        ctx.fetch(format!("/service/{service}")),
        ctx.fetch(format!("/service/{service}/{server_id}"))
    );
    let (Some(all), Some(data)) = (all, data) else {
        return Vec::new();
    };
    let list = all.as_array().cloned().unwrap_or_default();
    let is4k = request["is4k"].as_bool().unwrap_or(false);
    let default = list
        .iter()
        .find(|s| s["is4k"].as_bool() == Some(is4k) && s["isDefault"] == true);
    let active = list.iter().find(|s| s["id"] == server_id);
    let mut out = Vec::new();
    let scope = "components.RequestBlock";
    if let Some(a) = active
        && default.and_then(|d| d["id"].as_i64()) != Some(server_id)
    {
        out.push(("server", a["name"].as_str().unwrap_or("").to_string()));
    }
    let _ = scope;
    if default.map(|d| &d["activeProfileId"]) != Some(&request["profileId"])
        && let Some(p) = data["profiles"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == request["profileId"])
    {
        out.push((
            "profilechanged",
            p["name"].as_str().unwrap_or("").to_string(),
        ));
    }
    if default.map(|d| &d["activeDirectory"]) != Some(&request["rootFolder"])
        && let Some(f) = request["rootFolder"].as_str().filter(|f| !f.is_empty())
    {
        out.push(("rootfolder", f.to_string()));
    }
    if request["type"] == "tv"
        && default.map(|d| &d["activeLanguageProfileId"]) != Some(&request["languageProfileId"])
        && let Some(l) = data["languageProfiles"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|l| l["id"] == request["languageProfileId"])
    {
        out.push((
            "languageprofile",
            l["name"].as_str().unwrap_or("").to_string(),
        ));
    }
    out
}

fn icon_tip(label: &str, icon: Markup) -> Markup {
    html! { span data-tip=(label) class="flex-shrink-0" { span class="sr-only" { (label) } (icon) } }
}

/// RequestBlock
async fn request_block(ctx: &Ctx, request: &Value, here: &str) -> Markup {
    let lang = ctx.lang();
    let scope = "components.RequestBlock";
    let overrides = request_overrides(ctx, request).await;
    let id = request["id"].as_i64().unwrap_or(0);
    let st = request["status"].as_i64().unwrap_or(0);
    let edit_href = format!(
        "/{}/{}/request?edit={id}{}&back={}",
        request["type"].as_str().unwrap_or("movie"),
        request["media"]["tmdbId"],
        if request["is4k"] == true {
            "&is4k=1"
        } else {
            ""
        },
        urlencoding::encode(here)
    );
    let fields = vec![("id", id.to_string())];
    let action = |name: &str, look: Look, extra: &str, label: String, icon: Markup| {
        widgets::action_button(
            ctx,
            widgets::ActionButton {
                action: name,
                fields: fields.clone(),
                label: &label,
                look,
                extra,
                content: icon,
                icon_only: true,
            },
        )
    };
    let person = |u: &Value| {
        html! {
            a href=(user_link(ctx, u)) class="flex items-center font-semibold text-gray-100 transition duration-300 hover:text-white hover:underline" {
                span class="avatar-sm" { (avatar(ctx, u["avatar"].as_str().unwrap_or(""), "avatar-sm object-cover")) }
                (u["displayName"].as_str().unwrap_or(""))
            }
        }
    };
    let seasons = request["seasons"].as_array().cloned().unwrap_or_default();
    html! {
        div class="block" {
            div class="px-4 py-3 text-gray-300" {
                div class="flex items-center justify-between" {
                    div class="mr-6 min-w-0 flex-1 flex-col items-center text-sm leading-5" {
                        div class="white mb-1 flex flex-nowrap" {
                            span class="flex w-40 items-center truncate md:w-auto" {
                                (icon_tip(&tt!(lang, &format!("{scope}.requestedby")), icons::line(outline::USER, "mr-1.5 h-5 w-5 min-w-0 flex-shrink-0")))
                                (person(&request["requestedBy"]))
                            }
                        }
                        @if request["modifiedBy"].is_object() {
                            div class="flex flex-nowrap" {
                                span class="flex w-40 items-center truncate md:w-auto" {
                                    (icon_tip(&tt!(lang, &format!("{scope}.lastmodifiedby")), icons::line(outline::EYE, "mr-1.5 h-5 w-5 flex-shrink-0")))
                                    (person(&request["modifiedBy"]))
                                }
                            }
                        }
                    }
                    div class="ml-2 flex flex-shrink-0 flex-wrap" {
                        @if st == request_status::PENDING {
                            (action("request-approve", Look::Success, "mr-1", tt!(lang, &format!("{scope}.approve")), icons::solid(solid::CHECK, "icon-sm")))
                            (action("request-decline", Look::Danger, "mr-1", tt!(lang, &format!("{scope}.decline")), icons::solid(solid::X_MARK, "")))
                            @let edit = tt!(lang, &format!("{scope}.edit"));
                            a href=(edit_href) class=(widgets::button_class(Look::Warning, Size::Md, "")) aria-label=(edit) data-tip=(edit) {
                                span class="flex items-center" { (icons::solid(solid::PENCIL, "icon-sm")) }
                            }
                        } @else {
                            (action("request-delete", Look::Danger, "", tt!(lang, &format!("{scope}.delete")), icons::solid(solid::TRASH, "icon-sm")))
                        }
                    }
                }
                div class="mt-2 sm:flex sm:justify-between" {
                    div class="sm:flex" {
                        div class="mr-6 flex items-center text-sm leading-5" {
                            @if request["is4k"] == true { span class="mr-1" { (badges::badge(BadgeKind::Warning, None, "", html! { "4K" })) } }
                            @match st {
                                request_status::APPROVED => (badges::badge(BadgeKind::Success, None, "", t!(lang, "i18n.approved"))),
                                request_status::DECLINED => (badges::badge(BadgeKind::Danger, None, "", t!(lang, "i18n.declined"))),
                                request_status::PENDING => (badges::badge(BadgeKind::Warning, None, "", t!(lang, "i18n.pending"))),
                                request_status::FAILED => (badges::badge(BadgeKind::Danger, None, "", t!(lang, "i18n.failed"))),
                                request_status::COMPLETED => (badges::badge(BadgeKind::Success, None, "", t!(lang, "i18n.completed"))),
                                _ => {}
                            }
                        }
                    }
                    div class="mt-2 flex items-center text-sm leading-5 sm:mt-0" {
                        (icon_tip(&tt!(lang, &format!("{scope}.requestdate")), icons::line(outline::CALENDAR, "mr-1.5 h-5 w-5 flex-shrink-0")))
                        span { (badges::time(request["createdAt"].as_str().unwrap_or(""), "date")) }
                    }
                }
                @if !seasons.is_empty() {
                    div class="mt-2 flex flex-col text-sm" {
                        div class="mb-1 font-medium" { (t!(lang, &format!("{scope}.seasons"), seasonCount = seasons.len() as i64)) }
                        div {
                            @for s in &seasons {
                                span class="mb-1 mr-2 inline-block" {
                                    (badges::badge(BadgeKind::Default, None, "", html! {
                                        @if s["seasonNumber"] == 0 { (t!(lang, "i18n.specials")) } @else { (s["seasonNumber"]) }
                                    }))
                                }
                            }
                        }
                    }
                }
                @if !overrides.is_empty() {
                    div class="mb-1 mt-4 text-sm" { (t!(lang, &format!("{scope}.requestoverrides"))) }
                    ul class="divide-y divide-gray-700 rounded-md bg-gray-800 px-2 text-xs" {
                        @for (key, value) in &overrides {
                            li class="flex justify-between px-1 py-2" {
                                span class={ "font-bold" (if *key == "rootfolder" || *key == "languageprofile" { " mr-2" } else { "" }) } { (t!(lang, &format!("{scope}.{key}"))) }
                                span { (value) }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// IssueBlock
fn issue_block(ctx: &Ctx, issue: &Value) -> Markup {
    let lang = ctx.lang();
    let Some((_, key)) = ISSUE_TYPES.iter().find(|(t, _)| issue["issueType"] == *t) else {
        return html! {};
    };
    let view = tt!(lang, "components.IssueBlock.viewissue");
    html! {
        div class="px-4 py-3 text-gray-300" {
            div class="flex items-center justify-between" {
                div class="mr-6 min-w-0 flex-1 flex-col items-center text-sm leading-5" {
                    div class="flex flex-nowrap" {
                        (icons::line(outline::EXCLAMATION_TRIANGLE, "mr-1.5 h-5 w-5 flex-shrink-0"))
                        span class="w-40 truncate md:w-auto" { (t!(lang, key)) }
                    }
                    div class="white mb-1 flex flex-nowrap" {
                        (icons::line(outline::USER, "mr-1.5 h-5 w-5 min-w-0 flex-shrink-0"))
                        span class="w-40 truncate md:w-auto" {
                            a href=(user_link(ctx, &issue["createdBy"])) class="font-semibold text-gray-100 transition duration-300 hover:text-white hover:underline" {
                                (issue["createdBy"]["displayName"].as_str().unwrap_or(""))
                            }
                        }
                    }
                    div class="white mb-1 flex flex-nowrap" {
                        (icons::line(outline::CALENDAR, "mr-1.5 h-5 w-5 min-w-0 flex-shrink-0"))
                        span class="w-40 truncate md:w-auto" { (badges::time(issue["createdAt"].as_str().unwrap_or(""), "date")) }
                    }
                }
                div class="ml-2 flex flex-shrink-0 flex-wrap" {
                    a href={ "/issues/" (issue["id"]) } class=(widgets::button_class(Look::Primary, Size::Md, "")) aria-label=(view) {
                        span class="flex items-center" { (icons::line(outline::EYE, "")) }
                    }
                }
            }
        }
    }
}

/// BlocklistBlock
async fn blocklist_block(ctx: &Ctx, tmdb_id: &Value, media_type: &str, back: &str) -> Markup {
    let lang = ctx.lang();
    let Some(data) = ctx
        .get(&format!("/blocklist/{tmdb_id}?mediaType={media_type}"))
        .await
    else {
        return html! {};
    };
    let remove = tt!(lang, "i18n.removefromBlocklist");
    let tags = match data["blocklistedTags"].as_str().filter(|t| !t.is_empty()) {
        Some(t) => Some(super::blocklist::tags_badge(ctx, t).await),
        None => None,
    };
    html! {
        div class="px-4 py-3 text-gray-300" {
            div class="flex items-center justify-between" {
                div class="mr-6 min-w-0 flex-1 flex-col items-center text-sm leading-5" {
                    div class="white mb-1 flex flex-nowrap" {
                        @if data["user"].is_object() {
                            (icon_tip(&tt!(lang, "component.BlocklistBlock.blocklistedby"), icons::line(outline::USER, "mr-1.5 h-5 w-5 min-w-0 flex-shrink-0")))
                            span class="w-40 truncate md:w-auto" {
                                a href=(user_link(ctx, &data["user"])) {
                                    span class="font-semibold text-gray-100 transition duration-300 hover:text-white hover:underline" { (data["user"]["displayName"].as_str().unwrap_or("")) }
                                }
                            }
                        } @else if let Some(badge) = &tags {
                            span class="w-40 truncate md:w-auto" { (t!(lang, "component.BlocklistBlock.blocklistedby")) ": " }
                            (badge)
                        }
                    }
                }
                div class="ml-2 flex flex-shrink-0 flex-wrap" {
                    form method="post" action="/actions/blocklist-remove" class="contents" {
                        (ctx.csrf_field())
                        input type="hidden" name="back" value=(back);
                        input type="hidden" name="tmdbId" value=(data["tmdbId"]);
                        input type="hidden" name="mediaType" value=(media_type);
                        input type="hidden" name="title" value=(data["title"].as_str().unwrap_or(""));
                        button type="submit" class=(widgets::button_class(Look::Danger, Size::Md, "")) aria-label=(remove) data-tip=(remove) {
                            span class="flex items-center" { (icons::solid(solid::TRASH, "icon-sm")) }
                        }
                    }
                }
            }
            div class="mt-2 sm:flex sm:justify-between" {
                div class="sm:flex" {
                    div class="mr-6 flex items-center text-sm leading-5" {
                        (badges::badge(BadgeKind::Danger, None, "", t!(lang, "i18n.blocklisted")))
                    }
                }
                div class="mt-2 flex items-center text-sm leading-5 sm:mt-0" {
                    (icon_tip(&tt!(lang, "component.BlocklistBlock.blocklistdate"), icons::line(outline::CALENDAR, "mr-1.5 h-5 w-5 flex-shrink-0")))
                    span { (badges::time(data["createdAt"].as_str().unwrap_or(""), "date")) }
                }
            }
        }
    }
}

fn play_counts(ctx: &Ctx, w: &Value, tautulli: bool) -> Markup {
    let lang = ctx.lang();
    let scope = "components.ManageSlideOver";
    let plays = |n: i64| {
        crate::i18n::html(
            lang,
            &format!("{scope}.plays"),
            &[
                ("playCount", n.into()),
                (
                    "strong",
                    maud::PreEscaped("<strong class=\"text-2xl font-semibold\">".to_string())
                        .into(),
                ),
            ],
        )
    };
    let users = w["users"].as_array().cloned().unwrap_or_default();
    html! {
        div class={ "grid grid-cols-1 divide-y divide-gray-700 overflow-hidden border-gray-700 text-sm text-gray-300 shadow " (if tautulli { "rounded-t-md border-x border-t" } else { "rounded-md border" }) } {
            div class="grid grid-cols-3 divide-x divide-gray-700" {
                div class="px-4 py-3" {
                    div class="font-bold" { (t!(lang, &format!("{scope}.pastdays"), days = 7)) }
                    div class="text-white" { (plays(w["playCount7Days"].as_i64().unwrap_or(0))) }
                }
                div class="px-4 py-3" {
                    div class="font-bold" { (t!(lang, &format!("{scope}.pastdays"), days = 30)) }
                    div class="text-white" { (plays(w["playCount30Days"].as_i64().unwrap_or(0))) }
                }
                div class="px-4 py-3" {
                    div class="font-bold" { (t!(lang, &format!("{scope}.alltime"))) }
                    div class="text-white" { (plays(w["playCount"].as_i64().unwrap_or(0))) }
                }
            }
            @if !users.is_empty() {
                div class="flex flex-row space-x-2 px-4 pb-2 pt-3" {
                    span class="shrink-0 font-bold leading-8" { (t!(lang, &format!("{scope}.playedby"))) }
                    span class="flex flex-row flex-wrap" {
                        @for u in &users {
                            @let name = u["displayName"].as_str().unwrap_or("");
                            a href=(user_link(ctx, u)) class="z-0 -mr-2 mb-1 shrink-0 hover:z-50" data-tip=(name) {
                                img src=(u["avatar"].as_str().unwrap_or("")) alt=(name) width="32" height="32"
                                    class="h-8 w-8 scale-100 transform-gpu rounded-full object-cover ring-1 ring-gray-500 transition duration-300 hover:scale-105";
                            }
                        }
                    }
                }
            }
        }
    }
}

fn ghost_link(href: &str, extra: &str, content: Markup) -> Markup {
    html! {
        a href=(href) target="_blank" rel="noreferrer" class="block" {
            span class=(widgets::button_class(Look::Ghost, Size::Md, extra)) {
                span class="flex items-center" { (content) }
            }
        }
    }
}

async fn manage(ctx: Ctx, kind: &'static str, id: String) -> Response {
    if let Err(r) = ctx.guard() {
        return r;
    }
    let lang = ctx.lang();
    if !has(&ctx, &[Permission::ManageRequests]) {
        return see_other(&format!("/{kind}/{id}"), &[]);
    }
    let (code, data) = ctx.api("GET", &format!("/{kind}/{id}"), None).await;
    if code != 200 {
        return widgets::error_page(&ctx, 404);
    }
    let scope = "components.ManageSlideOver";
    let media = &data["mediaInfo"];
    let title_page = format!("/{kind}/{id}");
    let back = back_or(&ctx, title_page.clone());
    let here = ctx.here();
    let admin = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(Permission::Admin));
    let media_id = media["id"].clone();
    let watch = if ctx.app.settings.i64("/main/mediaServerType") == 1 && media.is_object() && admin
    {
        ctx.get(&format!("/media/{media_id}/watch_data")).await
    } else {
        None
    };
    let (radarr, sonarr) = if admin {
        futures::join!(ctx.get("/settings/radarr"), ctx.get("/settings/sonarr"))
    } else {
        (None, None)
    };
    let services = if media["mediaType"] == "movie" {
        radarr
    } else {
        sonarr
    };
    let default_service = |four: bool| {
        let key = if four { "serviceId4k" } else { "serviceId" };
        services
            .as_ref()
            .and_then(Value::as_array)
            .is_some_and(|l| {
                l.iter().any(|s| {
                    s["isDefault"] == true && (!four || s["is4k"] == true) && s["id"] == media[key]
                })
            })
    };
    let requests: Vec<Value> = media["requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["status"] != request_status::DECLINED)
        .cloned()
        .collect();
    let mut request_blocks = Vec::new();
    for r in &requests {
        let mut r = r.clone();
        if r["media"].is_null() {
            r["media"] = json!({ "tmdbId": media["tmdbId"] });
        }
        request_blocks.push(request_block(&ctx, &r, &here).await);
    }
    let open_issues: Vec<Value> = media["issues"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["status"] == 1)
        .cloned()
        .collect();
    let blocklisted = media["status"] == status::BLOCKLISTED;
    let blocklist = if blocklisted {
        Some(
            blocklist_block(
                &ctx,
                &media["tmdbId"],
                media["mediaType"].as_str().unwrap_or(kind),
                &title_page,
            )
            .await,
        )
    } else {
        None
    };
    let arr = if kind == "movie" { "Radarr" } else { "Sonarr" };
    let kind_word = tt!(
        lang,
        &format!(
            "{scope}.{}",
            if kind == "movie" { "movie" } else { "tvshow" }
        )
    );
    let dedupe = |list: &Value| {
        let mut seen = std::collections::HashSet::new();
        list.as_array()
            .into_iter()
            .flatten()
            .filter(|d| seen.insert(d["downloadId"].as_str().unwrap_or("").to_string()))
            .cloned()
            .collect::<Vec<_>>()
    };
    let dl = dedupe(&media["downloadStatus"]);
    let dl4k = dedupe(&media["downloadStatus4k"]);
    let watch_data = watch.as_ref().map(|w| &w["data"]).filter(|d| d.is_object());
    let watch_data4k = watch
        .as_ref()
        .map(|w| &w["data4k"])
        .filter(|d| d.is_object());
    let str_of = |k: &str| media[k].as_str().filter(|s| !s.is_empty());
    let heading = tt!(
        lang,
        &format!("{scope}.manageModalTitle"),
        mediaType = tt!(
            lang,
            if kind == "movie" {
                "i18n.movie"
            } else {
                "i18n.tvshow"
            }
        )
    );
    let name = name_of(&data);
    let available_fields = |four: bool| {
        let mut f = vec![("id", media_id.to_string()), ("is4k", four.to_string())];
        if kind == "tv" {
            let numbers: Vec<String> = data["seasons"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["seasonNumber"].as_i64())
                .map(|n| n.to_string())
                .collect();
            f.push(("seasons", numbers.join(",")));
        }
        f
    };
    let section = |title: Markup, body: Markup| {
        html! {
            div {
                h2 class="mb-2 text-xl font-bold" { (title) }
                (body)
            }
        }
    };
    let content = html! {
        div class="slideover relative mx-auto mt-6 w-full max-w-md" {
            div class="flex flex-col rounded-lg bg-gray-800/80 shadow-xl ring-1 ring-gray-700 backdrop-blur" {
                header class="space-y-1 border-b border-gray-700 px-4 py-4" {
                    div class="flex items-center justify-between space-x-3" {
                        h1 class="text-overseerr text-2xl font-bold leading-7" { (heading) }
                        div class="flex h-7 items-center" {
                            a href=(back) aria-label=(tt!(lang, "i18n.close")) class="text-gray-200 transition duration-150 ease-in-out hover:text-white" {
                                (icons::line(outline::X_MARK, "h-6 w-6"))
                            }
                        }
                    }
                    div { p class="font-semibold leading-5 text-gray-300" { (name) } }
                }
                div class="relative flex-1 px-4 py-6 text-white" {
                    div class="space-y-6" {
                        @if !dl.is_empty() || !dl4k.is_empty() {
                            (section(t!(lang, &format!("{scope}.downloadstatus")), html! {
                                div class="overflow-hidden rounded-md border border-gray-700 shadow" {
                                    ul {
                                        @for d in &dl { li class="border-b border-gray-700 last:border-b-0" data-tip=(d["title"].as_str().unwrap_or("")) { (badges::download_block(&ctx, d, "", false)) } }
                                        @for d in &dl4k { li class="border-b border-gray-700 last:border-b-0" data-tip=(d["title"].as_str().unwrap_or("")) { (badges::download_block(&ctx, d, "", true)) } }
                                    }
                                }
                            }))
                        }
                        @if has(&ctx, &[Permission::ManageIssues, Permission::ViewIssues]) && !open_issues.is_empty() {
                            (section(t!(lang, &format!("{scope}.manageModalIssues")), html! {
                                div class="overflow-hidden rounded-md border border-gray-700 shadow" {
                                    ul { @for i in &open_issues { li class="border-b border-gray-700 last:border-b-0" { (issue_block(&ctx, i)) } } }
                                }
                            }))
                        }
                        @if !request_blocks.is_empty() {
                            (section(t!(lang, &format!("{scope}.manageModalRequests")), html! {
                                div class="overflow-hidden rounded-md border border-gray-700 shadow" {
                                    ul { @for b in &request_blocks { li class="border-b border-gray-700 last:border-b-0" { (b) } } }
                                }
                            }))
                        }
                        @if let Some(b) = &blocklist {
                            (section(t!(lang, "i18n.blocklist"), html! {
                                div class="overflow-hidden rounded-md border border-gray-700 shadow" { (b) }
                            }))
                        }
                        @for four in [false, true] {
                            @let (surl, turl, wdata) = if four {
                                (str_of("serviceUrl4k"), str_of("tautulliUrl4k"), watch_data4k)
                            } else {
                                (str_of("serviceUrl"), str_of("tautulliUrl"), watch_data)
                            };
                            @if admin && (surl.is_some() || turl.is_some() || wdata.is_some()) {
                                (section(t!(lang, &format!("{scope}.{}", if four { "manageModalMedia4k" } else { "manageModalMedia" })), html! {
                                    div class="space-y-2" {
                                        @if wdata.is_some() || turl.is_some() {
                                            div {
                                                @if let Some(w) = wdata { (play_counts(&ctx, w, turl.is_some())) }
                                                @if let Some(t) = turl {
                                                    (ghost_link(t, &format!("w-full {}", if wdata.is_some() { "rounded-t-none" } else { "" }), html! {
                                                        (icons::line(outline::BARS4, "")) span { (t!(lang, &format!("{scope}.opentautulli"))) }
                                                    }))
                                                }
                                            }
                                        }
                                        @if let Some(s) = surl {
                                            (ghost_link(s, "w-full", html! {
                                                (icons::line(outline::SERVER, ""))
                                                span { (t!(lang, &format!("{scope}.{}", if four { "openarr4k" } else { "openarr" }), arr = arr)) }
                                            }))
                                            @if default_service(four) {
                                                div {
                                                    (confirm_button(&ctx, "media-remove-file", &[("id", media_id.to_string()), ("is4k", four.to_string())], &title_page, html! {
                                                        (icons::solid(solid::TRASH, ""))
                                                        span { (t!(lang, &format!("{scope}.{}", if four { "removearr4k" } else { "removearr" }), arr = arr)) }
                                                    }, "w-full"))
                                                    div class="mt-1 text-xs text-gray-400" {
                                                        (t!(lang, &format!("{scope}.manageModalRemoveMediaWarning"), mediaType = kind_word.as_str(), arr = arr))
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }))
                            }
                        }
                        @if admin && media.is_object() && !blocklisted {
                            (section(t!(lang, &format!("{scope}.manageModalAdvanced")), html! {
                                div class="space-y-2" {
                                    @if media["status"] != status::AVAILABLE {
                                        (widgets::action_button(&ctx, widgets::ActionButton {
                                            action: "media-available", fields: available_fields(false), label: "", look: Look::Success, extra: "w-full",
                                            content: html! { (icons::solid(solid::CHECK_CIRCLE, "")) span { (t!(lang, &format!("{scope}.{}", if kind == "movie" { "markavailable" } else { "markallseasonsavailable" }))) } },
                                            icon_only: false,
                                        }))
                                    }
                                    @if media["status4k"] != status::AVAILABLE && super::titles::four_k_enabled(&ctx, "tv") {
                                        (widgets::action_button(&ctx, widgets::ActionButton {
                                            action: "media-available", fields: available_fields(true), label: "", look: Look::Success, extra: "w-full",
                                            content: html! { (icons::solid(solid::CHECK_CIRCLE, "")) span { (t!(lang, &format!("{scope}.{}", if kind == "movie" { "mark4kavailable" } else { "markallseasons4kavailable" }))) } },
                                            icon_only: false,
                                        }))
                                    }
                                    div {
                                        (confirm_button(&ctx, "request-remove-media", &[("id", media_id.to_string())], &title_page, html! {
                                            (icons::solid(solid::DOCUMENT_MINUS, ""))
                                            span { (t!(lang, &format!("{scope}.manageModalClearMedia"))) }
                                        }, "w-full"))
                                        div class="mt-2 text-xs text-gray-400" {
                                            (t!(lang, &format!("{scope}.manageModalClearMediaWarning"), mediaType = kind_word.as_str(), mediaServerName = widgets::media_server_name(&ctx)))
                                        }
                                    }
                                }
                            }))
                        }
                    }
                }
            }
        }
    };
    ctx.render(layout::page(&ctx, &heading, content))
}

pub async fn movie_manage(ctx: Ctx, Path(id): Path<String>) -> Response {
    manage(ctx, "movie", id).await
}
pub async fn tv_manage(ctx: Ctx, Path(id): Path<String>) -> Response {
    manage(ctx, "tv", id).await
}
