//! Reads Markdown into the tree.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};

use super::definitions::without_definitions;
use super::pieces::LineReader;
use super::placeholder::Shelf;
use super::plain_table::{PlainTables, options, starts_block};
use super::table::{TableReader, lines};
use super::tree::{Block, Inline, Item, MAX_NESTING, Style};
use crate::clean::clean_lines;

/// What was read.
pub(super) struct Page {
    /// The Markdown that `tops` point into. It differs from the input only
    /// where that held definitions of links.
    pub text: String,
    pub tops: Vec<(Range<usize>, Block)>,
    /// What looks like a placeholder but isn't one of ours.
    pub unknown: Vec<String>,
    /// The lines of table rows with more cells than the first row.
    pub wide_rows: Vec<usize>,
    /// Where tables start that are read as plain text, at the line below the
    /// head.
    pub flat_tables: Vec<usize>,
}

/// With a shelf, its placeholders are found; without one they are only text.
pub(super) fn parse(markdown: &str, shelf: Option<&Shelf>) -> Page {
    let text = without_definitions(markdown);
    let options = options(&text);
    let mut builder = Builder {
        text: &text,
        plain_tables: PlainTables::new(options),
        line: LineReader::new(shelf),
        ..Builder::default()
    };
    for (event, range) in Parser::new_ext(&text, options).into_offset_iter() {
        builder.event(event, range);
    }
    let Builder {
        tops,
        line,
        wide_rows,
        plain_tables,
        ..
    } = builder;
    let unknown = line.unknown;
    Page {
        text,
        tops,
        unknown,
        wide_rows,
        flat_tables: plain_tables.found,
    }
}

/// Without control characters and hidden marks. Tabs stay, for code.
pub(super) fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let parts: Vec<_> = text.split('\t').map(clean_lines).collect();
    parts.join("\t")
}

enum Frame {
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Item>),
    Item(Item),
}

#[derive(Default)]
struct Builder<'a> {
    text: &'a str,
    tops: Vec<(Range<usize>, Block)>,
    /// The quotes, lists and entries around the current place.
    frames: Vec<Frame>,
    /// For each of them in the input, whether it has a frame.
    framed: Vec<bool>,
    line: LineReader<'a>,
    /// The language and text of the code block that is being read.
    code: Option<(String, String)>,
    table: TableReader,
    plain_tables: PlainTables,
    wide_rows: Vec<usize>,
    /// How many cells were filled in, in the tables that are done.
    filled: usize,
}

