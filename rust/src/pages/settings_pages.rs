//! The settings pages of the whole program (Settings*), and the pieces they
//! share such as SettingsBadge.

use maud::{Markup, html};

use super::Ctx;
use super::badges::{self, BadgeKind};
use crate::{t, tt};

/// SettingsBadge: advanced, experimental or needs a restart
pub fn badge(ctx: &Ctx, kind: &str) -> Markup {
    let lang = ctx.lang();
    let (look, text, tip, extra) = match kind {
        "advanced" => (
            BadgeKind::Danger,
            "i18n.advanced",
            "components.Settings.advancedTooltip",
            "",
        ),
        "experimental" => (
            BadgeKind::Warning,
            "i18n.experimental",
            "components.Settings.experimentalTooltip",
            "",
        ),
        _ => (
            BadgeKind::Primary,
            "i18n.restartRequired",
            "components.Settings.restartrequiredTooltip",
            "",
        ),
    };
    let tip = tt!(lang, tip);
    html! {
        span data-tip=(tip) {
            (badges::badge(look, None, extra, html! { (t!(lang, text)) span class="sr-only" { ": " (tip) } }))
        }
    }
}
