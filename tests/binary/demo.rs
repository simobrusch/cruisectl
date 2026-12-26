//! The demo, from the first start to the last key.

use std::thread::sleep;
use std::time::Duration;

use cruisectl::domain::{Action, StatusId, StoryKey};
use cruisectl::paths::Profile;
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;
use cruisectl::ui::inbox::channel;
use cruisectl::ui::link::Link;
use rustix::process::Signal;

use super::home::{Home, until};
use super::ui::Ui;

const WIDE: (u16, u16) = (160, 45);

fn demo(home: &Home) -> Ui {
    let ui = home.open(&["--demo"]);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui
}

/// The demo with the board open, wide enough for all columns.
fn board(home: &Home) -> Ui {
    let mut ui = home.open_sized(&["--demo"], WIDE.0, WIDE.1);
    ui.wait_for(&["DEMO", "PAY-155"]);
    ui.command(":board");
    ui.wait_for(&["To Do", "In Review", "PAY-155"]);
    ui
}

/// The column of the board that a card is in.
fn column_of<'a>(screen: &str, card: &str, columns: &[&'a str]) -> Option<&'a str> {
    let at = |text: &str| {
        let found = |line: &str| line.find(text).map(|end| line[..end].chars().count());
        // A filter is shown above the names of the columns.
        let mut board = screen.lines().skip_while(|line| !line.contains("To Do"));
        board.find_map(found)
    };
    let card = at(card)?;
    let left = |column: &&&str| at(column).is_some_and(|start| start <= card);
    columns.iter().rfind(left).copied()
}

const COLUMNS: [&str; 4] = ["To Do", "In Progress", "In Review", "Done"];

fn wait_for_column(ui: &Ui, card: &str, column: &str) {
    ui.wait_until(&format!("{card} in {column}"), |screen| {
        column_of(screen, card, &COLUMNS) == Some(column)
    });
}

#[test]
fn every_screen_opens() {
    let home = Home::new();
    let mut ui = demo(&home);

    for (command, texts) in [
        (":work", ["Needs you", "Agents working"]),
        (":board", ["To Do", "PAY-155"]),
        (":backlog", ["Backlog", "pts"]),
        (":pipelines", ["Failed", "Running"]),
        (":agents", ["DEMO", "Agents"]),
        (":log", ["start claude", "PAY-151"]),
        (":help", ["Open My work", "Left pane"]),
    ] {
        ui.command(command);
        ui.wait_for(&texts);
        ui.wait_until("the prompt is closed", |screen| {
            let bottom = screen.lines().last();
            bottom.is_some_and(|line| !line.contains(command))
        });
    }
    ui.quit();
}

#[test]
fn a_moved_card_is_still_there_after_a_restart_of_the_ui() {
    let home = Home::new();
    let mut ui = board(&home);
    ui.press("L");
    ui.wait_for(&["Moved PAY-155 to In Progress."]);
    wait_for_column(&ui, "PAY-155", "In Progress");
    let engine = home.engine();
    ui.quit();

    let mut ui = board(&home);

    assert_eq!(home.engine(), engine);
    wait_for_column(&ui, "PAY-155", "In Progress");
    ui.press("u");
    ui.wait_for(&["Nothing to undo."]);
    wait_for_column(&ui, "PAY-155", "In Progress");
    ui.quit();
}

/// The keys from "The demo" in the guide, in the smallest window.
#[test]
fn the_first_steps_in_the_guide_work() {
    let steps = include_str!("../../docs/guide.md");
    let steps = steps
        .lines()
        .find(|line| line.starts_with("The demo needs"));
    let steps: Vec<_> = steps
        .expect("the steps")
        .split('`')
        .skip(1)
        .step_by(2)
        .collect();
    assert_eq!(
        steps,
        [":board", "L", "u", "PAY-133", "l", "j", "L", ":q"],
        "this test presses these keys"
    );
    let home = Home::new();
    let mut ui = demo(&home);
    ui.command(":board");
    ui.wait_for(&["To Do 3", "┃ PAY-155"]);
    ui.press("L");
    ui.wait_for(&["To Do 2", "In Progress 4", "┃ PAY-155"]);
    ui.press("u");
    ui.wait_for(&["To Do 3", "In Progress 3", "┃ PAY-155"]);
    ui.press("llj");
    ui.wait_for(&["┃ PAY-133"]);
    ui.press("L");
    ui.wait_for(&["PAY-133 needs one more approval first."]);
    ui.quit();
}

/// The filter hides the selected story, but the question names it.
#[test]
fn a_hidden_story_is_named_before_it_moves() {
    let home = Home::new();
    let mut ui = demo(&home);
    ui.command(":backlog");
    ui.wait_for(&["active, 10 stories"]);
    ui.press("/160\rv/export\r");
    ui.wait_for(&["1 selected", "Filter: export"]);
    assert!(!ui.shows("PAY-160"), "{}", ui.text());

    ui.press("ggb");

    ui.wait_for(&["Move PAY-160 to Sprint 42?", "The whole team sees this."]);
    ui.press("n");
    ui.quit();
}

