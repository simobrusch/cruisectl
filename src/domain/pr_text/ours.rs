//! What stands in our own part of a description.

use super::Filling;
use super::code::span;
use super::confidential::without_tokens;
use super::quiet::quiet;

/// How many headings are named.
const MOST_NAMED: usize = 10;

#[derive(Clone, Copy)]
pub struct PartFacts<'a> {
    pub key: &'a str,
    /// The page of the story.
    pub address: Option<&'a str>,
    /// The program that wrote the change.
    pub agent: &'a str,
    pub model: Option<&'a str>,
    /// Who started it.
    pub user: &'a str,
    /// What became of the template. Only for the first text, since people can fill in the
    /// rest afterwards.
    pub template: Option<&'a Filling>,
    /// The text of [`summary`](super::summary).
    pub summary: &'a str,
    /// The text of [`accepted`](super::accepted).
    pub accepted: Option<&'a str>,
}

/// Our part without its marks. The same facts always give the same text, or a look couldn't
/// tell later whether it has arrived.
pub fn our_part(facts: &PartFacts<'_>) -> String {
    let blocks = [
        Some("---".into()),
        Some(format!("Story: {}", story(facts.key, facts.address))),
        Some(written_by(facts)),
        facts.template.and_then(about_template),
        facts.accepted.map(|text| text.trim().into()),
        Some(facts.summary.trim().into()),
    ];
    let blocks = blocks
        .into_iter()
        .flatten()
        .filter(|block: &String| !block.is_empty());
    let text = blocks.collect::<Vec<_>>().join("\n\n");
    quiet(&without_tokens(&text)) + "\n"
}

/// A link if nothing in it can end it early.
fn story(key: &str, address: Option<&str>) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    let key_is_plain = !key.is_empty() && key.chars().all(is_plain);
    match address.filter(|address| key_is_plain && is_harmless(address)) {
        Some(address) => format!("[{key}]({address})"),
        None => span(key),
    }
}

fn is_harmless(address: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || "-_.~/%?=&#:".contains(c);
    let rest = address.strip_prefix("https://");
    rest.is_some_and(|rest| !rest.is_empty() && rest.chars().all(is_part))
}

fn written_by(facts: &PartFacts<'_>) -> String {
    let named = |name: &str| (!name.trim().is_empty()).then(|| span(name));
    let agent = named(facts.agent);
    let agent = agent.unwrap_or_else(|| "an agent whose name nobody knows".into());
    let model = facts.model.and_then(named);
    let model = model.map_or(", which named no model".into(), |model| {
        format!(" with {model}")
    });
    let user = named(facts.user);
    let user = user.map_or("started".into(), |user| format!("started by {user}"));
    format!("Written by {agent}{model}, {user} in cruisectl.")
}

fn about_template(template: &Filling) -> Option<String> {
    const BOXES: &str = " The boxes are for a person to tick.";
    let (text, has_boxes) = match template {
        Filling::NoTemplate => return None,
        Filling::Several => (
            "This repository has several templates for pull requests, so somebody has to choose \
             one."
                .into(),
            false,
        ),
        Filling::Unread => (
            "cruisectl couldn't read the template of this repository for pull requests, so it \
             isn't filled in."
                .into(),
            false,
        ),
        Filling::TooLong => (
            "The template of this repository for pull requests is too long for cruisectl, so it \
             isn't filled in."
                .into(),
            false,
        ),
        Filling::Empty { has_boxes } => (
            "Nobody has filled in the template of this repository yet.".into(),
            *has_boxes,
        ),
        Filling::Filled { empty, has_boxes } => (filled(empty), *has_boxes),
    };
    Some(if has_boxes { text + BOXES } else { text })
}

fn filled(empty: &[String]) -> String {
    let more = empty.len().saturating_sub(MOST_NAMED);
    let named = empty.iter().take(MOST_NAMED).map(|name| span(name));
    let mut names: Vec<String> = named.collect();
    if more > 0 {
        names.push(format!("{more} more"));
    }
    let except = match names.split_last() {
        None => String::new(),
        Some((last, [])) => format!(", except for {last}"),
        Some((last, names)) => format!(", except for {} and {last}", names.join(", ")),
    };
    format!("The agent has filled in the template of this repository{except}.")
}

#[cfg(test)]
#[path = "ours_tests.rs"]
mod tests;
