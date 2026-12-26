//! What can go wrong before an agent starts, and what the user has written meanwhile.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use cruisectl::domain::{AgentAnswer, AgentKind, JiraAccount, Snapshot};
use cruisectl::protocol::ToUi;
use insta::assert_snapshot;

use super::starting::*;
use super::support::*;

const OWN: &str = "Read only the tests.";

/// With other instructions, which are on their way.
fn sent() -> (Ui, u64) {
    let mut ui = form();
    ui.click("Work on the story.");
    ui.key(KeyCode::End);
    ui.keys(&format!(" {OWN}"));
    let (ask, start) = starts(&ui.ctrl('s'));
    assert!(start.instructions.contains(OWN));
    (ui, ask)
}

#[test]
fn a_story_that_changed_meanwhile_is_shown_again_with_the_words_of_the_user() {
    let (mut ui, ask) = sent();
    let mut now = offer(STORY);
    now.task = "Something else".into();
    now.repos.reverse();

    answer(&mut ui, ask, AgentAnswer::Changed(Box::new(now)));

    assert!(
        ui.shows("because the story changed meanwhile"),
        "{}",
        ui.text()
    );
    assert!(ui.shows("Something else"), "{}", ui.text());
    assert!(ui.shows("shop/billing-api (2 of 2)"), "{}", ui.text());
    let (_, start) = starts(&ui.ctrl('s'));
    assert!(start.instructions.contains(OWN));
    assert_eq!(start.task, "Something else");
}

#[test]
fn the_user_hears_what_changed() {
    let mut other_branch = offer(STORY);
    other_branch.repos[0].branch = Ok("fix/other".into());
    let mut other_model = offer(STORY);
    other_model.repos[0].agents[0].model = Some("sonnet".into());
    let mut gone = offer(STORY);
    gone.repos.remove(0);
    for (now, what) in [
        (other_branch, "because the branch changed"),
        (other_model, "because the agent in your settings changed"),
        (gone, "because the repos in your settings changed"),
    ] {
        let (mut ui, ask) = sent();
        answer(&mut ui, ask, AgentAnswer::Changed(Box::new(now)));
        // It can go on in the next row.
        let text = ui.text().replace(['│', '\n'], " ");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains(what), "{what}\n{}", ui.text());
    }
}

/// The key was meant for what stood there before.
#[test]
fn a_second_start_right_after_a_change_does_not_count() {
    let (mut ui, ask) = sent();
    answer(&mut ui, ask, AgentAnswer::Changed(Box::new(offer(STORY))));
    let later = now() + std::time::Duration::from_secs(10);
    ui.buffer_at(later);
    let event = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
    let soon = later + std::time::Duration::from_millis(100);
    assert_eq!(ui.app.on_key(event, soon), []);
    let then = later + std::time::Duration::from_secs(1);
    starts(&ui.app.on_key(event, then));
}

#[test]
fn after_a_failure_the_form_is_there_as_it_was() {
    let (mut ui, ask) = sent();
    let why = "There is no login for agents yet. Run this in a terminal, then start it again: \
               cd '/home/user/data' && claude auth login";
    answer(&mut ui, ask, AgentAnswer::Failed(why.into()));
    assert_snapshot!(ui.text());
    let (_, start) = starts(&ui.ctrl('s'));
    assert!(start.instructions.contains(OWN));
}

#[test]
fn what_the_user_wrote_is_there_again_after_the_form_was_closed() {
    let mut ui = form();
    ui.click("Work on the story.");
    ui.keys(OWN);
    ui.key(ESC);
    assert!(ui.shows("What you wrote is here again"), "{}", ui.text());
    let (ask, _) = asked(&ui.keys("s"));
    answer(&mut ui, ask, AgentAnswer::Offer(Box::new(offer(STORY))));
    assert!(ui.shows(OWN), "{}", ui.text());
    // Without words of their own, there is nothing to keep.
    let mut ui = form();
    ui.key(ESC);
    assert!(ui.shows("No agent has started."), "{}", ui.text());
    assert!(!ui.shows("What you wrote"), "{}", ui.text());
}

