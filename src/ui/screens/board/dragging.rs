//! A card that is dropped on a column goes there, as with its key.

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::layout::{Position, Rect};

use super::columns::Board;
use super::{BoardScreen, move_card};
use crate::domain::{ItemRef, Right, Snapshot, StoryKey};
use crate::ui::hits::{Hits, Spot, Target};
use crate::ui::screens::View;
use crate::ui::screens::dragging::{Drags, Held, Landing, mark_line};
use crate::ui::screens::words::denied;
use crate::ui::text::clean;

const NOWHERE: &str = "Drop it on a column. Esc cancels.";

/// Where each column can say that a card would go there.
pub(super) type Rules = RefCell<Vec<(usize, Rect)>>;

impl Drags for BoardScreen {
    fn hold(&self, held: Option<Held>) {
        self.held.replace(held);
    }

    fn has(&self, key: &StoryKey, s: &Snapshot) -> bool {
        let board = Board::new(s, &self.filter);
        self.instead_of(&board, s).is_none() && board.place_of(key).is_some()
    }

    fn landing(&self, held: &Held, hits: &Hits, s: &Snapshot) -> Landing {
        let board = Board::new(s, &self.filter);
        let from = board.place_of(&held.key);
        let to = column_at(&board, held.at, hits);
        let (Some((from, _)), Some(to)) = (from, to) else {
            return Landing::Nothing(NOWHERE.into());
        };
        let name = clean(board.columns[to].name);
        if from == to {
            return Landing::Nothing(format!("It's in {name} already."));
        }
        if let Some(why) = denied(s, Right::Move, std::slice::from_ref(&held.key)) {
            return Landing::Refused(why);
        }
        match move_card(&board, Some(&held.key), Some(to)) {
            Some(action) => {
                let story = clean(&held.key.0);
                Landing::Sends(action, format!("{story} goes to {name}."))
            }
            None => Landing::Refused(format!("No card can go to {name}.")),
        }
    }
}

impl BoardScreen {
    /// Call this once everything else is drawn.
    pub(super) fn mark_target(&self, frame: &mut Frame, view: &View, board: &Board, rules: Rules) {
        let held = self.held.borrow();
        let Some(held) = held.as_ref() else {
            return;
        };
        let landing = self.landing(held, view.hits, view.snapshot);
        let to = column_at(board, held.at, view.hits);
        let Some((goes, to)) = landing.mark().zip(to) else {
            return;
        };
        for (_, rule) in rules.into_inner().into_iter().filter(|(at, _)| *at == to) {
            mark_line(frame, rule, goes, view.theme);
        }
    }
}

/// The column that has this place, or that the hint there leads to.
fn column_at(board: &Board, at: Position, hits: &Hits) -> Option<usize> {
    let Target::Spot(spot) = hits.at(at)?.target else {
        return None;
    };
    let spot = match spot {
        Spot::Near(spot) => *spot,
        spot => spot,
    };
    match spot {
        Spot::Column(id) => board.find(&id),
        Spot::Item(ItemRef::Story(key)) => board.place_of(&key).map(|(column, _)| column),
        _ => None,
    }
}
