//! Pieces every page uses, with Seerr's own look.

use maud::{Markup, html};

use crate::icons;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Default,
    Primary,
    Danger,
    Warning,
    Success,
    Ghost,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
}

/// The classes of Seerr's Button
pub fn button(kind: Kind, size: Size) -> String {
    let base = "inline-flex items-center justify-center border leading-5 font-medium rounded-md focus:outline-none transition ease-in-out duration-150 cursor-pointer disabled:opacity-50 whitespace-nowrap";
    let look = match kind {
        Kind::Primary => {
            "text-white border border-indigo-500 bg-indigo-600/80 hover:bg-indigo-600 hover:border-indigo-500 focus:border-indigo-700 focus:ring-indigo active:bg-indigo-600 active:border-indigo-700"
        }
        Kind::Danger => {
            "text-white bg-red-600/80 border-red-500 hover:bg-red-600 hover:border-red-500 focus:border-red-700 focus:ring-red active:bg-red-700 active:border-red-700"
        }
        Kind::Warning => {
            "text-white border border-yellow-600 bg-yellow-700 hover:bg-yellow-600 hover:border-yellow-500 focus:border-yellow-700 focus:ring-yellow active:bg-yellow-700 active:border-yellow-700"
        }
        Kind::Success => {
            "text-white bg-green-700 border-green-600 hover:bg-green-600 hover:border-green-500 focus:border-green-700 focus:ring-green active:bg-green-700 active:border-green-700"
        }
        Kind::Ghost => {
            "text-white bg-transparent border-gray-600 hover:border-gray-200 focus:border-gray-100 active:border-gray-100"
        }
        Kind::Default => {
            "text-gray-200 bg-gray-800/80 border-gray-600 hover:text-white hover:bg-gray-700 hover:border-gray-600 group-hover:text-white group-hover:bg-gray-700 group-hover:border-gray-600 focus:border-blue-300 focus:ring-blue active:text-gray-200 active:bg-gray-700 active:border-gray-600"
        }
    };
    let size = match size {
        Size::Small => "px-2.5 py-1.5 text-xs button-sm",
        Size::Medium => "px-4 py-2 text-sm button-md",
        Size::Large => "px-6 py-3 text-base button-lg",
    };
    format!("{base} {look} {size}")
}

/// A red box that screen readers announce as soon as the page opens
pub fn error_alert(message: &Markup) -> Markup {
    html! {
        div class="mb-4 rounded-md bg-red-600 p-4" role="alert" {
            div class="flex" {
                div class="flex-shrink-0" { (icons::line(icons::outline::X_CIRCLE, "h-5 w-5 text-red-300")) }
                div class="ml-3" { p class="text-sm font-medium text-white" { (message) } }
            }
        }
    }
}

/// A yellow note
pub fn warning(message: &Markup) -> Markup {
    html! {
        div class="mb-4 rounded-md border border-yellow-500 bg-yellow-500/20 p-4 text-sm text-yellow-100" role="status" {
            div class="flex items-center" {
                (icons::solid(icons::solid::EXCLAMATION_TRIANGLE, "mr-3 h-5 w-5 flex-shrink-0 text-yellow-300"))
                span { (message) }
            }
        }
    }
}
