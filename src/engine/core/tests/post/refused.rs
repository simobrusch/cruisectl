//! Whatever goes wrong, the text stays.

use super::super::fake::{Reply, failing};
use super::*;
use crate::ports::PortError;

fn comment(why: &str) -> PortError {
    PortError::Refused(why.into())
}

#[tokio::test(start_paused = true)]
async fn a_refused_comment_is_offered_again() {
    let w = writer().await;
    let no = "You do not have the permission to comment on this issue.";
    w.t.fake.on_post(failing(comment(no)));
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");

    assert_eq!(why(w.send_it(&mut window).await), no);

    assert_eq!(w.stages(), [PostStage::Refused(no.into())]);
    assert_eq!(w.texts(), ["Done"]);
    let w = w.restarted().await;
    w.t.fake.on_post(Reply::default());
    let mut again = w.start(STORY, PostKind::Comment).await;
    assert_eq!(
        (&*again.input.text, &*again.page.form.notes[0]),
        ("Done", no)
    );
    assert_eq!(w.send_it(&mut again).await, done(SENT));
    assert_eq!(w.on_disk(), []);
}

#[tokio::test(start_paused = true)]
async fn what_the_converter_cannot_take_is_refused_with_the_reason() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("| A |\n|---|\n| 1 | 2 |");

    let reason = why(w.send(&mut window, None).await);

    assert!(reason.contains("Line 3"), "{reason}");
    assert_eq!(
        (w.count("post"), w.texts()),
        (0, vec!["| A |\n|---|\n| 1 | 2 |".into()])
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_is_sent_without_words_or_with_an_odd_time() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let empty = why(w.send(&mut window.typed(" \n"), None).await);
    assert_eq!(
        empty,
        "There is nothing to send yet. Write something first."
    );

    let mut window = w.start(STORY, PostKind::Time).await;
    for (spent, started, part) in [
        ("", "2026-12-24 09:30", "1h 30m"),
        ("soon", "2026-12-24 09:30", "soon"),
        ("1h", "yesterday", "is no day and time"),
    ] {
        window.input.spent = spent.into();
        window.input.started = started.into();
        let reason = why(w.send(&mut window, None).await);
        assert!(reason.contains(part), "{reason}");
    }
    assert_eq!(w.count("post"), 0);
}

#[tokio::test(start_paused = true)]
async fn an_edit_shows_both_texts_if_jira_has_a_newer_one() {
    let w = writer().await;
    let mut window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    assert_eq!(window.input.text.trim(), "No, only in new ones.");
    let same = why(w.send(&mut window, None).await);
    assert_eq!(same, "Nothing was changed, so nothing was sent.");
    let mut window = window.typed("No, never.");

    // The demo changes this comment before the first edit arrives.
    let (question, agree) = question(w.send_it(&mut window).await);

    for part in [
        "This comment changed in Jira since you opened it.",
        "Sorry, I meant the other way round.",
        "No, never.",
        "Yours would take its place.",
        "Change your comment on PAY-139?",
    ] {
        assert!(question.contains(part), "{part} in {question}");
    }
    assert_eq!(w.texts(), ["No, never."]);
    let before = w.comments(TALK).await;
    assert!(before[1].contains("the other way round"));
    let sent = w.send(&mut window, Some(agree)).await;
    assert_eq!(sent, done("Your comment on PAY-139 is changed."));
    let after = w.comments(TALK).await;
    assert_eq!((after.len(), &*after[1]), (before.len(), "No, never."));
}

#[tokio::test(start_paused = true)]
async fn a_comment_of_somebody_else_cannot_be_edited() {
    let w = writer().await;
    let request = crate::domain::PostRequest::Start {
        key: crate::domain::StoryKey(TALK.into()),
        kind: PostKind::Edit("2".into()),
    };
    let reason = why(w.ask(request).await);
    assert_eq!(reason, "You can only edit your own comments.");
    assert_eq!(w.stages(), []);
}

#[tokio::test(start_paused = true)]
async fn other_limits_are_asked_about_again() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    let limits = crate::ports::NotPosted::Audience(None);
    let (_, agree) = w.question(&mut window).await;
    w.t.fake.refuse_post(limits);

    let answer = w.send(&mut window, Some(agree)).await;

    let now = matches!(answer, PostAnswer::Ask { audience: None, .. });
    assert!(now, "the form gets them too: {answer:?}");
    let (question, agree) = question(answer);
    assert!(question.contains("Who sees it is different now."));
    assert!(question.contains("Who sees it: everybody who sees the story."));
    assert_eq!(w.stages(), [PostStage::Writing]);
    let sent = w.send(&mut window, Some(agree)).await;
    assert_eq!(sent, done("Your answer is on PAY-139."));
}

#[tokio::test(start_paused = true)]
async fn offline_and_at_the_end_the_text_stays() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    w.t.fake.on_fetch(failing(PortError::Offline));
    w.t.engine.sync().await;
    let reason = why(w.send(&mut window, None).await);
    assert_eq!(reason, "You're offline. Nothing was changed.");

    w.t.fake.on_fetch(Reply::default());
    w.t.engine.sync().await;
    let (_, agree) = w.question(&mut window).await;
    w.t.engine.lock().stop.is_on = true;
    let reason = why(w.send(&mut window, Some(agree)).await);
    assert_eq!(reason, "The engine is stopping.");
    assert_eq!((w.count("post"), w.texts()), (0, vec!["Done".into()]));
}

#[tokio::test(start_paused = true)]
async fn without_a_disk_nothing_is_sent() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let folder = w.store().posts().folder().to_path_buf();
    std::fs::create_dir_all(folder.parent().expect("a parent")).expect("created");
    std::fs::write(&folder, "in the way").expect("written");

    let reason = why(w.send(&mut window.typed("Done"), None).await);

    assert!(reason.starts_with("Could not save this"), "{reason}");
    assert_eq!(w.count("post"), 0);
    let post = &w.t.now().posts[0];
    assert!(!post.is_on_disk && post.start == "Done");
}

#[tokio::test(start_paused = true)]
async fn a_failed_look_sends_nothing() {
    let w = writer().await;
    w.t.fake.on_post(lost(0));
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    w.t.fake.on_find_post(failing(comment("Jira is busy.")));

    let reason = why(w.send(&mut window, None).await);

    let start = "Nothing was sent, because cruisectl couldn't look for the earlier try.";
    assert!(reason.starts_with(start), "{reason}");
    assert_eq!(w.count("post"), 1);
}
