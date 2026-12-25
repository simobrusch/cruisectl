//! Ways in which a text could get lost without a question.

use super::*;
use crate::domain::{ESTIMATE, OpenStory, StoryPage, StoryRequest, TEXT};
use crate::engine::core::tests::create::support::{drafts, would_lose};
use crate::engine::core::tests::create::thrown::save_next;

const WHY: &str = "Edit it in your browser.";

fn lock_text(story: &mut OpenStory) {
    story.locked.insert(TEXT.into(), WHY.into());
}

/// The description that Jira has.
async fn text_of(e: &Editor, name: &str) -> String {
    let story = e.t.fake.world.jira.open_story(&key(name)).await;
    story.expect("a story").input().text
}

async fn with_text(e: &Editor, text: &str) -> StoryPage {
    let mut page = e.open().await;
    page.input.text = text.into();
    e.ask(keep(&page)).await;
    page
}

#[tokio::test(start_paused = true)]
async fn a_text_stays_if_its_field_gets_locked() {
    let e = editor().await;
    with_text(&e, "My long text").await;
    e.t.fake.on_opened(lock_text);

    let again = e.open().await;
    let edit = again.edit.clone().expect("an edit");
    assert!(edit.is_changed, "Esc would throw it away otherwise");
    assert!(edit.locked.contains_key(TEXT));
    assert_eq!(again.input.text, "My long text");
    assert_eq!(e.stages(), [EditStage::Writing]);

    let e = e.restarted().await;
    assert_eq!(e.stages(), [EditStage::Writing]);
    let again = e.open().await;
    assert_eq!(again.input.text, "My long text");

    // Sending can't do anything, but it must not end the edit either.
    let answer = e.send(&again).await;
    assert!(matches!(answer, StoryAnswer::NotSent { .. }), "{answer:?}");
    assert_eq!(e.count("edit"), 0);
    assert_eq!(e.on_disk()[0].input.text, "My long text");
}

#[tokio::test(start_paused = true)]
async fn a_locked_text_stays_although_the_other_fields_are_saved() {
    let e = editor().await;
    let mut page = with_text(&e, "My long text").await;
    page.input.title = "Mine".into();
    e.ask(keep(&page)).await;
    e.t.fake.on_opened(lock_text);

    let again = e.open().await;
    e.send(&again).await;
    assert_eq!(e.jira(KEY).await.title, "Mine");
    assert_eq!(e.count("edit PAY-157: summary"), 1);
    assert_eq!(e.stages(), [EditStage::Writing]);
    assert_eq!(e.open().await.input.text, "My long text");
}

/// The first save of this story finds a line of a colleague.
#[tokio::test(start_paused = true)]
async fn a_refused_estimate_never_costs_a_colleague_a_paragraph() {
    let e = editor().await;
    let mut page = e.open_key("PAY-139").await;
    page.input.text = format!("My first line.\n\n{}", page.input.text);
    page.input.estimate = Some(8.0);
    e.t.fake.on_saved(|saved| {
        saved.now.remove(ESTIMATE);
        saved.before.remove(ESTIMATE);
        saved.refused = vec![(ESTIMATE.into(), "Not on this board.".into())];
    });
    let answer = e.send(&page).await;
    let theirs = "Lena asked support: three shops need it first.";
    assert!(text_of(&e, "PAY-139").await.contains(theirs));

    let mut page = followed(&page, answer);
    page.input.text += "\n\nMy last line.\n";
    let answer = e.send(&page).await;
    let text = text_of(&e, "PAY-139").await;
    assert!(text.contains(theirs), "{answer:?}: {text}");
    assert!(text.contains("My first line.") && text.contains("My last line."));
}

#[tokio::test(start_paused = true)]
async fn a_text_in_the_editor_is_offered_if_nothing_else_was_changed() {
    for is_restarted in [false, true] {
        let e = editor().await;
        let page = e.open().await;
        e.left_in_editor(&page, "From the editor");
        let e = if is_restarted { e.restarted().await } else { e };
        let again = e.open().await;
        let found = again.found.map(|found| found.text);
        assert_eq!(found.as_deref(), Some("From the editor"), "{is_restarted}");
        assert_eq!(again.id, page.id);
        assert_eq!(e.stages(), [EditStage::Writing], "a word on the story");
        assert_eq!(e.t.now().unsaved, [], "it's no new story");
    }
}

