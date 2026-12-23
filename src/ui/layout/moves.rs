//! The commands that change the focus or which pane is where.
//!
//! Like Neovim with its default settings, a pane that comes or goes makes the
//! sizes equal in that direction, and `H J K L` out of a split of the other
//! direction in both.

use std::iter;

use super::{Direction, Flow, MAX_DEPTH, MAX_PANES, Node, PaneId, Placed, Space, Tab};

/// Where on another pane one is dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// It goes to this side of the other pane.
    Edge(Direction),
    /// Two panes exchange their places. Something new replaces what was shown
    /// there.
    Middle,
}

impl Tab {
    /// Puts a new pane to the left of the focused one or above it, and gives it
    /// the focus. `None` if the tab has too many panes or splits already, or if
    /// the pane is not new.
    pub(super) fn split(&self, new: PaneId, flow: Flow) -> Option<Self> {
        let side = match flow {
            Flow::Row => Direction::Left,
            Flow::Column => Direction::Up,
        };
        self.with_new(new, self.focused, side)
    }

    /// Like [`split`](Self::split), on any side of any pane.
    pub(super) fn with_new(&self, new: PaneId, onto: PaneId, side: Direction) -> Option<Self> {
        if self.has(new) || !self.has(onto) || self.root.count() >= MAX_PANES {
            return None;
        }
        let root = self.root.beside(onto, new, side);
        let tab = self.rearranged(root.equal_around(side.flow(), new))?;
        Some(tab.focus_on(new))
    }

    /// Closes a pane. If it had the focus, the next one in its split gets it, or
    /// else the previous one. `None` if it was the only pane.
    pub(super) fn close(&self, pane: PaneId) -> Option<Self> {
        if !self.has(pane) {
            return Some(self.clone());
        }
        let gap = self.taken_out(pane)?;
        let focused = if pane == self.focused {
            gap.neighbor
        } else {
            self.focused
        };
        let used = self.used.iter().copied();
        let used = used.filter(|used| *used != pane && *used != focused);
        Some(Self {
            name: self.name.clone(),
            root: gap.closed(focused),
            focused,
            used: used.collect(),
            zoomed: false,
        })
    }

    /// Closes all panes but the focused one.
    #[must_use]
    pub fn only(&self) -> Self {
        Self::new(&self.name, self.focused)
    }

    /// Moves the focus to the neighbor with the longest common border. On a tie,
    /// it is the one that was used last, or else the first.
    #[must_use]
    pub fn focus(&self, space: Space, to: Direction) -> Self {
        let panes = self.place_all(space).panes;
        let Some(from) = panes.iter().find(|placed| placed.pane == self.focused) else {
            return self.clone();
        };
        let borders = panes
            .iter()
            .map(|placed| (placed.pane, common_border(from, placed, to)));
        let borders: Vec<_> = borders.filter(|(_, cells)| *cells > 0).collect();
        let longest = borders.iter().map(|(_, cells)| *cells).max().unwrap_or(0);
        // Equal panes can differ by a cell that could not be shared. That must
        // not keep the user from going back.
        let is_tied = |pane: PaneId| {
            (borders.iter()).any(|(other, cells)| *other == pane && cells + 1 >= longest)
        };
        let used = self.used.iter().copied().find(|pane| is_tied(*pane));
        let first = borders.iter().find(|(_, cells)| *cells == longest);
        let next = used.or(first.map(|(pane, _)| *pane));
        next.map_or_else(|| self.clone(), |pane| self.focus_on(pane))
    }

    /// Gives a pane the focus.
    #[must_use]
    pub fn focus_on(&self, pane: PaneId) -> Self {
        if pane == self.focused || !self.has(pane) {
            return self.clone();
        }
        let others = self.used.iter().copied().filter(|used| *used != pane);
        Self {
            focused: pane,
            used: iter::once(self.focused).chain(others).collect(),
            ..self.unzoomed()
        }
    }

    /// Puts the focused pane at the edge of the tab, over its whole length.
    #[must_use]
    pub fn move_to(&self, edge: Direction) -> Self {
        let Some(gap) = self.taken_out(self.focused) else {
            return self.clone();
        };
        let root = gap.rest.with_edge(self.focused, edge);
        self.rearranged(root.equal(edge.flow()).equal(gap.flow))
            .unwrap_or_else(|| self.clone())
    }

    /// Makes all panes about equally large.
    #[must_use]
    pub fn equal(&self) -> Self {
        Self {
            root: self.root.equal(Flow::Row).equal(Flow::Column),
            ..self.unzoomed()
        }
    }

    /// Exchanges the focused pane with the next one in its split, or else with
    /// the previous one. Both take their sizes along, and the other one gets the
    /// focus. Nothing happens if there is a split in that place.
    #[must_use]
    pub fn swap(&self) -> Self {
        self.swapped().unwrap_or_else(|| self.clone())
    }

