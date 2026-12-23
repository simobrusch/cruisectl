//! Moving borders by cells.
//!
//! The split whose border moves gets the lengths of its children as weights, so
//! that the border lands on the wanted cell.

use ratatui::layout::{Position, Rect};

use super::place::Length;
use super::{Border, Flow, Node, Space, Tab, Weight};

impl Tab {
    /// Makes the focused pane larger or smaller by a number of cells. The next
    /// panes give the room, then the previous ones, then those around the split.
    /// Without room for all panes, nothing changes.
    #[must_use]
    pub fn resize(&self, space: Space, flow: Flow, by: i16) -> Self {
        let path = self.root.path_to(self.focused);
        let root = path
            .filter(|_| space.has_room_for(&self.root))
            .and_then(|path| {
                let area = area_at(&self.root, space, &path)?;
                let wanted = i32::from(flow.of(area.as_size())) + i32::from(by);
                resized(&self.root, space, &path, flow, wanted)
            });
        self.with_borders(root)
    }

    /// Moves a border, as given by [`hit`](Self::hit), to the cell of the mouse
    /// or as near as it can. It pushes other borders along where panes have
    /// their smallest size. A border that isn't shown, or has other panes beside
    /// it by now, doesn't move.
    ///
    /// The same `border` can be used until the mouse button is released.
    #[must_use]
    pub fn drag_border(&self, space: Space, border: &Border, to: Position) -> Self {
        let borders = self.place(space).borders;
        let is_same = |now: &Border| {
            // It moves, but nothing else about it changes.
            let area = border.area;
            Border {
                area,
                ..now.clone()
            } == *border
        };
        let root = borders.into_iter().find(is_same).and_then(|now| {
            let by = i32::from(now.flow.along(to)) - i32::from(now.flow.start(now.area));
            let split = Split::at(&self.root, space, &now.split)?;
            Some(split.with_lengths(&self.root, &moved(&split.lengths, now.after, by)))
        });
        self.with_borders(root)
    }

    fn with_borders(&self, root: Option<Node>) -> Self {
        let changed = root.map(|root| Self {
            root,
            ..self.unzoomed()
        });
        changed.unwrap_or_else(|| self.clone())
    }
}

/// A split on the screen.
struct Split<'a> {
    path: &'a [usize],
    flow: Flow,
    area: Rect,
    children: Vec<(Weight, Node)>,
    lengths: Vec<Length>,
}

impl<'a> Split<'a> {
    fn at(root: &Node, space: Space, path: &'a [usize]) -> Option<Self> {
        let Node::Split {
            direction,
            children,
        } = root.at(path)?
        else {
            return None;
        };
        let area = area_at(root, space, path)?;
        Some(Self {
            path,
            flow: *direction,
            area,
            children: children.clone(),
            lengths: space.lengths(*direction, children, area),
        })
    }

    fn with_lengths(&self, root: &Node, lengths: &[u16]) -> Node {
        let children = self.children.iter().zip(lengths);
        let children = children.map(|((_, node), cells)| (Weight::from(*cells), node.clone()));
        root.with(self.path, &Node::joined(self.flow, children.collect()))
    }

    /// How long a child can get if the others give all they can.
    fn most(&self, child: usize) -> i32 {
        let others = self
            .lengths
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != child);
        let given: i32 = others
            .map(|(_, other)| i32::from(other.cells - other.least))
            .sum();
        i32::from(self.lengths[child].cells) + given
    }
}

/// The area of the node at `path`.
fn area_at(root: &Node, space: Space, path: &[usize]) -> Option<Rect> {
    let start = (root, space.area());
    let end = path.iter().try_fold(start, |(node, area), at| {
        let Node::Split {
            direction,
            children,
        } = node
        else {
            return None;
        };
        let area = *space.areas(*direction, children, area).get(*at)?;
        Some((&children.get(*at)?.1, area))
    });
    end.map(|(_, area)| area)
}

/// Gives the node at `path` a length. `None` if there is no split of this flow
/// around it.
fn resized(root: &Node, space: Space, path: &[usize], flow: Flow, wanted: i32) -> Option<Node> {
    let is_flow = |node: &Node| matches!(node, Node::Split { direction, .. } if *direction == flow);
    let mut around = (0..path.len()).rev();
    let depth = around.find(|depth| root.at(&path[..*depth]).is_some_and(is_flow))?;
    let (path, child) = (&path[..depth], path[depth]);
    let split = Split::at(root, space, path)?;
    let missing = wanted - split.most(child);
    if missing > 0 {
        let length = i32::from(flow.of(split.area.as_size()));
        if let Some(larger) = resized(root, space, path, flow, length + missing) {
            let split = Split::at(&larger, space, path)?;
            return Some(split.with_lengths(&larger, &grown(&split.lengths, child, wanted)));
        }
    }
    Some(split.with_lengths(root, &grown(&split.lengths, child, wanted)))
}

/// Gives a child the wanted length, or the nearest possible one.
fn grown(lengths: &[Length], child: usize, wanted: i32) -> Vec<u16> {
    let by = wanted - i32::from(lengths[child].cells);
    let next = child + 1;
    if by > 0 {
        let givers = (next..lengths.len()).chain((0..child).rev());
        return given(lengths, child, givers, by);
    }
    let neighbor = if next < lengths.len() {
        Some(next)
    } else {
        child.checked_sub(1)
    };
    match neighbor {
        Some(neighbor) => given(lengths, neighbor, [child].into_iter(), -by),
        None => lengths.iter().map(|length| length.cells).collect(),
    }
}

/// Moves the border behind a child.
fn moved(lengths: &[Length], child: usize, by: i32) -> Vec<u16> {
    let next = child + 1;
    if by > 0 {
        given(lengths, child, next..lengths.len(), by)
    } else {
        given(lengths, next, (0..next).rev(), -by)
    }
}

/// Takes cells from the givers, one after the other, down to their least.
fn given(
    lengths: &[Length],
    to: usize,
    givers: impl Iterator<Item = usize>,
    wanted: i32,
) -> Vec<u16> {
    let mut cells: Vec<u16> = lengths.iter().map(|length| length.cells).collect();
    let mut left = u16::try_from(wanted).unwrap_or(u16::MAX);
    for giver in givers {
        let gift = left.min(cells[giver] - lengths[giver].least);
        cells[giver] -= gift;
        cells[to] += gift;
        left -= gift;
    }
    cells
}
