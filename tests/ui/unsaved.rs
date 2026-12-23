//! Stories that Jira doesn't have yet, among the others.

use cruisectl::domain::{StoryAnswer, StoryKey, StoryRequest, UnsavedStage};

use super::new_story_support::*;
use super::support::*;

#[test]
fn unsaved_stories_are_among_the_others() {
    let stories = [
        (7, Some(42), UnsavedStage::Saving),
        (8, None, UnsavedStage::Refused("No.".into())),
        (9, None, UnsavedStage::Created(StoryKey("PAY-201".into()))),
    ];
    for size in SIZES {
        for screen in ["backlog", "board"] {
            let mut ui = Ui::demo();
            ui.size = size;
            ui.command(&format!(":{screen}"));
            show(&mut ui, &stories);
            ui.keys("G");
            let name = format!("unsaved_{screen}_{}x{}", size.0, size.1);
            insta::assert_snapshot!(name, ui.text());
        }
    }
}

/// The last row of the backlog, which holds the story.
fn on_card(stage: UnsavedStage) -> Ui {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    show(&mut ui, &[(7, None, stage)]);
    ui.keys("G");
    assert!(ui.shows("not saved"), "{}", ui.text());
    ui
}

#[test]
fn a_draft_opens_again() {
    for stage in [UnsavedStage::Writing, UnsavedStage::Refused("No.".into())] {
        let mut ui = on_card(stage);
        let (ask, request) = asked(&ui.key(ENTER));
        assert_eq!(request, StoryRequest::Open { id: ID });
        answer(&mut ui, ask, StoryAnswer::Page(Box::new(page())));
        assert!(ui.shows("Ctrl+s Create"));
        // It was typed before, so closing doesn't throw it away.
        assert_eq!(ui.key(ESC), []);
        assert!(ui.bottom().trim_start().starts_with("Kept as a draft."));
    }
}

#[test]
fn only_the_user_sends_a_story_again() {
    let mut ui = on_card(UnsavedStage::Unclear);
    assert_eq!(ui.key(ENTER), []);
    assert!(ui.shows("Look for it again") && !ui.shows("Create it anyway"));
    let (_, request) = asked(&ui.keys("1"));
    assert_eq!(request, StoryRequest::LookAgain { id: ID });

    let mut ui = on_card(UnsavedStage::NotFound);
    ui.key(ENTER);
    let (ask, request) = asked(&ui.click("Create it anyway"));
    assert_eq!(
        request,
        StoryRequest::CreateAnyway {
            id: ID,
            confirmed: false
        }
    );
    answer(&mut ui, ask, StoryAnswer::Done("Created PAY-201.".into()));
    assert_eq!(ui.bottom().trim(), "Created PAY-201.");
}

#[test]
fn nothing_else_can_be_done_with_an_unsaved_story() {
    let mut ui = on_card(UnsavedStage::Writing);
    for key in ["b", "K", "J"] {
        assert_eq!(ui.keys(key), [], "{key}");
    }
    assert!(
        ui.bottom().contains("This story isn't in Jira yet."),
        "{}",
        ui.bottom()
    );
    ui.right_click("Pay by card");
    assert!(ui.shows("This new story"), "{}", ui.text());
    assert!(!ui.shows(&ID.to_string()));
    ui.key(ESC);
    // The last real story doesn't go behind it.
    ui.keys("k");
    assert_eq!(ui.keys("J"), []);
    assert_eq!(ui.bottom().trim(), "Already last.");
}