#[tokio::test(start_paused = true)]
async fn a_text_in_the_editor_never_goes_without_a_question() {
    let e = editor().await;
    let page = e.open().await;
    e.left_in_editor(&page, "From the editor");
    let page = e.open().await;
    let drop = StoryRequest::Drop {
        id: page.id,
        seen: Some(vec![page.version]),
        known: None,
        texts: Vec::new(),
    };
    let (question, yes) = would_lose(e.ask(drop).await);
    assert!(question.contains("From the editor"), "{question}");
    assert_eq!(e.ask(yes).await, done(""));
    assert_eq!(e.open().await.found, None);
}

/// The text in the editor is one thing, and what goes to Jira another.
#[tokio::test(start_paused = true)]
async fn a_save_leaves_the_text_in_the_editor() {
    let e = editor().await;
    let mut page = e.open().await;
    e.left_in_editor(&page, "From the editor");
    page = e.open().await;
    page.found = None;
    page.input.title = "Mine".into();
    assert_eq!(e.send(&page).await, done("Saved PAY-157."));
    assert_eq!(e.stages(), [EditStage::Writing]);
    let found = e.open().await.found.map(|found| found.text);
    assert_eq!(found.as_deref(), Some("From the editor"));
    assert_eq!(e.t.now().unsaved, []);
}

/// Two windows were killed with an editor open on the same story.
#[tokio::test(start_paused = true)]
async fn every_text_that_would_go_is_named() {
    let e = editor().await;
    let page = e.open().await;
    let first = e.left_in_editor(&page, "Text ONE");
    e.left_in_editor(&page, "Text TWO");
    let page = e.open().await;
    // The window has only offered the first one.
    let drop = StoryRequest::Drop {
        id: page.id,
        seen: Some(vec![page.version]),
        known: None,
        texts: Vec::new(),
    };
    let (question, yes) = would_lose(e.ask(drop).await);
    for text in ["Text ONE", "Text TWO", "PAY-157, “Description”"] {
        assert!(question.contains(text), "{text} isn't in {question}");
    }
    let left = || drafts(&e.t.dir).editing().left().texts.len();
    assert_eq!(left(), 2);

    // The first one was saved again since the question.
    std::fs::write(first, "Text THREE").expect("written");
    let (question, yes) = would_lose(e.ask(yes).await);
    assert!(question.contains("Text THREE"), "{question}");
    assert_eq!((left(), e.stages().len()), (2, 1));
    assert_eq!(e.ask(yes).await, done(""));
    assert_eq!((left(), e.stages().len()), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_line_that_is_kept_and_written_on_costs_a_colleague_nothing() {
    let e = editor().await;
    let mut page = e.open().await;
    let old = page.input.text.trim_end().to_string();
    page.input.text = format!("Mine.\n\n{old}");
    e.ask(keep(&page)).await;
    e.elsewhere(|input| input.text = format!("{old}\n\nTheirs."))
        .await;

    let mut page = e.open().await;
    page.input.text = page.input.text.replace("Mine.", "Mine, and more.");
    let answer = e.send(&page).await;
    let text = text_of(&e, KEY).await;
    assert!(text.contains("Mine, and more."), "{answer:?}: {text}");
    assert!(text.contains("Theirs."), "{answer:?}: {text}");
}

/// The editor saves between the look at its file and the end of it.
#[tokio::test(start_paused = true)]
async fn what_an_editor_saves_at_this_moment_is_asked_about() {
    let e = editor().await;
    let page = e.open().await;
    let path = e.left_in_editor(&page, "Read");
    let page = e.open().await;
    let (_, yes) = would_lose(e.ask(throw_away(&page)).await);
    save_next(&e.t, path, "Saved at this moment");
    let (question, yes) = would_lose(e.ask(yes).await);
    assert!(question.contains("│ Saved at this moment"), "{question}");
    assert_eq!(e.stages().len(), 1);
    assert_eq!(e.ask(yes).await, done(""));
    assert_eq!(drafts(&e.t.dir).editing().left().texts.len(), 0);
}
