//! Clicking on what the screens show: rows, cards, columns and sections.

use cruisectl::domain::{Column, Snapshot};

use super::clicks::SIZES;
use super::detail_support::{open_tab, show};
use super::lists::{cursor_row, go_to, open, with_log};
use super::support::*;

/// The row or the cards with the cursor.
fn current(ui: &Ui) -> String {
    let edges = ui.places_of("┃");
    let Some(first) = edges.first() else {
        return cursor_row(ui);
    };
    let row = ui.lines().swap_remove(usize::from(first.1));
    row.split('┃').nth(1).expect("a card").trim().into()
}

/// A text that only one row or card has, on every screen with a list.
const ITEMS: [(&str, &str); 5] = [
    (":work", "PAY-157"),
    (":board", "PAY-158"),
    (":backlog", "PAY-158"),
    (":pipelines", "v2.14.0"),
    (":log", "PAY-158"),
];

#[test]
fn a_click_selects_and_a_double_click_opens() {
    for size in SIZES {
        for (command, text) in ITEMS {
            let start = || {
                let mut ui = open(command, with_log(snapshot()));
                ui.size = size;
                ui
            };
            let mut ui = start();
            assert!(!current(&ui).contains(text), "{command}: {}", current(&ui));

            assert_eq!(ui.click(text), []);
            assert!(current(&ui).contains(text), "{command}\n{}", ui.text());
            assert!(!ui.shows("1 Overview"), "{command}");

            let mut keyed = start();
            keyed.click(text);
            keyed.key(ENTER);
            let mut ui = start();
            ui.double_click(text);
            assert_eq!(ui.text(), keyed.text(), "{command}");
            assert!(!open_tab(&ui).is_empty(), "{command}\n{}", ui.text());
        }
    }
}

#[test]
fn two_clicks_open_only_within_400_ms_and_on_the_same_thing() {
    let start = || {
        let mut ui = open(":backlog", snapshot());
        ui.size = (80, 45);
        ui
    };
    for (after, opens) in [(0, true), (399, true), (400, true), (401, false)] {
        let mut ui = start();
        let place = ui.place_of("PAY-151");
        ui.blind_mouse(LEFT, place, 1000);
        ui.blind_mouse(LEFT, place, 1000 + after);
        assert_eq!(ui.shows("1 Overview"), opens, "{after} ms");
    }

    let mut ui = start();
    let [one, other] = ["PAY-151", "PAY-139"].map(|text| ui.place_of(text));
    ui.blind_mouse(LEFT, one, 1000);
    ui.blind_mouse(LEFT, other, 1100);
    assert!(!ui.shows("1 Overview"));
    // A key between them, or a clock that was set back.
    ui.key(TAB);
    ui.blind_mouse(LEFT, other, 1150);
    assert!(!ui.shows("1 Overview"));
    ui.blind_mouse(LEFT, other, 900);
    assert!(!ui.shows("1 Overview"));
}

type Act = fn(&mut Ui, (u16, u16));

/// Whatever happens between them, the user may mean something else by then.
#[test]
fn two_clicks_with_something_between_them_are_no_pair() {
    use crossterm::event::{MouseButton, MouseEventKind};
    let between: [(&str, Act); 6] = [
        ("the wheel", |ui, place| {
            ui.blind_mouse(MouseEventKind::ScrollDown, place, 1050);
        }),
        ("the wheel and back", |ui, place| {
            ui.blind_mouse(MouseEventKind::ScrollDown, place, 1050);
            ui.blind_mouse(MouseEventKind::ScrollUp, place, 1060);
        }),
        ("a key", |ui, _| {
            ui.key(TAB);
        }),
        ("new data", |ui, _| show(ui, long())),
        ("another size", |ui, _| ui.app.on_resize()),
        ("another button", |ui, place| {
            let button = MouseEventKind::Down(MouseButton::Middle);
            ui.blind_mouse(button, place, 1050);
        }),
    ];
    for (name, act) in between {
        let mut ui = open(":backlog", long());
        let place = ui.place_of("PAY-133");
        ui.blind_mouse(LEFT, place, 1000);
        act(&mut ui, place);
        ui.buffer();
        ui.blind_mouse(LEFT, place, 1200);
        assert!(!ui.shows("1 Overview"), "{name}\n{}", ui.text());
    }

    // Letting go of the button is a part of the click.
    let mut ui = open(":backlog", long());
    let place = ui.place_of("PAY-133");
    ui.blind_mouse(LEFT, place, 1000);
    ui.blind_mouse(MouseEventKind::Up(MouseButton::Left), place, 1050);
    ui.blind_mouse(LEFT, place, 1200);
    assert!(ui.shows("1 Overview"), "{}", ui.text());
}

