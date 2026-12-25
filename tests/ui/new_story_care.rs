//! What the form does so that no text gets lost and no story is made twice, and
//! how it says so.

use cruisectl::domain::{
    DraftDoubt, FoundText, KnownDraft, KnownText, StoryAnswer, StoryRequest, Typing, UnsavedStage,
};
use cruisectl::protocol::ToUi;
use cruisectl::ui::app::Effect;
use cruisectl::ui::editor::Edited;
use uuid::Uuid;

use super::new_story_support::*;
use super::support::*;

const LONG: &str = "As a shop owner I want to pay by card so that customers do not leave the shop \
                    without any goods";

fn typing(effects: &[Effect]) -> Typing {
    match asked(effects).1 {
        StoryRequest::Keep { typing, .. } | StoryRequest::Send { typing, .. } => typing,
        other => panic!("something typed, not {other:?}"),
    }
}

fn kept(id: Uuid, moved: Option<&str>) -> StoryAnswer {
    StoryAnswer::Kept {
        id,
        remarks: Vec::new(),
        moved: moved.map(String::from),
    }
}

/// The only card of the backlog's last row.
fn on_card(stage: UnsavedStage) -> Ui {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    show(&mut ui, &[(7, None, stage)]);
    ui.keys("G");
    ui
}

#[test]
fn each_save_names_the_versions_that_the_window_knows() {
    let mut ui = form();
    ui.keys("P");
    let first = tick(&mut ui, 1);
    let one = typing(&first);
    assert_eq!(one.seen, [VERSION]);

    // This one leaves before the answer to the first.
    ui.keys("a");
    let two = typing(&ui.app.on_end());
    assert_eq!(two.seen, [VERSION, one.now]);
    assert_ne!(two.now, one.now);

    // The older ones can't come back.
    let mut ui = form();
    ui.keys("P");
    let first = tick(&mut ui, 1);
    let one = typing(&first);
    answer(&mut ui, asked(&first).0, kept(ID, None));
    ui.keys("a");
    assert_eq!(typing(&tick(&mut ui, 2)).seen, [one.now]);
}

#[test]
fn a_text_that_became_a_draft_of_its_own_is_told() {
    let why = "Another window changed this story meanwhile.";
    let new = Uuid::from_u128(8);
    let mut ui = form();
    ui.keys("P");
    let (ask, _) = asked(&tick(&mut ui, 1));
    answer(&mut ui, ask, kept(new, Some(why)));
    assert!(ui.shows(why), "{}", ui.text());
    // It stays while the user types on.
    ui.keys("ay");
    assert!(ui.shows(why));
    let (_, request) = asked(&tick(&mut ui, 2));
    assert!(matches!(request, StoryRequest::Keep { id, .. } if id == new));

    // The form was closed meanwhile.
    let mut ui = form();
    ui.keys("P");
    let (ask, _) = asked(&ui.key(ESC));
    answer(&mut ui, ask, kept(new, Some(why)));
    assert!(ui.bottom().contains(why), "{}", ui.bottom());
}

#[test]
fn throwing_a_form_away_names_what_it_saw() {
    let mut ui = form();
    let (_, request) = asked(&ui.key(ESC));
    let seen = Some(vec![VERSION]);
    assert_eq!(
        request,
        StoryRequest::Drop {
            id: ID,
            seen,
            known: None,
            texts: Vec::new(),
        }
    );
}

/// A long title must not push the news out of the window.
#[test]
fn a_failure_comes_before_the_title() {
    let mut ui = form();
    ui.keys(LONG);
    let (ask, _) = asked(&ui.key(ESC));
    let why = "The disk is full.".to_string();
    answer(&mut ui, ask, StoryAnswer::NotSent { id: ID, why });
    let bottom = ui.bottom();
    let text = "Not saved: The disk is full. (As a shop owner I want to pay…)";
    assert_eq!(bottom.trim(), text);

    let mut ui = on_card(UnsavedStage::NotFound);
    ui.key(ENTER);
    let (ask, _) = asked(&ui.click("Create it anyway"));
    let why = "Nothing was sent, because Jira couldn't be searched for an earlier try. You're \
               offline.";
    let answered = StoryAnswer::NotSent {
        id: ID,
        why: why.into(),
    };
    answer(&mut ui, ask, answered);
    // It takes two rows, and the title comes behind it.
    let above = ui.lines()[22].clone();
    assert!(above.starts_with(" Nothing was sent, because"), "{above}");
    assert!(ui.bottom().contains("You're offline."), "{}", ui.bottom());
}

#[test]
fn an_engine_that_stopped_leaves_a_warning_that_fits() {
    let mut ui = on_card(UnsavedStage::NotFound);
    ui.key(ENTER);
    ui.click("Create it anyway");

    ui.app.on_disconnect();

    let text = "It's unclear whether the story was created. Look at the board first.";
    assert_eq!(ui.bottom().trim(), text);
}

