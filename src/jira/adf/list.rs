//! Lists and their entries.

use std::slice;

use serde_json::Value;

use super::node::{attr, attr_text, children, is_inline, is_list, kind, missing};
use super::{MAX_DEPTH, Reader};
use crate::domain::{Block, Missing, Span};

/// The entry that is being read.
struct Entry {
    depth: u8,
    /// Taken by the first line of the entry.
    marker: Option<String>,
}

impl Entry {
    fn line(&mut self, spans: Vec<Span>) -> Block {
        Block::Item {
            depth: self.depth,
            marker: self.marker.take().unwrap_or_default(),
            spans,
        }
    }
}

impl Reader {
    pub(super) fn list(&mut self, list: &Value, depth: usize, out: &mut Vec<Block>) {
        if depth > MAX_DEPTH {
            return self.unknown(list, out);
        }
        let start = attr(list, "order").and_then(Value::as_u64);
        let mut number = start.unwrap_or(1);
        for child in children(list) {
            if self.cut {
                break;
            }
            if is_list(kind(child)) {
                self.indented(|reader| reader.list(child, depth + 1, out));
                continue;
            }
            let marker = match kind(list) {
                "orderedList" => format!("{number}."),
                _ => marker(child),
            };
            number = number.saturating_add(1);
            self.item(child, marker, depth + 1, out);
        }
    }

    /// Reads with the lists one level further in.
    fn indented(&mut self, read: impl FnOnce(&mut Self)) {
        let level = self.indent;
        self.indent = level.saturating_add(1);
        read(self);
        self.indent = level;
    }

    fn item(&mut self, item: &Value, marker: String, depth: usize, out: &mut Vec<Block>) {
        let mut entry = Entry {
            depth: self.indent,
            marker: Some(marker),
        };
        let parts = match children(item) {
            _ if depth > MAX_DEPTH => slice::from_ref(item),
            // It can't be read as an entry.
            _ if missing(item) == Some(Missing::Unknown) => slice::from_ref(item),
            [] => slice::from_ref(item),
            parts => parts,
        };
        self.indented(|reader| {
            for group in parts.chunk_by(|a, b| is_inline(a) && is_inline(b)) {
                if reader.cut {
                    break;
                }
                reader.part(item, group, &mut entry, depth + 1, out);
            }
        });
        self.marker_alone(&mut entry, out);
    }

    /// One block of an entry, or the inline nodes that stand together.
    fn part(
        &mut self,
        item: &Value,
        group: &[Value],
        entry: &mut Entry,
        depth: usize,
        out: &mut Vec<Block>,
    ) {
        let blocks = match group {
            [list] if is_list(kind(list)) => {
                self.marker_alone(entry, out);
                return self.list(list, depth, out);
            }
            // The entry itself, when it is a bare node, unknown or too deep.
            [node] if std::ptr::eq(node, item) => self.gathered(node),
            _ => self.blocks(group, depth),
        };
        for block in blocks {
            match block {
                Block::Paragraph(spans) | Block::Heading(_, spans) => out.push(entry.line(spans)),
                other => {
                    self.marker_alone(entry, out);
                    out.push(other);
                }
            }
        }
    }

    /// A line with only the marker, if no line has taken it yet.
    fn marker_alone(&mut self, entry: &mut Entry, out: &mut Vec<Block>) {
        if entry.marker.is_some() && self.take() {
            out.push(entry.line(Vec::new()));
        }
    }

    pub(super) fn stray_item(&mut self, item: &Value, depth: usize, out: &mut Vec<Block>) {
        self.item(item, marker(item), depth, out);
    }
}

fn marker(item: &Value) -> String {
    let done = attr_text(item, "state") == Some("DONE");
    match kind(item) {
        "taskItem" | "blockTaskItem" if done => "[x]",
        "taskItem" | "blockTaskItem" => "[ ]",
        "decisionItem" => "→",
        _ => "•",
    }
    .into()
}
