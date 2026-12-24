//! One tab.

use super::{Node, PaneId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub(super) name: String,
    pub(super) root: Node,
    pub(super) focused: PaneId,
    /// The other panes that had the focus, the last one first.
    pub(super) used: Vec<PaneId>,
    /// Whether the focused pane covers the others. It ends when the focus or the
    /// arrangement changes, as in tmux.
    pub(super) zoomed: bool,
}

impl Tab {
    pub(super) fn new(name: &str, pane: PaneId) -> Self {
        Self {
            name: name.to_string(),
            root: Node::Pane(pane),
            focused: pane,
            used: Vec::new(),
            zoomed: false,
        }
    }

    /// Empty if the user gave it none.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn root(&self) -> &Node {
        &self.root
    }

    pub fn focused(&self) -> PaneId {
        self.focused
    }

    pub fn last_focused(&self) -> Option<PaneId> {
        self.used.first().copied()
    }

    /// All panes, the last used one first.
    pub fn recent(&self) -> Vec<PaneId> {
        let used = std::iter::once(self.focused).chain(self.used.iter().copied());
        let used: Vec<_> = used.collect();
        let others = self.root.panes().into_iter();
        let others = others.filter(|pane| !used.contains(pane));
        used.iter().copied().chain(others).collect()
    }

    pub fn is_zoomed(&self) -> bool {
        self.zoomed
    }

    #[must_use]
    pub fn renamed(&self, name: &str) -> Self {
        Self {
            name: name.to_string(),
            ..self.clone()
        }
    }
}
