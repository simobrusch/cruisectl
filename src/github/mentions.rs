//! Finds story keys in the texts of a pull request.

use std::collections::HashSet;

use crate::domain::StoryKey;

#[cfg(test)]
mod tests;

/// The longest number that is still taken for a story.
const MAX_DIGITS: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    pub key: StoryKey,
    pub place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Branch,
    Title,
    Body,
}

/// Everything that looks like a key, once per place and in capitals. `UTF-8`
/// looks like one too: only the caller knows which projects exist.
pub fn mentions(branch: &str, title: &str, body: &str) -> Vec<Mention> {
    [
        (Place::Branch, branch),
        (Place::Title, title),
        (Place::Body, body),
    ]
    .into_iter()
    .flat_map(|(place, text)| {
        let keys = keys(text).into_iter();
        keys.map(move |key| Mention { key, place })
    })
    .collect()
}

fn keys(text: &str) -> Vec<StoryKey> {
    let mut seen = HashSet::new();
    text.match_indices('-')
        .filter_map(|(dash, _)| Some((project(&text[..dash])?, number(&text[dash + 1..])?)))
        .map(|(project, number)| format!("{}-{number}", project.to_ascii_uppercase()))
        .filter(|key| seen.insert(key.clone()))
        .map(StoryKey)
        .collect()
}

/// The name of a project at the end of the text: a letter, then at least one
/// more letter or digit. `_` ends a name, since Jira Cloud allows none in it.
fn project(text: &str) -> Option<&str> {
    let before = text.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
    let name = &text[before.len()..];
    let is_whole = !before.ends_with(char::is_alphanumeric);
    let is_name = name.len() > 1 && name.starts_with(|c: char| c.is_ascii_alphabetic());
    (is_whole && is_name).then_some(name)
}

/// The number of a story at the start of the text.
fn number(text: &str) -> Option<&str> {
    let after = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = &text[..text.len() - after.len()];
    let is_whole = !after.starts_with(char::is_alphanumeric);
    let is_number = (1..=MAX_DIGITS).contains(&digits.len()) && !digits.starts_with('0');
    (is_whole && is_number).then_some(digits)
}
