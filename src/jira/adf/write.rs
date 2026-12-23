//! Writes the tree as a document of Jira. What Jira doesn't allow in a list, a
//! quote or a cell is lifted out of it.

use serde_json::{Value, json};

use super::build::{code, node, one_line, paragraph, renamed, text_node, with, with_attrs};
use super::ids::Ids;
use super::line::normal;
use super::markdown::{parse, tidy};
use super::node::{children, is_inline, kind};
use super::parts::Parts;
use super::place::{Place, fits, has_no_marks};
use super::placeholder::Shelf;
use super::tree::{Block, Inline, Item, Style};

/// A document that Jira takes, whatever the Markdown.
pub fn from_markdown(text: &str) -> Value {
    let page = parse(&tidy(text), None);
    let shelf = Shelf::default();
    let mut writer = Writer {
        shelf: &shelf,
        ids: Ids::default(),
        in_quote: false,
    };
    let blocks = page.tops.iter().flat_map(|(_, block)| writer.top(block));
    json!({"type": "doc", "version": 1, "content": blocks.collect::<Vec<_>>()})
}

pub(super) struct Writer<'a> {
    pub shelf: &'a Shelf,
    pub ids: Ids,
    /// Whether the block stands in a quote, which can't hold headings.
    pub in_quote: bool,
}

