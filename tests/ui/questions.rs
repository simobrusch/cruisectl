//! Questions from the engine, and their answers.

use crossterm::event::KeyCode;
use cruisectl::domain::{Action, Choice, FieldAsk, StoryKey};
use cruisectl::protocol::{ActionOutcome, ToUi};

use super::support::*;

#[test]
fn open_questions_end_with_the_engine() {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    ui.app.on_disconnect();

    assert!(!ui.shows("Question 1?"));
    ui.app.on_message(same_version());
    ui.app.on_message(asks(2));
    assert!(!ui.shows("Question 2?"), "the action was lost");
}

/// As with a change that was sent just before the engine stopped, or after that.
#[test]
fn every_change_is_accounted_for_when_the_engine_ends() {
    let one = "The result of a change is unknown. The next sync will show it.";
    let two = "The results of 2 changes are unknown. The next sync will show them.";
    for (answered, texts) in [
        (vec![], vec![two]),
        (vec![1], vec![one, "Done 1."]),
        (vec![1, 2], vec!["Done 2."]),
    ] {
        for end in [Some(ToUi::Bye), None] {
            let mut ui = two_on_their_way();
            for id in &answered {
                let done = ActionOutcome::Done(format!("Done {id}."));
                ui.app.on_message(outcome(*id, done));
            }
            match end {
                Some(bye) => ui.app.on_message(bye),
                None => ui.app.on_disconnect(),
            }

            for text in &texts {
                assert_eq!(ui.bottom().trim(), *text);
                ui.keys("j");
            }
            assert!(ui.bottom().contains("The engine stopped."), "{texts:?}");
        }
    }
}

#[test]
fn a_message_that_was_seen_makes_room_for_the_end_of_the_engine() {
    let mut ui = two_on_their_way();
    for id in [1, 2] {
        ui.app
            .on_message(outcome(id, ActionOutcome::Done("Done.".into())));
    }
    assert_eq!(ui.bottom().trim(), "Done.");

    ui.app.on_message(ToUi::Bye);

    assert!(ui.bottom().contains("The engine stopped."));
}

#[test]
fn no_story_stays_marked_as_changing_without_an_engine() {
    let mut data = snapshot();
    data.pending = vec![StoryKey("PAY-155".into())];
    let mut ui = Ui::showing(data);
    ui.command(":backlog");
    assert!(ui.shows("PAY-155 …"), "{}", ui.text());

    ui.app.on_disconnect();

    assert!(ui.shows("PAY-155"));
    assert!(!ui.shows("PAY-155 …"), "{}", ui.text());
}

#[test]
fn only_y_confirms_an_action() {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    assert!(ui.shows("Question 1?"));
    assert!(ui.shows("y Yes"), "{}", ui.text());
    assert!(ui.shows("n No"));

    for key in ["Y", "j", ":", "?", " "] {
        assert_eq!(ui.keys(key), []);
        assert!(ui.shows("Question 1?"), "{key}");
    }
    assert_eq!(ui.key(ENTER), []);
    assert_eq!(ui.ctrl('y'), []);

    assert_eq!(ui.keys("y"), [act(1, move_story("PAY-129"), true)]);
    assert!(!ui.shows("Question 1?"));
    assert!(ui.shows("cursor=0"));
}

#[test]
fn n_and_esc_mean_no() {
    for no in [KeyCode::Char('n'), ESC] {
        let mut ui = two_on_their_way();
        ui.app.on_message(asks(1));

        assert_eq!(ui.key(no), []);
        assert!(!ui.shows("Question 1?"));
        ui.app.on_message(failed(1, "Too late."));
        assert!(!ui.shows("Too late."), "the action is over");
    }
}

#[test]
fn questions_are_asked_one_after_the_other() {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(2));
    ui.app.on_message(asks(1));

    assert!(ui.shows("Question 2?"));
    assert_eq!(ui.keys("y"), [act(2, Action::Undo, true)]);
    assert!(ui.shows("Question 1?"));
    assert_eq!(ui.keys("y"), [act(1, move_story("PAY-129"), true)]);
}

#[test]
fn a_question_waits_until_the_prompt_is_closed() {
    let mut ui = two_on_their_way();
    ui.keys(":s");
    ui.app.on_message(asks(1));
    assert_eq!(ui.keys("y"), [], "typed into the prompt");
    assert!(!ui.shows("Question 1?"));

    ui.key(ESC);
    assert!(ui.shows("Question 1?"));
}

#[test]
fn a_doubled_y_confirms_only_the_question_that_was_shown() {
    let mut ui = two_on_their_way();
    ui.app.on_message(asks(1));
    ui.app.on_message(asks(2));
    assert!(ui.shows("(1 more)"), "{}", ui.text());

    assert_eq!(ui.keys("y").len(), 1);
    for unseen in [KeyCode::Char('y'), KeyCode::Char('n'), ESC] {
        assert_eq!(ui.blind_key(unseen), []);
    }
    assert!(ui.shows("Question 2?"));
    assert!(!ui.shows("more)"));
    assert_eq!(ui.keys("y"), [act(2, Action::Undo, true)]);
}

#[test]
fn a_question_keeps_its_line_breaks() {
    let mut ui = two_on_their_way();
    let text = "First.\r\n\nSecond\x1b.".to_string();
    ui.app
        .on_message(outcome(1, ActionOutcome::NeedsConfirmation(text)));

    let lines = ui.lines();
    let row = |text: &str| lines.iter().position(|line| line.contains(text));
    let first = row("First.").expect("the first line");
    assert_eq!(row("Second."), Some(first + 2), "{}", ui.text());
}

#[test]
fn a_question_without_a_text_still_asks_something() {
    let mut ui = two_on_their_way();
    let blank = ActionOutcome::NeedsConfirmation(" \n\x1b".into());
    ui.app.on_message(outcome(1, blank));

    assert!(ui.shows("This needs your OK. Go ahead?"), "{}", ui.text());
}

#[test]
fn a_failure_that_was_seen_makes_room_for_the_end_of_the_engine() {
    let mut ui = two_on_their_way();
    ui.app.on_message(failed(1, "First."));
    assert_eq!(ui.bottom().trim(), "First.");
    ui.app.on_message(failed(2, "Second."));

    ui.app.on_message(ToUi::Bye);

    assert_eq!(ui.bottom().trim(), "Second.", "nobody has seen it yet");
    ui.app.on_message(ToUi::Bye);
    assert!(ui.bottom().contains("The engine stopped."), "{}", ui.text());
}

/// Until there is a dialog for it, the line says what is missing and where to
/// add it.
#[test]
fn a_move_with_something_to_decide_says_what() {
    let option = |label: &str| Choice {
        via: "31".into(),
        label: label.into(),
    };
    let field = |name: &str, options| FieldAsk {
        id: "x".into(),
        name: name.into(),
        options,
    };
    let two = vec![option("Approve"), option("Skip\u{1b}[31m")];
    let cases = [
        (
            ActionOutcome::Choose {
                question: "Which way should PAY-142 go to Done?".into(),
                options: two.clone(),
            },
            " Not moved. Which way should PAY-142 go to Done? Approve or Skip[31m. Choose it in Jira.",
        ),
        (
            ActionOutcome::NeedsFields(vec![field("Reason", two), field("Team", Vec::new())]),
            " Not moved. Jira needs Reason (Approve or Skip[31m), Team. Fill it in there.",
        ),
    ];
    for (answer, text) in cases {
        let mut ui = two_on_their_way();
        ui.size = (120, 24);
        ui.app.on_message(outcome(1, answer));
        assert_eq!(ui.bottom(), text);
    }
}
