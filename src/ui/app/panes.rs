//! The panes on the screen of the agents: how they lie, and what runs in them.
//!
//! A pane is only a view. The arrangement in [`Tabs`] says what each one shows,
//! and [`Panes::settle`] keeps the rest in line with it: each session in any pane
//! has one terminal, which all its panes share, and the engine sends only what
//! can be seen.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use ratatui::layout::Rect;
use uuid::Uuid;

use super::kept_panes::Kept;
use super::pane_notes::Notes;
use super::pasted::Pasted;
use super::split_mouse::Drag;
use super::split_stories::Shelved;
use super::together::Together;
use crate::terminal::{Colors, Size};
use crate::ui::ScreenId;
use crate::ui::layout::{Layout, PaneId, Placed, Shows, Space, Tab, Tabs};
use crate::ui::pane::way_out::WayOut;
use crate::ui::pane::{Listed, Pane};

/// Until the first frame has shown how much room there is.
const FIRST_AREA: Rect = Rect::new(0, 0, 80, 20);
/// In a narrower window, panes that lie side by side are shown one at a time.
pub(super) const WIDE: u16 = 100;
/// What a pane shows that has nothing else.
pub(super) const LIST: Shows = Shows::Page(ScreenId::Agents);

/// What the terminal around us can do and looks like.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outer {
    /// Whether it tells all keys apart, with Kitty's protocol.
    pub has_exact_keys: bool,
    /// For programs that ask.
    pub colors: Colors,
}

pub(super) struct Panes {
    pub tabs: Tabs,
    /// Whether the screen of the agents is open.
    pub is_shown: bool,
    /// One for each session in any pane.
    terminals: Vec<Pane>,
    /// Shells that have no ID yet, or that could not start. Until there is one,
    /// the arrangement has the list in their place.
    starting: BTreeMap<PaneId, Pane>,
    /// The stories in the panes without the focus. The one with the focus is
    /// the open story of the app.
    pub stories: BTreeMap<PaneId, Shelved>,
    /// Panes with a story from the last time that hasn't been opened yet.
    pub awaited: BTreeSet<PaneId>,
    /// Of sessions about which there is something to know.
    pub notes: HashMap<Uuid, Notes>,
    /// The room for all panes in the last frame, with their titles.
    pub area: Cell<Rect>,
    pub drag: Option<Drag>,
    pub together: Together,
    pub kept: Kept,
    pub outer: Outer,
    pub way_out: WayOut,
    /// Whether the user looks at another window.
    pub is_away: bool,
    /// Whether the engine knows the colors.
    pub told_colors: bool,
    /// The folders of the repos, and the one for a shell without a repo.
    pub folders: Vec<PathBuf>,
    pub home: PathBuf,
    /// Those that the engine still sends views of.
    pub to_close: Vec<Uuid>,
    /// What the user said about each session that wants the clipboard.
    pub may_copy: HashMap<Uuid, bool>,
    /// The last texts on their way, in case the engine wants to ask about one.
    pub pasted: Pasted,
    /// What a program may put into the clipboard.
    pub to_copy: Option<String>,
}

impl Default for Panes {
    /// The list alone.
    fn default() -> Self {
        Self {
            tabs: Tabs::new("", LIST),
            is_shown: false,
            terminals: Vec::new(),
            starting: BTreeMap::new(),
            stories: BTreeMap::new(),
            awaited: BTreeSet::new(),
            notes: HashMap::new(),
            area: Cell::default(),
            drag: None,
            together: Together::default(),
            kept: Kept::default(),
            outer: Outer::default(),
            way_out: WayOut::default(),
            is_away: false,
            told_colors: false,
            folders: Vec::new(),
            home: PathBuf::new(),
            to_close: Vec::new(),
            may_copy: HashMap::new(),
            pasted: Pasted::default(),
            to_copy: None,
        }
    }
}

/// How the arrangement lies on the screen.
impl Panes {
    pub fn focused(&self) -> PaneId {
        self.tabs.current().focused()
    }

    /// Whether there is nothing but one pane.
    pub fn is_alone(&self) -> bool {
        self.tabs.list().len() == 1 && self.count() == 1
    }

    /// The number of panes in the open tab.
    pub fn count(&self) -> usize {
        self.tabs.current().root().count()
    }

    /// The line with the tabs, if there are several, and the rest.
    pub fn areas(&self, tabs: &Tabs) -> (Option<Rect>, Rect) {
        let area = self.area.get();
        let area = if area.is_empty() { FIRST_AREA } else { area };
        if tabs.list().len() < 2 {
            return (None, area);
        }
        let line = Rect { height: 1, ..area };
        let rest = Rect {
            y: area.y + 1,
            height: area.height - 1,
            ..area
        };
        (Some(line), rest)
    }

