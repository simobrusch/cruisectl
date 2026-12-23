use super::*;

/// A story with its ID, title and person.
struct Item(&'static str, &'static str, &'static str);

impl Entry for Item {
    type Id = &'static str;

    fn id(&self) -> Self::Id {
        self.0
    }

    fn spot(&self) -> Spot {
        Spot::Session(uuid::Uuid::nil())
    }

    fn texts(&self) -> Vec<&str> {
        vec![self.0, self.1, self.2]
    }
}

fn items(ids: &[&'static str]) -> Vec<Item> {
    ids.iter().map(|id| Item(id, "", "")).collect()
}

fn list_of(ids: &[&'static str]) -> ListState<&'static str> {
    let list = ListState::new();
    list.update(&items(ids));
    list
}

#[test]
fn it_starts_at_the_top() {
    assert_eq!(list_of(&["a", "b"]).current(), Some("a"));
    assert_eq!(list_of(&[]).current(), None);
}

#[test]
fn moving_stops_at_both_ends() {
    let mut list = list_of(&["a", "b", "c"]);

    list.move_by(-1);
    assert_eq!(list.current(), Some("a"));
    list.move_by(2);
    assert_eq!(list.current(), Some("c"));
    list.move_by(5);
    assert_eq!(list.current(), Some("c"));
    list.top();
    assert_eq!(list.current(), Some("a"));
    list.bottom();
    assert_eq!(list.current(), Some("c"));
}

#[test]
fn an_empty_list_survives_every_command() {
    let mut list = list_of(&[]);

    for cmd in [Cmd::MoveDown, Cmd::MoveUp, Cmd::Top, Cmd::Bottom] {
        assert!(list.on_cmd(cmd));
        assert_eq!(list.current(), None);
    }
    list.toggle_select();
    assert_eq!(list.selected(), [""; 0]);
}

#[test]
fn half_a_page_goes_by_the_visible_rows() {
    let mut list = list_of(&["a", "b", "c", "d", "e", "f"]);
    list.scroll(0..1, 0..1, 6, 4);

    list.half_page(1);
    assert_eq!(list.current(), Some("c"));
    list.half_page(-1);
    assert_eq!(list.current(), Some("a"));

    list.scroll(0..1, 0..1, 6, 1);
    list.half_page(1);
    assert_eq!(list.current(), Some("b"), "at least one row");
}

#[test]
fn the_cursor_stays_on_its_item_when_others_come_first() {
    let mut list = list_of(&["a", "b", "c"]);
    list.move_by(1);

    list.update(&items(&["x", "y", "a", "b", "c"]));

    assert_eq!(list.current(), Some("b"));
}

#[test]
fn the_cursor_goes_to_the_nearest_row_when_its_item_disappears() {
    let cases: [(&[&'static str], &str); 4] = [
        (&["a", "c", "d"], "c"),
        (&["x", "y", "a", "c"], "c"),
        (&["x", "a"], "a"),
        (&["x"], "x"),
    ];
    for (left, expected) in cases {
        let mut list = list_of(&["a", "b", "c", "d"]);
        list.move_by(1);

        list.update(&items(left));

        assert_eq!(list.current(), Some(expected), "{left:?}");
    }
}

#[test]
fn the_filter_matches_any_text_without_regard_to_case() {
    let all = [
        Item("PAY-1", "Pay by card", "Lena"),
        Item("PAY-2", "ÜBERSICHT\tzeigen", "Jonas"),
    ];
    let cases = [
        ("pay-1", vec!["PAY-1"]),
        ("CARD", vec!["PAY-1"]),
        ("jonas", vec!["PAY-2"]),
        ("übersicht zeigen", vec!["PAY-2"]),
        (" lena ", vec!["PAY-1"]),
        ("pay", vec!["PAY-1", "PAY-2"]),
        ("", vec!["PAY-1", "PAY-2"]),
        ("nobody", vec![]),
    ];
    for (filter, expected) in cases {
        let mut list = ListState::new();
        list.set_filter(filter);
        let matching = all.iter().filter(|item| list.matches(*item));
        let ids: Vec<_> = matching.map(Entry::id).collect();
        assert_eq!(ids, expected, "{filter}");
    }
}

#[test]
fn a_filter_moves_the_cursor_to_a_match_and_leaves_it_there() {
    let all = items(&["a1", "b1", "a2", "b2"]);
    let mut list = ListState::new();
    list.update(&all);
    list.move_by(1);

    list.set_filter("a");
    list.update(&all);
    assert_eq!(list.current(), Some("a2"));
    assert_eq!(list.position(), Some((2, 2)));

    list.set_filter("");
    list.update(&all);
    assert_eq!(list.current(), Some("a2"));
}

#[test]
fn a_filter_without_matches_does_not_lose_the_place() {
    let all = items(&["a", "b", "c"]);
    let mut list = ListState::new();
    list.update(&all);
    list.bottom();

    list.set_filter("zzz");
    list.update(&all);
    assert_eq!(list.current(), None);

    list.set_filter("");
    list.update(&all);
    assert_eq!(list.current(), Some("c"));
}

#[test]
fn next_and_previous_match_need_a_filter() {
    let all = items(&["a1", "b", "a2"]);
    let mut list = ListState::new();
    list.update(&all);

    list.on_cmd(Cmd::NextMatch);
    assert_eq!(list.current(), Some("a1"));

    list.set_filter("a");
    list.update(&all);
    list.on_cmd(Cmd::NextMatch);
    assert_eq!(list.current(), Some("a2"));
    list.on_cmd(Cmd::PreviousMatch);
    assert_eq!(list.current(), Some("a1"));
}

#[test]
fn the_selection_keeps_the_order_of_the_list() {
    let mut list = list_of(&["a", "b", "c"]);
    list.bottom();
    list.toggle_select();
    list.top();
    list.toggle_select();
    list.update(&items(&["a", "b", "c"]));
    assert_eq!(list.selected(), ["a", "c"]);

    list.toggle_select();
    assert_eq!(list.selected(), ["c"]);
}

#[test]
fn hidden_items_stay_selected_but_deleted_ones_do_not() {
    let mut list = list_of(&["a", "b"]);
    list.toggle_select();
    list.move_by(1);
    list.toggle_select();

    list.set_filter("b");
    list.update(&items(&["a", "b"]));
    assert_eq!(list.selected(), ["a", "b"]);

    list.update(&items(&["b"]));
    assert_eq!(list.selected(), ["b"]);
}

#[test]
fn back_clears_the_selection_then_the_filter_then_goes_back() {
    let mut list = list_of(&["a", "b"]);
    list.toggle_select();
    list.set_filter("a");

    assert!(list.on_cmd(Cmd::Back));
    assert_eq!((list.selected().len(), list.filter()), (0, "a"));
    assert!(list.on_cmd(Cmd::Back));
    assert_eq!(list.filter(), "");
    assert!(!list.on_cmd(Cmd::Back), "nothing is left to clear");
}

#[test]
fn scrolling_shows_the_cursor_with_its_heading() {
    let list = list_of(&["a"]);

    assert_eq!(list.scroll(0..2, 1..2, 20, 5), 0);
    // Down: the row comes in at the bottom.
    assert_eq!(list.scroll(6..7, 6..7, 20, 5), 2);
    // Inside the visible part nothing moves.
    assert_eq!(list.scroll(3..4, 3..4, 20, 5), 2);
    // Up: the heading above the row comes in as well.
    assert_eq!(list.scroll(0..2, 1..2, 20, 5), 0);
    // The end stays at the bottom when rows disappear.
    assert_eq!(list.scroll(18..20, 18..19, 20, 5), 15);
    assert_eq!(list.scroll(5..6, 5..6, 8, 5), 3);
    // More than fits: the row itself counts.
    assert_eq!(list.scroll(0..12, 11..12, 20, 5), 7);
}

#[test]
fn half_pages_go_through_an_item_taller_than_the_screen() {
    let mut list = list_of(&["a", "b"]);
    let draw = |list: &ListState<&str>, height| list.scroll(0..12, 2..12, 14, height);
    assert_eq!(draw(&list, 4), 0, "the heading comes first");

    let mut offsets = Vec::new();
    while list.current() == Some("a") {
        list.half_page(1);
        offsets.push(draw(&list, 4));
    }
    assert_eq!(offsets[..4], [2, 4, 6, 8], "12 lines, the last 4 in view");
    assert_eq!(offsets.len(), 5, "then the next item");

    list.move_by(-1);
    assert_eq!(draw(&list, 4), 0, "it starts again at its start");
    list.bottom();
    list.top();
    list.half_page(1);
    list.top();
    assert_eq!(draw(&list, 4), 0);
    // A larger window has less to scroll.
    list.half_page(1);
    assert_eq!(draw(&list, 11), 1);
}

#[test]
fn a_newer_item_does_not_interrupt_reading_a_tall_one() {
    let mut list = ListState::following_first();
    list.update(&items(&["b", "a"]));
    list.scroll(0..12, 2..12, 14, 4);
    list.half_page(1);
    list.update(&items(&["c", "b", "a"]));
    assert_eq!(list.current(), Some("b"));
}
