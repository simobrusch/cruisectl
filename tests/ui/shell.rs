//! Moving between screens, keys and help.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use cruisectl::domain::work::{Hold, Phase};
use cruisectl::domain::{SessionState, Shell};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;

use super::lists::receive;
use super::support::*;

#[test]
fn every_screen_opens_with_its_command() {
    let mut ui = Ui::demo();
    for (command, text) in [
        (":board", "In Review 3"),
        (":backlog", "Refund webhook event"),
        (":pipelines", "Nightly e2e"),
        (":agents", "Running  2"),
        (":log", "Nothing here yet."),
        (":work", "Needs you"),
    ] {
        assert_eq!(ui.command(command), []);
        assert!(ui.shows(text), "{command}: {}", ui.text());
    }
}

#[test]
fn numbers_do_not_change_the_screen() {
    let mut ui = Ui::probes();

    ui.keys("2");

    assert!(ui.shows("last=None"), "{}", ui.text());
    assert!(ui.shows("Start an agent"));
}

#[test]
fn the_available_actions_change_with_the_screen() {
    let mut ui = Ui::probes();
    let hints = |ui: &Ui| ui.lines().swap_remove(2);

    assert!(hints(&ui).contains("s Start an agent"), "{}", hints(&ui));
    ui.command(":board");

    assert!(!hints(&ui).contains("Start an agent"));
    assert!(hints(&ui).contains("L Card right"));
    assert!(hints(&ui).contains("? All keys"));
}

#[test]
fn the_available_actions_show_your_own_keys() {
    let own = BTreeMap::from([("start_agent".to_string(), vec!["space".to_string()])]);
    let keymap = KeyMap::with(&own).expect("valid keys");
    let mut ui = Ui::with(App::with_screens(keymap, probe_pages()));
    ui.app
        .on_message(cruisectl::protocol::ToUi::Snapshot(Box::new(snapshot())));

    assert!(ui.shows("Space Start an agent"), "{}", ui.text());
}

#[test]
fn a_sequence_waits_for_its_second_key() {
    let mut ui = Ui::probes();

    ui.keys("g");
    assert!(ui.bottom().ends_with(" g"), "{}", ui.bottom());
    assert!(ui.shows("last=None"));
    ui.keys("g");

    assert!(ui.shows("last=Some(Top)"));
    assert_eq!(ui.bottom(), "");
}

#[test]
fn a_wrong_second_key_forgets_the_first() {
    for wrong in [KeyCode::Char('x'), ESC, KeyCode::F(5)] {
        let mut ui = Ui::probes();
        ui.keys("g");
        ui.key(wrong);
        ui.keys("g");
        assert!(ui.shows("last=None"), "{wrong:?}");
    }
}

#[test]
fn released_keys_do_nothing() {
    let mut ui = Ui::probes();
    let release =
        |c| KeyEvent::new_with_kind(KeyCode::Char(c), KeyModifiers::NONE, KeyEventKind::Release);

    ui.app.on_key(release('j'), now());
    ui.keys(":");
    ui.app.on_key(release(':'), now());

    assert!(ui.bottom().trim().starts_with(':'));
    assert!(!ui.shows("::"), "{}", ui.bottom());
    assert!(ui.shows("cursor=0"));
}

#[test]
fn quitting_leaves_the_engine_running() {
    assert_eq!(Ui::demo().command(":q"), [Effect::Quit]);
    assert_eq!(Ui::fresh().command(":quit"), [Effect::Quit]);
}

#[test]
fn sync_asks_the_engine() {
    assert_eq!(Ui::demo().command(":sync"), [Effect::Send(ToEngine::Sync)]);
}

#[test]
fn shutdown_asks_first_when_agents_are_working() {
    let mut ui = Ui::real();

    assert_eq!(ui.command(":shutdown"), []);
    assert!(
        ui.shows("2 sessions are running and will end: claude (PAY-151),"),
        "{}",
        ui.text()
    );
    assert!(ui.shows("copilot (PAY-148)."), "{}", ui.text());
    assert_eq!(ui.keys("n"), []);
    assert!(!ui.shows("will end"));

    ui.command(":shutdown");
    assert_eq!(ui.keys("y"), [Effect::Send(ToEngine::Shutdown)]);
}

