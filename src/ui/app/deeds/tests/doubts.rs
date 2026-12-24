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

fn settles() -> Vec<Effect> {
    vec![Effect::Send(ToEngine::Settle(DeedId("d1".into())))]
}

#[test]
fn an_unclear_deed_is_settled_with_a_key_or_a_click() {
    let mut ui = on_log();
    // The first line is about something that is clear.
    assert!(!ui.text().contains("Settled"));
    assert_eq!(ui.key(KeyCode::Char('a')), []);

    ui.key(KeyCode::Down);
    ui.shows("a Settled");
    assert_eq!(ui.key(KeyCode::Char('a')), settles());

    let mut ui = on_log();
    ui.key(KeyCode::Down);
    assert_eq!(ui.click("Settled"), settles());
}
