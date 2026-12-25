//! What a story becomes that the mouse drops somewhere on a screen, and the mark
//! at that place.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::text::Span;

use crate::domain::{Action, Snapshot, StoryKey};
use crate::ui::hits::Hits;
use crate::ui::text::{fit, width};
use crate::ui::theme::Theme;

/// A story that the pointer holds, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub key: StoryKey,
    pub at: Position,
}

/// What a drop does, in words for the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Landing {
    /// Sends what the key for the same change would send.
    Sends(Action, String),
    /// Nothing, for the reason that the key would give.
    Refused(String),
    /// Nothing, and nobody has to be told why after the drop.
    Nothing(String),
}

impl Landing {
    pub fn text(&self) -> &str {
        match self {
            Self::Sends(_, text) | Self::Refused(text) | Self::Nothing(text) => text,
        }
    }

    /// Whether to mark the place, and whether the story can go there.
    pub fn mark(&self) -> Option<bool> {
        match self {
            Self::Sends(..) => Some(true),
            Self::Refused(_) => Some(false),
            Self::Nothing(_) => None,
        }
    }
}

/// A screen whose stories can be dragged. The app follows the pointer, and the
/// screen knows what lies under it.
pub trait Drags {
    /// Marks from now on where this would land, or nothing any more.
    fn hold(&self, held: Option<Held>);

    /// Whether the story is still on this screen.
    fn has(&self, key: &StoryKey, s: &Snapshot) -> bool;

    /// What a drop would do now. `hits` are those of the last frame, so the user
    /// knows the place.
    fn landing(&self, held: &Held, hits: &Hits, s: &Snapshot) -> Landing;

    /// This drop is on its way to the engine.
    fn on_drop(&self, _action: &Action, _s: &Snapshot) {}

    /// How far to scroll to show what is behind the edge at the pointer.
    fn pull(&self, _held: &Held) -> isize {
        0
    }
}

/// Such as ` Here `, for a place whose text may be covered.
pub fn sign(goes: bool, theme: Theme) -> Span<'static> {
    if goes {
        Span::styled(" Here ", theme.selected())
    } else {
        Span::styled(" Not here ", theme.warning())
    }
}

/// Colors the row and covers its end with the sign.
pub fn mark_end(frame: &mut Frame, row: Rect, goes: bool, theme: Theme) {
    let sign = sign(goes, theme);
    let room = cells(width(&sign.content)).min(row.width);
    let style = if goes { theme.key() } else { theme.warning() };
    frame.buffer_mut().set_style(row, style);
    let end = Rect {
        x: row.right() - room,
        width: room,
        ..row
    };
    frame.render_widget(sign, end);
}

/// Turns the row into a line with the sign in it.
pub fn mark_line(frame: &mut Frame, row: Rect, goes: bool, theme: Theme) {
    let (symbol, style) = if goes {
        ("═", theme.key())
    } else {
        ("╌", theme.warning())
    };
    let line = symbol.repeat(usize::from(row.width));
    frame.render_widget(Span::styled(line, style), row);
    let sign = sign(goes, theme);
    let part = Rect {
        x: row.x + 1,
        width: row.width.saturating_sub(2),
        ..row
    };
    let text = fit(&sign.content, usize::from(part.width));
    frame.render_widget(Span::styled(text, sign.style), part.intersection(row));
}

fn cells(count: usize) -> u16 {
    u16::try_from(count).unwrap_or(u16::MAX)
}
