//! Unless a comment says otherwise, Neovim 0.12 without settings does the same.

use super::*;
use Direction::{Down, Left, Right, Up};

#[test]
fn a_new_pane_appears_on_the_left_or_above_and_gets_the_focus() {
    let one = tab('a', pane('a'));
    let two = one.split(id('b'), Flow::Row).expect("room");
    assert_eq!(draw(&two, 7, 1), ["BBB|aaa"]);
    assert_eq!(two.last_focused(), Some(id('a')));
    let three = two.split(id('c'), Flow::Row).expect("room");
    assert_eq!(draw(&three, 11, 1), ["CCC|bbb|aaa"]);
    let four = two.split(id('c'), Flow::Column).expect("room");
    assert_eq!(draw(&four, 7, 3), ["CCC|aaa", "---|aaa", "bbb|aaa"]);
}

#[test]
fn a_split_makes_only_its_own_direction_equal() {
    let tab = tab('b', row([(1, pane('a')), (5, pane('b'))]));
    let below = tab.split(id('c'), Flow::Column).expect("room");
    assert_eq!(draw(&below, 7, 3), ["a|CCCCC", "a|-----", "a|bbbbb"]);
    let beside = tab.split(id('c'), Flow::Row).expect("room");
    assert_eq!(draw(&beside, 8, 1), ["aa|CC|bb"]);
}

#[test]
fn rows_that_a_split_does_not_touch_keep_their_sizes() {
    let above = row([(1, pane('a')), (5, pane('b'))]);
    let tab = tab('c', column([(1, above), (1, pane('c'))]));
    let tab = tab.split(id('d'), Flow::Row).expect("room");
    assert_eq!(draw(&tab, 7, 3), ["a|bbbbb", "-------", "DDD|ccc"]);
}

#[test]
fn a_split_ends_where_the_limits_are() {
    let mut deep = tab('a', pane('a'));
    for level in 0..MAX_DEPTH {
        let flow = [Flow::Row, Flow::Column][level % 2];
        deep = deep.split(PaneId(level as u64), flow).expect("room");
    }
    assert_eq!(deep.root.depth(), MAX_DEPTH);
    assert_eq!(deep.split(PaneId(99), Flow::Row), None);
    let deep = deep.split(PaneId(99), Flow::Column).expect("room");
    assert_eq!(deep.move_to(Down), deep);
    let (other, onto) = (PaneId(30), PaneId(31));
    assert_eq!(deep.drop_pane(other, onto, Zone::Edge(Left)), deep);
    assert_ne!(deep.move_to(Right), deep);

    let mut wide = tab('a', pane('a'));
    for number in 1..MAX_PANES {
        let pane = PaneId(1000 + number as u64);
        wide = wide.split(pane, Flow::Row).expect("room");
    }
    assert_eq!(wide.split(PaneId(1), Flow::Row), None);
}

#[test]
fn a_pane_cannot_be_there_twice() {
    assert_eq!(three('a').split(id('b'), Flow::Row), None);
}

#[test]
fn after_a_close_the_next_pane_has_the_focus_or_else_the_previous_one() {
    let close = |tab: Tab| tab.close(tab.focused).expect("others are left");
    assert_eq!(draw(&close(three('a')), 7, 1), ["BBB|ccc"]);
    assert_eq!(draw(&close(three('b')), 7, 1), ["aaa|CCC"]);
    assert_eq!(draw(&close(three('c')), 7, 1), ["aaa|BBB"]);
    assert_eq!(draw(&close(nested('a')), 3, 3), ["BBB", "---", "ccc"]);
    assert_eq!(draw(&close(nested('b')), 7, 1), ["aaa|CCC"]);
    assert_eq!(tab('a', pane('a')).close(id('a')), None);
}

#[test]
fn a_close_remembers_the_last_used_pane_if_it_still_can() {
    let tab = three('a').focus_on(id('b'));
    let next = tab.close(id('b')).expect("others are left");
    assert_eq!(next.focused(), id('c'));
    assert_eq!(next.last_focused(), Some(id('a')));
    let used = three('c').focus_on(id('b')).close(id('b'));
    assert_eq!(used.expect("others are left").last_focused(), None);
}

#[test]
fn closing_another_pane_leaves_the_focus() {
    let tab = three('c').focus_on(id('b'));
    let tab = tab.close(id('c')).expect("others are left");
    assert_eq!(draw(&tab, 7, 1), ["aaa|BBB"]);
    assert_eq!(tab.last_focused(), None);
    assert_eq!(tab.close(id('z')), Some(tab));
}

/// `a` and `b` above, with sizes set by hand, and a row of others below.
fn uneven_above(focused: char, below: &str) -> Tab {
    let above = row([(1, pane('a')), (5, pane('b'))]);
    let below = below.chars().map(|letter| (1, pane(letter)));
    let below = split(Flow::Row, below);
    tab(focused, column([(1, above), (1, below)]))
}

