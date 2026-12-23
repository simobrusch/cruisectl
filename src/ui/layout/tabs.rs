//! All tabs, and what their panes show.

use std::collections::{BTreeMap, BTreeSet};
use std::iter;

use super::{Flow, MAX_PANES, PaneId, ScreenId, Shows, Tab, Zone};

/// More than anyone can open. Up to here, every JSON reader knows whole numbers
/// exactly.
pub(super) const MAX_NEXT_PANE: u64 = 1 << 53;

/// There is always a tab, and every pane shows something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tabs {
    pub(super) list: Vec<Tab>,
    pub(super) current: usize,
    pub(super) shows: BTreeMap<PaneId, Shows>,
    /// The number of the next new pane.
    pub(super) next_pane: u64,
}

impl Default for Tabs {
    /// One pane with the start page.
    fn default() -> Self {
        Self::new("", Shows::Page(ScreenId::Work))
    }
}

impl Tabs {
    pub fn new(name: &str, shows: Shows) -> Self {
        let pane = PaneId(0);
        Self {
            list: vec![Tab::new(name, pane)],
            current: 0,
            shows: BTreeMap::from([(pane, shows)]),
            next_pane: 1,
        }
    }

    /// From left to right.
    pub fn list(&self) -> &[Tab] {
        &self.list
    }

    pub fn current(&self) -> &Tab {
        &self.list[self.current]
    }

    /// The place of the current tab in the list.
    pub fn position(&self) -> usize {
        self.current
    }

    pub fn shows(&self, pane: PaneId) -> Option<&Shows> {
        self.shows.get(&pane)
    }

    /// The pane that shows this: the focused one, or else another one in the
    /// current tab, or else one in the other tabs.
    pub fn find(&self, what: &Shows) -> Option<PaneId> {
        let tabs = iter::once(self.current()).chain(&self.list);
        let panes = tabs.flat_map(|tab| tab.root.panes());
        let mut panes = iter::once(self.current().focused).chain(panes);
        panes.find(|pane| self.shows(*pane) == Some(what))
    }

    /// Gives a pane in any tab the focus, and goes to that tab.
    #[must_use]
    pub fn focus_on(&self, pane: PaneId) -> Self {
        let tabs = self.tab_of(pane).map(|tab| self.go_to(tab));
        tabs.map_or_else(
            || self.clone(),
            |tabs| tabs.change(|tab| tab.focus_on(pane)),
        )
    }

    /// Shows something else in a pane.
    #[must_use]
    pub fn show(&self, pane: PaneId, what: Shows) -> Self {
        if !self.shows.contains_key(&pane) {
            return self.clone();
        }
        self.with_shown(pane, what)
    }

    /// Changes the arrangement of the current tab, for example with
    /// `tabs.change(Tab::equal)`. Panes can only be closed that way; for new ones
    /// there is [`split`](Self::split).
    #[must_use]
    pub fn change(&self, change: impl FnOnce(&Tab) -> Tab) -> Self {
        let before = self.current().root.panes();
        let changed = change(self.current());
        let after = changed.root.panes();
        if !after.iter().all(|pane| before.contains(pane)) {
            return self.clone();
        }
        self.with_current(changed).without_closed()
    }

    /// Splits the focused pane. `None` if there are too many panes already, or if
    /// the splits would be too deep.
    #[must_use]
    pub fn split(&self, flow: Flow, shows: Shows) -> Option<Self> {
        let (tabs, pane) = self.with_new_pane(shows)?;
        let split = tabs.current().split(pane, flow)?;
        Some(tabs.with_current(split))
    }

    /// Drops something new on a pane in any tab, and gives it the focus. On an
    /// edge it gets a pane of its own, in the middle it takes the place of what
    /// was shown there. `None` if there are too many panes already, if the splits
    /// would be too deep, or if there is no such pane.
    #[must_use]
    pub fn drop_new(&self, shows: Shows, onto: PaneId, zone: Zone) -> Option<Self> {
        let tabs = self.go_to(self.tab_of(onto)?);
        let Zone::Edge(side) = zone else {
            return Some(tabs.show(onto, shows).focus_on(onto));
        };
        let (tabs, pane) = tabs.with_new_pane(shows)?;
        let tab = tabs.current().with_new(pane, onto, side)?;
        Some(tabs.with_current(tab))
    }

    /// Opens a tab behind the current one. `None` if there are too many panes.
    #[must_use]
    pub fn open(&self, name: &str, shows: Shows) -> Option<Self> {
        let (tabs, pane) = self.with_new_pane(shows)?;
        Some(tabs.with_tab(Tab::new(name, pane)))
    }

    /// Moves the focused pane to a tab behind the current one. `None` if it is
    /// alone already.
    #[must_use]
    pub fn to_new_tab(&self, name: &str) -> Option<Self> {
        let (rest, new) = self.current().to_new_tab(name)?;
        Some(self.with_current(rest).with_tab(new))
    }

    /// Closes a pane in any tab, and its tab if it was the last one there. After
    /// the current tab comes the next one, or else the previous one. `None` if
    /// nothing is left.
    #[must_use]
    pub fn close(&self, pane: PaneId) -> Option<Self> {
        let Some(at) = self.tab_of(pane) else {
            return Some(self.clone());
        };
        let list: Vec<_> = self.list.iter().filter_map(|tab| tab.close(pane)).collect();
        let last = list.len().checked_sub(1)?;
        let is_gone = list.len() < self.list.len();
        let moves_up = is_gone && at < self.current;
        let current = (self.current - usize::from(moves_up)).min(last);
        let tabs = Self {
            list,
            current,
            ..self.clone()
        };
        Some(tabs.without_closed())
    }

    /// Goes to a tab by its place in the list.
    #[must_use]
    pub fn go_to(&self, position: usize) -> Self {
        let exists = position < self.list.len();
        let current = if exists { position } else { self.current };
        Self {
            current,
            ..self.clone()
        }
    }

    fn tab_of(&self, pane: PaneId) -> Option<usize> {
        let mut tabs = self.list.iter();
        tabs.position(|tab| tab.root.path_to(pane).is_some())
    }

    fn with_tab(&self, tab: Tab) -> Self {
        let (before, after) = self.list.split_at(self.current + 1);
        Self {
            list: [before, &[tab], after].concat(),
            current: self.current + 1,
            ..self.clone()
        }
    }

    /// With another tab in the place of the current one.
    fn with_current(&self, tab: Tab) -> Self {
        let mut list = self.list.clone();
        list[self.current] = tab;
        Self {
            list,
            ..self.clone()
        }
    }

    /// Forgets what the closed panes showed.
    fn without_closed(self) -> Self {
        let panes: BTreeSet<_> = self.list.iter().flat_map(|tab| tab.root.panes()).collect();
        let shows = self.shows.into_iter();
        let shows = shows.filter(|(pane, _)| panes.contains(pane)).collect();
        Self { shows, ..self }
    }

    fn with_new_pane(&self, shows: Shows) -> Option<(Self, PaneId)> {
        if self.shows.len() >= MAX_PANES || self.next_pane >= MAX_NEXT_PANE {
            return None;
        }
        let pane = PaneId(self.next_pane);
        let tabs = Self {
            next_pane: self.next_pane + 1,
            ..self.with_shown(pane, shows)
        };
        Some((tabs, pane))
    }

    fn with_shown(&self, pane: PaneId, what: Shows) -> Self {
        let mut shows = self.shows.clone();
        shows.insert(pane, what);
        Self {
            shows,
            ..self.clone()
        }
    }
}
