//! The users list (UserList) with creating, deleting, importing and bulk
//! editing users, and the permission list (PermissionEdit, PermissionOption)
//! that several pages share.

use axum::extract::Path;
use axum::http::header::SET_COOKIE;
use axum::response::Response;
use maud::{Markup, html};
use serde_json::{Value, json};

use super::badges::{self, BadgeKind};
use super::forms::{self, Input, Sent};
use super::widgets::{self, Dialog, DialogButton, Look, Size};
use super::{Ctx, flash_cookie, flash_cookies, layout, see_other};
use crate::icons::{self, outline, solid};
use crate::permissions::{self, Check, Permission as P};
use crate::user::User;
use crate::{t, tt};

// ---------------------------------------------------------------- permissions

struct Opt {
    id: &'static str,
    key: &'static str,
    bit: P,
    requires: &'static [(&'static [P], Check)],
    children: &'static [Opt],
}

const REQ: &[(&[P], Check)] = &[(&[P::Request], Check::And)];
const REQ_MOVIE: &[(&[P], Check)] = &[(&[P::Request, P::RequestMovie], Check::Or)];
const REQ_TV: &[(&[P], Check)] = &[(&[P::Request, P::RequestTv], Check::Or)];
const REQ4K: &[(&[P], Check)] = &[(&[P::Request4k], Check::And)];
const REQ4K_MOVIE: &[(&[P], Check)] = &[(&[P::Request4k, P::Request4kMovie], Check::Or)];
const REQ4K_TV: &[(&[P], Check)] = &[(&[P::Request4k, P::Request4kTv], Check::Or)];

const fn opt(id: &'static str, key: &'static str, bit: P) -> Opt {
    Opt {
        id,
        key,
        bit,
        requires: &[],
        children: &[],
    }
}

/// PermissionEdit's list, in Seerr's order
const OPTIONS: &[Opt] = &[
    opt("admin", "admin", P::Admin),
    opt("users", "users", P::ManageUsers),
    Opt {
        id: "managerequest",
        key: "managerequests",
        bit: P::ManageRequests,
        requires: &[],
        children: &[
            opt("advancedrequest", "advancedrequest", P::RequestAdvanced),
            opt("viewrequests", "viewrequests", P::RequestView),
            opt("viewrecent", "viewrecent", P::RecentView),
            opt("viewwatchlists", "viewwatchlists", P::WatchlistView),
        ],
    },
    Opt {
        id: "request",
        key: "request",
        bit: P::Request,
        requires: &[],
        children: &[
            opt("request-movies", "requestMovies", P::RequestMovie),
            opt("request-tv", "requestTv", P::RequestTv),
            opt("request-books", "requestBooks", P::RequestBook),
        ],
    },
    Opt {
        id: "autoapprove",
        key: "autoapprove",
        bit: P::AutoApprove,
        requires: REQ,
        children: &[
            Opt {
                id: "autoapprovemovies",
                key: "autoapproveMovies",
                bit: P::AutoApproveMovie,
                requires: REQ_MOVIE,
                children: &[],
            },
            Opt {
                id: "autoapprovetv",
                key: "autoapproveSeries",
                bit: P::AutoApproveTv,
                requires: REQ_TV,
                children: &[],
            },
        ],
    },
    Opt {
        id: "autorequest",
        key: "autorequest",
        bit: P::AutoRequest,
        requires: REQ,
        children: &[
            Opt {
                id: "autorequestmovies",
                key: "autorequestMovies",
                bit: P::AutoRequestMovie,
                requires: REQ_MOVIE,
                children: &[],
            },
            Opt {
                id: "autorequesttv",
                key: "autorequestSeries",
                bit: P::AutoRequestTv,
                requires: REQ_TV,
                children: &[],
            },
        ],
    },
    Opt {
        id: "request4k",
        key: "request4k",
        bit: P::Request4k,
        requires: &[],
        children: &[
            opt("request4k-movies", "request4kMovies", P::Request4kMovie),
            opt("request4k-tv", "request4kTv", P::Request4kTv),
        ],
    },
    Opt {
        id: "autoapprove4k",
        key: "autoapprove4k",
        bit: P::AutoApprove4k,
        requires: REQ4K,
        children: &[
            Opt {
                id: "autoapprove4k-movies",
                key: "autoapprove4kMovies",
                bit: P::AutoApprove4kMovie,
                requires: REQ4K_MOVIE,
                children: &[],
            },
            Opt {
                id: "autoapprove4k-tv",
                key: "autoapprove4kSeries",
                bit: P::AutoApprove4kTv,
                requires: REQ4K_TV,
                children: &[],
            },
        ],
    },
    Opt {
        id: "manageissues",
        key: "manageissues",
        bit: P::ManageIssues,
        requires: &[],
        children: &[
            opt("createissues", "createissues", P::CreateIssues),
            opt("viewissues", "viewissues", P::ViewIssues),
        ],
    },
    Opt {
        id: "manageblocklist",
        key: "manageblocklist",
        bit: P::ManageBlocklist,
        requires: &[],
        children: &[opt(
            "viewblocklisteditems",
            "viewblocklistedItems",
            P::ViewBlocklist,
        )],
    },
];

const AUTO_APPROVE: [P; 6] = [
    P::AutoApprove,
    P::AutoApproveMovie,
    P::AutoApproveTv,
    P::AutoApprove4k,
    P::AutoApprove4kMovie,
    P::AutoApprove4kTv,
];

fn has(list: &[P], value: i64, check: Check) -> bool {
    permissions::has(list, value, check)
}