/// Without a terminal, whose keys arrive too slowly to show the problem.
#[test]
fn a_change_right_before_quitting_is_not_lost() {
    let home = Home::new();
    demo(&home).quit();
    let (inputs, _unread) = channel();
    let paths = home.paths(&Profile::demo());
    let link = Link::open(&paths, true, inputs, || {}).expect("should connect");

    link.on_effect(Effect::Send(ToEngine::Act {
        id: 1,
        account: None,
        action: Action::move_story(StoryKey("PAY-155".into()), StatusId("in-progress".into())),
        confirmed: false,
    }));
    link.close();

    let ui = board(&home);
    wait_for_column(&ui, "PAY-155", "In Progress");
}

#[test]
fn a_story_opens_and_closes() {
    let home = Home::new();
    let mut ui = demo(&home);
    ui.command(":board");
    ui.wait_for(&["To Do", "Card right"]);

    ui.press("\r");
    ui.wait_for(&["1 Overview", "6 Checks", "Cache the lookup."]);
    ui.press("6");
    ui.wait_until("another tab", |screen| !screen.contains("No comments."));
    ui.press("\x1b");

    ui.wait_for(&["To Do", "Card right"]);
    assert!(!ui.shows("1 Overview"), "{}", ui.text());
    ui.quit();
}

#[test]
fn several_stories_move_at_once_and_come_back() {
    let home = Home::new();
    let mut ui = demo(&home);
    ui.command(":backlog");
    ui.wait_for(&["active, 10 stories", "Sprint 43"]);

    ui.press("vjv");
    ui.wait_for(&["2 selected"]);
    ui.press("b");
    ui.wait_for(&["Move PAY-155 and PAY-157 to the backlog?"]);
    ui.answer("y");
    ui.wait_for(&["active, 8 stories", "Backlog  4 stories"]);
    // From another screen.
    ui.command(":work");
    ui.wait_for(&["Needs you"]);
    ui.press("u");
    ui.wait_for(&["Undo: move PAY-155 and PAY-157 back to Sprint 42?", "y Yes"]);
    ui.answer("y");
    ui.wait_for(&["Undone"]);

    ui.command(":backlog");
    ui.wait_for(&["active, 10 stories", "Backlog  2 stories"]);
    ui.quit();
}

#[test]
fn undo_puts_a_card_back() {
    let home = Home::new();
    let mut ui = board(&home);
    ui.press("L");
    ui.wait_for(&[
        "Moved PAY-155 to In Progress. Press s to start an agent for it.",
        "   u Undo: PAY-155 to In Progress",
    ]);

    ui.press("u");

    ui.wait_for(&["Undone: moved PAY-155 to To Do."]);
    wait_for_column(&ui, "PAY-155", "To Do");
}

#[test]
fn a_refused_change_goes_back() {
    let home = Home::new();
    let mut ui = board(&home);
    ui.press("/PAY-133\r");
    ui.wait_until("filter", |screen| !screen.contains("PAY-155"));

    ui.press("L");

    ui.wait_for(&["PAY-133 needs one more approval first."]);
    wait_for_column(&ui, "PAY-133", "In Review");
}

#[test]
fn a_move_with_several_ways_asks_which_one() {
    let home = Home::new();
    let mut ui = board(&home);
    ui.press("/PAY-139\r");
    ui.wait_until("filter", |screen| !screen.contains("PAY-155"));

    ui.press("L");
    ui.wait_for(&["Which way should PAY-139 go to Done?", "1  Approve"]);
    ui.press("\x1b");
    ui.wait_for(&["Nothing was changed."]);
    wait_for_column(&ui, "PAY-139", "In Review");

    ui.press("L");
    ui.wait_for(&["Which way should PAY-139 go to Done?"]);
    // A key that comes too soon was meant for the board.
    let a_moment = Duration::from_millis(600);
    sleep(a_moment);
    ui.press("2");
    ui.wait_for(&["Jira needs this field: Reason"]);
    sleep(a_moment);
    ui.press("Only names changed.\r");
    ui.wait_for(&["Moved PAY-139 to Done."]);
    wait_for_column(&ui, "PAY-139", "Done");
}

#[test]
fn a_whole_story_can_be_read() {
    let home = Home::new();
    let mut ui = demo(&home);
    ui.command(":work");
    ui.wait_for(&["PAY-142"]);
    ui.press("/PAY-142\r\r2");

    ui.wait_for(&["How it should work", "1. Store the webhook"]);

    ui.press("o");
    ui.wait_for(&["The stories of the demo have no page."]);
}