#[test]
fn a_form_that_was_closed_too_early_says_how_the_start_ended() {
    for (told, text) in [
        (
            AgentAnswer::Failed("The disk is full.".into()),
            "No agent has started for PAY-155. The disk is full.",
        ),
        (
            AgentAnswer::Changed(Box::new(offer(STORY))),
            "No agent has started for PAY-155: something changed meanwhile.",
        ),
        (
            AgentAnswer::Started(SESSION),
            "An agent works on PAY-155 now. It's in :agents.",
        ),
    ] {
        let (mut ui, ask) = sent();
        ui.key(ESC);
        assert!(ui.shows("The agent still starts."), "{}", ui.text());
        answer(&mut ui, ask, told);
        assert!(ui.shows(text), "{text}\n{}", ui.text());
    }
}

#[test]
fn an_answer_for_a_form_that_is_gone_opens_nothing() {
    let mut ui = on_story();
    let (first, _) = asked(&ui.keys("s"));
    ui.key(ESC);
    let (second, _) = asked(&ui.keys("s"));
    answer(&mut ui, first, AgentAnswer::Offer(Box::new(offer("PAY-1"))));
    assert!(!ui.shows("You tell the agent"), "{}", ui.text());
    answer(&mut ui, second, AgentAnswer::Offer(Box::new(offer(STORY))));
    assert!(ui.shows("You tell the agent"), "{}", ui.text());
}

#[test]
fn without_an_answer_of_the_engine_nobody_says_that_nothing_started() {
    let (mut ui, _) = sent();
    ui.app.on_message(ToUi::Bye);
    assert!(
        ui.shows("It's unclear whether an agent has started"),
        "{}",
        ui.text()
    );
}

/// Even the same key would be another story.
#[test]
fn another_account_closes_the_form_and_moves_nothing() {
    let (mut ui, ask) = sent();
    let account = JiraAccount {
        site: "other.example.com".into(),
        email: "somebody@example.com".into(),
        board: 1,
    };
    let other = Snapshot {
        account: Some(account),
        ..snapshot()
    };
    ui.app.on_message(ToUi::Snapshot(Box::new(other)));
    assert!(!ui.shows("You tell the agent"), "{}", ui.text());
    answer(&mut ui, ask, AgentAnswer::Started(SESSION));
    assert!(!ui.app.on_tick(now()).iter().any(is_act));
}

#[test]
fn the_words_are_there_again_with_the_account_they_were_written_for() {
    let mut ui = form();
    ui.click("Work on the story.");
    ui.key(KeyCode::End);
    ui.keys(&format!(" {OWN}"));
    let other = Snapshot {
        account: Some(JiraAccount {
            site: "other.example.com".into(),
            email: "somebody@example.com".into(),
            board: 1,
        }),
        ..snapshot()
    };
    for (data, is_there) in [(other, false), (snapshot(), true)] {
        ui.app.on_message(ToUi::Snapshot(Box::new(data)));
        ui.command(":board");
        ui.click(STORY);
        let (ask, _) = asked(&ui.keys("s"));
        answer(&mut ui, ask, AgentAnswer::Offer(Box::new(offer(STORY))));
        assert_eq!(ui.shows(OWN), is_there, "{}", ui.text());
        ui.key(ESC);
    }
}

#[test]
fn a_story_that_somebody_moved_meanwhile_is_left_alone() {
    let (mut ui, ask) = sent();
    let mut data = snapshot();
    let story = data.stories.iter_mut().find(|story| story.key.0 == STORY);
    story.expect("a story").status = status("Done");
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    answer(&mut ui, ask, AgentAnswer::Started(SESSION));
    assert!(!ui.app.on_tick(now()).iter().any(is_act));
}

