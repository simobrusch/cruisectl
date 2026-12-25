//! `:ai` without a note: the stories that an AI suggests.

use cruisectl::domain::{
    AiIdea, AiIdeas, AiNote, AiRequest, AiResult, AiTarget, JiraAccount, StoryAnswer, StoryKey,
    StoryRequest, Unsaved, UnsavedStage,
};
use cruisectl::protocol::ToUi;
use cruisectl::ui::app::Effect;

use super::new_story_support::*;
use super::support::*;

fn idea(title: &str, similar: Option<&str>, questions: &[&str]) -> AiIdea {
    AiIdea {
        title: title.into(),
        benefit: "Companies can buy without a card.".into(),
        gap: "All ways to pay are for people with a card or a wallet.".into(),
        nearest: Some(StoryKey("PAY-128".into())),
        similar: similar.map(String::from),
        questions: questions.iter().map(|text| (*text).into()).collect(),
    }
}

fn epic() -> StoryKey {
    StoryKey("PAY-100".into())
}

/// The box with three suggestions over the backlog.
fn suggested() -> Ui {
    suggested_with(true, None)
}

fn suggested_with(creates: bool, remark: Option<&str>) -> Ui {
    let ideas = vec![
        idea("Pay by invoice", None, &["Which customers?", "How long?"]),
        idea("Refund in parts", Some("PAY-133 Refund a part"), &[]),
        idea("Show the fee", None, &[]),
    ];
    let ideas = AiIdeas {
        epic: Some(epic()),
        ideas,
        creates,
        remark: remark.map(String::from),
    };
    showing(ideas)
}

fn showing(ideas: AiIdeas) -> Ui {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    let (ask, _) = asked(&ui.command(":ai"));
    answer(&mut ui, ask, StoryAnswer::Ideas(ideas));
    ui
}

fn notes(effects: &[Effect]) -> Vec<AiNote> {
    match asked(effects).1 {
        StoryRequest::Ai(AiRequest::Write { notes, .. }) => notes,
        other => panic!("notes, not {other:?}"),
    }
}

#[test]
fn it_looks_in_the_epic_under_the_cursor_and_can_be_stopped() {
    let mut ui = Ui::demo();
    let mut data = snapshot();
    for story in &mut data.stories {
        story.epic = Some(epic());
    }
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    ui.command(":backlog");
    let (_, request) = asked(&ui.command(":ai"));
    let StoryRequest::Ai(AiRequest::Suggest {
        id,
        epic: asked_for,
        agreed,
    }) = request
    else {
        panic!("a search")
    };
    assert_eq!((asked_for, agreed), (Some(epic()), None));
    assert!(ui.shows("AI looks for stories"));

    let (_, request) = asked(&ui.command(":ai"));
    assert_eq!(request, StoryRequest::Ai(AiRequest::Stop { id }));
}

#[test]
fn only_the_picked_ones_are_written() {
    let mut ui = suggested();
    ui.keys("vjjv");

    let notes = notes(&ui.key(ENTER));

    let titles: Vec<_> = notes.iter().map(|x| x.text.lines().next()).collect();
    assert_eq!(titles, [Some("Pay by invoice"), Some("Show the fee")]);
    assert!(notes.iter().all(|note| note.epic == Some(epic())));
}

/// The snapshot in which these drafts are.
fn saved(notes: &[AiNote]) -> ToUi {
    let stage = UnsavedStage::AiWrites("An AI".into());
    let card = |note: &AiNote| Unsaved {
        id: note.id,
        ..unsaved(&[(1, None, stage.clone())]).unsaved.remove(0)
    };
    let mut data = snapshot();
    data.unsaved = notes.iter().map(card).collect();
    ToUi::Snapshot(Box::new(data))
}

#[test]
fn the_box_stays_until_the_picks_are_drafts() {
    let mut ui = suggested();
    let notes = notes(&ui.key(ENTER));
    assert!(ui.shows("One moment, until your picks are saved..."));
    // Nothing is asked for twice.
    assert_eq!((ui.key(ENTER), ui.keys("x")), (vec![], vec![]));
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot())));
    assert!(ui.shows("The AI suggests"));

    ui.app.on_message(saved(&notes));

    assert!(!ui.shows("The AI suggests"));
}

