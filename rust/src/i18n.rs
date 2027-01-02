//! Seerr's own translation files, in the ICU message format they are written in.
//! Messages keep Seerr's names, so the files work here unchanged.

use std::collections::HashMap;
use std::sync::OnceLock;

use intl_pluralrules::{PluralCategory, PluralRuleType, PluralRules};
use maud::{Markup, PreEscaped};
use rust_embed::RustEmbed;
use unic_langid::LanguageIdentifier;

#[derive(RustEmbed)]
#[folder = "../src/i18n/locale"]
struct Translations;

/// Messages only this version has, in English; other languages fall back to them.
/// The server's own messages (notifications), one file per language
#[derive(RustEmbed)]
#[folder = "../server/i18n/locale"]
struct ServerTranslations;

#[derive(RustEmbed)]
#[folder = "i18n"]
struct Extra;

/// The languages people can choose, as Seerr offers them.
pub const LOCALES: &[(&str, &str)] = &[
    ("bg", "Bulgarian"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("en", "English"),
    ("es", "Español"),
    ("es-MX", "Español (Latinoamérica)"),
    ("et", "Eesti"),
    ("fi", "Finnish"),
    ("fr", "Français"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hr", "Hrvatski"),
    ("it", "Italiano"),
    ("lb", "Lëtzebuergesch"),
    ("lt", "Lietuvių"),
    ("hu", "Magyar"),
    ("nl", "Nederlands"),
    ("nb-NO", "Norsk Bokmål"),
    ("pl", "Polski"),
    ("pt-BR", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"),
    ("sq", "Shqip"),
    ("sv", "Svenska"),
    ("el", "Ελληνικά"),
    ("ro", "Romanian"),
    ("ru", "pусский"),
    ("sr", "српски језик"),
    ("tr", "Türkçe"),
    ("ar", "العربية"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("uk", "українська мова"),
    ("vi", "Tiếng Việt"),
    ("zh-TW", "繁體中文"),
    ("zh-CN", "简体中文"),
];

/// Languages written from right to left
const RIGHT_TO_LEFT: &[&str] = &["ar", "he"];

pub fn is_locale(code: &str) -> bool {
    LOCALES.iter().any(|(c, _)| *c == code)
}

pub fn direction(locale: &str) -> &'static str {
    if RIGHT_TO_LEFT.contains(&locale) {
        "rtl"
    } else {
        "ltr"
    }
}

fn file_name(locale: &str) -> String {
    match locale {
        "zh-CN" => "zh_Hans".into(),
        "zh-TW" => "zh_Hant".into(),
        other => other.replace('-', "_"),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Text(String),
    Arg(String),
    Pound,
    Plural {
        arg: String,
        ordinal: bool,
        offset: i64,
        cases: Vec<(String, Vec<Node>)>,
    },
    Select {
        arg: String,
        cases: Vec<(String, Vec<Node>)>,
    },
    Tag {
        name: String,
        children: Vec<Node>,
    },
}

struct Parser {
    s: Vec<char>,
    i: usize,
}

impl Parser {
    fn peek(&self, offset: usize) -> Option<char> {
        self.s.get(self.i + offset).copied()
    }

    fn skip_space(&mut self) {
        while self.peek(0).is_some_and(char::is_whitespace) {
            self.i += 1;
        }
    }

    fn read_until(&mut self, stop: &[char]) -> String {
        let start = self.i;
        while self.peek(0).is_some_and(|c| !stop.contains(&c)) {
            self.i += 1;
        }
        self.s[start..self.i]
            .iter()
            .collect::<String>()
            .trim()
            .to_string()
    }

    fn nodes(&mut self, in_plural: bool, in_tag: bool) -> Vec<Node> {
        let mut out = Vec::new();
        let mut text = String::new();
        let flush = |text: &mut String, out: &mut Vec<Node>| {
            if !text.is_empty() {
                out.push(Node::Text(std::mem::take(text)));
            }
        };

        while let Some(c) = self.peek(0) {
            match c {
                '\'' => match self.peek(1) {
                    Some('\'') => {
                        text.push('\'');
                        self.i += 2;
                    }
                    Some('{' | '}' | '#' | '<' | '>' | '|') => {
                        // Quoted text runs to the next single apostrophe
                        self.i += 1;
                        while let Some(q) = self.peek(0) {
                            if q == '\'' {
                                if self.peek(1) == Some('\'') {
                                    text.push('\'');
                                    self.i += 2;
                                    continue;
                                }
                                self.i += 1;
                                break;
                            }
                            text.push(q);
                            self.i += 1;
                        }
                    }
                    _ => {
                        text.push('\'');
                        self.i += 1;
                    }
                },
                '{' => {
                    flush(&mut text, &mut out);
                    self.i += 1;
                    out.push(self.argument());
                }
                '}' => break,
                '#' if in_plural => {
                    flush(&mut text, &mut out);
                    out.push(Node::Pound);
                    self.i += 1;
                }
                '<' if self.peek(1) == Some('/') => {
                    if !in_tag {
                        text.push(c);
                        self.i += 1;
                        continue;
                    }
                    while self.peek(0).is_some_and(|c| c != '>') {
                        self.i += 1;
                    }
                    self.i += 1;
                    break;
                }
                '<' if self.peek(1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                    flush(&mut text, &mut out);
                    self.i += 1;
                    let name = self.read_until(&['>', '/']);
                    if self.peek(0) == Some('/') {
                        self.i += 2;
                        out.push(Node::Tag {
                            name,
                            children: Vec::new(),
                        });
                        continue;
                    }
                    self.i += 1;
                    let children = self.nodes(in_plural, true);
                    out.push(Node::Tag { name, children });
                }
                _ => {
                    text.push(c);
                    self.i += 1;
                }
            }
        }
        flush(&mut text, &mut out);
        out
    }

    fn argument(&mut self) -> Node {
        self.skip_space();
        let arg = self.read_until(&[',', '}']);
        if self.peek(0) != Some(',') {
            self.i += 1;
            return Node::Arg(arg);
        }
        self.i += 1;
        let kind = self.read_until(&[',', '}']);
        match kind.as_str() {
            "plural" | "selectordinal" | "select" => {
                self.i += 1;
                let mut offset = 0;
                let mut cases = Vec::new();
                loop {
                    self.skip_space();
                    match self.peek(0) {
                        None => break,
                        Some('}') => {
                            self.i += 1;
                            break;
                        }
                        _ => {}
                    }
                    let selector = self.read_until(&['{', ' ', '\n', '\t']);
                    if let Some(value) = selector.strip_prefix("offset:") {
                        offset = value.trim().parse().unwrap_or(0);
                        continue;
                    }
                    self.skip_space();
                    if self.peek(0) != Some('{') {
                        break;
                    }
                    self.i += 1;
                    let children = self.nodes(kind != "select", false);
                    self.i += 1;
                    cases.push((selector, children));
                }
                if kind == "select" {
                    Node::Select { arg, cases }
                } else {
                    Node::Plural {
                        arg,
                        ordinal: kind == "selectordinal",
                        offset,
                        cases,
                    }
                }
            }
            _ => {
                // number, date and time: the value is shown as it is
                let mut depth = 1;
                while let Some(c) = self.peek(0) {
                    self.i += 1;
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                Node::Arg(arg)
            }
        }
    }
}

fn parse(message: &str) -> Vec<Node> {
    let mut parser = Parser {
        s: message.chars().collect(),
        i: 0,
    };
    let mut nodes = parser.nodes(false, false);
    // A stray closing brace ends the parse early; keep the rest as text
    if parser.i < parser.s.len() {
        nodes.push(Node::Text(parser.s[parser.i..].iter().collect()));
    }
    nodes
}

/// A value to put into a message
pub enum Value {
    Text(String),
    Number(i64),
    Html(Markup),
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Text(v.to_string())
    }
}
impl From<&String> for Value {
    fn from(v: &String) -> Self {
        Value::Text(v.clone())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Text(v)
    }
}
impl From<Markup> for Value {
    fn from(v: Markup) -> Self {
        Value::Html(v)
    }
}
macro_rules! number_value {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(v: $t) -> Self {
                Value::Number(v as i64)
            }
        }
    )*};
}
number_value!(i32, i64, u32, u64, usize);

pub struct Catalog {
    messages: HashMap<String, HashMap<String, Vec<Node>>>,
    cardinal: HashMap<String, PluralRules>,
    ordinal: HashMap<String, PluralRules>,
}

fn load(bytes: &[u8]) -> HashMap<String, Vec<Node>> {
    serde_json::from_slice::<HashMap<String, String>>(bytes)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, message)| !message.is_empty())
        .map(|(id, message)| (id, parse(&message)))
        .collect()
}

