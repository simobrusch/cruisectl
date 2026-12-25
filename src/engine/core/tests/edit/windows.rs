//! Two windows, and texts that were still in the user's editor.

use std::path::{Path, PathBuf};

use super::*;
use crate::domain::StoryPage;
use crate::engine::core::tests::create::support::drafts;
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

/// A window that closes an old form saves it only if the disk doesn't have it.
#[tokio::test(start_paused = true)]
async fn a_change_is_on_disk_only_with_its_last_words() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    assert_eq!(e.are_on_disk(), [true]);

    let folder = e.break_disk();
    let (page, request) = typed(&page, "Mine and more");
    let answer = e.ask(request).await;
    assert!(matches!(answer, StoryAnswer::NotSent { .. }), "{answer:?}");
    assert_eq!(e.are_on_disk(), [false]);

    std::fs::remove_file(&folder).expect("removed");
    e.ask(keep(&page)).await;
    assert_eq!(e.are_on_disk(), [true]);
    let e = e.restarted().await;
    assert_eq!(e.are_on_disk(), [true]);
}

/// The snapshot has one sign for all changes of a story.
#[tokio::test(start_paused = true)]
async fn two_changes_of_a_story_are_on_disk_only_if_both_are() {
    let e = editor().await;
    let first = e.titled("Start").await;
    e.ask(keep(&first)).await;
    let (_, request) = typed(&first, "One");
    e.ask(request).await;
    let folder = e.break_disk();
    let (_, request) = typed(&first, "Two");
    e.ask(request).await;
    assert_eq!(e.are_on_disk(), [false]);

    std::fs::remove_file(&folder).expect("removed");
    let one = e.open().await;
    assert_eq!(one.input.title, "One");
    e.ask(keep(&one)).await;
    // The next save that works brings the other one along.
    sleep(Duration::from_millis(100)).await;
    assert_eq!(e.are_on_disk(), [true]);
    assert_eq!(e.titles_on_disk(), ["One", "Two"]);
}

#[tokio::test(start_paused = true)]
async fn a_change_that_the_disk_did_not_take_is_saved_by_itself() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    let folder = e.break_disk();
    e.ask(keep(&page)).await;
    sleep(Duration::from_secs(10 * 60)).await;
    assert_eq!(e.are_on_disk(), [false]);

    std::fs::remove_file(&folder).expect("removed");
    sleep(Duration::from_secs(2 * 60)).await;

    assert_eq!(e.are_on_disk(), [true]);
    assert_eq!(e.titles_on_disk(), ["Mine"]);
}

/// The file of the edit that it goes on with is still there.
#[tokio::test(start_paused = true)]
async fn a_change_that_is_saved_later_leaves_no_older_one() {
    let e = editor().await;
    let (_, folder, away) = only_in_memory(&e).await;
    repair(&folder, &away);
    sleep(Duration::from_secs(2 * 60)).await;

    assert_eq!(e.are_on_disk(), [true]);
    assert_eq!(e.titles_on_disk(), ["Mine"]);
}

/// What Jira has changed meanwhile makes a new edit of it.
#[tokio::test(start_paused = true)]
async fn a_change_that_is_opened_again_is_on_disk_only_if_it_was_saved() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    e.elsewhere(|input| input.estimate = Some(13.0)).await;
    e.open().await;
    assert_eq!(e.are_on_disk(), [true]);
    e.elsewhere(|input| input.estimate = Some(8.0)).await;
    e.break_disk();
    e.open().await;
    assert_eq!(e.are_on_disk(), [false]);
}

/// The window has to know that there is something as soon as it has the form.
#[tokio::test(start_paused = true)]
async fn a_story_whose_only_change_is_in_an_editor_is_shown_with_its_form() {
    let e = editor().await;
    let page = e.open().await;
    assert_eq!(e.stages(), []);
    e.left_in_editor(&page, "From the editor");
    assert!(e.open().await.found.is_some());
    assert_eq!(e.stages(), [EditStage::Writing]);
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

/// A change that goes on with one whose file is still there, and the folder of
/// both, for when the disk works again.
async fn only_in_memory(e: &Editor) -> (StoryPage, PathBuf, PathBuf) {
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    e.elsewhere(|input| input.estimate = Some(8.0)).await;
    let folder = drafts(&e.t.dir).edits().folder().to_path_buf();
    let away = folder.with_extension("away");
    std::fs::rename(&folder, &away).expect("moved");
    std::fs::write(&folder, "no folder").expect("written");
    let page = e.open().await;
    assert_eq!(e.are_on_disk(), [false]);
    (page, folder, away)
}

fn repair(folder: &Path, away: &Path) {
    std::fs::remove_file(folder).expect("removed");
    std::fs::rename(away, folder).expect("moved back");
}

/// Before it was saved again.
#[tokio::test(start_paused = true)]
async fn a_change_that_is_thrown_away_leaves_no_older_one() {
    let e = editor().await;
    let (page, folder, away) = only_in_memory(&e).await;
    repair(&folder, &away);

    assert_eq!(e.ask(throw_away(&page)).await, done(""));

    assert_eq!(e.titles_on_disk(), Vec::<String>::new());
    let e = e.restarted().await;
    assert_eq!(e.stages(), []);
}

/// Then the file of the editor is the only one that has the text.
#[tokio::test(start_paused = true)]
async fn a_text_stays_until_the_disk_has_its_change() {
    let e = editor().await;
    let mut page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    let folder = e.break_disk();
    let path = e.left_in_editor(&page, "Long words");
    page.input.text = "Long words".into();
    let answer = e.ask(keep(&page)).await;
    assert!(matches!(answer, StoryAnswer::NotSent { .. }), "{answer:?}");
    e.t.engine.gather_texts().await;
    assert!(path.exists());

    std::fs::remove_file(&folder).expect("removed");
    e.ask(keep(&page)).await;
    let turn = {
        let state = e.t.engine.lock();
        state.edits.find(page.id, &None).expect("a change").turn()
    };
    let saving = turn.lock_owned().await;
    e.t.engine.gather_texts().await;
    assert!(path.exists(), "nobody knows what the disk gets now");
    drop(saving);
    e.t.engine.gather_texts().await;
    assert!(!path.exists());
}

/// The disk hangs while the user throws it away. Later it does that after all.
#[tokio::test(start_paused = true)]
async fn a_change_that_a_late_removal_takes_is_saved_again() {
    let e = editor().await;
    let page = e.titled("Mine").await;
    e.ask(keep(&page)).await;
    let store = e.t.engine.desk().expect("a desk").edits.clone();
    let hang = store.hang();
    let too_late = store.until_too_late();
    let answer = e.unseen(throw_away(&page));
    let (answer, ()) = tokio::join!(answer, too_late);
    let why = "The disk took too long.".to_string();
    assert_eq!(answer, StoryAnswer::Failed(why));
    assert_eq!(e.are_on_disk(), [false]);
    drop(hang);

    sleep(Duration::from_secs(120)).await;

    assert_eq!(e.are_on_disk(), [true]);
    assert_eq!(e.titles_on_disk(), ["Mine"]);
}
