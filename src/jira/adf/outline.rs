//! Reads a document of Jira into the tree. What Markdown can't express is put
//! on the shelf as a whole, so an edit beside it can't damage it.

use serde_json::Value;

use super::line::{is_address, normal};
use super::markdown::tidy;
use super::node::{attr, children, is_inline, kind};
use super::place::{Place, fits};
use super::placeholder::Shelf;
use super::render::{is_read_as, render};
use super::table::is_too_large;
use super::tree::{Block, Inline, Item, Link, Style};

/// A task of the original, by which it is known after an edit.
#[derive(Clone, Debug)]
pub(super) struct Task {
    pub words: Vec<Inline>,
    pub id: String,
    pub list_id: String,
}

#[derive(Default)]
pub(super) struct Outline {
    pub shelf: Shelf,
    /// The tasks of the block that was read last.
    pub tasks: Vec<Task>,
    /// Whether styled words are put on the shelf too.
    holds_styles: bool,
}

impl Outline {
    /// A block at the top of the document.
    pub fn block(&mut self, node: &Value) -> Block {
        self.tasks.clear();
        self.readable(node).unwrap_or_else(|| self.hold(node))
    }

    fn hold(&mut self, node: &Value) -> Block {
        Block::Paragraph(vec![Inline::Held(self.shelf.put(node))])
    }

    /// The block, if it survives the way through Markdown. Some styles can't
    /// end where they do in Jira. Then only the styled words are put away, and
    /// the rest of the line can still be edited.
    fn readable(&mut self, node: &Value) -> Option<Block> {
        let has_lines = matches!(kind(node), "paragraph" | "heading" | "taskList");
        let mut block = self.attempt(node);
        if block.is_none() && has_lines {
            self.holds_styles = true;
            block = self.attempt(node);
            self.holds_styles = false;
        }
        block
    }

    fn attempt(&mut self, node: &Value) -> Option<Block> {
        let before = (self.shelf.len(), self.tasks.len());
        let block = self.read(node).filter(|block| self.survives(block));
        if block.is_none() {
            self.put_back(before);
        }
        block
    }

    /// Forgets what was put away and found since then.
    fn put_back(&mut self, before: (usize, usize)) {
        self.shelf.shorten(before.0);
        self.tasks.truncate(before.1);
    }

    fn survives(&self, block: &Block) -> bool {
        if matches!(block, Block::Paragraph(words) if words.is_empty()) {
            return true;
        }
        let texts = render(std::slice::from_ref(block), &self.shelf);
        texts
            .iter()
            .all(|text| is_read_as(text, block, &self.shelf))
    }

    fn read(&mut self, node: &Value) -> Option<Block> {
        match kind(node) {
            "paragraph" if is_plain(node, |_, _| false) => self.line(node).map(Block::Paragraph),
            "heading" if is_plain(node, |name, _| name == "level") => {
                let level = u8::try_from(attr(node, "level")?.as_u64()?).ok()?;
                let level = Some(level).filter(|level| (1..=6).contains(level))?;
                Some(Block::Heading(level, self.line(node)?))
            }
            "codeBlock"
                if is_plain(node, |name, value| name == "language" && value.is_string()) =>
            {
                code(node)
            }
            "blockquote" if is_plain(node, |_, _| false) => {
                self.inside(Place::Quote, node).map(Block::Quote)
            }
            "rule" if is_plain(node, |_, _| false) => Some(Block::Rule),
            "bulletList" if is_plain(node, |_, _| false) => self.list(None, node),
            "orderedList" if is_plain(node, |name, value| name == "order" && value.is_u64()) => {
                let start = attr(node, "order").and_then(Value::as_u64);
                self.list(Some(start.unwrap_or(1)), node)
            }
            "taskList" if is_plain(node, |_, _| false) => self.task_list(node),
            "table" if is_plain(node, is_usual_table) => self.table(node),
            _ => None,
        }
    }

    /// The blocks in a quote, an entry or a cell. Empty paragraphs between
    /// others are left out.
    fn inside(&mut self, place: Place, node: &Value) -> Option<Vec<Block>> {
        let mut blocks = Vec::new();
        for child in children(node) {
            if !fits(place, child) {
                return None;
            }
            let block = self.readable(child).unwrap_or_else(|| self.hold(child));
            if block != Block::Paragraph(Vec::new()) {
                blocks.push(block);
            }
        }
        Some(blocks)
    }

    fn list(&mut self, start: Option<u64>, node: &Value) -> Option<Block> {
        let mut items = Vec::new();
        for child in children(node) {
            if kind(child) != "listItem" || !is_plain(child, |_, _| false) {
                return None;
            }
            let blocks = self.inside(Place::Item, child)?;
            items.push(Item { task: None, blocks });
        }
        (!items.is_empty()).then_some(Block::List { start, items })
    }

    /// A list in a list of tasks belongs to the task before it.
    fn task_list(&mut self, node: &Value) -> Option<Block> {
        let id = |node: &Value| {
            attr(node, "localId")
                .and_then(Value::as_str)
                .map(String::from)
        };
        let mut items: Vec<Item> = Vec::new();
        for child in children(node) {
            match kind(child) {
                "taskList" if is_plain(child, |_, _| false) => {
                    let inner = self.task_list(child)?;
                    items.last_mut()?.blocks.push(inner);
                }
                "taskItem" if is_plain(child, is_state) => {
                    let words = self.line(child)?;
                    self.tasks.push(Task {
                        words: words.clone(),
                        id: id(child).unwrap_or_default(),
                        list_id: id(node).unwrap_or_default(),
                    });
                    let blocks = Some(words).filter(|words| !words.is_empty());
                    items.push(Item {
                        task: Some(attr(child, "state").and_then(Value::as_str) == Some("DONE")),
                        blocks: blocks.map(Block::Paragraph).into_iter().collect(),
                    });
                }
                _ => return None,
            }
        }
        (!items.is_empty()).then_some(Block::List { start: None, items })
    }

