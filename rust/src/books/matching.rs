//! Whether two audiobooks are the same book, from their titles and authors, when
//! one copy has no ASIN (a library's own files, for example).

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Default)]
pub struct Matchable {
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub series: Vec<String>,
}

static DECORATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:an?|the)? ?(?:novel|novella|memoir|thriller|mystery|romance|unabridged|abridged|audiobook|unabridged edition|a novel of .*|.* novel|.* mystery|.* thriller)$").unwrap()
});
static SERIES_POSITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:.* )?(?:book|bk|volume|vol|part|no|number) (?:\d+(?:\.\d+)?|one|two|three|four|five|six|seven|eight|nine|ten|[ivx]+)$").unwrap()
});
static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[(\[]([^)\]]*)[)\]]").unwrap());
static SPLIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[:;]\s*|\s+[-–—]\s+|,\s+(?:book|bk|vol|volume|part)\b").unwrap()
});
static ROLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-–]\s+").unwrap());
static SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:jr|sr|ii|iii|iv|phd|md)$").unwrap());

fn normalize(value: &str) -> String {
    let without_accents: String = value
        .nfd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect();
    let lowered = without_accents
        .to_lowercase()
        .replace(['\'', '’', '`'], "")
        .replace('&', " and ");
    let mut out = String::new();
    let mut space = false;
    for c in lowered.chars() {
        if c.is_alphanumeric() {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        } else {
            space = true;
        }
    }
    out
}

fn without_article(value: &str) -> String {
    for article in ["the ", "an ", "a "] {
        if let Some(rest) = value.strip_prefix(article)
            && !rest.is_empty()
        {
            return rest.to_string();
        }
    }
    value.to_string()
}

fn is_decoration(part: &str, series: &[String]) -> bool {
    let text = normalize(part);
    text.is_empty()
        || DECORATION.is_match(&text)
        || SERIES_POSITION.is_match(&text)
        || series.iter().any(|name| {
            let name = without_article(&normalize(name));
            let text = without_article(&text);
            !name.is_empty() && (text == name || text == format!("{name} series"))
        })
}

pub fn title_keys(book: &Matchable) -> HashSet<String> {
    let mut keys = HashSet::new();
    let mut add = |parts: &[String]| {
        let key = without_article(&normalize(&parts.join(" ")));
        if !key.is_empty() {
            keys.insert(key);
        }
    };
    let title = BRACKETS
        .replace_all(&book.title, |c: &regex::Captures| {
            if is_decoration(&c[1], &book.series) {
                " ".to_string()
            } else {
                c[0].to_string()
            }
        })
        .into_owned();
    // The split keeps "book" etc. out of the separator, as a lookahead would
    let mut parts: Vec<String> = Vec::new();
    let mut last = 0;
    for m in SPLIT.find_iter(&title) {
        parts.push(title[last..m.start()].to_string());
        let sep = m.as_str();
        last = m.end();
        if sep.trim_start().starts_with(',') {
            // Put back the word the lookahead would not have taken
            let word_start = sep
                .rfind(|c: char| c.is_whitespace())
                .map(|i| m.start() + i + 1)
                .unwrap_or(m.end());
            last = word_start;
        }
    }
    parts.push(title[last..].to_string());
    let parts: Vec<String> = parts.into_iter().filter(|p| !p.trim().is_empty()).collect();
    let Some((first, rest)) = parts.split_first() else {
        return keys;
    };
    let mut meaningful = vec![first.clone()];
    meaningful.extend(
        rest.iter()
            .filter(|p| !is_decoration(p, &book.series))
            .cloned(),
    );
    add(&meaningful);
    if meaningful.len() > 1 && is_decoration(first, &book.series) {
        add(&meaningful[1..]);
    }
    if let Some(subtitle) = book.subtitle.as_deref().filter(|s| !s.is_empty())
        && !is_decoration(subtitle, &book.series)
    {
        let mut with = meaningful.clone();
        with.push(subtitle.to_string());
        add(&with);
    }
    keys
}

pub fn author_keys(authors: &[String]) -> HashSet<String> {
    let mut keys = HashSet::new();
    for author in authors {
        let mut split = ROLE.splitn(author, 2);
        let name = split.next().unwrap_or("");
        let role = split.next();
        if role.is_some() && authors.len() > 1 {
            continue;
        }
        let words: Vec<String> = normalize(name)
            .split(' ')
            .filter(|w| !w.is_empty() && !SUFFIX.is_match(w))
            .map(str::to_string)
            .collect();
        if let (Some(last), Some(first)) = (words.last(), words.first()) {
            keys.insert(format!("{last} {}", first.chars().next().unwrap_or(' ')));
        }
    }
    keys
}

