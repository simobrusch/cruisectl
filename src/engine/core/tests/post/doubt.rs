//! A text that Jira may have can always be read and thrown away.

use super::super::fake::failing;
use super::*;
use crate::domain::{Audience, AudienceKind, PostNotice, PostRequest};
use crate::ports::{PortError, Posted};

fn developers() -> Audience {
    Audience {
        kind: AudienceKind::Role,
        id: Some("10001".into()),
        name: "Developers".into(),
    }
}

const UNKNOWN: Posted = Posted::UnknownReaders { comment: None };

fn careful(answer: PostAnswer) -> PostNotice {
    match answer {
        PostAnswer::Careful(notice) => *notice,
        other => panic!("a warning, not {other:?}"),
    }
}

async fn lost_one(w: &Writer) -> Window {
    w.t.fake.on_post(lost(0));
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    assert_eq!(why(w.send_it(&mut window).await), LOST);
    window
}

#[tokio::test(start_paused = true)]
async fn a_text_can_be_read_while_cruisectl_looks_for_it() {
    let w = writer().await;
    let window = lost_one(&w).await;

    let open = w.open(window.page.id).await;

    assert_eq!(open.input.text, "Done");
    let note = &open.page.form.notes[0];
    assert!(note.contains("too early to say"), "{note}");
    assert!(open.page.may_be_there);
}

#[tokio::test(start_paused = true)]
async fn after_a_minute_a_failing_look_says_why() {
    let w = writer().await;
    let window = lost_one(&w).await;
    let gone = "The story doesn't exist any more.";
    w.t.fake
        .on_find_post(failing(PortError::Refused(gone.into())));
    wait_ms(3_600_000).await;

    assert_eq!(w.stages(), [PostStage::Unknown(gone.into())]);
    let open = w.open(window.page.id).await;
    assert_eq!(open.input.text, "Done");
    let note = &open.page.form.notes[0];
    assert!(note.contains("can't find out whether Jira has"), "{note}");
    assert!(note.contains(gone) && !note.contains("early"), "{note}");

    assert_eq!(w.ask(open.drop_it()).await, done(""));
    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
}

/// This window was open before the other one sent the comment.
#[tokio::test(start_paused = true)]
async fn what_jira_may_have_is_only_thrown_away_after_a_warning() {
    let w = writer().await;
    let window = lost_one(&w).await;
    assert!(!window.page.may_be_there);

    let (question, _) = loss(w.ask(window.drop_it()).await);

    assert!(question.starts_with("Jira may have this"), "{question}");
    assert_eq!(w.texts(), ["Done"]);
    let open = w.open(window.page.id).await;
    assert_eq!(w.ask(open.drop_it()).await, done(""));
    assert_eq!(w.texts(), [] as [String; 0]);
}

#[tokio::test(start_paused = true)]
async fn an_edit_that_others_see_now_is_said_loudly() {
    let w = writer().await;
    w.t.fake
        .on_open_post(|open| open.form.audience = Some(developers()));
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("No, never.");
    // The demo changes the comment before the first one arrives.
    let (_, agree) = question(w.send_it(&mut window).await);
    w.t.fake.post_as(Posted::OtherReaders {
        now: None,
        comment: None,
    });

    let answer = w.send(&mut window, Some(agree)).await;

    let notice = careful(answer);
    for part in [
        "Your comment on PAY-139 is changed.",
        "who sees it is different from what you were told",
        "You were told: only the role “Developers”.",
        "Now: everybody who sees the story.",
    ] {
        assert!(notice.text.contains(part), "{part} in {}", notice.text);
    }
    assert_eq!(notice.comment.as_deref(), Some(MINE));
    assert_eq!(w.stages(), [PostStage::Arrived], "until it was read");
    let log = w.t.now().log.clone();
    assert_eq!(log[0].result, "ok, but others see it now");
}

#[tokio::test(start_paused = true)]
async fn nobody_checked_who_sees_an_edit_with_a_lost_answer() {
    let w = writer().await;
    w.t.fake
        .on_open_post(|open| open.form.audience = Some(developers()));
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("No, never.");
    let (_, agree) = question(w.send_it(&mut window).await);
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    w.send(&mut window, Some(agree)).await;
    w.t.fake.hide_new(false);
    w.t.fake.find_as(UNKNOWN);

    let text = careful(w.ask(PostRequest::Open { id: window.page.id }).await).text;

    for part in [
        "PAY-139 has your change",
        "doesn't know who sees it now",
        "You were told: only the role “Developers”.",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
}

/// The first look finds it, long before the user opens it again.
#[tokio::test(start_paused = true)]
async fn nobody_checked_who_sees_an_edit_that_a_look_found() {
    let w = writer().await;
    w.t.fake
        .on_open_post(|open| open.form.audience = Some(developers()));
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("No, never.");
    let (_, agree) = question(w.send_it(&mut window).await);
    w.t.fake.on_post(lost(1));
    w.t.fake.find_as(UNKNOWN);
    w.send(&mut window, Some(agree)).await;

    wait_ms(3_000).await;

    assert_eq!(w.stages(), [PostStage::Arrived]);
    let end = w.t.now().log[0].result.clone();
    assert_eq!(end, "ok, but it's unclear who sees it");
    let w = w.restarted().await;
    let id = w.t.now().posts[0].id;
    let notice = careful(w.ask(PostRequest::Open { id }).await);
    assert!(notice.text.contains("doesn't know who sees it now"));
    assert_eq!(w.stages(), [PostStage::Arrived], "nobody has read it yet");
    let next = w.start(TALK, PostKind::Edit(MINE.into())).await;
    assert_ne!(next.page.id, id, "it isn't a draft");

    assert_eq!(w.ask(PostRequest::Shown { id }).await, done(""));
    assert_eq!((w.stages(), w.on_disk()), (vec![], vec![]));
}

/// The look has compared who sees it.
#[tokio::test(start_paused = true)]
async fn nothing_is_left_of_a_lost_comment_that_the_right_people_see() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    w.t.fake.on_post(lost(1));
    w.send_it(&mut window).await;

    wait_ms(3_000).await;

    assert_eq!((w.stages(), w.on_disk()), (vec![], vec![]));
    assert_eq!(w.t.now().log[0].result, "ok, Jira has it");
}

