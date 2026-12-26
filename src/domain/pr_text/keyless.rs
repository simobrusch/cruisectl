//! Titles without the key of their story, and without the signs that stood around it.

const KEY: &str = "{key}";
const TITLE: &str = "{title}";
const OPENING: [char; 4] = ['(', '[', '<', '{'];
const CLOSING: [char; 4] = [')', ']', '>', '}'];
const QUOTES: [char; 3] = ['"', '\'', '`'];

/// The setting for titles without the key. `None` if nobody can tell what is left of it, such
/// as of `{title} (see {key})`.
pub(super) fn pattern_without_key(pattern: &str) -> Option<String> {
    let mut rest = pattern.to_string();
    while let Some(place) = Place::find(&rest, KEY) {
        let has_open_end = place.start.ends_with(['(', '[', '<'])
            || place.end.starts_with([')', ']', '>'])
            || place.start.ends_with(QUOTES)
            || place.end.starts_with(QUOTES);
        if has_open_end {
            return None;
        }
        let between = if place.start.is_empty() || place.end.is_empty() {
            ""
        } else {
            one_of(place.left, place.right)?
        };
        rest = format!("{}{between}{}", place.start, place.end);
    }
    Some(if rest.contains(TITLE) {
        rest
    } else {
        format!("{rest} {TITLE}")
    })
}

/// Which of two separators stays if nothing is between them any more.
fn one_of<'a>(left: &'a str, right: &'a str) -> Option<&'a str> {
    let is_type_end = |sign: &str| sign.trim() == ":";
    match (left.trim(), right.trim()) {
        ("", "") => Some(if left.is_empty() { right } else { left }),
        ("", _) => Some(right),
        (_, "") => Some(left),
        (one, other) if one == other => Some(left),
        _ if is_type_end(right) => Some(right),
        _ if is_type_end(left) => Some(left),
        _ => None,
    }
}

/// A title that somebody wrote, without the key. Inside of a sentence, other words stand for
/// it.
pub(super) fn title_without_key(title: &str, key: &str) -> String {
    let mut text = title.to_string();
    while let Some(place) = Place::find(&text, key) {
        let Place {
            start,
            left,
            right,
            end,
            is_in_brackets,
        } = place;
        let is_first = start.is_empty() || left.trim() == ":";
        let is_alone = !right.is_empty() || end.is_empty();
        text = if start.is_empty() && (is_in_brackets || is_alone) {
            end.into()
        } else if is_in_brackets {
            format!("{start}{}{right}{end}", left.trim_end())
        } else if is_first && is_alone {
            format!("{start}{left}{end}")
        } else if end.is_empty() && !left.trim().is_empty() {
            start.into()
        } else {
            format!("{start}{left}the story{right}{end}")
        };
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where a key is, and what is around it.
struct Place<'a> {
    start: &'a str,
    /// What separates the key from the words before and after it.
    left: &'a str,
    right: &'a str,
    end: &'a str,
    /// They have nothing else in them, and go with the key.
    is_in_brackets: bool,
}

impl<'a> Place<'a> {
    fn find(text: &'a str, key: &str) -> Option<Self> {
        let at = find(text, key)?;
        let (mut before, mut after) = (&text[..at], &text[at + key.len()..]);
        let mut pairs = OPENING.into_iter().zip(CLOSING);
        let inside = pairs.find_map(|(opening, closing)| {
            Some((before.strip_suffix(opening)?, after.strip_prefix(closing)?))
        });
        if let Some(outside) = inside {
            (before, after) = outside;
        }
        let separates = |c: char| {
            let is_around = [&OPENING[..], &CLOSING, &QUOTES].concat().contains(&c);
            !c.is_alphanumeric() && !is_around
        };
        let start = before.trim_end_matches(separates);
        let end = after.trim_start_matches(separates);
        Some(Self {
            start,
            left: &before[start.len()..],
            right: &after[..after.len() - end.len()],
            end,
            is_in_brackets: inside.is_some(),
        })
    }
}

/// Not a part of a longer key, such as `PAY-1` in `PAY-12`.
fn find(text: &str, key: &str) -> Option<usize> {
    if key.is_empty() {
        return None;
    }
    let small = text.to_ascii_lowercase();
    let key = key.to_ascii_lowercase();
    let is_part = |c: char| c.is_ascii_alphanumeric();
    let mut found = small.match_indices(&key);
    let found = found.find(|(at, key)| {
        let goes_on = key.ends_with(is_part) && small[at + key.len()..].starts_with(is_part);
        let has_begun = key.starts_with(is_part) && small[..*at].ends_with(is_part);
        !(goes_on || has_begun)
    });
    found.map(|(at, _)| at)
}
