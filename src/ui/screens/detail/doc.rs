//! The text of a tab as rows that fit the width.

use std::collections::HashMap;
use std::ops::Range;

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use super::shorten::{Long, fit_line, fit_with};
use crate::domain::{BAR, StoryKey, quoted};
use crate::ui::hits::RowId;
use crate::ui::text::{clean, pad, width, wrap, wrap_quoted};
use crate::ui::theme::Theme;

/// Longer lines of prose are hard to read.
pub const MAX_PROSE: usize = 100;
/// The columns of a label.
pub const LABEL: usize = 14;
/// Between two texts of a row.
pub const GAP: &str = "   ";
/// A tab character in code. `clean` would leave a single space.
const TAB: &str = "    ";

/// How a row goes on from the one above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    /// Not at all.
    None,
    /// The text was broken at a space.
    Space,
    /// The text was broken anywhere.
    Direct,
}

/// Where a click on a text leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// An address from outside.
    Web(String),
    Story(StoryKey),
}

/// The columns of a row that are a link.
pub type Links = Vec<(Range<usize>, Link)>;

/// What a row of the changes stands for. The numbers are places in the lists of
/// [`Changes`](crate::domain::Changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    /// A file in the list at the top.
    Listed(usize),
    /// The name of a file above its lines.
    File(usize),
    /// A line of a file.
    Line {
        file: usize,
        hunk: usize,
        line: usize,
    },
}

#[derive(Debug, Clone)]
pub struct Row {
    pub line: Line<'static>,
    /// The bytes of the indentation, which is not part of the text.
    pub lead: usize,
    pub join: Join,
    /// What is missing, if the row was too long.
    pub cut: Option<Cut>,
    /// The first line of a change.
    pub starts_change: bool,
    pub about: Option<About>,
    /// Which part of the text it belongs to.
    pub part: String,
    pub links: Links,
}

/// A `…` stands for the hidden bytes of the whole text.
#[derive(Debug, Clone)]
pub struct Cut {
    pub text: String,
    pub hidden: Range<usize>,
}

/// Rows in named parts. The names help to find a place again in newer data.
#[derive(Debug)]
pub struct Doc {
    pub rows: Vec<Row>,
    pub theme: Theme,
    /// Whether the end is the interesting place, as in a terminal.
    pub follows: bool,
    pub width: usize,
    part: String,
    /// The first row of every part. Looking for it takes long in long texts.
    starts: HashMap<String, usize>,
}

impl Doc {
    pub fn new(width: usize, theme: Theme) -> Self {
        Self {
            rows: Vec::new(),
            theme,
            follows: false,
            width,
            part: String::new(),
            starts: HashMap::new(),
        }
    }

    /// The following rows belong to the part with this name.
    pub fn part(&mut self, name: impl Into<String>) {
        self.part = name.into();
    }

    /// A row that is cut at its end if it is too long.
    pub fn line(&mut self, spans: Vec<Span<'static>>) {
        let (line, cut) = fit_line(spans, self.width);
        self.push_cut(line, cut);
    }

    /// A row where one text gives way, so that the others stay whole.
    pub fn line_with(&mut self, before: Vec<Span<'static>>, long: Long, after: Vec<Span<'static>>) {
        let (line, cut) = fit_with(before, long, after, self.width);
        self.push_cut(line, cut);
    }

    fn push_cut(&mut self, line: Line<'static>, cut: Option<Cut>) {
        self.push(line, 0, Join::None);
        if let Some(row) = self.rows.last_mut() {
            row.cut = cut;
        }
    }

    /// An empty row, but never at the start and never two in a row.
    pub fn gap(&mut self) {
        if self.rows.last().is_some_and(|row| row.line.width() > 0) {
            self.push(Line::default(), 0, Join::None);
        }
    }

    pub fn heading(&mut self, text: &str, note: &str) {
        let title = Span::styled(text.to_string(), self.theme.title());
        let note = (!note.is_empty()).then(|| self.dim(format!("  {note}")));
        self.line([title].into_iter().chain(note).collect());
    }

