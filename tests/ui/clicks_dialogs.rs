//! Clicking while something is asked.

use cruisectl::domain::{Action, SessionState};
use cruisectl::protocol::ToEngine;
use cruisectl::ui::app::Effect;

use super::choosing::{TWO, field, moved, needs, ways};
use super::clicks::SIZES;
use super::detail_support::show;
use super::lists::{cursor_row, open};
use super::support::*;

fn asking() -> Ui {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    ui
}

#[test]
fn a_dialog_covers_what_is_behind_it() {
    for size in SIZES {
        let mut ui = open(":backlog", snapshot());
        ui.size = size;
        ui.buffer();
        let effects = ui.keys("b");
        assert_eq!(effects.len(), 1);
        let before = cursor_row(&ui);
        let hint = ui.place_of("J Rank down");
        ui.app.on_message(asks(1));
        let shown = ui.text();
        assert!(ui.shows("Question 1?"), "{shown}");

        // In the dialog, beside it, on the names above and on the message line.
        let (_, middle) = ui.place_of("Question 1?");
        let names = ui.place_of("Board");
        let last = size.1 - 1;
        for place in [
            (size.0 / 2, middle),
            (2, middle),
            (4, 5),
            names,
            hint,
            (4, last),
        ] {
            for kind in [LEFT, LEFT, RIGHT] {
                assert_eq!(ui.mouse(kind, place), [], "{place:?}");
                assert_eq!(ui.text(), shown, "{place:?} {kind:?}");
            }
        }
        ui.click("n No");
        assert!(!ui.shows("Question 1?"));
        assert_eq!(cursor_row(&ui), before);
    }
}

/// It came after the frame that was clicked on.
#[test]
fn a_dialog_that_nobody_saw_gets_no_click_and_neither_does_the_screen() {
    let mut ui = open(":backlog", snapshot());
    ui.size = (80, 45);
    ui.keys("b");
    let (before, place) = (cursor_row(&ui), ui.place_of("PAY-151"));
    ui.app.on_message(asks(1));

    assert_eq!(ui.blind_mouse(LEFT, place, 5000), []);

    assert!(ui.shows("Question 1?"));
    ui.key(ESC);
    assert_eq!(cursor_row(&ui), before);
}

#[test]
fn a_click_asks_like_the_key() {
    let start = || {
        let mut ui = open(":board", snapshot());
        ui.size = (160, 45);
        ui
    };
    let (mut clicked, mut pressed) = (start(), start());

    let sent = clicked.click("L Card right");
    assert_eq!(sent, pressed.keys("L"));
    let [
        Effect::Send(cruisectl::protocol::ToEngine::Act {
            action, confirmed, ..
        }),
    ] = &sent[..]
    else {
        panic!("a move, not {sent:?}")
    };
    assert!(!confirmed, "a click confirms nothing");
    clicked.app.on_message(asks(1));
    pressed.app.on_message(asks(1));
    assert_eq!(clicked.text(), pressed.text());

    let yes = [act(1, action.clone(), true)];
    assert_eq!(clicked.click("y Yes"), yes);
    assert_eq!(pressed.keys("y"), yes);
    assert_eq!(clicked.text(), pressed.text());
}

/// It was meant for what was there before.
#[test]
fn a_click_within_400_ms_is_no_answer() {
    for soon in [0, 1, 399] {
        let mut ui = asking();
        let place = ui.place_of("y Yes");
        assert_eq!(ui.blind_mouse(LEFT, place, soon), [], "{soon}");
        assert!(ui.shows("Question 1?"), "{soon}");
        assert_eq!(
            ui.blind_mouse(LEFT, place, 400),
            [act(1, move_story("PAY-129"), true)]
        );
    }
    // The next question is new again, though it is at the same place.
    let mut ui = asking();
    ui.app.on_message(asks(2));
    let place = ui.place_of("y Yes");
    assert_eq!(ui.blind_mouse(LEFT, place, 400).len(), 1);
    assert_eq!(ui.blind_mouse(LEFT, place, 9000), [], "nobody saw it");
    ui.buffer();
    assert_eq!(ui.blind_mouse(LEFT, place, 399), []);
    assert_eq!(
        ui.blind_mouse(LEFT, place, 400),
        [act(2, Action::undo(), true)]
    );
}

#[test]
fn a_long_question_has_to_be_read_before_a_yes() {
    let mut ui = two_on_their_way();
    let text = "A long line of text about this.\n".repeat(40);
    ui.app.on_message(outcome(
        1,
        cruisectl::protocol::ActionOutcome::NeedsConfirmation(text),
    ));
    assert!(!ui.shows("y Yes"), "{}", ui.text());
    for _ in 0..40 {
        ui.click("j Read on");
    }
    assert_eq!(ui.click("y Yes").len(), 1);
}

