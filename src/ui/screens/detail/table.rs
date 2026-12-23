//! Tables that fit the width.

use ratatui::text::Span;

use super::doc::{Doc, Join, Links, Row};
use super::flow::{Lead, Piece, flow, shifted};
use crate::ui::text::{clean, width};

const BORDER: &str = " │ ";
const CROSSING: &str = "─┼─";
/// Narrower columns can't be read.
const LEAST: usize = 8;

/// The text of a cell with its styles.
pub type Cell = Vec<Piece>;

/// Draws the rows. The first one gets a line below it, because it mostly holds
/// the names. A table with too many columns becomes a list of its cells.
pub fn draw(doc: &mut Doc, lead: &Lead, rows: &[Vec<Cell>]) {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if count == 0 {
        return;
    }
    let borders = BORDER_WIDTH * (count - 1);
    let room = doc.width.saturating_sub(lead.width() + borders);
    if room / count < LEAST {
        return as_list(doc, lead, rows);
    }
    let widths = share(room, &natural_widths(rows, count));
    let cells: Vec<Vec<Vec<Row>>> = rows.iter().map(|row| wrapped(doc, row, &widths)).collect();
    // Without lines, nobody could tell which rows belong together.
    let is_wrapped = cells.iter().flatten().any(|cell| cell.len() > 1);
    let last = cells.len() - 1;
    for (number, row) in cells.into_iter().enumerate() {
        draw_row(doc, lead, &row, &widths);
        if number < last && (number == 0 || is_wrapped) {
            let parts: Vec<String> = widths.iter().map(|width| "─".repeat(*width)).collect();
            let line = doc.dim(parts.join(CROSSING));
            push(doc, lead, vec![line], Vec::new());
        }
    }
}

const BORDER_WIDTH: usize = 3;

/// The columns that each column needs for its longest line.
fn natural_widths(rows: &[Vec<Cell>], count: usize) -> Vec<usize> {
    let cell_width = |cell: &Cell| {
        let text: String = cell.iter().map(|piece| piece.text.as_str()).collect();
        let lines = text.split('\n').map(|line| width(&clean(line)));
        lines.max().unwrap_or(0)
    };
    let widest = |column: usize| {
        let cells = rows.iter().filter_map(|row| row.get(column));
        cells.map(cell_width).max().unwrap_or(0).max(1)
    };
    (0..count).map(widest).collect()
}

/// Gives every column what it needs, or an equal part of what the smaller ones
/// leave.
fn share(room: usize, needs: &[usize]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..needs.len()).collect();
    order.sort_by_key(|column| needs[*column]);
    let mut widths = needs.to_vec();
    let mut left = room;
    for (done, column) in order.into_iter().enumerate() {
        let part = left / (needs.len() - done);
        widths[column] = needs[column].min(part).max(1);
        left -= widths[column].min(left);
    }
    widths
}

/// The lines of each cell. Missing cells have none.
fn wrapped(doc: &Doc, row: &[Cell], widths: &[usize]) -> Vec<Vec<Row>> {
    let cells = widths.iter().enumerate().map(|(column, width)| {
        let mut cell = Doc::new(*width, doc.theme);
        if let Some(text) = row.get(column) {
            flow(&mut cell, &Lead::default(), text, *width);
        }
        cell.rows
    });
    cells.collect()
}

fn draw_row(doc: &mut Doc, lead: &Lead, cells: &[Vec<Row>], widths: &[usize]) {
    let height = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
    for y in 0..height {
        let (mut spans, mut links) = (Vec::new(), Vec::new());
        let mut start = 0;
        for (column, (cell, width)) in cells.iter().zip(widths).enumerate() {
            if column > 0 {
                spans.push(doc.dim(BORDER));
            }
            let row = cell.get(y);
            let line = row.map(|row| row.line.clone()).unwrap_or_default();
            let here = row.map(|row| row.links.clone()).unwrap_or_default();
            links.extend(shifted(here, start));
            start += width + BORDER_WIDTH;
            let missing = width.saturating_sub(line.width());
            spans.extend(line.spans);
            if column + 1 < widths.len() {
                spans.push(Span::raw(" ".repeat(missing)));
            }
        }
        push(doc, lead, spans, links);
    }
}

/// `links` are in columns behind the lead.
fn push(doc: &mut Doc, lead: &Lead, spans: Vec<Span<'static>>, links: Links) {
    let bytes = lead.others.iter().map(|span| span.content.len()).sum();
    let line = lead.others.iter().cloned().chain(spans).collect();
    doc.push(line, bytes, Join::None);
    let indent = lead.others.iter().map(Span::width).sum();
    doc.link(shifted(links, indent));
}

fn as_list(doc: &mut Doc, lead: &Lead, rows: &[Vec<Cell>]) {
    for (number, row) in rows.iter().enumerate() {
        if number > 0 {
            push(doc, lead, Vec::new(), Vec::new());
        }
        let bar = doc.dim("│ ");
        let lead = lead.and(bar.clone(), bar);
        let filled = row.iter().filter(|cell| !cell.is_empty());
        filled.for_each(|cell| flow(doc, &lead, cell, doc.width));
    }
}

#[cfg(test)]
mod tests {
    use ratatui::style::Style;

    use super::*;
    use crate::ui::theme::Theme;

    fn drawn(width: usize, rows: &[&[&str]]) -> Vec<String> {
        let cell = |text: &&str| vec![Piece::new(*text, Style::new())];
        let rows: Vec<Vec<Cell>> = rows
            .iter()
            .map(|row| row.iter().map(cell).collect())
            .collect();
        let mut doc = Doc::new(width, Theme::default());
        draw(&mut doc, &Lead::default(), &rows);
        doc.rows.iter().map(|row| row.line.to_string()).collect()
    }

    #[test]
    fn small_columns_keep_their_width_and_large_ones_share_the_rest() {
        let rows = drawn(
            24,
            &[&["Try", "What happens"], &["1", "a wait of 5 minutes"]],
        );

        let expected = [
            "Try │ What happens",
            "────┼───────────────────",
            "1   │ a wait of 5",
            "    │ minutes",
        ];
        assert_eq!(rows[0], expected[0]);
        assert_eq!(rows[2..], expected[2..]);
        assert_eq!(width(&rows[1]), 24);
    }

    #[test]
    fn a_short_row_has_empty_cells() {
        let rows = drawn(40, &[&["a", "b", "c"], &["d"]]);

        assert_eq!(rows, ["a │ b │ c", "──┼───┼──", "d │   │ "]);
    }

    #[test]
    fn too_many_columns_become_a_list() {
        let rows = drawn(20, &[&["a", "b", "c"], &["d", "", "f"]]);

        assert_eq!(rows, ["│ a", "│ b", "│ c", "", "│ d", "│ ", "│ f"]);
    }
}
