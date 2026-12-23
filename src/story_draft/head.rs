//! The small head that a template file may start with:
//!
//! ```text
//! ---
//! title: "[Billing] "
//! labels: api, web
//! epic: PAY-7
//! ---
//! ```
//!
//! It looks like YAML but knows only these three keys, one line each.

use super::hints::TextProblem;
use crate::domain::StoryKey;

const MARK: &str = "---";
const UNKNOWN_MESSAGE: &str = "No key up to the next --- is known, so all of it is part of the \
                               text. Use title, labels or epic.";
const KEYS: [&str; 3] = ["title", "labels", "epic"];

fn mistake(line: usize, message: impl Into<String>) -> TextProblem {
    TextProblem {
        line,
        message: message.into(),
        serious: false,
        must_change: false,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Head<'a> {
    pub title: String,
    pub labels: Vec<String>,
    pub epic: Option<StoryKey>,
    /// What follows the head.
    pub text: &'a str,
    /// Where `text` starts.
    pub first_line: usize,
    pub mistakes: Vec<TextProblem>,
}

/// Splits the head from the text. A mistake costs only its own line. If nothing
/// closes the head or no line has one of the keys, all of it is text, since `---`
/// can be just a line across the page. Keys count in any case.
pub(super) fn split(text: &str) -> Head<'_> {
    let is_mark = |line: &str| line.trim_end() == MARK;
    let whole = Head {
        text,
        first_line: 1,
        ..Head::default()
    };
    let mut lines = text.split_inclusive('\n');
    if !lines.next().is_some_and(is_mark) {
        return whole;
    }
    let count = lines.clone().position(is_mark);
    // Without an end, the first empty line ends what may be the head.
    let is_inside = |line: &&str| count.is_some() || !line.trim().is_empty();
    let inside = lines
        .take_while(is_inside)
        .take(count.unwrap_or(usize::MAX));
    let is_known = |line: &str| {
        let key = line.split_once(':').map(|(key, _)| key);
        key.is_some_and(|key| KEYS.contains(&&*key.trim().to_lowercase()))
    };
    if !inside.clone().any(is_known) {
        let first = count.and_then(|_| first_of_unknown_keys(inside));
        let mistakes = first.map(|line| mistake(line, UNKNOWN_MESSAGE));
        return Head {
            mistakes: mistakes.into_iter().collect(),
            ..whole
        };
    }
    let Some(count) = count else {
        let message = "The head that starts here needs another line with --- at its end.";
        return Head {
            mistakes: vec![mistake(1, message)],
            ..whole
        };
    };
    let first_line = count + 3;
    let length: usize = text
        .split_inclusive('\n')
        .take(count + 2)
        .map(str::len)
        .sum();
    let mut head = Head {
        text: &text[length..],
        first_line,
        ..Head::default()
    };
    let mut seen = Vec::new();
    for (at, line) in text.lines().enumerate().skip(1).take(count) {
        if let Err(message) = head.read(line.trim(), &mut seen) {
            head.mistakes.push(mistake(at + 1, message));
        }
    }
    head
}

/// The line of the first key if all lines are like `key: value`, so that this was
/// meant as a head.
fn first_of_unknown_keys<'t>(lines: impl Iterator<Item = &'t str>) -> Option<usize> {
    let mut first = None;
    for (at, line) in lines.enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once(':')?;
        let is_word = !key.is_empty() && !key.contains(char::is_whitespace);
        if !is_word || !(value.is_empty() || value.starts_with(char::is_whitespace)) {
            return None;
        }
        // The first line is the mark, and lines count from 1.
        first = first.or(Some(at + 2));
    }
    first
}

impl Head<'_> {
    fn read(&mut self, line: &str, seen: &mut Vec<String>) -> Result<(), String> {
        if line.is_empty() || line.starts_with('#') {
            return Ok(());
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err("Write \"key: value\", such as \"labels: api, web\".".into());
        };
        let (key, value) = (key.trim(), value.trim());
        let known = key.to_lowercase();
        if seen.contains(&known) {
            return Err(format!("\"{key}\" is there twice. The first one counts."));
        }
        match &*known {
            "title" => self.title = unquoted(value).into(),
            "labels" => {
                let (labels, wrong) = labels(value);
                self.labels = labels;
                seen.push(known);
                return wrong.map_or(Ok(()), Err);
            }
            "epic" => self.epic = epic(unquoted(value))?,
            _ => {
                return Err(format!(
                    "\"{key}\" is not known here. Use title, labels or epic."
                ));
            }
        }
        seen.push(known);
        Ok(())
    }
}

/// The labels, and what is wrong with the first one that isn't among them.
fn labels(value: &str) -> (Vec<String>, Option<String>) {
    let list = value.strip_prefix('[').and_then(|v| v.strip_suffix(']'));
    let labels = list
        .unwrap_or(value)
        .split(',')
        .map(str::trim)
        .map(unquoted);
    let labels = labels.filter(|label| !label.is_empty());
    let (good, bad): (Vec<_>, Vec<_>) =
        labels.partition(|label| !label.contains(char::is_whitespace));
    let message =
        |label: &&str| format!("The label \"{label}\" has a space, which Jira doesn't allow.");
    (
        good.into_iter().map(str::to_string).collect(),
        bad.first().map(message),
    )
}

/// `None` if nothing is filled in.
fn epic(key: &str) -> Result<Option<StoryKey>, String> {
    if key.is_empty() {
        return Ok(None);
    }
    let is_key = key.split_once('-').is_some_and(|(project, number)| {
        let mut letters = project.chars();
        letters.next().is_some_and(|c| c.is_ascii_alphabetic())
            && letters.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
    });
    if is_key {
        Ok(Some(StoryKey(key.to_string())))
    } else {
        Err(format!(
            "\"{key}\" is not the key of an epic, such as PAY-7."
        ))
    }
}

fn unquoted(value: &str) -> &str {
    let inside = |quote: char| value.strip_prefix(quote)?.strip_suffix(quote);
    inside('"').or_else(|| inside('\'')).unwrap_or(value)
}

#[cfg(test)]
#[path = "head_tests.rs"]
mod tests;
