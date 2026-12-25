//! The title of a pull request.
//!
//! Colleagues read it in their lists, and a squash merge makes it the message of a commit on
//! the main branch. Repositories often check how it is written, but GitHub tells nobody the
//! rules. So the setting of the user decides, or else what the last titles look like.

use super::confidential::without_secrets;
use super::quiet::{calls_nobody, quiet};
use crate::clean::clean;

/// GitHub takes no longer one.
const MOST: usize = 256;
/// The usual limit of tools that check Conventional Commits.
const MOST_CONVENTIONAL: usize = 100;
/// How many of the newest titles count, and how many of them make a habit.
const NEWEST: usize = 10;
const HABIT: usize = 8;
const BY_TYPE: &str = "{type}: {title}";
const BY_KEY: &str = "{key} {title}";
const TYPES: [&str; 11] = [
    "feat", "fix", "chore", "docs", "refactor", "test", "ci", "build", "perf", "style", "revert",
];
/// Words in the names of work types, with the type that they mean. Everything else is
/// something new.
const KINDS: [(&str, &str); 8] = [
    ("bug", "fix"),
    ("bugfix", "fix"),
    ("defect", "fix"),
    ("fehler", "fix"),
    ("hotfix", "fix"),
    ("incident", "fix"),
    ("documentation", "docs"),
    ("docs", "docs"),
];

/// What a title says about a story.
#[derive(Clone, Copy)]
pub struct TitleStory<'a> {
    pub key: &'a str,
    pub title: &'a str,
    /// The name of the work type, such as "Bug".
    pub kind: &'a str,
}

/// `pattern` is the setting, with the parts `{type}`, `{key}` and `{title}`. `habit` has the
/// titles of the pull requests that were merged last, the newest first.
pub fn title(story: TitleStory<'_>, pattern: Option<&str>, habit: &[String]) -> String {
    let newest: Vec<Conventional<'_>> = habit
        .iter()
        .take(NEWEST)
        .filter_map(|title| Conventional::read(title))
        .collect();
    let usual = if newest.len() >= HABIT {
        BY_TYPE
    } else {
        BY_KEY
    };
    let pattern = pattern.unwrap_or(usual);

    let key = one_line(story.key);
    let whole = one_line(&without_secrets(story.title));
    let is_nameless = whole.is_empty();
    let whole = if is_nameless && !pattern.contains("{key}") {
        key.clone()
    } else {
        whole
    };
    let own = Conventional::read(&whole);
    let (kind, subject) = match &own {
        Some(own) if pattern.contains("{type}") => (own.start.to_ascii_lowercase(), own.subject),
        _ => (type_of(story.kind).into(), whole.as_str()),
    };
    let mut parts = Parts {
        pattern,
        kind: &kind,
        key: &key,
        title: subject.into(),
    };
    let first = parts.together();
    let conventional = Conventional::read(&first);
    let is_conventional = conventional.is_some();
    if let Some(conventional) = conventional {
        // The key of the story can stand before it.
        let is_first = conventional.subject.starts_with(subject);
        if is_first && !starts_large(&newest) && !is_nameless {
            parts.title = with_small_start(&parts.title);
        }
        let without_end = parts.title.trim_end_matches('.');
        if !without_end.is_empty() {
            parts.title = without_end.into();
        }
    }
    parts.fit(if is_conventional {
        MOST_CONVENTIONAL
    } else {
        MOST
    })
}

/// The parts of a Conventional Commit such as `fix(api)!: round totals`.
struct Conventional<'a> {
    /// All that comes before the colon.
    start: &'a str,
    subject: &'a str,
}

impl<'a> Conventional<'a> {
    fn read(title: &'a str) -> Option<Self> {
        let (start, subject) = title.split_once(": ")?;
        let kind = start.strip_suffix('!').unwrap_or(start);
        let kind = match kind.split_once('(') {
            Some((kind, scope)) => {
                let scope = scope.strip_suffix(')')?;
                (!scope.is_empty() && !scope.contains(['(', ')'])).then_some(kind)?
            }
            None => kind,
        };
        let is_known = TYPES.iter().any(|known| known.eq_ignore_ascii_case(kind));
        let subject = subject.trim();
        (is_known && !subject.is_empty()).then_some(Self { start, subject })
    }
}

/// Whether most of these begin with a capital letter.
fn starts_large(titles: &[Conventional<'_>]) -> bool {
    let with = |is_so: fn(char) -> bool| {
        let titles = titles
            .iter()
            .filter(|title| title.subject.starts_with(is_so));
        titles.count()
    };
    with(char::is_uppercase) > with(char::is_lowercase)
}

/// Such as `api returns 500` for "API returns 500", since a check may want a small letter,
/// and `aPI` would be no word.
fn with_small_start(text: &str) -> String {
    if !text.starts_with(char::is_uppercase) {
        return text.into();
    }
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    let (word, rest) = text.split_at(end);
    word.to_lowercase() + rest
}

fn type_of(kind: &str) -> &'static str {
    let kind = kind.to_lowercase();
    let mut words = kind.split(|c: char| !c.is_alphanumeric());
    let found = words.find_map(|word| KINDS.iter().find(|(name, _)| *name == word));
    found.map_or("feat", |(_, kind)| kind)
}

fn one_line(text: &str) -> String {
    let text = clean(text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Parts<'a> {
    pattern: &'a str,
    kind: &'a str,
    key: &'a str,
    title: String,
}

impl Parts<'_> {
    fn written(&self) -> String {
        // The setting can put a closing word before a number of the story.
        quiet(&calls_nobody(&self.together(), |_| true))
    }

    /// All at once, since a title can have the name of a part in it.
    fn together(&self) -> String {
        let parts = [
            ("{type}", self.kind),
            ("{key}", self.key),
            ("{title}", self.title.as_str()),
        ];
        let mut text = String::new();
        let mut rest = self.pattern;
        while let Some(at) = rest.find('{') {
            text += &rest[..at];
            rest = &rest[at..];
            let part = parts.iter().find(|(name, _)| rest.starts_with(name));
            let (written, size) = part.map_or(("{", 1), |(name, value)| (*value, name.len()));
            text += written;
            rest = &rest[size..];
        }
        one_line(&(text + rest))
    }

    /// Takes words off the title of the story until all of it fits.
    fn fit(mut self, most: usize) -> String {
        let is_fine = |text: &str| text.chars().count() <= most;
        let whole = self.title.clone();
        let ends: Vec<usize> = whole.char_indices().map(|(at, _)| at).take(most).collect();
        let mut text = self.written();
        for end in ends.into_iter().rev() {
            if is_fine(&text) {
                return text;
            }
            self.title = format!("{}…", cut(&whole, end));
            text = self.written();
        }
        // The pattern alone is too long.
        text.chars().take(most).collect()
    }
}

/// The text up to there, but no half word if there are others.
fn cut(text: &str, end: usize) -> &str {
    let start = &text[..end];
    let is_whole = text[end..].starts_with(char::is_whitespace);
    let start = match start.rfind(char::is_whitespace) {
        Some(space) if !is_whole => &start[..space],
        _ => start,
    };
    start.trim_end()
}

#[cfg(test)]
#[path = "title_tests.rs"]
mod tests;