#[test]
fn a_new_order_is_kept() {
    let home = Home::new();
    let mut ui = demo(&home);
    ui.command(":backlog");
    ui.wait_for(&["PAY-155", "PAY-157"]);

    ui.press("J");

    ui.wait_for(&["Moved PAY-155 before PAY-158."]);
    ui.quit();
    let mut ui = demo(&home);
    ui.command(":backlog");
    ui.wait_until("new order", |screen| {
        let place = |card| screen.find(card);
        // My work also shows both cards, but not PAY-158.
        place("PAY-157") < place("PAY-155") && place("PAY-155") < place("PAY-158")
    });
}

#[test]
fn quitting_and_signals_leave_a_normal_terminal() {
    let home = Home::new();
    demo(&home).quit();

    for signal in [Signal::INT, Signal::TERM, Signal::HUP] {
        let mut ui = demo(&home);
        until("the mouse is on", || ui.has_mouse());
        ui.signal(signal);
        assert_eq!(ui.ended(), 0, "{signal:?}");
        ui.assert_normal_terminal();
    }
    assert_eq!(home.engines().len(), 1, "the engine goes on");
}

#[test]
fn shutdown_and_stop_end_the_engine() {
    let home = Home::new();
    let mut ui = demo(&home);

    ui.command(":shutdown");
    // Its agents are made up, so there is no question.
    ui.wait_for(&["The engine stopped. Press r to restart it."]);
    until("the engine ends", || home.engines().is_empty());
    ui.quit();

    demo(&home).quit();
    let output = home.run(&["stop", "--demo"]);
    assert_eq!(output.stdout, b"Stopped.\n");
    // Its process ends just after it lets go of the lock.
    until("the engine ends", || home.engines().is_empty());
}

#[test]
fn it_reads_no_settings() {
    let home = Home::new();
    for profile in ["demo", "default"] {
        home.write_settings(profile, "this is wrong");
    }

    let ui = demo(&home);

    ui.quit();
}

#[test]
fn a_token_stays_out_of_everything() {
    let token = "made-up-token-4711";
    let home = Home::new().with_token(token);
    let mut ui = board(&home);
    ui.press("L");
    ui.wait_for(&["Moved PAY-155"]);
    assert!(!ui.shows(token), "{}", ui.text());
    ui.command(":log");
    ui.wait_for(&["move to In Progress"]);
    assert!(!ui.shows(token), "{}", ui.text());

    // The engine knows the token, but nothing that it keeps has it.
    let stored = home.stored();
    assert!(stored.contains("PAY-155"), "the database was read");
    assert!(!stored.contains(token));
    assert!(!home.engine_command().contains(token));
}

#[test]
fn a_token_stays_out_of_the_error_when_the_engine_does_not_start() {
    // A part of the text that the engine logs, to see that it is taken out.
    let home = Home::new().with_token("cruisectl.db");
    let database = home.paths(&Profile::demo()).database;
    std::fs::create_dir_all(database.join("in the way")).expect("create");

    let mut ui = home.open_sized(&["--demo"], WIDE.0, WIDE.1);

    assert_eq!(ui.ended(), 1);
    ui.wait_for(&["The engine did not start.", "***"]);
    assert!(!ui.shows("cruisectl.db"), "{}", ui.text());
    ui.assert_normal_terminal();
}

#[test]
fn it_can_be_used_with_the_mouse() {
    let home = Home::new();
    let mut ui = demo(&home);
    until("the mouse is on", || ui.has_mouse());

    ui.click("Backlog");
    ui.wait_for(&["Sprint 43"]);
    ui.click("PAY-151");
    ui.click("PAY-151");
    ui.wait_for(&["1 Overview"]);
    ui.click("Esc Back");
    ui.wait_for(&["Sprint 43"]);

    ui.quit();
}

/// Like in the guide, with the made-up AI.
#[test]
fn an_ai_writes_a_story_and_suggests_more() {
    let home = Home::new();
    let mut ui = demo(&home);
    ui.command(":backlog");
    ui.command(":ai pay by invoice");
    ui.wait_for(&["May Claude Code write stories for PAY?", "y Yes"]);
    ui.answer("y");
    ui.wait_for(&["AI is writing"]);
    ui.wait_for(&["Created PAY-", "written by Claude Code. u takes it back."]);
    ui.press("u");
    ui.wait_for(&["Delete PAY-", "y Yes"]);
    ui.answer("y");
    ui.wait_for(&["is deleted."]);

    ui.command(":ai");
    ui.wait_for(&["The AI suggests", "Split a payment between two cards"]);
    ui.answer("jv");
    ui.press("\r");
    ui.wait_for(&["Created PAY-", "written by Claude Code. u takes it back."]);
    ui.quit();
}
