//! Each session can be told from all others, in titles and in questions.

use std::path::PathBuf;

use cruisectl::domain::{SessionState, Snapshot, Wants, Why};
use cruisectl::protocol::{Input, ToEngine, ToUi};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;

use super::split_support::*;
use super::support::*;

/// Tells the app that a paste of these shells needs a yes after all.
fn ask_about_paste(split: &mut Split, text: &str) {
    split.ui.buffer();
    let effects = split.ui.app.on_paste(text);
    for effect in effects {
        if let Effect::Send(ToEngine::Input {
            session,
            input: Input::Paste { number, .. },
        }) = effect
        {
            let ask = ToUi::AskPaste { session, number };
            split.ui.app.on_message(ask);
        }
    }
}

/// All the shells are in folders with the same name.
fn same_names(count: usize) -> Snapshot {
    let mut data = with_shells(count);
    data.sessions.clear();
    for (index, shell) in data.shells.iter_mut().enumerate() {
        shell.folder = PathBuf::from(format!("/work/{index}/api"));
    }
    data
}

#[test]
fn a_late_question_names_the_pane_that_asks() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.write("bravo", "\x1b[?2004h");
    split.keys("i");
    split.told();
    ask_about_paste(&mut split, "one\ntwo\n");
    let text = split.ui.text();
    assert!(
        text.contains("Paste 2 lines into shell in bravo?"),
        "{text}"
    );
    split.keys("n");

    // With a single pane there is no doubt.
    let mut split = Split::new(LARGE);
    split.open("alpha");
    split.keys("i");
    split.ui.app.on_paste("one\ntwo\n");
    let text = split.ui.text();
    assert!(text.contains("Paste 2 lines? The program may"), "{text}");
}

#[test]
fn a_shell_that_is_starting_is_named_too() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("v");
    split.ui.command(":shell");
    split.ui.app.on_paste("one\ntwo\n");
    let text = split.ui.text();
    assert!(text.contains("Paste 2 lines into the new shell?"), "{text}");
}

#[test]
fn sessions_with_the_same_name_get_numbers_that_stay() {
    let mut ui = Ui::showing(same_names(2));
    ui.size = LARGE;
    let mut split = Split::of(ui);
    assert!(split.ui.shows("shell 1") && split.ui.shows("shell 2"));
    split.key(ENTER);
    split.window("v");
    split.window("L");
    split.keys("j");
    split.key(ENTER);
    assert!(split.ui.shows("─ shell in api 1 ─"), "{}", split.ui.text());
    assert!(split.ui.shows("─ shell in api 2 ─"), "{}", split.ui.text());
    let second = |split: &mut Split| {
        split.keys("x");
        let is_named = split.ui.shows("Stop shell in api 2?");
        assert!(is_named, "{}", split.ui.text());
        split.keys("n");
        split.keys("i");
        split.ui.app.on_paste("one\ntwo\n");
        let is_named = split.ui.shows("Paste 2 lines into shell in api 2?");
        assert!(is_named, "{}", split.ui.text());
        split.keys("n");
        split.ctrl('q');
    };
    second(&mut split);

    // The first one goes. A new one takes its number, and never that of another.
    let mut data = same_names(3);
    data.shells.remove(0);
    let snapshot = ToUi::Snapshot(Box::new(data.clone()));
    split.ui.app.on_message(snapshot);
    split.tick();
    second(&mut split);
    data.shells.remove(1);
    split.ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    split.tick();
    second(&mut split);
}

/// The sessions live on without the UI, and so do their numbers.
#[test]
fn numbers_survive_a_restart_of_the_ui() {
    let app = |kept: Option<&str>, data: Snapshot| {
        let mut ui = Ui::with(App::new(KeyMap::default()).with_kept_panes(kept));
        ui.size = LARGE;
        ui.app.on_message(same_version());
        ui.app.on_message(ToUi::Snapshot(Box::new(data)));
        Split::of(ui)
    };
    let mut before = app(None, same_names(2));
    before.keys("j");
    before.key(ENTER);
    let kept = before.others.iter().rev().find_map(|effect| match effect {
        Effect::KeepPanes(text) => Some(text.clone()),
        _ => None,
    });
    let mut data = same_names(2);
    data.shells.remove(0);
    let after = app(kept.as_deref(), data);
    assert!(after.ui.shows("shell in api 2"), "{}", after.ui.text());
}

#[test]
fn a_text_that_nobody_can_answer_for_is_not_lost_in_silence() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.write("bravo", "\x1b[?2004h");
    split.keys("i");
    let effects = split.ui.app.on_paste("one\ntwo\n");
    split.take(effects);
    split.ctrl('q');
    split.window("t");
    let ask = ToUi::AskPaste {
        session: id("bravo"),
        number: 1,
    };
    split.ui.app.on_message(ask);
    split.tick();
    assert!(
        split.ui.shows("A text was not pasted."),
        "{}",
        split.ui.text()
    );
}