impl Catalog {
    fn new() -> Self {
        let mut messages = HashMap::new();
        let mut cardinal = HashMap::new();
        let mut ordinal = HashMap::new();
        for (locale, _) in LOCALES {
            if let Some(file) = Translations::get(&format!("{}.json", file_name(locale))) {
                messages.insert(locale.to_string(), load(&file.data));
            }
            let server_file = match *locale {
                "zh-CN" => "zh-Hans".to_string(),
                "zh-TW" => "zh-Hant".to_string(),
                other => other.to_string(),
            };
            if let Some(file) = ServerTranslations::get(&format!("{server_file}.json")) {
                messages
                    .entry(locale.to_string())
                    .or_default()
                    .extend(load(&file.data));
            }
            let id: LanguageIdentifier = locale.parse().unwrap_or_default();
            let language: LanguageIdentifier = id.language.as_str().parse().unwrap_or_default();
            for (rules, kind) in [
                (&mut cardinal, PluralRuleType::CARDINAL),
                (&mut ordinal, PluralRuleType::ORDINAL),
            ] {
                if let Ok(r) = PluralRules::create(id.clone(), kind)
                    .or_else(|_| PluralRules::create(language.clone(), kind))
                {
                    rules.insert(locale.to_string(), r);
                }
            }
        }
        if let Some(file) = Extra::get("en.json") {
            let english = messages.entry("en".to_string()).or_default();
            for (id, nodes) in load(&file.data) {
                english.entry(id).or_insert(nodes);
            }
        }
        Catalog {
            messages,
            cardinal,
            ordinal,
        }
    }

