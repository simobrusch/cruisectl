//! Finding a text in the rows of a tab.

use std::ops::Range;

use super::doc::{Cut, Doc, Join, Row};
use crate::ui::text::width;

/// The part of a match in one row, in bytes of the drawn text.
#[derive(Debug, PartialEq, Eq)]
pub struct Match {
    pub row: usize,
    pub bytes: Range<usize>,
    /// Whether the match starts here and not in a row above.
    pub is_start: bool,
}

/// Every match, whether upper or lower case. A match over the end of a wrapped
/// row has a piece in each row; one in the cut part of a row covers its `…`.
pub fn find(doc: &Doc, query: &str) -> Vec<Match> {
    let query: Vec<char> = query.to_lowercase().chars().collect();
    let mut found = Vec::new();
    let mut first = 0;
    while first < doc.rows.len() {
        let next = doc.rows[first + 1..]
            .iter()
            .take_while(|row| row.join != Join::None);
        let last = first + next.count();
        found.extend(find_in(doc, first..last + 1, &query));
        first = last + 1;
    }
    found
}

/// The rows where matches start, each once.
pub fn starts(matches: &[Match]) -> Vec<usize> {
    let starts = matches.iter().filter(|found| found.is_start);
    let mut rows: Vec<usize> = starts.map(|found| found.row).collect();
    rows.dedup();
    rows
}

/// Looks through rows that are one text.
fn find_in(doc: &Doc, rows: Range<usize>, query: &[char]) -> Vec<Match> {
    let mut text = String::new();
    // Each row with the place of its text in the whole.
    let mut places = Vec::new();
    for row in rows {
        let content = &doc.rows[row];
        if content.join == Join::Space {
            text.push(' ');
        }
        let start = text.len();
        match &content.cut {
            Some(cut) => text.push_str(&cut.text),
            None => text.push_str(&content.line.to_string()[content.lead..]),
        }
        places.push((row, start..text.len()));
    }
    let mut found = Vec::new();
    // Matches and rows are both in order, so rows before a match are done with.
    let mut first = 0;
    for whole in occurrences(&text, query) {
        while places
            .get(first)
            .is_some_and(|(_, place)| place.end <= whole.start)
        {
            first += 1;
        }
        let touched = places[first..].iter();
        for (row, place) in touched.take_while(|(_, place)| place.start < whole.end) {
            let start = whole.start.max(place.start);
            let end = whole.end.min(place.end);
            found.push(Match {
                row: *row,
                bytes: in_row(&doc.rows[*row], start - place.start..end - place.start),
                is_start: start == whole.start,
            });
        }
    }
    // Many matches in a hidden text are all drawn as the same `…`.
    found.dedup();
    found
}

/// Where a part of the whole text is drawn.
fn in_row(row: &Row, bytes: Range<usize>) -> Range<usize> {
    let Some(Cut { hidden, .. }) = &row.cut else {
        return bytes.start + row.lead..bytes.end + row.lead;
    };
    let mark = hidden.start..hidden.start + "…".len();
    let start = match bytes.start {
        at if at < hidden.end => at.min(mark.start),
        at => at - hidden.end + mark.end,
    };
    let end = match bytes.end {
        at if at <= hidden.start => at,
        at if at < hidden.end => mark.end,
        at => at - hidden.end + mark.end,
    };
    start..end
}

fn occurrences(text: &str, query: &[char]) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    // A character can have several in lower case.
    let letters: Vec<(char, Range<usize>)> = text
        .char_indices()
        .flat_map(|(at, c)| c.to_lowercase().map(move |c2| (c2, at..at + c.len_utf8())))
        .collect();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(window) = letters.get(at..at + query.len()) {
        if window.iter().map(|(c, _)| c).eq(query) {
            found.push(window[0].1.start..window[query.len() - 1].1.end);
            at += query.len();
        } else {
            at += 1;
        }
    }
    found
}

impl Match {
    /// The first column and the number of columns.
    pub fn columns(&self, doc: &Doc) -> (usize, usize) {
        let drawn = doc.rows[self.row].line.to_string();
        let before = width(&drawn[..self.bytes.start]);
        (before, width(&drawn[self.bytes.clone()]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::Theme;
    use ratatui::style::Style;
    use ratatui::text::Span;

    #[test]
    fn letters_of_any_width_and_case_are_found() {
        let mut doc = Doc::new(40, Theme::default());
        doc.line(vec![Span::raw("日本 ÄPFEL İx äpfel")]);

        let found = find(&doc, "äpfel");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].columns(&doc), (5, 5));
        assert_eq!(starts(&find(&doc, "äpfel")), [0]);
        assert_eq!(starts(&find(&doc, "x")), [0]);
        assert!(starts(&find(&doc, "")).is_empty());
    }

    #[test]
    fn a_match_can_go_over_the_end_of_a_broken_line() {
        let mut doc = Doc::new(6, Theme::default());
        doc.recorded(2, "abcdef", Style::new());

        let piece = |row, bytes, is_start| Match {
            row,
            bytes,
            is_start,
        };
        let pieces = [piece(0, 5..6, true), piece(1, 2..3, false)];
        assert_eq!(find(&doc, "de"), pieces);
        assert_eq!(starts(&find(&doc, "de")), [0]);
        assert_eq!(find(&doc, "ab"), [piece(0, 2..4, true)]);
    }
}
