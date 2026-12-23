//! Many random operations, one after the other.

use std::collections::BTreeSet;

use fastrand::Rng;
use ratatui::layout::Position;

use super::*;

const SEED: u64 = 0x1a2b_3c4d_5e6f_7081;
/// For a long run, set `RANDOM_ROUNDS`, for example to 100000.
const ROUNDS: u64 = 300;
const STEPS: usize = 25;
const DIRECTIONS: [Direction; 4] = [
    Direction::Left,
    Direction::Down,
    Direction::Up,
    Direction::Right,
];

fn rounds() -> u64 {
    match std::env::var("RANDOM_ROUNDS") {
        Ok(number) => number.parse().expect("RANDOM_ROUNDS is a number"),
        Err(_) => ROUNDS,
    }
}

#[test]
fn random_operations_keep_every_rule() {
    for round in 0..rounds() {
        let rng = &mut Rng::with_seed(SEED ^ round);
        let mut tabs = Tabs::default();
        for _ in 0..STEPS {
            let before = panes(&tabs);
            let (next, expected) = step(rng, &tabs, before);
            assert_eq!(panes(&next), expected, "round {round}: {tabs:?}");
            check_rules(&next);
            check_place(next.current(), any_space(rng));
            assert_eq!(Tabs::from_json(&next.to_json()), (next.clone(), None));
            tabs = next;
        }
    }
}

fn panes(tabs: &Tabs) -> BTreeSet<PaneId> {
    let all: Vec<_> = tabs.list().iter().flat_map(|t| t.root.panes()).collect();
    let set: BTreeSet<_> = all.iter().copied().collect();
    assert_eq!(set.len(), all.len(), "a pane is there twice");
    set
}

fn any_space(rng: &mut Rng) -> Space {
    let (x, y) = (rng.u16(0..9), rng.u16(0..9));
    let area = Rect::new(x, y, rng.u16(1..300), rng.u16(1..90));
    Space::new(area, rng.bool())
}

fn any_pane(rng: &mut Rng, tab: &Tab) -> PaneId {
    *rng.choice(&tab.root.panes()).expect("a pane")
}

fn any_direction(rng: &mut Rng) -> Direction {
    DIRECTIONS[rng.usize(0..4)]
}

fn any_flow(rng: &mut Rng) -> Flow {
    any_direction(rng).flow()
}

fn any_zone(rng: &mut Rng) -> Zone {
    let edge = Zone::Edge(any_direction(rng));
    if rng.bool() { Zone::Middle } else { edge }
}

/// The new tabs, and the panes they should have.
fn step(rng: &mut Rng, tabs: &Tabs, mut panes: BTreeSet<PaneId>) -> (Tabs, BTreeSet<PaneId>) {
    let shows = Shows::Shell(Uuid::from_u128(rng.u128(..)));
    let next = match rng.u8(0..18) {
        0..=3 => tabs.split(any_flow(rng), shows),
        4 => tabs.open("", shows),
        5 | 6 => {
            let tab = rng.choice(tabs.list()).expect("a tab");
            let pane = any_pane(rng, tab);
            let next = tabs.close(pane);
            assert_eq!(next.is_none(), panes.len() == 1);
            if next.is_some() {
                panes.remove(&pane);
            }
            return (next.unwrap_or_else(|| tabs.clone()), panes);
        }
        7 if rng.u8(0..4) == 0 => {
            let gone = tabs.current().root.panes().into_iter();
            let gone = gone.filter(|pane| *pane != tabs.current().focused);
            gone.for_each(|pane| assert!(panes.remove(&pane)));
            return (tabs.change(Tab::only), panes);
        }
        8 => tabs.to_new_tab(""),
        10 | 11 => {
            let tab = rng.choice(tabs.list()).expect("a tab");
            let zone = any_zone(rng);
            let next = tabs.drop_new(shows.clone(), any_pane(rng, tab), zone);
            let focused = next.as_ref().map(|next| next.current().focused);
            let shown = next
                .as_ref()
                .zip(focused)
                .map(|(next, pane)| next.shows(pane));
            assert!(shown.is_none_or(|shown| shown == Some(&shows)));
            panes.extend(focused);
            return (next.unwrap_or_else(|| tabs.clone()), panes);
        }
        12 => {
            let tab = rng.choice(tabs.list()).expect("a tab");
            let pane = any_pane(rng, tab);
            let next = tabs.focus_on(pane);
            assert_eq!(next.current().focused, pane);
            return (next, panes);
        }
        9 => Some(tabs.go_to(rng.usize(0..=tabs.list().len()))),
        _ => return (tabs.change(|tab| rearranged(rng, tab)), panes),
    };
    let next = next.unwrap_or_else(|| tabs.clone());
    if next.current().focused != tabs.current().focused {
        panes.insert(next.current().focused);
    }
    (next, panes)
}