    fn find(&self, locale: &str, id: &str) -> Option<&Vec<Node>> {
        self.messages
            .get(locale)
            .and_then(|m| m.get(id))
            .or_else(|| self.messages.get("en").and_then(|m| m.get(id)))
    }

    fn category(&self, locale: &str, ordinal: bool, n: i64) -> &'static str {
        let rules = if ordinal {
            &self.ordinal
        } else {
            &self.cardinal
        };
        let Some(rules) = rules.get(locale).or_else(|| rules.get("en")) else {
            return "other";
        };
        match rules.select(n) {
            Ok(PluralCategory::ZERO) => "zero",
            Ok(PluralCategory::ONE) => "one",
            Ok(PluralCategory::TWO) => "two",
            Ok(PluralCategory::FEW) => "few",
            Ok(PluralCategory::MANY) => "many",
            _ => "other",
        }
    }

    fn render(
        &self,
        locale: &str,
        nodes: &[Node],
        args: &[(&str, Value)],
        pound: Option<i64>,
        html: bool,
        out: &mut String,
    ) {
        let value = |name: &str| args.iter().find(|(k, _)| *k == name).map(|(_, v)| v);
        let number = |name: &str| match value(name) {
            Some(Value::Number(n)) => *n,
            Some(Value::Text(t)) => t.parse().unwrap_or(0),
            _ => 0,
        };
        for node in nodes {
            match node {
                Node::Text(t) => push_text(out, t, html),
                Node::Pound => out.push_str(&pound.unwrap_or(0).to_string()),
                Node::Arg(name) => match value(name) {
                    Some(Value::Text(t)) => push_text(out, t, html),
                    Some(Value::Number(n)) => out.push_str(&n.to_string()),
                    Some(Value::Html(m)) if html => out.push_str(&m.0),
                    Some(Value::Html(m)) => out.push_str(&strip_tags(&m.0)),
                    None => {}
                },
                Node::Plural {
                    arg,
                    ordinal,
                    offset,
                    cases,
                } => {
                    let n = number(arg);
                    let exact = format!("={n}");
                    let category = self.category(locale, *ordinal, n - offset);
                    let case = cases
                        .iter()
                        .find(|(s, _)| *s == exact)
                        .or_else(|| cases.iter().find(|(s, _)| s == category))
                        .or_else(|| cases.iter().find(|(s, _)| s == "other"));
                    if let Some((_, children)) = case {
                        self.render(locale, children, args, Some(n - offset), html, out);
                    }
                }
                Node::Select { arg, cases } => {
                    let key = match value(arg) {
                        Some(Value::Text(t)) => t.clone(),
                        Some(Value::Number(n)) => n.to_string(),
                        _ => String::new(),
                    };
                    let case = cases
                        .iter()
                        .find(|(s, _)| *s == key)
                        .or_else(|| cases.iter().find(|(s, _)| s == "other"));
                    if let Some((_, children)) = case {
                        self.render(locale, children, args, pound, html, out);
                    }
                }
                Node::Tag { name, children } => {
                    if !html {
                        self.render(locale, children, args, pound, html, out);
                        continue;
                    }
                    // A value with the tag's name can hold the opening tag to use
                    let (open, close) = match value(name) {
                        Some(Value::Html(m)) => (m.0.clone(), closing(&m.0)),
                        _ => match name.as_str() {
                            "strong" | "b" => ("<strong>".into(), "</strong>".into()),
                            "em" | "i" => ("<em>".into(), "</em>".into()),
                            "code" => ("<code>".into(), "</code>".into()),
                            "hidden" => ("<span class=\"sr-only\">".into(), "</span>".into()),
                            _ => (String::new(), String::new()),
                        },
                    };
                    out.push_str(&open);
                    self.render(locale, children, args, pound, html, out);
                    out.push_str(&close);
                }
            }
        }
    }
}

