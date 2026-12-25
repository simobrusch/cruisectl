//! What the user has to know about who sees a comment is never lost.

use std::path::PathBuf;

use super::*;
use crate::domain::PostRequest;
use crate::ports::Posted;

/// An answer that Jira has, but whose own answer got lost.
async fn lost_answer(w: &Writer) -> Window {
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    w.t.fake.on_post(lost(1));
    w.send_it(&mut window).await;
    window
}

/// Nothing with this ID can be saved until the folder is gone.
fn blocked(w: &Writer, id: uuid::Uuid) -> PathBuf {
    let way = w.store().posts().folder().join(format!("{id}.partial"));
    std::fs::create_dir(&way).expect("in the way");
    way
}

async fn read(w: &Writer) {
    let id = w.t.now().posts[0].id;
    assert_eq!(w.ask(PostRequest::Shown { id }).await, done(""));
}

#[tokio::test(start_paused = true)]
async fn a_look_compares_with_the_readers_that_were_told() {
    let w = writer().await;
    lost_answer(&w).await;

    wait_ms(3_000).await;

    let sought = w.t.fake.sought().expect("a look");
    assert_eq!(sought.audience, Some(developers()));
}

#[tokio::test(start_paused = true)]
async fn only_a_warning_goes_once_it_was_read() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Half");
    w.keep(&mut window).await;

    let id = window.page.id;
    assert_eq!(w.ask(PostRequest::Shown { id }).await, done(""));

    assert_eq!(
        (w.stages(), w.texts()),
        (vec![PostStage::Writing], vec!["Half".into()])
    );
}

/// The engine ended between the warning and the end of the draft.
#[tokio::test(start_paused = true)]
async fn after_a_crash_there_is_one_warning() {
    let w = writer().await;
    w.t.fake.find_as(UNKNOWN);
    lost_answer(&w).await;
    let draft = w.on_disk().remove(0);
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [PostStage::Arrived]);
    w.store().posts().save(&draft).expect("saved");

    let w = w.restarted().await;
    wait_ms(3_000).await;

    assert_eq!(w.stages(), [PostStage::Arrived]);
    assert_eq!(w.on_disk().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_warning_that_cannot_be_saved_comes_again_after_a_restart() {
    let w = writer().await;
    w.t.fake.find_as(UNKNOWN);
    lost_answer(&w).await;
    let draft = w.on_disk().remove(0);
    // A full disk takes neither the warning nor another draft.
    let ways = [draft.mark, draft.id].map(|id| blocked(&w, id));

    wait_ms(3_000).await;

    assert_eq!(w.stages(), [PostStage::Arrived]);
    let w = w.restarted().await;
    for way in ways {
        std::fs::remove_dir(way).expect("out of the way");
    }
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [PostStage::Arrived], "somebody has to be told");
    assert_eq!(w.on_disk().len(), 1, "only the warning");
}

