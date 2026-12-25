//! Comments and logged time, from the first letter until Jira has them.

mod doubt;
mod found;
mod guards;
mod notices;
mod refused;
mod support;
mod tries;
mod windows;

use super::fake::Reply;
use super::wait_ms;
use crate::domain::{PostAnswer, PostInput, PostKind, PostStage};
use crate::story_draft::PostState;

use self::support::*;

const SENT: &str = "Your comment is on PAY-142.";
const LOST: &str = "Jira's answer got lost, so it's unclear whether it has this. cruisectl looks \
                    for it, and your text stays here until then.";

#[tokio::test(start_paused = true)]
async fn a_comment_goes_only_after_a_yes() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("The retries work.");

    let (question, agree) = w.question(&mut window).await;

    let lines = [
        "Send this comment to PAY-142?",
        "Who sees it: everybody who sees the story.",
        "It can't be undone here.",
    ];
    assert_eq!(question, lines.join("\n"));
    assert_eq!(w.count("post"), 0);
    assert_eq!(w.texts(), ["The retries work."]);
    assert_eq!(w.stages(), [PostStage::Writing]);

    assert_eq!(w.send(&mut window, Some(agree)).await, done(SENT));

    assert_eq!(w.count("post"), 1);
    let comments = w.comments(STORY).await;
    assert_eq!(comments.last().expect("a comment"), "The retries work.");
    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
}

/// Another text, or the answer to an older question.
#[tokio::test(start_paused = true)]
async fn a_yes_counts_only_for_the_text_it_was_about() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("One");
    let (_, first) = w.question(&mut window).await;
    let mut window = window.typed("Two");

    let (_, second) = question(w.send(&mut window, Some(first)).await);
    let (_, third) = question(w.send(&mut window, Some(first)).await);
    assert!(first != second && second != third);
    assert_eq!(w.count("post"), 0);

    assert_eq!(w.send(&mut window, Some(third)).await, done(SENT));
    assert_eq!(w.comments(STORY).await.last().expect("one"), "Two");
}

#[tokio::test(start_paused = true)]
async fn a_lost_comment_is_never_sent_twice() {
    for was_taken in [0, 1] {
        let w = writer().await;
        w.t.fake.on_post(lost(was_taken));
        w.t.fake.hide_new(true);
        let window = w.start(STORY, PostKind::Comment).await;
        let mut window = window.typed("Done");

        assert_eq!(why(w.send_it(&mut window).await), LOST);
        assert_eq!(w.stages(), [PostStage::Unclear]);
        let again = why(w.send(&mut window, None).await);
        assert!(again.contains("too early to say"), "{again}");
        assert_eq!(w.on_disk()[0].state, PostState::Sent);

        w.t.fake.hide_new(false);
        wait_ms(3_000).await;
        if was_taken == 1 {
            assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
        } else {
            assert_eq!(w.stages(), [PostStage::Unclear]);
        }
        wait_ms(600_000).await;
        assert_eq!(w.count("post"), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn only_the_user_sends_a_missing_comment_again() {
    let w = writer().await;
    w.t.fake.on_post(lost(0));
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    w.send_it(&mut window).await;

    wait_ms(61_000).await;

    assert_eq!(w.stages(), [PostStage::Missing]);
    let mut open = w.open(window.page.id).await;
    let note = &open.page.form.notes[0];
    assert!(note.starts_with("Jira doesn't show this"), "{note}");
    w.t.fake.on_post(Reply::default());
    let looks = w.count("look");
    let (question, agree) = w.question(&mut open).await;
    assert!(w.count("look") > looks, "it looks before it asks");
    let warning = "An earlier try didn't show up in Jira. If it still does, this is there twice.";
    assert!(question.starts_with(warning), "{question}");
    assert_eq!(w.send(&mut open, Some(agree)).await, done(SENT));
    assert_eq!(w.count("post"), 2);
}

/// The first try was late, but it worked.
#[tokio::test(start_paused = true)]
async fn a_comment_that_shows_up_late_is_not_sent_again() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    assert_eq!(w.stages(), [PostStage::Missing]);
    w.t.fake.hide_new(false);

    let answer = w.send(&mut window, None).await;

    let found = "Jira's answer got lost, but PAY-142 has your comment.";
    assert_eq!(answer, done(found));
    assert_eq!(w.count("post"), 1);
    assert_eq!(w.on_disk(), []);
}

/// What the user typed after the lost try isn't what Jira has.
#[tokio::test(start_paused = true)]
async fn words_after_a_lost_try_are_kept_on_their_own() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    let mut window = window.typed("Done, and tested");
    w.keep(&mut window).await;
    w.t.fake.hide_new(false);

    let answer = w.send(&mut window, None).await;

    let PostAnswer::Done(text) = answer else {
        panic!("{answer:?}")
    };
    assert!(text.ends_with("What you changed since is kept on its own."));
    assert_eq!(w.texts(), ["Done, and tested"]);
    assert_eq!(w.stages(), [PostStage::Writing]);
    assert_eq!(w.count("post"), 1);
}

/// The engine ended while the answer was on its way.
#[tokio::test(start_paused = true)]
async fn the_next_start_looks_for_a_comment_without_an_answer() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    w.send_it(&mut window).await;

    let w = w.restarted().await;

    assert_eq!(w.stages(), [PostStage::Unclear]);
    wait_ms(3_000).await;
    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
    assert_eq!(w.count("post"), 1);
}