fn closing(open: &str) -> String {
    let name: String = open
        .trim_start_matches('<')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if name.is_empty() {
        String::new()
    } else {
        format!("</{name}>")
    }
}

fn push_text(out: &mut String, text: &str, html: bool) {
    if !html {
        out.push_str(text);
        return;
    }
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(Catalog::new)
}

/// Loads every language now, so the first page does not wait for it
pub fn init() {
    catalog();
}

/// A message for a page, with its tags
pub fn html(locale: &str, id: &str, args: &[(&str, Value)]) -> Markup {
    let catalog = catalog();
    let mut out = String::new();
    match catalog.find(locale, id) {
        Some(nodes) => catalog.render(locale, nodes, args, None, true, &mut out),
        None => push_text(&mut out, id, true),
    }
    PreEscaped(out)
}

/// A message as plain text, for attributes, titles and answers
pub fn text(locale: &str, id: &str, args: &[(&str, Value)]) -> String {
    let catalog = catalog();
    let mut out = String::new();
    match catalog.find(locale, id) {
        Some(nodes) => catalog.render(locale, nodes, args, None, false, &mut out),
        None => out.push_str(id),
    }
    out
}

/// `t!(lang, "components.Login.signin")` or `t!(lang, "id", count = 3)`
#[macro_export]
macro_rules! t {
    ($lang:expr, $id:expr) => {
        $crate::i18n::html($lang, $id, &[])
    };
    ($lang:expr, $id:expr, $($k:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::html($lang, $id, &[$((stringify!($k), $crate::i18n::Value::from($v))),+])
    };
}

/// Like `t!`, as plain text
#[macro_export]
macro_rules! tt {
    ($lang:expr, $id:expr) => {
        $crate::i18n::text($lang, $id, &[])
    };
    ($lang:expr, $id:expr, $($k:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::text($lang, $id, &[$((stringify!($k), $crate::i18n::Value::from($v))),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(locale: &str, message: &str, args: &[(&str, Value)]) -> String {
        let mut out = String::new();
        catalog().render(locale, &parse(message), args, None, true, &mut out);
        out
    }

    #[test]
    fn plurals_and_tags() {
        let m = "{count, plural, =0 {No requests} one {# request} other {# requests}}";
        assert_eq!(fmt("en", m, &[("count", 0.into())]), "No requests");
        assert_eq!(fmt("en", m, &[("count", 1.into())]), "1 request");
        assert_eq!(fmt("en", m, &[("count", 5.into())]), "5 requests");
        assert_eq!(
            fmt(
                "en",
                "Request<hidden> {title}</hidden>",
                &[("title", "A & B".into())]
            ),
            "Request<span class=\"sr-only\"> A &amp; B</span>"
        );
        assert_eq!(
            fmt("en", "It''s '{'not'}' an arg", &[]),
            "It's {not} an arg"
        );
        assert_eq!(
            fmt(
                "en",
                "{a, select, yes {Y {b}} other {N}}",
                &[("a", "yes".into()), ("b", "!".into())]
            ),
            "Y !"
        );
    }

    #[test]
    fn plural_rules_per_language() {
        let m = "{n, plural, one {one} few {few} many {many} other {other}}";
        assert_eq!(fmt("ru", m, &[("n", 3.into())]), "few");
        assert_eq!(fmt("ru", m, &[("n", 5.into())]), "many");
        assert_eq!(fmt("pl", m, &[("n", 22.into())]), "few");
    }

    #[test]
    fn every_translation_parses_and_falls_back() {
        for (locale, _) in LOCALES {
            assert!(
                catalog().messages.contains_key(*locale),
                "{locale} is missing"
            );
        }
        assert_eq!(text("de", "components.Login.signin", &[]), "Anmelden");
        assert_eq!(text("xx", "components.Login.signin", &[]), "Sign In");
        assert_eq!(text("en", "no.such.message", &[]), "no.such.message");
    }
}
