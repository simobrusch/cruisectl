//! A text that Jira may have can always be read and thrown away.

use super::super::fake::failing;
use super::*;
use crate::domain::{Audience, AudienceKind, PostRequest};
use crate::ports::{PortError, Posted};

fn developers() -> Audience {
    Audience {
        kind: AudienceKind::Role,
        id: Some("10001".into()),
        name: "Developers".into(),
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
    w.t.fake.post_as(Posted::OtherReaders(None));

    let answer = w.send(&mut window, Some(agree)).await;

    let PostAnswer::Careful(text) = answer else {
        panic!("{answer:?}")
    };
    for part in [
        "Your comment on PAY-139 is changed.",
        "who sees it is different now",
        "Before: only the role Developers.",
        "Now: everybody who sees the story.",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert_eq!(w.on_disk(), [], "Jira has it");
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

    let answer = w.ask(PostRequest::Open { id: window.page.id }).await;

    let PostAnswer::Careful(text) = answer else {
        panic!("{answer:?}")
    };
    let part = "Before, it was only the role Developers.";
    assert!(text.contains(part), "{text}");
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

    let readers = "Who sees it: only the role Developers.";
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
    let request = PostRequest::Start {
        key: crate::domain::StoryKey("PAY-133".into()),
        kind: PostKind::Comment,
    };
    let reason = why(w.ask(request).await);
    assert_eq!(reason, "This comment was deleted in Jira.");
}
