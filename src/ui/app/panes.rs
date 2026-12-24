//! Terminals on the screen: which one is open, and what the engine says of it.
//!
//! Open terminals lie on the screen of the agents. While the user types in one,
//! nothing else takes a key: questions wait, and the message line says so.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;

use jiff::Timestamp;
use ratatui::layout::Rect;
use uuid::Uuid;

use super::dialogs::Dialog;
use super::pane_input::NO_STORY;
use super::pasted::Pasted;
use super::{App, Effect, Engine, Note};
use crate::domain::{ItemRef, Session, SessionState};
use crate::protocol::ToEngine;
use crate::terminal::{Colors, CursorShape, Size};
use crate::ui::pane::Pane;
use crate::ui::pane::way_out::WayOut;
use crate::ui::screens::detail::Detail;
use crate::ui::screens::story_of_session;
use crate::ui::text::clean;
use crate::ui::{Cmd, ScreenId};

/// Until the first frame has shown how much room there is.
const FIRST_SIZE: Size = Size {
    columns: 80,
    rows: 19,
};

/// What the terminal around us can do and looks like.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outer {
    /// Whether it tells all keys apart, with Kitty's protocol.
    pub has_exact_keys: bool,
    /// For programs that ask.
    pub colors: Colors,
}

#[derive(Default)]
pub(super) struct Panes {
    pub open: Option<Pane>,
    /// Where a pane was or would have been in the last frame.
    pub area: Cell<Rect>,
    pub outer: Outer,
    pub way_out: WayOut,
    /// Whether the user looks at another window.
    pub is_away: bool,
    /// Whether the engine knows the colors.
    told_colors: bool,
    /// The folders of the repos, and the one for a shell without a repo.
    pub folders: Vec<PathBuf>,
    pub home: PathBuf,
    /// Those that the engine still sends views of.
    to_close: Vec<Uuid>,
    /// What the user said about each session that wants the clipboard.
    pub may_copy: HashMap<Uuid, bool>,
    /// The last texts on their way, in case the engine wants to ask about one.
    pub pasted: Pasted,
    /// What a program may put into the clipboard.
    pub to_copy: Option<String>,
}

impl Panes {
    fn size(&self) -> Size {
        let area = self.area.get();
        if area.is_empty() {
            return FIRST_SIZE;
        }
        Size {
            columns: area.width,
            rows: area.height,
        }
    }

    pub fn is_open(&self, session: Uuid) -> bool {
        self.open.as_ref().is_some_and(|pane| pane.is_of(session))
    }

    pub fn of(&mut self, session: Uuid) -> Option<&mut Pane> {
        self.open.as_mut().filter(|pane| pane.is_of(session))
    }

    pub fn close(&mut self) {
        let closed = self.open.take();
        let session = closed.and_then(|pane| pane.session());
        self.to_close.extend(session.filter(|id| !id.is_nil()));
    }

