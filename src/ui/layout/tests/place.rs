use ratatui::layout::Position;

use super::*;

fn real(width: u16, height: u16, titles: bool) -> Space {
    Space::new(Rect::new(0, 0, width, height), titles)
}

fn shown(tab: &Tab, space: Space) -> String {
    let layout = tab.place(space);
    layout.panes.iter().map(|p| letter(tab, p.pane)).collect()
}

#[test]
fn a_border_has_a_cell_of_its_own() {
    assert_eq!(
        draw(&nested('a'), 7, 5),
        [
            "AAA|bbb", //
            "AAA|bbb", "AAA|---", "AAA|ccc", "AAA|ccc",
        ]
    );
}

#[test]
fn the_rest_goes_to_the_last_children() {
    assert_eq!(draw(&three('b'), 9, 1), ["aa|BB|ccc"]);
    assert_eq!(draw(&three('b'), 10, 1), ["aa|BBB|ccc"]);
    assert_eq!(draw(&three('b'), 11, 1), ["aaa|BBB|ccc"]);
}

#[test]
fn nobody_gets_less_than_the_minimum() {
    let children = [(1, pane('a')), (1000, pane('b')), (3, pane('c'))];
    let tab = tab('b', row(children));
    assert_eq!(draw(&tab, 9, 1), ["a|BBBBB|c"]);
    assert_eq!(draw(&tab, 5, 1), ["a|B|c"]);
    assert_eq!(draw(&tab, 4, 1), ["BBBB"]);
}

#[test]
fn below_20_by_4_only_the_focused_pane_is_shown() {
    let tab = nested('c');
    assert_eq!(shown(&tab, real(41, 9, false)), "abC");
    assert_eq!(shown(&tab, real(40, 9, false)), "C");
    assert_eq!(shown(&tab, real(41, 8, false)), "C");
    assert_eq!(shown(&tab, real(1, 1, false)), "C");
    assert_eq!(shown(&tab, real(41, 9, false)), "abC");
}

#[test]
fn every_size_is_filled_without_gaps_or_overlaps() {
    for tab in [three('a'), nested('b')] {
        for (width, height) in (1..=90).flat_map(|w| (1..=20).map(move |h| (w, h))) {
            random::check_place(&tab, real(width, height, true));
        }
    }
}

#[test]
fn an_empty_area_or_one_at_the_end_of_the_screen_is_fine() {
    assert_eq!(shown(&nested('a'), real(0, 0, true)), "A");
    let end = Rect {
        x: u16::MAX - 5,
        y: u16::MAX - 1,
        width: 100,
        height: 100,
    };
    let layout = nested('a').place(Space::new(end, true));
    assert_eq!(layout.panes[0].area.width, 5);
}

#[test]
fn the_largest_possible_screen_is_fine() {
    let space = real(u16::MAX, u16::MAX, true);
    let tab = nested('a');
    assert_eq!(shown(&tab, space), "Abc");
    let tab = tab.focus(space, Direction::Right);
    let tab = tab.resize(space, Flow::Row, i16::MAX);
    let areas = tab.place(space).panes.into_iter().map(|p| p.area.width);
    assert_eq!(areas.collect::<Vec<_>>(), [20, 65_514, 65_514]);
    let right = tab.focus(space, Direction::Down).focused();
    assert_eq!(right, id('c'));
}

#[test]
fn a_title_takes_the_first_line() {
    let layout = tab('a', pane('a')).place(real(30, 5, true));
    assert_eq!(layout.panes[0].title, Some(Rect::new(0, 0, 30, 1)));
    assert_eq!(layout.panes[0].inner, Rect::new(0, 1, 30, 4));
    let layout = tab('a', pane('a')).place(real(30, 5, false));
    assert_eq!(layout.panes[0].title, None);
    assert_eq!(layout.panes[0].inner, layout.panes[0].area);
}

#[test]
fn a_single_line_is_for_the_contents() {
    let layout = tab('a', pane('a')).place(real(30, 1, true));
    assert_eq!(layout.panes[0].title, None);
    assert_eq!(layout.panes[0].inner, Rect::new(0, 0, 30, 1));
}

#[test]
fn a_position_belongs_to_a_title_a_pane_or_a_border() {
    let tab = nested('a');
    let hit = |x, y| tab.hit(real(41, 9, true), Position { x, y });
    assert_eq!(hit(0, 0), Some(Hit::Title(id('a'))));
    assert_eq!(hit(0, 1), Some(Hit::Pane(id('a'))));
    assert_eq!(hit(40, 5), Some(Hit::Title(id('c'))));
    assert_eq!(hit(40, 8), Some(Hit::Pane(id('c'))));
    assert_eq!(hit(41, 8), None);
    let Some(Hit::Border(upright)) = hit(20, 4) else {
        panic!("a border");
    };
    assert_eq!(upright.flow, Flow::Row);
    assert_eq!(upright.area, Rect::new(20, 0, 1, 9));
    let Some(Hit::Border(level)) = hit(30, 4) else {
        panic!("a border");
    };
    assert_eq!(level.flow, Flow::Column);
    assert_eq!(level.area, Rect::new(21, 4, 20, 1));
}

#[test]
fn a_zoomed_pane_covers_the_others() {
    let tab = nested('b').zoom();
    assert_eq!(draw(&tab, 7, 1), ["BBBBBBB"]);
    assert_eq!(draw(&tab.zoom(), 7, 3)[0], "aaa|BBB");
}

#[test]
fn the_outer_quarters_split_and_the_middle_swaps() {
    use Direction::{Down, Left, Right, Up};
    let tab = tab('a', pane('a'));
    let zone = |x, y| tab.drop_zone(real(40, 8, false), Position { x, y });
    for (x, y, expected) in [
        (0, 4, Zone::Edge(Left)),
        (9, 4, Zone::Edge(Left)),
        (10, 4, Zone::Middle),
        (29, 4, Zone::Middle),
        (30, 4, Zone::Edge(Right)),
        (20, 1, Zone::Edge(Up)),
        (20, 2, Zone::Middle),
        (20, 5, Zone::Middle),
        (20, 6, Zone::Edge(Down)),
        // In a corner, the nearer side wins.
        (1, 1, Zone::Edge(Left)),
        (9, 0, Zone::Edge(Up)),
        (39, 6, Zone::Edge(Right)),
    ] {
        assert_eq!(zone(x, y), Some((id('a'), expected)), "{x}, {y}");
    }
    assert_eq!(zone(40, 4), None);
}
