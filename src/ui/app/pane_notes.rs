//! What there is to know about a session, below its terminal. The title has no room for
//! it, and commands and folders only help in one piece.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::{Clear, Paragraph};
use uuid::Uuid;

use super::App;
use super::panes::Panes;
use crate::domain::{SessionState, Snapshot};
use crate::ui::layout::{Placed, Tabs};
use crate::ui::text::{cut_rows, fit, plain, width, wrap};

/// Rows of a program that has ended, which nobody needs to work with.
const LEAST_ENDED: u16 = 3;
/// Where the list has all notes.
const REST: &str = " More in :agents";

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Notes {
    texts: Vec<String>,
    is_over: bool,
}

impl Notes {
    fn new(state: &SessionState, notes: &[String]) -> Self {
        let why = match state {
            SessionState::Failed(why) => Some(why),
            _ => None,
        };
        let texts = why.into_iter().chain(notes).map(|text| plain(text));
        Self {
            texts: texts.filter(|text| !text.trim().is_empty()).collect(),
            is_over: state.is_over(),
        }
    }

    /// As many as there is room for beside the program. `room` is for both.
    fn rows(&self, room: Rect) -> Vec<String> {
        let columns = usize::from(room.width.saturating_sub(2));
        if !self.is_over {
            return self.one_row(columns).into_iter().collect();
        }
        let most = room.height.saturating_sub(LEAST_ENDED);
        let rows = self.texts.iter().flat_map(|text| wrap(text, columns));
        cut_rows(rows.collect(), most.into(), columns)
    }

    /// Whoever works with the program needs its room, and what a folder lacks stays true for
    /// good.
    fn one_row(&self, columns: usize) -> Option<String> {
        let all = self.texts.join(" ");
        if width(&all) > columns {
            // The number shows that there is another one.
            let count = match self.texts.len() {
                1 => String::new(),
                count => format!("{count} notes: "),
            };
            let room = columns.saturating_sub(width(REST));
            return Some(fit(&(count + &all), room) + REST);
        }
        Some(all).filter(|all| !all.is_empty())
    }
}

impl App {
    pub(super) fn follow_notes(&mut self) {
        let of = |snapshot: &Snapshot| {
            let agents = snapshot.sessions.iter();
            let agents = agents.map(|x| (x.id, Notes::new(&x.state, &x.notes)));
            let shells = snapshot.shells.iter();
            let shells = shells.map(|x| (x.id, Notes::new(&x.state, &x.notes)));
            agents
                .chain(shells)
                .filter(|(_, notes)| !notes.texts.is_empty())
                .collect()
        };
        self.panes.notes = self.snapshot.as_ref().map(of).unwrap_or_default();
    }

    pub(super) fn draw_notes(&self, frame: &mut Frame, placed: &Placed, session: Uuid) {
        let area = below(placed);
        let Some(notes) = self.panes.notes.get(&session).filter(|_| !area.is_empty()) else {
            return;
        };
        let room = Rect {
            height: placed.inner.height + area.height,
            ..placed.inner
        };
        let rows = notes.rows(room).into_iter();
        let rows: Vec<_> = rows.map(|row| Line::raw(format!(" {row}"))).collect();
        frame.render_widget(Clear, area);
        frame.render_widget(Paragraph::new(rows).style(self.theme.warning()), area);
    }
}

impl Panes {
    /// Takes the rows for the notes from the program.
    pub(super) fn make_room(&self, tabs: &Tabs, placed: &mut Placed) {
        let session = self.session_of_pane(tabs, placed.pane);
        let notes = session.and_then(|session| self.notes.get(&session));
        let rows = notes.map_or(0, |notes| notes.rows(placed.inner).len());
        placed.inner.height -= u16::try_from(rows).unwrap_or(0);
    }
}

/// Between the program and the end of the pane.
fn below(placed: &Placed) -> Rect {
    let top = placed.inner.bottom();
    Rect {
        y: top,
        height: placed.area.bottom() - top,
        ..placed.inner
    }
}
