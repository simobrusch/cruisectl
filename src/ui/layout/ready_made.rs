//! Ready-made arrangements.

use super::{Flow, Node, PaneId, Tab, Weight};

/// The large pane gets this part of the width, and the others the rest.
const LARGE: Weight = 3;
const STACK: Weight = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrangement {
    /// Side by side.
    Columns,
    /// One above the other.
    Rows,
    /// The focused pane on the left, and the others in a stack on the right.
    Large,
    /// As many columns as rows, or one more.
    Grid,
}

impl Tab {
    /// Puts the same panes in a ready-made arrangement, in their order.
    #[must_use]
    pub fn arrange(&self, arrangement: Arrangement) -> Self {
        let panes = self.root.panes();
        let root = match arrangement {
            Arrangement::Columns => equal(Flow::Row, &panes),
            Arrangement::Rows => equal(Flow::Column, &panes),
            Arrangement::Large => large(self.focused, &panes),
            Arrangement::Grid => grid(&panes),
        };
        Self {
            root,
            ..self.unzoomed()
        }
    }
}

fn equal(flow: Flow, panes: &[PaneId]) -> Node {
    let children = panes.iter().map(|pane| (1, Node::Pane(*pane)));
    Node::joined(flow, children.collect())
}

fn large(large: PaneId, panes: &[PaneId]) -> Node {
    let others = panes.iter().copied().filter(|pane| *pane != large);
    let others: Vec<_> = others.collect();
    let large = Node::Pane(large);
    if others.is_empty() {
        return large;
    }
    let stack = equal(Flow::Column, &others);
    Node::joined(Flow::Row, vec![(LARGE, large), (STACK, stack)])
}

/// The first rows get one pane more if they can't all have the same number.
fn grid(panes: &[PaneId]) -> Node {
    let root = panes.len().isqrt();
    let columns = root + usize::from(root * root < panes.len());
    let count = panes.len().div_ceil(columns);
    let (each, more) = (panes.len() / count, panes.len() % count);
    let start = |row: usize| row * each + row.min(more);
    let rows = (0..count).map(|row| (1, equal(Flow::Row, &panes[start(row)..start(row + 1)])));
    Node::joined(Flow::Column, rows.collect())
}
