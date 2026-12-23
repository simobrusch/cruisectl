//! Backslashes in front of what would mean something in Markdown.

use super::definitions::is_label;
use super::placeholder::lookalike_length;

/// Where a text stands.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    /// At the start of a line, where a list or a heading could begin.
    pub line_start: bool,
    pub in_link: bool,
    pub in_cell: bool,
}

/// With `all`, each sign that ever has a meaning gets a backslash. Without,
/// only what usually needs one, so that the text stays easy to read.
pub(super) fn escape(text: &str, spot: Spot, all: bool) -> String {
    let start = if spot.line_start {
        block_sign(text)
    } else {
        None
    };
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    for (at, c) in text.char_indices() {
        let rest = &text[at..];
        let needed = if all {
            "\\`*_{}[]()<>#+-.!|~&=".contains(c)
        } else {
            start == Some(at) || is_sign(c, before, rest, spot)
        };
        if needed {
            out.push('\\');
        }
        out.push(c);
        before = Some(c);
    }
    out
}

fn is_sign(c: char, before: Option<char>, rest: &str, spot: Spot) -> bool {
    let after = rest.chars().nth(1);
    let both = |test: fn(char) -> bool| before.is_some_and(test) && after.is_some_and(test);
    match c {
        '`' => true,
        '\\' => after.is_none_or(|c| c.is_ascii_punctuation()),
        '*' => !both(char::is_whitespace),
        '_' => !both(char::is_whitespace) && !both(char::is_alphanumeric),
        '~' => before == Some('~') || after == Some('~'),
        '[' | ']' => spot.in_link,
        '<' => after.is_some_and(|c| c.is_ascii_alphabetic() || "/!?".contains(c)),
        '&' => is_entity(rest),
        '|' => spot.in_cell,
        '{' => lookalike_length(rest).is_some(),
        _ => false,
    }
}

/// Whether `&amp;` or the like starts here.
pub(super) fn is_entity(text: &str) -> bool {
    let name = text[1..].trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '#');
    name.len() + 1 < text.len() && name.starts_with(';')
}

/// The sign that would make the line a heading, a list, a quote, a rule or a
/// definition.
fn block_sign(text: &str) -> Option<usize> {
    let ends = |rest: &str| rest.is_empty() || rest.starts_with(' ');
    let first = text.chars().next()?;
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let is_block = match first {
        '>' => true,
        '#' => ends(text.trim_start_matches('#')),
        '-' | '+' | '=' if ends(&text[1..]) => true,
        '-' | '=' => text.trim_end().chars().all(|c| c == first || c == ' '),
        '[' => {
            is_label(text)
                || ["[ ]", "[x]", "[X]"]
                    .iter()
                    .any(|task| text.starts_with(task))
        }
        _ => false,
    };
    if is_block {
        return Some(0);
    }
    let sign = &text[digits..];
    let numbered = (1..10).contains(&digits) && sign.starts_with(['.', ')']) && ends(&sign[1..]);
    numbered.then_some(digits)
}
