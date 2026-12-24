//! Several tries with the same note.

use super::support::*;
use super::*;
use crate::ai::{Login, Program, Status};

pub(super) fn log_out(a: &Author) {
    for program in [Program::Claude, Program::Copilot, Program::OpenCode] {
        a.ai.is(Status {
            login: Login::No,
            ..ready(program)
        });
    }
}

pub(super) fn log_in(a: &Author) {
    a.ai.statuses.lock().expect("lock").clear();
}

/// The usual way: not logged in, log in, and the same line again.
#[tokio::test(start_paused = true)]
async fn a_new_try_takes_the_place_of_the_old_ones() {
    let a = author().await;
    log_out(&a);
    for _ in 0..3 {
        let result = ended(a.ask(write(NOTE)).await);
        assert!(result.made.is_empty(), "{}", result.text);
        assert_eq!((a.w.on_disk().len(), a.w.unsaved().len()), (1, 1));
    }
    log_in(&a);

    let result = ended(a.ask(write(NOTE)).await);

    assert_eq!(keys(&result.made), ["PAY-201"], "{}", result.text);
    assert_eq!(a.w.on_disk(), []);
}

/// Without Jira, nobody knows the project yet.
#[tokio::test(start_paused = true)]
async fn that_also_works_while_jira_is_away() {
    let a = author().await;
    a.w.t.fake.fail_forms(true);
    ended(a.ask(write(NOTE)).await);
    ended(a.ask(write(NOTE)).await);
    assert_eq!(a.w.texts(), [NOTE]);
    a.w.t.fake.fail_forms(false);

    let result = ended(a.ask(write(NOTE)).await);

    assert_eq!(keys(&result.made), ["PAY-201"], "{}", result.text);
    assert_eq!(a.w.on_disk(), []);
}

/// It has words that are nowhere else.
#[tokio::test(start_paused = true)]
async fn a_draft_that_the_user_changed_stays_and_is_named() {
    let a = author().await;
    log_out(&a);
    ended(a.ask(write(NOTE)).await);
    let mut window = Window::open(&a.w, a.ids()[0]).await;
    window.page.input.text += "\nAnd by the end of May.";
    a.w.ask(window.keep()).await;
    let changed = a.w.texts();
    log_in(&a);

    let result = ended(a.ask(write(NOTE)).await);

    let why = "was made from the same note.";
    assert!(result.text.contains(why), "{}", result.text);
    assert_eq!(a.w.count("create"), 0);
    assert!(a.w.texts().contains(&changed[0]));
    assert_eq!(a.w.on_disk().len(), 2);
}

/// So does one with another work type, note or epic.
#[tokio::test(start_paused = true)]
async fn drafts_for_something_else_stay() {
    let a = author().await;
    log_out(&a);
    ended(a.ask(write(NOTE)).await);
    let mut window = Window::open(&a.w, a.ids()[0]).await;
    let kind = StoryRequest::Kind {
        id: window.page.id,
        typing: window.typing(),
        input: window.page.input.clone(),
        kind: "Task".into(),
    };
    let StoryAnswer::Page(page) = a.w.ask(kind).await else {
        panic!("a page")
    };
    window.page = *page;
    a.w.ask(window.keep()).await;
    ended(a.ask(write("Refunds in parts")).await);
    let epic = a.w.t.now().stories[0].key.clone();
    ended(a.ask(super::known::with_epic(write(NOTE), &epic)).await);
    assert_eq!(a.w.on_disk().len(), 3);

    ended(a.ask(write(NOTE)).await);

    assert_eq!(a.w.on_disk().len(), 4);
}

/// Two windows: the draft of the one is written while the other one asks.
#[tokio::test(start_paused = true)]
async fn a_draft_at_work_stays() {
    let a = author().await;
    a.ai.take(5);
    let first = a.start(write(NOTE)).await;
    let second = ended(a.ask(write(NOTE)).await);
    let first = ended(first.await.expect("no panic"));
    assert_eq!(keys(&first.made), ["PAY-201"]);
    assert!(second.text.contains("PAY-201"), "{}", second.text);
}

