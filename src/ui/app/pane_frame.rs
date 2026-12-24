//! Draws the open terminal with a line above it that says where the keys go.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;

use super::App;
use super::hints::Hint;
use crate::ui::Cmd;
use crate::ui::hits::{Pane as Area, Target};
use crate::ui::pane::Pane;
use crate::ui::pane::look::draw_head;
use crate::ui::screens::session_mark;
use crate::ui::text::{clean, width};

/// How `Ctrl+\` is shown as long as it waits for the next key.
pub(super) const HELD: &str = "Ctrl+\\";

impl App {
    /// The whole width belongs to the program.
    pub(super) fn draw_pane(&self, frame: &mut Frame, head: Rect, body: Rect, pane: &Pane) {
        let parts = self.head_of(pane);
        draw_head(frame.buffer_mut(), head, self.theme, parts);
        // The question lies in front.
        let is_active = self.dialog().is_none() && self.prompt.is_none();
        pane.draw(frame, body, self.theme, is_active);
        if let Some(session) = pane.session() {
            self.hits.add(body, Target::Pane(Area::Session(session)));
        }
        if !pane.has_view() {
            let text = "Waiting for the program...";
            frame.render_widget(Span::styled(text, self.theme.dim()), body);
        }
    }

    fn head_of(&self, pane: &Pane) -> Vec<Span<'static>> {
        let mode = if pane.has_ended() {
            Span::styled("ENDED", self.theme.warning().bold().reversed())
        } else if self.is_typing() {
            Span::styled("TYPING", self.theme.typing())
        } else {
            Span::styled("NAVIGATION", self.theme.selected())
        };
        let session = pane.session();
        let named = session.and_then(|id| self.session_name(id));
        let mut parts = vec![mode];
        match named {
            Some((name, state)) => {
                parts.push(Span::styled(name, self.theme.title()));
                parts.push(session_mark(state, self.theme).span());
            }
            None => parts.push(Span::styled("new shell", self.theme.title())),
        }
        if let Some(below) = pane.below() {
            let text = match below {
                0 => "standing still".into(),
                1 => "1 line below".into(),
                lines => format!("{lines} lines below"),
            };
            parts.push(Span::styled(text, self.theme.warning()));
        }
        let notes = session.map_or(&[][..], |id| self.session_notes(id));
        let notes = notes.iter().map(|note| clean(note));
        parts.extend(notes.map(|note| Span::styled(note, self.theme.warning())));
        let title = clean(&pane.view().title);
        if width(title.trim()) > 0 {
            parts.push(Span::styled(title, self.theme.dim()));
        }
        parts
    }

    /// The only hint while typing, which is also the way out for the mouse.
    pub(super) fn typing_hints(&self) -> Vec<Hint> {
        let leave = |keys: &str, what| Hint::new(keys, what, Target::Cmd(Cmd::LeaveTyping));
        if self.is_pane_dead() {
            return vec![leave("Esc", "Stop typing")];
        }
        vec![leave(&self.panes.way_out.shown(), "Stop typing")]
    }

    /// What works in a terminal in navigation mode, the most useful first.
    pub(super) fn pane_hints(&self, pane: &Pane) -> Vec<Hint> {
        let runs = !self.is_pane_dead();
        let id = pane.session();
        let is_agent = id.is_some_and(|id| self.has_story(id));
        let all = [
            (Cmd::Type, "Type", runs),
            (Cmd::Back, "Back", true),
            (Cmd::Filter, "Search", true),
            (Cmd::Select, "Select", true),
            (Cmd::SelectLines, "Lines", true),
            (Cmd::Copy, "Copy", true),
            (Cmd::HalfUp, "Up", true),
            (Cmd::HalfDown, "Down", pane.is_reading()),
            (Cmd::Bottom, "Newest", pane.is_reading()),
            (Cmd::Browser, "Open the link", true),
            (Cmd::Story, "Story", is_agent),
            (Cmd::Stop, "Stop", runs),
            (Cmd::Reload, "Reset", runs),
        ];
        let works = all.into_iter().filter(|(.., works)| *works);
        let hint = |(cmd, what, _)| {
            let keys = self.keys_for(cmd)?;
            Some(Hint::new(keys, what, Target::Cmd(cmd)))
        };
        works.filter_map(hint).collect()
    }
}
