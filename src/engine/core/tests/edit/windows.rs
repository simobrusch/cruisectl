//! Two windows, and texts that were still in the user's editor.

use super::*;
use crate::domain::StoryPage;
use crate::story_draft::EditedText;

/// The same form after more was typed in this window.
fn typed(page: &StoryPage, title: &str) -> (StoryPage, crate::domain::StoryRequest) {
    let mut page = page.clone();
    let mut typing = typing(&page);
    typing.now = Uuid::new_v4();
    page.version = typing.now;
    page.input.title = title.into();
    let input = page.input.clone();
    let request = crate::domain::StoryRequest::Keep {
        id: page.id,
        typing,
        input,
    };
    (page, request)
}

#[tokio::test(start_paused = true)]
async fn no_window_writes_over_the_text_of_another_one() {
    let e = editor().await;
    let first = e.titled("Start").await;
    e.ask(keep(&first)).await;
    let second = e.open().await;
    assert_eq!(second.id, first.id);
    let (_, request) = typed(&first, "One");
    e.ask(request).await;
    let (_, request) = typed(&second, "Two");
    let StoryAnswer::Kept { id, moved, .. } = e.ask(request).await else {
        panic!("kept")
    };
    assert!(id != first.id && moved.is_some());
    let mut titles: Vec<_> = e.on_disk().into_iter().map(|x| x.input.title).collect();
    titles.sort();
    assert_eq!(titles, ["One", "Two"]);
    // The story has one sign for both.
    assert_eq!(e.stages(), [EditStage::Writing]);
}

/// A form that is closed again without a change saves its text once more.
#[tokio::test(start_paused = true)]
async fn saving_the_same_text_again_disturbs_no_other_window() {
    let e = editor().await;
    let first = e.titled("Mine").await;
    e.ask(keep(&first)).await;
    let second = e.open().await;

    let (_, request) = typed(&first, "Mine");
    let answer = e.ask(request).await;
    assert!(matches!(answer, StoryAnswer::Kept { moved: None, .. }));

    let (_, request) = typed(&second, "Mine and more");
    let answer = e.ask(request).await;
    assert!(matches!(answer, StoryAnswer::Kept { moved: None, .. }));
    assert_eq!(e.on_disk().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_old_window_never_brings_back_what_others_changed() {
    let e = editor().await;
    let old = e.titled("Mine").await;
    e.ask(keep(&old)).await;
    e.elsewhere(|input| input.estimate = Some(13.0)).await;
    // Another window sees the new estimate.
    let new = e.open().await;
    assert_eq!(
        (new.input.estimate, &*new.input.title),
        (Some(13.0), "Mine")
    );
    assert_eq!(
        new.notes[0],
        "These changes are from before and aren't in Jira yet."
    );

    let (_, request) = typed(&old, "Mine and more");
    let StoryAnswer::Kept { id, .. } = e.ask(request).await else {
        panic!("kept")
    };
    let page = StoryPage {
        id,
        input: crate::domain::StoryInput {
            title: "Mine and more".into(),
            ..old.input.clone()
        },
        ..old
    };
    e.send(&page).await;
    let story = e.jira(KEY).await;
    assert_eq!((&*story.title, story.points), ("Mine and more", Some(13.0)));
}

#[tokio::test(start_paused = true)]
async fn the_same_field_changed_since_is_named_on_opening() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    e.elsewhere(|input| input.title = "Theirs".into()).await;
    let again = e.open().await;
    assert_eq!(again.input.title, "Mine");
    let note = "Somebody changed this in Jira since you began: “Title”.";
    assert!(again.notes.iter().any(|x| x == note), "{:?}", again.notes);
    let answer = e.send(&again).await;
    assert!(
        matches!(answer, StoryAnswer::NeedsConfirmation(_)),
        "{answer:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_window_whose_change_is_saved_already_keeps_its_words() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.send(&page).await;
    let StoryAnswer::NotSent { why, .. } = e.send(&page).await else {
        panic!("gone")
    };
    assert!(why.starts_with("This change isn't here any more."), "{why}");
    let (_, request) = typed(&page, "Mine, later");
    let answer = e.ask(request).await;
    assert!(matches!(answer, StoryAnswer::Kept { .. }), "{answer:?}");
    assert_eq!(e.on_disk()[0].input.title, "Mine, later");
    assert_eq!(e.t.now().unsaved, []);
}

#[tokio::test(start_paused = true)]
async fn a_text_from_a_closed_window_is_offered_for_the_same_story() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    let about = EditedText {
        draft: page.id,
        account: None,
        edits: Some(key(KEY)),
        field: None,
        input: page.input.clone(),
    };
    let store = crate::engine::core::tests::create::support::drafts(&e.t.dir);
    let file = store.editing().lend(&about, "old").expect("a file");
    std::fs::write(file.path(), "From the editor").expect("written");
    drop(file);

    let e = e.restarted().await;
    let found = e.open().await.found.expect("a text");
    assert_eq!(found.text, "From the editor");
    assert_eq!(e.t.now().unsaved, [], "it's no new story");
}
