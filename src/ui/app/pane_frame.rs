//! Draws the open terminal with a line above it that says where the keys go.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;
use uuid::Uuid;

use super::App;
use super::hints::Hint;
use super::pane_input::DEAD;
use crate::ui::Cmd;
use crate::ui::hits::{Pane as Area, Target};
use crate::ui::pane::Pane;
use crate::ui::screens::{needs_user, session_mark};
use crate::ui::text::{plain, width};

/// How `Ctrl+\` is shown as long as it waits for the next key.
pub(super) const HELD: &str = "Ctrl+\\";

/// What the title depends on besides the pane.
pub(super) struct Head {
    pub is_focused: bool,
    /// Whether there is no other pane and no other tab.
    pub is_alone: bool,
    pub is_narrow: bool,
    /// The number of the pane and of all, if some are out of view.
    pub hidden: Option<(usize, usize)>,
}

impl App {
    /// The whole width belongs to the program.
    pub(super) fn draw_pane(&self, frame: &mut Frame, body: Rect, pane: &Pane, is_focused: bool) {
        // The question lies in front.
        let is_active = is_focused && self.dialog().is_none() && self.prompt.is_none();
        pane.draw(frame, body, self.theme, is_active, self.covered.get());
        if let Some(session) = pane.session() {
            self.hits.add(body, Target::Pane(Area::Session(session)));
        }
        if pane.has_view() {
            return;
        }
        if pane.has_ended() {
            frame.render_widget(Span::styled(DEAD, self.theme.dim()), body);
        } else {
            self.draw_waiting(frame, body);
        }
    }

    pub(super) fn draw_waiting(&self, frame: &mut Frame, body: Rect) {
        let text = "Waiting for the program...";
        frame.render_widget(Span::styled(text, self.theme.dim()), body);
    }

    /// What comes before the name: where the keys go, and what the user should
    /// see first.
    pub(super) fn first_parts(&self, head: &Head, pane: Option<&Pane>) -> Vec<Span<'static>> {
        let mode = match pane {
            Some(pane) if pane.has_ended() => Some(Span::styled(
                "ENDED",
                self.theme.warning().bold().reversed(),
            )),
            Some(_) if head.is_focused && self.is_typing() => {
                let text = match self.panes.recipients().len() {
                    0 | 1 => "TYPING".into(),
                    count => format!("TYPING IN {count} SESSIONS"),
                };
                Some(Span::styled(text, self.theme.typing()))
            }
            _ if head.is_focused => {
                let text = if head.is_narrow { "NAV" } else { "NAVIGATION" };
                Some(Span::styled(text, self.theme.selected()))
            }
            _ => None,
        };
        let hidden = head.hidden.map(|(place, all)| {
            let text = format!("{place} of {all} panes");
            Span::styled(text, self.theme.warning())
        });
        mode.into_iter().chain(hidden).collect()
    }

    /// Whether it was chosen for typing into several at once.
    fn choice(&self, session: Uuid, is_focused: bool) -> Option<Span<'static>> {
        let together = &self.panes.together;
        if !together.has(session) {
            return None;
        }
        let gets_keys = self.is_typing() && self.panes.recipients().contains(&session);
        if gets_keys && together.is_on() {
            return (!is_focused).then(|| Span::styled("TYPING TOO", self.theme.typing()));
        }
        let text = if together.is_on() {
            "TOGETHER"
        } else {
            "CHOSEN"
        };
        Some(Span::styled(text, self.theme.key().reversed()))
    }

    pub(super) fn head_of(&self, pane: &Pane, head: &Head) -> Vec<Span<'static>> {
        let session = pane.session();
        let named = session.and_then(|id| self.session_name(id));
        let mut parts = self.first_parts(head, Some(pane));
        if !head.is_alone && named.as_ref().is_some_and(|(_, state)| needs_user(state)) {
            let style = self.theme.warning().bold().reversed();
            parts.push(Span::styled("NEEDS YOU", style));
        }
        parts.extend(session.and_then(|id| self.choice(id, head.is_focused)));
        match named {
            Some((_, state)) => {
                let name = session.map_or_else(String::new, |id| self.short_name(id));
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
        let notes = notes.iter().map(|note| plain(note));
        parts.extend(notes.map(|note| Span::styled(note, self.theme.warning())));
        // The program chooses it, so it must not look like one of our marks.
        let title = plain(&pane.view().title).replace('"', "'");
        let title = title.trim();
        if width(title) > 0 {
            parts.push(Span::styled(format!("\"{title}\""), self.theme.dim()));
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
