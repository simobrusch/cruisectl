//! `:ai`: stories that an AI writes.

use cruisectl::domain::{
    AiNote, AiRequest, AiResult, AiStory, AiTarget, StoryAnswer, StoryKey, StoryRequest,
    UnsavedStage,
};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use uuid::Uuid;

use super::new_story_support::*;
use super::support::*;

const WHY: &str = "There is a very similar story: PAY-128 “Pay by card”.";

/// The ID of the draft that the window has chosen.
fn note_in(request: &StoryRequest) -> Uuid {
    match request {
        StoryRequest::Ai(AiRequest::Write { notes, .. }) => notes[0].id,
        other => panic!("a note, not {other:?}"),
    }
}

fn write(id: Uuid, note: &str, is_other_way: bool, agreed: Option<AiTarget>) -> StoryRequest {
    StoryRequest::Ai(AiRequest::Write {
        notes: vec![AiNote {
            id,
            text: note.into(),
            epic: None,
        }],
        is_other_way,
        agreed,
    })
}

fn target() -> AiTarget {
    AiTarget {
        program: "claude".into(),
        provider: None,
        services: Vec::new(),
    }
}

fn question() -> StoryAnswer {
    let question = "May Claude Code write stories for PAY? It gets your note, your template, and \
                    titles and texts of stories from Jira. They go to: Anthropic, or the service \
                    you logged in to.\nIf you logged in to a server of your own, your text goes \
                    there.";
    StoryAnswer::NeedsAiConsent {
        question: question.into(),
        target: Box::new(target()),
        unsaved: Vec::new(),
    }
}

fn made(names: &[&str]) -> StoryAnswer {
    let story = |(id, name): (u128, &&str)| AiStory {
        id: Uuid::from_u128(id),
        key: StoryKey((*name).into()),
    };
    StoryAnswer::AiEnded(AiResult {
        made: (1..).zip(names).map(story).collect(),
        text: format!("Created {}, written by Claude Code.", names.join(", ")),
        is_ok: true,
        unsaved: Vec::new(),
    })
}

fn back(id: u128, confirmed: bool) -> StoryRequest {
    StoryRequest::Ai(AiRequest::TakeBack {
        id: Uuid::from_u128(id),
        confirmed,
    })
}

#[test]
fn the_note_goes_to_the_engine_at_once() {
    let mut ui = Ui::demo();
    let (_, request) = asked(&ui.command(":ai  pay by  invoice "));
    assert_eq!(
        request,
        write(note_in(&request), "pay by  invoice", false, None)
    );
    assert!(ui.shows("Your note goes to the AI."));
    let (_, request) = asked(&ui.command(":ai! refunds"));
    assert_eq!(request, write(note_in(&request), "refunds", true, None));
}

#[test]
fn a_yes_sends_the_same_note_with_the_target() {
    let mut ui = Ui::demo();
    let (ask, first) = asked(&ui.command(":ai pay by invoice"));

    answer(&mut ui, ask, question());

    assert!(ui.shows("May Claude Code write stories for PAY?"));
    let (_, request) = asked(&ui.keys("y"));
    // The same draft, not a second one.
    let id = note_in(&first);
    assert_eq!(request, write(id, "pay by invoice", false, Some(target())));
}

#[test]
fn after_a_no_nothing_goes_out_and_the_note_is_a_draft() {
    let mut ui = Ui::demo();
    let (ask, _) = asked(&ui.command(":ai pay by invoice"));
    answer(&mut ui, ask, question());

    assert_eq!(ui.keys("n"), []);

    assert!(ui.shows("Nothing was sent. Your note is a draft in :backlog."));
    ui.keys(":");
    ui.key(crossterm::event::KeyCode::Up);
    assert!(ui.shows(":ai pay by invoice"));
}