#[test]
fn picks_and_answers_survive_a_failure_and_a_lost_engine() {
    let mut ui = suggested();
    ui.keys("a");
    ui.keys("Only companies");
    ui.key(ENTER);
    ui.key(ESC);
    ui.keys("v");
    let (ask, first) = asked(&ui.key(ENTER));
    answer(&mut ui, ask, StoryAnswer::Failed("No.".into()));
    assert!(ui.shows("Which customers? Only companies"));

    let (_, second) = asked(&ui.key(ENTER));
    assert_eq!(first, second, "the same draft, not another one");
    ui.app.on_message(ToUi::Bye);
    assert!(ui.shows("The engine stopped before these picks were saved."));
    assert_eq!(ui.key(ENTER), []);
    assert!(ui.shows("Which customers? Only companies"));
}

#[test]
fn a_question_before_the_writing_takes_the_place_of_the_box() {
    let mut ui = suggested();
    ui.keys("vjv");
    let (ask, _) = asked(&ui.key(ENTER));
    let target = AiTarget {
        program: "claude".into(),
        provider: None,
        services: Vec::new(),
    };
    let question = "May Claude Code write stories for PAY?".into();
    answer(
        &mut ui,
        ask,
        StoryAnswer::NeedsAiConsent {
            question,
            target: Box::new(target),
            unsaved: Vec::new(),
        },
    );
    assert!(!ui.shows("The AI suggests"));

    ui.keys("n");

    assert!(ui.shows("Nothing was sent. Your notes are drafts in :backlog."));
    // It isn't behind the question either.
    assert!(!ui.shows("The AI suggests"));
}

/// The engine saves one after the other, and it can end between them.
#[test]
fn a_pick_that_isnt_on_disk_stays_with_its_answers() {
    let mut ui = suggested();
    ui.keys("a");
    ui.keys("Only companies");
    ui.key(ENTER);
    ui.key(ESC);
    ui.keys("vjv");
    let (_, request) = asked(&ui.key(ENTER));
    let StoryRequest::Ai(AiRequest::Write { notes, .. }) = request else {
        panic!("notes")
    };
    let ToUi::Snapshot(mut data) = saved(&notes) else {
        panic!("a snapshot")
    };
    // Its card is there already, but not its file.
    data.unsaved[0].is_on_disk = false;

    ui.app.on_message(ToUi::Snapshot(data));
    assert!(ui.shows("[x] Pay by invoice") && !ui.shows("Refund in parts"));
    ui.app.on_message(ToUi::Bye);

    assert!(ui.shows("The engine stopped before these picks were saved."));
    assert!(ui.shows("Which customers? Only companies"));
}

fn refused(unsaved: &[&AiNote]) -> StoryAnswer {
    StoryAnswer::AiEnded(AiResult {
        made: Vec::new(),
        text: "The engine is stopping.".into(),
        is_ok: false,
        unsaved: unsaved.iter().map(|note| note.id).collect(),
    })
}

#[test]
fn an_end_without_a_draft_leaves_the_picks_in_the_box() {
    let mut ui = suggested();
    ui.keys("vjv");
    let (ask, request) = asked(&ui.key(ENTER));
    let StoryRequest::Ai(AiRequest::Write { notes, .. }) = &request else {
        panic!("notes")
    };
    answer(&mut ui, ask, refused(&[&notes[0], &notes[1]]));
    assert!(ui.shows("[x] Pay by invoice") && ui.shows("[x] Refund in parts"));

    // Now the first one is saved, and the second one isn't.
    let (ask, again) = asked(&ui.key(ENTER));
    assert_eq!(request, again);
    answer(&mut ui, ask, refused(&[&notes[1]]));
    assert!(!ui.shows("] Pay by invoice") && ui.shows("[x] Refund in parts"));

    let (ask, _) = asked(&ui.key(ENTER));
    answer(&mut ui, ask, refused(&[]));
    assert!(!ui.shows("The AI suggests"));
}

/// The question is only about those that are drafts.
#[test]
fn a_question_leaves_an_unsaved_pick_in_the_box() {
    let mut ui = suggested();
    ui.keys("vjv");
    let (ask, request) = asked(&ui.key(ENTER));
    let StoryRequest::Ai(AiRequest::Write { notes, .. }) = request else {
        panic!("notes")
    };
    let target = AiTarget {
        program: "claude".into(),
        provider: None,
        services: Vec::new(),
    };
    let question = "May Claude Code write stories for PAY?".into();
    let unsaved = vec![notes[1].id];
    let consent = StoryAnswer::NeedsAiConsent {
        question,
        target: Box::new(target),
        unsaved,
    };
    answer(&mut ui, ask, consent);
    assert!(ui.shows("Some picks couldn't be saved. They are still in the box."));

    let (_, request) = asked(&ui.keys("y"));

    let StoryRequest::Ai(AiRequest::Write { notes: sent, .. }) = request else {
        panic!("notes")
    };
    assert_eq!(sent, [notes[0].clone()]);
    assert!(ui.shows("[x] Refund in parts") && !ui.shows("] Pay by invoice"));
}

