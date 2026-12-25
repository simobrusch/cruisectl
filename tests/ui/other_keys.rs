//! Every key on every screen: those that do nothing say so.

use std::collections::BTreeMap;

use crossterm::event::KeyCode;
use cruisectl::domain::Snapshot;
use cruisectl::ui::app::App;
use cruisectl::ui::key::display;
use cruisectl::ui::keymap::{Binding, KeyMap};

use super::lists::*;
use super::support::*;

const SCREENS: [&str; 6] = [
    ":work",
    ":board",
    ":backlog",
    ":pipelines",
    ":agents",
    ":log",
];
/// The details of a story with everything, opened from My work.
const DETAILS: &str = "details";

fn everywhere() -> impl Iterator<Item = &'static str> {
    SCREENS.into_iter().chain([DETAILS])
}

fn open_any(screen: &str, data: Snapshot) -> Ui {
    if screen != DETAILS {
        return open(screen, with_log(data));
    }
    let mut ui = open(":work", data);
    go_to(&mut ui, "PAY-142");
    ui.key(ENTER);
    ui
}

#[test]
fn letters_that_come_later_say_so() {
    for screen in everywhere() {
        for letter in "smt".chars() {
            let mut ui = open_any(screen, snapshot());
            assert_eq!(ui.keys(&letter.to_string()), []);
            assert_eq!(ui.bottom(), " Not available yet.", "{screen} {letter}");
        }
    }
}

#[test]
fn keys_of_another_screen_name_it() {
    for (home, keys) in [(":board", "hlHL"), (":backlog", "JKbv")] {
        for screen in everywhere().filter(|screen| *screen != home) {
            for key in keys.chars() {
                if "hl".contains(key) && [":pipelines", DETAILS].contains(&screen) {
                    // These have something of their own to the side.
                    continue;
                }
                let mut ui = open_any(screen, snapshot());
                assert_eq!(ui.keys(&key.to_string()), []);
                let text = format!(" Use this in {home}.");
                assert_eq!(ui.bottom(), text, "{screen} {key}");
            }
        }
    }
}

#[test]
fn h_and_l_name_the_key_that_goes_to_the_side() {
    let left = " Use Ctrl+w h for the pane to the left.";
    let right = " Use Ctrl+w l for the pane to the right.";
    let tab = " Use Tab for the next tab.";
    for (screen, before, texts) in [
        (":pipelines", None, [right, right]),
        (":pipelines", Some("Ctrl+w l"), [left, left]),
        (DETAILS, None, [tab, tab]),
    ] {
        for (key, text) in ["h", "l"].into_iter().zip(texts) {
            let mut ui = open_any(screen, snapshot());
            if let Some(before) = before {
                press(&mut ui, before);
            }
            press(&mut ui, key);
            assert_eq!(ui.bottom(), text, "{screen} {before:?} {key}");
        }
    }
}

#[test]
fn keys_for_terminals_say_where() {
    for screen in everywhere() {
        for (key, text) in [
            ("V", " Use this in an open terminal."),
            ("y", " Use this in an open terminal."),
            ("i", " Use this in an open terminal."),
            ("g s", " Use this in :agents."),
        ] {
            if screen == ":agents" && key != "V" && key != "y" {
                continue;
            }
            let text = match key {
                "V" | "y" if screen == DETAILS => {
                    " Use this in the Changes tab or an open terminal."
                }
                _ => text,
            };
            let mut ui = open_any(screen, snapshot());
            assert_eq!(press(&mut ui, key), 0);
            assert_eq!(ui.bottom(), text, "{screen} {key}");
        }
    }
}

/// It stops an agent, cancels a run or rejects something. In the details it asks for
/// changes in the code of the story.
#[test]
fn stopping_needs_something_that_goes_on() {
    for screen in everywhere().filter(|screen| ![":agents", DETAILS].contains(screen)) {
        let text = match screen {
            // The cursor is on a run that failed.
            ":work" | ":pipelines" => " This run is over already.",
            _ => " Use this on an agent, a run or a pull request.",
        };
        let mut ui = open_any(screen, snapshot());
        assert_eq!(press(&mut ui, "x"), 0);
        assert_eq!(ui.bottom(), text, "{screen}");
    }
}