/// PermissionOption's state: (disabled, checked)
fn state(
    o: &Opt,
    parent: Option<&Opt>,
    value: i64,
    acting_owner: bool,
    editing_owner: bool,
    movie4k: bool,
    series4k: bool,
) -> (bool, bool) {
    let mut disabled = false;
    let mut checked = has(&[o.bit], value, Check::And);
    let top = parent.is_none();
    if (top && editing_owner)
        || (o.bit != P::Admin && has(&[P::Admin], value, Check::And))
        || (AUTO_APPROVE.contains(&o.bit) && has(&[P::ManageRequests], value, Check::And))
        || parent.is_some_and(|p| has(&[p.bit], value, Check::And))
    {
        disabled = true;
        checked = true;
    }
    if !(top && acting_owner) && o.bit == P::Admin {
        disabled = true;
    }
    let unmet = !o
        .requires
        .iter()
        .all(|(list, check)| has(list, value, *check));
    let four = match o.bit {
        P::Request4k | P::AutoApprove4k => !movie4k || !series4k,
        P::Request4kMovie | P::AutoApprove4kMovie => !movie4k,
        P::Request4kTv | P::AutoApprove4kTv => !series4k,
        _ => false,
    };
    if unmet || four {
        disabled = true;
        checked = false;
    }
    (disabled, checked)
}

/// Who edits whose permissions, for PermissionEdit
pub struct Editing {
    pub acting_owner: bool,
    pub editing_owner: bool,
}

/// PermissionEdit: a checkbox for each permission. seerr.js keeps them in
/// step as they change, as Seerr's do; without it the server works out the
/// result from what was ticked.
pub fn permission_edit(ctx: &Ctx, value: i64, who: &Editing) -> Markup {
    let lang = ctx.lang();
    let movie4k = super::titles::four_k_enabled(ctx, "movie");
    let series4k = super::titles::four_k_enabled(ctx, "tv");
    let server = match ctx.app.settings.media_server() {
        crate::settings::MediaServerType::Plex => "Plex",
        crate::settings::MediaServerType::Jellyfin => "Jellyfin",
        _ => "Emby",
    };
    let text = |key: &str| {
        if key == "viewwatchlists" {
            (
                tt!(
                    lang,
                    "components.PermissionEdit.viewwatchlists",
                    mediaServerName = server
                ),
                tt!(
                    lang,
                    "components.PermissionEdit.viewwatchlistsDescription",
                    mediaServerName = server
                ),
            )
        } else {
            (
                tt!(lang, &format!("components.PermissionEdit.{key}")),
                tt!(lang, &format!("components.PermissionEdit.{key}Description")),
            )
        }
    };
    let one = |o: &Opt, parent: Option<&Opt>| {
        let (disabled, checked) = state(
            o,
            parent,
            value,
            who.acting_owner,
            who.editing_owner,
            movie4k,
            series4k,
        );
        let (name, description) = text(o.key);
        let requires: Vec<Value> = o
            .requires
            .iter()
            .map(|(list, check)| {
                json!([
                    list.iter().map(|p| *p as i64).sum::<i64>(),
                    if *check == Check::Or { "or" } else { "and" }
                ])
            })
            .collect();
        html! {
            div class={ "relative mt-4 flex items-start first:mt-0" (if disabled { " opacity-50" } else { "" }) } {
                div class="flex h-6 items-center" {
                    input id=(o.id) name="perm" value=(o.bit as i64) type="checkbox" disabled[disabled] checked[checked]
                        data-bit=(o.bit as i64) data-parent=(parent.map(|p| p.bit as i64).unwrap_or(0))
                        data-requires=(Value::Array(requires).to_string()) data-top=[parent.is_none().then_some("1")];
                }
                div class="ml-3 text-sm leading-6" {
                    label for=(o.id) class="block" {
                        div class="flex flex-col" {
                            span class="font-medium text-white" { (name) }
                            span class="font-normal text-gray-400" { (description) }
                        }
                    }
                }
            }
        }
    };
    html! {
        div data-permissions data-movie4k=[movie4k.then_some("1")] data-series4k=[series4k.then_some("1")]
            data-acting-owner=[who.acting_owner.then_some("1")] data-editing-owner=[who.editing_owner.then_some("1")] {
            input type="hidden" name="priorPermissions" value=(value);
            @for o in OPTIONS {
                (one(o, None))
                @for c in o.children {
                    div class="mt-4 pl-10" { (one(c, Some(o))) }
                }
            }
        }
    }
}

/// The permissions a PermissionEdit form sent
pub fn permissions_sent(ctx: &Ctx, sent: &Sent, who: &Editing) -> i64 {
    if let Some(live) = sent.number("livePermissions") {
        return live;
    }
    let prior = sent.number("priorPermissions").unwrap_or(0);
    let ticked: Vec<i64> = sent
        .all("perm")
        .iter()
        .filter_map(|v| v.parse().ok())
        .collect();
    let movie4k = super::titles::four_k_enabled(ctx, "movie");
    let series4k = super::titles::four_k_enabled(ctx, "tv");
    let mut value = prior;
    let mut apply = |o: &Opt, parent: Option<&Opt>| {
        let (disabled, _) = state(
            o,
            parent,
            prior,
            who.acting_owner,
            who.editing_owner,
            movie4k,
            series4k,
        );
        if !disabled {
            let bit = o.bit as i64;
            if ticked.contains(&bit) {
                value |= bit;
            } else {
                value &= !bit;
            }
        }
    };
    for o in OPTIONS {
        apply(o, None);
        for c in o.children {
            apply(c, Some(o));
        }
    }
    value
}

// ---------------------------------------------------------------- list

const COOKIE: &str = "ul-filter-settings";

