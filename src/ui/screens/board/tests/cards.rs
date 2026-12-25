//! The layout of a card.

use ratatui::style::{Color, Modifier};

use super::support::*;
use crate::domain::{Person, Pr, Snapshot, Story, samples};
use crate::ui::theme::Theme;

/// One card of the demo in the first column, in a window of this width.
fn demo_card(name: &str, width: u16) -> String {
    alone(demo_sprint(), name, width)
}

#[test]
fn a_card_shows_what_matters_now() {
    for (name, text) in [
        (
            "PAY-142",
            "PAY-142 #88 5 pts / Retry failed webhooks / Alex · your check · clean",
        ),
        (
            "PAY-148",
            "PAY-148 #90 2 pts / Fix date parsing / Alex · not clean: checks failed / copilot works",
        ),
        (
            "PAY-151",
            "PAY-151 3 pts / Add rate limit / Alex · claude works",
        ),
        (
            "PAY-133",
            "PAY-133 #83 5 pts / Audit log endpoint / Alex · waits too long: 5d / not proven: required checks missing / waiting for Lena",
        ),
        (
            "PAY-129",
            "PAY-129 #91 3 pts / Token refresh / Lena · your review / not proven: required checks missing",
        ),
        ("PAY-158", "PAY-158 2 pts / Update API docs / Unassigned"),
        (
            "PAY-130",
            "PAY-130 1 pt / Clean up old jobs / Jonas · Released",
        ),
    ] {
        assert_eq!(demo_card(name, 160), text);
    }
}

/// Its story is already back in the sprint, but not in its old place.
#[test]
fn a_card_says_that_its_undo_is_not_finished() {
    let half_done = |name: &str, width| {
        let snapshot = Snapshot {
            pending: vec![key(name)],
            putting_back: vec![key(name)],
            ..demo_sprint()
        };
        alone(snapshot, name, width)
    };

    assert_eq!(
        half_done("PAY-151", 160),
        "PAY-151 … 3 pts / Add rate limit / Alex · being put back · claude works"
    );
    // It stays when it gets narrow.
    let narrow = half_done("PAY-148", 80);
    assert!(narrow.contains("being put back"), "{narrow}");
}

#[test]
fn at_100_columns_the_status_still_fits() {
    assert_eq!(
        demo_card("PAY-148", 100),
        "PAY-148 #90 2 pts / Fix date parsing / Alex · checks failed / copilot works"
    );
}

#[test]
fn the_number_of_the_pr_goes_first_when_it_gets_narrow() {
    let long = |snapshot: Snapshot| Snapshot {
        stories: vec![Story {
            points: Some(0.5),
            ..story("PAYMENTS-142", "To Do")
        }],
        prs: vec![Pr {
            story: Some(key("PAYMENTS-142")),
            ..snapshot.prs[0].clone()
        }],
        sprints: sprint(&[], &[]).sprints,
        ..snapshot
    };

    let wide = alone(long(demo_sprint()), "PAYMENTS-142", 160);
    let narrow = alone(long(demo_sprint()), "PAYMENTS-142", 100);

    assert!(wide.starts_with("PAYMENTS-142 #83 0.5 pts"), "{wide}");
    assert!(narrow.starts_with("PAYMENTS-142 0.5 pts /"), "{narrow}");
}

#[test]
fn a_long_title_takes_two_lines_at_most() {
    let snapshot = with(demo_sprint(), "PAY-155", |story| Story {
        title: "Cache the customer lookup so that invoices with many lines are fast".into(),
        points: None,
        ..story
    });

    assert_eq!(
        alone(snapshot, "PAY-155", 100),
        "PAY-155 / Cache the customer / lookup so that invoi… / Alex"
    );
}

#[test]
fn a_wide_card_has_the_title_beside_the_key() {
    let long = "Cache the customer lookup so that invoices with many lines are fast. ".repeat(2);
    let snapshot = with(demo_sprint(), "PAY-142", |story| Story {
        title: long.clone(),
        status: samples::status("To Do"),
        rank: 0,
        ..story
    });
    let lines = Ui::showing(snapshot, SMALL).lines();
    let card: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.split_once('┃'))
        .map(|(_, text)| text)
        .collect();

    assert_eq!(card[0].trim_end().len(), 77, "up to the edge: {card:?}");
    assert!(
        card[0].starts_with(" PAY-142  Cache the customer"),
        "{card:?}"
    );
    assert!(card[0].ends_with("  #88  5 pts"), "{card:?}");
    assert!(card[1].starts_with("          lines are"), "{card:?}");
    assert!(card[1].ends_with('…'), "{card:?}");
    assert_eq!(card[2].trim(), "Alex · your check · clean");
}

