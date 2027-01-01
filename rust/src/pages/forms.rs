//! The pieces of Seerr's settings forms: rows with labels and tips, inputs,
//! checkboxes, the region, language and quota pickers, the password box
//! that can show what was typed, and the Save bar. And reading what a form
//! sent.

use maud::{Markup, PreEscaped, html};
use serde_json::Value;

use super::Ctx;
use super::widgets::{self, Look, Size};
use crate::icons::{self, outline, solid};
use crate::{t, tt};

/// What a form sent
pub struct Sent(pub Vec<(String, String)>);

impl Sent {
    pub fn parse(body: &str) -> Sent {
        Sent(super::form_urlencoded_pairs(body))
    }
    pub fn get(&self, k: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(fk, _)| fk == k)
            .map(|(_, v)| v.as_str())
    }
    pub fn text(&self, k: &str) -> String {
        self.get(k).unwrap_or("").to_string()
    }
    pub fn all(&self, k: &str) -> Vec<&str> {
        self.0
            .iter()
            .filter(|(fk, _)| fk == k)
            .map(|(_, v)| v.as_str())
            .collect()
    }
    /// A checkbox: there when ticked
    pub fn checked(&self, k: &str) -> bool {
        self.get(k)
            .is_some_and(|v| v == "on" || v == "true" || v == "1")
    }
    pub fn number(&self, k: &str) -> Option<i64> {
        self.get(k).and_then(|v| v.trim().parse().ok())
    }
    pub fn has(&self, k: &str) -> bool {
        self.get(k).is_some()
    }
}

/// A form row: the label with its tip on one side, the field on the other
pub fn row(
    label: Markup,
    for_id: Option<&str>,
    required: bool,
    tip: Option<Markup>,
    content: Markup,
) -> Markup {
    html! {
        div class="form-row" {
            label for=[for_id] class="text-label" {
                @if tip.is_some() { span { (label) } } @else { (label) }
                @if required { span class="label-required" { "*" } }
                @if let Some(t) = tip { span class="label-tip" { (t) } }
            }
            div class="form-input-area" { (content) }
        }
    }
}

/// The error under a field, read out when it appears
pub fn error(id: &str, message: Option<&str>) -> Markup {
    html! {
        @if let Some(m) = message {
            div class="error" role="alert" id={ (id) "-error" } { (m) }
        }
    }
}

/// A text input inside Seerr's field box
pub struct Input<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub value: &'a str,
    pub kind: &'a str,
    pub placeholder: Option<&'a str>,
    pub disabled: bool,
    pub required: bool,
    pub error: Option<&'a str>,
    pub extra_class: &'a str,
    pub inputmode: Option<&'a str>,
    pub autocomplete: Option<&'a str>,
}

impl<'a> Input<'a> {
    pub fn new(id: &'a str, value: &'a str) -> Input<'a> {
        Input {
            id,
            name: id,
            value,
            kind: "text",
            placeholder: None,
            disabled: false,
            required: false,
            error: None,
            extra_class: "",
            inputmode: None,
            autocomplete: None,
        }
    }
}

pub fn input(i: Input<'_>) -> Markup {
    html! {
        div class="form-input-field" {
            input id=(i.id) name=(i.name) type=(i.kind) value=(i.value) placeholder=[i.placeholder]
                disabled[i.disabled] required[i.required] class=(i.extra_class) inputmode=[i.inputmode]
                autocomplete=[i.autocomplete]
                aria-invalid=[i.error.is_some().then_some("true")]
                aria-describedby=[i.error.is_some().then(|| format!("{}-error", i.id))];
        }
        (error(i.id, i.error))
    }
}