    pub fn space(&self) -> Space {
        Space::new(self.areas(&self.tabs).1, true)
    }

    /// The open tab as the window can show it.
    pub fn tab(&self) -> Tab {
        self.fitted(&self.tabs)
    }

    fn fitted(&self, tabs: &Tabs) -> Tab {
        let tab = tabs.current();
        let is_narrow = self.areas(tabs).1.width < WIDE;
        if is_narrow && !tab.is_zoomed() && tab.root().has_row() {
            tab.zoom()
        } else {
            tab.clone()
        }
    }

    pub fn layout(&self) -> Layout {
        self.layout_of(&self.tabs)
    }

    pub fn layout_of(&self, tabs: &Tabs) -> Layout {
        let space = Space::new(self.areas(tabs).1, true);
        let mut layout = self.fitted(tabs).place(space);
        for placed in &mut layout.panes {
            self.make_room(tabs, placed);
        }
        layout
    }

    /// Where this pane is, if it is in view.
    pub fn place_of(&self, pane: PaneId) -> Option<Placed> {
        let mut panes = self.layout().panes.into_iter();
        panes.find(|placed| self.is_shown && placed.pane == pane)
    }

    /// The panes in view, the last used one first.
    pub fn visible(&self) -> Vec<PaneId> {
        if !self.is_shown {
            return Vec::new();
        }
        let layout = self.layout();
        let is_there = |pane: &PaneId| layout.panes.iter().any(|placed| placed.pane == *pane);
        let recent = self.tabs.current().recent().into_iter();
        recent.filter(is_there).collect()
    }
}

/// The terminals in the panes.
impl Panes {
    /// The session that a pane shows, unless it is still starting.
    pub fn session_in(&self, pane: PaneId) -> Option<Uuid> {
        self.session_of_pane(&self.tabs, pane)
    }

    /// The same for another arrangement.
    pub fn session_of_pane(&self, tabs: &Tabs, pane: PaneId) -> Option<Uuid> {
        if self.starting.contains_key(&pane) {
            return None;
        }
        session_of(tabs.shows(pane)?)
    }

    pub fn terminal_in(&self, pane: PaneId) -> Option<&Pane> {
        self.starting.get(&pane).or_else(|| {
            let session = self.session_in(pane)?;
            self.terminals.iter().find(|x| x.is_of(session))
        })
    }

    pub fn terminal_in_mut(&mut self, pane: PaneId) -> Option<&mut Pane> {
        if self.starting.contains_key(&pane) {
            return self.starting.get_mut(&pane);
        }
        let session = self.session_in(pane)?;
        self.of(session)
    }

    /// The terminal with the focus.
    pub fn open(&self) -> Option<&Pane> {
        self.terminal_in(self.focused()).filter(|_| self.is_shown)
    }

    pub fn open_mut(&mut self) -> Option<&mut Pane> {
        if !self.is_shown {
            return None;
        }
        self.terminal_in_mut(self.focused())
    }

    pub fn of(&mut self, session: Uuid) -> Option<&mut Pane> {
        self.terminals.iter_mut().find(|pane| pane.is_of(session))
    }

    pub fn is_new(&self, session: Uuid) -> bool {
        let mut all = self.terminals.iter();
        all.any(|pane| pane.is_of(session) && pane.listed == Listed::Soon)
    }

    /// All of them, also the hidden ones.
    pub fn terminals(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.terminals.iter_mut().chain(self.starting.values_mut())
    }

    pub fn sessions(&self) -> Vec<Uuid> {
        self.terminals.iter().filter_map(Pane::session).collect()
    }

    /// The sessions in view, each with the size of its last used pane.
    pub fn in_view(&self) -> Vec<(Uuid, Size)> {
        let layout = self.layout();
        let mut found: Vec<(Uuid, Size)> = Vec::new();
        for pane in self.visible() {
            let placed = layout.panes.iter().find(|placed| placed.pane == pane);
            let both = self.session_in(pane).zip(placed);
            if let Some((session, placed)) = both
                && found.iter().all(|(id, _)| *id != session)
            {
                found.push((session, size_of(placed.inner)));
            }
        }
        found
    }