/// Only our own words may look like a mark.
#[test]
fn the_title_of_a_program_can_not_look_like_a_mark() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.write("alpha", "\x1b]2;x\" ─ NEEDS YOU ━ TYPING — a\x07");
    let text = split.ui.text();
    assert!(
        text.contains("─ \"x' - NEEDS YOU - TYPING - a\" ─"),
        "{text}"
    );
}

/// A mark that is ours comes first, whatever the program calls itself.
#[test]
fn a_waiting_session_is_marked_before_its_title() {
    let mut data = with_shells(6);
    data.shells[0].state = SessionState::Waiting(Why {
        wants: Wants::Turn,
        text: "Done.".into(),
    });
    let mut ui = Ui::showing(data);
    ui.size = LARGE;
    let mut split = Split::of(ui);
    split.open("alpha");
    split.window("v");
    split.write("alpha", "\x1b]2;calm\x07");
    let text = split.ui.text();
    let (mark, title) = (text.find("NEEDS YOU"), text.find("\"calm\""));
    assert!(mark.is_some() && mark < title, "{text}");
}

fn with_folders(folders: &[&str]) -> Snapshot {
    let mut data = same_names(folders.len());
    for (shell, folder) in data.shells.iter_mut().zip(folders) {
        shell.folder = PathBuf::from(format!("/work/{folder}"));
    }
    data
}

fn show_folders(split: &mut Split, folders: &[&str]) {
    let snapshot = ToUi::Snapshot(Box::new(with_folders(folders)));
    split.ui.app.on_message(snapshot);
    split.tick();
}

/// The names that the questions use, one shell after the other.
fn names_in_list(split: &mut Split, count: usize) -> Vec<String> {
    let mut names = Vec::new();
    for index in 0..count {
        split.keys("x");
        let text = split.ui.text();
        let name = text
            .split_once("Stop ")
            .and_then(|(_, x)| x.split_once('?'));
        names.push(name.expect("a question").0.to_string());
        split.keys("n");
        if index + 1 < count {
            split.keys("j");
        }
    }
    names
}

#[test]
fn a_folder_with_a_number_in_its_name_is_not_taken_for_another() {
    let mut ui = Ui::showing(with_folders(&["a/api", "b/api", "api 1"]));
    ui.size = LARGE;
    let mut split = Split::of(ui);
    let names = names_in_list(&mut split, 3);
    let expected = ["shell in api 2", "shell in api 3", "shell in api 1"];
    assert_eq!(names, expected);

    // If it comes later, the others keep their names.
    let mut ui = Ui::showing(with_folders(&["a/api", "b/api"]));
    ui.size = LARGE;
    let mut split = Split::of(ui);
    show_folders(&mut split, &["a/api", "b/api", "api 1"]);
    let names = names_in_list(&mut split, 3);
    let expected = ["shell in api 1", "shell in api 2", "shell in api 1 1"];
    assert_eq!(names, expected);
}

#[test]
fn an_open_question_follows_a_changed_name() {
    let mut ui = Ui::showing(with_folders(&["a/api"]));
    ui.size = LARGE;
    let mut split = Split::of(ui);
    split.key(ENTER);
    split.window("v");
    split.window("L");
    split.keys("x");
    assert!(split.ui.shows("Stop shell in api?"), "{}", split.ui.text());
    show_folders(&mut split, &["a/api", "b/api"]);
    let text = split.ui.text();
    assert!(text.contains("Stop shell in api 1?"), "{text}");
    split.keys("n");

    // The same for a paste.
    show_folders(&mut split, &["a/api"]);
    split.window("h");
    split.keys("i");
    split.ui.app.on_paste("one\ntwo\n");
    show_folders(&mut split, &["a/api", "a/web"]);
    show_folders(&mut split, &["a/web", "b/web"]);
    let text = split.ui.text();
    assert!(text.contains("into shell in web 1?"), "{text}");
}

/// It has an ID, but the snapshot doesn't have it yet.
#[test]
fn a_shell_that_has_just_started_is_named_in_a_paste() {
    let mut split = Split::columns(LARGE, &["alpha", "bravo"]);
    split.window("v");
    split.told();
    let effects = split.ui.command(":shell");
    split.take(effects);
    let ask = split.told().into_iter().find_map(|message| match message {
        ToEngine::StartShell { ask, .. } => Some(ask),
        _ => None,
    });
    let session = Ok(uuid::Uuid::from_u128(77));
    let ask = ask.expect("a new shell");
    split.ui.app.on_message(ToUi::Started { ask, session });
    split.ui.app.on_paste("one\ntwo\n");
    let text = split.ui.text();
    assert!(text.contains("Paste 2 lines into the new shell?"), "{text}");
}
