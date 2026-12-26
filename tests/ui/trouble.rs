//! Failures, questions, and an engine that is gone or of another version.

use std::collections::BTreeMap;

use crossterm::event::KeyCode;
use cruisectl::domain::Snapshot;
use cruisectl::domain::work::{Hold, Phase, Step};
use cruisectl::protocol::{ActionOutcome, PROTOCOL, ToEngine, ToUi};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;

use super::support::*;

const STOPPED: &str = "The engine stopped. Press r to restart it.";

#[test]
fn a_stopped_engine_keeps_the_data_and_can_be_restarted() {
    let mut ui = Ui::probes();
    ui.app.on_disconnect();

    assert_eq!(ui.bottom().trim(), STOPPED);
    assert!(ui.shows("Sprint 42"));
    ui.keys("j");
    assert!(ui.shows("cursor=1"));
    assert_eq!(ui.bottom().trim(), STOPPED);

    assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
    assert_eq!(ui.bottom().trim(), "Waiting for the engine...");
    assert_eq!(ui.keys("r"), [], "it is already starting");
}

#[test]
fn a_restarted_engine_that_answers_is_back() {
    let mut ui = Ui::probes();
    ui.app.on_disconnect();
    ui.keys("r");
    ui.app.on_message(same_version());

    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));
    ui.keys("r");
    assert!(ui.shows("last=Some(Rerun)"), "{}", ui.text());
}

#[test]
fn a_restart_that_fails_can_be_tried_again() {
    let mut ui = Ui::demo();
    ui.app.on_disconnect();
    ui.keys("r");
    ui.app.on_failed_restart("No space left.");

    assert_eq!(ui.bottom().trim(), "No space left.");
    ui.keys("j");
    assert_eq!(ui.bottom().trim(), STOPPED);
    assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
}

/// It goes on, so it hasn't stopped, and by now it may be ready.
#[test]
fn an_engine_that_was_not_ready_in_time_can_be_tried_again() {
    let late = "The engine wasn't ready in time. Press r to try again.";
    let mut ui = Ui::probes();
    ui.app.on_disconnect();
    ui.keys("r");
    ui.app.on_late_engine();

    assert_eq!(ui.bottom().trim(), late);
    ui.keys("j");
    assert_eq!(ui.bottom().trim(), late);
    assert!(ui.shows("r Try again"), "{}", ui.text());
    assert!(!ui.shows("Restart the engine"), "{}", ui.text());
    assert_eq!(ui.command(":sync"), []);
    assert_eq!(ui.bottom().trim(), late, "it may well be running");

    ui.keys("j");
    assert_eq!(ui.click("wasn't ready"), [Effect::RestartEngine]);
    ui.app.on_late_engine();
    assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
    assert_eq!(ui.bottom().trim(), "Waiting for the engine...");
    ui.app.on_message(same_version());
    assert_eq!(ui.bottom(), "");
}

#[test]
fn the_end_of_the_old_engine_does_not_end_the_restart() {
    let mut ui = Ui::demo();
    ui.app.on_disconnect();
    ui.keys("r");
    ui.app.on_message(ToUi::Bye);
    ui.app.on_disconnect();

    assert_eq!(ui.bottom().trim(), "Waiting for the engine...");
    assert_eq!(ui.keys("r"), []);
}

#[test]
fn only_a_demo_with_a_new_engine_started_afresh() {
    let afresh = "The demo started afresh, so your changes are gone.";
    for (open, is_new, text) in [
        (Ui::demo as fn() -> Ui, true, afresh),
        (Ui::demo, false, ""),
        (Ui::real, true, ""),
    ] {
        let mut ui = open();
        ui.app.on_disconnect();
        ui.keys("r");
        if is_new {
            ui.app.on_new_engine();
        }
        ui.app.on_message(same_version());

        assert_eq!(ui.bottom().trim(), text);
        ui.keys("j");
        assert_eq!(ui.bottom(), "");
    }
}

/// Agents use up a plan or money, so nobody may miss that they go on.
#[test]
fn a_new_engine_tells_with_which_stories_agents_go_on() {
    let told = "Agents go on with PAY-151, PAY-155.";
    let mut ui = Ui::fresh();
    ui.app.on_started_engine();
    ui.app.on_message(same_version());
    let not_read_yet = Snapshot {
        works: None,
        ..quiet_snapshot()
    };
    ui.app.on_message(ToUi::Snapshot(Box::new(not_read_yet)));
    assert_eq!(ui.bottom(), "");

    let loaded = || ToUi::Snapshot(Box::new(with_works(quiet_snapshot())));
    ui.app.on_message(loaded());
    assert_eq!(ui.bottom().trim(), told);
    ui.keys("j");
    ui.app.on_message(loaded());
    assert_eq!(ui.bottom(), "", "once is enough");

    // After a restart too.
    ui.app.on_disconnect();
    ui.keys("r");
    ui.app.on_new_engine();
    ui.app.on_message(same_version());
    ui.app.on_message(loaded());
    assert_eq!(ui.bottom().trim(), told);
}

