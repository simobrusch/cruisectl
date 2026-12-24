//! The tree of a tab.
//!
//! Two rules hold for every tree: a split has at least two children, and none
//! of them is a split of the same flow. [`Node::joined`] keeps them.

use super::Direction;

/// Names a pane. It is never given out again, also not after it was saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub(super) u64);

/// The part of a child in its split, compared with its siblings. Never zero.
pub type Weight = u32;

/// How the children of a split lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flow {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Pane(PaneId),
    Split {
        direction: Flow,
        children: Vec<(Weight, Node)>,
    },
}

impl Node {
    /// In reading order.
    pub fn panes(&self) -> Vec<PaneId> {
        match self {
            Self::Pane(pane) => vec![*pane],
            Self::Split { children, .. } => {
                children.iter().flat_map(|(_, node)| node.panes()).collect()
            }
        }
    }

    /// The number of panes.
    pub fn count(&self) -> usize {
        match self {
            Self::Pane(_) => 1,
            Self::Split { children, .. } => children.iter().map(|(_, node)| node.count()).sum(),
        }
    }

    /// Whether any panes lie side by side.
    pub fn has_row(&self) -> bool {
        let Self::Split {
            direction,
            children,
        } = self
        else {
            return false;
        };
        *direction == Flow::Row || children.iter().any(|(_, node)| node.has_row())
    }

    /// How many splits lie inside each other.
    pub fn depth(&self) -> usize {
        match self {
            Self::Pane(_) => 0,
            Self::Split { children, .. } => {
                let depths = children.iter().map(|(_, node)| node.depth());
                1 + depths.max().unwrap_or(0)
            }
        }
    }

    /// Puts nodes side by side or one above the other. A single one stays
    /// alone, and a split of the same flow gives its children to the new one.
    pub(super) fn joined(direction: Flow, children: Vec<(Weight, Self)>) -> Self {
        let mut children = flat(direction, children);
        if children.len() == 1 {
            return children.remove(0).1;
        }
        Self::Split {
            direction,
            children,
        }
    }

    /// Which child to take at each split on the way to a pane.
    pub(super) fn path_to(&self, wanted: PaneId) -> Option<Vec<usize>> {
        match self {
            Self::Pane(pane) => (*pane == wanted).then(Vec::new),
            Self::Split { children, .. } => {
                let mut children = children.iter().enumerate();
                children.find_map(|(at, (_, node))| {
                    let rest = node.path_to(wanted)?;
                    Some([vec![at], rest].concat())
                })
            }
        }
    }

    pub(super) fn at(&self, path: &[usize]) -> Option<&Self> {
        match (path, self) {
            ([], _) => Some(self),
            ([at, rest @ ..], Self::Split { children, .. }) => children.get(*at)?.1.at(rest),
            _ => None,
        }
    }

    /// With something else in the place at `path`.
    pub(super) fn with(&self, path: &[usize], new: &Self) -> Self {
        let [at, rest @ ..] = path else {
            return new.clone();
        };
        self.each_child(|index, weight, node| {
            let is_there = index == *at;
            let node = if is_there {
                node.with(rest, new)
            } else {
                node.clone()
            };
            Some((weight, node))
        })
        .unwrap_or_else(|| self.clone())
    }

    /// Without a pane. `None` if it was the only one.
    pub(super) fn without(&self, gone: PaneId) -> Option<Self> {
        if *self == Self::Pane(gone) {
            return None;
        }
        self.each_child(|_, weight, node| Some((weight, node.without(gone)?)))
    }

    /// Splits a pane in halves, with a new one on this side of it.
    pub(super) fn beside(&self, pane: PaneId, new: PaneId, side: Direction) -> Self {
        if *self == Self::Pane(pane) {
            return self.with_edge(new, side);
        }
        self.map(&|weight, node| (weight, node.beside(pane, new, side)))
    }

    /// With a new pane on this side of everything.
    pub(super) fn with_edge(&self, new: PaneId, side: Direction) -> Self {
        let (this, new) = ((1, self.clone()), (1, Self::Pane(new)));
        let children = if side.is_forward() {
            vec![this, new]
        } else {
            vec![new, this]
        };
        Self::joined(side.flow(), children)
    }