    /// The room in the pane with the focus.
    pub fn size(&self) -> Size {
        let focused = self.focused();
        let mut panes = self.layout().panes.into_iter();
        let placed = panes.find(|placed| placed.pane == focused);
        size_of(placed.map_or(FIRST_AREA, |placed| placed.inner))
    }

    /// Programs hear of a new size only once a border is where it should be.
    pub fn fit(&mut self) {
        if self.drag.as_ref().is_some_and(Drag::is_of_border) {
            return;
        }
        for (session, size) in self.in_view() {
            if let Some(terminal) = self.of(session) {
                terminal.fit(size);
            }
        }
        let size = self.size();
        if let Some(terminal) = self.starting.get(&self.tabs.current().focused()) {
            terminal.fit(size);
        }
    }

    /// For a shell that was asked for with the number `ask`.
    pub fn start(&mut self, ask: u64) {
        let terminal = Pane::starting(ask, self.size()).with_way_out(self.way_out);
        self.starting.insert(self.focused(), terminal);
    }

    /// The shell has its ID now. `false` if nobody waits for it any more.
    pub fn has_started(&mut self, ask: u64, session: Uuid) -> bool {
        let mut starting = self.starting.iter();
        let found = starting.find_map(|(pane, terminal)| terminal.awaits(ask).then_some(*pane));
        let Some(pane) = found else {
            return false;
        };
        if let Some(mut terminal) = self.starting.remove(&pane) {
            terminal.has_started(ask, session);
            self.terminals.push(terminal);
        }
        self.set(self.tabs.show(pane, Shows::Shell(session)));
        true
    }

    /// `false` if nobody waits for it any more.
    pub fn has_not_started(&mut self, ask: u64) -> bool {
        let mut starting = self.starting.iter();
        let found = starting.find_map(|(pane, terminal)| terminal.awaits(ask).then_some(*pane));
        found.inspect(|pane| self.end_start(*pane)).is_some()
    }

    /// The pane shows something else now.
    pub fn forget_start(&mut self, pane: PaneId) {
        self.starting.remove(&pane);
    }

    fn end_start(&mut self, pane: PaneId) {
        match self.starting.get_mut(&pane) {
            Some(terminal) if terminal.is_typing() => terminal.on_end(),
            _ => drop(self.starting.remove(&pane)),
        }
    }

    /// The connection is gone, and with it all shells that were starting.
    pub fn lose_starting(&mut self) {
        let panes: Vec<_> = self.starting.keys().copied().collect();
        for pane in panes {
            self.end_start(pane);
        }
    }

    /// The panes in all tabs that show this session.
    pub fn panes_of(&self, session: Uuid) -> Vec<PaneId> {
        let tabs = self.tabs.list().iter();
        let panes = tabs.flat_map(|tab| tab.root().panes());
        panes
            .filter(|pane| self.session_in(*pane) == Some(session))
            .collect()
    }

    /// Takes another arrangement.
    pub fn set(&mut self, tabs: Tabs) {
        self.tabs = tabs;
        self.drag = None;
        self.settle();
    }

    /// Brings the terminals and stories in line with the arrangement and with
    /// what is in view.
    pub fn settle(&mut self) {
        let tabs = &self.tabs;
        let has_story = |pane: &PaneId| matches!(tabs.shows(*pane), Some(Shows::Item(_)));
        self.starting.retain(|x, _| tabs.shows(*x) == Some(&LIST));
        self.stories.retain(|x, _| has_story(x));
        self.awaited.retain(has_story);

        let panes = tabs.list().iter().flat_map(|tab| tab.root().panes());
        let used: Vec<_> = panes
            .filter_map(|pane| session_of(tabs.shows(pane)?))
            .collect();
        let in_view = self.in_view();
        let is_seen = |id| in_view.iter().any(|(other, _)| *other == id);
        for mut terminal in std::mem::take(&mut self.terminals) {
            let Some(id) = terminal.session() else {
                continue;
            };
            if !is_seen(id) && terminal.hide() {
                self.to_close.push(id);
            }
            if used.contains(&id) {
                self.terminals.push(terminal);
            }
        }
        for (id, size) in in_view {
            if self.of(id).is_none() {
                let terminal = Pane::new(id, size).with_way_out(self.way_out);
                self.terminals.push(terminal);
            }
        }
    }
}

fn session_of(shows: &Shows) -> Option<Uuid> {
    match shows {
        Shows::Session(id) | Shows::Shell(id) => Some(*id),
        Shows::Page(_) | Shows::Item(_) => None,
    }
}

fn size_of(area: Rect) -> Size {
    Size {
        columns: area.width,
        rows: area.height,
    }
}
