//! Wraps text with several styles between its words.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use super::doc::{Doc, Join, Link, Links};
use crate::ui::text::{clean, width};

/// What stands before the first row of a text and before the others.
#[derive(Debug, Clone, Default)]
pub struct Lead {
    pub first: Vec<Span<'static>>,
    pub others: Vec<Span<'static>>,
}

impl Lead {
    pub fn width(&self) -> usize {
        columns(&self.first).max(columns(&self.others))
    }

    /// With more text behind it: `first` once, and `others` before every
    /// further row.
    #[must_use]
    pub fn and(&self, first: Span<'static>, others: Span<'static>) -> Self {
        let with = |start: &[Span<'static>], end| [start, &[end]].concat();
        Self {
            first: with(&self.first, first),
            others: with(&self.others, others),
        }
    }
}

fn columns(spans: &[Span]) -> usize {
    spans.iter().map(|span| width(&span.content)).sum()
}

/// A text that looks the same everywhere and leads to one place, if any.
#[derive(Debug, Clone, Default)]
pub struct Piece {
    pub text: String,
    pub style: Style,
    pub link: Option<Link>,
}

impl Piece {
    pub fn new(text: impl Into<String>, style: Style) -> Self {
        Self {
            text: text.into(),
            style,
            link: None,
        }
    }
}

/// Letters without a space between them, in one or more styles.
struct Word<'a> {
    /// Each with the piece that it is from. A copy of that for every word would
    /// take time with the square of a long text.
    pieces: Vec<(String, &'a Piece)>,
    /// Where the space before it is from.
    space: &'a Piece,
}

/// Writes the text with its own line breaks. `limit` is for the whole row.
pub fn flow(doc: &mut Doc, lead: &Lead, text: &[Piece], limit: usize) {
    let mut row = Row::new(lead, limit);
    for (number, words) in lines(text).into_iter().enumerate() {
        if number > 0 {
            row.end(doc, Join::None);
        }
        for word in words {
            row.word(doc, word);
        }
    }
    row.end(doc, Join::None);
}

/// The words of every line.
fn lines(text: &[Piece]) -> Vec<Vec<Word<'_>>> {
    let mut lines = vec![Vec::new()];
    let Some(mut space) = text.first() else {
        return lines;
    };
    // Whether the next letter belongs to the last word.
    let mut in_word = false;
    for whole in text {
        for (number, part) in whole.text.replace("\r\n", "\n").split('\n').enumerate() {
            if number > 0 {
                lines.push(Vec::new());
                in_word = false;
            }
            let part = clean(part);
            for piece in part.split_inclusive(' ') {
                let letters = piece.trim_matches(char::is_whitespace);
                if piece.starts_with(char::is_whitespace) {
                    in_word = false;
                    space = whole;
                }
                if !letters.is_empty() {
                    let Some(words) = lines.last_mut() else {
                        continue;
                    };
                    if !in_word {
                        words.push(Word {
                            pieces: Vec::new(),
                            space,
                        });
                    }
                    if let Some(word) = words.last_mut() {
                        word.pieces.push((letters.into(), whole));
                    }
                    in_word = true;
                }
                if piece.ends_with(char::is_whitespace) {
                    in_word = false;
                    space = whole;
                }
            }
        }
    }
    lines
}

/// The row that is being filled.
struct Row<'a> {
    lead: &'a Lead,
    room: usize,
    is_first: bool,
    /// How this row goes on from the one above.
    join: Join,
    spans: Vec<Span<'static>>,
    /// In columns behind the lead.
    links: Links,
    used: usize,
}

impl<'a> Row<'a> {
    fn new(lead: &'a Lead, limit: usize) -> Self {
        Self {
            lead,
            room: limit.saturating_sub(lead.width()).max(1),
            is_first: true,
            join: Join::None,
            spans: Vec::new(),
            links: Vec::new(),
            used: 0,
        }
    }

    fn word(&mut self, doc: &mut Doc, word: Word) {
        let columns: usize = word.pieces.iter().map(|(text, _)| width(text)).sum();
        if self.used > 0 && self.used + 1 + columns > self.room {
            self.end(doc, Join::Space);
        } else if self.used > 0 {
            self.put(" ", word.space);
        }
        for (text, piece) in word.pieces {
            if self.used + width(&text) <= self.room {
                self.put(&text, piece);
                continue;
            }
            for letter in text.graphemes(true) {
                if self.used > 0 && self.used + width(letter) > self.room {
                    self.end(doc, Join::Direct);
                }
                self.put(letter, piece);
            }
        }
    }

    /// Writes a text with the look and the link of the piece.
    fn put(&mut self, text: &str, piece: &Piece) {
        let start = self.used;
        self.used += width(text);
        if let Some(link) = &piece.link {
            let last = self.links.last_mut();
            match last.filter(|(columns, known)| columns.end == start && known == link) {
                Some((columns, _)) => columns.end = self.used,
                None => self.links.push((start..self.used, link.clone())),
            }
        }
        let last = self.spans.last_mut();
        match last.filter(|last| last.style == piece.style) {
            Some(last) => last.content.to_mut().push_str(text),
            None => self.spans.push(Span::styled(text.to_string(), piece.style)),
        }
    }