impl Builder<'_> {
    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        if starts_block(&event) {
            self.finish_line(range.clone());
        }
        if self.plain_tables.follow(self.text, &event, &range) {
            self.line.hard_break();
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag, range),
            Event::Text(text) => self.text(&text, range.start),
            Event::Code(text) => self.line.code(&text),
            Event::Html(text) | Event::InlineHtml(text) => self.line.plain(&text),
            Event::SoftBreak => self.line.plain(" "),
            Event::HardBreak => self.line.hard_break(),
            Event::Rule => self.add(range, Block::Rule),
            Event::TaskListMarker(done) => self.task(done),
            // Only with options that are off. Their text would stay visible.
            Event::InlineMath(text) | Event::DisplayMath(text) | Event::FootnoteReference(text) => {
                self.line.plain(&text);
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Strong => self.line.strong += 1,
            Tag::Emphasis => self.line.em += 1,
            Tag::Strikethrough => self.line.strike += 1,
            Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            } => {
                self.line.open_link(link_type, &dest_url, &title);
            }
            Tag::Image {
                dest_url, title, ..
            } => self.line.open_image(&dest_url, &title),
            Tag::TableHead | Tag::TableRow => self.table.start_row(),
            Tag::TableCell => {}
            block => self.start_block(block),
        }
    }

    fn start_block(&mut self, tag: Tag<'_>) {
        let room = self.depth() < MAX_NESTING;
        match tag {
            Tag::BlockQuote(_) => self.open(room.then(|| Frame::Quote(Vec::new()))),
            Tag::List(start) => self.open(room.then(|| Frame::List(start, Vec::new()))),
            Tag::Item => {
                let in_list = matches!(self.frames.last(), Some(Frame::List(..)));
                self.open(in_list.then(|| Frame::Item(Item::default())));
            }
            Tag::Table(_) => {
                let before = (self.line.unknown.len(), self.wide_rows.len());
                self.table = TableReader::new(before, self.filled);
            }
            Tag::CodeBlock(kind) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                // Jira has one field for all that stands there.
                self.code = Some((info.trim().into(), String::new()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Strong => self.line.strong -= 1,
            TagEnd::Emphasis => self.line.em -= 1,
            TagEnd::Strikethrough => self.line.strike -= 1,
            TagEnd::Link | TagEnd::Image => self.line.close_link(),
            TagEnd::TableHead => self.table.end_head(),
            TagEnd::TableRow => self.end_row(range.start),
            TagEnd::TableCell => {
                let cell = self.line.take();
                self.table.add_cell(cell);
            }
            TagEnd::Table => self.end_table(range),
            TagEnd::Heading(level) => {
                let words = self.take_words();
                self.add(range, Block::Heading(level as u8, words));
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    self.add(range, Block::Code { language, text });
                }
            }
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => self.close(range),
            _ => self.finish_line(range),
        }
    }

    fn end_row(&mut self, start: usize) {
        let line = self.text[start..].split('\n').next().unwrap_or("");
        if self.table.end_row(line) {
            let above = self.text[..start].matches('\n').count();
            self.wide_rows.push(above + 1);
        }
    }

    /// A table that is too large stays as it was typed, line by line.
    fn end_table(&mut self, range: Range<usize>) {
        let table = std::mem::take(&mut self.table);
        if !table.too_large {
            self.filled = table.filled;
            self.add(range, Block::Table(table.rows));
            return;
        }
        self.plain_tables.add(self.text, range.start);
        // The whole text is read again, so what was found in it counts once.
        self.line.unknown.truncate(table.before.0);
        self.wide_rows.truncate(table.before.1);
        for (at, line) in lines(&self.text[range.clone()]).enumerate() {
            if at > 0 {
                self.line.hard_break();
            }
            self.raw_line(line);
        }
        self.finish_line(range);
        self.line.unknown.truncate(table.before.0);
    }

    /// A line as it was typed, with its backslashes. Only the placeholders
    /// without one are found.
    fn raw_line(&mut self, line: &str) {
        let mut escaped = false;
        for part in line.split_inclusive('\\') {
            self.line.text(part, escaped);
            escaped = part.ends_with('\\') && !(escaped && part == "\\");
        }
    }

    /// The words of the line. In a table that is read as plain text, unknown
    /// placeholders don't matter, because the user has to change it anyway.
    fn take_words(&mut self) -> Vec<Inline> {
        let before = self.line.unknown.len();
        let words = self.line.take();
        if self.plain_tables.in_rows {
            self.line.unknown.truncate(before);
        }
        words
    }

    fn depth(&self) -> usize {
        let items = |frame: &&Frame| !matches!(frame, Frame::Item(_));
        self.frames.iter().filter(items).count()
    }

    fn open(&mut self, frame: Option<Frame>) {
        self.framed.push(frame.is_some());
        self.frames.extend(frame);
    }

    fn close(&mut self, range: Range<usize>) {
        self.finish_line(range.clone());
        if self.framed.pop() != Some(true) {
            return;
        }
        match self.frames.pop() {
            Some(Frame::Quote(blocks)) => self.add(range, Block::Quote(blocks)),
            Some(Frame::List(start, items)) => self.add(range, Block::List { start, items }),
            Some(Frame::Item(item)) => {
                if let Some(Frame::List(start, items)) = self.frames.last_mut() {
                    items.push(if start.is_none() {
                        with_empty_task(item)
                    } else {
                        item
                    });
                }
            }
            None => {}
        }
    }

    /// Puts a block where it belongs. An empty paragraph has no meaning here.
    fn add(&mut self, range: Range<usize>, block: Block) {
        if matches!(&block, Block::Paragraph(words) if words.is_empty()) {
            return;
        }
        match self.frames.last_mut() {
            Some(Frame::Quote(blocks) | Frame::Item(Item { blocks, .. })) => blocks.push(block),
            _ => self.tops.push((range, block)),
        }
    }

    /// The entries of a tight list have text without a paragraph around it, so
    /// a line can also end where something else starts.
    fn finish_line(&mut self, range: Range<usize>) {
        if !self.line.is_empty() {
            let words = self.take_words();
            self.add(range, Block::Paragraph(words));
        }
    }

    fn text(&mut self, text: &str, start: usize) {
        match &mut self.code {
            Some((_, code)) => code.push_str(text),
            None => {
                let before = self.text.get(..start).unwrap_or("");
                self.line.text(text, before.ends_with('\\'));
            }
        }
    }

    fn task(&mut self, done: bool) {
        let bullets = match self.frames.as_slice() {
            [.., Frame::List(start, _), Frame::Item(_)] => start.is_none(),
            _ => false,
        };
        match self.frames.last_mut() {
            Some(Frame::Item(item)) if bullets && self.framed.last() == Some(&true) => {
                item.task = Some(done);
            }
            _ => self.line.plain(if done { "[x] " } else { "[ ] " }),
        }
    }
}

/// `- [ ]` without text is an empty task here, though not for the parser.
fn with_empty_task(item: Item) -> Item {
    let box_only = match item.words() {
        [Inline::Text(text, style)] if *style == Style::default() => match text.as_str() {
            "[ ]" => Some(false),
            "[x]" | "[X]" => Some(true),
            _ => None,
        },
        _ => None,
    };
    match (item.task, box_only) {
        (None, Some(done)) => Item {
            task: Some(done),
            blocks: item.blocks.into_iter().skip(1).collect(),
        },
        _ => item,
    }
}
