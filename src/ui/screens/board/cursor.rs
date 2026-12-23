//! The cursor, which belongs to a story and not to a place.

use super::columns::Board;
use crate::domain::StoryKey;
use crate::ui::Cmd;

#[derive(Clone)]
pub(super) struct Cursor {
    pub column: usize,
    /// Finds the column again when others come or go.
    name: String,
    pub row: usize,
    /// The row to return to after a column with fewer cards.
    wanted_row: usize,
    /// `None` in an empty column.
    pub story: Option<StoryKey>,
    /// Whether to leave a column without cards for the nearest one with some.
    seeks_card: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            column: 0,
            name: String::new(),
            row: 0,
            wanted_row: 0,
            story: None,
            seeks_card: true,
        }
    }
}

impl Cursor {
    pub fn seeking(self, seeks_card: bool) -> Self {
        Self { seeks_card, ..self }
    }

    /// The cursor on this board: on its story, or else on the nearest card in
    /// the same column.
    pub fn settled(&self, board: &Board) -> Self {
        let place = self.story.as_ref().and_then(|key| board.place_of(key));
        if let Some((column, row)) = place {
            let stayed = (column, row) == (self.column, self.row);
            let wanted_row = if stayed { self.wanted_row } else { row };
            return self.at(board, column, row, wanted_row);
        }
        let column = self.same_column(board);
        let column = if self.seeks_card {
            nearest_with_cards(board, column)
        } else {
            column
        };
        // An empty column has no row of its own to want.
        let wanted_row = match self.story {
            Some(_) => self.row,
            None => self.wanted_row,
        };
        self.at(board, column, self.row, wanted_row)
    }

    /// The cursor after a command, or `None` if the command does not move it.
    /// The cursor has to be settled.
    pub fn moved(&self, cmd: Cmd, board: &Board, half_page: usize) -> Option<Self> {
        let down = |rows| self.in_row(board, self.row.saturating_add(rows));
        let up = |rows| self.in_row(board, self.row.saturating_sub(rows));
        let moved = match cmd {
            Cmd::MoveLeft => self.in_column(board, self.column.saturating_sub(1)),
            Cmd::MoveRight => self.in_column(board, self.column + 1),
            Cmd::MoveDown => down(1),
            Cmd::MoveUp => up(1),
            Cmd::HalfDown => down(half_page),
            Cmd::HalfUp => up(half_page),
            Cmd::Top => up(usize::MAX),
            Cmd::Bottom => down(usize::MAX),
            _ => return None,
        };
        Some(moved)
    }

    /// The cursor on the next or previous card, whatever its column. The filter
    /// hides everything else, so each card is a match.
    pub fn to_match(&self, cmd: Cmd, board: &Board) -> Option<Self> {
        let step = match cmd {
            Cmd::NextMatch => 1,
            Cmd::PreviousMatch => -1,
            _ => return None,
        };
        let columns = board.columns.iter().enumerate();
        let places =
            columns.flat_map(|(column, x)| (0..x.cards.len()).map(move |row| (column, row)));
        let places: Vec<_> = places.collect();
        let here = (self.column, self.row);
        let target = match places.binary_search(&here) {
            Ok(index) => index.saturating_add_signed(step),
            // In an empty column, the matches are on both sides.
            Err(index) if step > 0 => index,
            Err(index) => index.saturating_sub(1),
        };
        let last = places.len().checked_sub(1)?;
        let (column, row) = places[target.min(last)];
        Some(self.at(board, column, row, row))
    }

    /// The cursor on this card, or `None` if it is gone.
    pub fn on(&self, board: &Board, key: &StoryKey) -> Option<Self> {
        let (column, row) = board.place_of(key)?;
        Some(self.at(board, column, row, row))
    }

    pub fn in_column(&self, board: &Board, column: usize) -> Self {
        let last = board.columns.len().saturating_sub(1);
        self.at(board, column.min(last), self.wanted_row, self.wanted_row)
    }

    pub fn in_row(&self, board: &Board, row: usize) -> Self {
        if self.story.is_none() {
            return self.clone();
        }
        let moved = self.at(board, self.column, row, row);
        Self {
            wanted_row: moved.row,
            ..moved
        }
    }

    /// Takes the last card if the column has no such row.
    fn at(&self, board: &Board, column: usize, row: usize, wanted_row: usize) -> Self {
        let Some(target) = board.columns.get(column) else {
            return Self {
                story: None,
                ..self.clone()
            };
        };
        let row = row.min(target.cards.len().saturating_sub(1));
        Self {
            column,
            name: target.name.to_string(),
            row,
            wanted_row,
            story: target.cards.get(row).map(|story| story.key.clone()),
            seeks_card: self.seeks_card && board.has_no_cards(),
        }
    }

    fn same_column(&self, board: &Board) -> usize {
        let is_same = |index: &usize| {
            let column = board.columns.get(*index);
            column.is_some_and(|column| column.name == self.name)
        };
        let last = board.columns.len().saturating_sub(1);
        // Names can repeat, so the old place comes first.
        Some(self.column)
            .filter(is_same)
            .or_else(|| (0..board.columns.len()).find(is_same))
            .unwrap_or(self.column.min(last))
    }
}

fn nearest_with_cards(board: &Board, column: usize) -> usize {
    let columns = board.columns.iter().enumerate();
    columns
        .filter(|(_, other)| !other.cards.is_empty())
        .map(|(index, _)| index)
        .min_by_key(|index| index.abs_diff(column))
        .unwrap_or(column)
}
