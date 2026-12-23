//! From weights to cells.

use ratatui::layout::{Position, Rect, Size};

use super::{Direction, Flow, Node, PaneId, Tab, Weight, Zone};

/// Smaller panes are of no use for a terminal.
const MINIMUM: Size = Size::new(20, 4);
/// The cells between two neighbors.
const BORDER: u16 = 1;

/// Where a tab goes on the screen, and what it needs there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    area: Rect,
    titles: bool,
    minimum: Size,
}

impl Space {
    /// With `titles`, the first line of each pane is for its title.
    pub fn new(area: Rect, titles: bool) -> Self {
        Self {
            // Cuts what is behind the last possible cell.
            area: Rect::new(area.x, area.y, area.width, area.height),
            titles,
            minimum: MINIMUM,
        }
    }

    /// With another size for the smallest pane.
    #[cfg(test)]
    pub(super) fn with_minimum(self, minimum: Size) -> Self {
        Self { minimum, ..self }
    }

    pub fn area(self) -> Rect {
        self.area
    }

    /// Whether every pane gets its smallest size.
    pub(super) fn has_room_for(self, node: &Node) -> bool {
        let fits = |flow: Flow| self.needed(node, flow) <= u32::from(flow.of(self.area.as_size()));
        fits(Flow::Row) && fits(Flow::Column)
    }

    /// The same, but large enough for all panes.
    fn enlarged_for(self, node: &Node) -> Self {
        let length = |flow: Flow| {
            flow.of(self.area.as_size())
                .max(cells(self.needed(node, flow)))
        };
        Self {
            area: Rect::new(0, 0, length(Flow::Row), length(Flow::Column)),
            ..self
        }
    }

    /// The smallest length of a node in one direction.
    fn needed(self, node: &Node, flow: Flow) -> u32 {
        let Node::Split {
            direction,
            children,
        } = node
        else {
            return flow.of(self.minimum).into();
        };
        let needed = children.iter().map(|(_, node)| self.needed(node, flow));
        if *direction == flow {
            needed.sum::<u32>() + borders_between(children)
        } else {
            needed.max().unwrap_or(0)
        }
    }

    /// The smallest and the actual length of each child, in the direction of the
    /// split that has this area.
    pub(super) fn lengths(
        self,
        flow: Flow,
        children: &[(Weight, Node)],
        area: Rect,
    ) -> Vec<Length> {
        let needed = children
            .iter()
            .map(|(_, node)| cells(self.needed(node, flow)));
        let needed: Vec<_> = needed.collect();
        let borders = cells(borders_between(children));
        let room = flow.of(area.as_size()).saturating_sub(borders);
        let weights: Vec<_> = children.iter().map(|(weight, _)| *weight).collect();
        let actual = shared(room, &weights, &needed);
        let both = needed.into_iter().zip(actual);
        both.map(|(least, cells)| Length { least, cells }).collect()
    }

    /// The areas of the children of a split.
    pub(super) fn areas(self, flow: Flow, children: &[(Weight, Node)], area: Rect) -> Vec<Rect> {
        let lengths = self.lengths(flow, children, area).into_iter();
        let areas = lengths.scan(0_u32, |start, length| {
            let from = cells(*start);
            *start += u32::from(length.cells) + u32::from(BORDER);
            Some(flow.part(area, from, length.cells))
        });
        areas.collect()
    }

    fn placed(self, pane: PaneId, area: Rect) -> Placed {
        let has_title = self.titles && area.height > 1;
        let title = has_title.then_some(Rect { height: 1, ..area });
        let above = u16::from(has_title);
        let inner = Rect {
            y: area.y + above,
            height: area.height - above,
            ..area
        };
        Placed {
            pane,
            area,
            title,
            inner,
        }
    }