#[test]
fn a_repo_without_a_possible_agent_says_why() {
    let mut without = offer(STORY);
    without.repos.truncate(1);
    without.repos[0].agents = vec![AgentKind {
        why_not: Some("Your settings don't allow claude there.".into()),
        ..without.repos[0].agents[0].clone()
    }];
    let mut ui = with_form(without.clone());
    assert!(
        ui.shows("Your settings don't allow claude there."),
        "{}",
        ui.text()
    );
    assert!(ui.ctrl('s').is_empty());

    without.repos[0].agents.clear();
    let ui = with_form(without.clone());
    assert!(
        ui.shows("Your settings allow no agent there."),
        "{}",
        ui.text()
    );

    without.repos[0].branch = Err("The name of the branch is too long.".into());
    let ui = with_form(without);
    assert!(
        ui.shows("The name of the branch is too long."),
        "{}",
        ui.text()
    );
}

/// Text from Jira and from settings can hold anything.
#[test]
fn no_text_reaches_the_terminal_as_it_is() {
    let mut strange = offer(STORY);
    strange.task = "a\u{1b}[31mred\u{202e}evil\r\nnext\ttab".into();
    strange.repos[0].name = "shop/\u{1b}]0;x\u{7}pay".into();
    let mut ui = with_form(strange);
    answer(&mut ui, 0, AgentAnswer::Failed("\u{1b}[2Jgone".into()));
    let text = ui.text();
    assert!(text.contains("next"), "{text}");
    for sign in ['\u{1b}', '\u{202e}', '\u{7}', '\r', '\t'] {
        assert!(!text.contains(sign), "{sign:?}\n{text}");
    }
}

/// All of it, since the user agrees to it.
#[test]
fn a_long_repo_and_a_long_branch_are_shown_to_their_end() {
    let mut long = offer(STORY);
    long.repos[0].name = format!("shop/{}-first", "a".repeat(80));
    let branch = format!("feat/{STORY}-{}-end", "x".repeat(80));
    long.repos[0].branch = Ok(branch.clone());
    let ui = with_form(long);
    assert!(ui.shows("-end"), "{}", ui.text());
    assert!(ui.shows("-first (1 of 2)"), "{}", ui.text());
}

#[test]
fn where_there_is_no_story_the_user_hears_where_to_go() {
    let mut ui = Ui::real();
    ui.command(":log");
    assert_eq!(ui.keys("s"), []);
    assert!(ui.shows("Agents work on stories."), "{}", ui.text());
}

#[test]
fn without_the_engine_nothing_starts_and_the_words_stay() {
    let mut ui = form();
    ui.click("Work on the story.");
    ui.key(KeyCode::End);
    ui.keys(&format!(" {OWN}"));
    ui.app.on_message(ToUi::Bye);
    assert_eq!(ui.ctrl('s'), []);
    assert!(ui.shows(OWN), "{}", ui.text());

    let mut ui = on_story();
    ui.app.on_message(ToUi::Bye);
    assert_eq!(ui.keys("s"), []);
    assert!(!ui.shows("Start an agent for"), "{}", ui.text());
}

#[test]
fn after_the_start_the_next_form_has_the_usual_text() {
    let (mut ui, ask) = sent();
    answer(&mut ui, ask, AgentAnswer::Started(SESSION));
    ui.command(":board");
    ui.click(STORY);
    let (ask, _) = asked(&ui.keys("s"));
    answer(&mut ui, ask, AgentAnswer::Offer(Box::new(offer(STORY))));
    assert!(ui.shows("Work on the story."), "{}", ui.text());
    assert!(!ui.shows(OWN), "{}", ui.text());
}

/// A line in it can't start the agent or leave the form.
#[test]
fn a_pasted_text_goes_into_the_instructions() {
    let mut ui = form();
    ui.click("Work on the story.");
    ui.key(KeyCode::End);
    assert_eq!(ui.app.on_paste(" First\nand second"), []);
    let (_, start) = starts(&ui.ctrl('s'));
    let text = "Work on the story. First\nand second\nDon't push.";
    assert_eq!(start.instructions, text);
}
