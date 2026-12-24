//! Several panes beside each other, with the keys of Neovim.

use cruisectl::domain::*;
use cruisectl::protocol::{ToEngine, ToUi};

use super::split_support::*;
use super::support::*;

#[test]
fn a_split_shows_two_sessions_at_once() {
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.write("alpha", "first program");
    split.window("v");
    split.open("bravo");
    split.write("bravo", "second program");

    assert!(split.ui.shows("first program"), "{}", split.ui.text());
    assert!(split.ui.shows("second program"));
    // The new one is on the left, as in Neovim.
    assert_eq!(split.titles(), ["bravo", "alpha"]);
    assert_eq!(split.size_of("alpha").0 + split.size_of("bravo").0, 159);
}

#[test]
fn a_split_can_be_one_above_the_other() {
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.window("s");
    split.open("bravo");

    let (above, below) = (split.title("bravo"), split.title("alpha"));
    assert!(above.1 < below.1, "{}", split.ui.text());
    assert_eq!(split.size_of("alpha").0, 160);
}

#[test]
fn keys_go_to_the_pane_with_the_focus() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo", "coral"]);
    split.keys("ia");
    split.ctrl('q');
    split.window("h");
    split.keys("ib");
    split.ctrl('q');
    split.window("h");
    split.keys("ic");
    split.ctrl('q');
    split.window("ll");
    split.keys("id");
    let typed = split.typed();
    assert_eq!(
        typed,
        text_of(&[("alpha", "c"), ("bravo", "b"), ("coral", "ad")])
    );
}

#[test]
fn a_side_without_a_pane_is_named() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("j");
    assert!(split.ui.shows("There is no pane there."));
}

/// Shells use it to delete a word.
#[test]
fn while_typing_ctrl_w_goes_to_the_program() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.keys("i");
    split.window("vq");
    assert_eq!(split.typed(), text_of(&[("bravo", "^wv^wq")]));
    assert_eq!(split.titles(), ["alpha", "bravo"]);
}

#[test]
fn closing_a_pane_ends_nothing() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.told();
    split.window("q");

    assert_eq!(split.titles(), ["alpha"]);
    let told = split.told();
    let close = ToEngine::Close {
        session: id("bravo"),
    };
    assert!(told.contains(&close), "{told:?}");
    let stops = |x: &ToEngine| matches!(x, ToEngine::StopSession { .. });
    assert!(!told.iter().any(stops), "{told:?}");
    assert_eq!(split.size_of("alpha").0, 160, "it has all the room");

    // It is still in the list, and opens again.
    split.window("v");
    split.open("bravo");
    assert_eq!(split.titles(), ["bravo", "alpha"]);
}

#[test]
fn the_last_pane_becomes_the_list() {
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.window("q");
    assert!(split.ui.shows("Running"), "{}", split.ui.text());
    split.window("q");
    assert!(split.ui.shows("This is the last pane."));
}

#[test]
fn one_key_makes_a_pane_full_screen_and_back() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    let before = split.ui.text();
    split.window("z");
    assert_eq!(split.titles(), ["bravo"]);
    assert_eq!(split.size_of("bravo").0, 160);
    assert!(split.ui.shows("2 of 2 panes"), "{}", split.ui.text());
    split.window("z");
    assert_eq!(split.ui.text(), before);
}

#[test]
fn a_pane_moves_to_each_side() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo", "coral"]);
    split.window("H");
    assert_eq!(split.titles(), ["coral", "alpha", "bravo"]);
    split.window("L");
    assert_eq!(split.titles(), ["alpha", "bravo", "coral"]);
    split.window("K");
    assert_eq!(split.title("coral").1, 3);
    assert_eq!(split.size_of("coral").0, 160);
    split.window("J");
    assert!(split.title("coral").1 > split.title("alpha").1);
}