fn saved(ctx: &Ctx) -> Value {
    ctx.headers
        .get_all("cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().strip_prefix(&format!("{COOKIE}=")))
        .filter_map(|v| urlencoding::decode(v).ok())
        .find_map(|v| serde_json::from_str(&v).ok())
        .unwrap_or(Value::Null)
}

fn default_direction(sort: &str) -> &'static str {
    if sort == "requests" || sort == "updated" {
        "desc"
    } else {
        "asc"
    }
}

fn user_type_badge(ctx: &Ctx, scope: &str, user: &Value) -> Markup {
    let lang = ctx.lang();
    match user["userType"].as_i64() {
        Some(1) => badges::badge(
            BadgeKind::Warning,
            None,
            "",
            t!(lang, &format!("{scope}.plexuser")),
        ),
        Some(2) => badges::badge(
            BadgeKind::Default,
            None,
            "",
            t!(lang, &format!("{scope}.localuser")),
        ),
        Some(4) => badges::badge(
            BadgeKind::Success,
            None,
            "",
            t!(
                lang,
                &format!("{scope}.mediaServerUser"),
                mediaServerName = "Emby"
            ),
        ),
        Some(3) => badges::badge(
            BadgeKind::Default,
            None,
            "",
            t!(
                lang,
                &format!("{scope}.mediaServerUser"),
                mediaServerName = "Jellyfin"
            ),
        ),
        _ => html! {},
    }
}

