//! Lets the user edit a description of Jira as Markdown, without damage to what
//! Markdown can't express.

use std::collections::HashSet;
use std::ops::Range;

use serde_json::{Map, Value, json};
use thiserror::Error;

use super::build::with;
use super::ids::Ids;
use super::markdown::{Page, parse, tidy};
use super::matching::Matches;
use super::node::kind;
use super::outline::{Outline, Task};
use super::placeholder::{Placeholder, Shelf};
use super::problem::EditProblem;
use super::render::{render, trimmed};
use super::tree::{Block, Inline};
use super::write::Writer;

/// More than any parser lets through.
const MAX_DEPTH: usize = 128;

/// Why a description can't be edited here.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum NotEditable {
    #[error("This text isn't in the format that Jira uses for descriptions.")]
    NoDocument,
    #[error("This text is nested too deeply to be edited here.")]
    TooDeep,
    #[error("This text would not come back from the editor as it is now.")]
    Changes,
}

/// A description that is open in an editor.
#[derive(Clone, Debug)]
pub struct Editable {
    text: String,
    /// The document without its content.
    frame: Map<String, Value>,
    blocks: Vec<Original>,
    shelf: Shelf,
}

/// A block of the document at the top.
#[derive(Clone, Debug)]
struct Original {
    text: String,
    json: Value,
    tasks: Vec<Task>,
    /// Whether the user sees a table and not its placeholder.
    is_table: bool,
}

/// A block after the edit, with `None` for a blank line that stands for an
/// empty paragraph.
struct Edited<'a> {
    text: &'a str,
    /// Where it stands in the whole text.
    range: Range<usize>,
    block: Option<&'a Block>,
}

/// Prepares a document for the editor. A story without a description has no
/// document; its first one comes from [`super::from_markdown`].
pub fn open(document: &Value) -> Result<Editable, NotEditable> {
    if is_too_deep(document) {
        return Err(NotEditable::TooDeep);
    }
    let fields = document.as_object().filter(|_| kind(document) == "doc");
    let mut frame = fields.cloned().ok_or(NotEditable::NoDocument)?;
    let Some(Value::Array(nodes)) = frame.remove("content") else {
        return Err(NotEditable::NoDocument);
    };
    let mut outline = Outline::default();
    let mut tasks = Vec::new();
    let mut trees = Vec::new();
    for node in &nodes {
        trees.push(outline.block(node));
        tasks.push(outline.tasks.clone());
    }
    let texts = render(&trees, &outline.shelf);
    let is_table = trees.iter().map(|tree| matches!(tree, Block::Table(_)));
    let blocks = texts.into_iter().zip(nodes).zip(tasks).zip(is_table);
    let blocks: Vec<_> = blocks
        .map(|(((text, json), tasks), is_table)| Original {
            text,
            json,
            tasks,
            is_table,
        })
        .collect();
    let story = Editable {
        text: joined(&blocks),
        frame,
        blocks,
        shelf: outline.shelf,
    };
    match story.close(&story.text) {
        Ok(same) if same == *document => Ok(story),
        _ => Err(NotEditable::Changes),
    }
}

impl Editable {
    /// What the user edits.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The document after the edit.
    pub fn close(&self, edited: &str) -> Result<Value, EditProblem> {
        self.close_without(edited, &[])
    }

    /// The same, when the user has confirmed that these placeholders may go.
    pub fn close_without(
        &self,
        edited: &str,
        dropped: &[Placeholder],
    ) -> Result<Value, EditProblem> {
        let page = parse(&tidy(edited), Some(&self.shelf));
        let edited = with_blanks(&page);
        let matches = self.matches(&edited);
        let problem = EditProblem {
            flat_tables: flat_tables(&page, &edited, &matches),
            ..self.problem(&page, dropped)
        };
        if problem != EditProblem::default() {
            return Err(problem);
        }
        let mut document = self.frame.clone();
        document.insert(
            "content".into(),
            Value::Array(self.content(&page, &edited, &matches)),
        );
        Ok(Value::Object(document))
    }

    fn problem(&self, page: &Page, dropped: &[Placeholder]) -> EditProblem {
        let mut seen = HashSet::new();
        let mut doubled = Vec::new();
        for (_, block) in &page.tops {
            each_held(block, &mut |place| {
                if !seen.insert(place) && !doubled.contains(&place) {
                    doubled.push(place);
                }
            });
        }
        let missing = (0..self.shelf.len()).filter(|place| !seen.contains(place));
        let missing = missing.filter_map(|place| self.shelf.placeholder(place));
        EditProblem {
            missing: missing
                .filter(|gone| !dropped.contains(gone))
                .cloned()
                .collect(),
            unknown: page.unknown.clone(),
            doubled: doubled
                .into_iter()
                .filter_map(|place| self.shelf.placeholder(place).cloned())
                .collect(),
            wide_rows: page.wide_rows.clone(),
            flat_tables: Vec::new(),
        }
    }