#[test]
fn a_close_beside_the_focus_makes_only_that_split_equal() {
    let tab = uneven_above('e', "cde").close(id('e')).expect("others");
    assert_eq!(draw(&tab, 7, 3), ["a|bbbbb", "-------", "ccc|DDD"]);
    let tab = uneven_above('d', "cde").close(id('e')).expect("others");
    assert_eq!(draw(&tab, 7, 3), ["a|bbbbb", "-------", "ccc|DDD"]);
}

#[test]
fn any_other_close_makes_the_whole_tab_equal_in_that_direction() {
    let gone = uneven_above('d', "cd").close(id('d')).expect("others");
    assert_eq!(draw(&gone, 7, 3), ["aaa|bbb", "-------", "CCCCCCC"]);
    let elsewhere = uneven_above('a', "cde").close(id('e')).expect("others");
    assert_eq!(draw(&elsewhere, 7, 3), ["AAA|bbb", "-------", "ccc|ddd"]);
}

/// What was beside the closed pane takes the place of the outermost split. For
/// Neovim, that is still the split that lost the pane.
#[test]
fn when_the_outermost_split_disappears_the_rest_keeps_its_proportions() {
    let below = row([(1, pane('c')), (5, pane('d'))]);
    let right = column([(1, pane('b')), (1, below)]);
    let tab = tab('a', row([(1, pane('a')), (1, right)]));
    let tab = tab.close(id('a')).expect("others");
    assert_eq!(draw(&tab, 7, 3), ["BBBBBBB", "-------", "c|ddddd"]);
}

#[test]
fn a_pane_that_leaves_a_split_of_the_other_direction_makes_everything_equal() {
    let left = column([(1, pane('a')), (3, pane('b'))]);
    let right = column([(1, pane('c')), (1, pane('d')), (3, pane('e'))]);
    let tab = tab('d', row([(1, left), (3, right)])).move_to(Right);
    assert_eq!(
        draw(&tab, 11, 3),
        ["aaa|ccc|DDD", "---|---|DDD", "bbb|eee|DDD"]
    );
}

/// Closing `d` makes the columns equal, and leaves the widths of `b` and `c`.
#[test]
fn a_close_keeps_the_sizes_in_the_other_direction() {
    let above = row([(1, pane('b')), (3, pane('c'))]);
    let right = column([(1, above), (1, pane('d'))]);
    let tab = tab('d', row([(4, pane('a')), (8, right)]));
    let tab = tab.close(id('d')).expect("others are left");
    assert_eq!(draw(&tab, 14, 1), ["aaaa|BB|cccccc"]);
}

#[test]
fn only_keeps_the_focused_pane() {
    let tab = nested('a').focus_on(id('b')).only();
    assert_eq!(tab.root, pane('b'));
    assert_eq!(tab.last_focused(), None);
}

#[test]
fn the_focus_goes_to_the_neighbor_with_the_longest_border() {
    let left = column([(1, pane('a')), (3, pane('b'))]);
    let right = column([(3, pane('c')), (1, pane('d'))]);
    let tab = tab('b', row([(1, left), (1, right)]));
    let go = |tab: &Tab, to| tab.focus(space(7, 9), to);
    assert_eq!(
        draw(&tab, 7, 9),
        [
            "aaa|ccc", //
            "aaa|ccc", "---|ccc", "BBB|ccc", "BBB|ccc", "BBB|ccc", "BBB|---", "BBB|ddd", "BBB|ddd",
        ]
    );
    assert_eq!(go(&tab, Right).focused(), id('c'));
    assert_eq!(go(&tab, Up).focused(), id('a'));
    assert_eq!(go(&go(&tab, Up), Right).focused(), id('c'));
    assert_eq!(go(&tab, Left), tab);
    assert_eq!(go(&tab, Down), tab);
}

/// Neovim goes by the line of the cursor instead. An odd number of lines can't
/// be shared equally, so one cell less is still a tie for a used pane.
#[test]
fn on_a_tie_the_last_used_pane_gets_the_focus() {
    for height in [21, 20] {
        let space = space(41, height);
        let first = if height == 21 { 'b' } else { 'c' };
        assert_eq!(nested('a').focus(space, Right).focused(), id(first));
        for last in ['b', 'c'] {
            let tab = nested(last).focus(space, Left);
            assert_eq!(tab.focused(), id('a'));
            assert_eq!(tab.last_focused(), Some(id(last)));
            assert_eq!(tab.focus(space, Right).focused(), id(last), "{height}");
        }
    }
}

#[test]
fn a_tie_remembers_more_than_the_last_pane() {
    let right = column([(1, pane('b')), (1, pane('c')), (1, pane('d'))]);
    let above = row([(1, pane('a')), (1, right)]);
    let tab = tab('b', column([(9, above), (1, pane('e'))]));
    let tab = ['d', 'e', 'a']
        .map(id)
        .into_iter()
        .fold(tab, |tab, to| tab.focus_on(to));
    assert_eq!(tab.used, ['e', 'd', 'b'].map(id));
    let next = |tab: &Tab| tab.focus(space(41, 41), Right).focused();
    assert_eq!(next(&tab), id('d'));
    let tab = tab.close(id('d')).expect("others");
    assert_eq!(tab.used, ['e', 'b'].map(id));
    assert_eq!(next(&tab), id('b'));
}

