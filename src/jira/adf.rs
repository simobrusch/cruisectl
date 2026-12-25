//! Reads the Atlassian Document Format, the JSON in which Jira keeps
//! descriptions and comments, and writes it from Markdown.
//!
//! [`read`] turns a document into blocks to look at, [`open`] into Markdown to
//! edit, and [`from_markdown`] makes a new one.
//!
//! The input is untrusted and may be anything. [`read`] follows nesting only to
//! [`MAX_DEPTH`], below which just the text is kept, and its result is cut
//! after [`MAX_SPANS`].

use std::slice;

use serde_json::Value;

use crate::domain::{Block, CUT_NOTE, FILE, IMAGE, Missing, Span};

mod align;
mod build;
mod definitions;
mod edit;
mod escape;
mod ids;
mod inline;
mod line;
mod list;
mod markdown;
mod matching;
mod node;
mod outline;
mod parts;
mod pieces;
mod place;
mod placeholder;
mod plain_table;
mod problem;
mod render;
mod spell;
mod table;
mod tree;
mod write;

pub use crate::domain::criteria;
pub(super) use align::align;
pub use edit::{Editable, NotEditable, open};
use node::{attr, attr_text, children, is_inline, is_list, kind};
pub use placeholder::Placeholder;
pub use problem::EditProblem;
pub use write::from_markdown;

const MAX_DEPTH: usize = 20;
/// Spans, and also things without text such as rules and empty cells.
const MAX_SPANS: usize = 20_000;

/// The document as blocks. A plain string is read as one paragraph.
pub fn read(document: &Value) -> Vec<Block> {
    let nodes = match document {
        Value::Array(nodes) => nodes.as_slice(),
        Value::Object(_) if matches!(kind(document), "" | "doc") => {
            if document.get("text").is_some() {
                slice::from_ref(document)
            } else {
                children(document)
            }
        }
        _ => slice::from_ref(document),
    };
    let mut reader = Reader {
        left: MAX_SPANS,
        cut: false,
        indent: 0,
    };
    let mut blocks = reader.blocks(nodes, 1);
    if reader.cut {
        blocks.push(Block::Label(CUT_NOTE.into()));
    }
    blocks
}

struct Reader {
    /// How many more spans the result may hold.
    left: usize,
    /// Whether something was left out.
    cut: bool,
    /// The depth of the entries of a list that starts here.
    indent: u8,
}

impl Reader {
    fn take(&mut self) -> bool {
        match self.left.checked_sub(1) {
            Some(left) => self.left = left,
            None => self.cut = true,
        }
        !self.cut
    }

    /// Inline nodes that stand next to each other become one paragraph.
    fn blocks(&mut self, nodes: &[Value], depth: usize) -> Vec<Block> {
        let mut blocks = Vec::new();
        for group in nodes.chunk_by(|a, b| is_inline(a) && is_inline(b)) {
            if self.cut {
                break;
            }
            match group {
                [node] if !is_inline(node) => self.block(node, depth, &mut blocks),
                _ => self.paragraph(group, &mut blocks),
            }
        }
        blocks
    }

    fn paragraph(&mut self, nodes: &[Value], out: &mut Vec<Block>) {
        let spans = self.spans(nodes);
        if !spans.is_empty() {
            out.push(Block::Paragraph(spans));
        }
    }

    fn block(&mut self, node: &Value, depth: usize, out: &mut Vec<Block>) {
        if depth > MAX_DEPTH {
            return self.unknown(node, out);
        }
        let inner = children(node);
        let below = depth + 1;
        match kind(node) {
            "paragraph" => self.paragraph(inner, out),
            "heading" => self.heading(node, out),
            "codeBlock" => self.code(node, out),
            "rule" => out.extend(self.take().then_some(Block::Rule)),
            "blockquote" => {
                let blocks = self.blocks(inner, below);
                out.extend((!blocks.is_empty()).then_some(Block::Quote(blocks)));
            }
            "panel" => self.panel(node, below, out),
            "table" => self.table(node, depth, out),
            list if is_list(list) => self.list(node, depth, out),
            "listItem" | "taskItem" | "blockTaskItem" | "decisionItem" => {
                self.stray_item(node, depth, out);
            }
            "expand" | "nestedExpand" => self.expand(node, below, out),
            "doc" | "caption" | "layoutSection" | "layoutColumn" => {
                out.extend(self.blocks(inner, below));
            }
            "bodiedExtension" | "bodiedSyncBlock" => {
                let blocks = self.blocks(inner, below);
                if blocks.is_empty() {
                    self.label(node, out);
                }
                out.extend(blocks);
            }
            "media" | "mediaSingle" | "mediaGroup" => self.media(node, below, out),
            "blockCard" | "embedCard" => self.paragraph(slice::from_ref(node), out),
            "syncBlock" => self.label(node, out),
            "extension" => match attr_text(node, "text") {
                Some(text) => self.text_inside(text, out),
                None => self.label(node, out),
            },
            _ => self.unknown(node, out),
        }
    }