    fn swapped(&self) -> Option<Self> {
        let path = self.root.path_to(self.focused)?;
        let (at, around) = path.split_last()?;
        let Node::Split {
            direction,
            children,
        } = self.root.at(around)?
        else {
            return None;
        };
        let is_last = at + 1 == children.len();
        let other = if is_last { at.checked_sub(1)? } else { at + 1 };
        let Node::Pane(pane) = children[other].1 else {
            return None;
        };
        let mut children = children.clone();
        children.swap(*at, other);
        let split = Node::joined(*direction, children);
        let tab = self.rearranged(self.root.with(around, &split))?;
        Some(tab.focus_on(pane))
    }

    /// Lets the focused pane cover the others, or shows them again.
    #[must_use]
    pub fn zoom(&self) -> Self {
        Self {
            zoomed: !self.zoomed && self.root.count() > 1,
            ..self.clone()
        }
    }

    #[must_use]
    pub fn unzoomed(&self) -> Self {
        Self {
            zoomed: false,
            ..self.clone()
        }
    }

    /// Takes the focused pane out. Gives what is left and the new tab, or `None`
    /// if there is only one pane.
    pub(super) fn to_new_tab(&self, name: &str) -> Option<(Self, Self)> {
        let rest = self.close(self.focused)?;
        Some((rest, Self::new(name, self.focused)))
    }

    /// Drops a pane on another one, and gives it the focus.
    #[must_use]
    pub fn drop_pane(&self, pane: PaneId, onto: PaneId, zone: Zone) -> Self {
        if pane == onto || !self.has(pane) || !self.has(onto) {
            return self.clone();
        }
        let root = match zone {
            Zone::Middle => self.root.exchanged(pane, onto),
            Zone::Edge(side) => {
                let Some(gap) = self.taken_out(pane) else {
                    return self.clone();
                };
                let root = gap.closed(gap.neighbor).beside(onto, pane, side);
                root.equal_around(side.flow(), pane)
            }
        };
        let tab = self.rearranged(root);
        tab.map_or_else(|| self.clone(), |tab| tab.focus_on(pane))
    }

    fn has(&self, pane: PaneId) -> bool {
        self.root.path_to(pane).is_some()
    }

    /// With another tree. `None` if that is too deep to be saved.
    fn rearranged(&self, root: Node) -> Option<Self> {
        (root.depth() <= MAX_DEPTH).then(|| Self {
            root,
            ..self.unzoomed()
        })
    }

    /// `None` if it is the only pane.
    fn taken_out(&self, pane: PaneId) -> Option<Gap> {
        let path = self.root.path_to(pane)?;
        let (at, around) = path.split_last()?;
        let Node::Split {
            direction,
            children,
        } = self.root.at(around)?
        else {
            return None;
        };
        let next = children.get(at + 1);
        let previous = at.checked_sub(1).and_then(|at| children.get(at));
        Some(Gap {
            rest: self.root.without(pane)?,
            flow: *direction,
            split: (children.len() > 2 || around.is_empty()).then(|| around.to_vec()),
            neighbor: *next.or(previous)?.1.panes().first()?,
        })
    }
}

/// What is left when a pane is taken out.
struct Gap {
    rest: Node,
    /// How the split lies that lost the pane.
    flow: Flow,
    /// The way to that split, if it is still there. The outermost one always is,
    /// because what was in it takes its place.
    split: Option<Vec<usize>>,
    /// The next pane, or else the previous one.
    neighbor: PaneId,
}

impl Gap {
    /// Shares the room of the pane. Only the part around the focused pane
    /// becomes equal if that pane is a child of the split that lost one, and
    /// otherwise the whole tab.
    fn closed(&self, focused: PaneId) -> Node {
        let path = self.rest.path_to(focused).unwrap_or_default();
        let around = path.split_last().map(|(_, around)| around);
        if around.is_some() && around == self.split.as_deref() {
            self.rest.equal_around(self.flow, focused)
        } else {
            self.rest.equal(self.flow)
        }
    }
}

/// The length of the border that two panes share on this side of the first one.
fn common_border(from: &Placed, other: &Placed, side: Direction) -> u16 {
    let (a, b) = (from.area, other.area);
    let (before, behind) = match side {
        Direction::Left => (b.right(), a.x),
        Direction::Right => (a.right(), b.x),
        Direction::Up => (b.bottom(), a.y),
        Direction::Down => (a.bottom(), b.y),
    };
    let common = match side.flow() {
        Flow::Row => a.bottom().min(b.bottom()).saturating_sub(a.y.max(b.y)),
        Flow::Column => a.right().min(b.right()).saturating_sub(a.x.max(b.x)),
    };
    let is_next = u32::from(before) + 1 == u32::from(behind);
    if is_next { common } else { 0 }
}
