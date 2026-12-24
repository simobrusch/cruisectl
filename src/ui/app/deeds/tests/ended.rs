//! What GitHub had only taken. Its form waits until the engine says how that ended.

use super::texts::{kept, open};
use super::*;
use crate::domain::{DeedId, Doubt, Ended};

const NOT_DONE: &str = "This wasn't done, so you can go on with it here.";
const UNCLEAR: &str = "Nobody knows whether this worked. Look at it on GitHub";

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("a time")
}

fn id() -> DeedId {
    DeedId::of(Some(&alex().id), &comment("Thanks"))
}

fn doubt(second: i64, is_taken: bool) -> Snapshot {
    let doubt = Doubt {
        id: id(),
        at: at(20),
        since: at(second),
        what: "GitHub: comment".into(),
        target: "shop/pay#87".into(),
        is_taken,
    };
    Snapshot {
        doubts: vec![doubt],
        ..data(alex())
    }
}

fn ended(second: i64, is_made: bool) -> Snapshot {
    let ended = Ended {
        id: id(),
        since: at(second),
        is_made,
    };
    Snapshot {
        ended: vec![ended],
        ..data(alex())
    }
}

/// GitHub took it at second 50.
fn taken() -> Ui {
    let mut ui = Ui::sent("Thanks");
    ui.answer(question());
    ui.key(KeyCode::Char('y'));
    take(&mut ui);
    ui
}

fn take(ui: &mut Ui) {
    let text = "GitHub took this.".into();
    ui.answer(ActionOutcome::Taken {
        text,
        since: at(50),
    });
    ui.shows("GitHub took this.");
}

fn has_form_after(ui: &mut Ui, snapshot: Snapshot) -> bool {
    ui.gets(ToUi::Snapshot(Box::new(snapshot)));
    ui.text().contains("text=<Thanks>")
}

#[test]
fn a_taken_form_comes_back_only_if_it_was_not_done() {
    let mut ui = taken();
    assert!(!ui.text().contains("text=<"));
    assert!(!has_form_after(&mut ui, doubt(50, true)));
    assert!(!has_form_after(&mut ui, ended(50, true)));
    assert!(!ui.text().contains(NOT_DONE));
    assert!(ui.app.aside.is_empty());

    let mut ui = taken();
    assert!(has_form_after(&mut ui, ended(50, false)));
    ui.shows(NOT_DONE);
}

/// Without a word from the engine, a text that is there says nothing.
#[test]
fn a_missing_doubt_is_no_end() {
    let mut ui = taken();
    for is_cut in [false, true] {
        for _ in 0..3 {
            let snapshot = Snapshot {
                texts: vec![kept(1, "Thanks")],
                is_cut,
                ..data(alex())
            };
            assert!(!has_form_after(&mut ui, snapshot));
        }
    }
    assert!(has_form_after(&mut ui, ended(50, false)));
}

/// Snapshots and answers don't wait for each other.
#[test]
fn only_the_end_of_this_very_try_counts() {
    let mut ui = taken();
    for older in [ended(40, false), ended(40, true), doubt(40, false)] {
        assert!(!has_form_after(&mut ui, older));
        assert_eq!(ui.app.aside.len(), 1);
    }

    let mut ui = Ui::sent("Thanks");
    ui.answer(question());
    ui.key(KeyCode::Char('y'));
    ui.gets(ToUi::Snapshot(Box::new(ended(50, false))));
    take_before_text(&mut ui);
    ui.shows("text=<Thanks>");
}

/// The end is known already when the answer comes.
fn take_before_text(ui: &mut Ui) {
    let text = "GitHub took this.".into();
    ui.answer(ActionOutcome::Taken {
        text,
        since: at(50),
    });
}

#[test]
fn a_taken_form_comes_back_once_nobody_can_know() {
    let mut ui = taken();
    assert!(has_form_after(&mut ui, doubt(50, false)));
    ui.shows(UNCLEAR);

    // Whoever leaves it finds the text in a new form.
    ui.key(KeyCode::Esc);
    ui.key(KeyCode::Char('n'));
    let snapshot = Snapshot {
        texts: vec![kept(1, "Thanks")],
        ..doubt(50, false)
    };
    assert!(!has_form_after(&mut ui, snapshot));
    open(&mut ui);
    ui.shows("text=<Thanks>");
}