    fn heading(&mut self, node: &Value, out: &mut Vec<Block>) {
        let level = attr(node, "level").and_then(Value::as_u64).unwrap_or(1);
        let level = u8::try_from(level.clamp(1, 6)).unwrap_or(1);
        let spans = self.spans(children(node));
        if !spans.is_empty() {
            out.push(Block::Heading(level, spans));
        }
    }

    fn code(&mut self, node: &Value, out: &mut Vec<Block>) {
        if !self.take() {
            return;
        }
        let language = attr(node, "language").and_then(Value::as_str);
        out.push(Block::Code {
            language: language.map(crate::clean::clean).filter(|l| !l.is_empty()),
            text: inline::code_text(node),
        });
        // It holds only text, so this isn't a document of Jira.
        if children(node).iter().any(node::holds_missing) {
            self.label_unknown(out);
        }
    }

    fn panel(&mut self, node: &Value, depth: usize, out: &mut Vec<Block>) {
        let panel = attr(node, "panelType").and_then(Value::as_str);
        let blocks = self.blocks(children(node), depth);
        if !blocks.is_empty() {
            out.push(Block::Panel {
                kind: crate::clean::clean(panel.unwrap_or("info")),
                blocks,
            });
        }
    }

    fn expand(&mut self, node: &Value, depth: usize, out: &mut Vec<Block>) {
        let title = attr_text(node, "title").unwrap_or("");
        let title = self.span(title).map(|span| span.text).unwrap_or_default();
        let blocks = self.blocks(children(node), depth);
        if !title.is_empty() || !blocks.is_empty() {
            out.push(Block::Expand { title, blocks });
        }
    }

    /// A single picture is an image, a group of attachments are files.
    fn media(&mut self, node: &Value, depth: usize, out: &mut Vec<Block>) {
        let inner = if kind(node) == "media" {
            slice::from_ref(node)
        } else {
            children(node)
        };
        for child in inner {
            if kind(child) != "media" {
                self.block(child, depth, out);
                continue;
            }
            let form = attr(child, "type").and_then(Value::as_str);
            let image = match kind(node) {
                "mediaSingle" => true,
                "mediaGroup" => false,
                _ => form == Some("external"),
            };
            let name = if image { IMAGE } else { FILE };
            out.extend(self.span(name).map(|span| Block::Paragraph(vec![span])));
        }
    }

    /// Something we can only name, in our words.
    fn label(&mut self, node: &Value, out: &mut Vec<Block>) {
        let missing = node::missing(node).unwrap_or(Missing::Unknown);
        out.extend(
            self.span(missing.label())
                .map(|span| Block::Label(span.text)),
        );
    }

    fn label_unknown(&mut self, out: &mut Vec<Block>) {
        let label = self.span(Missing::Unknown.label());
        out.extend(label.map(|span| Block::Label(span.text)));
    }

    /// Text of the document that we can't draw as what it is.
    fn text_inside(&mut self, text: &str, out: &mut Vec<Block>) {
        out.extend(self.span(text).map(|span| Block::Unknown(span.text)));
    }

    fn unknown(&mut self, node: &Value, out: &mut Vec<Block>) {
        let text = inline::gather(node);
        if text.trim().is_empty() && node::holds_missing(node) {
            self.label_unknown(out);
        } else {
            self.text_inside(&text, out);
        }
    }

    /// All text of a node as one paragraph.
    fn gathered(&mut self, node: &Value) -> Vec<Block> {
        let mut blocks = Vec::new();
        self.paragraph(slice::from_ref(node), &mut blocks);
        blocks
    }

    fn table(&mut self, table: &Value, depth: usize, out: &mut Vec<Block>) {
        let mut rows = Vec::new();
        for row in children(table) {
            if self.cut {
                break;
            }
            let cells = content_of(row, &["tableRow"]);
            let cells: Vec<_> = cells
                .iter()
                .map_while(|cell| self.cell(cell, depth + 2))
                .collect();
            if !cells.is_empty() || self.take() {
                rows.push(cells);
            }
        }
        if !rows.is_empty() {
            out.push(Block::Table(rows));
        }
    }

    /// `None` once the result is full.
    fn cell(&mut self, cell: &Value, depth: usize) -> Option<Vec<Span>> {
        if self.cut {
            return None;
        }
        let content = content_of(cell, &["tableCell", "tableHeader"]);
        let blocks = self.blocks(content, depth);
        let mut spans = self.one_text(blocks);
        // As in Jira. It also tells which row holds the titles.
        for span in &mut spans {
            span.bold |= kind(cell) == "tableHeader";
        }
        (!spans.is_empty() || self.take()).then_some(spans)
    }
}

/// The children of a part of a table. A node that doesn't belong there is read
/// itself, so that its text isn't lost.
fn content_of<'a>(node: &'a Value, expected: &[&str]) -> &'a [Value] {
    if expected.contains(&kind(node)) {
        children(node)
    } else {
        slice::from_ref(node)
    }
}

#[cfg(test)]
#[path = "adf/random_tests.rs"]
mod random_tests;
#[cfg(test)]
#[path = "adf/sample_tests.rs"]
mod sample_tests;
#[cfg(test)]
#[path = "adf/schema_tests.rs"]
mod schema_tests;
#[cfg(test)]
#[path = "adf_tests.rs"]
mod tests;