    /// Markdown knows only tables with a head and one line per cell.
    fn table(&mut self, node: &Value) -> Option<Block> {
        let widths = children(node).iter().map(|row| children(row).len());
        if is_too_large(widths.max().unwrap_or(0), children(node).len()) {
            return None;
        }
        let mut rows = Vec::new();
        for row in children(node) {
            if kind(row) != "tableRow" || !is_plain(row, |_, _| false) {
                return None;
            }
            let expected = if rows.is_empty() {
                "tableHeader"
            } else {
                "tableCell"
            };
            let mut cells = Vec::new();
            for cell in children(row) {
                if kind(cell) != expected || !is_plain(cell, is_single_cell) {
                    return None;
                }
                cells.push(self.cell(cell)?);
            }
            rows.push(cells);
        }
        Some(Block::Table(rows))
    }

    fn cell(&mut self, cell: &Value) -> Option<Vec<Inline>> {
        let [content] = children(cell) else {
            return None;
        };
        if !fits(Place::Cell, content) {
            return None;
        }
        let before = (self.shelf.len(), self.tasks.len());
        if let Some(Block::Paragraph(words)) = self.readable(content) {
            return Some(words);
        }
        self.put_back(before);
        Some(vec![Inline::Held(self.shelf.put(content))])
    }

    fn line(&mut self, node: &Value) -> Option<Vec<Inline>> {
        let mut words = Vec::new();
        for child in children(node) {
            words.push(self.word(child)?);
        }
        Some(normal(words))
    }

    fn word(&mut self, node: &Value) -> Option<Inline> {
        match kind(node) {
            "text" => {
                let text = tidy(node.get("text")?.as_str()?);
                let plain = |style: &Style| *style == Style::default();
                let style = style(node).filter(|style| !self.holds_styles || plain(style));
                match style {
                    Some(style) => Some(Inline::Text(text, style)),
                    None => Some(Inline::Held(self.shelf.put(node))),
                }
            }
            "hardBreak" => Some(Inline::Break),
            "" => None,
            _ if is_inline(node) => Some(Inline::Held(self.shelf.put(node))),
            _ => None,
        }
    }
}

/// Whether the node has nothing that would get lost: no marks, no fields that
/// we don't know, and only attributes that `known` accepts. An id is not
/// visible, so losing it does no harm.
fn is_plain(node: &Value, known: impl Fn(&str, &Value) -> bool) -> bool {
    let fields = node.as_object().into_iter().flatten();
    let attrs = node.get("attrs");
    let unset = |value: &Value| matches!(value, Value::Null | Value::Bool(false));
    let known_attrs = match attrs {
        None | Some(Value::Null) => true,
        Some(Value::Object(attrs)) => attrs
            .iter()
            .all(|(name, value)| name == "localId" || unset(value) || known(name, value)),
        Some(_) => false,
    };
    known_attrs
        && fields.into_iter().all(|(name, value)| match name.as_str() {
            "type" | "attrs" => true,
            "content" => value.is_array(),
            "marks" => value.as_array().is_some_and(Vec::is_empty),
            _ => false,
        })
}

fn is_usual_table(name: &str, value: &Value) -> bool {
    match name {
        "layout" => matches!(value.as_str(), Some("default" | "center")),
        "displayMode" => value.as_str() == Some("default"),
        _ => false,
    }
}

fn is_single_cell(name: &str, value: &Value) -> bool {
    matches!(name, "colspan" | "rowspan") && value.as_u64() == Some(1)
}

fn is_state(name: &str, value: &Value) -> bool {
    name == "state" && matches!(value.as_str(), Some("TODO" | "DONE"))
}

fn code(node: &Value) -> Option<Block> {
    let mut text = String::new();
    for child in children(node) {
        let plain = style(child).is_some_and(|style| style == Style::default());
        if kind(child) != "text" || !plain {
            return None;
        }
        text.push_str(child.get("text")?.as_str()?);
    }
    let language = attr(node, "language").and_then(Value::as_str);
    Some(Block::Code {
        language: tidy(language.unwrap_or("")),
        text: tidy(&text),
    })
}

/// The style of a text, if Markdown has it.
fn style(node: &Value) -> Option<Style> {
    let fields = node.as_object()?;
    if fields
        .keys()
        .any(|name| !matches!(name.as_str(), "type" | "text" | "marks"))
    {
        return None;
    }
    let marks = match fields.get("marks") {
        None => &[],
        Some(marks) => marks.as_array()?.as_slice(),
    };
    let mut style = Style::default();
    for mark in marks {
        match kind(mark) {
            "strong" => style.strong = true,
            "em" => style.em = true,
            "strike" => style.strike = true,
            "code" => style.code = true,
            "link" if style.link.is_none() => style.link = Some(link(mark)?),
            _ => return None,
        }
    }
    let mixed = style.code && (style.strong || style.em || style.strike);
    (!mixed).then_some(style)
}

fn link(mark: &Value) -> Option<Link> {
    let attrs = mark.get("attrs")?.as_object()?;
    let known = |name: &String| matches!(name.as_str(), "href" | "title");
    let href = attrs
        .get("href")?
        .as_str()
        .filter(|href| is_address(href))?;
    let title = match attrs.get("title") {
        None | Some(Value::Null) => "",
        Some(title) => title.as_str()?,
    };
    (attrs.keys().all(known) && tidy(title) == title && !title.contains('\n')).then(|| Link {
        href: href.into(),
        title: title.into(),
    })
}
