//! The sections of a Markdown text, and which of them hold nothing.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;

use pulldown_cmark::{Event, Tag};
use serde::{Deserialize, Serialize};

use super::hints::{parser, plain};

/// A heading and what stands below it, up to the next heading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// From 1 to 6, as in Markdown.
    pub level: u8,
    pub title: String,
    /// Without hints.
    pub text: String,
}

/// The sections of a text. Headings in lists and quotes start none. Those
/// without a title belong to the section before.
pub(super) fn sections(text: &str) -> Vec<Section> {
    sections_from(text, |_| true)
}

fn sections_from(text: &str, is_wanted: impl Fn(&Heading) -> bool) -> Vec<Section> {
    let text = plain(text).text;
    let mut headings = headings(&text);
    headings.retain(|heading| !heading.title.trim().is_empty() && is_wanted(heading));
    let ends = headings.iter().skip(1).map(|next| next.range.start);
    let ends: Vec<_> = ends.chain([text.len()]).collect();
    let sections = headings
        .into_iter()
        .zip(ends)
        .map(|(heading, end)| Section {
            level: heading.level,
            title: heading.title.trim().to_string(),
            text: text[heading.range.end..end]
                .trim_start_matches('\n')
                .trim_end()
                .to_string(),
        });
    sections.collect()
}

struct Heading {
    level: u8,
    title: String,
    range: Range<usize>,
    /// Whether it is one only because of a `---` below it.
    above_line: bool,
}

fn headings(text: &str) -> Vec<Heading> {
    let mut headings: Vec<Heading> = Vec::new();
    let mut depth = 0;
    let mut in_heading = false;
    for (event, range) in parser(text).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if let (0, Tag::Heading { level, .. }) = (depth, tag) {
                    in_heading = true;
                    headings.push(Heading {
                        level: level as u8,
                        title: String::new(),
                        above_line: is_above_line(&text[range.clone()]),
                        range,
                    });
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                in_heading &= depth > 0;
            }
            Event::Text(part) | Event::Code(part) if in_heading => {
                if let Some(heading) = headings.last_mut() {
                    heading.title.push_str(&part);
                }
            }
            _ => {}
        }
    }
    headings
}

/// The titles of the template's sections that still hold nothing of their own.
/// One that the user removed isn't among them. A heading with others below it
/// isn't either, since those are named themselves.
pub(super) fn empty<'a>(template: &'a [Section], text: &str) -> Vec<&'a str> {
    let mut known: HashMap<&str, HashSet<&str>> = HashMap::new();
    for section in template {
        let lines = known.entry(&section.title).or_default();
        lines.extend(section.text.lines().map(bare));
    }
    // Who puts a line across the page below a text wants no heading.
    let written = sections_from(text, |heading| {
        !heading.above_line || known.contains_key(heading.title.trim())
    });
    // Two sections can have the same title, so they are paired in order.
    let mut places: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (at, section) in written.iter().enumerate() {
        places.entry(&section.title).or_default().push_back(at);
    }
    let mut empty = Vec::new();
    for section in template {
        let place = places.get_mut(section.title.as_str());
        let Some(at) = place.and_then(VecDeque::pop_front) else {
            continue;
        };
        let has_others = |next: &Section| next.level > written[at].level;
        if !written.get(at + 1).is_some_and(has_others)
            && adds_nothing(&known[section.title.as_str()], &written[at].text)
        {
            empty.push(section.title.as_str());
        }
    }
    empty
}

/// The titles of the template's sections that the text doesn't have.
pub(super) fn missing<'a>(template: &'a [Section], text: &str) -> Vec<&'a str> {
    let mut written: Vec<String> = sections(text).into_iter().map(|one| one.title).collect();
    let titles = template.iter().map(|section| section.title.as_str());
    let is_missing = |title: &&str| match written.iter().position(|one| one == title) {
        Some(at) => {
            written.remove(at);
            false
        }
        None => true,
    };
    titles.filter(is_missing).collect()
}

fn is_above_line(heading: &str) -> bool {
    let last = heading.trim_end().rsplit('\n').next().unwrap_or_default();
    last.contains('-') && last.chars().all(|c| c == '-' || c.is_whitespace())
}

fn adds_nothing(known: &HashSet<&str>, text: &str) -> bool {
    let mut lines = text.lines().map(bare);
    lines.all(|line| line.is_empty() || known.contains(line))
}

/// What a line says without the marks of lists, checkboxes and quotes. A line
/// across the page and the marks of an empty heading say nothing. A number says
/// something, as it may be the answer.
fn bare(line: &str) -> &str {
    let mut line = line.trim();
    while let Some(rest) = without_mark(line) {
        line = rest.trim_start();
    }
    let is_rule = |mark: char| line.len() >= 3 && line.chars().all(|c| c == mark);
    let is_heading = !line.is_empty() && line.chars().all(|c| c == '#');
    if is_heading || ['-', '*', '_'].into_iter().any(is_rule) {
        return "";
    }
    line
}

fn without_mark(line: &str) -> Option<&str> {
    if let Some(rest) = line.strip_prefix('>') {
        return Some(rest);
    }
    let after_number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if after_number.len() < line.len() {
        let rest = after_number.strip_prefix(['.', ')'])?;
        return rest.starts_with([' ', '\t']).then_some(rest);
    }
    let marks = ["-", "*", "+", "[ ]", "[x]", "[X]"];
    let rest = marks.iter().find_map(|mark| line.strip_prefix(mark));
    rest.filter(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
}

#[cfg(test)]
#[path = "sections_tests.rs"]
mod tests;
