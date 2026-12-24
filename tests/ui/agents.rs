//! The list of what runs in terminals.

use std::path::PathBuf;

use cruisectl::domain::*;
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;
use uuid::Uuid;

use super::detail_support::*;
use super::support::*;

fn agents(snapshot: Snapshot, size: (u16, u16)) -> Ui {
    let mut ui = Ui::showing(snapshot);
    ui.size = size;
    ui.command(":agents");
    ui
}

fn shell(id: u128, folder: &str, state: SessionState) -> Shell {
    Shell {
        id: Uuid::from_u128(id),
        folder: PathBuf::from(folder),
        state,
        since: now(),
        notes: Vec::new(),
    }
}

const QUIET: SessionState = SessionState::Running { quiet_since: None };

#[test]
fn everything_that_runs_is_listed_with_its_state_and_age() {
    let s = with(|s| {
        session_in(s, 151).state = SessionState::Waiting(Why::asks("Which one?"));
        s.shells.push(shell(1, "/work/shop/api", QUIET));
        s.shells.push(shell(2, "/work/old", SessionState::Finished));
    });
    let ui = agents(s, (100, 30));
    let text = ui.text();
    let line = |part: &str| {
        let found = text.lines().find(|line| line.contains(part));
        found
            .unwrap_or_else(|| panic!("no {part} in\n{text}"))
            .to_string()
    };

    assert!(line("PAY-151").contains("claude"), "{text}");
    assert!(line("PAY-151").contains("asks you"), "{text}");
    assert!(line("PAY-151").ends_with("12m"), "{text}");
    assert!(line("/work/shop/api").contains("shell"), "{text}");
    assert!(line("/work/shop/api").contains("running"), "{text}");
    let place = |part: &str| text.find(part).unwrap_or_else(|| panic!("no {part}"));
    assert!(place("Needs you") < place("PAY-151"));
    assert!(place("PAY-151") < place("Running"));
    assert!(place("Ended") < place("/work/old"));
    // What the one under the cursor wants.
    assert!(text.contains("Which one?"), "{text}");
}

#[test]
fn a_note_of_the_engine_is_shown() {
    let note = "Too many files to watch, so \"stalled\" can be wrong.";
    let s = with(|s| {
        s.sessions.clear();
        let mut shell = shell(1, "/work/api", QUIET);
        shell.notes.push(note.into());
        s.shells.push(shell);
    });
    assert!(agents(s, (80, 24)).shows(note));
}

#[test]
fn the_choice_stays_with_its_session() {
    let mut ui = agents(snapshot(), (80, 24));
    ui.keys("j");
    let chosen = |ui: &mut Ui| {
        let effects = ui.keys("x");
        assert_eq!(effects, [], "it asks first");
        let text = ui.text();
        ui.key(ESC);
        let line = text.lines().find(|line| line.contains("Stop "));
        line.map(str::to_string)
    };
    let before = chosen(&mut ui);
    assert!(before.is_some(), "{}", ui.text());
    show(&mut ui, with(|s| s.sessions.reverse()));
    assert_eq!(chosen(&mut ui), before);
}

#[test]
fn stopping_asks_first_and_names_what_ends() {
    let s = with(|s| {
        s.sessions.clear();
        s.shells.push(shell(1, "/work/api", QUIET));
    });
    let mut ui = agents(s, (80, 24));
    assert_eq!(ui.keys("x"), []);
    assert!(ui.shows("Stop shell in api?"), "{}", ui.text());

    let stop = ToEngine::StopSession {
        session: Uuid::from_u128(1),
    };
    assert_eq!(ui.keys("y"), [Effect::Send(stop)]);
}

#[test]
fn what_has_ended_cannot_be_stopped() {
    let s = with(|s| {
        s.sessions.clear();
        s.shells.push(shell(1, "/work/api", SessionState::Finished));
    });
    let mut ui = agents(s, (80, 24));
    assert!(!hints(&ui).contains("Stop"), "{}", hints(&ui));
    ui.keys("x");
    assert!(ui.shows("This has ended already."), "{}", ui.text());
}