#[test]
fn a_choice_is_selected_first_and_sent_with_the_second_click() {
    let start = || {
        let mut ui = two_on_their_way();
        ui.app.on_message(ways(1, &TWO));
        ui
    };
    let mut ui = start();
    assert_eq!(ui.click("Skip the review"), []);
    assert!(ui.shows("▌2  Skip the review"), "{}", ui.text());
    assert_eq!(ui.click("Enter Choose"), moved(Some("32"), &[]));

    let mut ui = start();
    assert_eq!(ui.double_click("Approve"), moved(Some("31"), &[]));

    // Too soon for an answer, but it may select.
    let mut ui = start();
    let place = ui.place_of("Approve");
    ui.blind_mouse(LEFT, place, 100);
    assert_eq!(ui.blind_mouse(LEFT, place, 399), []);
    assert!(ui.shows("▌1  Approve"), "{}", ui.text());

    // The hint names several keys, so it picks none of them.
    let mut ui = start();
    assert_eq!(ui.click("1-2 Choose"), []);
    assert!(ui.shows("Which way"));
    ui.click("Esc Cancel");
    assert!(!ui.shows("Which way"));
}

/// The same place and the same ID, but of the next question.
#[test]
fn a_choice_of_an_answered_field_is_no_choice_for_the_next() {
    let mut ui = two_on_their_way();
    let fields = vec![field("One", &["A", "B"]), field("Two", &["A", "B"])];
    ui.app.on_message(needs(1, fields));
    let place = ui.place_of("1  A");
    ui.blind_mouse(LEFT, place, 1000);
    ui.blind_mouse(LEFT, place, 1100);

    assert_eq!(ui.blind_mouse(LEFT, place, 1200), []);
    assert_eq!(ui.blind_mouse(LEFT, place, 1300), []);

    assert!(ui.shows("Two") && !ui.shows("▌"), "{}", ui.text());
}

#[test]
fn clicks_alone_never_answer_what_has_to_be_typed() {
    let mut ui = two_on_their_way();
    ui.app.on_message(needs(1, vec![field("Reason", &[])]));
    for _ in 0..3 {
        assert_eq!(ui.double_click("Enter Go on"), []);
        assert!(ui.shows("Reason"), "{}", ui.text());
    }
    assert!(ui.shows("! Please type something."), "{}", ui.text());

    ui.keys("124");
    let (x, y) = ui.place_of("> 124");
    ui.mouse(LEFT, (x + 4, y));
    ui.keys("3");
    let sent = ui.click("Enter Go on");
    assert_eq!(sent, moved(None, &[("reason", "1234")]));
}

#[test]
fn the_address_dialog_closes_with_a_click() {
    let mut ui = Ui::demo();
    ui.app.on_no_browser("https://shop.example/browse/PAY-1");
    ui.click("https://shop");
    assert!(ui.shows("Hold Shift to select it"), "{}", ui.text());
    ui.click("Esc Close");
    assert!(!ui.shows("No browser"), "{}", ui.text());

    let mut ui = Ui::demo();
    ui.app = ui.app.with_mouse(false);
    ui.app.on_no_browser("https://shop.example/browse/PAY-1");
    assert!(ui.shows("Copy the address") && !ui.shows("Shift"));
}

/// Another agent has begun to work since the user was asked.
#[test]
fn a_yes_is_only_for_the_agents_that_were_named() {
    let busy = |count: usize| {
        let mut data = real_snapshot();
        for (index, session) in data.sessions.iter_mut().enumerate() {
            session.state = if index < count {
                SessionState::Working
            } else {
                SessionState::Finished
            };
        }
        data
    };
    let asked = || {
        let mut ui = Ui::showing(busy(1));
        ui.command(":shutdown");
        assert!(ui.shows("1 session is running"), "{}", ui.text());
        ui
    };
    let stop = [Effect::Send(ToEngine::Shutdown)];
    for clicks in [false, true] {
        let yes = |ui: &mut Ui| {
            if clicks {
                ui.click("y Yes")
            } else {
                ui.keys("y")
            }
        };
        let mut ui = asked();
        show(&mut ui, busy(2));
        assert_eq!(yes(&mut ui), []);
        assert!(ui.shows("2 sessions are running"), "{}", ui.text());
        assert_eq!(yes(&mut ui), stop);
        // Another one instead of it counts too.
        let mut ui = asked();
        let mut other = busy(2);
        other.sessions[0].state = SessionState::Finished;
        show(&mut ui, other);
        assert_eq!(yes(&mut ui), []);
        assert!(ui.shows("copilot (PAY-148)"), "{}", ui.text());
        // Fewer than that are no surprise.
        let mut ui = asked();
        show(&mut ui, busy(0));
        assert_eq!(yes(&mut ui), stop);
    }
}
