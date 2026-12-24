//! Choosing, moving and resizing panes with the mouse.

use crossterm::event::{KeyCode, MouseEventKind};
use cruisectl::protocol::{Input, ToEngine};
use cruisectl::terminal::MouseAction;

use super::split_support::*;
use super::support::*;

fn columns() -> Split {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.write("alpha", "text of alpha");
    split.write("bravo", "text of bravo");
    split.told();
    split
}

fn clicks(split: &mut Split) -> Vec<uuid::Uuid> {
    let told = split.told().into_iter();
    told.filter_map(|message| match message {
        ToEngine::Input {
            session,
            input: Input::Mouse(mouse),
        } if matches!(mouse.action, MouseAction::Press(_)) => Some(session),
        _ => None,
    })
    .collect()
}

/// The column of the border between two panes.
fn border(split: &Split) -> u16 {
    let line = split.ui.lines().swap_remove(10);
    let at = line.chars().position(|c| c == '│').expect("a border");
    u16::try_from(at).expect("narrow")
}

#[test]
fn the_first_click_chooses_the_pane_and_the_next_one_is_for_the_program() {
    let mut split = columns();
    split.write("alpha", "\x1b[?1000h\x1b[?1006h");
    split.write("bravo", "\x1b[?1000h\x1b[?1006h");
    split.keys("i");
    let place = split.ui.place_of("text of alpha");
    split.mouse(LEFT, place);
    assert!(clicks(&mut split).is_empty());
    split.mouse(UP, place);
    split.mouse(LEFT, place);
    assert_eq!(clicks(&mut split), [id("alpha")]);
    split.mouse(UP, place);

    // Who was typing goes on doing so.
    split.keys("x");
    assert_eq!(split.typed(), text_of(&[("alpha", "x")]));
}

#[test]
fn a_click_on_a_title_chooses_the_pane() {
    let mut split = columns();
    let title = split.title("alpha");
    split.mouse(LEFT, title);
    split.mouse(UP, title);
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("alpha", "x")]));
    assert_eq!(split.titles(), ["alpha", "bravo"]);
}

#[test]
fn dragging_a_border_resizes_as_the_keys_do() {
    let mut split = columns();
    let x = border(&split);
    split.mouse(LEFT, (x, 10));
    split.mouse(DRAG, (x - 5, 10));
    assert_eq!(border(&split), x - 5, "it moves at once");
    // The programs hear of it only in the end.
    assert_eq!(split.size_of("bravo").0, 159 - x);
    split.mouse(DRAG, (x - 10, 30));
    split.mouse(UP, (x - 10, 30));
    let dragged = split.ui.text();
    assert_eq!(split.size_of("alpha").0, x - 10);

    let mut keys = columns();
    keys.keys("10");
    keys.window(">");
    assert_eq!(keys.ui.text(), dragged);
}

#[test]
fn esc_gives_up_a_drag() {
    let mut split = columns();
    let before = split.ui.text();
    let x = border(&split);
    split.mouse(LEFT, (x, 10));
    split.mouse(DRAG, (x - 20, 10));
    assert!(split.ui.shows("Esc Cancel"), "{}", split.ui.text());
    split.key(ESC);
    split.mouse(UP, (x - 20, 10));
    assert_eq!(split.ui.text(), before);

    let title = split.title("alpha");
    split.mouse(LEFT, split.title("bravo"));
    split.mouse(DRAG, title);
    assert!(split.ui.shows("Esc Cancel"), "{}", split.ui.text());
    split.key(ESC);
    split.mouse(UP, title);
    assert_eq!(split.titles(), ["alpha", "bravo"]);
    assert_eq!(split.ui.text(), before);
}

/// Esc is for the drag then, and not for the program.
#[test]
fn esc_gives_up_a_drag_also_while_typing() {
    let mut split = columns();
    split.keys("i");
    let title = split.title("alpha");
    split.mouse(LEFT, split.title("bravo"));
    split.mouse(DRAG, title);
    assert!(split.ui.shows("Esc Cancel"), "{}", split.ui.text());
    split.key(ESC);
    split.mouse(UP, title);
    assert_eq!(split.typed(), text_of(&[]));
    split.key(ESC);
    assert_eq!(split.typed(), text_of(&[("bravo", "<Escape>")]));
}

#[test]
fn a_title_drops_a_pane_beside_another_one() {
    let mut split = columns();
    let from = split.title("bravo");
    split.mouse(LEFT, from);
    split.mouse(DRAG, (2, 20));
    assert!(
        split.ui.shows("shell in bravo moves here"),
        "{}",
        split.ui.text()
    );
    // Nothing has moved yet.
    assert!(split.titles().starts_with(&["alpha", "bravo"]));
    split.mouse(UP, (2, 20));
    assert_eq!(split.titles(), ["bravo", "alpha"]);

    let mut keys = columns();
    keys.window("H");
    assert_eq!(keys.ui.text(), split.ui.text());
}

