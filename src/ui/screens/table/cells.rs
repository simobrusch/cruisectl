//! The cells of a table and the width of its columns.

use ratatui::text::Span;

use super::{Column, MIN_TITLE};
use crate::ui::text::{fit, width, wrap};

/// The cells of one row as those of several, with nothing cut.
pub fn wrapped(cells: Vec<Span<'static>>, widths: &[usize]) -> Vec<Vec<Span<'static>>> {
    let cells = cells.into_iter().zip(widths);
    let columns: Vec<Vec<String>> = cells
        .map(|(cell, limit)| {
            if width(&cell.content) <= *limit {
                vec![cell.content.into_owned()]
            } else {
                wrap(&cell.content, *limit)
            }
        })
        .collect();
    let height = columns.iter().map(Vec::len).max().unwrap_or(1);
    let part = |index: usize| {
        let texts = columns.iter().map(|lines| lines.get(index).cloned());
        texts
            .map(|text| Span::raw(text.unwrap_or_default()))
            .collect()
    };
    (0..height).map(part).collect()
}

pub fn pad_left(text: &str, columns: usize) -> String {
    let fitted = fit(text, columns);
    " ".repeat(columns.saturating_sub(width(&fitted))) + &fitted
}

/// As wide as the content, but together at most `room`. Titles give way first,
/// then whichever column is the widest.
pub fn widths(
    columns: &[Column],
    rows: impl Iterator<Item = Vec<Span<'static>>>,
    room: usize,
    gap: usize,
) -> Vec<usize> {
    let mut widths = vec![0; columns.len()];
    for row in rows {
        for (widest, cell) in widths.iter_mut().zip(row) {
            *widest = width(&cell.content).min(room).max(*widest);
        }
    }
    let used = widths.iter().filter(|width| **width > 0).count();
    let room = room.saturating_sub(gap * used.saturating_sub(1));
    while widths.iter().sum::<usize>() > room {
        let title = (0..widths.len())
            .find(|index| columns[*index] == Column::Title && widths[*index] > MIN_TITLE);
        let widest = title.or_else(|| (0..widths.len()).max_by_key(|index| widths[*index]));
        match widest {
            Some(index) if widths[index] > 1 => widths[index] -= 1,
            _ => break,
        }
    }
    widths
}