#[test]
fn the_focus_also_moves_when_only_one_pane_is_shown() {
    let tab = nested('a').focus(space(1, 1), Right);
    assert_eq!(draw(&tab, 1, 1), ["B"]);
    let tab = tab.focus(space(1, 1), Down);
    assert_eq!(draw(&tab, 1, 1), ["C"]);
}

/// As in tmux; Neovim has no zoom.
#[test]
fn a_new_focus_ends_the_zoom() {
    let tab = nested('b').zoom();
    assert!(tab.is_zoomed());
    assert!(tab.focus(space(7, 3), Right).is_zoomed());
    assert!(tab.focus_on(id('b')).is_zoomed());
    let tab = tab.focus(space(7, 3), Left);
    assert_eq!(draw(&tab, 7, 1 + 2)[0], "AAA|bbb");
    assert!(!super::tab('a', pane('a')).zoom().is_zoomed());
}

#[test]
fn a_pane_moves_to_the_edge_of_the_tab() {
    let tab = three('b');
    assert_eq!(draw(&tab.move_to(Left), 11, 1), ["BBB|aaa|ccc"]);
    assert_eq!(draw(&tab.move_to(Right), 11, 1), ["aaa|ccc|BBB"]);
    let below = tab.move_to(Down);
    assert_eq!(draw(&below, 7, 3), ["aaa|ccc", "-------", "BBBBBBB"]);
    assert_eq!(draw(&below.move_to(Right), 11, 1), ["aaa|ccc|BBB"]);
    let up = nested('c').move_to(Up);
    assert_eq!(draw(&up, 7, 3)[..2], ["CCCCCCC", "-------"]);
    let one = super::tab('a', pane('a'));
    assert_eq!(one.move_to(Up), one);
}

#[test]
fn equal_gives_every_pane_its_part() {
    let right = column([(1, pane('b')), (9, pane('c'))]);
    let tab = tab('a', row([(7, pane('a')), (1, right)])).equal();
    assert_eq!(draw(&tab, 7, 3), ["AAA|bbb", "AAA|---", "AAA|ccc"]);
}

/// The panes take their sizes along, and the focus stays where it was.
#[test]
fn swap_exchanges_with_the_next_pane_or_else_the_previous_one() {
    let children = [(1, pane('a')), (2, pane('b')), (3, pane('c'))];
    let children = row(children);
    let swapped = tab('a', children.clone()).swap();
    assert_eq!(draw(&swapped, 8, 1), ["BB|a|ccc"]);
    assert_eq!(swapped.last_focused(), Some(id('a')));
    assert_eq!(draw(&tab('c', children).swap(), 8, 1), ["a|ccc|BB"]);
}

#[test]
fn swap_needs_a_pane_next_to_it_in_the_same_split() {
    let tab = nested('a');
    assert_eq!(tab.swap(), tab);
    assert_eq!(panes_of(&nested('b').swap()), "aCb");
}

#[test]
fn a_pane_can_get_a_tab_of_its_own() {
    let (rest, own) = three('b').to_new_tab("new").expect("others are left");
    assert_eq!(draw(&rest, 7, 1), ["aaa|CCC"]);
    assert_eq!(own, Tab::new("new", id('b')));
    assert_eq!(tab('a', pane('a')).to_new_tab(""), None);
}

/// Neovim has no such command.
#[test]
fn a_pane_dropped_on_an_edge_splits_there() {
    let tab = nested('a');
    let drop = |side| tab.drop_pane(id('c'), id('a'), Zone::Edge(side));
    assert_eq!(draw(&drop(Left), 11, 1), ["CCC|aaa|bbb"]);
    assert_eq!(draw(&drop(Right), 11, 1), ["aaa|CCC|bbb"]);
    assert_eq!(draw(&drop(Up), 7, 3), ["CCC|bbb", "---|bbb", "aaa|bbb"]);
    assert_eq!(draw(&drop(Down), 7, 3), ["aaa|bbb", "---|bbb", "CCC|bbb"]);
    assert_eq!(drop(Up).last_focused(), Some(id('a')));
}

#[test]
fn a_pane_dropped_on_the_middle_swaps_and_the_places_keep_their_sizes() {
    let children = [(1, pane('a')), (2, pane('b')), (3, pane('c'))];
    let tab = tab('b', row(children));
    let tab = tab.drop_pane(id('a'), id('c'), Zone::Middle);
    assert_eq!(draw(&tab, 8, 1), ["c|bb|AAA"]);
}

#[test]
fn a_drop_on_itself_or_with_an_unknown_pane_changes_nothing() {
    let tab = nested('a').zoom();
    for zone in [Zone::Middle, Zone::Edge(Left)] {
        assert_eq!(tab.drop_pane(id('b'), id('b'), zone), tab);
        assert_eq!(tab.drop_pane(id('b'), id('z'), zone), tab);
        assert_eq!(tab.drop_pane(id('z'), id('b'), zone), tab);
    }
}