/// The same if Jira says it at once.
#[tokio::test(start_paused = true)]
async fn a_warning_in_an_answer_comes_again_if_it_cannot_be_saved() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    let (_, agree) = w.question(&mut window).await;
    let way = blocked(&w, w.on_disk()[0].mark);
    w.t.fake.post_as(UNKNOWN);
    w.t.fake.find_as(UNKNOWN);

    careful(w.send(&mut window, Some(agree)).await);

    assert_eq!(w.stages(), [PostStage::Arrived]);
    let w = w.restarted().await;
    std::fs::remove_dir(way).expect("out of the way");
    wait_ms(3_000).await;
    assert_eq!(w.stages(), [PostStage::Arrived]);
    assert_eq!(w.count("post"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_warning_that_was_read_stays_away_although_it_was_never_saved() {
    let w = writer().await;
    w.t.fake.find_as(UNKNOWN);
    lost_answer(&w).await;
    blocked(&w, w.on_disk()[0].mark);
    wait_ms(3_000).await;

    read(&w).await;

    assert_eq!((w.stages(), w.on_disk()), (vec![], vec![]));
}

/// They go to the file that has to tell the next engine about the warning.
#[tokio::test(start_paused = true)]
async fn newer_words_do_not_take_a_warning_that_cannot_be_saved() {
    let w = writer().await;
    w.t.fake.find_as(UNKNOWN);
    let mut window = lost_answer(&w).await;
    window.input.text = "Thanks a lot!".into();
    w.keep(&mut window).await;
    let way = blocked(&w, w.on_disk()[0].tries[0].mark);
    wait_ms(3_000).await;
    window.input.text = "Thanks a lot, Lena!".into();
    w.keep(&mut window).await;
    assert_eq!(w.stages(), [PostStage::Writing, PostStage::Arrived]);

    let w = w.restarted().await;
    wait_ms(3_000).await;

    assert_eq!(w.stages(), [PostStage::Writing, PostStage::Arrived]);
    let id = w.t.now().posts[1].id;
    assert_eq!(w.ask(PostRequest::Shown { id }).await, done(""));
    let left = w.on_disk();
    assert_eq!(w.texts(), ["Thanks a lot, Lena!"]);
    assert_eq!(left[0].tries, [], "the next start needn't look");
    assert!(way.exists());
}

#[tokio::test(start_paused = true)]
async fn throwing_newer_words_away_keeps_a_warning_that_cannot_be_saved() {
    let w = writer().await;
    w.t.fake.find_as(UNKNOWN);
    let mut window = lost_answer(&w).await;
    window.input.text = "Thanks a lot!".into();
    w.keep(&mut window).await;
    let way = blocked(&w, w.on_disk()[0].tries[0].mark);
    wait_ms(3_000).await;
    assert_eq!(w.ask(window.drop_it()).await, done(""));
    assert_eq!(w.stages(), [PostStage::Arrived]);

    let w = w.restarted().await;
    std::fs::remove_dir(way).expect("out of the way");
    wait_ms(3_000).await;

    assert_eq!(w.stages(), [PostStage::Arrived]);
    assert_eq!(w.texts(), ["Thanks!"], "what was thrown away is gone");
}

#[tokio::test(start_paused = true)]
async fn a_draft_says_who_sees_its_older_words() {
    let w = writer().await;
    w.t.fake.hide_new(true);
    let mut window = lost_answer(&w).await;
    window.input.text = "Thanks a lot!".into();
    w.keep(&mut window).await;
    w.t.fake.hide_new(false);
    w.t.fake.find_as(Posted::OtherReaders {
        now: None,
        comment: None,
    });

    let open = w.open(window.page.id).await;

    let note = "PAY-139 has your earlier words, but check who sees them. See :unsent.";
    assert_eq!(open.page.form.notes, [note]);
    assert_eq!(open.input.text, "Thanks a lot!");
}

/// The engine that first knew them has ended, and the draft came from a window.
#[tokio::test(start_paused = true)]
async fn readers_that_were_read_again_count_for_an_answer() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    let w = w.restarted().await;
    w.keep(&mut window).await;
    let mut open = w.open(window.page.id).await;
    w.keep(&mut open).await;
    let w = w.restarted().await;
    w.t.fake.on_open_post(|open| {
        open.is_gone = true;
        open.form.audience = None;
        open.form.answered = None;
    });

    let mut open = w.open(window.page.id).await;
    let (question, _) = w.question(&mut open).await;

    let readers = "Who sees it: only the role “Developers”.";
    assert!(question.contains(readers), "{question}");
}

/// The file has the words of the older try, so a look is about that one.
#[tokio::test(start_paused = true)]
async fn a_kept_warning_whose_comment_is_gone_is_no_longer_looked_for() {
    let w = writer().await;
    w.t.fake.find_as(UNKNOWN);
    let mut window = lost_answer(&w).await;
    window.input.text = "Thanks a lot!".into();
    w.keep(&mut window).await;
    blocked(&w, w.on_disk()[0].tries[0].mark);
    wait_ms(3_000).await;
    w.ask(window.drop_it()).await;
    w.t.fake.hide_new(true);

    let w = w.restarted().await;
    wait_ms(200_000).await;

    assert_eq!(w.stages(), [PostStage::Missing]);
}