#[test]
fn a_name_is_only_shortened_to_make_room() {
    let named = |name: &str, width| {
        let snapshot = with(demo_sprint(), "PAY-142", |story| Story {
            assignee: Some(Person {
                name: name.into(),
                ..person("Alex")
            }),
            ..story
        });
        alone(snapshot, "PAY-142", width)
    };

    let start = "PAY-142 #88 5 pts / Retry failed webhooks";
    let both = format!("{start} / Maximilian Weber · your check / clean");
    assert_eq!(named("Maximilian Weber", 160), both);
    let below = format!("{start} / Maximilian Weber / your check · clean");
    assert_eq!(named("Maximilian Weber", 100), below);
}

#[test]
fn a_very_long_key_or_name_is_cut() {
    let name = "LONG".repeat(30);
    let snapshot = Snapshot {
        columns: samples::columns(&[&name, "Done"]),
        ..sprint(&[], &[(&name, &name)])
    };
    for size in [SMALL, (100, 24), LARGE] {
        let ui = Ui::showing(snapshot.clone(), size);

        assert!(ui.shows("┃ LONG"), "{}", ui.text());
        assert!(ui.shows("Title of"), "the title stays: {}", ui.text());
    }
}

#[test]
fn text_from_outside_is_cleaned() {
    let evil = "a\u{1b}[31mb\u{202e}c\nd";
    let snapshot = with(demo_sprint(), "PAY-155", |story| Story {
        title: evil.into(),
        assignee: Some(Person {
            id: "x".into(),
            name: evil.into(),
        }),
        ..story
    });
    let snapshot = Snapshot {
        columns: samples::columns(&["To Do", evil]),
        ..snapshot
    };
    let ui = Ui::showing(snapshot, LARGE);

    let text = ui.text();
    assert!(!text.contains(['\u{1b}', '\u{202e}']));
    assert_eq!(text.matches("a[31mbc d").count(), 3, "{text}");
}

#[test]
fn wide_characters_keep_the_columns_aligned() {
    let snapshot = with(demo_sprint(), "PAY-155", |story| Story {
        title: "請求書の顧客検索をキャッシュする 👩‍💻 そして速くする".into(),
        ..story
    });
    let ui = Ui::showing(snapshot, (100, 24));
    let buffer = ui.buffer();

    let (x, y) = find(&buffer, "┃").expect("a card has the cursor");
    // The second column starts at the same place in every row of the card.
    let next = (x + 1..100).find(|x| buffer[(*x, y)].symbol() == "│");
    let next = next.expect("a card beside it");
    for row in y..y + 3 {
        assert_eq!(buffer[(next, row)].symbol(), "│", "{}", ui.text());
    }
}

#[test]
fn the_card_under_the_cursor_is_reversed_without_colors() {
    for theme in [Theme::new(true), Theme::new(false)] {
        let mut ui = Ui::showing(demo_sprint(), LARGE);
        ui.app = ui.app.with_theme(theme);
        let buffer = ui.buffer();
        let (x, y) = find(&buffer, "┃").expect("a card has the cursor");

        let style = |x| buffer[(x, y + 1)].style();
        assert!(style(x + 2).add_modifier.contains(Modifier::REVERSED));
        assert_eq!(style(x + 2).fg, Some(Color::Reset), "no color");
        assert_eq!(style(x + 2), style(x + 30), "one block to the edge");
    }
}

#[test]
fn names_and_titles_are_not_dimmed() {
    let ui = Ui::showing(demo_sprint(), LARGE);
    let buffer = ui.buffer();
    let (x, y) = find(&buffer, "│").expect("a card without the cursor");
    let is_dim = |x, y| buffer[(x, y)].modifier.contains(Modifier::DIM);

    assert!(is_dim(x, y), "the edge");
    assert!(!is_dim(x + 2, y), "the key");
    assert!(!is_dim(x + 2, y + 1), "the title");
    assert!(is_dim(x + 2, y + 2), "the person");
    let heading = y - 2;
    assert_eq!(buffer[(x, heading)].symbol(), "I", "In Progress");
    assert!(!is_dim(x, heading));
}