impl Writer<'_> {
    /// A block at the top of the document can become several.
    pub fn top(&mut self, block: &Block) -> Vec<Value> {
        let nodes = self.block(block);
        nodes
            .into_iter()
            .map(|node| renamed(node, "nestedExpand", "expand"))
            .collect()
    }

    fn block(&mut self, block: &Block) -> Vec<Value> {
        match block {
            Block::Paragraph(words) => self.lines(words, paragraph),
            Block::Heading(_, words) if self.in_quote => self.lines(&bold(words), paragraph),
            Block::Heading(level, words) => self.lines(words, |content| {
                let level = json!({"level": level});
                with_attrs("heading", level, content)
            }),
            Block::Code { language, text } => vec![code(language, text)],
            Block::Quote(blocks) => self.quote(blocks),
            Block::List { start, items } => self.lists(*start, items),
            Block::Table(rows) => self.table(rows),
            Block::Rule => vec![node("rule", Vec::new())],
        }
    }

    /// One node for the line, or several if placeholders of whole blocks stand
    /// in it.
    fn lines(&self, words: &[Inline], node: impl Fn(Vec<Value>) -> Value) -> Vec<Value> {
        let mut out = Vec::new();
        for part in words.chunk_by(|a, b| !self.is_block(a) && !self.is_block(b)) {
            match part {
                [Inline::Held(place)] if self.is_block(&part[0]) => {
                    out.extend(self.shelf.json(*place).cloned());
                }
                part => {
                    let content = self.content(part);
                    if !content.is_empty() {
                        out.push(node(content));
                    }
                }
            }
        }
        if out.is_empty() {
            out.push(node(Vec::new()));
        }
        out
    }

    fn is_block(&self, word: &Inline) -> bool {
        match word {
            Inline::Held(place) => {
                let json = self.shelf.json(*place);
                json.is_some_and(|json| kind(json).is_empty() || !is_inline(json))
            }
            _ => false,
        }
    }

    /// Without the spaces and breaks that a placeholder left at the edges.
    fn content(&self, words: &[Inline]) -> Vec<Value> {
        let words = normal(words.to_vec());
        let node = |word: Inline| match word {
            Inline::Text(text, style) => Some(text_node(&text, &style)),
            Inline::Break => Some(json!({"type": "hardBreak"})),
            Inline::Held(place) => self.shelf.json(place).cloned(),
        };
        words.into_iter().filter_map(node).collect()
    }

    /// A heading becomes a bold line, and a quote in a quote joins it.
    fn quote(&mut self, blocks: &[Block]) -> Vec<Value> {
        let mut parts = Parts::new("blockquote");
        let outer = std::mem::replace(&mut self.in_quote, true);
        for block in blocks {
            for child in self.block(block) {
                match kind(&child) {
                    "blockquote" => children(&child)
                        .iter()
                        .for_each(|node| parts.add(node.clone())),
                    _ if fits(Place::Quote, &child) => parts.add(child),
                    _ => parts.lift(child),
                }
            }
        }
        self.in_quote = outer;
        if parts.is_empty() {
            parts.add(paragraph(Vec::new()));
        }
        parts.finish()
    }

    /// Jira keeps tasks in lists of their own.
    fn lists(&mut self, start: Option<u64>, items: &[Item]) -> Vec<Value> {
        let groups = items.chunk_by(|a, b| a.task.is_some() == b.task.is_some());
        let mut out = Vec::new();
        for group in groups {
            out.extend(if group[0].task.is_some() {
                self.tasks(group)
            } else {
                self.list(start, group)
            });
        }
        out
    }

    fn list(&mut self, start: Option<u64>, items: &[Item]) -> Vec<Value> {
        let mut parts = match start {
            Some(number) => Parts::numbered(number),
            None => Parts::new("bulletList"),
        };
        for item in items {
            let mut inside: Vec<_> = item
                .blocks
                .iter()
                .flat_map(|block| self.block(block))
                .collect();
            if inside.is_empty() {
                inside.push(paragraph(Vec::new()));
            }
            // What follows the lifted block in the entry stays behind it.
            let lifted = inside.iter().position(|node| !fits(Place::Item, node));
            let rest = inside.split_off(lifted.unwrap_or(inside.len()));
            if !inside.is_empty() {
                parts.add(node("listItem", inside));
            }
            for node in rest {
                parts.lift(node);
            }
        }
        parts.finish()
    }

    /// A task holds one line, and only lists of tasks may stand below it.
    fn tasks(&mut self, items: &[Item]) -> Vec<Value> {
        let mut parts = Parts::new("taskList");
        for item in items {
            let (id, list_id) = self.ids.next();
            let mut inside: Vec<_> = item
                .blocks
                .iter()
                .flat_map(|block| self.block(block))
                .collect();
            let is_line = |node: &Value| kind(node) == "paragraph" && node.get("marks").is_none();
            let end = inside.iter().position(|node| !is_line(node));
            let rest = inside.split_off(end.unwrap_or(inside.len()));
            let state = if item.task == Some(true) {
                "DONE"
            } else {
                "TODO"
            };
            let attrs = json!({"localId": id, "state": state});
            parts.add_task(with_attrs("taskItem", attrs, one_line(&inside)), list_id);
            let mut lifted = false;
            for node in rest {
                lifted = lifted || kind(&node) != "taskList";
                if lifted {
                    parts.lift(node);
                } else {
                    parts.add(node);
                }
            }
        }
        let ids = &mut self.ids;
        parts.finish_with(|list_id| Some(json!({"localId": ids.once(list_id)})))
    }

    fn table(&mut self, rows: &[Vec<Vec<Inline>>]) -> Vec<Value> {
        let mut lifted = Vec::new();
        let mut written = Vec::new();
        for (at, row) in rows.iter().enumerate() {
            let name = if at == 0 { "tableHeader" } else { "tableCell" };
            let mut cells = Vec::new();
            for words in row {
                let inside = self.lines(words, paragraph).into_iter();
                let inside = inside.map(nested);
                let (mut fitting, other): (Vec<_>, Vec<_>) =
                    inside.partition(|node| fits(Place::Cell, node));
                if fitting.is_empty() {
                    fitting.push(paragraph(Vec::new()));
                }
                lifted.extend(other);
                cells.push(node(name, fitting));
            }
            written.push(node("tableRow", cells));
        }
        let mut out = vec![node("table", written)];
        out.extend(lifted);
        out
    }
}

/// Code can't be bold.
fn bold(words: &[Inline]) -> Vec<Inline> {
    let bold = |word: &Inline| match word {
        Inline::Text(text, style) if !style.code => {
            let strong = Style {
                strong: true,
                ..style.clone()
            };
            Inline::Text(text.clone(), strong)
        }
        other => other.clone(),
    };
    normal(words.iter().map(bold).collect())
}

/// An expand has another type in a cell, where it may hold less.
fn nested(node: Value) -> Value {
    let inside = children(&node);
    let fitting = !inside.is_empty() && inside.iter().all(|child| fits(Place::Expand, child));
    if kind(&node) != "expand" || !has_no_marks(&node) || !fitting {
        return node;
    }
    let attrs = node.get("attrs").filter(|attrs| attrs.is_object());
    let attrs = attrs.cloned().unwrap_or_else(|| json!({}));
    with(renamed(node, "expand", "nestedExpand"), "attrs", attrs)
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
