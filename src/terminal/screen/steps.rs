//! What a program wants during an update, until it is known whether the end of
//! the update has arrived too.

use crate::terminal::filter::{Order, Piece};

pub(super) enum Step {
    Safe(Vec<u8>),
    Accent(char),
    Order(Order),
    Answer(&'static str),
}

#[derive(Default)]
pub(super) struct Steps(Vec<Step>);

impl Steps {
    pub(super) fn push(&mut self, step: Step) {
        self.0.push(step);
    }
}

impl IntoIterator for Steps {
    type Item = Step;
    type IntoIter = std::vec::IntoIter<Step>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl From<Piece<'_>> for Step {
    fn from(piece: Piece<'_>) -> Self {
        match piece {
            Piece::Safe(bytes) => Self::Safe(bytes.to_vec()),
            Piece::Accent(accent) => Self::Accent(accent),
            Piece::Order(order) => Self::Order(order),
        }
    }
}
