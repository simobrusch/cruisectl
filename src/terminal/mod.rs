//! The screen of a program that runs in a terminal of ours.
//!
//! [`Screen`] turns what the program writes into rows of checked text, and
//! [`encode_key`], [`encode_paste`] and [`encode_mouse`] turn what the user
//! does into bytes for the program. Nothing that a program writes is passed on
//! as it is: a filter takes its output apart and lets only known sequences of
//! a limited size through to the emulator.
//!
//! The types of the emulator stay in here, because they change often.

mod address;
mod answers;
mod cells;
mod effects;
mod emulator;
mod filter;
mod focus;
mod keyboard;
mod keys;
mod links;
mod mouse;
mod packed;
mod paste;
mod report;
mod rows;
mod screen;
mod view;

use serde::{Deserialize, Serialize};

pub use address::link_host;
pub use answers::{Colors, Rgb};
pub use effects::Effect;
pub use focus::encode_focus;
pub use keys::{Held, Key, KeyName, Press, encode_key};
pub use links::Addresses;
pub use mouse::{Button, MouseAction, MouseInput, encode_mouse};
pub use paste::{MAX_PASTE, Paste, encode_paste, shown_paste};
pub use report::{Blocked, Report, Status};
pub use rows::{Color, Marks, Row, Run, Style, Underline};
pub use screen::Screen;
pub use view::{Changes, Cursor, CursorShape, Modes, MouseEvents, MouseFormat, Page, View};

/// The emulator never gets less than this. It would wrap all text again, and
/// most of the history would be gone after a moment in a tiny window.
const SMALLEST: Size = Size {
    columns: 40,
    rows: 4,
};
/// Nor more than this. Each time a program clears its screen, the emulator goes
/// through all of it.
const LARGEST: Size = Size {
    columns: 500,
    rows: 200,
};

/// How many cells a screen has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
}

impl Size {
    /// The upper end is above any real window. It keeps the messages about a
    /// screen small.
    fn within_limits(self) -> Self {
        Self {
            columns: self.columns.clamp(1, 1_000),
            rows: self.rows.clamp(1, 300),
        }
    }

    /// What the program gets if the user sees this.
    fn for_program(self) -> Self {
        Self {
            columns: self.columns.clamp(SMALLEST.columns, LARGEST.columns),
            rows: self.rows.clamp(SMALLEST.rows, LARGEST.rows),
        }
    }
}
