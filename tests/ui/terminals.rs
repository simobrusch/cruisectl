//! Opening, reading in and leaving terminals.

use std::path::PathBuf;

use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::{App, Effect};
use cruisectl::ui::keymap::KeyMap;
use uuid::Uuid;

use super::support::*;
use super::terminal_support::*;

const SMALL: (u16, u16) = (80, 24);

fn with_folders(folders: &[&str]) -> Ui {
    let folders = folders.iter().map(PathBuf::from).collect();
    let app = App::new(KeyMap::default()).with_folders(folders, "/home/alex".into());
    let mut ui = Ui::with(app);
    ui.app.on_message(same_version());
    ui.app
        .on_message(ToUi::Snapshot(Box::new(quiet_snapshot())));
    ui
}

fn start(ask: u64, folder: &str) -> Effect {
    Effect::Send(ToEngine::StartShell {
        ask,
        folder: folder.into(),
        size: room(SMALL),
    })
}

fn close() -> Effect {
    Effect::Send(ToEngine::Close { session: ID })
}

#[test]
fn a_shell_starts_in_the_only_repo_or_at_home() {
    let mut ui = with_folders(&["/work/api"]);
    assert_eq!(ui.command(":shell"), [start(1, "/work/api")]);
    let mut ui = with_folders(&[]);
    assert_eq!(ui.keys("S"), [start(1, "/home/alex")]);
    assert!(ui.shows("TYPING"), "{}", ui.text());
}

#[test]
fn with_several_repos_the_user_chooses() {
    let mut ui = with_folders(&["/work/api", "/work/web"]);
    assert_eq!(ui.keys("S"), []);
    assert!(ui.shows("/work/api") && ui.shows("Your home folder"));
    ui.keys("jj");
    assert_eq!(ui.key(ENTER), [start(1, "/work/web")]);

    let mut ui = with_folders(&["/work/api", "/work/web"]);
    ui.keys("S");
    assert_eq!(ui.click("/work/web"), [start(1, "/work/web")]);
}

#[test]
fn what_is_typed_while_a_shell_starts_reaches_it() {
    let mut ui = with_folders(&["/work/api"]);
    ui.keys("S");
    assert_eq!(ui.keys("ls"), []);
    ui.app.on_message(ToUi::Started {
        ask: 1,
        session: Ok(ID),
    });

    let told = ui.app.on_tick(now());
    assert!(matches!(told[0], Effect::Send(ToEngine::Open { .. })));
    assert!(typed(&told[1..]).starts_with("ls"), "{told:?}");
}

#[test]
fn a_shell_that_cannot_start_says_why() {
    let mut ui = with_folders(&["/work/api"]);
    ui.keys("S");
    ui.app.on_message(ToUi::Started {
        ask: 1,
        session: Err("There is no such folder.".into()),
    });
    assert!(ui.shows("There is no such folder."), "{}", ui.text());
    assert_eq!(ui.keys("u"), [], "it was meant for the shell");
}

#[test]
fn leaving_a_terminal_closes_only_its_view() {
    let mut open = Running::open("$ ", SMALL);
    open.ui.key(ESC);
    assert!(open.ui.shows("Running"), "{}", open.ui.text());
    assert_eq!(open.ui.app.on_tick(now()), [close()]);

    let mut open = Running::open("$ ", SMALL);
    open.ui.command(":board");
    assert_eq!(open.ui.app.on_tick(now()), [close()]);
}

#[test]
fn a_program_is_open_for_navigation_first() {
    let mut open = Running::open("Allow this? (y/n)", SMALL);
    assert!(open.ui.shows("NAVIGATION") && open.ui.shows("Allow this?"));
    assert_eq!(
        open.ui.keys("y"),
        [Effect::Copy("Allow this? (y/n)".into())]
    );
    open.ui.key(ENTER);
    assert!(open.ui.shows("TYPING"));
}