    /// With the places of two panes exchanged.
    pub(super) fn exchanged(&self, one: PaneId, other: PaneId) -> Self {
        match self {
            Self::Pane(pane) if *pane == one => Self::Pane(other),
            Self::Pane(pane) if *pane == other => Self::Pane(one),
            _ => self.map(&|weight, node| (weight, node.exchanged(one, other))),
        }
    }

    /// Makes all panes about equally long in this direction. In the splits of
    /// this flow, a child gets a part for each pane along it.
    pub(super) fn equal(&self, flow: Flow) -> Self {
        let is_flow = matches!(self, Self::Split { direction, .. } if *direction == flow);
        self.map(&|weight, node| {
            let weight = if is_flow { parts(node, flow) } else { weight };
            (weight, node.equal(flow))
        })
    }

    /// Like [`equal`](Self::equal), but only where a change at this pane can
    /// change sizes.
    pub(super) fn equal_around(&self, flow: Flow, pane: PaneId) -> Self {
        match self {
            Self::Split { direction, .. } if *direction != flow => self.map(&|weight, node| {
                let is_around = node.path_to(pane).is_some();
                let equal = is_around.then(|| node.equal_around(flow, pane));
                (weight, equal.unwrap_or_else(|| node.clone()))
            }),
            _ => self.equal(flow),
        }
    }

    fn map(&self, change: &dyn Fn(Weight, &Self) -> (Weight, Self)) -> Self {
        self.each_child(|_, weight, node| Some(change(weight, node)))
            .unwrap_or_else(|| self.clone())
    }

    /// A split with changed children, or this pane. `None` if no child is left.
    fn each_child(
        &self,
        change: impl Fn(usize, Weight, &Self) -> Option<(Weight, Self)>,
    ) -> Option<Self> {
        let Self::Split {
            direction,
            children,
        } = self
        else {
            return Some(self.clone());
        };
        let children = children.iter().enumerate();
        let children = children.filter_map(|(at, (weight, node))| change(at, *weight, node));
        let children: Vec<_> = children.collect();
        (!children.is_empty()).then(|| Self::joined(*direction, children))
    }
}

/// How many panes lie along this direction in a node, at most.
fn parts(node: &Node, flow: Flow) -> Weight {
    let Node::Split {
        direction,
        children,
    } = node
    else {
        return 1;
    };
    let children = children.iter().map(|(_, node)| parts(node, flow));
    if *direction == flow {
        children.sum()
    } else {
        children.max().unwrap_or(1)
    }
}

/// Moves the children of splits of the same flow up. They keep their part of
/// the whole.
fn flat(flow: Flow, children: Vec<(Weight, Node)>) -> Vec<(Weight, Node)> {
    let is_same = |node: &Node| matches!(node, Node::Split { direction, .. } if *direction == flow);
    let Some(at) = children.iter().position(|(_, node)| is_same(node)) else {
        return children;
    };
    let Node::Split {
        children: inner, ..
    } = &children[at].1
    else {
        return children;
    };
    let sum: u128 = inner.iter().map(|(weight, _)| u128::from(*weight)).sum();
    let around = |(weight, node): &(Weight, Node)| (u128::from(*weight) * sum, node.clone());
    let of_inner = u128::from(children[at].0);
    let inside = |(weight, node): &(Weight, Node)| (u128::from(*weight) * of_inner, node.clone());
    let before = children[..at].iter().map(around);
    let after = children[at + 1..].iter().map(around);
    let all = before.chain(inner.iter().map(inside)).chain(after);
    flat(flow, reduced(all.collect()))
}

/// The same proportions in small numbers, as exact as they can be.
fn reduced(children: Vec<(u128, Node)>) -> Vec<(Weight, Node)> {
    let common = children
        .iter()
        .fold(0, |all, (weight, _)| gcd(all, *weight));
    let largest = children.iter().map(|(weight, _)| *weight).max();
    let too_large = (largest.unwrap_or(0) / common.max(1)).div_ceil(Weight::MAX.into());
    let divisor = common.max(1) * too_large.max(1);
    let small = |weight: u128| Weight::try_from(weight / divisor).unwrap_or(Weight::MAX);
    let children = children.into_iter();
    let children = children.map(|(weight, node)| (small(weight).max(1), node));
    children.collect()
}

fn gcd(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { gcd(b, a % b) }
}