    /// Everything at `path` and below, which has this area.
    fn layout(self, node: &Node, area: Rect, path: &[usize]) -> Layout {
        let (flow, children) = match node {
            Node::Pane(pane) => {
                return Layout {
                    panes: vec![self.placed(*pane, area)],
                    borders: Vec::new(),
                };
            }
            Node::Split {
                direction,
                children,
            } => (*direction, children),
        };
        let areas = self.areas(flow, children, area);
        let borders = areas[1..].iter().enumerate().map(|(after, next)| Border {
            flow,
            area: flow.part(area, flow.start(*next) - flow.start(area) - BORDER, BORDER),
            split: path.to_vec(),
            after,
            sides: [children[after].1.panes(), children[after + 1].1.panes()],
        });
        let inside = children.iter().zip(&areas).enumerate();
        let inside = inside.map(|(at, ((_, node), area))| {
            let path = [path, &[at]].concat();
            self.layout(node, *area, &path)
        });
        let around = Layout {
            panes: Vec::new(),
            borders: borders.collect(),
        };
        inside.fold(around, |all, part| Layout {
            panes: [all.panes, part.panes].concat(),
            borders: [all.borders, part.borders].concat(),
        })
    }
}

/// How long a child is, and how short it can get.
#[derive(Clone, Copy, Debug)]
pub(super) struct Length {
    pub least: u16,
    pub cells: u16,
}

fn borders_between(children: &[(Weight, Node)]) -> u32 {
    children.iter().skip(1).map(|_| u32::from(BORDER)).sum()
}

fn cells(number: u32) -> u16 {
    u16::try_from(number).unwrap_or(u16::MAX)
}

/// Shares the room by weight, with at least `least` for everyone. What can't be
/// shared goes to the last ones, a cell for each.
fn shared(room: u16, weights: &[Weight], least: &[u16]) -> Vec<u16> {
    let mut is_least = vec![false; weights.len()];
    loop {
        let parts = parts(room, weights, least, &is_least);
        let too_small = |at: usize| parts[at] < least[at];
        if !(0..parts.len()).any(too_small) {
            return with_rest(room, parts, &is_least);
        }
        is_least = (0..parts.len())
            .map(|at| is_least[at] || too_small(at))
            .collect();
    }
}

/// The parts by weight, rounded down, of what the smallest ones leave.
fn parts(room: u16, weights: &[Weight], least: &[u16], is_least: &[bool]) -> Vec<u16> {
    let taken = least
        .iter()
        .zip(is_least)
        .filter(|(_, is_least)| **is_least);
    let taken: u64 = taken.map(|(least, _)| u64::from(*least)).sum();
    let free = u64::from(room).saturating_sub(taken);
    let others = weights
        .iter()
        .zip(is_least)
        .filter(|(_, is_least)| !**is_least);
    let sum: u64 = others.map(|(weight, _)| u64::from(*weight)).sum();
    let part = |at: usize| {
        if is_least[at] {
            return least[at];
        }
        let part = free * u64::from(weights[at]) / sum.max(1);
        u16::try_from(part).unwrap_or(u16::MAX)
    };
    (0..weights.len()).map(part).collect()
}

fn with_rest(room: u16, parts: Vec<u16>, is_least: &[bool]) -> Vec<u16> {
    let taken: u32 = parts.iter().map(|part| u32::from(*part)).sum();
    let rest = u32::from(room).saturating_sub(taken) as usize;
    let last: Vec<usize> = (0..parts.len())
        .rev()
        .filter(|at| !is_least[*at])
        .take(rest)
        .collect();
    let parts = parts.into_iter().enumerate();
    parts
        .map(|(at, part)| part + u16::from(last.contains(&at)))
        .collect()
}

impl Flow {
    /// The length in this direction.
    pub(super) fn of(self, size: Size) -> u16 {
        match self {
            Self::Row => size.width,
            Self::Column => size.height,
        }
    }

    pub(super) fn start(self, area: Rect) -> u16 {
        self.along(area.as_position())
    }