#[test]
fn shutdown_of_a_demo_does_not_ask_because_of_its_made_up_agents() {
    assert_eq!(
        Ui::demo().command(":shutdown"),
        [Effect::Send(ToEngine::Shutdown)]
    );

    // A shell is real, though.
    let mut with_shell = snapshot();
    with_shell.shells.push(Shell {
        id: uuid::Uuid::from_u128(1),
        folder: "/home/alex/pay".into(),
        state: SessionState::Running { quiet_since: None },
        since: now(),
        notes: Vec::new(),
    });
    let mut ui = Ui::demo();
    ui.app.on_message(ToUi::Snapshot(Box::new(with_shell)));
    assert_eq!(ui.command(":shutdown"), []);
    let expected = "1 session is running and will end: shell in pay.";
    assert!(ui.shows(expected), "{}", ui.text());

    // Before the first data, the engine only says how many.
    for (shells, asks) in [(0, false), (1, true)] {
        let mut ui = Ui::fresh_demo();
        let version = env!("CARGO_PKG_VERSION");
        ui.app
            .on_message(welcome(cruisectl::protocol::PROTOCOL, version, shells));
        assert_eq!(ui.command(":shutdown").is_empty(), asks);
    }
}

#[test]
fn shutdown_without_agents_does_not_ask() {
    let mut ui = Ui::showing(quiet_snapshot());

    assert_eq!(ui.command(":shutdown"), [Effect::Send(ToEngine::Shutdown)]);
}

/// They go on by themselves after the next start, which has to be known before.
#[test]
fn shutdown_names_the_stories_that_agents_go_on_with_later() {
    let mut ui = Ui::showing(with_works(quiet_snapshot()));

    assert_eq!(ui.command(":shutdown"), []);
    let expected = "Agents work on PAY-151, PAY-155. They stop now";
    assert!(ui.shows(expected), "{}", ui.text());
    assert!(ui.shows("after the next start."), "{}", ui.text());
    assert!(!ui.shows("will end"), "{}", ui.text());
    assert_eq!(ui.keys("y"), [Effect::Send(ToEngine::Shutdown)]);

    // With sessions, which don't go on.
    let mut ui = Ui::showing(with_works(real_snapshot()));
    ui.command(":shutdown");
    assert!(ui.shows("2 sessions are running and will end"));
    assert!(ui.shows("Agents work on PAY-151, PAY-155."));
}

/// They begin by themselves too.
#[test]
fn shutdown_names_the_stories_that_wait_to_begin() {
    let paused = Some(Hold::Paused);
    let works = [
        ("PAY-151", Phase::Checking, None),
        ("PAY-157", Phase::Queued, None),
        ("PAY-158", Phase::Queued, paused),
    ];
    let mut ui = Ui::showing(showing_works(quiet_snapshot(), &works));
    assert_eq!(ui.command(":shutdown"), []);
    assert!(ui.shows("Agents work on PAY-151."), "{}", ui.text());
    assert!(ui.shows("PAY-157 waits to begin"), "{}", ui.text());
    assert!(!ui.shows("PAY-158 wait"), "{}", ui.text());

    let mut ui = Ui::showing(showing_works(quiet_snapshot(), &works[1..]));
    assert_eq!(ui.command(":shutdown"), []);
    assert!(ui.shows("PAY-157 waits to begin"), "{}", ui.text());
    assert!(!ui.shows("Agents work on"), "{}", ui.text());

    // After a failure of the disk it tries again.
    let mut snapshot = showing_works(quiet_snapshot(), &works[..1]);
    for work in snapshot.works.iter_mut().flatten() {
        work.trouble = Some("The disk is full.".into());
    }
    let mut ui = Ui::showing(snapshot);
    assert_eq!(ui.command(":shutdown"), []);
    assert!(ui.shows("Agents work on PAY-151."), "{}", ui.text());

    let mut ui = Ui::showing(showing_works(quiet_snapshot(), &works[2..]));
    assert_eq!(ui.command(":shutdown"), [Effect::Send(ToEngine::Shutdown)]);
}

#[test]
fn shutdown_before_the_first_data_goes_by_the_welcome() {
    let mut ui = Ui::fresh();
    let version = env!("CARGO_PKG_VERSION");
    ui.app
        .on_message(welcome(cruisectl::protocol::PROTOCOL, version, 1));

    assert_eq!(ui.command(":shutdown"), []);
    assert!(
        ui.shows("1 session is running and will end."),
        "{}",
        ui.text()
    );
}

#[test]
fn a_screen_can_leave_a_notice() {
    let mut ui = Ui::probes();

    ui.keys("o");
    assert!(ui.bottom().contains("Nothing to open."), "{}", ui.bottom());
    ui.keys("j");
    assert_eq!(ui.bottom(), "");
}