fn rearranged(rng: &mut Rng, tab: &Tab) -> Tab {
    match rng.u8(0..10) {
        0 => focus(rng, tab),
        1 => tab.focus_on(any_pane(rng, tab)),
        2 => moved(rng, tab),
        3 => resize(rng, tab),
        4 => drag(rng, tab),
        5 => tab.equal(),
        6 => tab.swap(),
        7 => tab.zoom(),
        8 => {
            use Arrangement::{Columns, Grid, Large, Rows};
            tab.arrange([Columns, Rows, Large, Grid][rng.usize(0..4)])
        }
        _ => dropped(rng, tab),
    }
}

/// Every pane but those at the edge has a neighbor.
fn focus(rng: &mut Rng, tab: &Tab) -> Tab {
    let (space, to) = (any_space(rng), any_direction(rng));
    let next = tab.focus(space, to);
    let area = Rect::new(0, 0, 9_000, 9_000);
    let is_at_edge = touches(&tab.unzoomed(), Space::new(area, false), to);
    assert_eq!(next.focused == tab.focused, is_at_edge, "{tab:?} {to:?}");
    next
}

fn area_of(tab: &Tab, space: Space, pane: PaneId) -> Rect {
    let layout = tab.place(space);
    let placed = layout.panes.iter().find(|placed| placed.pane == pane);
    placed.expect("the pane is shown").area
}

/// Whether the focused pane lies at this edge.
fn touches(tab: &Tab, space: Space, edge: Direction) -> bool {
    let area = area_of(tab, space, tab.focused);
    match edge {
        Direction::Left => area.x == space.area().x,
        Direction::Up => area.y == space.area().y,
        Direction::Right => area.right() == space.area().right(),
        Direction::Down => area.bottom() == space.area().bottom(),
    }
}

fn moved(rng: &mut Rng, tab: &Tab) -> Tab {
    let to = any_direction(rng);
    let next = tab.move_to(to);
    let space = Space::new(Rect::new(0, 0, 9_000, 9_000), false);
    let area = area_of(&next.unzoomed(), space, next.focused);
    assert!(touches(&next.unzoomed(), space, to));
    let whole = match to.flow() {
        Flow::Row => area.height,
        Flow::Column => area.width,
    };
    assert_eq!(whole, 9_000);
    next
}

/// The pane gets the size that was asked for, or there is nothing left to take.
fn resize(rng: &mut Rng, tab: &Tab) -> Tab {
    let (space, flow) = (any_space(rng), any_flow(rng));
    let by = rng.i16(-60..60);
    let next = tab.resize(space, flow, by);
    if tab.unzoomed().place(space).panes.len() < tab.root.count() {
        assert_eq!(&next, tab);
        return next;
    }
    let size = |tab: &Tab| {
        let area = area_of(&tab.unzoomed(), space, tab.focused);
        match flow {
            Flow::Row => i32::from(area.width),
            Flow::Column => i32::from(area.height),
        }
    };
    let left = size(tab) + i32::from(by) - size(&next);
    if left != 0 {
        assert_eq!(left.signum(), i32::from(by.signum()), "{tab:?}");
        let again = next.resize(space, flow, by.signum());
        assert_eq!(size(&again), size(&next), "{tab:?} {by}");
    }
    next
}

fn along(flow: Flow, at: Position) -> u16 {
    match flow {
        Flow::Row => at.x,
        Flow::Column => at.y,
    }
}

