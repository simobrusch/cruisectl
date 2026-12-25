//! New stories, from the first letter until Jira has them.

mod after_creating;
mod ai;
mod drafts;
mod found;
mod protections;
pub mod support;
pub mod thrown;
mod windows;

use std::sync::atomic::{AtomicI64, Ordering};

use super::fake::{after, failing};
use super::*;
use uuid::Uuid;

use crate::domain::{
    JiraAccount, StoryAnswer, StoryInput, StoryPage, StoryRequest, Typing, Unsaved, UnsavedStage,
};
use crate::engine::Desk;
use crate::paths::{Folders, Paths, Profile};
use crate::story_draft::DraftStore;

use self::support::done;
pub(super) use self::support::drafts;
use self::support::*;

#[tokio::test(start_paused = true)]
async fn the_card_shows_before_jira_answers() {
    let w = writer().await;
    w.t.fake.on_create(after(3));
    let page = w.written(Some(43)).await;
    let engine = w.t.engine.clone();
    let request = send(&page);

    let sending = tokio::spawn(async move { engine.new_story(None, request).await });
    while w.count("create") == 0 {
        wait_ms(10).await;
    }

    let [card] = &w.unsaved()[..] else {
        panic!("one card")
    };
    assert_eq!((&*card.title, card.sprint), (TITLE, Some(43)));
    assert_eq!(card.stage, UnsavedStage::Saving);
    assert!(!w.is_on_board());

    let answer = sending.await.expect("no panic");
    assert_eq!(answer, done("Created PAY-201."));
    assert_eq!(w.stages(), []);
    assert_eq!(w.t.story("PAY-201").sprint, Some(43));
    assert_eq!(w.on_disk(), []);
    let log = &w.t.now().log[0];
    assert_eq!((&*log.what, &*log.result), ("create a story", "ok"));
    assert_eq!(log.target.as_deref(), Some("PAY-201"));
}