/// Jira has the first words, and the newer ones are still a draft.
#[tokio::test(start_paused = true)]
async fn a_warning_does_not_take_the_newer_words() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    w.t.fake.on_post(lost(1));
    w.t.fake.find_as(UNKNOWN);
    w.send_it(&mut window).await;
    window.input.text = "Thanks a lot!".into();
    w.keep(&mut window).await;

    wait_ms(3_000).await;

    assert_eq!(w.stages(), [PostStage::Writing, PostStage::Arrived]);
    assert_eq!(w.texts(), ["Thanks a lot!", "Thanks!"]);
}

/// The yes was for other words.
#[tokio::test(start_paused = true)]
async fn a_yes_to_replace_counts_for_one_send() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("No, never.");
    let (both, agree) = question(w.send_it(&mut window).await);
    assert!(both.contains("Yours would take its place"), "{both}");
    let refusal = PortError::Refused("Too long.".into());
    w.t.fake.refuse_post(refusal.into());
    assert_eq!(why(w.send(&mut window, Some(agree)).await), "Too long.");

    let w = w.restarted().await;
    let mut open = w.open(window.page.id).await.typed("Something else.");
    let (question, _) = question(w.send_it(&mut open).await);

    for part in ["changed in Jira since", "Something else.", "take its place"] {
        assert!(question.contains(part), "{part} in {question}");
    }
    assert_eq!(w.count("post"), 3);
}

/// A crash while it is sent.
#[tokio::test(start_paused = true)]
async fn a_restart_drops_the_yes_to_replace() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("No, never.");
    let (_, agree) = question(w.send_it(&mut window).await);
    let before = w.on_disk()[0].opened.clone();
    w.t.fake.on_post(lost(0));

    w.send(&mut window, Some(agree)).await;

    assert_eq!(w.on_disk()[0].opened, before);
}

/// The first try had the same words, but they told nobody.
#[tokio::test(start_paused = true)]
async fn a_mention_that_was_added_after_a_lost_try_is_not_dropped() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await;
    let person = window.page.form.people[0].clone();
    window.input.text = format!("@{} look", person.name);
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    w.send_it(&mut window).await;
    window.input.people = vec![person];
    w.keep(&mut window).await;
    w.t.fake.hide_new(false);

    w.send(&mut window, None).await;

    assert_eq!(w.on_disk().len(), 1, "the mention is still the user's");
}

/// Jira had it, but the engine ended before it could say so.
#[tokio::test(start_paused = true)]
async fn after_a_new_start_the_question_warns_of_a_second_one() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut window = window.typed("Done");
    let w = w.restarted().await;
    w.keep(&mut window).await;

    let (question, _) = w.question(&mut window).await;

    let warning = "The engine started anew since you opened this. If you have sent it already, \
                   this is there twice.";
    assert!(question.starts_with(warning), "{question}");
    let w = w.restarted().await;
    let mut open = w.open(window.page.id).await.typed("Done!");
    let (question, _) = w.question(&mut open).await;
    assert!(question.starts_with(warning), "{question}");
}

#[tokio::test(start_paused = true)]
async fn an_answer_to_a_deleted_comment_goes_out_after_a_restart() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    w.keep(&mut window).await;
    let w = w.restarted().await;
    w.t.fake.on_open_post(|open| {
        open.is_gone = true;
        open.form.audience = None;
        open.form.answered = None;
    });

    let mut open = w.open(window.page.id).await;
    let notes = open.page.form.notes.join("\n");
    assert!(notes.contains("was deleted in Jira"), "{notes}");
    let (question, agree) = w.question(&mut open).await;

    let readers = "Who sees it: only the role “Developers”.";
    assert!(question.contains(readers), "{question}");
    let sent = w.send(&mut open, Some(agree)).await;
    assert_eq!(sent, done("Your answer is on PAY-139."));
}

#[tokio::test(start_paused = true)]
async fn an_answer_whose_readers_nobody_knows_is_not_sent() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    let w = w.restarted().await;
    w.t.fake.on_open_post(|open| open.is_gone = true);
    w.keep(&mut window).await;

    let reason = why(w.send(&mut window, None).await);

    assert!(reason.contains("doesn't know who saw it"), "{reason}");
    assert_eq!(w.texts(), ["Thanks!"]);
    let open = w.open(window.page.id).await;
    assert_eq!(open.page.form.readers(), "not known");
    let request = PostRequest::Start {
        key: crate::domain::StoryKey("PAY-133".into()),
        kind: PostKind::Comment,
    };
    let reason = why(w.ask(request).await);
    assert_eq!(reason, "This comment was deleted in Jira.");
}
