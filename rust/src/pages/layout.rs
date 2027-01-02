//! The frame around every page: the menu, the search field and the account menu.

use maud::{DOCTYPE, Markup, html};

use super::Ctx;
use crate::icons::{self, outline, solid};
use crate::permissions::{Check, Permission, has};
use crate::state::{commit_tag, version};
use crate::{t, tt};

/// Bumped with the files, so browsers fetch new ones
pub const ASSET_VERSION: &str = env!("CARGO_PKG_VERSION");

/// `<head>` and `<body>` around any content
pub fn document(ctx: &Ctx, title: &str, body_class: &str, content: Markup) -> Markup {
    let lang = ctx.lang();
    let app_title = ctx.app.settings.application_title();
    html! {
        (DOCTYPE)
        html lang=(lang) dir=(crate::i18n::direction(lang)) class="bg-gray-900"
            data-label-remove=(tt!(lang, "components.Discover.DiscoverSliderEdit.remove"))
            data-label-noresults=(tt!(lang, "i18n.noresults")) {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
                title { (title) " - " (app_title) }
                link rel="stylesheet" href={ "/assets/seerr.css?v=" (ASSET_VERSION) };
                link rel="apple-touch-icon" sizes="180x180" href="/apple-touch-icon.png";
                @for (sizes, href) in super::pwa::ICONS {
                    link rel="icon" type="image/png" sizes=(sizes) href=(href);
                }
                @for (href, media) in super::pwa::SPLASH {
                    link rel="apple-touch-startup-image" href=(href) media=(media);
                }
                meta name="apple-mobile-web-app-status-bar-style" content="black-translucent";
                link rel="manifest" href="/site.webmanifest" crossorigin="use-credentials";
                meta name="apple-mobile-web-app-title" content=(app_title);
                meta name="description" content="Request and Media Discovery Application";
                meta name="format-detection" content="telephone=no";
                meta name="mobile-web-app-capable" content="yes";
                meta name="theme-color" content="#1f2937";
                meta name="application-name" content=(app_title);
                script src={ "/assets/seerr.js?v=" (ASSET_VERSION) } defer {}
            }
            body class=(body_class) data-user=[ctx.viewer.user.as_ref().map(|u| u.id)]
                data-plex=[(ctx.app.settings.i64("/main/mediaServerType") == 1).then_some("1")] { (content) }
        }
    }
}

/// Seerr's UserWarnings: a banner when the profile needs an email address,
/// opening the Add Email dialog
fn user_warnings(ctx: &Ctx) -> Markup {
    let Some(user) = &ctx.viewer.user else {
        return html! {};
    };
    let required = ctx
        .app
        .settings
        .bool("/notifications/agents/email/options/userEmailRequired");
    if !required || crate::user::looks_like_email(&user.email) || ctx.path == "/add-email" {
        return html! {};
    }
    let lang = ctx.lang();
    let next = ctx.here();
    html! {
        a href={ "/add-email?next=" (crate::gate::js::encode_uri_component(&next)) }
            class="service-error-banner mb-4 w-full cursor-pointer transition duration-300 hover:border-yellow-400 hover:bg-yellow-500/30" {
            (icons::line(outline::EXCLAMATION_TRIANGLE, "h-5 w-5 flex-shrink-0"))
            span class="flex-1 text-left" {
                span class="font-bold" { (t!(lang, "components.Layout.UserWarnings.profileIncomplete")) }
                ": " (t!(lang, "components.Layout.UserWarnings.emailRequired"))
            }
            (icons::line(outline::CHEVRON_RIGHT, "h-5 w-5 flex-shrink-0"))
        }
    }
}

struct Link {
    href: &'static str,
    message: &'static str,
    icon: &'static str,
    active: fn(&str) -> bool,
    permissions: &'static [Permission],
    check: Check,
    books_only: bool,
}