#[test]
fn u_takes_back_what_the_ai_made_last() {
    let mut ui = Ui::demo();
    let (ask, _) = asked(&ui.command(":ai pay by invoice"));
    answer(&mut ui, ask, made(&["PAY-201", "PAY-202"]));
    assert!(
        ui.shows("Created PAY-201, PAY-202, written by Claude Code. u takes the last one back.")
    );

    let (ask, request) = asked(&ui.keys("u"));
    assert_eq!(request, back(2, false));
    let text = "Delete PAY-202 from Jira? Its text is gone then.";
    answer(&mut ui, ask, StoryAnswer::NeedsConfirmation(text.into()));
    assert!(ui.shows("Delete PAY-202 from Jira?"));
    let (ask, request) = asked(&ui.keys("y"));
    assert_eq!(request, back(2, true));
    answer(
        &mut ui,
        ask,
        StoryAnswer::Done("PAY-202 is deleted.".into()),
    );
    assert!(ui.shows("PAY-202 is deleted."));

    let (_, request) = asked(&ui.keys("u"));
    assert_eq!(request, back(1, false));
}

#[test]
fn after_another_action_u_is_about_that() {
    let mut ui = Ui::demo();
    ui.command(":board");
    let (ask, _) = asked(&ui.command(":ai pay by invoice"));
    answer(&mut ui, ask, made(&["PAY-201"]));
    assert_eq!(ui.keys("L").len(), 1);
    ui.app.on_message(can_undo(1, "PAY-155 to In Progress"));

    assert_eq!(ui.keys("u"), [act(2, undo(), false)]);
}

#[test]
fn an_ai_that_writes_can_be_stopped_from_its_card() {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    let stage = UnsavedStage::AiWrites("Claude Code".into());
    show(&mut ui, &[(1, None, stage)]);
    ui.keys("G");

    assert_eq!(ui.key(ENTER), []);

    assert!(ui.shows("Claude Code writes this story"));
    let (_, request) = asked(&ui.keys("1"));
    let id = Uuid::from_u128(1);
    assert_eq!(request, StoryRequest::Ai(AiRequest::Stop { id }));
}

#[test]
fn a_draft_that_waits_for_the_user_opens() {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    show(&mut ui, &[(1, None, UnsavedStage::AiStopped(WHY.into()))]);
    ui.keys("G");

    let (ask, request) = asked(&ui.key(ENTER));

    let id = Uuid::from_u128(1);
    assert_eq!(request, StoryRequest::Open { id });
    let page = cruisectl::domain::StoryPage {
        notes: vec![WHY.into(), "Your note was: Shops want cards.".into()],
        ..page()
    };
    answer(&mut ui, ask, StoryAnswer::Page(Box::new(page)));
    assert!(ui.shows("There is a very similar story"));
}

#[test]
fn a_lost_engine_says_where_the_note_is() {
    let mut ui = Ui::demo();
    let (_, request) = asked(&ui.command(":ai pay by invoice"));
    ui.app.on_message(ToUi::Bye);
    assert!(ui.shows("The engine stopped before your note was saved. Press : and then Up"));

    let mut ui = Ui::demo();
    let (_, second) = asked(&ui.command(":ai pay by invoice"));
    assert_ne!(note_in(&request), note_in(&second));
    let mut data = snapshot();
    let stage = UnsavedStage::AiWrites("Claude Code".into());
    data.unsaved = vec![cruisectl::domain::Unsaved {
        id: note_in(&second),
        ..unsaved(&[(1, None, stage)]).unsaved.remove(0)
    }];
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
    ui.app.on_message(ToUi::Bye);
    assert!(ui.shows("The engine stopped while an AI was writing. Your note is a draft"));

    let mut ui = Ui::demo();
    ui.command(":ai");
    ui.app.on_message(ToUi::Bye);
    assert!(ui.shows("The engine stopped while an AI looked for stories."));
}

fn is_undo(effects: &[Effect]) -> bool {
    matches!(effects, [Effect::Send(ToEngine::Act { action, .. })] if *action == undo())
}

