//! Every window size, also with wide characters.

use std::collections::BTreeMap;

use cruisectl::domain::Snapshot;
use cruisectl::protocol::{ActionOutcome, ToEngine};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;

use super::support::*;

const TOO_SMALL: &str = "Please make the window at least 80x24.";
const WIDE: &str = "日本語 👨‍👩‍👧‍👦 e\u{301}";

fn wide_snapshot() -> Snapshot {
    let mut data = snapshot();
    data.problems = vec![WIDE.repeat(9)];
    for sprint in &mut data.sprints {
        sprint.name = WIDE.repeat(9);
    }
    data
}

/// The shell in every state that draws something of its own.
fn states() -> Vec<Ui> {
    let mut help = Ui::showing(wide_snapshot());
    help.keys("?G");
    let mut prompt = Ui::showing(wide_snapshot());
    prompt.keys(":");
    prompt.app.on_paste(&WIDE.repeat(9));
    let mut question = Ui::probes();
    question.command(":board");
    question.keys("L");
    let text = ActionOutcome::NeedsConfirmation(WIDE.repeat(90));
    question.app.on_message(outcome(1, text));
    let mut stopped = Ui::showing(wide_snapshot());
    stopped.app.on_disconnect();
    let mut typing = Ui::showing(wide_snapshot());
    typing.size = (40, 10);
    typing.keys(":");
    vec![
        Ui::showing(wide_snapshot()),
        Ui::fresh(),
        help,
        prompt,
        question,
        stopped,
        typing,
    ]
}

#[test]
fn every_size_can_be_drawn() {
    for (index, mut ui) in states().into_iter().enumerate() {
        // Every state looks the same in a small window, except while typing, so
        // two are enough for those, and some sizes are enough for the others.
        let (from, step) = if index == 0 || index == 6 {
            ((0, 0), 1)
        } else {
            ((80, 24), 5)
        };
        for width in (from.0..=120).step_by(step) {
            for height in from.1..=40 {
                ui.size = (width, height);
                ui.buffer();
            }
        }
    }
}

#[test]
fn a_small_window_says_what_to_do() {
    let mut ui = Ui::demo();
    for size in [(79, 24), (80, 23), (40, 10)] {
        ui.size = size;
        assert!(ui.shows(TOO_SMALL), "{size:?}");
        assert!(!ui.shows("Sprint 42"), "{size:?}");
    }
    ui.size = (20, 10);
    let words = ui.text().split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(words, TOO_SMALL);

    ui.size = (80, 24);
    assert!(!ui.shows(TOO_SMALL));
}

#[test]
fn the_position_survives_a_small_window() {
    let mut ui = Ui::probes();
    ui.command(":board");
    ui.keys("jjj");
    let before = ui.text();

    ui.size = (10, 3);
    assert!(!ui.shows("cursor"));
    assert_eq!(ui.keys("jkGg/x?L"), []);
    assert_eq!(ui.command(":work"), []);
    assert_eq!(ui.command(":shutdown"), []);
    ui.app.on_paste("text");
    ui.key(ESC);
    ui.size = (80, 24);

    assert_eq!(ui.text(), before);
}

#[test]
fn a_small_window_can_still_be_quit() {
    let mut ui = Ui::probes();
    ui.size = (40, 10);

    ui.keys("j:q");
    assert!(ui.bottom().contains(":q"), "{}", ui.text());
    assert_eq!(ui.key(ENTER), [Effect::Quit]);
}

#[test]
fn what_was_typed_in_a_small_window_is_forgotten() {
    let mut ui = Ui::probes();
    ui.size = (40, 10);
    ui.keys(":");
    ui.size = (80, 24);
    ui.keys("j");
    assert!(ui.shows("cursor=1"), "{}", ui.text());

    ui.size = (40, 10);
    assert_eq!(ui.command("q"), []);
}

#[test]
fn half_a_sequence_does_not_survive_a_small_window() {
    let mut ui = Ui::probes();
    ui.size = (40, 10);
    ui.keys("g");
    ui.size = (80, 24);
    assert_eq!(ui.bottom(), "");
    ui.keys("g");
    assert!(ui.shows("last=None"), "{}", ui.text());

    // Nor does one that was begun before.
    ui.size = (40, 10);
    ui.keys("x");
    ui.size = (80, 24);
    ui.keys("g");
    assert!(ui.shows("last=None"), "{}", ui.text());
}

#[test]
fn a_small_window_can_be_quit_with_your_own_keys() {
    let own = BTreeMap::from([("command".to_string(), vec!["z z".to_string()])]);
    let keymap = KeyMap::with(&own).expect("valid keys");
    let mut ui = Ui::with(App::with_screens(keymap, probe_pages()));
    ui.size = (40, 10);

    assert_eq!(ui.command("zzq"), [Effect::Quit]);
}

#[test]
fn ctrl_c_says_how_to_quit_in_a_small_window_too() {
    let mut ui = Ui::probes();
    ui.size = (40, 10);
    ui.ctrl('c');
    assert_eq!(ui.bottom(), "Type :q to quit.");

    ui.keys(":");
    assert!(!ui.shows("Type :q"));
    ui.ctrl('c');
    assert!(ui.bottom().contains("Type :q to quit."), "{}", ui.bottom());
    ui.keys("q");
    assert_eq!(ui.key(ENTER), [Effect::Quit]);
}

#[test]
fn a_failure_waits_for_a_larger_window() {
    let mut ui = Ui::probes();
    ui.keys("L");
    ui.size = (40, 10);
    ui.app.on_message(failed(1, "Not allowed."));
    ui.keys("jj");
    ui.size = (80, 24);

    assert_eq!(ui.bottom().trim(), "Not allowed.");
}

#[test]
fn a_question_that_does_not_fit_cannot_be_confirmed() {
    let mut ui = Ui::real();
    ui.command(":shutdown");
    ui.size = (40, 10);
    ui.buffer();
    assert_eq!(ui.keys("y"), []);

    ui.size = (80, 24);
    assert!(ui.shows("will stop"));
    assert_eq!(ui.keys("y"), [Effect::Send(ToEngine::Shutdown)]);
}

#[test]
fn a_long_question_is_confirmed_only_after_its_end_was_shown() {
    let mut ui = Ui::probes();
    ui.keys("L");
    let text: String = (1..=30).map(|n| format!("Line {n}.\n")).collect();
    let asks = ActionOutcome::NeedsConfirmation(text);
    ui.app.on_message(outcome(1, asks));

    assert!(ui.shows("Line 1."));
    assert!(!ui.shows("Line 30."));
    assert!(ui.shows("n No"), "{}", ui.text());
    assert!(!ui.shows("y Yes"), "{}", ui.text());
    assert_eq!(ui.keys("y"), []);

    ui.keys(&"j".repeat(40));
    assert!(ui.shows("Line 30."), "{}", ui.text());
    assert!(ui.shows("y Yes"));
    ui.keys("k");
    assert!(!ui.shows("Line 30."), "it stops at the end");
    ui.keys(&"k".repeat(40));
    assert!(ui.shows("Line 1."));
    assert_eq!(ui.keys("y").len(), 1, "it was read");
}

#[test]
fn a_long_question_can_be_refused_right_away() {
    let mut ui = states().swap_remove(4);
    assert!(ui.shows("n No"));

    assert_eq!(ui.keys("n"), []);
    assert!(!ui.shows("n No"));
}
