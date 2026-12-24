//! The user can say that an unclear deed is settled for them.

use super::*;
use crate::domain::{Actor, DeedId, Doubt, LogEntry, Stage};

fn line(second: i64, what: &str) -> LogEntry {
    LogEntry {
        at: Timestamp::from_second(second).expect("a time"),
        actor: Actor::Me,
        what: what.into(),
        target: Some("shop/pay#87".into()),
        result: "GitHub gave no answer.".into(),
        id: None,
        stage: Stage::Finished,
        site: None,
    }
}

fn on_log() -> Ui {
    let mut ui = Ui::empty();
    let doubt = Doubt {
        id: DeedId("d1".into()),
        at: Timestamp::from_second(20).expect("a time"),
        since: Timestamp::from_second(25).expect("a time"),
        what: "GitHub: comment".into(),
        target: "shop/pay#87".into(),
        is_taken: false,
    };
    let snapshot = Snapshot {
        doubts: vec![doubt],
        log: vec![line(30, "GitHub: merge"), line(20, "GitHub: comment")],
        ..data(alex())
    };
    ui.gets(ToUi::Snapshot(Box::new(snapshot)));
    ui.types(":log");
    ui.key(KeyCode::Enter);
    ui.shows("GitHub: merge");
    ui
}

fn settles(is_there: bool) -> Vec<Effect> {
    vec![Effect::Send(ToEngine::Settle {
        id: DeedId("d1".into()),
        at: Timestamp::from_second(20).expect("a time"),
        is_there,
    })]
}

/// The line with the doubt is chosen, and the user is asked.
fn asked() -> Ui {
    let mut ui = on_log();
    ui.key(KeyCode::Down);
    ui.shows("a Settled");
    assert_eq!(ui.key(KeyCode::Char('a')), []);
    ui.shows("comment, shop/pay#87");
    ui
}

#[test]
fn only_an_unclear_deed_can_be_settled() {
    let mut ui = on_log();
    // The first line is about something that is clear.
    assert!(!ui.text().contains("Settled"));
    assert_eq!(ui.key(KeyCode::Char('a')), []);
    assert!(!ui.text().contains("It is there"));
}

#[test]
fn the_user_says_what_they_saw_with_a_key_or_a_click() {
    for (key, words, is_there) in [('y', "It is there", true), ('n', "It isn't there", false)] {
        assert_eq!(asked().key(KeyCode::Char(key)), settles(is_there));
        let mut ui = asked();
        assert_eq!(ui.click(words), settles(is_there));
        assert!(!ui.text().contains("It is there"));
    }

    let mut ui = on_log();
    ui.key(KeyCode::Down);
    assert_eq!(ui.click("Settled"), []);
    ui.shows("It is there");
}

/// Who hasn't looked yet can go and look.
#[test]
fn the_question_can_be_left_without_an_answer() {
    let mut ui = asked();
    assert_eq!(ui.key(KeyCode::Esc), []);
    assert!(!ui.text().contains("It is there"));

    let mut ui = asked();
    assert_eq!(ui.click("Not now"), []);
    assert!(!ui.text().contains("It is there"));
}