#[test]
fn the_story_of_a_session_opens_with_a_key_of_its_own() {
    let mut ui = agents(snapshot(), (80, 24));
    ui.keys("gs");
    assert!(ui.shows("1 Overview"), "{}", ui.text());
    assert!(ui.shows("PAY-151  Add rate limit"));
    ui.key(ESC);
    assert!(ui.shows("Needs you"), "{}", ui.text());
}

#[test]
fn a_session_without_its_story_opens_the_pull_request() {
    let s = with(|s| {
        s.stories.clear();
        s.sessions.retain(|session| session.story.0 == "PAY-142");
    });
    let mut ui = agents(s, (80, 24));
    assert!(ui.shows("PAY-142"), "{}", ui.text());
    ui.keys("gs");

    assert!(ui.shows("#88  Retry failed webhooks"), "{}", ui.text());
}

#[test]
fn the_filter_leaves_matching_sessions() {
    let mut ui = agents(snapshot(), (160, 45));
    ui.keys("/copil");
    ui.key(ENTER);
    assert!(ui.shows("PAY-148") && !ui.shows("PAY-151"), "{}", ui.text());
    assert!(ui.shows("Filter: copil"));

    ui.keys("/nobody");
    assert!(ui.shows("Nothing matches \"nobody\"."), "{}", ui.text());
    ui.key(ESC);
    assert!(ui.shows("PAY-151"));
}

#[test]
fn without_sessions_it_says_how_to_open_a_shell() {
    let mut ui = agents(quiet_snapshot(), (80, 24));
    assert!(ui.shows("Type :shell to open a shell."), "{}", ui.text());
    let before = body(&ui);
    ui.keys("jG");
    ui.key(ENTER);

    assert_eq!(body(&ui), before);
}

/// The user is on the right screen already.
#[test]
fn an_empty_list_says_that_there_is_nothing_to_stop() {
    let mut ui = agents(quiet_snapshot(), (80, 24));
    ui.keys("x");
    assert_eq!(ui.bottom(), " There is nothing to stop.");
    ui.keys("gs");
    assert_eq!(ui.bottom(), " There is no story to open.");
}

#[test]
fn a_name_of_the_outside_cannot_reach_the_terminal() {
    let s = with(|s| {
        s.sessions.clear();
        s.shells.push(shell(1, "/work/\u{1b}[31mred", QUIET));
    });
    let ui = agents(s, (80, 24));
    assert!(ui.shows("/work/") && !ui.shows("\u{1b}"), "{}", ui.text());
}

fn account(site: &str, email: &str) -> JiraAccount {
    JiraAccount {
        site: site.into(),
        email: email.into(),
        board: 7,
    }
}

/// Both sites have a story with this key.
#[test]
fn a_session_of_another_site_is_listed_with_it_and_belongs_to_no_story() {
    let s = with(|s| {
        s.account = Some(account("shop.example", "alex@shop.example"));
        s.sessions.retain(|x| x.story.0 == "PAY-151");
        s.sessions[0].account = Some(account("other.example", "alex@shop.example"));
    });

    let mut ui = agents(s.clone(), (100, 30));
    assert!(ui.shows("PAY-151 at other.example"), "{}", ui.text());
    assert!(!ui.shows("Add rate limit"), "{}", ui.text());
    ui.keys("gs");
    assert!(!ui.shows("1 Overview"), "{}", ui.text());

    let text = "No agent has worked on this story yet.";
    assert!(tab(s.clone(), story(151), "3").shows(text));
    let mut ui = Ui::showing(s);
    ui.size = (160, 50);
    ui.command(":board");
    assert!(
        ui.shows("PAY-151") && !ui.shows("claude works"),
        "{}",
        ui.text()
    );
}

#[test]
fn a_session_of_another_login_says_whose_it_is_and_belongs_to_its_story() {
    let s = with(|s| {
        s.account = Some(account("shop.example", "alex@shop.example"));
        s.sessions.retain(|x| x.story.0 == "PAY-151");
        s.sessions[0].account = Some(account("Shop.Example", "sam@shop.example"));
    });

    let mut ui = agents(s, (100, 30));

    assert!(
        ui.shows("PAY-151 as sam@shop.example  Add rate"),
        "{}",
        ui.text()
    );
    ui.keys("gs");
    assert!(ui.shows("1 Overview"), "{}", ui.text());
}