/// The next try finds it running, but nobody has told the user of its start.
#[test]
fn an_engine_that_was_not_ready_in_time_still_tells_of_its_works() {
    let mut ui = Ui::showing(with_works(quiet_snapshot()));
    ui.app.on_disconnect();
    ui.keys("r");
    ui.app.on_late_engine();
    assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
    ui.app.on_message(same_version());
    let loaded = || ToUi::Snapshot(Box::new(with_works(quiet_snapshot())));
    ui.app.on_message(loaded());
    let told = "Agents go on with PAY-151, PAY-155.";
    assert_eq!(ui.bottom().trim(), told);
    ui.keys("j");
    ui.app.on_message(loaded());
    assert_eq!(ui.bottom(), "", "once is enough");
}

#[test]
fn a_new_engine_tells_which_stories_wait_to_begin() {
    let started = |works: &[_]| {
        let mut ui = Ui::fresh();
        ui.app.on_started_engine();
        ui.app.on_message(same_version());
        let snapshot = showing_works(quiet_snapshot(), works);
        ui.app.on_message(ToUi::Snapshot(Box::new(snapshot)));
        ui.bottom().trim().to_string()
    };
    let first = ("PAY-151", Phase::Doing(Step::Build), None);
    let next = ("PAY-157", Phase::Queued, None);
    let held = ("PAY-158", Phase::Queued, Some(Hold::Paused));

    let both = started(&[first, next.clone(), held.clone()]);
    let expected = "Agents go on with PAY-151 and will begin PAY-157 by themselves.";
    assert_eq!(both, expected);
    let one = started(&[next, held.clone()]);
    assert_eq!(one, "Agents will begin PAY-157 by themselves.");
    assert_eq!(started(&[held]), "");
}

/// Then somebody else has seen it, or nothing has stopped.
#[test]
fn an_engine_that_ran_already_does_not_tell_of_its_works() {
    let ui = Ui::showing(with_works(quiet_snapshot()));
    assert_eq!(ui.bottom(), "");
}

#[test]
fn a_goodbye_counts_as_stopped() {
    let mut ui = Ui::demo();
    ui.app.on_message(ToUi::Bye);

    assert_eq!(ui.bottom().trim(), STOPPED);
}

#[test]
fn the_restart_works_from_the_help_and_before_the_first_data() {
    let mut ui = Ui::demo();
    ui.keys("?");
    ui.app.on_disconnect();
    assert_eq!(ui.keys("r"), [Effect::RestartEngine]);

    let mut ui = Ui::fresh();
    ui.app.on_disconnect();
    assert!(!ui.shows("Loading..."));
    assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
}

#[test]
fn the_restart_uses_your_own_key() {
    for (keys, shown, press) in [(vec!["X"], "Press X to", "X"), (vec![], STOPPED, "r")] {
        let keys = keys.into_iter().map(String::from).collect();
        let own = BTreeMap::from([("rerun".to_string(), keys)]);
        let mut ui = Ui::with(App::new(KeyMap::with(&own).expect("valid keys")));
        ui.app.on_disconnect();

        assert!(ui.bottom().contains(shown), "{}", ui.bottom());
        assert_eq!(ui.keys(press), [Effect::RestartEngine]);
    }
}

#[test]
fn nothing_is_sent_to_a_stopped_engine() {
    let mut ui = Ui::probes();
    ui.app.on_disconnect();

    let missing = "The engine isn't running. Press r to restart it.";
    assert_eq!(ui.keys("L"), []);
    assert_eq!(ui.bottom().trim(), missing);
    ui.keys("j");
    assert_eq!(ui.bottom().trim(), STOPPED);
    for command in [":sync", ":shutdown"] {
        assert_eq!(ui.command(command), []);
        assert_eq!(ui.bottom().trim(), missing, "{command}");
    }
    ui.keys("r");
    ui.command(":sync");
    assert_eq!(ui.bottom().trim(), "The engine isn't ready yet.");
}