#[test]
fn creating_it_anyway_can_need_a_yes() {
    let mut ui = on_card(UnsavedStage::NotFound);
    ui.key(ENTER);
    let (ask, _) = asked(&ui.click("Create it anyway"));
    let question = "Create this story in Sprint 42? The whole team sees this.";
    let needs = StoryAnswer::NeedsConfirmation(question.into());
    answer(&mut ui, ask, needs.clone());
    assert!(ui.shows("Create this story in Sprint 42?"), "{}", ui.text());

    let (ask, request) = asked(&ui.keys("y"));
    let confirmed = true;
    assert_eq!(request, StoryRequest::CreateAnyway { id: ID, confirmed });

    answer(&mut ui, ask, needs);
    assert_eq!(ui.keys("n"), []);
    assert_eq!(tick(&mut ui, 1), []);
}

#[test]
fn an_unclear_story_can_be_thrown_away() {
    let mut ui = on_card(UnsavedStage::Unclear);
    ui.key(ENTER);
    let (ask, request) = asked(&ui.click("Throw it away"));
    let throw = |known, texts| StoryRequest::Drop {
        id: ID,
        seen: None,
        known,
        texts,
    };
    assert_eq!(request, throw(None, Vec::new()));

    // Only the engine knows what goes with it, and what a yes is about.
    let draft = Some(KnownDraft {
        version: VERSION,
        doubt: Some(DraftDoubt::Sent),
    });
    let known = KnownText {
        file: ID,
        version: 3,
    };
    let question = "Jira may have this story already.\nThrow it away?";
    answer(
        &mut ui,
        ask,
        StoryAnswer::WouldLose {
            question: question.into(),
            yes: Box::new(throw(draft, vec![known])),
        },
    );
    assert!(
        ui.shows("Jira may have this story already."),
        "{}",
        ui.text()
    );
    let (_, request) = asked(&ui.keys("y"));
    assert_eq!(request, throw(draft, vec![known]));
}

#[test]
fn drafts_of_another_account_are_told_once() {
    let mut ui = Ui::demo();
    let account = cruisectl::domain::JiraAccount {
        site: "shop.example".into(),
        email: "me@shop.example".into(),
        board: 7,
    };
    let data = |elsewhere| {
        let mut data = snapshot();
        data.account = Some(account.clone());
        data.elsewhere = elsewhere;
        ToUi::Snapshot(Box::new(data))
    };
    ui.app.on_message(data(2));
    let text = "2 drafts of new stories wait for another account or board.";
    assert_eq!(ui.bottom().trim(), text);

    ui.keys("j");
    ui.app.on_message(data(2));
    assert!(!ui.bottom().contains("drafts"), "{}", ui.bottom());
}

fn found() -> Ui {
    found_with("Found words\n")
}

fn found_with(text: &str) -> Ui {
    let mut page = page();
    page.found = Some(FoundText {
        file: Uuid::from_u128(9),
        field: None,
        text: text.into(),
    });
    let mut ui = on_card(UnsavedStage::Writing);
    let (ask, _) = asked(&ui.key(ENTER));
    answer(&mut ui, ask, StoryAnswer::Page(Box::new(page)));
    assert!(ui.shows("still in your editor"), "{}", ui.text());
    ui
}

#[test]
fn a_text_that_was_still_in_the_editor_is_offered() {
    let mut ui = found();
    ui.keys("y");
    assert!(ui.shows("Found words"), "{}", ui.text());
    let saved = tick(&mut ui, 1);
    assert_eq!(typed(&saved).text, "Found words\n");
    // Now the engine may remove its file.
    let known = KnownText::of(Uuid::from_u128(9), "Found words\n");
    assert_eq!(typing(&saved).edited, [known]);

    let mut ui = found();
    ui.keys("n");
    assert!(ui.shows("Shops really want it."), "{}", ui.text());
    assert_eq!(tick(&mut ui, 1), []);
}

/// Whether the text is any good, only the user can say.
#[test]
fn a_failed_editor_that_saved_something_leaves_the_choice() {
    for (key, expected) in [("y", "Half\n"), ("n", TEXT)] {
        let mut ui = form();
        ui.keys("Pay");
        ui.key(TAB);
        ui.key(ENTER);
        ui.app.on_edited(Edited {
            why: Some("vi ended with an error, so the text is as before.".into()),
            ..edited("Half\n")
        });
        assert!(ui.shows("Use what it saved?"), "{}", ui.text());

        ui.keys(key);
        ui.app.on_paste("");
        assert_eq!(typed(&ui.key(ESC)).text, expected);
    }
}

