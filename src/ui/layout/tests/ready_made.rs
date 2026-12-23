use super::*;

fn arranged(focused: char, panes: &str, arrangement: Arrangement) -> Tab {
    let children = panes.chars().map(|letter| (1, pane(letter)));
    tab(focused, split(Flow::Row, children)).arrange(arrangement)
}

#[test]
fn columns_and_rows() {
    let columns = nested('b').arrange(Arrangement::Columns);
    assert_eq!(draw(&columns, 11, 1), ["aaa|BBB|ccc"]);
    let rows = nested('b').arrange(Arrangement::Rows);
    assert_eq!(draw(&rows, 1, 5), ["a", "-", "B", "-", "c"]);
}

#[test]
fn the_focused_pane_is_the_large_one() {
    let tab = arranged('b', "abc", Arrangement::Large);
    assert_eq!(
        draw(&tab, 11, 3),
        [
            "BBBBBB|aaaa", //
            "BBBBBB|----",
            "BBBBBB|cccc",
        ]
    );
    let two = arranged('b', "ab", Arrangement::Large);
    assert_eq!(draw(&two, 11, 1), ["BBBBBB|aaaa"]);
}

#[test]
fn a_grid_has_as_many_columns_as_rows_or_one_more() {
    let grid = |panes| draw(&arranged('a', panes, Arrangement::Grid), 11, 5);
    assert_eq!(grid("ab")[0], "AAAAA|bbbbb");
    let two = ["AAAAA|bbbbb", "-----------", "ccccc|ddddd"];
    let [first, line, second] = two;
    assert_eq!(grid("abcd"), [first, first, line, second, second]);
    let five = grid("abcde");
    assert_eq!([&five[0], &five[4]], ["AAA|bbb|ccc", "ddddd|eeeee"]);
    let seven = grid("abcdefg");
    let rows = [&seven[0], &seven[2], &seven[4]];
    assert_eq!(rows, ["AAA|bbb|ccc", "ddddd|eeeee", "fffff|ggggg"]);
}

#[test]
fn one_pane_stays_as_it_is_and_the_focus_too() {
    use Arrangement::{Columns, Grid, Large, Rows};
    for arrangement in [Columns, Rows, Large, Grid] {
        let one = tab('a', pane('a'));
        assert_eq!(one.arrange(arrangement), one);
        let tab = nested('a').focus_on(id('c')).arrange(arrangement);
        assert_eq!(tab.focused(), id('c'));
        assert_eq!(tab.last_focused(), Some(id('a')));
    }
}