#[test]
fn only_a_run_can_run_again() {
    for screen in everywhere().filter(|screen| ![":work", ":pipelines"].contains(screen)) {
        let mut ui = open_any(screen, snapshot());
        assert_eq!(press(&mut ui, "r"), 0);
        assert_eq!(ui.bottom(), " Use this on a run.", "{screen}");
    }
}

#[test]
fn the_named_key_is_your_own() {
    let own = |keys: &[&str]| {
        let keys = keys.iter().map(ToString::to_string).collect();
        let own = BTreeMap::from([("pane_right".to_string(), keys)]);
        let keymap = KeyMap::with(&own).expect("valid keys");
        let mut ui = Ui::with(App::new(keymap));
        receive(&mut ui, snapshot());
        ui.command(":pipelines");
        ui.keys("l");
        ui.bottom()
    };

    assert_eq!(own(&["z"]), " Use z for the pane to the right.");
    assert_eq!(own(&[]), " This key has no use here.");
}

#[test]
fn shift_tab_goes_to_the_tab_before() {
    let mut ui = open_any(DETAILS, snapshot());
    ui.keys("1");
    let first = ui.text();
    ui.key(KeyCode::BackTab);
    let last = ui.text();
    assert_ne!(last, first);
    ui.key(TAB);
    assert_eq!(ui.text(), first);
    ui.keys("6");
    assert_eq!(ui.text(), last);

    let mut ui = open(":work", snapshot());
    ui.key(KeyCode::BackTab);
    assert_eq!(ui.bottom(), " Use this in the details of an item.");
}

#[test]
fn u_undoes_from_everywhere() {
    for screen in everywhere() {
        let mut ui = open_any(screen, snapshot());
        ui.app.on_message(can_undo(0, "PAY-155 to In Progress"));
        assert_eq!(ui.keys("u"), [act(1, undo(), false)], "{screen}");
        ui.size = (120, 56);
        ui.keys("?");
        assert!(ui.shows("Undo"), "{}", ui.text());
        assert_eq!(ui.keys("u"), [], "the help is only for reading");
    }
}

/// Types keys as the settings and the help write them, such as `Ctrl+w h`.
fn press(ui: &mut Ui, keys: &str) -> usize {
    let mut effects = 0;
    for key in keys.split(' ') {
        effects += match key.strip_prefix("Ctrl+") {
            Some(c) => ui.ctrl(c.chars().next().expect("a letter")).len(),
            None => match key {
                "Tab" => ui.key(TAB).len(),
                "Shift+Tab" => ui.key(KeyCode::BackTab).len(),
                "Esc" => ui.key(ESC).len(),
                "Enter" => ui.key(ENTER).len(),
                _ => ui.keys(key).len(),
            },
        };
    }
    effects
}

/// Every key has to change something, send something or answer in at least one
/// of these states: a filter that matches nothing, a step up, the middle of the
/// list, a kept filter, the second pane, and the end of the list. The first one
/// is tried with every key, because there the answers are easily wrong.
#[test]
fn no_key_is_silent() {
    let states: [&[&str]; 6] = [
        &["/", "zzz"],
        &["k", "k"],
        &["j", "j"],
        &["/", "a"],
        &["Ctrl+w l"],
        &["G"],
    ];
    let mut silent = Vec::new();
    let keymap = KeyMap::default();
    // Whoever draws the screen anew sees the same.
    let others = |binding: &&Binding| binding.action.name != "redraw";
    for binding in keymap.bindings().iter().filter(others) {
        let keys = display(&binding.keys[0]);
        for screen in everywhere() {
            let reacts = |state: &&[&str]| {
                let mut ui = open_any(screen, snapshot());
                state.iter().for_each(|keys| {
                    press(&mut ui, keys);
                });
                if state[0] == "/" {
                    ui.key(ENTER);
                }
                let before = (ui.lines(), cursor_row(&ui));
                let effects = press(&mut ui, &keys);
                if state[0] == "/" {
                    let bottom = ui.bottom();
                    assert_ne!(bottom, " No filter is on.", "{screen} {keys}");
                    assert_ne!(bottom, " No search is on.", "{screen} {keys}");
                }
                effects > 0 || (ui.lines(), cursor_row(&ui)) != before
            };
            if !states.iter().any(reacts) {
                silent.push(format!("{screen} {keys}"));
            }
        }
    }
    assert!(silent.is_empty(), "{silent:#?}");
}