#[tokio::test(start_paused = true)]
async fn the_state_is_on_disk_before_jira_gets_anything() {
    let w = writer().await;
    w.t.fake.on_post(super::fake::reading_after(5));
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    let (_, agree) = w.question(&mut window).await;
    let engine = w.t.engine.clone();
    let post = window.post(&[]);
    let request = crate::domain::PostRequest::Send {
        post,
        agreed: Some(agree),
    };
    let sending = tokio::spawn(async move { engine.post(None, request).await });
    while w.count("post") == 0 {
        wait_ms(10).await;
    }

    assert_eq!(w.on_disk()[0].state, PostState::Sent);
    assert_eq!(w.stages(), [PostStage::Sending]);

    assert_eq!(sending.await.expect("no panic"), done(SENT));
}

#[tokio::test(start_paused = true)]
async fn the_log_says_what_and_where_but_not_the_words() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    w.send_it(&mut window.typed("Private words")).await;
    let window = w.start(STORY, PostKind::Time).await;
    let input = PostInput {
        text: "More private words".into(),
        spent: "1h 30m".into(),
        started: "2026-12-24 09:30".into(),
        ..window.input.clone()
    };
    let mut window = Window { input, ..window };
    let (question, agree) = w.question(&mut window).await;
    let start = "Log 1h 30m on PAY-142, from 2026-12-24 09:30 on?";
    assert!(question.starts_with(start), "{question}");
    let end = "The remaining estimate goes down by the same time.";
    assert!(question.ends_with(end), "{question}");
    let answer = w.send(&mut window, Some(agree)).await;
    assert_eq!(answer, done("Logged 1h 30m on PAY-142."));

    let log = w.t.now().log.clone();
    let named = |what: &str| {
        let mut entries = log.iter();
        let entry = entries.find(|x| x.what == what).expect("an entry");
        (entry.target.clone(), entry.result.clone())
    };
    let ok = (Some(STORY.to_string()), "ok".to_string());
    assert_eq!(named("comment"), ok);
    assert_eq!(named("log 1h 30m"), ok);
    assert!(!format!("{log:?}").contains("rivate words"));
}

#[tokio::test(start_paused = true)]
async fn an_answer_names_its_author_and_keeps_the_limits() {
    let w = writer().await;
    // The one that only developers see.
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    assert_eq!(window.input.text, "@Priya ");

    let (question, agree) = {
        let mut window = window.clone().typed("@Priya Thanks!");
        let asked = w.question(&mut window).await;
        let sent = w.send(&mut window, Some(asked.1)).await;
        assert_eq!(sent, done("Your answer is on PAY-139."));
        asked
    };

    assert!(!agree.is_nil());
    let lines = [
        "Send this answer to “Priya” on PAY-139?",
        "Who sees it: only the role “Developers”.",
        "Gets a message: “Priya”.",
        "It can't be undone here.",
    ];
    assert_eq!(question, lines.join("\n"));
    let key = crate::domain::StoryKey(TALK.into());
    let story = w.t.fake.world.jira.details(&key, None).await;
    let last = story.expect("a story").comments.pop().expect("a comment");
    assert_eq!(last.audience.expect("limits").name, "Developers");
}