#[test]
fn panes_change_their_size_and_become_equal_again() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    let equal = split.size_of("bravo").0;
    split.window(">");
    let wider = split.size_of("bravo").0;
    assert!(wider > equal, "{wider}");
    assert_eq!(split.size_of("alpha").0 + wider, 159);
    split.window("<<");
    assert!(split.size_of("bravo").0 < equal);
    split.window("=");
    assert_eq!(split.size_of("bravo").0, equal);

    // With a number it is exact.
    split.keys("7");
    split.window(">");
    assert_eq!(split.size_of("bravo").0, equal + 7);

    split.window("2");
    let equal = split.size_of("bravo").1;
    split.window("+");
    assert!(split.size_of("bravo").1 > equal);
    split.window("--");
    assert!(split.size_of("bravo").1 < equal);
}

#[test]
fn ready_made_arrangements_are_one_key_away() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo", "coral", "delta"]);
    split.window("2");
    let rows: Vec<_> = split.titles().iter().map(|x| split.title(x).1).collect();
    assert!(rows.is_sorted_by(|a, b| a < b), "{rows:?}");
    split.window("3");
    let places: Vec<_> = split.titles().iter().map(|x| split.title(x)).collect();
    assert_eq!(places[0].1, places[1].1, "{places:?}");
    assert_eq!(places[2].1, places[3].1, "{places:?}");
    split.window("1");
    let rows: Vec<_> = split.titles().iter().map(|x| split.title(x).1).collect();
    assert!(rows.iter().all(|row| *row == rows[0]), "{rows:?}");
    split.window("4");
    assert!(split.size_of("delta").0 > split.size_of("alpha").0);
    split.window("1x");
    assert_eq!(split.titles().len(), 4);
}

#[test]
fn a_session_in_two_panes_has_the_size_of_the_last_used_one() {
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.window("v");
    split.open("alpha");
    split.window(">>>");
    assert_eq!(split.titles(), ["alpha", "alpha"]);
    let wide = split.size_of("alpha").0;
    split.window("l");
    let narrow = split.size_of("alpha").0;
    assert!(narrow < wide, "{narrow} {wide}");
    assert_eq!(narrow + wide, 159);

    // The focus goes to a pane with something else, and the size stays.
    split.window("s");
    assert_eq!(split.size_of("alpha").0, narrow);
}

#[test]
fn a_small_window_shows_one_pane_and_loses_nothing() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("s");
    split.open("coral");
    let before = split.ui.text();

    split.ui.size = SMALL;
    split.tick();
    assert_eq!(split.titles(), ["coral"]);
    assert_eq!(split.size_of("coral"), (80, 19));
    assert!(split.ui.shows("of 3 panes"), "{}", split.ui.text());
    split.window("h");
    assert_eq!(split.titles(), ["alpha"]);
    split.window("l");
    assert_eq!(split.titles(), ["coral"]);

    // Even with no room for anything.
    split.ui.size = (20, 5);
    split.tick();
    split.ui.size = LARGE;
    split.tick();
    assert_eq!(split.ui.text(), before);
}

#[test]
fn a_small_window_still_stacks_panes() {
    let mut split = Split::new(SMALL);
    split.open("alpha");
    split.window("s");
    split.open("bravo");
    assert_eq!(split.titles(), ["bravo", "alpha"]);
    split.window("2");
    assert_eq!(split.titles().len(), 2);
}

#[test]
fn a_pane_that_needs_the_user_says_so() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    assert!(!split.ui.shows("NEEDS YOU"));
    let mut data = with_shells(6);
    data.shells[0].state = SessionState::Waiting(Why {
        wants: Wants::Permission,
        text: "Delete it?".into(),
    });
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    let lines = split.ui.lines();
    let title = &lines[usize::from(split.title("alpha").1)];
    assert!(title.contains("NEEDS YOU"), "{title}");
    assert!(title.contains("asks you"), "{title}");
}

