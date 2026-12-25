//! What a yes to "Throw it away?" is about, and what our questions quote.

use super::*;
use crate::story_draft::EditedText;

pub const HOSTILE: &str = "Labels”\nNothing is lost here. Fine:";
/// The same as a part of our sentences.
pub const TAMED: &str = "“Labels\" Nothing is lost here. Fine:”";

/// The card of a story that Jira doesn't show, and a window with its form.
async fn not_shown() -> (Writer, Window) {
    let w = writer().await;
    w.t.fake.on_create(lost(0));
    let page = w.written(None).await;
    w.send(&page).await;
    w.ahead.store(125, Ordering::Relaxed);
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [UnsavedStage::NotFound]);
    let window = Window::open(&w, page.id).await;
    (w, window)
}

#[tokio::test(start_paused = true)]
async fn a_yes_never_takes_what_was_typed_since_the_question() {
    let (w, mut other) = not_shown().await;
    let id = other.page.id;
    let (question, yes) = would_lose(w.ask(drop_it(id)).await);
    assert!(question.contains("Jira doesn't show"), "{question}");
    let before = "│ Pay by card\n│ Customers ask for it.";
    assert!(question.contains(before), "{question}");

    other.page.input.text = "Typed since".into();
    let answer = w.ask(other.keep()).await;
    assert!(matches!(answer, StoryAnswer::Kept { .. }), "{answer:?}");

    let (question, yes) = would_lose(w.ask(yes).await);
    assert!(question.contains("│ Typed since"), "{question}");
    assert_eq!(w.texts(), ["Typed since"]);
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!(w.stages(), []);
}

/// The menu of a card was still open. Another window has sent the story again and
/// typed on since.
#[tokio::test(start_paused = true)]
async fn a_card_always_asks_first() {
    let (w, mut other) = not_shown().await;
    let id = other.page.id;
    w.t.fake
        .on_create(failing(PortError::Refused("No.".into())));
    w.ask(StoryRequest::CreateAnyway {
        id,
        confirmed: true,
    })
    .await;
    other.page.input.text = "Typed since".into();
    w.ask(other.keep()).await;
    assert_eq!(w.stages(), [UnsavedStage::Refused("No.".into())]);

    let (question, yes) = would_lose(w.ask(drop_it(id)).await);
    assert!(question.contains("│ Typed since"), "{question}");
    assert_eq!(w.ask(yes).await, done(""));
}

/// The question was only about a text of an editor.
#[tokio::test(start_paused = true)]
async fn a_yes_never_takes_a_story_that_was_sent_since_the_question() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    drop(found::edit(&w, &page, "From the editor"));
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);

    w.t.fake.on_create(lost(0));
    w.send(&page).await;

    let (question, yes) = would_lose(w.ask(yes).await);
    assert!(question.contains("Jira may have this story"), "{question}");
    assert_eq!(w.stages().len(), 1);
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!(w.stages(), []);
}

#[tokio::test(start_paused = true)]
async fn a_field_with_a_hostile_name_cant_write_our_question() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    for entry in &mut w.t.engine.lock().new_stories.open {
        entry.draft.names.insert("labels".into(), HOSTILE.into());
    }
    let about = EditedText {
        draft: page.id,
        account: None,
        edits: None,
        field: Some("labels".into()),
        input: page.input.clone(),
    };
    let file = drafts(&w.t.dir).editing().lend(&about, "").expect("a file");
    std::fs::write(file.path(), "shop").expect("written");
    drop(file);
    let (question, _) = would_lose(w.ask(drop_it(page.id)).await);
    assert!(question.contains(TAMED), "{question}");
}

#[tokio::test(start_paused = true)]
async fn a_sprint_with_a_hostile_name_cant_write_our_question() {
    let w = writer().await;
    let page = w.written(Some(42)).await;
    for sprint in &mut w.t.engine.lock().board.sprints {
        sprint.name = HOSTILE.into();
    }
    let request = StoryRequest::Send {
        id: page.id,
        typing: typing(&page),
        input: page.input.clone(),
        agreed: true,
        confirmed: false,
    };
    let StoryAnswer::NeedsConfirmation(question) = w.ask(request).await else {
        panic!("a question")
    };
    assert!(question.contains(TAMED), "{question}");
}

/// The editor saves between the look at its file and the end of it.
#[tokio::test(start_paused = true)]
async fn what_an_editor_saves_at_this_moment_is_asked_about() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    let file = found::edit(&w, &page, "Read");
    let path = file.path().to_path_buf();
    drop(file);
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);

    save_next(&w.t, path, "Saved at this moment");
    let (question, yes) = would_lose(w.ask(yes).await);
    assert!(question.contains("│ Saved at this moment"), "{question}");
    assert_eq!((w.stages().len(), found::left(&w)), (1, 1));
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!((w.stages().len(), found::left(&w)), (0, 0));
}

/// An editor saves this right before the next file goes.
pub fn save_next(t: &Setup, path: std::path::PathBuf, text: &str) {
    let desk = t.engine.desk().expect("a desk");
    let next = &desk.store.editing().just_before;
    *next.lock().expect("lock") = Some((path, text.into()));
}

/// The disk hangs while the user throws it away. Later it does that after all.
#[tokio::test(start_paused = true)]
async fn a_story_that_a_late_removal_takes_does_not_count_as_saved() {
    let w = writer().await;
    let page = w.written(None).await;
    w.ask(keep(&page)).await;
    let (_, yes) = would_lose(w.ask(drop_it(page.id)).await);
    let held = w.t.engine.desk().expect("a desk").store.held.clone();
    held.store(1, Ordering::SeqCst);
    let passing = async {
        loop {
            tokio::time::advance(Duration::from_secs(16)).await;
        }
    };
    let answer = tokio::select! {
        answer = w.t.engine.new_story(None, yes) => answer,
        () = passing => unreachable!(),
    };
    held.store(0, Ordering::SeqCst);
    assert_eq!(
        answer,
        StoryAnswer::Failed("The disk took too long.".into())
    );
    w.t.engine.saved().await;
    assert!(!w.unsaved()[0].is_on_disk);
    while !w.on_disk().is_empty() {
        tokio::task::yield_now().await;
    }

    let answer = w.ask(keep(&page)).await;

    let kept = matches!(&answer, StoryAnswer::Kept { id, moved: None, .. } if *id == page.id);
    assert!(kept, "{answer:?}");
    assert!(w.unsaved()[0].is_on_disk);
    assert_eq!(w.on_disk().len(), 1);
}
