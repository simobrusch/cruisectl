//! The same story in two windows of the demo.

use std::fs;

use super::home::Home;
use super::ui::Ui;

/// The form for a change of PAY-142.
fn form(home: &Home) -> Ui {
    let mut ui = home.open_sized(&["--demo"], 160, 50);
    ui.wait_for(&["Needs you"]);
    ui.press("/");
    ui.wait_for(&["/"]);
    ui.press("PAY-142\r");
    // The list fills step by step after the start.
    ui.wait_for(&["1 of 1"]);
    ui.press("\r");
    ui.wait_for(&["1 Overview"]);
    ui.press("e");
    ui.wait_for(&["Edit PAY-142", "Ctrl+s Save"]);
    ui
}

/// Two windows that show the same change, whose words are on disk.
fn two_windows(home: &Home) -> (Ui, Ui) {
    let mut old = form(home);
    old.press(" one");
    old.wait_for(&["webhooks one"]);
    old.press("\x1b");
    old.wait_for(&["Kept, but PAY-142"]);
    old.press("e");
    old.wait_for(&["webhooks one", "Ctrl+s Save"]);
    let other = form(home);
    other.wait_for(&["webhooks one"]);
    (old, other)
}

/// All changes on the disk.
fn changes(home: &Home) -> Vec<String> {
    let folder = home.path().join(".local/share/cruisectl/demo/edits");
    let files = fs::read_dir(folder).expect("the folder").flatten();
    let texts = files.map(|file| fs::read_to_string(file.path()).expect("a change"));
    texts.collect()
}

/// It has old words, but nobody typed them in this window.
#[test]
fn closing_an_old_window_adds_no_second_change() {
    let home = Home::new();
    let (mut old, mut other) = two_windows(&home);
    other.press(" two");
    other.wait_for(&["webhooks one two"]);
    other.press("\x1b");
    other.wait_for(&["Kept, but PAY-142"]);

    old.press("\x1b");
    old.wait_for(&["Kept, but PAY-142"]);
    let left = changes(&home);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].contains("webhooks one two"), "{left:?}");
    other.quit();
    old.quit();
}

#[test]
fn closing_an_old_window_brings_nothing_back() {
    let home = Home::new();
    let (mut old, mut other) = two_windows(&home);
    other.press(" two");
    other.wait_for(&["webhooks one two"]);
    other.press("\x18");
    other.wait_for(&["Throw your change away?"]);
    other.answer("y");
    other.wait_until("the change is gone", |_| changes(&home).is_empty());

    old.press("\x1b");
    // It may not have heard of that yet.
    old.wait_until("it is closed", |text| {
        text.contains("This isn't here any more.") || text.contains("Kept, but PAY-142")
    });
    assert_eq!(changes(&home), Vec::<String>::new());
    other.quit();
    old.quit();
}