/// Another story came first, so the same place is something else.
#[test]
fn two_clicks_on_the_same_place_are_not_two_on_the_same_thing() {
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 45);
    let place = ui.place_of("PAY-151");
    ui.blind_mouse(LEFT, place, 1000);
    let mut data = snapshot();
    data.stories.retain(|story| story.key.0 != "PAY-155");
    show(&mut ui, data);
    ui.buffer();

    ui.blind_mouse(LEFT, place, 1100);

    assert!(!ui.shows("1 Overview"));
    assert!(!cursor_row(&ui).contains("PAY-151"), "{}", ui.text());
}

#[test]
fn a_section_leads_to_its_first_item_and_opens_nothing() {
    for (command, section, first) in [
        (":backlog", "Sprint 43  2", "PAY-163"),
        (":work", "To do  ", "PAY-155"),
        (":pipelines", "Passed today", "#88"),
        (":log", "Yesterday", "Start the story"),
    ] {
        let mut ui = open(command, with_log(snapshot()));
        ui.size = (80, 45);
        ui.double_click(section);
        assert!(cursor_row(&ui).contains(first), "{command}\n{}", ui.text());
        assert!(!ui.shows("1 Overview"), "{command}");
    }
}

/// The view stays as it is, so that a second click hits the same row.
#[test]
fn a_click_in_a_scrolled_list_selects_that_row_and_moves_nothing() {
    for (command, y) in [
        (":backlog", 5),
        (":backlog", 20),
        (":work", 5),
        (":work", 20),
    ] {
        let mut ui = open(command, long());
        ui.keys("G");
        let row = ui.lines().swap_remove(usize::from(y));
        let name = row.split_whitespace().next().expect("a key").to_string();
        assert!(ui.shows(" of "), "it is cut\n{}", ui.text());

        ui.mouse(LEFT, (10, y));

        assert_eq!(ui.lines()[usize::from(y)], row, "{command}\n{}", ui.text());
        assert!(cursor_row(&ui).contains(&name), "{command} {name}");
    }
}

fn renamed(title: &str) -> Snapshot {
    let mut data = snapshot();
    let mut stories = data.stories.iter_mut();
    let story = stories.find(|story| story.key.0 == "PAY-158");
    story.expect("a story").title = title.into();
    data
}

#[test]
fn wide_characters_take_two_columns() {
    let title = "日本語のAPI文書を更新する🎉";
    for (command, size) in [
        (":backlog", (80, 24)),
        (":board", (80, 24)),
        (":board", (160, 45)),
    ] {
        let mut ui = open(command, renamed(title));
        ui.size = size;
        let (x, y) = ui.place_of("文");
        for x in [x, x + 1] {
            ui.keys("gg");
            ui.mouse(LEFT, (x, y));
            assert!(
                current(&ui).contains("PAY-158"),
                "{command} {x}\n{}",
                ui.text()
            );
        }
    }
    // The columns behind such names are where they are drawn.
    let mut data = snapshot();
    data.columns[0].name = "予定の仕事".into();
    let mut ui = open(":board", data);
    ui.click("In Progress");
    assert!(current(&ui).contains("PAY-142"), "{}", ui.text());
}

#[test]
fn a_click_on_a_column_goes_there() {
    for size in SIZES {
        let mut ui = open(":board", snapshot());
        ui.size = size;
        for name in ["In Review", "To Do", "In Progress"] {
            ui.double_click(name);
            let mut keyed = open(":board", snapshot());
            keyed.size = size;
            keyed.keys("hhhh");
            let steps = ["To Do", "In Progress", "In Review"];
            let steps = steps.iter().position(|step| *step == name).expect("known");
            keyed.keys(&"l".repeat(steps));
            assert_eq!(current(&ui), current(&keyed), "{name}");
            assert!(!ui.shows("1 Overview"));
        }
    }
}

/// The empty part of a column is the column too.
#[test]
fn a_click_below_the_cards_goes_to_the_column() {
    let mut data = snapshot();
    data.columns.push(Column {
        name: "Archive".into(),
        ..data.columns[0].clone()
    });
    let mut ui = open(":board", data);
    ui.size = (160, 45);
    let (x, y) = ui.place_of("Archive");
    ui.mouse(LEFT, (x, y + 20));
    assert!(!ui.shows("┃"), "an empty column has no card\n{}", ui.text());
}

