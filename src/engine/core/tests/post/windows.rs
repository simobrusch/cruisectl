//! Several windows, accounts and texts of one comment.

use super::*;
use crate::domain::{JiraAccount, PostRequest};

fn id(answer: &PostAnswer) -> uuid::Uuid {
    match answer {
        PostAnswer::Kept { id, .. } => *id,
        other => panic!("kept, not {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn an_older_window_never_writes_over_a_newer_text() {
    let w = writer().await;
    let first = w.start(STORY, PostKind::Comment).await;
    let mut first = first.typed("One");
    w.keep(&mut first).await;
    let mut second = w.start(STORY, PostKind::Comment).await;
    assert_eq!(
        second.page.id, first.page.id,
        "it goes on with the same one"
    );
    first.input.text = "One and more".into();
    w.keep(&mut first).await;

    second.input.text = "One or less".into();
    let kept = w.keep(&mut second).await;

    let PostAnswer::Kept { id, moved } = &kept else {
        panic!("{kept:?}")
    };
    assert_ne!(*id, first.page.id);
    let text = moved.as_deref().expect("a word about it");
    assert!(text.contains("another window"), "{text}");
    assert_eq!(w.texts(), ["One and more", "One or less"]);
}

#[tokio::test(start_paused = true)]
async fn a_comment_that_one_window_sent_is_not_sent_by_the_other() {
    let w = writer().await;
    let first = w.start(STORY, PostKind::Comment).await;
    let mut first = first.typed("Done");
    w.keep(&mut first).await;
    let mut same = w.open(first.page.id).await;
    let mut other = same.clone().typed("Done, almost");
    assert_eq!(w.send_it(&mut first).await, done(SENT));

    let gone = "This isn't here any more. Jira has it, or it was thrown away.";
    assert_eq!(why(w.send(&mut same, None).await), gone);
    assert_eq!(why(w.keep(&mut same).await), gone);
    let moved = why(w.send(&mut other, None).await);
    assert!(moved.contains("in another window"), "{moved}");
    assert_eq!(w.texts(), ["Done, almost"]);
    assert_eq!(w.count("post"), 1);
}

#[tokio::test(start_paused = true)]
async fn a_window_can_save_the_same_text_again_and_go_on() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    for text in ["Done", "Done", "Done now"] {
        window.input.text = text.into();
        // Like the UI, it forgets what is older than the last answer.
        let page = crate::domain::PostPage {
            version: window.post(&[]).typing.now,
            ..window.page.clone()
        };
        let kept = w.keep(&mut window).await;
        assert_eq!(id(&kept), page.id);
    }
    assert_eq!(w.texts(), ["Done now"]);
}

#[tokio::test(start_paused = true)]
async fn a_text_survives_a_new_engine_that_never_heard_of_it() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    let w = w.restarted().await;

    let kept = w.keep(&mut window).await;

    let PostAnswer::Kept { id, moved } = kept else {
        panic!("{kept:?}")
    };
    assert_eq!(id, window.page.id);
    assert!(moved.expect("a word").contains("started anew"));
    assert_eq!(w.send_it(&mut window).await, done(SENT));
}

/// An edit whose first text nobody knows any more shows what Jira has.
#[tokio::test(start_paused = true)]
async fn an_edit_that_a_new_engine_never_heard_of_is_compared_with_jira() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("No, never.");
    let w = w.restarted().await;
    let kept = w.keep(&mut window).await;
    assert_eq!(id(&kept), window.page.id);

    let (first, agree) = w.question(&mut window).await;

    assert!(
        first.contains("In Jira now:\n│ No, only in new ones."),
        "{first}"
    );
    assert_eq!(w.count("post"), 0);

    // The yes is enough, but the demo changes the comment right then.
    let (question, agree) = question(w.send(&mut window, Some(agree)).await);
    assert!(question.contains("│ Sorry, I meant"), "{question}");
    assert_eq!(w.count("post"), 1);
    let changed = w.send(&mut window, Some(agree)).await;
    assert_eq!(changed, done("Your comment on PAY-139 is changed."));
}

#[tokio::test(start_paused = true)]
async fn only_what_the_window_has_seen_is_thrown_away() {
    let w = writer().await;
    let first = w.start(STORY, PostKind::Comment).await;
    let mut first = first.typed("One");
    w.keep(&mut first).await;
    let second = w.open(first.page.id).await;
    first.input.text = "Two".into();
    w.keep(&mut first).await;

    let reason = why(w.ask(second.drop_it()).await);
    assert!(reason.contains("another window"), "{reason}");
    assert_eq!(w.texts(), ["Two"]);

    assert_eq!(w.ask(first.drop_it()).await, done(""));
    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
}

#[tokio::test(start_paused = true)]
async fn nobody_sees_or_sends_the_comment_of_another_account() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    w.keep(&mut window).await;
    let other = || {
        Some(JiraAccount {
            site: "other.example".into(),
            email: "sam@example.com".into(),
            board: 1,
        })
    };
    let engine = &w.t.engine;

    let open = PostRequest::Open { id: window.page.id };
    let opened = engine.post(other(), open).await;
    assert!(why(opened).starts_with("This isn't here any more."));
    let post = window.post(&[]);
    let request = PostRequest::Send { post, agreed: None };
    let sent = engine.post(other(), request).await;
    let reason = why(sent);
    assert!(!reason.is_empty());
    assert_eq!(w.count("post"), 0);
    assert_eq!(
        w.stages(),
        [PostStage::Writing],
        "the other one isn't shown"
    );
}

#[tokio::test(start_paused = true)]
async fn answers_and_times_have_drafts_of_their_own() {
    let w = writer().await;
    let mut comment = w.start(TALK, PostKind::Comment).await.typed("One");
    w.keep(&mut comment).await;
    let mut answer = w.start(TALK, PostKind::Reply("2".into())).await;
    answer.input.text = "Two".into();
    w.keep(&mut answer).await;
    let time = w.start(TALK, PostKind::Time).await;
    assert!(time.input.text.is_empty() && !time.input.started.is_empty());

    assert_eq!(w.start(TALK, PostKind::Comment).await.input.text, "One");
    let again = w.start(TALK, PostKind::Reply("2".into())).await;
    assert_eq!(again.input.text, "Two");
    assert_eq!(w.stages().len(), 2, "nothing was typed about the time");
}

/// The disk hangs while the user throws it away. Later it does that after all.
#[tokio::test(start_paused = true)]
async fn a_comment_that_a_late_removal_takes_does_not_count_as_saved() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("One");
    w.keep(&mut window).await;
    let store = w.t.engine.desk().expect("a desk").posts.clone();
    let hang = store.hang();
    let too_late = store.until_too_late();
    let answer = w.t.engine.post(None, window.drop_it());
    let (answer, ()) = tokio::join!(answer, too_late);
    assert_eq!(why(answer), "The disk took too long.");
    let is_on_disk = || w.t.now().posts[0].is_on_disk;
    w.t.engine.saved().await;
    assert!(!is_on_disk());
    drop(hang);

    assert!(matches!(w.keep(&mut window).await, PostAnswer::Kept { .. }));

    assert!(is_on_disk());
    assert_eq!(w.texts(), ["One"]);
}