    pub fn note(&mut self, text: &str) {
        self.line(vec![self.dim(text)]);
    }

    /// A note that goes on in the next row if it is too long.
    pub fn prose_note(&mut self, text: &str) {
        self.wrapped(Span::raw(""), text, self.theme.dim());
    }

    /// A label with its value.
    pub fn field(&mut self, label: &str, value: Vec<Span<'static>>) {
        let label = self.dim(pad(label, LABEL));
        self.line([label].into_iter().chain(value).collect());
    }

    /// A label with a long text and what must stay whole behind it.
    pub fn field_with(&mut self, label: &str, long: Long, after: Vec<Span<'static>>) {
        let label = self.dim(pad(label, LABEL));
        self.line_with(vec![label], long, after);
    }

    /// A label with several values, on as many rows as they need.
    pub fn field_list(&mut self, label: &str, values: Vec<Span<'static>>) {
        let mut row = vec![self.dim(pad(label, LABEL))];
        let mut used = LABEL;
        for value in values {
            let columns = width(&value.content);
            if row.len() > 1 && used + GAP.len() + columns > self.width {
                let next = vec![Span::raw(" ".repeat(LABEL))];
                self.line(std::mem::replace(&mut row, next));
                used = LABEL;
            }
            if row.len() > 1 {
                row.push(Span::raw(GAP));
                used += GAP.len();
            }
            row.push(value);
            used += columns;
        }
        self.line(row);
    }

    /// A label with a text over several rows.
    pub fn long_field(&mut self, label: &str, text: &str, style: Style) {
        let label = self.dim(pad(label, LABEL));
        self.wrapped(label, text, style);
    }

    /// Prose from outside, wrapped between words. Its own line breaks stay.
    pub fn prose(&mut self, indent: usize, text: &str) {
        for line in text.trim_end().lines() {
            if line.trim().is_empty() {
                self.gap();
            } else {
                self.wrapped(Span::raw(" ".repeat(indent)), line, Style::new());
            }
        }
    }

    /// Prose that somebody else wrote, with a bar before each row, so that nothing in it can
    /// pass for a part of the page.
    pub fn quoted(&mut self, indent: usize, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let lead = " ".repeat(indent);
        let limit = self.width.min(MAX_PROSE).saturating_sub(indent);
        for line in quoted(text).lines() {
            let rows = wrap_quoted(&clean(line), limit.max(1 + width(BAR)));
            for (index, row) in rows.iter().enumerate() {
                let text = row.strip_prefix(BAR).unwrap_or_default().to_owned();
                let lead = self.dim(format!("{lead}{BAR}"));
                let bytes = lead.content.len();
                let join = if index == 0 { Join::None } else { Join::Space };
                self.push(Line::from(vec![lead, Span::raw(text)]), bytes, join);
            }
        }
    }

    /// One paragraph that starts behind `lead`.
    pub fn wrapped(&mut self, lead: Span<'static>, text: &str, style: Style) {
        let indent = lead.width();
        let limit = self.width.min(MAX_PROSE).saturating_sub(indent);
        let mut lead = Some(lead);
        for text in wrap(&clean(text), limit.max(1)) {
            let join = if lead.is_some() {
                Join::None
            } else {
                Join::Space
            };
            let start = lead.take().unwrap_or_else(|| Span::raw(" ".repeat(indent)));
            let bytes = start.content.len();
            let line = Line::from(vec![start, Span::styled(text, style)]);
            self.push(line, bytes, join);
        }
    }

    /// Recorded output or a log: every line as it is, with its spaces.
    pub fn recorded(&mut self, indent: usize, text: &str, style: Style) {
        self.recorded_behind(&Span::raw(" ".repeat(indent)), text, style);
    }

