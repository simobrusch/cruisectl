//! The filter for one person, and the status on the cards of a column with
//! several.

use super::support::*;
use crate::domain::{Snapshot, Story, samples};

fn demo() -> Ui {
    Ui::showing(demo_sprint(), LARGE)
}

fn owned_by(snapshot: Snapshot, card: &str, name: &str) -> Snapshot {
    with(snapshot, card, |story| Story {
        assignee: Some(person(name)),
        ..story
    })
}

/// The cards that the filter leaves, out of these three.
fn shown(snapshot: &Snapshot, filter: &str) -> Vec<&'static str> {
    let mut ui = Ui::showing(snapshot.clone(), LARGE);
    ui.filter(filter);
    let cards = ["PAY-1", "PAY-2", "PAY-3"].into_iter();
    cards.filter(|card| ui.shows(&format!("{card} "))).collect()
}

fn three_people() -> Snapshot {
    let cards = [("PAY-1", "A"), ("PAY-2", "A"), ("PAY-3", "A")];
    let snapshot = owned_by(sprint(&["A", "B"], &cards), "PAY-2", "Lena Meyer");
    with(snapshot, "PAY-3", |story| Story {
        title: "Ask Lena about @me".into(),
        assignee: None,
        ..story
    })
}

#[test]
fn a_name_after_an_at_sign_is_a_person() {
    let cards = three_people();
    let cases: [(&str, &[&str]); 9] = [
        ("lena", &["PAY-2", "PAY-3"]),
        ("@lena", &["PAY-2"]),
        ("@MEYER", &["PAY-2"]),
        ("@alex", &["PAY-1"]),
        ("@me", &["PAY-1"]),
        ("@Me title", &["PAY-1"]),
        ("title @lena of", &["PAY-2"]),
        ("@me @lena", &["PAY-1", "PAY-2"]),
        ("about @", &["PAY-3"]),
    ];
    for (filter, expected) in cases {
        assert_eq!(shown(&cards, filter), expected, "{filter}");
    }
    assert!(shown(&cards, "@me lena").is_empty(), "both have to match");
    assert!(shown(&cards, "@nobody").is_empty());
}

/// Someone else may have the same name.
#[test]
fn me_is_the_person_who_is_logged_in() {
    let cards = with(three_people(), "PAY-2", |story| Story {
        assignee: Some(crate::domain::Person {
            id: "other".into(),
            name: "Alex".into(),
        }),
        ..story
    });

    assert_eq!(shown(&cards, "@me"), ["PAY-1"]);
    assert_eq!(shown(&cards, "@alex"), ["PAY-1", "PAY-2"]);
}

#[test]
fn the_prompt_of_the_board_names_the_people() {
    let mut ui = demo();
    ui.keys("/");
    assert!(ui.shows("@name One person   @me Mine"), "{}", ui.text());

    ui.key(crossterm::event::KeyCode::Esc);
    ui.keys(":backlog");
    ui.key(crossterm::event::KeyCode::Enter);
    ui.keys("/");
    assert!(!ui.shows("@name"), "{}", ui.text());
}

#[test]
fn my_cards() {
    for size in [SMALL, LARGE] {
        let mut ui = Ui::showing(demo_sprint(), size);
        ui.filter("@me");
        insta::assert_snapshot!(format!("my_cards_{}x{}", size.0, size.1), ui.text());
    }
}

#[test]
fn a_card_names_its_status_if_its_column_has_several() {
    let mut data = sprint(&["A", "B"], &[("PAY-1", "A"), ("PAY-2", "B")]);
    data.columns[1] = samples::column("Closed", &["B", "Released"]);
    let released = with(data.clone(), "PAY-2", |story| Story {
        status: samples::status("Released"),
        ..story
    });

    let card = |data: &Snapshot, name| alone(data.clone(), name, 160);
    assert_eq!(card(&data, "PAY-1"), "PAY-1 Title of PAY-1 3 pts / Alex");
    let other = "PAY-2 Title of PAY-2 3 pts / Alex · B";
    assert_eq!(card(&data, "PAY-2"), other);
    let other = "PAY-2 Title of PAY-2 3 pts / Alex · Released";
    assert_eq!(card(&released, "PAY-2"), other);
}

/// The column for all that no other one takes can have several as well.
#[test]
fn a_card_without_a_column_names_its_status() {
    let data = sprint(&["A"], &[("PAY-1", "Parked\u{1b}[2J")]);

    let card = alone(data, "PAY-1", 160);

    assert_eq!(card, "PAY-1 Title of PAY-1 3 pts / Alex · Parked[2J");
}