#[test]
fn keys_without_a_use_here_say_why() {
    let details = " Use this in the details of an item.";
    for command in SCREENS {
        for (keys, text) in [
            ("Tab", details),
            ("] c", details),
            ("[ c", details),
            ("n", " No filter is on."),
            ("N", " No filter is on."),
            ("Ctrl+w j", " There is no pane there."),
            ("Ctrl+w h", " There is no pane there."),
        ] {
            let mut ui = open(command, with_log(snapshot()));
            press(&mut ui, keys);
            assert_eq!(ui.bottom(), text, "{command} {keys}");
        }
    }
    let mut ui = open(":pipelines", snapshot());
    ui.size = (120, 24);
    for keys in ["Ctrl+w l", "Ctrl+w h"] {
        press(&mut ui, keys);
        assert_eq!(ui.bottom(), " Both panes are in view.");
    }
    let mut ui = open(":pipelines", without_data(snapshot()));
    press(&mut ui, "Ctrl+w l");
    assert_eq!(ui.bottom(), " There is no pane there.");
}

#[test]
fn keys_without_a_use_in_the_details_say_why() {
    for (keys, text) in [
        ("] c", " Use this in the Changes tab."),
        ("[ c", " Use this in the Changes tab."),
        ("n", " No search is on."),
        ("N", " No search is on."),
        ("Ctrl+w j", " There is no pane there."),
        ("Enter", " There is nothing to open here."),
        ("7", ""),
    ] {
        let mut ui = open_any(DETAILS, snapshot());
        press(&mut ui, keys);
        assert_eq!(ui.bottom(), text, "{keys}");
    }
    // The nightly run has nothing but checks.
    let mut ui = open(":pipelines", snapshot());
    go_to(&mut ui, "Nightly");
    ui.key(ENTER);
    for keys in ["1", "4", "Tab"] {
        press(&mut ui, keys);
        assert_eq!(ui.bottom(), " There is no such tab here.", "{keys}");
    }
    press(&mut ui, "6");
    assert_eq!(ui.bottom(), "", "this tab is open");
}

/// The filter hides everything else, so the next match is the next item.
#[test]
fn n_goes_through_the_matches_on_the_board_and_in_the_agents() {
    for screen in [":board", ":agents"] {
        let mut ui = open_any(screen, snapshot());
        press(&mut ui, "/ pay");
        ui.key(ENTER);
        let first = ui.text();
        press(&mut ui, "n");
        let second = ui.text();
        assert_ne!(second, first, "{screen}");
        press(&mut ui, "n");
        assert_ne!(ui.text(), second, "{screen}");
        press(&mut ui, "N N");
        assert_eq!(ui.text(), first, "{screen}");
        press(&mut ui, "N");
        assert_eq!(ui.text(), first, "{screen}");
        ui.key(ESC);
        assert!(!ui.shows("pay"), "{screen}\n{}", ui.text());
    }
}

#[test]
fn n_says_so_if_nothing_matches() {
    for screen in everywhere() {
        for key in ["n", "N"] {
            let mut ui = open_any(screen, snapshot());
            press(&mut ui, "/ zzz");
            ui.key(ENTER);
            press(&mut ui, key);
            assert_eq!(ui.bottom(), " Nothing matches.", "{screen} {key}");
        }
    }
}
