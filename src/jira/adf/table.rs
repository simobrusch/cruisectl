//! The rows of a table in Markdown.

use super::line::normal;
use super::tree::{Inline, Style};

/// How many cells a table may have, counted as its rows times the widest one.
/// Short rows are filled up, so a small text could need a lot of memory. For the
/// same reason, all tables of a text together have no more filled cells.
const MOST_CELLS: usize = 10_000;

pub(super) fn is_too_large(width: usize, rows: usize) -> bool {
    width.saturating_mul(rows) > MOST_CELLS
}

/// The table that is being read.
#[derive(Default)]
pub(super) struct TableReader {
    pub rows: Vec<Vec<Vec<Inline>>>,
    /// From then on nothing is kept, and the table becomes plain text.
    pub too_large: bool,
    /// How many missing cells were filled in, in all tables of the text so far.
    pub filled: usize,
    /// How many unknown placeholders and wide rows stood before it.
    pub before: (usize, usize),
}

impl TableReader {
    pub fn new(before: (usize, usize), filled: usize) -> Self {
        Self {
            filled,
            before,
            ..Self::default()
        }
    }

    fn width(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    pub fn start_row(&mut self) {
        self.too_large |= is_too_large(self.width(), self.rows.len() + 1);
        if !self.too_large {
            self.rows.push(Vec::new());
        }
    }

    pub fn end_head(&mut self) {
        self.too_large |= is_too_large(self.width(), 1);
    }

    pub fn add_cell(&mut self, cell: Vec<Inline>) {
        if let Some(row) = self.rows.last_mut().filter(|_| !self.too_large) {
            row.push(cell);
        }
    }

    /// Markdown drops the cells of a row that go beyond the first row. Here
    /// the last cell takes them as they were typed. Says whether there are any.
    pub fn end_row(&mut self, line: &str) -> bool {
        if self.too_large {
            return false;
        }
        let cells = cells(line);
        self.filled += self.width().saturating_sub(cells.len());
        self.too_large = self.filled > MOST_CELLS;
        let cut: Vec<_> = cells.into_iter().skip(self.width()).collect();
        if cut.is_empty() {
            return false;
        }
        if let Some(cell) = self.rows.last_mut().and_then(|row| row.last_mut()) {
            let cut = cut.iter().map(|cell| cell.trim());
            let cut: Vec<_> = cut.filter(|cell| !cell.is_empty()).collect();
            let rest = format!(" {}", cut.join(" "));
            let words = std::mem::take(cell).into_iter();
            let words = words.chain([Inline::Text(rest, Style::default())]);
            *cell = normal(words.collect());
        }
        true
    }
}

/// The lines of a table without the signs of the quotes around it.
pub(super) fn lines(source: &str) -> impl Iterator<Item = &str> {
    let lines = source.trim_end().split('\n');
    lines.map(|line| line.trim_start_matches([' ', '\t', '>']).trim_end())
}

/// The source of the cells in a line of a table. A sign after a backslash
/// divides nothing, not even in code.
pub(super) fn cells(line: &str) -> Vec<String> {
    let line = line.trim_matches([' ', '\t', '\r']);
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut before = ' ';
    for c in line.chars() {
        match cells.last_mut() {
            Some(cell) if c != '|' => cell.push(c),
            Some(cell) if before == '\\' => {
                cell.pop();
                cell.push(c);
            }
            _ => cells.push(String::new()),
        }
        before = c;
    }
    // The last sign ends the row.
    if before == '|' && cells.last().is_some_and(String::is_empty) {
        cells.pop();
    }
    cells
}