    /// Writes the row; `next` is how the one below it goes on.
    fn end(&mut self, doc: &mut Doc, next: Join) {
        let lead = if std::mem::take(&mut self.is_first) {
            &self.lead.first
        } else {
            &self.lead.others
        };
        let indent = columns(lead);
        let bytes = lead.iter().map(|span| span.content.len()).sum();
        let text = std::mem::take(&mut self.spans);
        let line: Line = lead.iter().cloned().chain(text).collect();
        doc.push(line, bytes, std::mem::replace(&mut self.join, next));
        doc.link(shifted(std::mem::take(&mut self.links), indent));
        self.used = 0;
    }
}

/// The same links so many columns further to the right.
pub fn shifted(links: Links, by: usize) -> Links {
    let links = links.into_iter();
    links
        .map(|(columns, link)| (columns.start + by..columns.end + by, link))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::ui::theme::Theme;

    fn rows(text: &[(&str, Style)], limit: usize) -> Vec<(String, Join)> {
        let mut doc = Doc::new(80, Theme::default());
        let lead = Lead::default().and(Span::raw("- "), Span::raw("  "));
        let text: Vec<_> = text.iter().map(|(text, s)| Piece::new(*text, *s)).collect();
        flow(&mut doc, &lead, &text, limit);
        let rows = doc.rows.iter();
        rows.map(|row| (row.line.to_string(), row.join)).collect()
    }

    #[test]
    fn words_stay_whole_across_styles() {
        let bold = Style::new().bold();
        let text = [("one t", Style::new()), ("wo", bold), (", three", bold)];

        let expected = [("- one two,", Join::None), ("  three", Join::Space)];
        let expected = expected.map(|(text, join)| (text.to_string(), join));
        assert_eq!(rows(&text, 12), expected);
    }

    #[test]
    fn long_words_are_broken_and_own_line_breaks_stay() {
        let text = [("abcdefg  h\n\n日本語", Style::new())];

        let expected = [
            ("- abcd", Join::None),
            ("  efg", Join::Direct),
            ("  h", Join::Space),
            ("  ", Join::None),
            ("  日本", Join::None),
            ("  語", Join::Direct),
        ];
        let expected = expected.map(|(text, join)| (text.to_string(), join));
        assert_eq!(rows(&text, 6), expected);
    }

    #[test]
    fn a_style_ends_with_its_words() {
        let mut doc = Doc::new(80, Theme::default());
        let bold = Style::new().bold();
        let text = [Piece::new("a b", bold), Piece::new(" c", Style::new())];
        flow(&mut doc, &Lead::default(), &text, 80);

        let line = &doc.rows[0].line;
        assert_eq!(line.spans, [Span::styled("a b", bold), Span::raw(" c")]);
    }

    #[test]
    fn a_space_looks_like_the_text_that_it_is_from() {
        let mut doc = Doc::new(80, Theme::default());
        let bold = Style::new().bold();
        let text = [
            Piece::new("a", Style::new()),
            Piece::new(" b ", bold),
            Piece::new("c d", Style::new()),
        ];
        flow(&mut doc, &Lead::default(), &text, 80);

        let expected = [Span::raw("a"), Span::styled(" b ", bold), Span::raw("c d")];
        assert_eq!(doc.rows[0].line.spans, expected);
    }

    /// It took a minute when every word had a copy of the whole text.
    #[test]
    fn a_very_long_paragraph_does_not_take_long() {
        let started = Instant::now();
        let mut doc = Doc::new(80, Theme::default());
        let text = [Piece::new("abc ".repeat(1 << 19), Style::new())];
        flow(&mut doc, &Lead::default(), &text, 80);

        assert_eq!(doc.rows.len(), (1 << 19) / 20 + 1);
        let took = started.elapsed();
        assert!(took < Duration::from_secs(15), "{took:?}");
    }

    #[test]
    fn a_link_keeps_its_columns() {
        let link = |name: &str| Link::Web(name.into());
        let piece = |text, name: &str| Piece {
            link: Some(link(name)),
            ..Piece::new(text, Style::new())
        };
        let text = [
            Piece::new("日本 ", Style::new()),
            piece("one two", "a"),
            piece(" (a)", "a"),
            piece("x", "b"),
        ];
        let mut doc = Doc::new(80, Theme::default());
        let lead = Lead::default().and(Span::raw("- "), Span::raw("  "));
        flow(&mut doc, &lead, &text, 14);

        assert_eq!(doc.rows[0].line.to_string(), "- 日本 one two");
        assert_eq!(doc.rows[0].links, [(7..14, link("a"))]);
        assert_eq!(doc.rows[1].links, [(2..5, link("a")), (5..6, link("b"))]);
    }
}
