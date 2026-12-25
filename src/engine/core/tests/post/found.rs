//! Texts that were in the user's editor when the window was closed.

use super::*;
use crate::domain::{KnownText, PostRequest};
use crate::story_draft::{EditedPost, EditorFile};

fn edit(w: &Writer, window: &Window, text: &str) -> EditorFile {
    let about = EditedPost {
        draft: window.page.id,
        account: None,
        key: window.page.key.clone(),
        kind: window.page.kind.clone(),
        input: window.input.clone(),
    };
    let store = w.store();
    let file = store.posts().editing().lend(&about, &window.input.text);
    let file = file.expect("a file");
    std::fs::write(file.path(), text).expect("written");
    file
}

fn left(w: &Writer) -> usize {
    let store = w.store();
    store.posts().editing().left_of::<EditedPost>().texts.len()
}

async fn gather(w: &Writer) {
    w.t.engine.gather_posts().await;
    w.t.engine.saved().await;
}

#[tokio::test(start_paused = true)]
async fn a_text_from_a_closed_window_is_offered() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("One");
    w.keep(&mut window).await;
    let file = edit(&w, &window, "One and two");
    gather(&w).await;
    assert_eq!(w.open(window.page.id).await.page.found, None, "it is open");
    let id = file.id;
    drop(file);

    let mut open = w.open(window.page.id).await;
    let found = open.page.found.clone().expect("a text");
    assert_eq!((&*found.text, found.file), ("One and two", id));
    assert_eq!(w.texts(), ["One"]);

    open.input.text = found.text;
    let post = open.post(&[KnownText::of(id, "One and two")]);
    w.ask(PostRequest::Keep(post)).await;
    assert_eq!((w.texts(), left(&w)), (vec!["One and two".into()], 0));
}

#[tokio::test(start_paused = true)]
async fn a_text_whose_comment_is_gone_becomes_one() {
    let w = writer().await;
    // Never kept, so a new engine doesn't know it.
    let window = w.start(STORY, PostKind::Comment).await;
    drop(edit(&w, &window, "Only in the editor"));
    let w = w.restarted().await;

    assert_eq!(w.texts(), ["Only in the editor"]);
    assert_eq!(left(&w), 0);
    gather(&w).await;
    assert_eq!(w.texts().len(), 1);
    let again = w.start(STORY, PostKind::Comment).await;
    assert_eq!(again.input.text, "Only in the editor");
}

/// The engine still has the comment that was only opened, but no window shows it.
#[tokio::test(start_paused = true)]
async fn a_text_that_was_only_in_the_editor_is_offered_again() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let file = edit(&w, &window, "Only in the editor");
    gather(&w).await;
    assert_eq!(w.texts(), Vec::<String>::new(), "it is open");
    drop(file);

    let again = w.start(STORY, PostKind::Comment).await;

    assert_eq!(again.input.text, "Only in the editor");
    assert_eq!((w.texts().len(), left(&w)), (1, 0));
    gather(&w).await;
    assert_eq!(w.texts(), ["Only in the editor"]);
}

#[tokio::test(start_paused = true)]
async fn what_was_thrown_away_or_sent_does_not_come_back() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("One");
    w.keep(&mut window).await;
    drop(edit(&w, &window, "One and two"));
    let (question, yes) = loss(w.ask(window.drop_it()).await);
    assert!(question.contains("│ One and two"), "{question}");
    assert_eq!((w.texts(), left(&w)), (vec!["One".into()], 1));
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!((w.texts(), left(&w)), (vec![], 0));

    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    let file = edit(&w, &window, "Done");
    assert_eq!(w.send_it(&mut window).await, done(SENT));
    drop(file);
    gather(&w).await;
    assert_eq!((w.texts(), left(&w)), (vec![], 0));
}

#[tokio::test(start_paused = true)]
async fn a_yes_throws_away_only_the_texts_that_were_named() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("One");
    w.keep(&mut window).await;
    drop(edit(&w, &window, "One and two"));
    let (_, yes) = loss(w.ask(window.drop_it()).await);
    drop(edit(&w, &window, "Two and\nthree"));

    let (question, yes) = loss(w.ask(yes).await);

    let both = ["│ One and two", "│ Two and\n│ three"];
    assert!(
        both.iter().all(|text| question.contains(text)),
        "{question}"
    );
    assert_eq!((w.texts(), left(&w)), (vec!["One".into()], 2));
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!(left(&w), 0);
}

/// An editor saves this right before the next file goes.
fn save_next(w: &Writer, file: &EditorFile, text: &str) {
    let desk = w.t.engine.desk().expect("a desk");
    let next = &desk.posts.editing().just_before;
    *next.lock().expect("lock") = Some((file.path().into(), text.into()));
}

#[tokio::test(start_paused = true)]
async fn what_an_editor_saves_at_this_moment_is_asked_about() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("One");
    w.keep(&mut window).await;
    let file = edit(&w, &window, "Read");
    save_next(&w, &file, "Saved at this moment");
    drop(file);
    let (_, yes) = loss(w.ask(window.drop_it()).await);

    let (question, yes) = loss(w.ask(yes).await);

    assert!(question.contains("│ Saved at this moment"), "{question}");
    assert_eq!((w.texts(), left(&w)), (vec!["One".into()], 1));
    assert_eq!(w.ask(yes).await, done(""));
    assert_eq!((w.texts(), left(&w)), (vec![], 0));
}

#[tokio::test(start_paused = true)]
async fn what_an_editor_saves_after_its_text_was_taken_stays() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("One");
    let file = edit(&w, &window, "Taken");
    let known = KnownText::of(file.id, "Taken");
    save_next(&w, &file, "Saved since");
    drop(file);
    window.input.text = "Taken".into();
    let post = window.post(&[known]);
    w.ask(PostRequest::Keep(post)).await;

    assert_eq!((w.texts(), left(&w)), (vec!["Taken".into()], 1));
    let found = w.open(window.page.id).await.page.found.expect("a text");
    assert_eq!(found.text, "Saved since");
}

#[tokio::test(start_paused = true)]
async fn a_text_stays_if_its_comment_can_not_be_removed() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("One");
    w.keep(&mut window).await;
    drop(edit(&w, &window, "One and two"));
    let (_, yes) = loss(w.ask(window.drop_it()).await);
    let file = w
        .store()
        .posts()
        .folder()
        .join(format!("{}.json", window.page.id));
    std::fs::remove_file(&file).expect("a draft");
    std::fs::create_dir(&file).expect("in the way");

    let answer = w.ask(yes).await;

    assert!(matches!(answer, PostAnswer::Failed(_)), "{answer:?}");
    assert_eq!((w.stages().len(), left(&w)), (1, 1));
}