/// PAY-201 was just made, and `u` was pressed.
fn asked_back(ui: &mut Ui) -> u64 {
    ui.app.on_message(can_undo(0, "PAY-155 to In Progress"));
    let (ask, _) = asked(&ui.command(":ai pay by invoice"));
    answer(ui, ask, made(&["PAY-201"]));
    asked(&ui.keys("u")).0
}

#[test]
fn after_a_no_u_means_again_what_it_always_does() {
    let mut ui = Ui::demo();
    let ask = asked_back(&mut ui);
    let text = "Delete PAY-201 from Jira? Its text is gone then.";
    answer(&mut ui, ask, StoryAnswer::NeedsConfirmation(text.into()));
    assert_eq!(ui.keys("n"), []);
    assert!(is_undo(&ui.keys("u")));
}

#[test]
fn a_story_that_stays_is_offered_no_more_but_a_failed_try_is() {
    let mut ui = Ui::demo();
    let ask = asked_back(&mut ui);
    answer(&mut ui, ask, StoryAnswer::Failed("You're offline.".into()));
    let (ask, request) = asked(&ui.keys("u"));
    assert_eq!(request, back(1, false));

    let why = "Somebody has changed PAY-201 since it was created, so it stays.";
    answer(&mut ui, ask, StoryAnswer::Stays(why.into()));
    assert!(ui.shows("Somebody has changed PAY-201"));
    assert!(is_undo(&ui.keys("u")));
}

/// The second request ends as a draft, and the first story can still go.
#[test]
fn a_story_of_an_earlier_request_can_be_taken_back_too() {
    let mut ui = Ui::demo();
    let (first, _) = asked(&ui.command(":ai pay by invoice"));
    let (second, _) = asked(&ui.command(":ai refunds"));
    answer(&mut ui, first, made(&["PAY-201"]));
    let draft = StoryAnswer::AiEnded(AiResult {
        made: Vec::new(),
        text: "Not created. No. It's a draft in :backlog.".into(),
        is_ok: false,
        unsaved: Vec::new(),
    });
    answer(&mut ui, second, draft);
    let (_, request) = asked(&ui.keys("u"));
    assert_eq!(request, back(1, false));

    // The newest one first.
    let mut ui = Ui::demo();
    let (first, _) = asked(&ui.command(":ai pay by invoice"));
    answer(&mut ui, first, made(&["PAY-201"]));
    let (second, _) = asked(&ui.command(":ai refunds"));
    let newer = StoryAnswer::AiEnded(AiResult {
        made: vec![AiStory {
            id: Uuid::from_u128(5),
            key: StoryKey("PAY-202".into()),
        }],
        text: "Created PAY-202.".into(),
        is_ok: true,
        unsaved: Vec::new(),
    });
    answer(&mut ui, second, newer);
    let (ask, request) = asked(&ui.keys("u"));
    assert_eq!(request, back(5, false));
    let gone = StoryAnswer::Done("PAY-202 is deleted.".into());
    answer(&mut ui, ask, gone);
    assert_eq!(asked(&ui.keys("u")).1, back(1, false));
}

#[test]
fn how_it_looks() {
    for size in SIZES {
        let name = |what: &str| format!("ai_{what}_{}x{}", size.0, size.1);
        let mut ui = Ui::demo();
        ui.size = size;
        ui.command(":backlog");
        let stages = [
            (1, None, UnsavedStage::AiWrites("Claude Code".into())),
            (2, None, UnsavedStage::AiStopped(WHY.into())),
        ];
        show(&mut ui, &stages);
        ui.keys("G");
        insta::assert_snapshot!(name("cards"), ui.text());
        let (ask, _) = asked(&ui.command(":ai pay by invoice"));
        answer(&mut ui, ask, question());
        insta::assert_snapshot!(name("consent"), ui.text());
        ui.keys("n");
        let (ask, _) = asked(&ui.command(":ai pay by invoice"));
        answer(&mut ui, ask, made(&["PAY-201"]));
        insta::assert_snapshot!(name("done"), ui.text());
    }
}