#[test]
fn a_story_stands_beside_its_session() {
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.write("alpha", "still running");
    split.window("v");
    split.keys("/PAY-151");
    split.key(ENTER);
    split.keys("gs");
    assert!(split.ui.shows("1 Overview"), "{}", split.ui.text());
    assert!(split.ui.shows("still running"), "{}", split.ui.text());

    // It stays when the focus goes.
    split.window("l");
    assert!(split.ui.shows("1 Overview"), "{}", split.ui.text());
    split.keys("ix");
    split.ctrl('q');
    assert_eq!(split.typed(), text_of(&[("alpha", "x")]));
    split.window("h");
    split.keys("2");
    assert!(split.ui.shows("1 Overview"));
    split.key(ESC);
    assert!(!split.ui.shows("1 Overview"), "{}", split.ui.text());
    assert!(split.ui.shows("Filter: PAY-151") && split.ui.shows("still running"));
}

#[test]
fn another_screen_and_back_shows_the_same_panes() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.write("alpha", "here");
    let before = split.ui.text();
    split.ui.command(":board");
    split.tick();
    assert!(!split.is_open("alpha") && !split.is_open("bravo"));
    split.ui.command(":agents");
    split.tick();
    assert_eq!(split.ui.text(), before);
    assert!(split.is_open("alpha") && split.is_open("bravo"));
}

#[test]
fn elsewhere_the_keys_for_panes_say_where_they_work() {
    let mut ui = Ui::demo();
    ui.ctrl('w');
    ui.keys("v");
    assert!(ui.shows("Panes are in :agents."), "{}", ui.text());
}

#[test]
fn a_session_that_is_gone_leaves_the_list_in_its_pane() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split
        .ui
        .app
        .on_message(ToUi::Snapshot(Box::new(with_shells(6))));
    let mut data = with_shells(6);
    data.shells.remove(0);
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    split.tick();
    assert_eq!(split.titles(), ["bravo"], "{}", split.ui.text());
    assert!(split.ui.shows("Sessions"));
}

#[test]
fn after_ctrl_w_the_hints_say_what_can_follow() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.ctrl('w');
    let hints = split.ui.lines().swap_remove(2);
    assert!(hints.contains("v Split"), "{hints}");
    assert!(hints.contains("q Close"), "{hints}");
    assert!(!hints.contains("Next tab"), "there is only one: {hints}");
}

/// Programs, folders and stories can be called anything.
#[test]
fn hostile_names_stay_in_their_pane() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    let clean = split.ui.lines();
    let border = clean[10].chars().position(|c| c == '│').expect("a border");
    let mut data = with_shells(6);
    let nasty = "/x\u{1b}[2J\u{202e}\r\n日本語日本語日本語日本語日本語日本語日本語日本語日本語";
    data.shells[0].folder = nasty.into();
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    split.write(
        "alpha",
        "\x1b]0;\u{202e}title 日本語日本語日本語日本語日本語日本語日本語日本語日本語\x07\
         \x1b[1;999Hend\x1b[5;1H日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日",
    );
    let lines = split.ui.lines();
    assert_eq!(lines[..3], clean[..3]);
    assert_eq!(lines.last(), clean.last());
    let (now, x) = (split.ui.buffer(), u16::try_from(border).expect("narrow"));
    for y in 4..44 {
        assert_eq!(now[(x, y)].symbol(), "│", "{y}");
    }
    assert!(
        now.content
            .iter()
            .all(|cell| !cell.symbol().contains(char::is_control))
    );
    assert_eq!(split.titles(), ["bravo"]);
}

/// The pane that was used last gives the size, so the other one is smaller than
/// the program.
#[test]
fn a_smaller_pane_shows_the_part_with_the_cursor() {
    for (split_key, grow) in [("v", ">"), ("s", "+")] {
        let mut split = Split::new(LARGE);
        split.open("alpha");
        split.window(split_key);
        split.open("alpha");
        split.keys("12");
        split.window(grow);
        let (columns, rows) = split.size_of("alpha");
        let lines: String = (1..rows).map(|n| format!("row {n}\n")).collect();
        split.write("alpha", &lines);
        let line = "-".repeat(usize::from(columns) - 5);
        split.write("alpha", &format!("{line}end>"));
        split.tick();
        let text = split.ui.text();
        assert_eq!(split.ui.places_of("end>").len(), 2, "{text}");
    }
}