/// The user changed the draft of the first try, and later the second try became
/// a story.
#[tokio::test(start_paused = true)]
async fn the_form_names_the_story_of_the_same_note() {
    let a = author().await;
    log_out(&a);
    ended(a.ask(write(NOTE)).await);
    let old = a.ids()[0];
    let mut window = Window::open(&a.w, old).await;
    window.page.input.title = "By invoice, please".into();
    window.page.input.text = AI_TEXT.into();
    a.w.ask(window.keep()).await;
    log_in(&a);
    ended(a.ask(write(NOTE)).await);
    let ids = a.ids();
    let new = ids.iter().find(|id| **id != old).expect("a second draft");
    let mut second = Window::open(&a.w, *new).await;
    let answer = a.w.ask(second.send(true, true)).await;
    assert_eq!(answer, done("Created PAY-201."));

    let answer = a.w.ask(window.send(false, true)).await;

    let StoryAnswer::NeedsAgreement(why) = &answer else {
        panic!("a question, not {answer:?}")
    };
    let made = "PAY-201 “Pay by invoice” was made from the same note.";
    assert!(why.iter().any(|why| why == made), "{why:?}");
    let answer = a.w.ask(window.send(true, true)).await;
    assert_eq!(answer, done("Created PAY-202."));
}

/// The engine doesn't know what is typed in a form until that is saved.
#[tokio::test(start_paused = true)]
async fn the_text_of_an_open_form_survives_a_new_try() {
    let a = author().await;
    log_out(&a);
    ended(a.ask(write(NOTE)).await);
    let mut window = Window::open(&a.w, a.ids()[0]).await;
    window.page.input.text = "My own words".into();
    log_in(&a);
    ended(a.ask(write(NOTE)).await);

    let answer = a.w.ask(window.keep()).await;

    window.hear(&answer);
    assert_eq!(a.w.texts(), ["My own words"]);
    let answer = a.w.ask(window.send(false, true)).await;
    assert!(
        matches!(answer, StoryAnswer::NeedsAgreement(_)),
        "{answer:?}"
    );
    assert_eq!(a.w.count("create"), 1);
}

/// The engine has to say which notes only the window has.
#[tokio::test(start_paused = true)]
async fn an_ending_engine_takes_no_note() {
    let a = author().await;
    a.w.t.engine.lock().new_stories.end_ai();
    let request = write_all(&[NOTE, "Refunds in parts"]);
    let AiRequest::Write { notes, .. } = &request else {
        panic!("notes")
    };
    let ids: Vec<_> = notes.iter().map(|note| note.id).collect();

    let result = ended(a.ask(request).await);

    assert_eq!((result.unsaved, a.w.on_disk().len()), (ids, 0));
}

/// The disk takes the first one, and is too slow for the second one.
#[tokio::test(start_paused = true)]
async fn a_note_that_couldnt_be_saved_is_named() {
    let a = author_with("").await;
    let request = write_all(&[NOTE, "Refunds in parts"]);
    let AiRequest::Write { notes, .. } = &request else {
        panic!("notes")
    };
    let (first, second) = (notes[0].id, notes[1].id);
    a.held.store(2, Ordering::SeqCst);

    let task = a.begin(request.clone());
    // Whether it is on disk, and whether its save took too long.
    let saves = |id| {
        let state = a.w.t.engine.lock();
        let mut open = state.new_stories.open.iter();
        let entry = open.find(|entry| entry.draft.id == id);
        entry.map(|entry| (entry.draft.is_on_disk(), entry.late.is_some()))
    };
    while saves(second) != Some((false, true)) {
        // While a save waits, time stands still unless it is moved on.
        if saves(first) == Some((true, false)) {
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        tokio::task::yield_now().await;
    }
    a.held.store(0, Ordering::SeqCst);
    let answer = task.await.expect("no panic");

    let StoryAnswer::NeedsAiConsent { unsaved, .. } = answer else {
        panic!("a question, not {answer:?}")
    };
    assert_eq!(unsaved, [second]);

    // The same picks again.
    let StoryAnswer::NeedsAiConsent { unsaved, .. } = a.ask(request).await else {
        panic!("a question")
    };
    assert_eq!((unsaved, a.w.on_disk().len()), (Vec::new(), 2));
}
