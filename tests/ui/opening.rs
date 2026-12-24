//! `Enter` on the real screens, and `Esc` back to where it was pressed.

use cruisectl::domain::Actor;

use super::detail_support::{body, hints, open_tab};
use super::lists::*;
use super::support::*;

/// What must be the same after a look at the details.
fn place(ui: &Ui) -> (String, String) {
    (ui.text(), cursor_row(ui))
}

/// The keys at the top if there is room for all of them.
fn all_hints(ui: &mut Ui) -> String {
    let size = std::mem::replace(&mut ui.size, (200, 45));
    let hints = hints(ui);
    ui.size = size;
    ui.buffer();
    hints
}

/// Opens the item under the cursor, moves in its details and comes back.
fn look_at(ui: &mut Ui, title: &str, tab: &str) {
    let hints = all_hints(ui);
    assert!(hints.contains("Enter Open"), "{hints}");
    let before = place(ui);
    assert_eq!(ui.key(ENTER), []);
    assert!(body(ui)[0].contains(title), "{title}\n{}", ui.text());
    assert_eq!(open_tab(ui), tab, "{title}");
    ui.keys("jjG");
    ui.key(ESC);
    assert_eq!(place(ui), before, "{title}");
}

fn look_at_rows(command: &str, cases: &[(&str, &str, &str, &str)]) {
    for size in [(80, 24), (160, 45)] {
        for (row, filter, title, tab) in cases {
            let mut ui = open(command, with_log(snapshot()));
            ui.size = size;
            ui.buffer();
            go_to(&mut ui, row);
            look_at(&mut ui, title, tab);
            assert!(cursor_row(&ui).contains(row), "{}", ui.text());

            ui.keys("/");
            ui.keys(filter);
            ui.key(ENTER);
            assert!(cursor_row(&ui).contains(row), "{}", ui.text());
            look_at(&mut ui, title, tab);
            assert!(ui.shows(&format!("Filter: {filter}")), "{}", ui.text());
        }
    }
}

#[test]
fn from_my_work() {
    look_at_rows(
        ":work",
        &[
            ("PAY-142", "retry", "PAY-142  Retry failed", "1 Overview"),
            ("Deploy", "deploy", "Deploy production", "6 Checks"),
        ],
    );
}

#[test]
fn from_the_backlog() {
    let title = "PAY-161  ";
    look_at_rows(":backlog", &[("PAY-161", "PDF", title, "2 Story")]);
}

#[test]
fn from_the_log() {
    let title = "PAY-133  ";
    look_at_rows(":log", &[("PAY-133", "approval", title, "5 Review")]);
}

#[test]
fn from_the_pipelines() {
    look_at_rows(
        ":pipelines",
        &[
            ("#90", "#90", "PAY-148  ", "6 Checks"),
            ("Deploy", "deploy", "Deploy production", "6 Checks"),
            ("Nightly", "night", "Nightly e2e", "6 Checks"),
        ],
    );
    let mut ui = open(":pipelines", snapshot());
    for (row, texts) in [
        ("#90", ["✗ CI   failed", "✗ unit"]),
        ("Deploy", ["! Deploy production", "Waits for your approval"]),
        ("Nightly", ["✗ Nightly e2e   failed", "main"]),
    ] {
        go_to(&mut ui, row);
        ui.key(ENTER);
        assert_shows(&ui, &texts);
        ui.key(ESC);
    }
}

#[test]
fn from_the_details_of_the_pipelines() {
    let mut ui = open(":pipelines", snapshot());
    ui.ctrl('w');
    ui.keys("l");
    look_at(&mut ui, "PAY-148  ", "6 Checks");
}

/// The card with the thick edge is part of the text.
#[test]
fn from_the_board() {
    for size in [(80, 24), (160, 45)] {
        let mut ui = open(":board", snapshot());
        ui.size = size;
        ui.buffer();
        ui.keys("lj");
        let card = |ui: &Ui| {
            let line = ui.lines().into_iter().find(|line| line.contains('┃'));
            let line = line.expect("a card with the cursor");
            let after = line.split_once('┃').expect("the edge").1.to_string();
            after.split_whitespace().next().expect("a key").to_string()
        };
        let (title, tab) = (format!("{}  ", card(&ui)), open_tab_of(&ui));
        look_at(&mut ui, &title, &tab);

        ui.keys("/retry");
        ui.key(ENTER);
        assert_eq!(card(&ui), "PAY-142");
        look_at(&mut ui, "PAY-142  ", "1 Overview");
        assert!(ui.shows("retry"), "{}", ui.text());
    }
}

/// The tab that the open item starts with, seen on a second look.
fn open_tab_of(ui: &Ui) -> String {
    let mut other = open(":board", snapshot());
    other.size = ui.size;
    other.buffer();
    other.keys("lj");
    other.key(ENTER);
    open_tab(&other)
}

#[test]
fn from_the_agents() {
    for keys in ["gs", "\r"] {
        let mut ui = open(":agents", snapshot());
        ui.keys("j");
        let before = place(&ui);
        match keys {
            "\r" => ui.key(ENTER),
            keys => ui.keys(keys),
        };
        assert_ne!(place(&ui), before, "{keys:?}");
        ui.key(ESC);
        assert_eq!(place(&ui), before, "{keys:?}");
    }
}

#[test]
fn nothing_to_open_is_not_offered() {
    let screens = [
        ":work",
        ":board",
        ":backlog",
        ":pipelines",
        ":agents",
        ":log",
    ];
    for command in screens {
        let mut ui = open(command, without_data(snapshot()));
        let hints = all_hints(&mut ui);
        assert!(!hints.contains("Enter"), "{hints}");
        assert_eq!(ui.key(ENTER), []);
        assert_eq!(ui.bottom(), " There is nothing to open here.", "{command}");
    }
    let mut data = snapshot();
    data.log = vec![log_entry(1, Actor::Me, "Sync", "everything", "Done")];
    assert!(!all_hints(&mut open(":log", data)).contains("Enter"));
}

#[test]
fn a_small_window_shows_the_most_important_keys() {
    let mut ui = open(":board", snapshot());
    ui.keys("ll");
    let keys = "L Card right   / Filter   Enter Open   ";
    assert!(
        hints(&ui).starts_with(&format!(" {keys}…")),
        "{}",
        ui.text()
    );
    let wide = all_hints(&mut ui);
    assert!(wide.contains(&format!("{keys}H Card left")), "{wide}");

    ui.keys("/PAY-15");
    ui.key(ENTER);
    let shown = hints(&ui);
    assert!(
        shown.starts_with(" Esc Back   L Card right   / Filter   …"),
        "{shown}"
    );
}

#[test]
fn the_way_out_of_a_filter_comes_first_on_every_screen() {
    for (command, filter) in [
        (":work", "PAY"),
        (":board", "PAY"),
        (":backlog", "PAY"),
        (":pipelines", "CI"),
        (":agents", "PAY"),
        (":log", "PAY"),
    ] {
        let mut ui = open(command, with_log(snapshot()));
        ui.keys(&format!("/{filter}"));
        ui.key(ENTER);
        assert!(
            hints(&ui).starts_with(" Esc Back   "),
            "{command} {}",
            hints(&ui)
        );
    }
}

#[test]
fn the_hint_says_whether_it_filters_or_searches() {
    let mut ui = open(":work", snapshot());
    assert!(hints(&ui).contains("/ Filter   "), "{}", hints(&ui));
    ui.key(ENTER);
    assert!(hints(&ui).contains("/ Search   "), "{}", hints(&ui));
}
