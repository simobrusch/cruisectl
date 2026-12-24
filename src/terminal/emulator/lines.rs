//! Every line has a number that stays the same while it moves up, so that lines
//! from different moments can be put together.
//!
//! The emulator doesn't tell how far the lines have moved. So before it gets
//! output, the newest line of the history gets a mark, and then we look where
//! that is.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;

use super::{Emulator, config, max_lines};
use crate::terminal::Size;
use crate::terminal::view::Page;

/// Says nothing in the first column, and no program can write into the history.
const MARK: Flags = Flags::WRAPLINE;
/// For the rows of one page, as JSON.
const MAX_PAGE: usize = 3 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct Count {
    /// The number of the first line of the program's screen. It is above those
    /// of all lines of the history.
    first: u64,
    /// What was there before the output, until it is counted.
    before: Option<Before>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    /// The history had no line.
    Empty,
    Marked,
    /// The lines were wrapped anew.
    Wrapped,
}

fn long(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

/// The line that is so many lines above the screen, from 1.
fn above(distance: usize) -> Line {
    Line(-i32::try_from(distance).unwrap_or(i32::MAX))
}

impl Emulator {
    pub(in crate::terminal) fn first(&self) -> u64 {
        self.count.first
    }

    /// Before output. While a program is on the alternate screen, the mark stays.
    pub(in crate::terminal) fn mark(&mut self) {
        if self.count.before.is_some() {
            return;
        }
        let before = if self.history_len() == 0 {
            Before::Empty
        } else {
            let newest = &mut self.term.grid_mut()[above(1)];
            newest[Column(0)].flags.insert(MARK);
            Before::Marked
        };
        self.count.before = Some(before);
    }

    /// After output, and before anything drops lines.
    pub(in crate::terminal) fn count(&mut self) {
        if self.is_alternate() {
            return;
        }
        let all = self.history_len();
        let moved = match self.count.before.take() {
            None => Some(0),
            Some(Before::Empty) if all < self.max_lines() || all == 0 => Some(all),
            Some(Before::Marked) => self.take_mark(all),
            Some(Before::Empty) => None,
            Some(Before::Wrapped) => {
                self.sweep();
                None
            }
        };
        match moved {
            Some(moved) => self.count.first += long(moved),
            None => self.count_anew(all),
        }
    }

    fn take_mark(&mut self, all: usize) -> Option<usize> {
        let grid = self.term.grid();
        let is_marked = |line: &usize| grid[above(*line)][Column(0)].flags.contains(MARK);
        let Some(place) = (1..=all).find(is_marked) else {
            self.sweep();
            return None;
        };
        let line = &mut self.term.grid_mut()[above(place)];
        line[Column(0)].flags.remove(MARK);
        Some(place - 1)
    }

    /// A window that changed meanwhile can have moved the mark anywhere.
    fn sweep(&mut self) {
        let last = self.term.last_column();
        let grid = self.term.grid_mut();
        for line in grid.topmost_line().0..=grid.bottommost_line().0 {
            let row = &grid[Line(line)][..last];
            let marked = row.iter().position(|cell| cell.flags.contains(MARK));
            if let Some(column) = marked {
                grid[Line(line)][Column(column)].flags.remove(MARK);
            }
        }
    }

    /// No line that is there now gets a number that another one had.
    fn count_anew(&mut self, all: usize) {
        self.count.first += long(self.term.grid().screen_lines() + all);
    }

    /// Another width wraps the lines anew, so they are others than before.
    pub(in crate::terminal) fn resize(&mut self, size: Size) {
        let rows = self.term.screen_lines();
        let is_as_wide = usize::from(size.columns) == self.term.columns();
        // The rows get longer first, so there have to be fewer already.
        let limit = max_lines(size, self.scrollback, self.budget);
        let least = limit.min(self.max_lines());
        // Room for those that leave the screen, to see how many there are.
        self.term.set_options(config(least));
        let before = self.history_len();
        self.term
            .set_options(config(least + rows.max(size.rows.into())));
        self.term.resize(super::Cells(size));
        let after = self.history_len();
        self.term.set_options(config(limit));
        if !is_as_wide {
            self.count.first += long(rows);
            self.count.before = Some(Before::Wrapped);
            self.count();
        } else if !self.is_alternate() {
            self.count.first = (self.count.first + long(after)).saturating_sub(long(before));
        }
        self.grown = self.budget;
        self.trim_history();
    }

    /// Up to `count` lines with numbers below `before`, the newest of them. There
    /// may be fewer, because a page has a limit. After a window got higher, some
    /// of them are on the screen.
    pub(in crate::terminal) fn history(&self, before: u64, count: usize) -> Page {
        let start = self.count.first.saturating_sub(long(self.history_len()));
        let end = before.min(self.count.first + long(self.term.screen_lines()));
        let mut rows = Vec::new();
        let mut size = 0;
        let is_there = !self.is_alternate() && start < end;
        let numbers = (start..end).rev().take(if is_there { count } else { 0 });
        for number in numbers {
            let line = i128::from(number) - i128::from(self.count.first);
            let line = i32::try_from(line).unwrap_or(i32::MIN);
            let Some(row) = self.row(line, 0..self.term.columns()) else {
                break;
            };
            size += row.size();
            if size > MAX_PAGE && !rows.is_empty() {
                break;
            }
            rows.push(row);
        }
        rows.reverse();
        let first = end - long(rows.len());
        Page {
            first,
            more: is_there && first > start,
            links: self.links.of(&rows),
            rows,
        }
    }
}