#[test]
fn another_version_offers_a_restart_and_names_busy_agents() {
    let mut ui = Ui::demo();
    ui.app.on_message(welcome(PROTOCOL, "0.0.9\x1b", 2));

    let text = ui.text();
    assert!(text.contains("0.0.9"), "{text}");
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
    assert!(text.contains("2 sessions are running"), "{text}");
    assert_eq!(ui.keys("y"), [Effect::RestartEngine]);
    assert_eq!(ui.bottom().trim(), "Waiting for the engine...");
}

#[test]
fn another_protocol_offers_a_restart_too() {
    let mut ui = Ui::fresh();
    let version = env!("CARGO_PKG_VERSION");
    ui.app.on_message(welcome(PROTOCOL + 1, version, 0));

    assert!(ui.shows("Restart it?"), "{}", ui.text());
    assert!(!ui.shows("working"));
}

#[test]
fn without_a_common_protocol_only_a_restart_or_a_stop_helps() {
    let text = "The engine is another version. Restart it with r, or quit with :q.";
    let mut ui = Ui::fresh();
    ui.app.on_message(welcome(PROTOCOL + 1, "0.0.9", 1));
    assert!(ui.shows("Restart it?"));
    assert_eq!(ui.bottom(), "", "the question says it all");
    ui.keys("n");

    assert_eq!(ui.bottom().trim(), text);
    assert!(!ui.shows("Loading..."));
    assert!(ui.shows("r Restart the engine"));
    // The engine would hang up.
    assert_eq!(ui.command(":sync"), []);
    assert_eq!(ui.bottom().trim(), text);

    assert_eq!(ui.command(":shutdown"), []);
    assert!(ui.shows("1 session is running and will end."));
    assert_eq!(ui.keys("y"), [Effect::Send(ToEngine::Shutdown)]);
}

#[test]
fn a_kept_engine_is_restarted_only_after_asking_about_its_agents() {
    let mut ui = Ui::fresh();
    ui.app.on_message(welcome(PROTOCOL + 1, "0.0.9", 2));
    ui.keys("n");

    for _ in 0..2 {
        assert_eq!(ui.keys("r"), []);
        assert!(ui.shows("The engine is version 0.0.9"), "{}", ui.text());
        assert!(ui.shows("2 sessions are running and will end."));
        assert_eq!(ui.keys("n"), []);
        assert!(!ui.shows("will end"));
        assert!(ui.bottom().contains("Restart it with r"));
    }
    ui.keys("r");
    assert_eq!(ui.keys("y"), [Effect::RestartEngine]);
}

#[test]
fn a_kept_engine_without_real_work_is_restarted_at_once() {
    for (mut ui, busy) in [(Ui::fresh(), 0), (Ui::fresh_demo(), 0)] {
        ui.app.on_message(welcome(PROTOCOL + 1, "0.0.9", busy));
        ui.keys("n");

        assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
    }
}

#[test]
fn a_kept_engine_asks_with_your_own_keys_too() {
    for keys in [vec!["X".to_string()], Vec::new()] {
        let press = keys.first().cloned().unwrap_or("r".into());
        let own = BTreeMap::from([("rerun".to_string(), keys)]);
        let mut ui = Ui::with(App::new(KeyMap::with(&own).expect("valid keys")));
        ui.app.on_message(welcome(PROTOCOL + 1, "0.0.9", 1));
        ui.keys("n");

        assert_eq!(ui.keys(&press), []);
        assert!(ui.shows("1 session is running and will end."));
        ui.keys("n");
        // The same after half a sequence.
        assert_eq!(ui.keys(&format!("g{press}")), []);
        assert!(ui.shows("1 session is running and will end."));
    }
}

#[test]
fn refusing_the_restart_keeps_the_engine_and_says_how_to_do_it_later() {
    let mut ui = Ui::demo();
    ui.app.on_message(welcome(PROTOCOL, "0.0.9", 0));

    assert_eq!(ui.keys("n"), []);
    assert!(ui.bottom().contains(":shutdown"), "{}", ui.bottom());
    assert_eq!(ui.command(":sync").len(), 1);
}

#[test]
fn outcomes_belong_to_their_action() {
    let mut ui = two_on_their_way();
    ui.app
        .on_message(outcome(2, ActionOutcome::Done("Undone.".into())));
    assert_eq!(ui.bottom().trim(), "Undone.");

    ui.app.on_message(failed(2, "Twice."));
    ui.app.on_message(failed(99, "Unknown."));
    assert_eq!(ui.bottom().trim(), "Undone.");

    ui.app.on_message(asks(1));
    assert_eq!(ui.keys("y"), [act(1, move_story("PAY-129"), true)]);
}