/// /users
pub async fn list(ctx: Ctx) -> Response {
    let me = match ctx.guard_any(&[P::ManageUsers]) {
        Ok(u) => u.clone(),
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserList";
    let saved = saved(&ctx);
    let sorts = [
        "displayname",
        "requests",
        "usertype",
        "role",
        "created",
        "updated",
    ];
    let sort = ctx
        .query_param("sort")
        .filter(|s| sorts.contains(&s.as_str()))
        .or_else(|| {
            saved["currentSort"]
                .as_str()
                .filter(|s| sorts.contains(s))
                .map(str::to_string)
        })
        .unwrap_or_else(|| "created".into());
    let direction = ctx
        .query_param("sortDirection")
        .filter(|s| s == "asc" || s == "desc")
        .or_else(|| {
            saved["sortDirection"]
                .as_str()
                .filter(|s| *s == "asc" || *s == "desc")
                .map(str::to_string)
        })
        .unwrap_or_else(|| default_direction(&sort).into());
    let size = ctx
        .query_param("size")
        .and_then(|s| s.parse().ok())
        .or_else(|| saved["currentPageSize"].as_i64())
        .filter(|s| [5, 10, 25, 50, 100].contains(s))
        .unwrap_or(10);
    let page = ctx
        .query_param("page")
        .and_then(|p| p.parse::<i64>().ok())
        .filter(|p| *p > 0)
        .unwrap_or(1);
    let q = ctx.query_param("q").unwrap_or_default();
    let mut path = format!(
        "/user?take={size}&skip={}&sort={sort}&sortDirection={direction}",
        (page - 1) * size
    );
    if !q.is_empty() {
        path.push_str(&format!("&q={}", urlencoding::encode(&q)));
    }
    let Some(data) = ctx.get(&path).await else {
        return widgets::error_page(&ctx, 500);
    };
    let results = data["results"].as_array().cloned().unwrap_or_default();
    let server = widgets::media_server_name(&ctx);
    let editable = |id: i64| id != 1 && id != me.id;
    let sort_link = |key: &str| {
        let (next_sort, next_dir) = if sort == key {
            (
                key.to_string(),
                if direction == "asc" { "desc" } else { "asc" },
            )
        } else {
            (key.to_string(), default_direction(key))
        };
        widgets::with_params(
            &ctx,
            &[
                ("sort", Some(next_sort)),
                ("sortDirection", Some(next_dir.into())),
                ("page", Some("1".into())),
            ],
        )
    };
    let tip = |key: &str| {
        if sort == key {
            tt!(
                lang,
                &format!("{scope}.toggleSortDirection"),
                direction = tt!(
                    lang,
                    &format!(
                        "{scope}.{}",
                        if direction == "asc" {
                            "descending"
                        } else {
                            "ascending"
                        }
                    )
                )
            )
        } else {
            match key {
                "displayname" => tt!(lang, &format!("{scope}.sortByUser")),
                "requests" => tt!(lang, &format!("{scope}.sortByRequests")),
                "usertype" => tt!(lang, &format!("{scope}.sortByType")),
                "role" => tt!(lang, &format!("{scope}.sortByRole")),
                "created" => tt!(lang, &format!("{scope}.sortByJoined")),
                _ => tt!(lang, &format!("{scope}.sortBy"), field = key),
            }
        }
    };
    let th = "px-4 py-3 bg-gray-600 text-left text-xs leading-4 font-medium text-gray-200 uppercase tracking-wider truncate";
    let sortable = |key: &str, label: Markup| {
        html! {
            th scope="col" class={ (th) " cursor-pointer" } data-testid={ "column-header-" (key) }
                aria-sort=[(sort == key).then_some(if direction == "asc" { "ascending" } else { "descending" })] {
                a href=(sort_link(key)) class="flex items-center" title=(tip(key)) {
                    span { (label) }
                    @if sort == key {
                        span class="ml-1" {
                            @if direction == "asc" { (icons::solid(solid::CHEVRON_UP, "h-4 w-4")) } @else { (icons::solid(solid::CHEVRON_DOWN, "h-4 w-4")) }
                        }
                    }
                }
            }
        }
    };
    let td = "text-sm leading-5 text-white text-left px-4 py-4";
    let page_ids: Vec<String> = results
        .iter()
        .filter_map(|u| u["id"].as_i64())
        .filter(|id| editable(*id))
        .map(|id| id.to_string())
        .collect();
    let heading = tt!(lang, &format!("{scope}.userlist"));
    let can_see_requests = me.has_any(&[P::ManageRequests, P::RequestView]);
    let content = html! {
        div class="flex flex-col justify-between lg:flex-row lg:items-end" {
            (layout::header(&html! { (heading) }, None))
            div class="mt-2 flex flex-grow flex-col lg:flex-grow-0 lg:flex-row" {
                div class="mb-2 flex flex-grow flex-col justify-between sm:flex-row lg:mb-0 lg:flex-grow-0" {
                    (widgets::link_button("/users/create", Look::Primary, Size::Md, "mb-2 flex-grow sm:mb-0 sm:mr-2", html! {
                        (icons::line(outline::USER_PLUS, "")) span { (t!(lang, &format!("{scope}.createlocaluser"))) }
                    }))
                    (widgets::link_button("/users/import", Look::Primary, Size::Md, "flex-grow lg:mr-2", html! {
                        (icons::line(outline::INBOX_ARROW_DOWN, "")) span { (t!(lang, &format!("{scope}.importfrommediaserver"), mediaServerName = server)) }
                    }))
                }
                div class="mb-2 flex flex-grow flex-col gap-2 sm:flex-row lg:mb-0 lg:flex-grow-0" {
                    form method="get" action="/users" role="search" aria-label=(tt!(lang, &format!("{scope}.searchUsers"))) class="flex flex-grow lg:flex-grow-0" {
                        input type="hidden" name="sort" value=(sort);
                        input type="hidden" name="sortDirection" value=(direction);
                        span class="inline-flex cursor-default items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-sm text-gray-100" {
                            (icons::line(outline::MAGNIFYING_GLASS, "h-6 w-6"))
                        }
                        input type="search" name="q" class="rounded-r-only min-w-48" placeholder=(tt!(lang, &format!("{scope}.searchUsers")))
                            value=(q) aria-label=(tt!(lang, &format!("{scope}.searchUsers"))) data-search-as-you-type;
                    }
                    div class="flex flex-grow lg:flex-grow-0" {
                        a href=(widgets::with_params(&ctx, &[("sortDirection", Some(if direction == "asc" { "desc".into() } else { "asc".into() })), ("page", Some("1".into()))]))
                            class="inline-flex cursor-pointer items-center rounded-l-md border border-r-0 border-gray-500 bg-gray-800 px-3 text-sm text-gray-100"
                            aria-label=(tt!(lang, &format!("{scope}.toggleSortDirectionAria")))
                            title=(tt!(lang, &format!("{scope}.{}", if direction == "asc" { "descending" } else { "ascending" }))) {
                            @if direction == "asc" { (icons::line(outline::BARS_ARROW_UP, "h-6 w-6")) } @else { (icons::line(outline::BARS_ARROW_DOWN, "h-6 w-6")) }
                        }
                        form method="get" action="/users" class="flex flex-grow" {
                            @if !q.is_empty() { input type="hidden" name="q" value=(q); }
                            select id="sort" name="sort" aria-label=(tt!(lang, "i18n.sortby")) class="rounded-r-only" data-autosubmit {
                                option value="displayname" selected[sort == "displayname"] { (t!(lang, &format!("{scope}.username"))) }
                                option value="requests" selected[sort == "requests"] { (t!(lang, &format!("{scope}.totalrequests"))) }
                                option value="usertype" selected[sort == "usertype"] { (t!(lang, &format!("{scope}.accounttype"))) }
                                option value="role" selected[sort == "role"] { (t!(lang, &format!("{scope}.role"))) }
                                option value="created" selected[sort == "created"] { (t!(lang, &format!("{scope}.created"))) }
                            }
                            noscript { button type="submit" class=(widgets::button_class(Look::Default, Size::Md, "ml-2")) { (t!(lang, "i18n.filter")) } }
                        }
                    }
                }
            }
        }
        form method="get" action="/users/bulk-edit" id="users-form" {}
        div class="flex flex-col" {
            div class="-mx-4 my-2 overflow-x-auto md:mx-0 lg:mx-0" {
                div class="inline-block min-w-full py-2 align-middle" {
                    div class="overflow-hidden rounded-lg shadow md:mx-0 lg:mx-0" {
                        table class="min-w-full" {
                            thead {
                                tr {
                                    @if results.len() > 1 {
                                        th scope="col" class=(th) {
                                            input type="checkbox" id="selectAll" form="users-form" name="ids" value=(page_ids.join(","))
                                                aria-label=(tt!(lang, &format!("{scope}.selectall"))) data-select-all="user-select";
                                        }
                                    } @else {
                                        td class=(th) {}
                                    }
                                    (sortable("displayname", t!(lang, &format!("{scope}.user"))))
                                    (sortable("requests", t!(lang, &format!("{scope}.totalrequests"))))
                                    (sortable("usertype", t!(lang, &format!("{scope}.accounttype"))))
                                    (sortable("role", t!(lang, &format!("{scope}.role"))))
                                    (sortable("created", t!(lang, &format!("{scope}.created"))))
                                    th scope="col" class={ (th) " w-1/12 min-w-[12rem] whitespace-nowrap text-right" } {
                                        @if results.len() > 1 {
                                            div class="flex justify-end" {
                                                button type="submit" form="users-form" class=(widgets::button_class(Look::Warning, Size::Md, "w-full")) data-needs-selection="user-select" {
                                                    span class="flex items-center" { (icons::line(outline::PENCIL, "")) span { (t!(lang, &format!("{scope}.bulkedit"))) } }
                                                }
                                            }
                                        } @else {
                                            span class="sr-only" { (t!(lang, "i18n.edit")) }
                                        }
                                    }
                                }
                            }
                            tbody class="divide-y divide-gray-700 bg-gray-800" {
                                @for u in &results {
                                    @let id = u["id"].as_i64().unwrap_or(0);
                                    @let name = [&u["username"], &u["jellyfinUsername"], &u["plexUsername"], &u["email"]].iter().filter_map(|v| v.as_str()).find(|s| !s.is_empty()).unwrap_or("").to_string();
                                    @let email = u["email"].as_str().unwrap_or("");
                                    @let shown = [&u["username"], &u["jellyfinUsername"], &u["plexUsername"]].iter().filter_map(|v| v.as_str()).find(|s| !s.is_empty()).map(str::to_lowercase);
                                    tr data-testid="user-list-row" {
                                        td class=(td) {
                                            @if editable(id) {
                                                input type="checkbox" id={ "user-list-select-" (id) } form="users-form" name="ids" value=(id)
                                                    aria-label=(u["displayName"].as_str().unwrap_or("")) data-select="user-select";
                                            }
                                        }
                                        td class=(td) {
                                            div class="flex items-center" {
                                                a href={ "/users/" (id) } class="h-10 w-10 flex-shrink-0" tabindex="-1" aria-hidden="true" {
                                                    img class="h-10 w-10 rounded-full object-cover" src=(u["avatar"].as_str().unwrap_or("")) alt="" width="40" height="40";
                                                }
                                                div class="ml-4" {
                                                    a href={ "/users/" (id) } class="text-base font-bold leading-5 transition duration-300 hover:underline" data-testid="user-list-username-link" { (name) }
                                                    @if shown.as_deref() != Some(email) {
                                                        div class="text-sm leading-5 text-gray-300" { (email) }
                                                    }
                                                }
                                            }
                                        }
                                        td class=(td) {
                                            @if id == me.id || can_see_requests {
                                                a href={ "/users/" (id) "/requests" } class="text-sm leading-5 transition duration-300 hover:underline" { (u["requestCount"]) }
                                            } @else { (u["requestCount"]) }
                                        }
                                        td class=(td) { (user_type_badge(&ctx, scope, u)) }
                                        td class=(td) {
                                            @if id == 1 { (t!(lang, &format!("{scope}.owner"))) }
                                            @else if has(&[P::Admin], u["permissions"].as_i64().unwrap_or(0), Check::And) { (t!(lang, &format!("{scope}.admin"))) }
                                            @else { (t!(lang, &format!("{scope}.user"))) }
                                        }
                                        td class=(td) { (badges::time(u["createdAt"].as_str().unwrap_or(""), "date")) }
                                        td class="text-sm leading-5 text-white text-right px-4 py-4" {
                                            div class="grid grid-cols-1 gap-1 sm:grid-cols-2 sm:gap-2" {
                                                @let can_edit = !(id == 1 && me.id != 1);
                                                @if can_edit {
                                                    (widgets::link_button(&format!("/users/{id}/settings"), Look::Warning, Size::Md, "", t!(lang, "i18n.edit")))
                                                } @else {
                                                    span class=(widgets::button_class(Look::Warning, Size::Md, "pointer-events-none opacity-50")) aria-disabled="true" { span class="flex items-center" { (t!(lang, "i18n.edit")) } }
                                                }
                                                @let can_delete = !(id == 1 || (me.id != 1 && has(&[P::Admin], u["permissions"].as_i64().unwrap_or(0), Check::And)));
                                                @if can_delete {
                                                    (widgets::link_button(&format!("/users/{id}/delete"), Look::Danger, Size::Md, "", t!(lang, "i18n.delete")))
                                                } @else {
                                                    span class=(widgets::button_class(Look::Danger, Size::Md, "pointer-events-none opacity-50")) aria-disabled="true" { span class="flex items-center" { (t!(lang, "i18n.delete")) } }
                                                }
                                            }
                                        }
                                    }
                                }
                                tr class="bg-gray-700" {
                                    td colspan="8" class="text-sm leading-5 text-white text-left" {
                                        (widgets::pagination(&ctx, page, size, results.len(), data["pageInfo"]["results"].as_i64().unwrap_or(0), data["pageInfo"]["pages"].as_i64().unwrap_or(0)))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    };
    let mut response = ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.users")),
        content,
    ));
    let saved = json!({ "currentSort": sort, "currentPageSize": size, "sortDirection": direction });
    if let Ok(v) = format!(
        "{COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax",
        urlencoding::encode(&saved.to_string())
    )
    .parse()
    {
        response.headers_mut().append(SET_COOKIE, v);
    }
    response
}

// ---------------------------------------------------------------- dialogs

fn cancel<'a>(lang: &str, href: &str) -> Option<DialogButton<'a>> {
    Some(DialogButton {
        text: tt!(lang, "i18n.cancel"),
        look: Look::Default,
        op: None,
        href: Some(href.into()),
        disabled: false,
    })
}

fn ok<'a>(text: String, look: Look) -> Option<DialogButton<'a>> {
    Some(DialogButton {
        text,
        look,
        op: Some("ok"),
        href: None,
        disabled: false,
    })
}

fn guard(ctx: &Ctx) -> Result<User, Response> {
    ctx.guard_any(&[P::ManageUsers]).cloned()
}

/// /users/create
pub async fn create(ctx: Ctx, body: Option<String>) -> Response {
    let me = match guard(&ctx) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserList";
    let sent = Sent::parse(body.as_deref().unwrap_or(""));
    let generation = !ctx.app.settings.str("/main/applicationUrl").is_empty()
        && ctx.app.settings.bool("/notifications/agents/email/enabled");
    let (mut e_user, mut e_email, mut e_pass) = (None, None, None);
    if body.is_some() {
        let username = sent.text("username");
        let email = sent.text("email");
        let password = sent.text("password");
        let generate = sent.checked("genpassword") && generation;
        if username.trim().is_empty() {
            e_user = Some(tt!(lang, &format!("{scope}.validationUsername")));
        }
        if email.trim().is_empty() || !forms::is_email(&email) {
            e_email = Some(tt!(lang, &format!("{scope}.validationEmail")));
        }
        if !generate && !password.is_empty() && password.chars().count() < 8 {
            e_pass = Some(tt!(lang, &format!("{scope}.validationpasswordminchars")));
        }
        if e_user.is_none() && e_email.is_none() && e_pass.is_none() {
            let payload = json!({ "username": username, "email": email, "password": if generate { Value::Null } else { json!(password) } });
            return match ctx.api("POST", "/user", Some(&payload)).await {
                (200..=299, _) => see_other(
                    "/users",
                    &[flash_cookie(
                        "success",
                        &tt!(lang, &format!("{scope}.usercreatedsuccess")),
                    )],
                ),
                (_, err) => {
                    let exists = err["errors"]
                        .as_array()
                        .is_some_and(|e| e.iter().any(|x| x == "USER_EXISTS"));
                    let message = tt!(
                        lang,
                        &format!(
                            "{scope}.{}",
                            if exists {
                                "usercreatedfailedexisting"
                            } else {
                                "usercreatedfailed"
                            }
                        )
                    );
                    see_other("/users", &[flash_cookie("error", &message)])
                }
            };
        }
    }
    let body_markup = html! {
        @if !ctx.app.settings.bool("/main/localLogin") {
            (widgets::alert("warning", Some(crate::i18n::html(lang, &format!("{scope}.localLoginDisabled"), &[("strong", maud::PreEscaped("<strong class=\"font-semibold text-white\">".to_string()).into())])), None))
        }
        @if me.has_permission(P::Admin) && !generation {
            (widgets::alert("info", Some(t!(lang, &format!("{scope}.passwordinfodescription"))), None))
        }
        div class="section" {
            (forms::row(t!(lang, &format!("{scope}.username")), Some("username"), true, None, forms::input(Input { required: true, error: e_user.as_deref(), ..Input::new("username", &sent.text("username")) })))
            (forms::row(t!(lang, &format!("{scope}.email")), Some("email"), true, None, forms::input(Input { required: true, inputmode: Some("email"), autocomplete: Some("off"), error: e_email.as_deref(), ..Input::new("email", &sent.text("email")) })))
            div class={ "form-row" (if generation { "" } else { " opacity-50" }) } {
                label for="genpassword" class="checkbox-label" {
                    (t!(lang, &format!("{scope}.autogeneratepassword")))
                    span class="label-tip" { (t!(lang, &format!("{scope}.autogeneratepasswordTip"))) }
                }
                div class="form-input-area" {
                    input type="checkbox" id="genpassword" name="genpassword" disabled[!generation] checked[sent.checked("genpassword")] data-disables="password";
                }
            }
            (forms::row(t!(lang, &format!("{scope}.password")), Some("password"), true, None,
                forms::sensitive(&ctx, "password", "password", "", "new-password", e_pass.as_deref(), false)))
        }
    };
    let dialog = Dialog {
        title: Some(tt!(lang, &format!("{scope}.createlocaluser"))),
        subtitle: None,
        backdrop: None,
        action: "/users/create".into(),
        body: body_markup,
        ok: ok(tt!(lang, &format!("{scope}.create")), Look::Primary),
        secondary: None,
        tertiary: None,
        cancel: cancel(lang, "/users"),
        multipart: false,
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.createlocaluser")),
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn create_get(ctx: Ctx) -> Response {
    create(ctx, None).await
}
pub async fn create_post(ctx: Ctx, body: String) -> Response {
    create(ctx, Some(body)).await
}

/// /users/{id}/delete
pub async fn delete(ctx: Ctx, id: String, body: Option<String>) -> Response {
    if let Err(r) = guard(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.UserList";
    let Some(user) = ctx.get(&format!("/user/{id}")).await else {
        return widgets::error_page(&ctx, 404);
    };
    if body.is_some() {
        return match ctx.api("DELETE", &format!("/user/{id}"), None).await.0 {
            200..=299 => see_other(
                "/users",
                &[flash_cookie(
                    "success",
                    &tt!(lang, &format!("{scope}.userdeleted")),
                )],
            ),
            _ => see_other(
                "/users",
                &[flash_cookie(
                    "error",
                    &tt!(lang, &format!("{scope}.userdeleteerror")),
                )],
            ),
        };
    }
    let dialog = Dialog {
        title: Some(tt!(lang, &format!("{scope}.deleteuser"))),
        subtitle: user["username"].as_str().map(str::to_string),
        backdrop: None,
        action: format!("/users/{id}/delete"),
        body: t!(lang, &format!("{scope}.deleteconfirm")),
        ok: ok(tt!(lang, "i18n.delete"), Look::Danger),
        secondary: None,
        tertiary: None,
        cancel: cancel(lang, "/users"),
        multipart: false,
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.deleteuser")),
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn delete_get(ctx: Ctx, Path(id): Path<String>) -> Response {
    delete(ctx, id, None).await
}
pub async fn delete_post(ctx: Ctx, Path(id): Path<String>, body: String) -> Response {
    delete(ctx, id, Some(body)).await
}

/// /users/bulk-edit
pub async fn bulk_edit(ctx: Ctx, body: Option<String>) -> Response {
    let me = match guard(&ctx) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let lang = ctx.lang();
    let scope = "components.UserList";
    let sent = Sent::parse(body.as_deref().unwrap_or(&ctx.query));
    let ids: Vec<i64> = sent
        .all("ids")
        .iter()
        .flat_map(|v| v.split(','))
        .filter_map(|v| v.trim().parse().ok())
        .filter(|id| *id != 1 && *id != me.id)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if ids.is_empty() {
        return see_other("/users", &[]);
    }
    let who = Editing {
        acting_owner: me.id == 1,
        editing_owner: false,
    };
    if body.is_some() {
        let value = permissions_sent(&ctx, &sent, &who);
        return match ctx
            .api(
                "PUT",
                "/user",
                Some(&json!({ "ids": ids, "permissions": value })),
            )
            .await
            .0
        {
            200..=299 => see_other(
                "/users",
                &[flash_cookie(
                    "success",
                    &tt!(lang, &format!("{scope}.userssaved")),
                )],
            ),
            _ => see_other(
                "/users",
                &[flash_cookie(
                    "error",
                    &tt!(lang, &format!("{scope}.userfail")),
                )],
            ),
        };
    }
    // The permissions the chosen users share, or none
    let mut users = Vec::new();
    for id in &ids {
        if let Some(u) = ctx.get(&format!("/user/{id}")).await {
            users.push(u);
        }
    }
    let first = users
        .first()
        .and_then(|u| u["permissions"].as_i64())
        .unwrap_or(0);
    let mut shared = Some(first);
    for u in users.iter().skip(1) {
        let b = u["permissions"].as_i64().unwrap_or(0);
        shared = match shared {
            Some(a) if a == b || has(&[P::Admin], a, Check::And) => Some(a),
            _ => None,
        };
    }
    let value = shared.filter(|v| *v != 0).unwrap_or(0);
    let dialog = Dialog {
        title: Some(tt!(lang, &format!("{scope}.edituser"))),
        subtitle: None,
        backdrop: None,
        action: "/users/bulk-edit".into(),
        body: html! {
            @for id in &ids { input type="hidden" name="ids" value=(id); }
            div class="mb-6" { (permission_edit(&ctx, value, &who)) }
        },
        ok: ok(tt!(lang, "i18n.save"), Look::Primary),
        secondary: None,
        tertiary: None,
        cancel: cancel(lang, "/users"),
        multipart: false,
    };
    ctx.render(layout::page(
        &ctx,
        &tt!(lang, &format!("{scope}.edituser")),
        widgets::dialog(&ctx, dialog),
    ))
}

pub async fn bulk_get(ctx: Ctx) -> Response {
    bulk_edit(ctx, None).await
}
pub async fn bulk_post(ctx: Ctx, body: String) -> Response {
    bulk_edit(ctx, Some(body)).await
}

/// /users/import: PlexImportModal or JellyfinImportModal
pub async fn import(ctx: Ctx, body: Option<String>) -> Response {
    if let Err(r) = guard(&ctx) {
        return r;
    }
    let lang = ctx.lang();
    let scope = "components.UserList";
    let plex = matches!(
        ctx.app.settings.media_server(),
        crate::settings::MediaServerType::Plex
    );
    let server = if matches!(
        ctx.app.settings.media_server(),
        crate::settings::MediaServerType::Emby
    ) {
        "Emby"
    } else {
        "Jellyfin"
    };
    let sent = Sent::parse(body.as_deref().unwrap_or(""));
    let app_title = ctx.app.settings.application_title();
    let list: Vec<Value> = ctx
        .get(if plex {
            "/settings/plex/users"
        } else {
            "/settings/jellyfin/users"
        })
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let list: Vec<Value> = if plex {
        list
    } else {
        let total = ctx
            .get("/user?take=1")
            .await
            .and_then(|v| v["pageInfo"]["results"].as_i64())
            .unwrap_or(1000);
        let existing = ctx
            .get(&format!("/user?take={total}"))
            .await
            .and_then(|v| v["results"].as_array().cloned())
            .unwrap_or_default();
        list.into_iter()
            .filter(|u| !existing.iter().any(|e| e["jellyfinUserId"] == u["id"]))
            .collect()
    };
    let sync_only = plex && list.is_empty();
    if body.is_some() {
        let chosen: Vec<String> = if sent.checked("allUsers") {
            list.iter()
                .map(|u| {
                    u["id"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| u["id"].to_string())
                })
                .collect()
        } else {
            sent.all("user").iter().map(|s| s.to_string()).collect()
        };
        if plex {
            let (code, r) = ctx
                .api(
                    "POST",
                    "/user/import-from-plex",
                    Some(&json!({ "plexIds": chosen })),
                )
                .await;
            if !(200..300).contains(&code) {
                return see_other(
                    "/users",
                    &[flash_cookie(
                        "error",
                        &tt!(lang, &format!("{scope}.importfromplexerror")),
                    )],
                );
            }
            let created = r["createdUsers"].as_array().map(|a| a.len()).unwrap_or(0) as i64;
            let refreshed = r["refreshedUsers"].as_i64().unwrap_or(0);
            let cookie = if sync_only {
                if refreshed > 0 {
                    flash_cookie(
                        "success",
                        &tt!(lang, &format!("{scope}.importfromplexsynced")),
                    )
                } else {
                    flash_cookie(
                        "info",
                        &tt!(lang, &format!("{scope}.importfromplexnochanges")),
                    )
                }
            } else if created > 0 {
                let a = t!(
                    lang,
                    &format!("{scope}.importedfromplex"),
                    userCount = created
                )
                .into_string();
                let b = tt!(
                    lang,
                    &format!("{scope}.importedPlexUsersNoPassword"),
                    applicationTitle = app_title.as_str()
                );
                flash_cookies(&[("success", &a), ("warning", &b)])
            } else if refreshed > 0 {
                flash_cookie(
                    "success",
                    &tt!(lang, &format!("{scope}.importfromplexsynced")),
                )
            } else {
                flash_cookie(
                    "info",
                    &tt!(lang, &format!("{scope}.importfromplexnochanges")),
                )
            };
            return see_other("/users", &[cookie]);
        }
        let (code, r) = ctx
            .api(
                "POST",
                "/user/import-from-jellyfin",
                Some(&json!({ "jellyfinUserIds": chosen })),
            )
            .await;
        let created = r.as_array().map(|a| a.len()).unwrap_or(0) as i64;
        if !(200..300).contains(&code) || created == 0 {
            return see_other(
                "/users",
                &[flash_cookie(
                    "error",
                    &tt!(
                        lang,
                        &format!("{scope}.importfromJellyfinerror"),
                        mediaServerName = server
                    ),
                )],
            );
        }
        let a = t!(
            lang,
            &format!("{scope}.importedfromJellyfin"),
            userCount = created,
            mediaServerName = server
        )
        .into_string();
        let b = tt!(
            lang,
            &format!("{scope}.importedUsersNoPassword"),
            applicationTitle = app_title.as_str(),
            mediaServerName = server
        );
        return see_other(
            "/users",
            &[flash_cookies(&[("success", &a), ("warning", &b)])],
        );
    }
    let strong = maud::PreEscaped("<strong class=\"font-semibold text-white\">".to_string());
    let th = "bg-gray-500 py-3 text-left text-xs font-medium uppercase leading-4 tracking-wider text-gray-200 md:px-6";
    let body_markup = html! {
        @if !list.is_empty() {
            @if ctx.app.settings.bool("/main/newPlexLogin") {
                @if plex {
                    (widgets::alert("info", Some(crate::i18n::html(lang, &format!("{scope}.newplexsigninenabled"), &[("strong", strong.clone().into())])), None))
                } @else {
                    (widgets::alert("info", Some(crate::i18n::html(lang, &format!("{scope}.newJellyfinsigninenabled"), &[("strong", strong.clone().into()), ("mediaServerName", server.into())])), None))
                }
            }
            div class="flex flex-col" {
                div class="-mx-4 sm:mx-0" {
                    div class="inline-block min-w-full py-2 align-middle" {
                        div class="overflow-hidden shadow sm:rounded-lg" {
                            table class="min-w-full" {
                                thead {
                                    tr {
                                        th class="w-16 bg-gray-500 px-4 py-3" {
                                            (super::request_dialog::slide_checkbox("allUsers", "1", false, false, &tt!(lang, "rust.dialog.allUsers")))
                                        }
                                        th class={ "px-1 " (th) } { (t!(lang, &format!("{scope}.user"))) }
                                    }
                                }
                                tbody class="divide-y divide-gray-700 bg-gray-600" {
                                    @for u in &list {
                                        @let uid = u["id"].as_str().map(str::to_string).unwrap_or_else(|| u["id"].to_string());
                                        @let username = u["username"].as_str().unwrap_or("");
                                        tr {
                                            td class="whitespace-nowrap px-4 py-4 text-sm font-medium leading-5 text-gray-100" {
                                                (super::request_dialog::slide_checkbox("user", &uid, false, false, username))
                                            }
                                            td class="whitespace-nowrap px-1 py-4 text-sm font-medium leading-5 text-gray-100 md:px-6" {
                                                div class="flex items-center" {
                                                    img class="h-10 w-10 flex-shrink-0 rounded-full" src=(u["thumb"].as_str().unwrap_or("")) alt="" width="40" height="40";
                                                    div class="ml-4" {
                                                        div class="text-base font-bold leading-5" { (username) }
                                                        @if plex && !username.is_empty() && username.to_lowercase() != u["email"].as_str().unwrap_or("") {
                                                            div class="text-sm leading-5 text-gray-300" { (u["email"].as_str().unwrap_or("")) }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } @else if plex {
            (widgets::alert("info", Some(t!(lang, &format!("{scope}.nouserstoimport"))), Some(t!(lang, &format!("{scope}.syncnotice")))))
        } @else {
            (widgets::alert("info", Some(t!(lang, &format!("{scope}.noJellyfinuserstoimport"), mediaServerName = server)), None))
        }
    };
    let title = if plex {
        tt!(lang, &format!("{scope}.importfromplex"))
    } else {
        tt!(
            lang,
            &format!("{scope}.importfromJellyfin"),
            mediaServerName = server
        )
    };
    let ok_text = tt!(
        lang,
        if sync_only {
            "i18n.sync"
        } else {
            "i18n.import"
        }
    );
    let show_ok = plex || !list.is_empty();
    let dialog = Dialog {
        title: Some(title.clone()),
        subtitle: None,
        backdrop: None,
        action: "/users/import".into(),
        body: html! { (body_markup) @if list.is_empty() { input type="hidden" name="op" value="ok"; } },
        ok: show_ok.then_some(DialogButton {
            text: ok_text,
            look: Look::Primary,
            op: Some("ok"),
            href: None,
            disabled: false,
        }),
        secondary: None,
        tertiary: None,
        cancel: cancel(lang, "/users"),
        multipart: false,
    };
    ctx.render(layout::page(&ctx, &title, widgets::dialog(&ctx, dialog)))
}

pub async fn import_get(ctx: Ctx) -> Response {
    import(ctx, None).await
}
pub async fn import_post(ctx: Ctx, body: String) -> Response {
    import(ctx, Some(body)).await
}