    /// The program is gone. Whoever is typing gets no other screen, or the next
    /// keys would be commands there.
    pub fn end(&mut self) {
        self.open.take_if(|pane| !pane.is_typing());
        if let Some(pane) = &mut self.open {
            pane.on_end();
        }
    }
}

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
        self.panes.open.is_some()
    }

    /// The shape of the cursor and whether it blinks, if a program has it.
    pub fn cursor_shape(&self) -> Option<(CursorShape, bool)> {
        let pane = self.panes.open.as_ref().filter(|_| self.is_typing());
        pane?.cursor_shape()
    }

    /// The user went to another window, or came back.
    pub fn on_focus(&mut self, has_focus: bool) {
        self.panes.is_away = !has_focus;
    }

    /// Whether keys go to a program. The question about a paste interrupts that,
    /// since the user has just asked for it.
    pub(super) fn is_typing(&self) -> bool {
        let pane = self.panes.open.as_ref();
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
        let has_ended = self.panes.open.as_ref().is_some_and(Pane::has_ended);
        has_ended || self.engine != Engine::Connected
    }

    pub(super) fn tell_panes(&mut self, now: Timestamp) -> Vec<Effect> {
        let copied = self.panes.to_copy.take().map(Effect::Copy);
        let told = self.tell_engine(now);
        let notice = self.panes.open.as_mut().and_then(Pane::take_notice);
        if let Some(notice) = notice {
            self.messages.inform(notice);
        }
        copied.into_iter().chain(told).collect()
    }

    fn tell_engine(&mut self, now: Timestamp) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            return Vec::new();
        }
        let mut told = Vec::new();
        let colors = &self.panes.outer.colors;
        // Not before they are of use: an engine of another version gets nothing
        // that it may not know.
        if self.panes.open.is_some()
            && !std::mem::replace(&mut self.panes.told_colors, true)
            && *colors != Colors::default()
        {
            told.push(ToEngine::Colors(colors.clone()));
        }
        let closed = self.panes.to_close.drain(..);
        told.extend(closed.map(|session| ToEngine::Close { session }));
        let has_focus = !self.panes.is_away && self.is_typing();
        if let Some(pane) = &mut self.panes.open {
            told.extend(pane.on_tick(has_focus, now));
        }
        told.into_iter().map(Effect::Send).collect()
    }

    /// With the connection, the engine forgets what this client had open.
    pub(super) fn lose_panes(&mut self) {
        self.panes.told_colors = false;
        self.panes.to_close.clear();
        self.panes.pasted.forget();
        if let Some(pane) = &mut self.panes.open {
            pane.on_lost();
        }
        if self
            .panes
            .open
            .as_ref()
            .is_some_and(|x| x.session().is_none())
        {
            self.panes.end();
        }
    }

    /// Opens the terminal of a session on the screen of the agents.
    pub(super) fn open_pane(&mut self, session: Uuid, is_typing: bool) {
        self.show(ScreenId::Agents);
        let pane = Pane::new(session, self.panes.size());
        let mut pane = pane.with_way_out(self.panes.way_out);
        if is_typing {
            pane.begin_typing();
        }
        self.panes.open = Some(pane);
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
        self.show(ScreenId::Agents);
        self.last_ask += 1;
        let (ask, size) = (self.last_ask, self.panes.size());
        let pane = Pane::starting(ask, size).with_way_out(self.panes.way_out);
        self.panes.open = Some(pane);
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

    /// Opens the story of an agent, at a tab. `false` if there is none.
    pub(super) fn open_story(&mut self, session: Uuid, tab: Option<Cmd>) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        let agent = self.agent(session);
        let item: Option<ItemRef> = agent.and_then(|agent| story_of_session(agent, snapshot));
        let Some(Ok(mut detail)) = item.map(|item| Detail::open(&item, snapshot)) else {
            return false;
        };
        if let Some(tab) = tab {
            detail.on_cmd(tab, snapshot);
        }
        self.leave_stories();
        self.detail = Some(detail);
        true
    }

    /// The session that the keys are for: the open one, or the one in the list.
    pub(super) fn current_session(&self) -> Option<Uuid> {
        if let Some(pane) = &self.panes.open {
            return pane.session();
        }
        let page = self.pages.get(self.open).filter(|_| self.detail.is_none());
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
        if self.open_story(session, None) {
            self.panes.close();
        } else {
            self.messages.inform(NO_STORY);
        }
    }

    /// What the user calls it, and its state.
    pub(super) fn session_name(&self, id: Uuid) -> Option<(String, &SessionState)> {
        let snapshot = self.snapshot.as_ref()?;
        if let Some(agent) = self.agent(id) {
            let name = format!("{} on {}", agent.agent, snapshot.story_of(agent));
            return Some((clean(&name), &agent.state));
        }
        let shell = snapshot.shells.iter().find(|shell| shell.id == id)?;
        Some((clean(&shell.name()), &shell.state))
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