#[test]
fn ctrl_c_says_how_to_quit() {
    let hint = "Type :q to quit.";
    let mut ui = Ui::probes();
    assert_eq!(ui.ctrl('c'), []);
    assert_eq!(ui.bottom().trim(), hint);
    assert!(ui.shows("last=None"));

    ui.app.on_disconnect();
    ui.ctrl('c');
    assert_eq!(ui.bottom().trim(), hint);

    // It neither answers a question nor leaves the prompt.
    let mut ui = Ui::real();
    ui.command(":shutdown");
    ui.ctrl('c');
    assert!(ui.shows("Stop the engine?"));
    assert_eq!(ui.bottom().trim(), hint);
    ui.keys("n:bo");
    ui.ctrl('c');
    assert!(ui.bottom().contains(":bo"));
    assert!(ui.bottom().contains(hint), "{}", ui.bottom());
    ui.keys("a");
    assert!(!ui.bottom().contains(hint));
    ui.key(ESC);
    assert_eq!(ui.bottom(), "");
}

#[test]
fn ctrl_c_can_have_a_binding_of_its_own() {
    let own = BTreeMap::from([("open".to_string(), vec!["ctrl+c".to_string()])]);
    let keymap = KeyMap::with(&own).expect("valid keys");
    let mut ui = Ui::with(App::with_screens(keymap, probe_pages()));
    ui.app
        .on_message(cruisectl::protocol::ToUi::Snapshot(Box::new(
            real_snapshot(),
        )));
    ui.ctrl('c');

    assert!(ui.shows("last=Some(Open)"), "{}", ui.text());

    // Nothing is bound where text is typed or a question is asked.
    ui.keys(":");
    ui.ctrl('c');
    assert!(ui.bottom().contains("Type :q to quit."));
    ui.key(ESC);
    ui.command(":shutdown");
    ui.ctrl('c');
    assert!(ui.bottom().contains("Type :q to quit."));
}

#[test]
fn ctrl_c_can_end_a_sequence() {
    let own = BTreeMap::from([("open".to_string(), vec!["z ctrl+c".to_string()])]);
    let keymap = KeyMap::with(&own).expect("valid keys");
    let mut ui = Ui::with(App::with_screens(keymap, probe_pages()));
    ui.app
        .on_message(cruisectl::protocol::ToUi::Snapshot(Box::new(snapshot())));
    ui.keys("z");
    ui.ctrl('c');

    assert!(ui.shows("last=Some(Open)"), "{}", ui.text());
    assert_eq!(ui.bottom(), "");
}

#[test]
fn q_says_how_to_quit() {
    let mut ui = Ui::demo();
    for screen in [":work", ":board", ":agents"] {
        ui.command(screen);
        assert_eq!(ui.keys("q"), []);
        assert_eq!(ui.bottom(), " Type :q to quit.", "{screen}");
        ui.keys("j");
        assert_ne!(ui.bottom(), " Type :q to quit.");
    }
    ui.keys("?q");
    assert_eq!(ui.bottom(), " Type :q to quit.");
    ui.size = (60, 10);
    ui.buffer();
    ui.keys("q");
    assert!(ui.shows("Type :q to quit."), "{}", ui.text());

    let own = BTreeMap::from([("open".to_string(), vec!["q".to_string()])]);
    let keymap = KeyMap::with(&own).expect("valid keys");
    let mut ui = Ui::with(App::with_screens(keymap, probe_pages()));
    receive(&mut ui, snapshot());
    ui.keys("q");
    assert!(ui.shows("last=Some(Open)"), "{}", ui.text());
    assert_eq!(ui.bottom(), "");
}

#[test]
fn the_ways_to_quit_other_editors_work_too() {
    for command in [":q!", ":qa", ":wq", ":x", ":exit"] {
        assert_eq!(Ui::demo().command(command), [Effect::Quit], "{command}");
    }
}

#[test]
fn keys_for_whole_pages_and_ends_work() {
    use crossterm::event::KeyCode::{End, Home, PageDown, PageUp};

    let mut ui = Ui::demo();
    ui.keys("?");
    let top = ui.text();
    ui.key(PageDown);
    let below = ui.text();
    assert_ne!(below, top);
    ui.key(PageUp);
    assert_eq!(ui.text(), top);
    ui.key(End);
    let end = ui.text();
    assert_ne!(end, below);
    ui.key(Home);
    assert_eq!(ui.text(), top);
}