const LINKS: &[Link] = &[
    Link {
        href: "/",
        message: "components.Layout.Sidebar.dashboard",
        icon: outline::SPARKLES,
        active: |p| p == "/" || p == "/discover" || p == "/discover/",
        permissions: &[],
        check: Check::And,
        books_only: false,
    },
    Link {
        href: "/discover/movies",
        message: "components.Layout.Sidebar.browsemovies",
        icon: outline::FILM,
        active: |p| p == "/discover/movies",
        permissions: &[],
        check: Check::And,
        books_only: false,
    },
    Link {
        href: "/discover/tv",
        message: "components.Layout.Sidebar.browsetv",
        icon: outline::TV,
        active: |p| p == "/discover/tv",
        permissions: &[],
        check: Check::And,
        books_only: false,
    },
    Link {
        href: "/books",
        message: "components.Layout.Sidebar.books",
        icon: outline::BOOK_OPEN,
        active: |p| {
            p == "/books" || p == "/book" || p.starts_with("/books/") || p.starts_with("/book/")
        },
        permissions: &[],
        check: Check::And,
        books_only: true,
    },
    Link {
        href: "/requests",
        message: "components.Layout.Sidebar.requests",
        icon: outline::CLOCK,
        active: |p| p.starts_with("/requests"),
        permissions: &[],
        check: Check::And,
        books_only: false,
    },
    Link {
        href: "/blocklist",
        message: "components.Layout.Sidebar.blocklist",
        icon: outline::EYE_SLASH,
        active: |p| p.starts_with("/blocklist"),
        permissions: &[Permission::ManageBlocklist, Permission::ViewBlocklist],
        check: Check::Or,
        books_only: false,
    },
    Link {
        href: "/issues",
        message: "components.Layout.Sidebar.issues",
        icon: outline::EXCLAMATION_TRIANGLE,
        active: |p| p.starts_with("/issues"),
        permissions: &[
            Permission::ManageIssues,
            Permission::CreateIssues,
            Permission::ViewIssues,
        ],
        check: Check::Or,
        books_only: false,
    },
    Link {
        href: "/users",
        message: "components.Layout.Sidebar.users",
        icon: outline::USERS,
        active: |p| p.starts_with("/users"),
        permissions: &[Permission::ManageUsers],
        check: Check::And,
        books_only: false,
    },
    Link {
        href: "/settings",
        message: "components.Layout.Sidebar.settings",
        icon: outline::COG,
        active: |p| p.starts_with("/settings"),
        permissions: &[Permission::Admin],
        check: Check::And,
        books_only: false,
    },
];

fn visible_links(ctx: &Ctx) -> Vec<&'static Link> {
    let permissions = ctx.viewer.user.as_ref().map(|u| u.permissions).unwrap_or(0);
    let books = ctx.app.settings.bool("/books/listenarr/enabled");
    LINKS
        .iter()
        .filter(|l| !l.books_only || books)
        .filter(|l| l.permissions.is_empty() || has(l.permissions, permissions, l.check))
        .collect()
}

fn version_status(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let (update, behind) = crate::update::last();
    let local = commit_tag() == "local";
    let stream = if local {
        "Keep it up! 👍".to_string()
    } else {
        tt!(lang, "components.Layout.VersionStatus.streamdevelop")
    };
    let look = if update {
        "bg-yellow-500 text-white hover:bg-yellow-400"
    } else {
        "bg-gray-900 text-gray-300 hover:bg-gray-800"
    };
    html! {
        a href="/settings/about" class={ "mx-2 flex items-center rounded-lg p-2 text-xs ring-1 ring-gray-700 transition duration-300 " (look) } {
            @if local { (icons::solid(solid::CODE_BRACKET, "h-6 w-6")) } @else { (icons::solid(solid::BEAKER, "h-6 w-6")) }
            div class="flex min-w-0 flex-1 flex-col truncate px-2 last:pr-0" {
                span class="font-bold" { (stream) }
                span class="truncate" {
                    @if local { "(⌐■_■)" }
                    @else if behind > 0 { (t!(lang, "components.Layout.VersionStatus.commitsbehind", commitsBehind = behind)) }
                    @else if behind == -1 { (t!(lang, "components.Layout.VersionStatus.outofdate")) }
                    @else { code class="bg-transparent p-0" { (version().replace("develop-", "")) } }
                }
            }
            @if update { (icons::solid(solid::ARROW_UP_CIRCLE, "h-6 w-6")) }
        }
    }
}

fn link_class(active: bool) -> &'static str {
    if active {
        "group flex items-center rounded-md px-2 py-2 text-lg font-medium leading-6 text-white transition duration-150 ease-in-out focus:outline-none bg-gradient-to-br from-indigo-600 to-purple-600 hover:from-indigo-500 hover:to-purple-500"
    } else {
        "group flex items-center rounded-md px-2 py-2 text-lg font-medium leading-6 text-white transition duration-150 ease-in-out focus:outline-none hover:bg-gray-700 focus:bg-gray-700"
    }
}