/// They are about stories that the other account doesn't have.
#[test]
fn suggestions_go_when_the_account_changes() {
    let mut ui = suggested();
    let mut data = snapshot();
    data.account = Some(JiraAccount {
        site: "other.atlassian.net".into(),
        email: "alex@example.com".into(),
        board: 1,
    });
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    assert!(!ui.shows("The AI suggests"));
}

#[test]
fn the_box_says_when_only_drafts_are_written_and_what_was_not_compared() {
    let remark = "The backlog couldn't be read.";
    let ui = suggested_with(false, Some(remark));
    assert!(ui.shows("Enter Write a draft") && ui.shows(remark));
}

#[test]
fn without_a_pick_it_is_the_one_under_the_cursor() {
    let mut ui = suggested();
    ui.keys("j");
    let notes = notes(&ui.key(ENTER));
    assert_eq!(notes.len(), 1);
    assert!(notes[0].text.starts_with("Refund in parts\n"));
}

#[test]
fn an_answer_goes_into_the_note_and_a_skipped_question_stays_open() {
    let mut ui = suggested();
    ui.keys("a");
    assert!(ui.shows("Which customers?"));
    ui.keys("Only companies");
    ui.key(ENTER);
    assert!(ui.shows("How long?"));
    ui.key(ESC);

    let notes = notes(&ui.key(ENTER));

    let text = &notes[0].text;
    assert!(text.contains("Which customers? Only companies\n"), "{text}");
    assert!(text.ends_with("How long? (?)"), "{text}");
}

#[test]
fn a_rejected_one_goes_and_esc_creates_nothing() {
    let mut ui = suggested();
    let (_, request) = asked(&ui.keys("x"));
    let title = "Pay by invoice".into();
    assert_eq!(request, StoryRequest::Ai(AiRequest::Reject { title }));
    assert!(!ui.shows("[ ] Pay by invoice"));
    assert_eq!(ui.key(ESC), []);
    assert!(!ui.shows("The AI suggests"));
}

#[test]
fn u_brings_the_rejected_one_back() {
    let mut ui = suggested();
    let (ask, _) = asked(&ui.keys("x"));
    answer(&mut ui, ask, StoryAnswer::Done(String::new()));
    assert!(ui.shows("“Pay by invoice” won't be suggested again. u brings it back."));

    let (_, request) = asked(&ui.keys("u"));

    let title = "Pay by invoice".into();
    assert_eq!(request, StoryRequest::Ai(AiRequest::Restore { title }));
    assert!(ui.shows("[ ] Pay by invoice"));
    assert_eq!(ui.keys("u"), []);

    ui.keys("xxx");
    assert!(ui.shows("No suggestion is left."));
    assert_eq!((ui.keys("x"), ui.key(ENTER)), (vec![], vec![]));
    ui.keys("u");
    assert!(ui.shows("[ ] Show the fee"));

    ui.keys("x");
    ui.key(ESC);
    assert!(!ui.shows("u brings it back"));
}

/// The box came up while the user pressed keys for something else.
#[test]
fn a_key_in_the_first_moment_creates_nothing() {
    let mut ui = suggested();
    assert_eq!(ui.key_after(50, ENTER), []);
    assert!(ui.shows("The AI suggests"));
}

#[test]
fn each_row_of_a_similar_story_has_a_bar() {
    let similar = format!("PAY-1 {}Nothing is similar.", "word ".repeat(20));
    let ui = showing(AiIdeas {
        epic: None,
        ideas: vec![idea("Pay by invoice", Some(&similar), &[])],
        creates: true,
        remark: None,
    });
    let shown = ui.text();
    let rows: Vec<&str> = shown.lines().filter(|x| x.contains("word")).collect();
    assert!(rows.len() > 1, "{shown}");
    assert!(rows.iter().all(|row| row.contains("│ │ ")), "{shown}");
}

#[test]
fn how_it_looks() {
    for size in SIZES {
        let mut ui = suggested();
        ui.size = size;
        ui.keys("v");
        insta::assert_snapshot!(format!("ai_ideas_{}x{}", size.0, size.1), ui.text());
        ui.keys("j");
        insta::assert_snapshot!(format!("ai_ideas_similar_{}x{}", size.0, size.1), ui.text());
        ui.keys("ka");
        insta::assert_snapshot!(
            format!("ai_ideas_question_{}x{}", size.0, size.1),
            ui.text()
        );
    }
}