/// SensitiveInput: a password box with a button that shows what was typed
pub fn sensitive(
    ctx: &Ctx,
    id: &str,
    name: &str,
    value: &str,
    autocomplete: &str,
    error_text: Option<&str>,
    disabled: bool,
) -> Markup {
    let lang = ctx.lang();
    html! {
        div class="form-input-field" {
            input id=(id) name=(name) type="password" value=(value) autocomplete=(autocomplete)
                data-form-type="other" data-1pignore="true" data-lpignore="true" class="rounded-l-only" disabled[disabled]
                aria-invalid=[error_text.is_some().then_some("true")]
                aria-describedby=[error_text.is_some().then(|| format!("{id}-error"))];
            button type="button" class="input-action" aria-label=(tt!(lang, "components.Common.SensitiveInput.show"))
                data-reveal=(id) data-show=(tt!(lang, "components.Common.SensitiveInput.show")) data-hide=(tt!(lang, "components.Common.SensitiveInput.hide")) {
                span data-eye-closed { (icons::solid(solid::EYE_SLASH, "")) }
                span data-eye-open class="hidden" { (icons::solid(solid::EYE, "")) }
            }
        }
        (error(id, error_text))
    }
}

/// A checkbox row, with the label and tip on the left
pub fn checkbox_row(
    id: &str,
    checked: bool,
    disabled: bool,
    label: Markup,
    tip: Option<Markup>,
) -> Markup {
    html! {
        div class={ "form-row" (if disabled { " opacity-50" } else { "" }) } {
            label for=(id) class="checkbox-label" {
                @if tip.is_some() { span { (label) } } @else { (label) }
                @if let Some(t) = tip { span class="label-tip" { (t) } }
            }
            div class="form-input-area" {
                input type="checkbox" id=(id) name=(id) checked[checked] disabled[disabled];
            }
        }
    }
}

/// The Save bar at the bottom of a settings form
pub fn save_bar(ctx: &Ctx, extra: Markup) -> Markup {
    let lang = ctx.lang();
    html! {
        div class="actions" {
            div class="flex justify-end" {
                (extra)
                span class="ml-3 inline-flex rounded-md shadow-sm" {
                    button type="submit" class=(widgets::button_class(Look::Primary, Size::Md, "")) {
                        span class="flex items-center" {
                            (icons::line(outline::ARROW_DOWN_ON_SQUARE, ""))
                            span { (t!(lang, "i18n.save")) }
                        }
                    }
                }
            }
        }
    }
}