/// Letters are text here, so another key has to do it.
#[test]
fn the_engine_can_be_restarted_wherever_text_is_typed() {
    let mut ui = form();
    ui.keys("Pay");
    tick(&mut ui, 1);
    ui.app.on_disconnect();
    let text = "The engine stopped. Press Ctrl+r to restart it.";
    assert_eq!(ui.bottom().trim(), text);
    // It isn't a command and text at once.
    assert_eq!(ui.keys("r"), []);
    assert!(ui.shows("Payr"), "{}", ui.text());
    assert_eq!(ui.ctrl('r'), [Effect::RestartEngine]);
    assert!(ui.shows("Payr"));

    // The options of a row, and a question about the story.
    for open in ["\t\t", "x"] {
        let mut ui = form();
        ui.keys("Pay");
        if open == "x" {
            ui.app.on_disconnect();
            ui.ctrl('x');
            assert!(ui.shows("Throw this story away?"));
        } else {
            ui.key(TAB);
            ui.key(TAB);
            ui.key(ENTER);
            ui.app.on_disconnect();
        }
        assert_eq!(ui.bottom().trim(), text, "{open}");
        assert_eq!(ui.ctrl('r'), [Effect::RestartEngine], "{open}");
        ui.app.on_message(same_version());
        assert!(ui.shows("Pay"), "{}", ui.text());
    }

    for prompt in [":", "/"] {
        let mut ui = Ui::demo();
        ui.keys(prompt);
        ui.keys("ag");
        ui.app.on_disconnect();
        assert_eq!(ui.ctrl('r'), [Effect::RestartEngine], "{prompt}");
        assert!(ui.text().contains(&format!("{prompt}ag")), "{}", ui.text());
    }

    // Elsewhere both work.
    let mut ui = Ui::demo();
    ui.app.on_disconnect();
    assert!(ui.bottom().contains("Press r to restart it."));
    assert_eq!(ui.ctrl('r'), [Effect::RestartEngine]);
    // Nothing to restart.
    assert_eq!(Ui::demo().ctrl('r'), []);
}

#[test]
fn an_unclear_story_says_how_long_the_search_lasts() {
    for (seconds, text) in [
        (
            Some(110),
            "cruisectl is still looking for this story, for 2 more minutes at most.",
        ),
        (
            Some(40),
            "cruisectl is still looking for this story, for 1 more minute at most.",
        ),
        (
            None,
            "cruisectl looks for this story again as soon as Jira answers.",
        ),
        (
            Some(-5),
            "cruisectl looks for this story again as soon as Jira answers.",
        ),
    ] {
        for (screen, sprint) in [("backlog", None), ("board", Some(42))] {
            let mut ui = Ui::demo();
            ui.command(&format!(":{screen}"));
            let mut data = unsaved(&[(7, sprint, UnsavedStage::Unclear)]);
            let until = seconds.map(|x| now() + jiff::SignedDuration::from_secs(x));
            data.unsaved[0].sought_until = until;
            ui.app.on_message(ToUi::Snapshot(Box::new(data)));
            ui.keys("G");

            assert_eq!(ui.key(ENTER), []);

            assert_eq!(ui.bottom().trim(), text, "{screen}");
            assert!(ui.shows("Look for it again"), "{}", ui.text());
        }
    }
}

#[test]
fn the_question_about_a_found_text_shows_how_it_starts() {
    let ui = found_with("\n## Goal\n\nPay by card\nat the till\nand more\n");
    for line in ["## Goal", "Pay by card", "at the till", "…"] {
        assert!(ui.shows(line), "{line}: {}", ui.text());
    }
    assert!(!ui.shows("and more"));

    let ui = found_with(" \n");
    assert!(ui.shows("It is empty."), "{}", ui.text());

    let mut ui = form();
    ui.key(TAB);
    ui.key(ENTER);
    ui.app.on_edited(Edited {
        why: Some("vi ended with an error, so the text is as before.".into()),
        ..edited("")
    });
    assert!(ui.shows("It is empty."), "{}", ui.text());
}

/// The question about running sessions would be behind the form, one for each press.
#[test]
fn a_restart_from_the_form_asks_once_about_running_sessions() {
    // The sessions of a demo are made up.
    let mut ui = Ui::real();
    ui.command(":backlog");
    let (ask, _) = asked(&ui.keys("w"));
    answer(&mut ui, ask, StoryAnswer::Page(Box::new(page())));
    ui.keys("Pay");
    ui.app.on_message(welcome(
        cruisectl::protocol::PROTOCOL + 1,
        env!("CARGO_PKG_VERSION"),
        1,
    ));

    assert_eq!(ui.ctrl('r'), []);
    assert_eq!(ui.ctrl('r'), []);

    assert!(
        ui.shows("1 session is running and will end."),
        "{}",
        ui.text()
    );
    ui.keys("n");
    assert!(ui.shows("Pay") && !ui.shows("Restart it?"), "{}", ui.text());
    ui.ctrl('r');
    assert_eq!(ui.keys("y"), [Effect::RestartEngine]);
    assert!(ui.shows("Pay"));
}
