//! The numbers are those of Neovim 0.12, unless a comment says otherwise.

use ratatui::layout::Position;

use super::*;

const WIDE: u16 = 119;

fn widths(tab: &Tab) -> Vec<(char, u16)> {
    let layout = tab.place(space(WIDE, 23));
    let width = |p: &Placed| (letter(tab, p.pane).to_ascii_lowercase(), p.area.width);
    layout.panes.iter().map(width).collect()
}

fn resized(tab: &Tab, by: i16) -> Vec<(char, u16)> {
    widths(&tab.resize(space(WIDE, 23), Flow::Row, by))
}

#[test]
fn a_resize_takes_from_the_next_panes_and_then_from_the_previous_ones() {
    for (focused, by, expected) in [
        ('a', 10, [49, 29, 39]),
        ('a', 70, [109, 1, 7]),
        ('a', -300, [1, 77, 39]),
        ('b', 10, [39, 49, 29]),
        ('b', -10, [39, 29, 49]),
        ('b', 50, [27, 89, 1]),
        ('b', 300, [1, 115, 1]),
        ('c', 10, [39, 29, 49]),
        ('c', 50, [27, 1, 89]),
        ('c', -10, [39, 49, 29]),
    ] {
        let tab = three(focused);
        let expected: Vec<_> = "abc".chars().zip(expected).collect();
        assert_eq!(resized(&tab, by), expected, "{focused} {by}");
    }
}

fn inner_row(focused: char) -> Tab {
    let inner = row([(1, pane('c')), (1, pane('d'))]);
    let right = column([(1, pane('b')), (1, inner)]);
    tab(focused, row([(39, pane('a')), (79, right)]))
}

/// The first case has one cell less in Neovim, which forgets a border there.
#[test]
fn a_row_without_room_gets_it_from_the_row_around_it() {
    let tab = inner_row('d');
    let widths = |by| resized(&tab, by).into_iter().map(|(_, width)| width);
    assert!(widths(40).eq([37, 81, 1, 79]));
    assert!(widths(400).eq([1, 117, 1, 115]));
    assert!(widths(-10).eq([39, 79, 49, 29]));
}

#[test]
fn a_resize_without_a_split_in_its_direction_changes_nothing() {
    let tab = three('b');
    assert_eq!(tab.resize(space(WIDE, 23), Flow::Column, 5), tab);
    assert_eq!(tab.resize(space(3, 1), Flow::Row, 5), tab);
}

#[test]
fn a_resize_never_goes_below_the_minimum() {
    let screen = Space::new(Rect::new(0, 0, 62, 10), true);
    let tab = three('a').resize(screen, Flow::Row, -5);
    assert_eq!(tab.place(screen), three('a').place(screen));
    let screen = Space::new(Rect::new(0, 0, 70, 10), true);
    let layout = three('a').resize(screen, Flow::Row, 50).place(screen);
    let widths: Vec<_> = layout.panes.iter().map(|p| p.area.width).collect();
    assert_eq!(widths, [28, 20, 20]);
}

fn dragged(tab: &Tab, space: Space, from: (u16, u16), to: (u16, u16)) -> Tab {
    let at = Position::from(from);
    let Some(Hit::Border(border)) = tab.hit(space, at) else {
        panic!("no border at {from:?}");
    };
    tab.drag_border(space, &border, Position::from(to))
}

#[test]
fn a_dragged_border_pushes_those_behind_the_smallest_pane() {
    let tab = three('a');
    for (from, to, expected) in [
        (39, 49, [49, 29, 39]),
        (39, 89, [89, 1, 27]),
        (39, 29, [29, 49, 39]),
        (79, 29, [27, 1, 89]),
        (79, 118, [39, 77, 1]),
        (79, 89, [39, 49, 29]),
        (79, 79, [39, 39, 39]),
    ] {
        let tab = dragged(&tab, space(WIDE, 23), (from, 3), (to, 20));
        let widths: Vec<_> = widths(&tab).iter().map(|(_, width)| *width).collect();
        assert_eq!(widths, expected, "{from} to {to}");
    }
}

#[test]
fn an_inner_border_moves_up_and_down() {
    let tab = dragged(&nested('a'), space(7, 7), (5, 3), (0, 1));
    assert_eq!(draw(&tab, 7, 7)[..3], ["AAA|bbb", "AAA|---", "AAA|ccc"]);
}

#[test]
fn a_border_that_is_gone_changes_nothing() {
    let tab = nested('a');
    let Some(Hit::Border(border)) = tab.hit(space(7, 7), Position::new(5, 3)) else {
        panic!("a border");
    };
    let to = Position::new(5, 1);
    let one = tab.only();
    assert_eq!(one.drag_border(space(7, 7), &border, to), one);
    let flat = three('a');
    assert_eq!(flat.drag_border(space(7, 7), &border, to), flat);
    let zoomed = tab.zoom();
    assert_eq!(zoomed.drag_border(space(7, 7), &border, to), zoomed);
}

#[test]
fn a_border_between_other_panes_than_before_does_not_move() {
    let tab = three('a');
    let space = space(WIDE, 23);
    let Some(Hit::Border(border)) = tab.hit(space, Position::new(39, 3)) else {
        panic!("a border");
    };
    let to = Position::new(60, 3);
    let swapped = tab.drop_pane(id('b'), id('c'), Zone::Middle);
    assert_eq!(swapped.drag_border(space, &border, to), swapped);
    let moved = tab.drag_border(space, &border, to);
    assert_ne!(moved, tab);
    let back = moved.drag_border(space, &border, Position::new(39, 3));
    assert_eq!(widths(&back), widths(&tab));
}

#[test]
fn a_resize_ends_the_zoom() {
    let tab = three('a').zoom().resize(space(WIDE, 23), Flow::Row, 10);
    assert_eq!(widths(&tab)[0], ('a', 49));
}