fn sidebar(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let links = visible_links(ctx);
    let admin = ctx
        .viewer
        .user
        .as_ref()
        .is_some_and(|u| u.has_permission(Permission::Admin));
    let nav = |id: &str| {
        html! {
            div class="mt-8 flex-1 space-y-4 px-4" id=(id) {
                @for link in &links {
                    @let active = (link.active)(&ctx.path);
                    a href=(link.href) class=(link_class(active)) aria-current=[active.then_some("page")] {
                        (icons::line(link.icon, "mr-3 h-6 w-6"))
                        (t!(lang, link.message))
                    }
                }
            }
        }
    };
    html! {
        // Small screens: the menu opens over the page
        div class="lg:hidden" {
            div id="sidebar-panel" class="fixed inset-0 z-40 hidden" data-sidebar {
                div class="fixed inset-0 bg-gray-900/90" data-sidebar-close {}
                div class="sidebar relative flex h-full w-full max-w-xs flex-1 flex-col bg-gray-800" {
                    div class="sidebar-close-button absolute right-0 top-0 -mr-14 p-1" {
                        button type="button" class="flex h-12 w-12 items-center justify-center rounded-full focus:bg-gray-600 focus:outline-none"
                            aria-label=(tt!(lang, "components.Layout.Sidebar.closemenu")) data-sidebar-close {
                            (icons::line(outline::X_MARK, "h-6 w-6 text-white"))
                        }
                    }
                    nav class="flex h-0 flex-1 flex-col overflow-y-auto pb-8 pt-4 sm:pb-4" aria-label=(tt!(lang, "components.Layout.Sidebar.mainmenu")) {
                        div class="flex flex-shrink-0 items-center px-2" {
                            a href="/" class="relative block h-24 w-full px-4 py-2" {
                                img src="/logo_full.svg" alt=(tt!(lang, "components.Layout.Sidebar.home")) class="h-full w-full object-contain";
                            }
                        }
                        (nav("mobile-nav"))
                        @if admin { div class="px-2" { (version_status(ctx)) } }
                    }
                }
            }
        }
        // Large screens: always there
        div class="fixed bottom-0 left-0 top-0 z-30 hidden lg:flex lg:flex-shrink-0" {
            div class="sidebar flex w-64 flex-col" {
                div class="flex h-0 flex-1 flex-col" {
                    nav class="flex flex-1 flex-col overflow-y-auto pb-4 pt-4" aria-label=(tt!(lang, "components.Layout.Sidebar.mainmenu")) {
                        div class="flex flex-shrink-0 items-center" {
                            span class="w-full px-4 py-2 text-2xl text-gray-50" {
                                a href="/" class="relative block h-24" {
                                    img src="/logo_full.svg" alt=(tt!(lang, "components.Layout.Sidebar.home")) class="h-full w-full object-contain";
                                }
                            }
                        }
                        (nav("desktop-nav"))
                        @if admin { div class="px-2" { (version_status(ctx)) } }
                    }
                }
            }
        }
    }
}

/// The bar at the bottom on phones, as Seerr's MobileMenu
fn mobile_menu(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let links = visible_links(ctx);
    let (first, rest) = links.split_at(links.len().min(4));
    html! {
        nav class="fixed bottom-0 left-0 right-0 z-50 border-t border-gray-600 bg-gray-800/90 backdrop-blur sm:hidden"
            aria-label=(tt!(lang, "components.Layout.MobileMenu.menu")) {
            @if !rest.is_empty() {
                ul id="mobile-more" class="hidden space-y-1 border-b border-gray-700 px-4 py-2" {
                    @for link in rest {
                        @let active = (link.active)(&ctx.path);
                        li { a href=(link.href) class=(link_class(active)) aria-current=[active.then_some("page")] {
                            (icons::line(link.icon, "mr-3 h-6 w-6")) (t!(lang, link.message))
                        } }
                    }
                }
            }
            ul class="flex items-center justify-around px-2 py-2" {
                @for link in first {
                    @let active = (link.active)(&ctx.path);
                    li { a href=(link.href) aria-current=[active.then_some("page")]
                        class={ "flex flex-col items-center rounded-md px-2 py-1 text-xs " (if active { "text-indigo-400" } else { "text-white" }) } {
                        (icons::line(link.icon, "h-6 w-6")) span { (t!(lang, link.message)) }
                    } }
                }
                @if !rest.is_empty() {
                    li { button type="button" class="flex flex-col items-center px-2 py-1 text-xs text-white"
                        aria-expanded="false" aria-controls="mobile-more" data-toggle="mobile-more" {
                        (icons::line(outline::ELLIPSIS_HORIZONTAL, "h-6 w-6"))
                        span { (t!(lang, "components.Layout.MobileMenu.moreoptions")) }
                    } }
                }
            }
        }
    }
}

