//! Opens terminals in the panes, and tells the engine about them.

use std::path::PathBuf;

use jiff::Timestamp;
use uuid::Uuid;

use super::dialogs::Dialog;
use super::pane_input::NO_STORY;
use super::panes::{LIST, Outer};
use super::{App, Effect, Engine, Note, names};
use crate::domain::{ItemRef, Session, SessionState};
use crate::protocol::ToEngine;
use crate::terminal::{Colors, CursorShape};
use crate::ui::layout::Shows;
use crate::ui::pane::Pane;
use crate::ui::pane::way_out::WayOut;
use crate::ui::screens::detail::Detail;
use crate::ui::screens::story_of_session;
use crate::ui::text::fit;
use crate::ui::{Cmd, ScreenId};

/// The columns for a name with a number in a title.
const OWN_NAME: usize = 20;
/// The same in a message, which has one row.
const IN_MESSAGE: usize = 28;
/// It has no name before it is in a snapshot.
pub(super) const NEW_SHELL: &str = "the new shell";

impl App {
    #[must_use]
    pub fn with_outer(mut self, outer: Outer) -> Self {
        self.panes.outer = outer;
        self
    }

    /// The key that leads out of a terminal.
    #[must_use]
    pub fn with_way_out(mut self, way_out: WayOut) -> Self {
        self.panes.way_out = way_out;
        self
    }

    /// Where shells can start: in the folder of a repo, or else at home.
    #[must_use]
    pub fn with_folders(mut self, folders: Vec<PathBuf>, home: PathBuf) -> Self {
        self.panes.folders = folders;
        self.panes.home = home;
        self
    }

    /// Whether the ends of clicks and drags are of use.
    pub fn wants_drags(&self) -> bool {
        self.panes.is_shown || self.carry.is_some()
    }

    /// Whether the pointer has something since the button went down.
    pub fn is_holding(&self) -> bool {
        self.panes.drag.is_some() || self.carry.is_some()
    }

    /// The shape of the cursor and whether it blinks, if a program has it.
    pub fn cursor_shape(&self) -> Option<(CursorShape, bool)> {
        let pane = self.panes.open().filter(|_| self.is_typing());
        pane?.cursor_shape()
    }

    /// The user went to another window, or came back.
    pub fn on_focus(&mut self, has_focus: bool) {
        self.panes.is_away = !has_focus;
        if !has_focus {
            self.end_drag();
        }
    }

    /// Whether keys go to a program. The question about a paste interrupts that,
    /// since the user has just asked for it.
    pub(super) fn is_typing(&self) -> bool {
        let pane = self.panes.open();
        pane.is_some_and(Pane::is_typing)
            && self.help.is_none()
            && self.prompt.is_none()
            && !self.dialogs.front().is_some_and(Dialog::is_about_paste)
    }

    /// The question that is on the screen. While typing, it waits.
    pub(super) fn dialog(&self) -> Option<&Dialog> {
        self.dialogs.front().filter(|_| !self.is_typing())
    }

    /// Whether typing leads nowhere because nobody is there any more.
    pub(super) fn is_pane_dead(&self) -> bool {
        let has_ended = self.panes.open().is_some_and(Pane::has_ended);
        has_ended || self.engine != Engine::Connected
    }

    pub(super) fn tell_panes(&mut self, now: Timestamp) -> Vec<Effect> {
        let copied = self.panes.to_copy.take().map(Effect::Copy);
        self.panes.settle();
        self.know_panes();
        self.panes.fit();
        self.check_together();
        let told = self.tell_engine(now);
        let mut notices = self.panes.terminals().filter_map(Pane::take_notice);
        if let Some(notice) = notices.next() {
            self.messages.inform(notice);
        }
        copied.into_iter().chain(told).collect()
    }