/// The border lands on the cell that was asked for, or as near as it can.
fn drag(rng: &mut Rng, tab: &Tab) -> Tab {
    let space = any_space(rng);
    let layout = tab.place(space);
    let Some(border) = rng.choice(&layout.borders) else {
        return tab.clone();
    };
    let to = Position::new(rng.u16(0..310), rng.u16(0..100));
    let next = tab.drag_border(space, border, to);
    let place = |tab: &Tab| {
        let borders = tab.place(space).borders;
        let same = |b: &&Border| b.sides == border.sides;
        let found = borders.iter().find(same).expect("the border is there");
        i32::from(along(border.flow, found.area.as_position()))
    };
    let left = i32::from(along(border.flow, to)) - place(&next);
    if left != 0 {
        let moved = place(&next) - place(tab);
        assert!(moved == 0 || moved.signum() == left.signum());
        assert_eq!(next.drag_border(space, border, to), next);
    }
    next
}

fn dropped(rng: &mut Rng, tab: &Tab) -> Tab {
    let (pane, onto) = (any_pane(rng, tab), any_pane(rng, tab));
    let zone = any_zone(rng);
    let next = tab.drop_pane(pane, onto, zone);
    if pane == onto || is_too_deep(tab, pane, onto, zone) {
        assert_eq!(&next, tab);
    } else {
        assert_eq!(next.focused, pane);
        assert_eq!(next.root.panes(), order_after(tab, pane, onto, zone));
    }
    next
}

fn is_too_deep(tab: &Tab, pane: PaneId, onto: PaneId, zone: Zone) -> bool {
    let Zone::Edge(side) = zone else {
        return false;
    };
    let rest = tab.root.without(pane).expect("others are left");
    rest.beside(onto, pane, side).depth() > MAX_DEPTH
}

/// The panes in reading order after a drop.
fn order_after(tab: &Tab, pane: PaneId, onto: PaneId, zone: Zone) -> Vec<PaneId> {
    let panes = tab.root.panes().into_iter();
    let Zone::Edge(side) = zone else {
        let exchanged = panes.map(|other| match other {
            _ if other == pane => onto,
            _ if other == onto => pane,
            _ => other,
        });
        return exchanged.collect();
    };
    let is_behind = matches!(side, Direction::Right | Direction::Down);
    let pair = if is_behind {
        [onto, pane]
    } else {
        [pane, onto]
    };
    let others = panes.filter(|other| *other != pane);
    let with_pair = others.flat_map(|other| {
        if other == onto {
            pair.to_vec()
        } else {
            vec![other]
        }
    });
    with_pair.collect()
}

fn check_rules(tabs: &Tabs) {
    for tab in tabs.list() {
        check_node(&tab.root, None);
        assert!(tab.root.depth() <= MAX_DEPTH);
        let panes = tab.root.panes();
        assert!(panes.contains(&tab.focused));
        let used: BTreeSet<_> = tab.used.iter().collect();
        assert_eq!(used.len(), tab.used.len());
        assert!(!used.contains(&tab.focused));
        assert!(tab.used.iter().all(|pane| panes.contains(pane)));
        assert!(!tab.zoomed || panes.len() > 1);
        assert!(panes.iter().all(|pane| tabs.shows(*pane).is_some()));
    }
}

fn check_node(node: &Node, around: Option<Flow>) {
    let Node::Split {
        direction,
        children,
    } = node
    else {
        return;
    };
    assert_ne!(Some(*direction), around);
    assert!(children.len() > 1);
    for (weight, child) in children {
        assert!(*weight > 0);
        check_node(child, Some(*direction));
    }
}

/// The parts fill the area and don't overlap, and all panes are shown or only
/// the focused one.
pub(super) fn check_place(tab: &Tab, space: Space) {
    let layout = tab.place(space);
    let borders = layout.borders.iter().map(|border| border.area);
    let parts: Vec<_> = layout.panes.iter().map(|p| p.area).chain(borders).collect();
    let cells: u32 = parts.iter().map(|part| part.area()).sum();
    assert_eq!(cells, space.area().area(), "{tab:?} {space:?}");
    for (at, part) in parts.iter().enumerate() {
        assert_eq!(part.intersection(space.area()), *part);
        assert!(!parts[..at].iter().any(|other| other.intersects(*part)));
    }
    if layout.panes.len() == 1 {
        assert_eq!(layout.panes[0].pane, tab.focused);
    } else {
        assert_eq!(layout.panes.len(), tab.root.count());
        let fits = |p: &Placed| p.area.width >= 20 && p.area.height >= 4;
        assert!(layout.panes.iter().all(fits));
    }
}