#[test]
fn a_failure_stays_until_the_next_key() {
    let mut ui = two_on_their_way();
    ui.app
        .on_message(failed(1, "PAY-129 needs\none more approval."));
    let text = "PAY-129 needs one more approval.";
    assert_eq!(ui.bottom().trim(), text);

    let done = ActionOutcome::Done("Undone.".into());
    ui.app.on_message(outcome(2, done));
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));
    assert_eq!(ui.bottom().trim(), text);

    ui.keys("j");
    assert!(!ui.shows("approval"));
}

#[test]
fn a_second_failure_is_shown_after_the_first() {
    let mut ui = two_on_their_way();
    ui.app.on_message(failed(1, "First."));
    ui.app.on_message(failed(2, "Second."));

    assert_eq!(ui.bottom().trim(), "First. (1 more)");
    ui.keys("j");
    assert_eq!(ui.bottom().trim(), "Second.");
    ui.keys("j");
    assert_eq!(ui.bottom(), "");
}

#[test]
fn a_failure_is_not_lost_behind_the_prompt() {
    let mut ui = two_on_their_way();
    ui.keys(":");
    ui.app.on_message(failed(1, "Not allowed."));
    ui.keys("bo");
    ui.key(ESC);

    assert_eq!(ui.bottom().trim(), "Not allowed.");
    ui.keys("j");
    assert_eq!(ui.bottom(), "");
}

#[test]
fn a_key_before_the_drawing_does_not_take_the_failure() {
    let mut ui = two_on_their_way();
    ui.app.on_message(failed(1, "Not allowed."));
    ui.blind_key(KeyCode::Char('j'));

    assert_eq!(ui.bottom().trim(), "Not allowed.");
}

#[test]
fn a_failure_without_a_reason_still_says_something() {
    let mut ui = two_on_their_way();
    ui.app.on_message(failed(1, " \n\x1b"));

    assert_eq!(
        ui.bottom().trim(),
        "That didn't work, and there is no reason given."
    );
}

#[test]
fn a_restart_forgets_an_unfinished_sequence() {
    let unbound = BTreeMap::from([("rerun".to_string(), Vec::new())]);
    for keymap in [
        KeyMap::default(),
        KeyMap::with(&unbound).expect("valid keys"),
    ] {
        let mut ui = Ui::with(App::with_screens(keymap, probe_pages()));
        ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));
        ui.app.on_disconnect();
        ui.keys("g");
        assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
        ui.keys("g");
        assert!(ui.shows("last=None"), "{}", ui.text());
    }
}

#[test]
fn after_a_restart_the_welcome_counts_until_new_data_arrives() {
    let mut ui = Ui::real();
    ui.app.on_disconnect();
    ui.keys("r");
    ui.app.on_message(same_version());

    // The old data still shows two working agents.
    assert_eq!(ui.command(":shutdown").len(), 1);

    ui.app.on_message(ToUi::Snapshot(Box::new(real_snapshot())));
    assert_eq!(ui.command(":shutdown"), []);
    assert!(ui.shows("2 sessions are running"));
}

#[test]
fn r_restarts_the_engine_even_if_it_means_something_else() {
    let own = BTreeMap::from([
        ("rerun".to_string(), Vec::new()),
        ("open".to_string(), vec!["r".to_string()]),
    ]);
    let keymap = KeyMap::with(&own).expect("valid keys");
    let mut ui = Ui::with(App::with_screens(keymap, probe_pages()));
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));
    ui.app.on_disconnect();

    assert_eq!(ui.bottom().trim(), STOPPED);
    assert_eq!(ui.keys("r"), [Effect::RestartEngine]);
    ui.app.on_message(same_version());
    ui.keys("r");
    assert!(ui.shows("last=Some(Open)"));
}

#[test]
fn a_note_about_the_engine_goes_once_it_is_there() {
    let mut ui = Ui::real();
    ui.app.on_disconnect();
    ui.keys("r");
    ui.command(":sync");
    assert_eq!(ui.bottom().trim(), "The engine isn't ready yet.");

    ui.app.on_message(same_version());
    assert_eq!(ui.bottom(), "");
}

#[test]
fn a_kept_engine_of_a_demo_asks_about_a_shell() {
    let mut ui = Ui::fresh_demo();
    ui.app.on_message(welcome(PROTOCOL + 1, "0.0.9", 1));
    ui.keys("n");

    assert_eq!(ui.keys("r"), []);
    assert!(ui.shows("1 session is running and will end."));
}