    fn tell_engine(&mut self, now: Timestamp) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            return Vec::new();
        }
        let mut told = Vec::new();
        let in_view = self.panes.in_view();
        let colors = &self.panes.outer.colors;
        // Not before they are of use: an engine of another version gets nothing
        // that it may not know.
        if !in_view.is_empty()
            && !std::mem::replace(&mut self.panes.told_colors, true)
            && *colors != Colors::default()
        {
            told.push(ToEngine::Colors(colors.clone()));
        }
        let closed = self.panes.to_close.drain(..);
        told.extend(closed.map(|session| ToEngine::Close { session }));
        let focused = self.panes.open().and_then(Pane::session);
        let has_focus = !self.panes.is_away && self.is_typing();
        for (session, _) in in_view {
            if let Some(pane) = self.panes.of(session) {
                told.extend(pane.on_tick(has_focus && focused == Some(session), now));
            }
        }
        told.into_iter().map(Effect::Send).collect()
    }

    /// With the connection, the engine forgets what this client had open.
    pub(super) fn lose_panes(&mut self) {
        self.panes.told_colors = false;
        self.panes.to_close.clear();
        self.panes.pasted.forget();
        self.panes.terminals().for_each(Pane::on_lost);
        self.panes.lose_starting();
        self.end_together();
    }

    /// Opens the terminal of a session in the pane with the focus.
    pub(super) fn open_pane(&mut self, session: Uuid, is_typing: bool) {
        self.go_to_agents();
        self.show_in_pane(self.shows_of(session));
        if let Some(pane) = self.panes.open_mut().filter(|_| is_typing) {
            pane.begin_typing();
        }
        self.follow_typing();
    }

    pub(super) fn shows_of(&self, session: Uuid) -> Shows {
        let mut shells = self.snapshot.iter().flat_map(|s| &s.shells);
        if shells.any(|shell| shell.id == session) {
            Shows::Shell(session)
        } else {
            Shows::Session(session)
        }
    }

    /// Asks in which folder if there are several.
    pub(super) fn open_shell(&mut self) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        match &self.panes.folders[..] {
            [] => self.start_shell(self.panes.home.clone()),
            [folder] => self.start_shell(folder.clone()),
            _ => {
                self.ask_for_folder();
                Vec::new()
            }
        }
    }

    pub(super) fn start_shell(&mut self, folder: PathBuf) -> Vec<Effect> {
        self.go_to_agents();
        self.show_in_pane(LIST);
        self.last_ask += 1;
        let (ask, size) = (self.last_ask, self.panes.size());
        self.panes.start(ask);
        self.follow_typing();
        self.dispatch(vec![Effect::Send(ToEngine::StartShell {
            ask,
            folder,
            size,
        })])
    }

    fn agent(&self, id: Uuid) -> Option<&Session> {
        let mut sessions = self.snapshot.as_ref()?.sessions.iter();
        sessions.find(|session| session.id == id)
    }

    /// The story of an agent, at a tab. `None` if there is none.
    pub(super) fn story_of(&self, session: Uuid, tab: Option<Cmd>) -> Option<Detail> {
        let snapshot = self.snapshot.as_ref()?;
        let item: ItemRef = story_of_session(self.agent(session)?, snapshot)?;
        let mut detail = Detail::open(&item, snapshot).ok()?;
        if let Some(tab) = tab {
            detail.on_cmd(tab, snapshot);
        }
        Some(detail)
    }

    /// The session that the keys are for: the open one, or the one in the list.
    pub(super) fn current_session(&self) -> Option<Uuid> {
        if let Some(pane) = self.panes.open() {
            return pane.session();
        }
        let has_list = self.detail.is_none() && !self.awaits_story();
        let page = self.pages.get(self.open).filter(|_| has_list);
        page?.screen.session(self.snapshot.as_ref()?)
    }

    pub(super) fn has_list_of_sessions(&self) -> bool {
        let page = self.pages.get(self.open);
        self.detail.is_none() && page.is_some_and(|page| page.id == ScreenId::Agents)
    }

    pub(super) fn has_story(&self, session: Uuid) -> bool {
        let both = self.agent(session).zip(self.snapshot.as_ref());
        both.is_some_and(|(agent, snapshot)| story_of_session(agent, snapshot).is_some())
    }

    pub(super) fn show_story(&mut self, session: Uuid) {
        match self.story_of(session, None) {
            Some(detail) if self.panes.is_shown => self.put_story(self.panes.focused(), detail),
            Some(detail) => {
                self.leave_stories();
                self.detail = Some(detail);
            }
            None => self.messages.inform(NO_STORY),
        }
    }

    /// What the user calls it, and its state.
    pub(super) fn session_name(&self, id: Uuid) -> Option<(String, &SessionState)> {
        let snapshot = self.snapshot.as_ref()?;
        if let Some(agent) = self.agent(id) {
            let name = names::of_agent(agent, snapshot);
            return Some((self.names.with_number(id, &name), &agent.state));
        }
        let shell = snapshot.shells.iter().find(|shell| shell.id == id)?;
        let name = names::of_shell(shell);
        Some((self.names.with_number(id, &name), &shell.state))
    }

    /// For a title, where a number at the end of a long name would be cut off.
    pub(super) fn short_name(&self, id: Uuid) -> String {
        let name = self.name_of(id);
        let Some(number) = self.names.number(id).map(|number| format!(" {number}")) else {
            return name;
        };
        cut_before(&name, &number, OWN_NAME)
    }

    /// For a message, where what happened stands behind the name.
    pub(super) fn name_in_message(&self, id: Uuid) -> Option<String> {
        let (name, _) = self.session_name(id)?;
        let number = self.names.number(id).map(|number| format!(" {number}"));
        Some(cut_before(&name, &number.unwrap_or_default(), IN_MESSAGE))
    }

    /// The same, also for a new shell that the snapshot doesn't have yet.
    pub(super) fn current_name(&self, id: Uuid) -> Option<String> {
        let named = self.session_name(id).map(|(name, _)| name);
        named.or_else(|| self.panes.is_new(id).then(|| NEW_SHELL.into()))
    }

    /// The same, for any session.
    pub(super) fn name_of(&self, id: Uuid) -> String {
        let named = self.current_name(id);
        named.unwrap_or_else(|| "a session".into())
    }

    /// What the engine has to say about a session.
    pub(super) fn session_notes(&self, id: Uuid) -> &[String] {
        let Some(snapshot) = &self.snapshot else {
            return &[];
        };
        if let Some(agent) = self.agent(id) {
            return &agent.notes;
        }
        let shell = snapshot.shells.iter().find(|shell| shell.id == id);
        shell.map_or(&[], |shell| &shell.notes)
    }
}

/// The name with its number, which is never cut.
fn cut_before(name: &str, number: &str, limit: usize) -> String {
    let own = name.strip_suffix(number).unwrap_or(name);
    format!("{}{number}", fit(own, limit))
}