    pub(super) fn along(self, at: Position) -> u16 {
        match self {
            Self::Row => at.x,
            Self::Column => at.y,
        }
    }

    fn part(self, area: Rect, from: u16, length: u16) -> Rect {
        match self {
            Self::Row => Rect {
                x: area.x + from,
                width: length,
                ..area
            },
            Self::Column => Rect {
                y: area.y + from,
                height: length,
                ..area
            },
        }
    }
}

/// Where everything is. The areas of the panes and of the borders fill the
/// whole space and never overlap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// In reading order.
    pub panes: Vec<Placed>,
    pub borders: Vec<Border>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub pane: PaneId,
    /// With the title.
    pub area: Rect,
    /// Missing if there is only one line.
    pub title: Option<Rect>,
    /// For the contents.
    pub inner: Rect,
}

/// The line between two children of a split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Border {
    /// Upright in a row, level in a column.
    pub flow: Flow,
    pub area: Rect,
    pub(super) split: Vec<usize>,
    /// The child in front of it.
    pub(super) after: usize,
    /// The panes in front of it and behind it. With others, it is another border.
    pub(super) sides: [Vec<PaneId>; 2],
}

/// What is at a position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Pane(PaneId),
    Title(PaneId),
    Border(Border),
}

impl Tab {
    /// If there isn't room for all panes, only the focused one is shown.
    pub fn place(&self, space: Space) -> Layout {
        if self.zoomed || !space.has_room_for(&self.root) {
            return Layout {
                panes: vec![space.placed(self.focused, space.area)],
                borders: Vec::new(),
            };
        }
        space.layout(&self.root, space.area, &[])
    }

    /// Where all panes would be with enough room and without zoom.
    pub(super) fn place_all(&self, space: Space) -> Layout {
        let space = space.enlarged_for(&self.root);
        space.layout(&self.root, space.area, &[])
    }

    pub fn hit(&self, space: Space, at: Position) -> Option<Hit> {
        let layout = self.place(space);
        if let Some(placed) = pane_at(&layout, at) {
            let is_title = placed.title.is_some_and(|title| title.contains(at));
            let hit = if is_title { Hit::Title } else { Hit::Pane };
            return Some(hit(placed.pane));
        }
        let mut borders = layout.borders.into_iter();
        borders
            .find(|border| border.area.contains(at))
            .map(Hit::Border)
    }

    /// The pane at a position, and what a drop there does, for
    /// [`drop_pane`](Self::drop_pane).
    pub fn drop_zone(&self, space: Space, at: Position) -> Option<(PaneId, Zone)> {
        let layout = self.place(space);
        let placed = pane_at(&layout, at)?;
        Some((placed.pane, zone(placed.area, at)))
    }
}

fn pane_at(layout: &Layout, at: Position) -> Option<&Placed> {
    layout.panes.iter().find(|placed| placed.area.contains(at))
}

/// The outer quarter on each side is an edge. In a corner, the nearer one wins,
/// measured by the size of the pane.
fn zone(area: Rect, at: Position) -> Zone {
    let distance = |cells: u16, length: u16, other: u16| {
        let is_edge = u32::from(cells) * 4 < u32::from(length);
        is_edge.then(|| u32::from(cells) * u32::from(other))
    };
    let (width, height) = (area.width, area.height);
    let edges = [
        (distance(at.x - area.x, width, height), Direction::Left),
        (
            distance(area.right() - 1 - at.x, width, height),
            Direction::Right,
        ),
        (distance(at.y - area.y, height, width), Direction::Up),
        (
            distance(area.bottom() - 1 - at.y, height, width),
            Direction::Down,
        ),
    ];
    let edges = edges
        .into_iter()
        .filter_map(|(distance, side)| Some((distance?, side)));
    let nearest = edges.min_by_key(|(distance, _)| *distance);
    nearest.map_or(Zone::Middle, |(_, side)| Zone::Edge(side))
}
