//! Stands in for what Markdown can't express, such as `{{mention 1: @Anna}}`.
//! The JSON behind it stays with us. The user may move or remove it, but not
//! change it.

use std::fmt;
use std::ops::Range;

use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use super::inline::{gather, leaf};
use super::node::{attr_text, children, is_inline, kind};
use crate::clean::clean;

const QUOTE_WIDTH: usize = 32;
const NAME_WIDTH: usize = 80;

const KINDS: [&str; 22] = [
    "block",
    "card",
    "code",
    "columns",
    "date",
    "decisions",
    "emoji",
    "expand",
    "file",
    "files",
    "heading",
    "hint",
    "image",
    "list",
    "macro",
    "mention",
    "panel",
    "paragraph",
    "quote",
    "status",
    "table",
    "text",
];

/// What stands in the editor for a part of the story.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    kind: &'static str,
    number: usize,
    label: String,
}

impl fmt::Display for Placeholder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{{{{} {}", self.kind, self.number)?;
        if !self.label.is_empty() {
            write!(f, ": {}", self.label)?;
        }
        f.write_str("}}")
    }
}

/// The parts of a document that placeholders stand for. Each has the number of
/// its place, counted from 1.
#[derive(Clone, Debug, Default)]
pub(super) struct Shelf {
    held: Vec<(Placeholder, Value)>,
}

impl Shelf {
    pub fn put(&mut self, node: &Value) -> usize {
        let (kind, label) = describe(node);
        let place = self.held.len();
        let placeholder = Placeholder {
            kind,
            number: place + 1,
            label,
        };
        self.held.push((placeholder, node.clone()));
        place
    }

    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Takes back what was put last.
    pub fn shorten(&mut self, len: usize) {
        self.held.truncate(len);
    }

    pub fn placeholder(&self, place: usize) -> Option<&Placeholder> {
        self.held.get(place).map(|(placeholder, _)| placeholder)
    }

    pub fn json(&self, place: usize) -> Option<&Value> {
        self.held.get(place).map(|(_, json)| json)
    }

    /// The place of a placeholder, if it is one of ours to the letter.
    pub fn find(&self, text: &str) -> Option<usize> {
        let (_, rest) = text.split_once(' ')?;
        let digits = rest.split(|c: char| !c.is_ascii_digit()).next()?;
        let place = digits.parse::<usize>().ok()?.checked_sub(1)?;
        let ours = self.placeholder(place)?;
        (ours.to_string() == text).then_some(place)
    }
}

/// The first part of the text that looks like a placeholder, ours or not.
pub(super) fn first_lookalike(text: &str) -> Option<Range<usize>> {
    let mut starts = text.match_indices('{').map(|(start, _)| start);
    starts.find_map(|start| Some(start..start + lookalike_length(&text[start..])?))
}

pub(super) fn lookalike_length(text: &str) -> Option<usize> {
    let inner = text.strip_prefix("{{")?;
    let end = inner.find(['{', '}', '\n'])?;
    inner[end..].strip_prefix("}}")?;
    let (kind, rest) = inner[..end].split_once(' ')?;
    let label = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = label.len() < rest.len() && (label.is_empty() || label.starts_with(':'));
    (numbered && KINDS.contains(&kind)).then_some(end + 4)
}

/// The kind of a part, and a few words by which the user knows it.
fn describe(node: &Value) -> (&'static str, String) {
    if is_inline(node) && !kind(node).is_empty() {
        return describe_inline(node);
    }
    let kind = match kind(node) {
        "paragraph" => "paragraph",
        "heading" => "heading",
        "codeBlock" => "code",
        "blockquote" => "quote",
        "bulletList" | "orderedList" | "taskList" => "list",
        "decisionList" => "decisions",
        "table" => "table",
        "panel" => "panel",
        "expand" | "nestedExpand" => {
            let title = attr_text(node, "title").map(String::from);
            return ("expand", quote(&title.unwrap_or_else(|| gather(node))));
        }
        "layoutSection" => "columns",
        "extension" | "bodiedExtension" => "macro",
        "blockCard" | "embedCard" => return ("card", name(&leaf(node).unwrap_or_default())),
        "mediaSingle" => return ("image", quote(alt(node))),
        "mediaGroup" => return ("files", quote(alt(node))),
        _ => "block",
    };
    (kind, quote(&gather(node)))
}

fn describe_inline(node: &Value) -> (&'static str, String) {
    let shown = leaf(node).unwrap_or_default();
    match kind(node) {
        "mention" => ("mention", name(&shown)),
        "emoji" => ("emoji", name(&shown)),
        "date" => ("date", name(&shown)),
        "status" => ("status", name(attr_text(node, "text").unwrap_or(""))),
        "inlineCard" => ("card", name(&shown)),
        "placeholder" => ("hint", quote(&shown)),
        "inlineExtension" => ("macro", quote(attr_text(node, "text").unwrap_or(""))),
        "mediaInline" => ("file", quote(attr_text(node, "alt").unwrap_or(""))),
        _ => ("text", quote(&gather(node))),
    }
}

/// The description of the first picture or file.
fn alt(node: &Value) -> &str {
    let mut all = children(node).iter();
    all.find_map(|media| attr_text(media, "alt")).unwrap_or("")
}

fn name(text: &str) -> String {
    short(text, NAME_WIDTH)
}

fn quote(text: &str) -> String {
    let text = short(&text.replace('"', "'"), QUOTE_WIDTH);
    if text.is_empty() {
        return text;
    }
    format!("\"{text}\"")
}

fn short(text: &str, width: usize) -> String {
    // More than enough to see whether something is cut.
    let start: String = text.chars().take(width * 20).collect();
    let harmless = harmless(&clean(&start));
    let mut letters = harmless.graphemes(true);
    let kept: String = letters.by_ref().take(width).collect();
    if letters.next().is_none() {
        return kept;
    }
    // The cut can leave an underscore at the end.
    format!("{}…", self::harmless(&kept))
}

/// Without anything that means something in Markdown, so that the placeholder
/// stays in one piece wherever it is moved.
fn harmless(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let letter = |at: Option<usize>| {
        at.and_then(|at| chars.get(at))
            .is_some_and(|c| c.is_alphanumeric())
    };
    let kept: String = chars
        .iter()
        .enumerate()
        .map(|(at, c)| match c {
            '*' | '[' | ']' | '<' | '>' | '~' | '|' | '\\' | '`' | '{' | '}' | ';' => ' ',
            '_' if !letter(at.checked_sub(1)) || !letter(Some(at + 1)) => ' ',
            c => *c,
        })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}
