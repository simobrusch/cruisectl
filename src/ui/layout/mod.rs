//! Split windows and tabs, as in Neovim: which pane is where, and what the
//! window commands and the mouse do to that.
//!
//! A [`Tab`] is a tree. Its leaves are panes, its inner nodes are rows and
//! columns with any number of children. Children have weights instead of sizes,
//! so an arrangement survives a change of the window size; [`Tab::place`] turns
//! them into cells. [`Tabs`] holds all tabs and knows what each pane shows.
//!
//! Nothing here changes a value. Every operation gives a new one, which is the
//! same as before if there was nothing to do.
//!
//! # Differences from Neovim
//!
//! - Weights keep the proportions, so the panes inside a row or column that
//!   changes its size all take their part, not only the last one.
//! - If several neighbors are equally long, the last used one gets the focus.
//! - A split always makes the sizes equal in its direction. Neovim does so
//!   only if a single pane next to it in the same split is larger than the
//!   halves.

mod moves;
mod place;
mod ready_made;
mod saved;
mod sizes;
mod tab;
mod tabs;
#[cfg(test)]
mod tests;
mod tree;

use uuid::Uuid;

pub use moves::Zone;
pub use place::{Border, Hit, Layout, Placed, Space};
pub use ready_made::Arrangement;
pub use saved::LoadError;
pub use tab::Tab;
pub use tabs::Tabs;
pub use tree::{Flow, Node, PaneId, Weight};

use super::ScreenId;
use crate::domain::ItemRef;

/// How many rows and columns can lie inside each other.
pub const MAX_DEPTH: usize = 32;
/// How many panes there can be in all tabs together.
pub const MAX_PANES: usize = 256;

/// What a pane shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shows {
    Session(Uuid),
    Shell(Uuid),
    Page(ScreenId),
    Item(ItemRef),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

impl Direction {
    /// The kind of split whose children lie in this direction.
    pub fn flow(self) -> Flow {
        match self {
            Self::Left | Self::Right => Flow::Row,
            Self::Up | Self::Down => Flow::Column,
        }
    }

    fn is_forward(self) -> bool {
        matches!(self, Self::Right | Self::Down)
    }
}
