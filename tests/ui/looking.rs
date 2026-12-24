//! What the views read from GitHub while they are open.

use cruisectl::domain::*;
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use jiff::SignedDuration;

use super::detail_support::*;
use super::lists::{assert_shows, open};
use super::support::*;

const OFFLINE: &str = "You're offline.";

fn failure(run: u64) -> Subject {
    Subject::Failure {
        repo: "shop/billing-api".into(),
        run,
        attempt: 1,
    }
}

/// The question that the open view asks after this many seconds.
fn asks(ui: &mut Ui, seconds: i64) -> Option<Subject> {
    let question = ui.looks_for(now() + SignedDuration::from_secs(seconds));
    question.map(|(_, at)| at)
}

fn fail(ui: &mut Ui, seconds: i64) {
    let at = now() + SignedDuration::from_secs(seconds);
    let (ask, at) = ui.looks_for(at).expect("a question");
    let answer = Err(OFFLINE.into());
    ui.app.on_message(ToUi::Look { ask, at, answer });
}

#[test]
fn each_tab_reads_what_it_shows() {
    for (number, tab, subject) in [
        (142, "4", Some(Subject::Changes(pr_id(88)))),
        (142, "5", Some(Subject::Talk(pr_id(88)))),
        (148, "6", Some(failure(1))),
        // Nothing failed there.
        (142, "6", None),
        (142, "1", None),
        (142, "2", None),
        (155, "4", None),
    ] {
        let mut ui = detail(snapshot(), story(number));
        ui.keys(tab);
        assert_eq!(asks(&mut ui, 0), subject, "{number} {tab}");
        assert_eq!(asks(&mut ui, 1), None, "one question is enough");
    }
}

#[test]
fn a_tab_says_that_it_loads_and_why_it_cannot() {
    for (item, tab) in [(story(142), "4"), (story(142), "5"), (story(148), "6")] {
        let mut ui = detail(snapshot(), item);
        ui.size = (80, 60);
        ui.keys(tab);
        assert_shows(&ui, &["Loading..."]);
        assert!(!ui.shows("No c"), "nobody knows that\n{}", ui.text());

        fail(&mut ui, 0);
        assert_shows(&ui, &["! You're offline."]);
        assert!(!ui.shows("Loading...") && !ui.shows("No c"));

        assert_eq!(asks(&mut ui, 19), None);
        assert!(asks(&mut ui, 20).is_some());
    }
}

/// Such as after a problem with the login, which the engine tries anew then.
#[test]
fn what_failed_is_read_again_at_once_if_the_user_wants_it() {
    let sync = [Effect::Send(ToEngine::Sync)];
    let mut views = [
        detail(snapshot(), story(142)),
        open(":pipelines", snapshot()),
    ];
    views[0].keys("4");
    for ui in &mut views {
        ui.size = (120, 24);
        assert!(!ui.shows("R Reload"));
        fail(ui, 0);
        assert_eq!(ui.click("R Reload"), sync);
        assert_shows(ui, &["Reading GitHub again."]);
        fail(ui, 1);
        assert_eq!(ui.command(":sync"), sync);
        assert!(asks(ui, 2).is_some());
    }
}

#[test]
fn an_open_view_keeps_its_text_when_a_later_question_fails() {
    let mut ui = tab(snapshot(), story(142), "4");
    fail(&mut ui, 20);

    let text = "! This is from just now. You're offline.";
    assert_shows(&ui, &[text, "3 files   +17 -2"]);
}

#[test]
fn an_answer_is_asked_for_again_after_the_engine_was_gone() {
    let mut ui = detail(snapshot(), story(142));
    ui.keys("4");
    assert!(asks(&mut ui, 0).is_some());

    ui.app.on_disconnect();
    assert_eq!(asks(&mut ui, 1), None, "nobody would answer");
    ui.app.on_message(same_version());
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));

    assert_eq!(asks(&mut ui, 2), Some(Subject::Changes(pr_id(88))));
}

#[test]
fn pipelines_reads_the_failure_only_where_it_is_shown() {
    let mut ui = open(":pipelines", snapshot());
    assert_eq!(asks(&mut ui, 0), None, "the list has no room for it");

    ui.size = (100, 24);
    assert_eq!(asks(&mut ui, 1), Some(failure(1)));
    assert_shows(&ui, &["Loading..."]);
    // The next one doesn't have to wait for an answer that nobody needs.
    ui.keys("j");
    assert_eq!(asks(&mut ui, 2), Some(failure(2)));
    ui.keys("j");
    assert_eq!(asks(&mut ui, 3), None, "this one has not failed");
}

#[test]
fn the_screen_behind_the_detail_view_keeps_its_own_answers() {
    let mut ui = open(":pipelines", snapshot());
    ui.size = (100, 24);
    let (ask, at) = ui.looks_for(now()).expect("a question");
    ui.key(ENTER);
    let answer = wait(cruisectl::demo::ports(now()).github.look(&at));
    let answer = answer.map(Box::new).map_err(|error| error.to_string());

    ui.app.on_message(ToUi::Look { ask, at, answer });
    ui.key(ESC);

    assert_shows(&ui, &["parse_date_utc FAILED"]);
    assert_eq!(asks(&mut ui, 900), None, "an attempt fails only once");
}
