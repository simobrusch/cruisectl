use super::*;

fn shell(number: u128) -> Shows {
    Shows::Shell(Uuid::from_u128(number))
}

fn names(tabs: &Tabs) -> Vec<&str> {
    tabs.list().iter().map(Tab::name).collect()
}

fn four() -> Tabs {
    let open = |tabs: Tabs, name| tabs.open(name, shell(0)).expect("room");
    let tabs = Tabs::new("1", shell(0));
    ["2", "3", "4"].into_iter().fold(tabs, open)
}

#[test]
fn a_split_shows_something_of_its_own() {
    let tabs = Tabs::new("", shell(1));
    let first = tabs.current().focused();
    let tabs = tabs.split(Flow::Row, shell(2)).expect("room");
    let second = tabs.current().focused();
    assert_eq!(tabs.shows(first), Some(&shell(1)));
    assert_eq!(tabs.shows(second), Some(&shell(2)));
    let tabs = tabs.show(first, shell(3));
    assert_eq!(tabs.shows(first), Some(&shell(3)));
    assert_eq!(tabs.show(PaneId(77), shell(3)), tabs);
}

#[test]
fn an_id_is_never_given_out_again() {
    let tabs = Tabs::new("", shell(1));
    let split = |tabs: &Tabs| tabs.split(Flow::Row, shell(2)).expect("room");
    let two = split(&tabs);
    let gone = two.current().focused();
    let two = split(&two.close(gone).expect("one is left"));
    assert_ne!(two.current().focused(), gone);
}

#[test]
fn a_change_forgets_what_closed_panes_showed() {
    let tabs = Tabs::new("", shell(1));
    let first = tabs.current().focused();
    let tabs = tabs.split(Flow::Row, shell(2)).expect("room");
    let tabs = tabs.change(Tab::only);
    assert_eq!(tabs.shows(first), None);
    assert_eq!(tabs.current().root().count(), 1);
}

#[test]
fn a_change_cannot_bring_in_foreign_panes() {
    let tabs = Tabs::new("", shell(1));
    assert_eq!(tabs.change(|_| three('a')), tabs);
}

#[test]
fn a_new_tab_opens_behind_the_current_one() {
    let tabs = four().go_to(1);
    let tabs = tabs.open("new", shell(1)).expect("room");
    assert_eq!(names(&tabs), ["1", "2", "new", "3", "4"]);
    assert_eq!(tabs.current().name(), "new");
    assert_eq!(tabs.go_to(9), tabs);
}

#[test]
fn a_tab_closes_with_its_last_pane_and_the_next_one_follows() {
    let close = |tabs: &Tabs| tabs.close(tabs.current().focused());
    let tabs = close(&four().go_to(1)).expect("others are left");
    assert_eq!((names(&tabs), tabs.position()), (vec!["1", "3", "4"], 1));
    let tabs = close(&tabs.go_to(2)).expect("others are left");
    assert_eq!((names(&tabs), tabs.position()), (vec!["1", "3"], 1));
    assert_eq!(close(&Tabs::default()), None);
}

#[test]
fn closing_a_pane_elsewhere_stays_in_the_tab() {
    let tabs = four().go_to(2);
    let elsewhere = tabs.list()[0].focused();
    let tabs = tabs.close(elsewhere).expect("others are left");
    assert_eq!((names(&tabs), tabs.position()), (vec!["2", "3", "4"], 1));
    assert_eq!(tabs.shows(elsewhere), None);
    assert_eq!(tabs.close(elsewhere), Some(tabs));
}

#[test]
fn a_pane_moves_to_a_new_tab() {
    let tabs = Tabs::new("old", shell(1));
    assert_eq!(tabs.to_new_tab("new"), None);
    let tabs = tabs.split(Flow::Row, shell(2)).expect("room");
    let pane = tabs.current().focused();
    let tabs = tabs.to_new_tab("new").expect("others are left");
    assert_eq!((names(&tabs), tabs.position()), (vec!["old", "new"], 1));
    assert_eq!(tabs.current().focused(), pane);
    assert_eq!(tabs.shows(pane), Some(&shell(2)));
}

#[test]
fn the_number_of_panes_has_a_limit() {
    let mut tabs = Tabs::default();
    for _ in 1..MAX_PANES {
        tabs = tabs.open("", shell(1)).expect("room");
    }
    assert_eq!(tabs.open("", shell(1)), None);
    assert_eq!(tabs.split(Flow::Row, shell(1)), None);
    let (onto, edge) = (tabs.current().focused(), Zone::Edge(Direction::Up));
    assert_eq!(tabs.drop_new(shell(1), onto, edge), None);
}

#[test]
fn a_tab_gets_another_name() {
    let tabs = four().change(|tab| tab.renamed("review"));
    assert_eq!(names(&tabs), ["1", "2", "3", "review"]);
}

#[test]
fn what_is_shown_can_be_found_and_gets_the_focus() {
    let tabs = Tabs::new("1", shell(1));
    let tabs = tabs.split(Flow::Row, shell(2)).expect("room");
    let tabs = tabs.open("2", shell(3)).expect("room");
    let pane = tabs.find(&shell(1)).expect("it is there");
    assert_eq!(tabs.shows(pane), Some(&shell(1)));
    assert_eq!(tabs.find(&shell(9)), None);
    let there = tabs.focus_on(pane);
    assert_eq!((there.position(), there.current().focused()), (0, pane));
    assert_eq!(tabs.focus_on(PaneId(77)), tabs);
}

#[test]
fn the_current_tab_is_searched_first() {
    let tabs = four().go_to(2);
    assert_eq!(tabs.find(&shell(0)), Some(tabs.current().focused()));
}

#[test]
fn the_focused_pane_is_searched_before_the_others() {
    let tabs = Tabs::new("", shell(1));
    let last = tabs.current().focused();
    let tabs = tabs.split(Flow::Row, shell(1)).expect("room");
    let first = tabs.current().focused();
    assert_eq!(tabs.current().root().panes(), [first, last]);
    for pane in [first, last] {
        assert_eq!(tabs.focus_on(pane).find(&shell(1)), Some(pane));
    }
}

#[test]
fn something_new_dropped_on_an_edge_gets_a_pane_there() {
    let tabs = four();
    let onto = tabs.list()[1].focused();
    let drop = |zone| tabs.drop_new(shell(7), onto, zone).expect("room");
    let beside = drop(Zone::Edge(Direction::Right));
    assert_eq!(beside.position(), 1);
    let new = beside.current().focused();
    assert_eq!(beside.current().root().panes(), [onto, new]);
    assert_eq!(beside.shows(new), Some(&shell(7)));
    // Now `new` has the focus, and `onto` doesn't.
    let left = Zone::Edge(Direction::Left);
    let third = beside.drop_new(shell(8), onto, left).expect("room");
    let newest = third.current().focused();
    assert_eq!(third.current().root().panes(), [newest, onto, new]);
    let middle = drop(Zone::Middle);
    assert_eq!(middle.current().focused(), onto);
    assert_eq!(middle.current().root().count(), 1);
    assert_eq!(middle.shows(onto), Some(&shell(7)));
    assert_eq!(tabs.drop_new(shell(7), PaneId(77), Zone::Middle), None);
}