#[test]
fn older_lines_can_be_read_searched_and_copied() {
    let mut open = Running::open("", SMALL);
    let lines: String = (1..=600).map(|n| format!("row {n} end\n")).collect();
    open.write(&lines);

    open.ui.keys("gg");
    open.load();
    assert!(open.ui.shows("row 1 end"), "{}", open.ui.text());
    assert!(open.ui.shows("lines below"));

    open.ui.keys("G/row 30");
    open.load();
    open.ui.key(ENTER);
    assert!(open.ui.shows("row 309 end"), "{}", open.ui.text());
    open.ui.keys("NNVk");
    let copied = "row 306 end\nrow 307 end".to_string();
    assert_eq!(open.ui.keys("y"), [Effect::Copy(copied)]);
    assert!(open.ui.shows("Copied 2 lines."), "{}", open.ui.text());

    // What the program writes doesn't move the text, until the user wants that.
    open.write("newest");
    assert!(!open.ui.shows("newest"));
    open.ui.keys("i");
    assert!(open.ui.shows("newest"), "{}", open.ui.text());
}

#[test]
fn an_agent_without_a_terminal_shows_what_it_did() {
    let mut ui = Ui::showing(snapshot());
    ui.command(":agents");
    ui.key(ENTER);
    ui.buffer();
    let told = ui.app.on_tick(now());
    let Effect::Send(ToEngine::Open { session, .. }) = told[0] else {
        panic!("{told:?}")
    };
    let why = "This session is not there any more.";
    ui.app.on_message(ToUi::Refused {
        session,
        why: why.into(),
    });
    assert!(ui.shows(why), "{}", ui.text());
    assert!(ui.shows("Recorded output."), "{}", ui.text());
}

#[test]
fn a_terminal_that_ended_with_the_engine_is_left() {
    let mut open = Running::open("$ ", SMALL);
    open.say(ToUi::Snapshot(Box::new(with_shell())));
    open.ui.app.on_disconnect();
    open.say(same_version());
    let told = open.ui.app.on_tick(now());
    assert!(matches!(told[..], [Effect::Send(ToEngine::Open { .. })]));

    open.say(ToUi::Snapshot(Box::new(snapshot())));
    assert!(open.ui.shows("ended with the engine"), "{}", open.ui.text());
    assert!(!open.ui.shows("NAVIGATION"));
}

#[test]
fn a_reset_and_a_stop_are_sent() {
    let mut open = Running::open("$ ", SMALL);
    let reset = ToEngine::ResetTerminal { session: ID };
    assert_eq!(open.ui.keys("R"), [Effect::Send(reset)]);
    assert_eq!(open.ui.keys("x"), []);
    let stop = ToEngine::StopSession { session: ID };
    assert_eq!(open.ui.keys("y"), [Effect::Send(stop)]);
}

/// In a terminal, `u` is easily pressed for something else.
#[test]
fn nothing_in_jira_is_undone_from_a_terminal() {
    let mut open = Running::open("$ ", SMALL);
    assert_eq!(open.ui.keys("u"), []);
    assert!(open.ui.shows("Go back to the list first"));
}

#[test]
fn the_story_of_an_agent_opens_from_its_terminal() {
    let mut ui = Ui::showing(snapshot());
    ui.command(":agents");
    ui.key(ENTER);
    ui.keys("gs");
    assert!(ui.shows("1 Overview"), "{}", ui.text());
}

/// It may be gone before the next snapshot after it was opened.
#[test]
fn a_session_that_is_gone_leaves_at_once() {
    let mut split = super::split_support::Split::new((80, 24));
    split.open("alpha");
    let mut data = super::split_support::with_shells(6);
    data.shells.remove(0);
    let snapshot = ToUi::Snapshot(Box::new(data));
    split.ui.app.on_message(snapshot);
    let text = split.ui.text();
    assert!(
        text.contains("This terminal ended with the engine."),
        "{text}"
    );
}

#[test]
fn messages_about_other_sessions_change_nothing() {
    let mut open = Running::open("$ here", SMALL);
    let before = open.ui.text();
    let session = Uuid::from_u128(9);
    open.say(ToUi::SessionEnded { session });
    open.say(ToUi::AskPaste { session, number: 1 });
    assert_eq!(open.ui.text(), before);
}