    fn matches(&self, edited: &[Edited<'_>]) -> Matches {
        let old: Vec<&str> = self
            .blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect();
        let new: Vec<&str> = edited.iter().map(|block| block.text).collect();
        Matches::new(&old, &new)
    }

    /// Untouched blocks give back their JSON, by the rule of [`Matches::new`].
    /// The others are written anew.
    fn content(&self, page: &Page, edited: &[Edited<'_>], matches: &Matches) -> Vec<Value> {
        let blank = page.text.is_empty() || page.text == "\n";
        if blank && self.blocks.iter().all(|block| block.text.is_empty()) && self.blocks.len() < 2 {
            // An editor may write an empty text with a line end or without.
            return self.blocks.iter().map(|block| block.json.clone()).collect();
        }
        let is_table = |at: usize| matches!(edited[at].block, Some(Block::Table(_)));
        let tables = matches.edited(|at| self.blocks[at].is_table, is_table);
        let mut writer = Writer {
            shelf: &self.shelf,
            ids: self.ids(matches, edited),
            in_quote: false,
        };
        let mut content = Vec::new();
        for (at, edited) in edited.iter().enumerate() {
            match (matches.same[at], edited.block) {
                (Some(old), _) => content.push(self.blocks[old].json.clone()),
                (None, Some(block)) => {
                    let old = tables[at].map(|old| &self.blocks[old].json);
                    content.extend(with_layout(writer.top(block), old));
                }
                (None, None) => content.push(json!({"type": "paragraph"})),
            }
        }
        content
    }

    fn ids(&self, matches: &Matches, edited: &[Edited<'_>]) -> Ids {
        let old = self.blocks.iter().enumerate();
        let old = old.filter(|(at, _)| matches.is_left(*at));
        let old: Vec<Task> = old.flat_map(|(_, block)| block.tasks.clone()).collect();
        let new = edited.iter().zip(&matches.same);
        let new = new.filter(|(_, same)| same.is_none());
        let new: Vec<&Block> = new.filter_map(|(edited, _)| edited.block).collect();
        Ids::new(&old, &new)
    }
}

/// An edited table keeps its attributes, such as the layout. The schema allows
/// no `null` there.
fn with_layout(nodes: Vec<Value>, old: Option<&Value>) -> Vec<Value> {
    let attrs = old.and_then(|old| old.get("attrs")?.as_object());
    let attrs = attrs.into_iter().flatten().filter(|(_, v)| !v.is_null());
    let attrs: Map<_, _> = attrs.map(|(k, v)| (k.clone(), v.clone())).collect();
    if attrs.is_empty() {
        return nodes;
    }
    let keep = |node: Value| match kind(&node) {
        "table" => with(node, "attrs", Value::Object(attrs.clone())),
        _ => node,
    };
    // What was lifted out of the table stands behind it.
    let mut nodes = nodes.into_iter();
    let table = nodes.next().map(keep);
    table.into_iter().chain(nodes).collect()
}

/// The lines of the tables that would be saved as plain text. An untouched
/// block stays what it is.
fn flat_tables(page: &Page, edited: &[Edited<'_>], matches: &Matches) -> Vec<usize> {
    let new = edited.iter().zip(&matches.same);
    let new = new.filter(|(_, same)| same.is_none());
    let new: Vec<_> = new.map(|(edited, _)| &edited.range).collect();
    let is_new = |start: &&usize| new.iter().any(|range| range.contains(*start));
    let line = |start: &usize| page.text[..*start].matches('\n').count() + 1;
    page.flat_tables.iter().filter(is_new).map(line).collect()
}

/// The blocks with a blank line between them. Each further blank line is an
/// empty paragraph, as Jira has them.
fn joined(blocks: &[Original]) -> String {
    let mut text = String::new();
    let mut first = true;
    for block in blocks {
        if !block.text.is_empty() {
            text.push_str(if first { "" } else { "\n" });
            first = false;
        }
        text.push_str(&block.text);
        text.push('\n');
    }
    text
}

/// The blocks of the edited text and the blank lines beyond the one that
/// Markdown needs between two.
fn with_blanks(page: &Page) -> Vec<Edited<'_>> {
    let blank = || Edited {
        text: "",
        range: 0..0,
        block: None,
    };
    let mut out = Vec::new();
    let mut end = 0;
    let line_ends = |range: Range<usize>| page.text[range].matches('\n').count();
    for (range, block) in &page.tops {
        let gap = line_ends(end..range.start.max(end));
        // The first one ends the line of the block before.
        let needed = if out.is_empty() && end == 0 { 0 } else { 2 };
        out.extend((needed..gap).map(|_| blank()));
        let text = trimmed(&page.text[range.clone()]);
        out.push(Edited {
            text,
            range: range.clone(),
            block: Some(block),
        });
        end = range.start + text.len();
    }
    let needed = usize::from(end > 0);
    out.extend((needed..line_ends(end..page.text.len())).map(|_| blank()));
    out
}

fn each_held(block: &Block, found: &mut impl FnMut(usize)) {
    let mut line = |words: &[Inline]| {
        for word in words {
            if let Inline::Held(place) = word {
                found(*place);
            }
        }
    };
    match block {
        Block::Paragraph(words) | Block::Heading(_, words) => line(words),
        Block::Table(rows) => rows.iter().flatten().for_each(|cell| line(cell)),
        Block::Quote(blocks) => blocks.iter().for_each(|block| each_held(block, found)),
        Block::List { items, .. } => {
            let blocks = items.iter().flat_map(|item| &item.blocks);
            blocks.for_each(|block| each_held(block, found));
        }
        Block::Code { .. } | Block::Rule => {}
    }
}

/// Doesn't recurse, because the input may be nested to any depth.
fn is_too_deep(document: &Value) -> bool {
    let mut waiting = vec![(document, 0)];
    while let Some((value, depth)) = waiting.pop() {
        if depth > MAX_DEPTH {
            return true;
        }
        match value {
            Value::Array(all) => waiting.extend(all.iter().map(|value| (value, depth + 1))),
            Value::Object(all) => waiting.extend(all.values().map(|value| (value, depth + 1))),
            _ => {}
        }
    }
    false
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
