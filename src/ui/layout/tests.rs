//! Small arrangements are drawn as text: a letter fills the area of its pane,
//! and the focused pane has capital letters.

mod moves;
mod place;
mod random;
mod ready_made;
mod saved;
mod sizes;
mod tabs;
mod tree;

use ratatui::layout::{Rect, Size};

use super::*;

/// The smallest pane has one cell, as in Neovim, so that drawings stay small.
fn space(width: u16, height: u16) -> Space {
    Space::new(Rect::new(0, 0, width, height), false).with_minimum(Size::new(1, 1))
}

fn id(letter: char) -> PaneId {
    PaneId(u64::from(letter))
}

fn pane(letter: char) -> Node {
    Node::Pane(id(letter))
}

fn split(direction: Flow, children: impl IntoIterator<Item = (Weight, Node)>) -> Node {
    let children = children.into_iter().collect();
    Node::Split {
        direction,
        children,
    }
}

fn row<const N: usize>(children: [(Weight, Node); N]) -> Node {
    split(Flow::Row, children)
}

fn column<const N: usize>(children: [(Weight, Node); N]) -> Node {
    split(Flow::Column, children)
}

fn tab(focused: char, root: Node) -> Tab {
    Tab {
        root,
        ..Tab::new("", id(focused))
    }
}

/// `a`, `b` and `c` side by side.
fn three(focused: char) -> Tab {
    let children = [(1, pane('a')), (1, pane('b')), (1, pane('c'))];
    tab(focused, row(children))
}

/// `a` on the left, `b` above `c` on the right.
fn nested(focused: char) -> Tab {
    let right = column([(1, pane('b')), (1, pane('c'))]);
    tab(focused, row([(1, pane('a')), (1, right)]))
}

fn letter(tab: &Tab, pane: PaneId) -> char {
    let letter = u32::try_from(pane.0).ok().and_then(char::from_u32);
    let letter = letter.expect("a letter");
    if pane == tab.focused {
        letter.to_ascii_uppercase()
    } else {
        letter
    }
}

fn draw(tab: &Tab, width: u16, height: u16) -> Vec<String> {
    let layout = tab.place(space(width, height));
    let cell = |x, y| {
        let at = ratatui::layout::Position { x, y };
        let pane = layout.panes.iter().find(|p| p.area.contains(at));
        let border = layout.borders.iter().find(|b| b.area.contains(at));
        match (pane, border) {
            (Some(pane), None) => letter(tab, pane.pane),
            (None, Some(border)) if border.flow == Flow::Row => '|',
            (None, Some(_)) => '-',
            _ => '?',
        }
    };
    (0..height)
        .map(|y| (0..width).map(|x| cell(x, y)).collect())
        .collect()
}

fn panes_of(tab: &Tab) -> String {
    let panes = tab.root.panes();
    panes.into_iter().map(|pane| letter(tab, pane)).collect()
}