#[test]
fn in_the_middle_two_panes_change_places() {
    let mut split = columns();
    let from = split.title("bravo");
    split.mouse(LEFT, from);
    split.mouse(DRAG, (40, 23));
    assert!(
        split.ui.shows("changes places with shell in alpha"),
        "{}",
        split.ui.text()
    );
    split.mouse(UP, (40, 23));
    assert_eq!(split.titles(), ["bravo", "alpha"]);
}

#[test]
fn a_session_from_the_list_opens_where_it_is_dropped() {
    let mut split = Split::new(LARGE);
    let from = split.ui.place_of("/work/coral");
    split.mouse(LEFT, from);
    split.mouse(DRAG, (158, 20));
    assert!(
        split.ui.shows("shell in coral opens here"),
        "{}",
        split.ui.text()
    );
    split.mouse(UP, (158, 20));
    assert_eq!(split.titles(), ["coral"]);
    assert!(split.ui.shows("/work/alpha"), "the list is still there");
    assert!(split.title("coral").0 > 78 && split.is_open("coral"));

    // From a list without the focus.
    let from = split.ui.place_of("/work/delta");
    split.drag(from, (158, 43));
    assert_eq!(split.titles().len(), 2, "{}", split.ui.text());
}

#[test]
fn a_drop_in_the_middle_says_that_the_old_program_goes_on() {
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.window("v");
    split.key(ESC);
    let from = split.ui.place_of("/work/bravo");
    split.told();
    split.mouse(LEFT, from);
    split.mouse(DRAG, (120, 23));
    let text = "shell in bravo takes this place. shell in alpha keeps running.";
    assert!(split.ui.shows(text), "{}", split.ui.text());
    split.mouse(UP, (120, 23));
    assert_eq!(split.titles(), ["bravo"]);
    let told = split.told();
    let stops = |x: &ToEngine| matches!(x, ToEngine::StopSession { .. });
    assert!(!told.iter().any(stops), "{told:?}");
}

#[test]
fn a_drag_that_ends_outside_does_nothing() {
    let mut split = columns();
    let before = split.ui.text();
    split.drag(split.title("bravo"), (5, 0));
    split.drag(split.title("bravo"), split.title("bravo"));
    assert_eq!(split.ui.text(), before);
}

#[test]
fn the_wheel_scrolls_the_pane_under_the_pointer() {
    let mut split = columns();
    let lines: String = (1..=99).map(|n| format!("row {n}\n")).collect();
    split.write("alpha", &lines);
    let wheel = MouseEventKind::ScrollUp;
    split.mouse(wheel, (5, 20));
    assert!(split.ui.shows("standing still"), "{}", split.ui.text());
    // The focus stays.
    split.keys("ix");
    assert_eq!(split.typed(), text_of(&[("bravo", "x")]));
}

/// The clicks go to the terminal around us then.
#[test]
fn without_the_mouse_nothing_can_be_dragged() {
    let app = cruisectl::ui::app::App::new(cruisectl::ui::keymap::KeyMap::default());
    let mut ui = Ui::with(app.with_mouse(false));
    ui.size = LARGE;
    ui.app.on_message(same_version());
    let data = Box::new(with_shells(3));
    ui.app.on_message(cruisectl::protocol::ToUi::Snapshot(data));
    let mut split = Split::of(ui);
    split.drag(split.ui.place_of("/work/coral"), (158, 20));
    assert_eq!(split.titles().len(), 0);
}

#[test]
fn a_lost_release_leaves_the_border_where_it_is() {
    let other_events: [fn(&mut Split); 4] = [
        |split| split.mouse(MouseEventKind::Moved, (30, 20)),
        |split| split.mouse(LEFT, (10, 20)),
        |split| split.key(KeyCode::Down),
        |split| {
            split.ui.app.on_resize();
            split.tick();
        },
    ];
    for event in other_events {
        let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
        let x = border(&split);
        split.mouse(LEFT, (x, 10));
        split.mouse(DRAG, (x - 20, 10));
        event(&mut split);
        assert_eq!(border(&split), x - 20, "{}", split.ui.text());
        assert_eq!(split.size_of("alpha").0, x - 20);
        split.key(ESC);
        assert!(!split.ui.shows("Esc Cancel"), "{}", split.ui.text());
    }
}