    /// The same with this before each row.
    pub fn recorded_behind(&mut self, lead: &Span<'static>, text: &str, style: Style) {
        let limit = self.width.saturating_sub(lead.width()).max(1);
        for line in text.trim_end().lines() {
            for (index, piece) in pieces(&code(line), limit).into_iter().enumerate() {
                let join = if index == 0 { Join::None } else { Join::Direct };
                let line = vec![lead.clone(), Span::styled(piece, style)];
                self.push(Line::from(line), lead.content.len(), join);
            }
        }
    }

    /// Drops empty rows at the end.
    pub fn trim_end(&mut self) {
        while self.rows.last().is_some_and(|row| row.line.width() == 0) {
            self.rows.pop();
        }
    }

    pub fn dim(&self, text: impl Into<String>) -> Span<'static> {
        Span::styled(text.into(), self.theme.dim())
    }

    /// A row whose first `lead` bytes are not part of the text.
    pub fn push(&mut self, line: Line<'static>, lead: usize, join: Join) {
        if !self.starts.contains_key(&self.part) {
            self.starts.insert(self.part.clone(), self.rows.len());
        }
        self.rows.push(Row {
            line,
            lead,
            join,
            cut: None,
            starts_change: false,
            about: None,
            part: self.part.clone(),
            links: Vec::new(),
        });
    }

    /// Says what the last row stands for.
    pub fn about(&mut self, about: About) {
        if let Some(row) = self.rows.last_mut() {
            row.about = Some(about);
        }
    }

    /// Whoever looks for a part with this name finds the last row, because the part isn't
    /// shown.
    pub fn stands_for(&mut self, part: String) {
        if let Some(last) = self.rows.len().checked_sub(1) {
            self.starts.entry(part).or_insert(last);
        }
    }

    /// Makes parts of the last row links.
    pub fn link(&mut self, links: Links) {
        if let Some(row) = self.rows.last_mut() {
            row.links = links;
        }
    }

    /// The first row of a part.
    pub fn start(&self, part: &str) -> Option<usize> {
        let start = self.starts.get(part).copied();
        // The end can be gone, see `trim_end`.
        start.filter(|start| *start < self.rows.len())
    }

    /// Describes the row so that a click finds the same one in newer data.
    pub fn row_id(&self, index: usize) -> Option<RowId> {
        let row = self.rows.get(index)?;
        let start = self.start(&row.part)?;
        Some(RowId {
            part: row.part.clone(),
            offset: index.saturating_sub(start),
            text: row.line.to_string(),
        })
    }

    /// The row, if it still says the same at the same place.
    pub fn find(&self, id: &RowId) -> Option<usize> {
        let start = self.start(&id.part)?;
        let index = start + id.offset;
        let row = self.rows.get(index)?;
        (row.part == id.part && row.line.to_string() == id.text).then_some(index)
    }
}

/// A line of code or output, cleaned and with room for its tabs.
pub fn code(line: &str) -> String {
    clean(&line.replace('\t', TAB))
}

/// Something red without shouting, for whole lines.
pub fn removed(theme: Theme) -> Style {
    theme.danger().not_bold()
}

/// The text in pieces of at most `limit` columns, at least one.
pub fn pieces(text: &str, limit: usize) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let columns = width(grapheme);
        if used + columns > limit && used > 0 {
            pieces.push(String::new());
            used = 0;
        }
        used += columns;
        if let Some(piece) = pieces.last_mut() {
            piece.push_str(grapheme);
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(doc: &Doc) -> Vec<String> {
        doc.rows.iter().map(|row| row.line.to_string()).collect()
    }

    #[test]
    fn output_keeps_its_spaces_when_it_is_broken() {
        let mut doc = Doc::new(6, Theme::default());
        doc.recorded(1, "  ab cd\n\n日本語\n", Style::new());

        assert_eq!(texts(&doc), ["   ab ", " cd", " ", " 日本", " 語"]);
    }

    #[test]
    fn prose_has_no_double_gaps() {
        let mut doc = Doc::new(20, Theme::default());
        doc.gap();
        doc.prose(2, "one\n\n\ntwo\n\n");
        doc.gap();
        doc.gap();

        assert_eq!(texts(&doc), ["  one", "", "  two", ""]);
    }
}
