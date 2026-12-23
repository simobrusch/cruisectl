//! What the lines of the history take.

use std::sync::Arc;

use alacritty_terminal::term::cell::Cell;

use crate::terminal::Size;

/// About how many bytes a cell takes for itself.
pub(super) const CELL: usize = size_of::<Cell>();
/// And more if it has accents or a color for its underline.
pub(super) const EXTRA: usize = 120;
/// Or a link, with the texts that the emulator keeps for it.
pub(super) const LINK: usize = 360;
/// A cell with more than a character takes at least this many bytes of output.
pub(super) const OUTPUT_PER_EXTRA: usize = 10;

/// So many lines that even empty ones stay within the budget.
pub(super) fn max_lines(size: Size, scrollback: usize, budget: usize) -> usize {
    scrollback.min(budget / (usize::from(size.columns) * CELL))
}

/// Cells can share what they have more.
pub(super) fn bytes(cells: &[Cell]) -> usize {
    let mut before = None;
    let mut extras = 0;
    for cell in cells {
        let Some(extra) = &cell.extra else {
            continue;
        };
        if !before.is_some_and(|before| Arc::ptr_eq(before, extra)) {
            let has_link = cell.hyperlink().is_some();
            extras += if has_link { LINK } else { EXTRA };
        }
        before = Some(extra);
    }
    cells.len() * CELL + extras
}