/// RegionSelector, as a list to pick from
pub async fn region_select(
    ctx: &Ctx,
    name: &str,
    value: &str,
    user_setting: bool,
    disable_all: bool,
    streaming: bool,
    watch_providers: bool,
) -> Markup {
    let lang = ctx.lang();
    let list = ctx
        .get(if watch_providers {
            "/watchproviders/regions"
        } else {
            "/regions"
        })
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut regions: Vec<(String, String)> = list
        .iter()
        .map(|r| {
            (
                r["iso_3166_1"].as_str().unwrap_or("").to_string(),
                r["english_name"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    regions.sort_by(|a, b| a.1.cmp(&b.1));
    let server = ctx.app.settings.str(if streaming {
        "/main/streamingRegion"
    } else {
        "/main/discoverRegion"
    });
    let server_name = regions
        .iter()
        .find(|(c, _)| *c == server)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| {
            if server.is_empty() {
                tt!(lang, "components.RegionSelector.regionDefault")
            } else {
                server.clone()
            }
        });
    html! {
        select id=(name) name=(name) {
            @if user_setting {
                option value="" selected[value.is_empty()] { (t!(lang, "components.RegionSelector.regionServerDefault", region = server_name)) }
            }
            @if !disable_all {
                @let v = if user_setting { "all" } else { "" };
                option value=(v) selected[value == v || (!user_setting && value.is_empty())] { (t!(lang, "components.RegionSelector.regionDefault")) }
            }
            @for (code, english) in &regions {
                option value=(code) selected[value == code] data-display="region" data-code=(code) { (english) }
            }
        }
    }
}

/// What a RegionSelector sent
pub fn region_value(v: &str) -> String {
    v.to_string()
}

/// LanguageSelector: all languages, the server's default (for a user), or
/// some languages
pub async fn language_select(
    ctx: &Ctx,
    field: &str,
    value: &str,
    user_setting: bool,
    disabled: bool,
) -> Markup {
    let lang = ctx.lang();
    let list = ctx
        .get("/languages")
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let mut languages: Vec<(String, String)> = list
        .iter()
        .map(|l| {
            (
                l["iso_639_1"].as_str().unwrap_or("").to_string(),
                l["english_name"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    languages.sort_by(|a, b| a.1.cmp(&b.1));
    let name_of = |code: &str| {
        languages
            .iter()
            .find(|(c, _)| c == code)
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| code.to_string())
    };
    let server = ctx.app.settings.str("/main/originalLanguage");
    let server_label = if server.is_empty() {
        tt!(lang, "components.LanguageSelector.originalLanguageDefault")
    } else {
        server
            .split('|')
            .map(name_of)
            .reduce(|a, b| tt!(lang, "i18n.delimitedlist", a = a, b = b))
            .unwrap_or_default()
    };
    let chosen: Vec<&str> = value.split('|').filter(|v| !v.is_empty()).collect();
    let is_all = (user_setting && value == "all") || (!user_setting && value.is_empty());
    let is_server = user_setting && (value.is_empty() || value == "server");
    html! {
        select id=(field) name=(field) multiple size="8" aria-label=(tt!(lang, "components.LanguageSelector.language")) disabled[disabled] {
            option value="all" selected[is_all] { (t!(lang, "components.LanguageSelector.originalLanguageDefault")) }
            @if user_setting {
                option value="server" selected[is_server] { (t!(lang, "components.LanguageSelector.languageServerDefault", language = server_label)) }
            }
            @for (code, english) in &languages {
                option value=(code) selected[!is_all && !is_server && chosen.contains(&code.as_str())] data-display="language" data-code=(code) { (english) }
            }
        }
    }
}

/// What a LanguageSelector sent
pub fn language_value(sent: &Sent, field: &str, user_setting: bool) -> String {
    let picked = sent.all(field);
    if picked.contains(&"server") {
        return String::new();
    }
    if picked.contains(&"all") || picked.is_empty() {
        return if user_setting && picked.contains(&"all") {
            "all".into()
        } else {
            String::new()
        };
    }
    picked.join("|")
}

/// QuotaSelector: so many movies or seasons every so many days
pub fn quota_selector(
    ctx: &Ctx,
    media_type: &str,
    limit_field: &str,
    days_field: &str,
    limit: i64,
    days: i64,
    disabled: bool,
) -> Markup {
    let lang = ctx.lang();
    let scope = "components.QuotaSelector";
    let select = |id: &str, label: &str, value: i64| {
        html! {
            select id=(id) name=(id) aria-label=(tt!(lang, &format!("{scope}.{label}"))) class="short inline" disabled[disabled] {
                option value="0" selected[value == 0] { (t!(lang, &format!("{scope}.unlimited"))) }
                @for n in 1..=100 { option value=(n) selected[n == value] { (n) } }
            }
        }
    };
    let units = PreEscaped(format!(
        "<span class=\"{}\" data-quota-units>",
        if limit != 0 { "" } else { "hidden" }
    ));
    html! {
        div class=(if disabled { "opacity-50" } else { "" }) data-quota=(limit_field) {
            (crate::i18n::html(lang, &format!("{scope}.{}", if media_type == "movie" { "movieRequests" } else { "tvRequests" }), &[
                ("quotaLimit", select(limit_field, "numberofrequests", limit).into()),
                ("quotaDays", select(days_field, "numberofdays", days).into()),
                ("movies", tt!(lang, &format!("{scope}.movies"), count = limit).into()),
                ("seasons", tt!(lang, &format!("{scope}.seasons"), count = limit).into()),
                ("days", tt!(lang, &format!("{scope}.days"), count = days).into()),
                ("quotaUnits", units.into()),
            ]))
        }
    }
}

/// The languages Seerr offers, with their own names
pub fn locales() -> Vec<(&'static str, &'static str)> {
    crate::i18n::LOCALES.to_vec()
}

/// Whether a value from the API is "set", as JavaScript's != undefined
pub fn defined(v: &Value) -> bool {
    !v.is_null()
}

/// validator's isEmail with require_tld off, near enough for a form's check
pub fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.rsplit_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && local
            .chars()
            .all(|c| c.is_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c));
    let domain_ok = !domain.is_empty()
        && domain.len() <= 254
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_alphanumeric() || c == '-')
        });
    local_ok && domain_ok
}