fn user_menu(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let Some(user) = &ctx.viewer.user else {
        return html! {};
    };
    let name = user.display_name();
    let requests_href = if user.has_any(&[Permission::ManageRequests, Permission::RequestView]) {
        format!("/users/{}/requests?filter=all", user.id)
    } else {
        "/requests".into()
    };
    let item = "flex items-center rounded px-4 py-2 text-sm font-medium text-gray-200 transition duration-150 ease-in-out hover:bg-gradient-to-br hover:from-indigo-600 hover:to-purple-600 hover:text-white focus:bg-gradient-to-br focus:from-indigo-600 focus:to-purple-600 focus:text-white focus:outline-none";
    html! {
        div class="relative ml-3" {
            button type="button" class="flex max-w-xs items-center rounded-full text-sm ring-1 ring-gray-700 focus:outline-none focus:ring-gray-500 hover:ring-gray-500"
                aria-label=(tt!(lang, "components.Layout.UserDropdown.usermenu", name = &name))
                aria-expanded="false" aria-controls="user-menu" data-toggle="user-menu" {
                img class="h-8 w-8 rounded-full object-cover sm:h-10 sm:w-10" src=(user.avatar) alt="";
            }
            div id="user-menu" class="absolute right-0 z-40 mt-2 hidden w-72 origin-top-right rounded-md shadow-lg" {
                div class="divide-y divide-gray-700 rounded-md bg-gray-800 ring-1 ring-gray-700" {
                    div class="flex flex-col space-y-4 px-4 py-4" {
                        div class="flex items-center space-x-2" {
                            img class="h-8 w-8 rounded-full object-cover sm:h-10 sm:w-10" src=(user.avatar) alt="";
                            div class="flex min-w-0 flex-col" {
                                span class="truncate text-xl font-semibold text-gray-200" { (name) }
                                @if name.to_lowercase() != user.email {
                                    span class="truncate text-sm text-gray-400" { (user.email) }
                                }
                            }
                        }
                    }
                    ul class="p-1" {
                        li { a href="/profile" class=(item) { (icons::solid(solid::USER, "mr-2 inline h-5 w-5")) span { (t!(lang, "components.Layout.UserDropdown.myprofile")) } } }
                        li { a href=(requests_href) class=(item) { (icons::line(outline::CLOCK, "mr-2 inline h-5 w-5")) span { (t!(lang, "components.Layout.UserDropdown.requests")) } } }
                        li { a href="/profile/settings" class=(item) { (icons::solid(solid::COG, "mr-2 inline h-5 w-5")) span { (t!(lang, "components.Layout.UserDropdown.settings")) } } }
                        li {
                            form method="post" action="/logout" { (ctx.csrf_field())
                                button type="submit" class={ (item) " w-full" } {
                                    (icons::line(outline::ARROW_LEFT_ON_RECTANGLE, "mr-2 inline h-5 w-5"))
                                    span { (t!(lang, "components.Layout.UserDropdown.signout")) }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn search(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    let placeholder = if ctx.app.settings.bool("/books/listenarr/enabled") {
        tt!(lang, "components.Layout.SearchInput.searchPlaceholderBooks")
    } else {
        tt!(lang, "components.Layout.SearchInput.searchPlaceholder")
    };
    html! {
        form class="flex flex-1" role="search" method="get" action="/search" {
            div class="flex w-full" {
                div class="relative flex w-full items-center text-white focus-within:text-gray-200" {
                    div class="pointer-events-none absolute inset-y-0 left-4 flex items-center" {
                        (icons::solid(solid::MAGNIFYING_GLASS, "h-5 w-5"))
                    }
                    input type="search" name="query" value=(ctx.query_param("query").unwrap_or_default())
                        class="block w-full rounded-full border border-gray-600 bg-gray-900 bg-opacity-80 py-2 pl-10 text-white placeholder-gray-300 hover:border-gray-500 focus:border-gray-500 focus:bg-opacity-100 focus:placeholder-gray-400 focus:outline-none focus:ring-0 sm:text-base"
                        placeholder=(placeholder) aria-label=(placeholder) autocomplete="off";
                }
            }
        }
    }
}

/// A page for someone signed in, in the frame
pub fn page(ctx: &Ctx, title: &str, content: Markup) -> Markup {
    let lang = ctx.lang();
    document(
        ctx,
        title,
        "",
        html! {
            div class="flex h-full min-h-full min-w-0 bg-gray-900" {
                a href="#main-content" class="sr-only rounded-md bg-indigo-600 px-4 py-2 font-medium text-white focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50" {
                    (t!(lang, "components.Layout.skiptocontent"))
                }
                div class="absolute top-0 h-64 w-full bg-gradient-to-bl from-gray-800 to-gray-900" {
                    div class="relative inset-0 h-full w-full bg-gradient-to-t from-gray-900 to-transparent" {}
                }
                (sidebar(ctx))
                (mobile_menu(ctx))
                div class="relative mb-16 flex w-0 min-w-0 flex-1 flex-col lg:ml-64" {
                    header class="searchbar fixed left-0 right-0 top-0 z-10 flex flex-shrink-0 bg-gray-900/80 backdrop-blur lg:left-64" {
                        div class="flex flex-1 items-center justify-between px-4 md:pl-4 md:pr-4" {
                            button type="button" class="mr-2 hidden text-white opacity-70 transition duration-300 focus:outline-none sm:block lg:hidden"
                                aria-label=(tt!(lang, "components.Layout.openmenu")) aria-expanded="false" aria-controls="sidebar-panel" data-sidebar-open {
                                (icons::solid(solid::BARS3_BOTTOM_LEFT, "h-7 w-7"))
                            }
                            (search(ctx))
                            div class="flex items-center" { (user_menu(ctx)) }
                        }
                    }
                    main id="main-content" class="relative top-16 z-0 focus:outline-none" tabindex="-1" {
                        div class="mb-6" {
                            div class="max-w-8xl mx-auto px-4" { (user_warnings(ctx)) (content) }
                        }
                    }
                    (toasts(ctx))
                }
            }
        },
    )
}

/// Seerr's toasts: the message from the last action, and the place where
/// seerr.js puts new ones. Screen readers hear them as they appear.
pub fn toasts(ctx: &Ctx) -> Markup {
    let lang = ctx.lang();
    html! {
        div id="toasts" class="toast-container pointer-events-none fixed inset-x-0 top-16 z-[1000] flex flex-col items-end" aria-live="polite" role="status" {
            @if let Some(f) = &ctx.flash {
                (toast(lang, &f.appearance, maud::PreEscaped(f.message.clone())))
                @for (a, m) in &f.more { (toast(lang, a, maud::PreEscaped(m.clone()))) }
            }
        }
        template id="toast-template" { (toast(lang, "success", html! {})) }
    }
}

pub fn toast(lang: &str, appearance: &str, message: Markup) -> Markup {
    let icon = match appearance {
        "error" => icons::line(outline::EXCLAMATION_CIRCLE, "h-6 w-6 text-red-500"),
        "info" => icons::line(outline::INFORMATION_CIRCLE, "h-6 w-6 text-indigo-500"),
        "warning" => icons::line(outline::EXCLAMATION_TRIANGLE, "h-6 w-6 text-orange-400"),
        _ => icons::line(outline::CHECK_CIRCLE, "h-6 w-6 text-green-400"),
    };
    html! {
        div class="toast pointer-events-none flex max-w-full items-end justify-center px-2 py-2 sm:items-start sm:justify-end" data-toast=(appearance) {
            div class="pointer-events-auto w-full max-w-sm rounded-lg bg-gray-800 shadow-lg ring-1 ring-gray-500" {
                div class="overflow-hidden rounded-lg ring-1 ring-black ring-opacity-5" {
                    div class="p-4" {
                        div class="flex items-start" {
                            div class="flex-shrink-0" data-toast-icon { (icon) }
                            div class="ml-3 w-0 flex-1 text-white" data-toast-text { (message) }
                            div class="ml-4 flex flex-shrink-0" {
                                button type="button" aria-label=(tt!(lang, "i18n.close")) data-toast-close
                                    class="inline-flex text-gray-400 transition duration-150 ease-in-out focus:text-gray-500 focus:outline-none" {
                                    (icons::solid(solid::X_MARK, "h-5 w-5"))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A page without the frame, such as signing in
pub fn bare(ctx: &Ctx, title: &str, content: Markup) -> Markup {
    document(ctx, title, "", content)
}

/// Seerr's page heading
pub fn header(title: &Markup, subtitle: Option<Markup>) -> Markup {
    html! {
        div class="mb-5 mt-6 md:flex md:items-center md:justify-between" {
            div class="min-w-0 flex-1 mx-0" {
                h1 class="mb-4 text-2xl font-bold leading-7 text-gray-100 sm:overflow-hidden sm:overflow-ellipsis sm:whitespace-nowrap sm:text-4xl sm:leading-9 md:mb-0" {
                    span class="text-overseerr" { (title) }
                }
                @if let Some(s) = subtitle { div class="mt-1 text-lg text-gray-400" { (s) } }
            }
        }
    }
}
