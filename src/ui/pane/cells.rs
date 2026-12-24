//! The columns of a row, and the text between two of them.

use crate::terminal::Row;

/// A character with its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell<'a> {
    pub text: &'a str,
    pub column: u16,
    pub width: u16,
    /// The number of its link.
    pub link: Option<u32>,
}

pub fn cells(row: &Row) -> impl Iterator<Item = Cell<'_>> {
    let mut next = 0;
    let all = row
        .runs
        .iter()
        .flat_map(|run| run.cells().map(|cell| (cell, run.link)));
    all.map(move |((text, width), link)| {
        let column = next;
        next += width;
        Cell {
            text,
            column,
            width,
            link,
        }
    })
}

/// The character that covers the column, also if it is its second half.
pub fn cell_at(row: &Row, column: u16) -> Option<Cell<'_>> {
    cells(row).find(|cell| (cell.column..cell.column + cell.width).contains(&column))
}

/// The text from one column to another, both included.
pub fn text_between(row: &Row, first: u16, last: u16) -> String {
    let inside = cells(row).filter(|cell| cell.column + cell.width > first && cell.column <= last);
    inside.map(|cell| cell.text).collect()
}

/// The columns, end excluded, where the row has this text. Case counts only if
/// the text has a capital letter, as with Neovim's `smartcase`.
pub fn find(row: &Row, wanted: &str) -> Vec<(u16, u16)> {
    if wanted.is_empty() {
        return Vec::new();
    }
    let counts_case = wanted.chars().any(char::is_uppercase);
    let folded = |text: &str| {
        if counts_case {
            text.to_string()
        } else {
            text.to_lowercase()
        }
    };
    let wanted = folded(wanted);
    let mut text = String::new();
    // For each byte of the text, the columns of its character.
    let mut places = Vec::new();
    for cell in cells(row) {
        text.push_str(&folded(cell.text));
        places.resize(text.len(), (cell.column, cell.column + cell.width));
    }
    let found = text.match_indices(&wanted);
    let columns = found.map(|(start, found)| (places[start].0, places[start + found.len() - 1].1));
    columns.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::Run;

    fn row(text: &str) -> Row {
        let run = Run {
            text: text.into(),
            ..Run::default()
        };
        Row {
            runs: vec![run],
            wraps: false,
        }
    }

    #[test]
    fn a_wide_character_has_two_columns() {
        let row = row("a日b");
        let columns: Vec<_> = cells(&row).map(|cell| (cell.text, cell.column)).collect();

        assert_eq!(columns, [("a", 0), ("日", 1), ("b", 3)]);
        assert_eq!(cell_at(&row, 2).map(|cell| cell.text), Some("日"));
        assert_eq!(cell_at(&row, 4), None);
        assert_eq!(text_between(&row, 2, 3), "日b");
    }

    #[test]
    fn a_search_tells_the_columns() {
        assert_eq!(find(&row("a日Error error"), "error"), [(3, 8), (9, 14)]);
        assert_eq!(find(&row("a日Error error"), "Error"), [(3, 8)]);
        assert_eq!(find(&row("İstanbul x"), "x"), [(9, 10)]);
        assert!(find(&row("abc"), "").is_empty());
    }
}
