//! Tables that are not read as tables, because there are too many cells.

use std::ops::Range;

use pulldown_cmark::{Event, Options, TagEnd};

use super::table::cells;

/// The parser gives up on a table when it has filled in this many cells. What
/// it says about the rest of the text is wrong then.
const MOST_FILLED_CELLS: usize = 1 << 18;

pub(super) const WITHOUT_TABLES: Options =
    Options::ENABLE_STRIKETHROUGH.union(Options::ENABLE_TASKLISTS);

/// How to read this text. In a text with a table that would break the parser,
/// all tables are plain text.
pub(super) fn options(text: &str) -> Options {
    if most_filled_cells(text) >= MOST_FILLED_CELLS {
        WITHOUT_TABLES
    } else {
        WITHOUT_TABLES | Options::ENABLE_TABLES
    }
}

/// At least as many cells as the parser makes for all tables. The width of one
/// is known from the line below its head, such as `|---|---|`, and a blank line
/// ends it. Code counts too: what is code without tables can be rows with them.
pub(super) fn most_filled_cells(text: &str) -> usize {
    let mut width = 0;
    let mut filled = 0_usize;
    for line in text.lines() {
        if line.chars().all(is_blank) {
            width = 0;
        } else if line.chars().all(is_divider) {
            width = width.max(line.matches('|').count() + 1);
        }
        filled = filled.saturating_add(width);
    }
    filled
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '>')
}

fn is_divider(c: char) -> bool {
    is_blank(c) || matches!(c, '|' | '-' | ':')
}

/// Finds the tables in what is read as ordinary text.
#[derive(Default)]
pub(super) struct PlainTables {
    /// Whether the parser was told to leave tables alone.
    is_on: bool,
    /// Where the current line of a paragraph starts, behind its markers.
    line: Option<usize>,
    /// Whether the current paragraph has a table.
    pub in_rows: bool,
    /// Where the line below the head of each table starts.
    pub found: Vec<usize>,
}

impl PlainTables {
    pub fn new(options: Options) -> Self {
        Self {
            is_on: !options.contains(Options::ENABLE_TABLES),
            ..Self::default()
        }
    }

    /// A table that starts here.
    pub fn add(&mut self, text: &str, head: usize) {
        let below = text[head..].find('\n').map_or(head, |end| head + end + 1);
        self.found.push(below);
    }

    /// Follows the text. Says whether this is a line end around a row, which
    /// has to stay.
    pub fn follow(&mut self, text: &str, event: &Event<'_>, range: &Range<usize>) -> bool {
        if !self.is_on {
            return false;
        }
        match event {
            event if starts_block(event) => self.leave(),
            // Its lines are no lines of a paragraph.
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => self.leave(),
            Event::SoftBreak | Event::HardBreak => return self.read_to(text, range.end),
            // Code, tags and addresses can go on in the next line.
            Event::Code(_) | Event::InlineHtml(_) | Event::End(TagEnd::Link | TagEnd::Image) => {
                self.line.get_or_insert(range.start);
                self.read_to(text, range.end);
            }
            Event::End(_) => {}
            _ => {
                self.line.get_or_insert(range.start);
            }
        }
        false
    }

    fn leave(&mut self) {
        (self.line, self.in_rows) = (None, false);
    }

    /// Looks at the lines that end before this place. Says whether the last of
    /// these line ends is one around a row.
    fn read_to(&mut self, text: &str, end: usize) -> bool {
        let mut is_kept = false;
        while let Some(start) = self.line {
            let Some(length) = text[start..end.max(start)].find('\n') else {
                break;
            };
            is_kept = self.end_line(text, start..start + length);
        }
        is_kept
    }

    fn end_line(&mut self, text: &str, line: Range<usize>) -> bool {
        let below = line.end + 1;
        let mut lines = text[below..]
            .lines()
            .map(|line| line.trim_matches(is_blank));
        let next = lines.next().unwrap_or("");
        if !self.in_rows && is_head(&text[line], next) {
            self.in_rows = true;
            self.found.push(below);
        }
        self.line = Some(below);
        self.in_rows || is_head(next, lines.next().unwrap_or(""))
    }
}

/// Whether the line below makes this one the head of a table.
fn is_head(line: &str, below: &str) -> bool {
    below.contains('-')
        && below.chars().all(is_divider)
        && (line.contains('|') || below.contains('|'))
        && cells(line.trim_start_matches(is_blank)).len() == cells(below).len()
}

/// Whether a block starts here, so that a line before it ends.
pub(super) fn starts_block(event: &Event<'_>) -> bool {
    match event {
        Event::Rule => true,
        Event::Start(tag) => !matches!(
            tag.to_end(),
            TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image
        ),
        _ => false,
    }
}