pub fn is_same_book(a: &Matchable, b: &Matchable) -> bool {
    let authors = author_keys(&a.authors);
    let titles = title_keys(a);
    author_keys(&b.authors).iter().any(|k| authors.contains(k))
        && title_keys(b).iter().any(|k| titles.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(title: &str, authors: &[&str], subtitle: Option<&str>, series: &[&str]) -> Matchable {
        Matchable {
            title: title.into(),
            subtitle: subtitle.map(str::to_string),
            authors: authors.iter().map(|a| a.to_string()).collect(),
            series: series.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn matches_like_the_original() {
        let same = [
            (
                book("Project Hail Mary", &["Andy Weir"], None, &[]),
                book("Project Hail Mary", &["Andy Weir"], None, &[]),
            ),
            (
                book(
                    "The Hitchhiker’s Guide to the Galaxy",
                    &["Douglas Adams"],
                    None,
                    &[],
                ),
                book(
                    "hitchhiker's guide to the galaxy",
                    &["Douglas Adams"],
                    None,
                    &[],
                ),
            ),
            (
                book("The Hobbit", &["J. R. R. Tolkien"], None, &[]),
                book("The Hobbit", &["J.R.R. Tolkien"], None, &[]),
            ),
            (
                book(
                    "The Martian: A Novel (Unabridged)",
                    &["Andy Weir"],
                    None,
                    &[],
                ),
                book("The Martian", &["Andy Weir"], None, &[]),
            ),
            (
                book(
                    "Mistborn: The Final Empire",
                    &["Brandon Sanderson"],
                    None,
                    &["Mistborn"],
                ),
                book(
                    "The Final Empire",
                    &["Brandon Sanderson"],
                    Some("Mistborn, Book 1"),
                    &[],
                ),
            ),
            (
                book(
                    "Harry Potter and the Sorcerer's Stone, Book 1",
                    &["J.K. Rowling"],
                    None,
                    &[],
                ),
                book(
                    "Harry Potter and the Sorcerer's Stone",
                    &["J.K. Rowling"],
                    None,
                    &[],
                ),
            ),
            (
                book(
                    "Sapiens",
                    &["Yuval Noah Harari"],
                    Some("A Brief History of Humankind"),
                    &[],
                ),
                book(
                    "Sapiens: A Brief History of Humankind",
                    &["Yuval Noah Harari"],
                    None,
                    &[],
                ),
            ),
            (
                book("Les Misérables", &["Victor Hugo"], None, &[]),
                book("Les Miserables", &["Victor Hugo"], None, &[]),
            ),
            (
                book("Good Omens", &["Terry Pratchett", "Neil Gaiman"], None, &[]),
                book("Good Omens", &["Neil Gaiman"], None, &[]),
            ),
        ];
        for (a, b) in &same {
            assert!(is_same_book(a, b), "{} / {}", a.title, b.title);
            assert!(is_same_book(b, a), "{} / {}", b.title, a.title);
        }
        let different = [
            (
                book("Dune: House Atreides", &["Brian Herbert"], None, &["Dune"]),
                book(
                    "Dune: The Butlerian Jihad",
                    &["Brian Herbert"],
                    None,
                    &["Dune"],
                ),
            ),
            (
                book("Dune Messiah", &["Frank Herbert"], None, &["Dune"]),
                book("Dune", &["Frank Herbert"], None, &["Dune"]),
            ),
            (
                book("The Stand", &["Stephen King"], None, &[]),
                book("The Stand", &["Brandon Sanderson"], None, &[]),
            ),
            (
                book("The Sandman: Act II", &["Neil Gaiman"], None, &[]),
                book("The Sandman: Act III", &["Neil Gaiman"], None, &[]),
            ),
            (
                book("", &["Andy Weir"], None, &[]),
                book("", &["Andy Weir"], None, &[]),
            ),
            (
                book("Emma", &[""], None, &[]),
                book("Emma", &[""], None, &[]),
            ),
        ];
        for (a, b) in &different {
            assert!(!is_same_book(a, b), "{} / {}", a.title, b.title);
            assert!(!is_same_book(b, a), "{} / {}", b.title, a.title);
        }
    }
}