fn many_columns() -> Snapshot {
    let mut data = snapshot();
    let more = (1..=9).map(|n| Column {
        name: format!("Extra {n}"),
        statuses: vec![status(&format!("Extra {n}")).id],
    });
    let more: Vec<Column> = more.collect();
    data.columns.extend(more);
    data
}

#[test]
fn hidden_columns_and_cards_come_with_a_click() {
    for size in SIZES {
        let mut ui = open(":board", many_columns());
        ui.size = size;
        let before = ui.place_of("In Progress");
        ui.click("more columns →");
        assert_ne!(
            ui.places_of("In Progress").first(),
            Some(&before),
            "{}",
            ui.text()
        );
        ui.click("← ");
        assert!(ui.shows("To Do"), "{}", ui.text());
    }

    let mut ui = open(":board", long());
    let below = ui.place_of("below");
    ui.mouse(LEFT, below);
    assert!(ui.shows("above"), "{}", ui.text());
    ui.click("above");
    assert!(!ui.shows("above"), "{}", ui.text());
}

#[test]
fn a_click_chooses_the_pane_of_an_agent() {
    let mut ui = open(":agents", snapshot());
    ui.size = (160, 45);
    let [first, second] = ["PAY-151", "PAY-148"].map(|text| ui.place_of(text));
    assert_eq!(first.1, second.1, "side by side\n{}", ui.text());
    assert!(ui.shows("1 of "), "{}", ui.text());

    ui.mouse(LEFT, second);
    assert!(ui.shows("2 of "), "{}", ui.text());

    // Also far below the text of it, and a row of its output.
    ui.mouse(LEFT, (first.0, 40));
    assert!(ui.shows("1 of "), "{}", ui.text());
    ui.mouse(LEFT, (second.0 + 2, 8));
    assert!(ui.shows("2 of "), "{}", ui.text());
    let cursor = ui.place_of("▌");
    assert_eq!(cursor.1, 8, "{}", ui.text());

    ui.double_click("PAY-151");
    assert!(ui.shows("1 Overview"), "{}", ui.text());
}

/// Its session ended a moment ago.
#[test]
fn a_pane_that_is_gone_is_not_chosen() {
    let mut ui = open(":agents", snapshot());
    ui.size = (160, 45);
    let place = ui.place_of("PAY-148");
    let mut data = snapshot();
    data.sessions.retain(|session| session.story.0 != "PAY-148");
    show(&mut ui, data);

    ui.blind_mouse(LEFT, place, 1000);

    assert!(ui.shows("1 of "), "{}", ui.text());
}

/// A long result takes several lines, and all of them are the entry.
#[test]
fn every_line_of_a_long_entry_is_the_entry() {
    let mut data = with_log(snapshot());
    data.log[0].result = "Jira needs one more approval first. ".repeat(6);
    let mut ui = open(":log", data);
    let (_, y) = ui.place_of("Move to Done");
    ui.mouse(LEFT, (60, y + 2));
    assert!(cursor_row(&ui).contains("Move to Done"), "{}", ui.text());
    ui.double_click("PAY-133");
    assert!(ui.shows("1 Overview"), "{}", ui.text());
}

#[test]
fn a_click_on_nothing_changes_nothing() {
    for command in [":work", ":pipelines", ":log"] {
        let mut ui = open(command, with_log(snapshot()));
        ui.size = (80, 60);
        go_to(&mut ui, "PAY-142");
        let before = ui.text();
        ui.mouse(LEFT, (40, 57));
        assert_eq!(ui.text(), before, "{command}");
    }
}

/// Jira allows two columns with one name.
#[test]
fn columns_with_the_same_name_are_told_apart() {
    let mut data = snapshot();
    let names = data.columns.iter_mut();
    names.for_each(|column| column.name = "Same".into());
    for size in SIZES {
        let mut ui = open(":board", data.clone());
        ui.size = size;
        let (x, y) = ui.places_of("Same")[1];
        ui.mouse(LEFT, (x, y));
        let mut keyed = open(":board", data.clone());
        keyed.size = size;
        keyed.keys("hhhhl");
        assert_eq!(current(&ui), current(&keyed), "{}", ui.text());
    }
}
