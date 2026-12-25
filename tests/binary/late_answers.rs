//! A terminal that answers our questions only after we have stopped waiting.

use std::thread::sleep;
use std::time::{Duration, Instant};

use super::home::{Home, until};
use super::ui::Ui;

/// As xterm answers all of them.
fn answers() -> String {
    let special = ["10", "11", "12"].map(String::from);
    let indexed = (0..16).map(|i| format!("4;{i}"));
    let colors: String = special
        .into_iter()
        .chain(indexed)
        .map(|which| format!("\x1b]{which};rgb:1e1e/C0c0/2f2f\x1b\\"))
        .collect();
    format!("{colors}\x1b[?0u\x1b[?62;22c")
}

/// Shows its first page, so it no longer waits for answers.
fn unanswered(home: &Home) -> Ui {
    let ui = Ui::start_unanswered(home.program(), &["--demo"], &home.env());
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui
}

/// The `r` in it would open "Run again", which then takes the next keys.
#[test]
fn late_answers_press_no_keys() {
    let home = Home::new();
    let mut ui = unanswered(&home);

    ui.press(&answers());
    ui.command(":board");

    ui.wait_for(&["To Do", "In Progress"]);
    ui.quit();
}

/// Over a slow connection, an answer comes in pieces.
#[test]
fn late_answers_in_pieces_type_nothing_into_a_program() {
    let home = Home::new();
    let mut ui = unanswered(&home);
    ui.command(":shell");
    ui.wait_for(&["TYPING"]);
    ui.press("stty -echo; echo rea''dy; cat -v\r");
    ui.wait_for(&["ready"]);

    ui.press("before");
    for piece in [
        "\x1b]11;r",
        "gb:1e1e/1e1e/2e2e\x1b",
        "\\\x1b]4;3;rgb:ff/ff/00\x07",
    ] {
        ui.press(piece);
        sleep(Duration::from_millis(300));
    }
    // The keys of the user still count, also those that answers begin with.
    ui.press("after\x1b");
    sleep(Duration::from_millis(300));
    ui.press("\x1b]1\r");

    ui.wait_for(&["beforeafter^[^[]1"]);
    ui.press("\x11");
    ui.wait_for(&["NAVIGATION"]);
    ui.quit();
}

/// The connection stands still in the middle of an answer.
#[test]
fn a_late_answer_that_stalls_presses_no_keys() {
    let home = Home::new();
    let mut ui = unanswered(&home);

    let answers = answers();
    let (start, rest) = answers.split_at("\x1b]10;rgb:1e1e/C0".len());
    ui.press(start);
    sleep(Duration::from_secs(3));
    ui.press(rest);
    ui.command(":board");

    ui.wait_for(&["To Do", "In Progress"]);
    ui.quit();
}

/// Programs tell `Esc` from `Alt` by the time until the next key, so it can't be
/// held for long.
#[test]
fn without_answers_an_escape_still_counts_at_once() {
    let home = Home::new();
    let mut ui = unanswered(&home);
    // On a busy computer, one try alone can take long.
    until("a quick Esc", || {
        ui.press("?");
        ui.wait_for(&["Card left"]);
        let start = Instant::now();
        ui.press("\x1b");
        ui.wait_until("page without help", |screen| !screen.contains("Card left"));
        start.elapsed() < Duration::from_millis(60)
    });
    ui.quit();
}

/// A digit chooses in a list at once, and this list changes a story.
#[test]
fn a_late_answer_chooses_nothing_in_a_list() {
    let home = Home::new();
    let mut ui = unanswered(&home);
    ui.command(":board");
    ui.wait_for(&["To Do", "In Progress"]);
    ui.press("/PAY-148\r");
    ui.press("L");
    ui.wait_for(&["Moved PAY-148 to In Review."]);
    ui.press("L");
    ui.wait_for(&["Resolution", "Fixed"]);
    // Only now does a key count here.
    sleep(Duration::from_millis(600));

    let answers = answers();
    let (start, rest) = answers.split_at("\x1b]1".len());
    ui.press(start);
    sleep(Duration::from_millis(200));
    ui.press(rest);
    sleep(Duration::from_millis(200));

    ui.wait_for(&["Resolution", "Fixed"]);
    ui.press("\x1b");
    ui.wait_until("page without the list", |screen| {
        !screen.contains("Resolution")
    });
    assert!(!ui.shows("to Done"), "{}", ui.text());
    ui.quit();
}