#[tokio::test(start_paused = true)]
async fn a_lost_answer_never_creates_twice() {
    for was_made in [0, 1] {
        let w = writer().await;
        w.t.fake.on_create(lost(was_made));
        w.t.fake.hide_new(true);
        let page = w.written(None).await;

        assert_eq!(w.send(&page).await, StoryAnswer::Failed(LOST.into()));
        assert_eq!(w.stages(), [UnsavedStage::Unclear]);
        // Neither of these may send it again.
        let again = w.send(&page).await;
        assert!(matches!(again, StoryAnswer::NotSent { .. }), "{again:?}");
        let anyway = w.ask(anyway(&page)).await;
        assert!(matches!(anyway, StoryAnswer::Failed(_)), "{anyway:?}");
        wait_ms(70_000).await;
        assert_eq!(w.count("find"), 4, "after 2, 5, 15 and 60 s");
        assert_eq!(w.count("create"), 1);

        w.t.fake.hide_new(false);
        let found = w.ask(StoryRequest::LookAgain { id: page.id }).await;
        if was_made == 1 {
            assert_eq!(found, done("Created PAY-201."));
            assert_eq!(w.stages(), []);
            assert!(w.is_on_board());
        } else {
            let text = "It can't be known yet whether there is a story: Jira can take two \
                        minutes to show it. cruisectl goes on looking.";
            assert_eq!(found, done(text));
        }
        assert_eq!(w.count("create"), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_story_that_no_search_found_is_sent_again_only_by_the_user() {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let page = w.written(None).await;
    w.send(&page).await;
    w.ahead.store(125, Ordering::Relaxed);

    wait_ms(3_000).await;

    assert_eq!(w.stages(), [UnsavedStage::NotFound]);
    wait_ms(600_000).await;
    assert_eq!(w.count("create"), 1);
    w.t.fake.on_create(after(0));
    let answer = w.ask(anyway(&page)).await;
    assert_eq!(answer, done("Created PAY-201."));
    let calls = w.t.fake.calls();
    let last: Vec<_> = calls.iter().filter(|x| *x != "fetch").collect();
    assert!(
        last.ends_with(&[&"find".into(), &"create Pay by card".into()]),
        "{last:?}"
    );
}

/// The first try was late, but it worked.
#[tokio::test(start_paused = true)]
async fn create_anyway_looks_once_more_before_it_sends() {
    let w = writer().await;
    w.t.fake.on_create(lost(1));
    w.t.fake.hide_new(true);
    let page = w.written(None).await;
    w.send(&page).await;
    w.ahead.store(125, Ordering::Relaxed);
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [UnsavedStage::NotFound]);
    w.t.fake.hide_new(false);

    let answer = w.ask(anyway(&page)).await;

    assert_eq!(answer, done("Created PAY-201."));
    assert_eq!(w.count("create"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_failed_sprint_step_keeps_the_story() {
    let w = writer().await;
    w.t.fake
        .on_change(failing(PortError::Refused("The sprint is locked.".into())));
    let mut page = w.written(Some(43)).await;
    page.input.estimate = Some(5.0);

    let answer = w.send(&page).await;

    let text = "PAY-201 was created, but not all of it. \
                It isn't in Sprint 43: The sprint is locked.";
    assert_eq!(answer, StoryAnswer::Failed(text.into()));
    assert_eq!(w.count("create"), 1);
    let story = w.t.story("PAY-201");
    assert_eq!((story.sprint, story.points), (None, Some(5.0)));
    assert_eq!(w.stages(), []);
    assert_eq!(w.on_disk(), []);
}

#[tokio::test(start_paused = true)]
async fn the_text_survives_a_refusal() {
    let w = writer().await;
    w.t.fake
        .on_create(failing(PortError::Refused("The title is taken.".into())));
    let page = w.written(None).await;

    let answer = w.send(&page).await;

    let why = "The title is taken.".to_string();
    let id = page.id;
    assert_eq!(
        answer,
        StoryAnswer::NotSent {
            id,
            why: why.clone()
        }
    );
    assert_eq!(w.stages(), [UnsavedStage::Refused(why.clone())]);
    let StoryAnswer::Page(open) = w.ask(StoryRequest::Open { id }).await else {
        panic!("a page")
    };
    assert_eq!(open.input, page.input);
    assert_eq!(open.notes, [why]);
    assert_eq!(w.on_disk()[0].text, "Customers ask for it.");

    w.t.fake.on_create(after(0));
    assert_eq!(w.send(&open).await, done("Created PAY-201."));
}

/// The engine ended while the answer was on its way.
#[tokio::test(start_paused = true)]
async fn the_next_start_finds_a_story_whose_answer_got_lost() {
    let w = writer().await;
    w.t.fake.on_create(lost(1));
    let page = w.written(Some(43)).await;
    w.send(&page).await;
    w.t.engine.give_up_running();

    let engine = Engine::new(w.t.fake.ports(), open_store(&w.t.dir), true);
    engine.keep_drafts(Desk::new(drafts(&w.t.dir), None)).await;
    let unsaved = || engine.subscribe().borrow().unsaved.clone();
    assert_eq!(unsaved()[0].stage, UnsavedStage::Unclear);
    wait_ms(60_000).await;

    assert_eq!(unsaved(), []);
    assert_eq!(w.count("create"), 1);
    let stories = w.t.fake.stories().await;
    let story = stories.iter().find(|story| story.title == TITLE);
    assert_eq!(story.expect("the story").sprint, Some(43));
}

#[tokio::test(start_paused = true)]
async fn a_story_for_the_active_sprint_or_with_problems_asks_first() {
    let w = writer().await;
    let mut page = w.written(Some(42)).await;
    page.input.text = "One <!-- two".into();
    let ask = |agreed, confirmed| StoryRequest::Send {
        id: page.id,
        typing: typing(&page),
        input: page.input.clone(),
        agreed,
        confirmed,
    };

    let StoryAnswer::NeedsAgreement(problems) = w.ask(ask(false, false)).await else {
        panic!("a question")
    };
    assert!(
        problems[0].starts_with("Line 1: Nothing closes the hint"),
        "{problems:?}"
    );
    let question = "This story goes into the active sprint: “Sprint 42”. The whole team sees it at \
                    once. Create it?";
    let answer = w.ask(ask(true, false)).await;
    assert_eq!(answer, StoryAnswer::NeedsConfirmation(question.into()));
    assert_eq!(w.count("create"), 0);
    assert_eq!(w.ask(ask(true, true)).await, done("Created PAY-201."));
}

#[tokio::test(start_paused = true)]
async fn what_cant_be_sent_stays_and_says_why() {
    let w = writer().await;
    let mut page = w.written(None).await;
    for (title, why) in [
        (" ", "The story needs a title."),
        ("a\nb", "The title has to be a single line."),
        (
            &*"a".repeat(256),
            "The title is too long: Jira takes 255 characters.",
        ),
    ] {
        page.input.title = title.into();
        let (id, why) = (page.id, why.into());
        assert_eq!(w.send(&page).await, StoryAnswer::NotSent { id, why });
    }
    page.input.title = TITLE.into();
    page.input.sprint = Some(9);
    let (id, why) = (page.id, "This sprint is over. Choose another one.".into());
    assert_eq!(w.send(&page).await, StoryAnswer::NotSent { id, why });

    page.input.sprint = None;
    w.t.fake.on_fetch(failing(PortError::Offline));
    w.t.engine.sync().await;
    let why = "You're offline. Nothing was changed.".into();
    assert_eq!(w.send(&page).await, StoryAnswer::NotSent { id, why });
    assert_eq!(w.count("create"), 0);
    assert_eq!(w.on_disk()[0].title, TITLE);
}
