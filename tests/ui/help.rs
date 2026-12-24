//! The help: what it lists, and how it opens and closes.

use super::support::*;
use cruisectl::ui::command;
use cruisectl::ui::key::display;
use cruisectl::ui::keymap::KeyMap;

/// Scrolls through the help and collects every line.
fn whole_help(ui: &mut Ui) -> String {
    let mut seen = ui.text();
    for _ in 0..120 {
        ui.keys("j");
        seen.push_str(&ui.text());
    }
    seen
}

#[test]
fn help_lists_every_key_and_command_in_groups() {
    let mut ui = Ui::demo();
    ui.keys("?");
    let help = whole_help(&mut ui);

    for binding in KeyMap::default().bindings() {
        let action = binding.action;
        assert!(help.contains(action.group), "{}", action.group);
        // So far this key only restarts a stopped engine.
        let what = match action.name {
            "rerun" => "Restart stopped engine",
            _ => action.description,
        };
        assert!(help.contains(what), "{what}");
        for keys in &binding.keys {
            assert!(help.contains(&display(keys)), "{}", display(keys));
        }
    }
    for name in command::complete("") {
        assert!(help.contains(&format!(":{name}")), "{name}");
    }
    assert!(help.contains(":q, :quit"));
    assert!(help.contains("Close, engine keeps running"), "{help}");
}

#[test]
fn help_scrolls_and_stops_at_both_ends() {
    let mut ui = Ui::demo();
    ui.keys("?");
    let top = ui.text();

    ui.keys("k");
    assert_eq!(ui.text(), top);
    ui.keys("G");
    let bottom = ui.text();
    assert_ne!(bottom, top);
    ui.keys("jjjj");
    assert_eq!(ui.text(), bottom);
    ui.keys("k");
    assert_ne!(ui.text(), bottom);
    ui.keys("gg");
    assert_eq!(ui.text(), top);
    ui.ctrl('d');
    assert_ne!(ui.text(), top);
    ui.ctrl('u');
    assert_eq!(ui.text(), top);
}

#[test]
fn the_position_in_the_help_covers_no_text() {
    let mut ui = Ui::demo();
    ui.keys("?");
    let row = |ui: &Ui| ui.lines().swap_remove(22).trim().to_string();
    assert!(row(&ui).starts_with("1-18 of "), "{}", row(&ui));

    ui.size = (120, 56);
    let last = ui.lines().swap_remove(54);
    assert_eq!(last, "", "everything is in view");
}

#[test]
fn help_closes_and_the_screen_is_as_before() {
    let mut ui = Ui::probes();
    ui.keys("jj");
    let before = ui.text();

    ui.keys("?");
    assert!(ui.shows("Open My work"));
    ui.keys("j");
    ui.key(ESC);
    assert_eq!(ui.text(), before);

    ui.keys("??");
    assert_eq!(ui.text(), before);
}

#[test]
fn a_command_that_opens_a_screen_leaves_the_help() {
    let mut ui = Ui::demo();
    ui.keys("?");
    ui.command(":board");

    assert!(ui.shows("In Review 3"));
}

#[test]
fn typing_help_never_closes_the_help() {
    let mut ui = Ui::demo();
    for _ in 0..2 {
        ui.command(":help");
        assert!(ui.shows("Open My work"));
    }
    ui.keys("?");
    assert!(!ui.shows("Open My work"));
}

#[test]
fn the_help_starts_with_the_commands() {
    let mut ui = Ui::demo();
    ui.keys("?");
    let lines = ui.lines();
    assert!(lines[4].starts_with(" Commands"), "{}", ui.text());
    assert!(ui.shows(":q, :quit"));
}

#[test]
fn the_help_says_which_keys_come_later() {
    let mut ui = Ui::demo();
    ui.size = (80, 140);
    ui.keys("?");
    let lines = ui.lines();
    let later = lines.iter().position(|line| line.contains("Later"));
    let later = lines[later.expect("a heading")..].join("\n");
    for text in ["Start an agent", "Change status"] {
        assert!(later.contains(text), "{text}\n{}", ui.text());
    }
    for text in ["Undo", "Open in the browser"] {
        assert!(!later.contains(text), "{text}\n{}", ui.text());
    }
}
