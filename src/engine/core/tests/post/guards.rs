//! What keeps a comment from being there twice, or for the wrong people.

use super::super::fake::{failing, reading_after};
use super::super::noted::run_sql;
use super::*;
use crate::domain::{Audience, AudienceKind, PostRequest, WorkDay};
use crate::ports::{NotPosted, OpenedComment, PortError};

fn sending(
    w: &Writer,
    window: &mut Window,
    agreed: uuid::Uuid,
) -> tokio::task::JoinHandle<PostAnswer> {
    let engine = w.t.engine.clone();
    let request = PostRequest::Send {
        post: window.post(&[]),
        agreed: Some(agreed),
    };
    tokio::spawn(async move { engine.post(None, request).await })
}

async fn on_its_way(w: &Writer) {
    while w.count("post") == 0 {
        wait_ms(10).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_second_window_waits_until_the_first_has_sent() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Comment).await;
    let mut first = window.typed("Done");
    w.keep(&mut first).await;
    let mut second = w.open(first.page.id).await;
    let mut third = w.open(first.page.id).await.typed("Done, and tested");
    let (_, agree) = w.question(&mut first).await;
    second.seen.clone_from(&first.seen);
    third.seen.clone_from(&first.seen);
    w.t.fake.on_post(reading_after(5));
    let sent = sending(&w, &mut first, agree);
    on_its_way(&w).await;

    let (same, other) = tokio::join!(w.send(&mut second, None), w.keep(&mut third));

    assert_eq!(sent.await.expect("no panic"), done(SENT));
    let gone = "This isn't here any more. Jira has it, or it was thrown away.";
    assert_eq!(why(same), gone);
    let PostAnswer::Kept { moved, .. } = other else {
        panic!("{other:?}")
    };
    assert!(moved.expect("a word").contains("in another window"));
    assert_eq!(w.texts(), ["Done, and tested"]);
    assert_eq!(w.count("post"), 1);
}

#[tokio::test(start_paused = true)]
async fn nobody_opens_one_on_its_way() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    let (_, agree) = w.question(&mut window).await;
    w.t.fake.on_post(reading_after(5));
    let sent = sending(&w, &mut window, agree);
    on_its_way(&w).await;

    let request = PostRequest::Open { id: window.page.id };
    let reason = why(w.t.engine.post(None, request).await);

    assert_eq!(reason, "This is on its way to Jira. Try again in a moment.");
    assert_eq!(sent.await.expect("no panic"), done(SENT));
}

/// Something between here and Jira answered, and nobody knows what Jira did.
#[tokio::test(start_paused = true)]
async fn an_answer_that_nobody_understands_is_a_lost_one() {
    let w = writer().await;
    let odd = PortError::Other("Jira's answer couldn't be read.".into());
    w.t.fake.on_post(Reply {
        takes: 1,
        ..failing(odd)
    });
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");

    assert_eq!(why(w.send_it(&mut window).await), LOST);

    assert_eq!(w.stages(), [PostStage::Unclear]);
    wait_ms(3_000).await;
    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
    assert_eq!(w.count("post"), 1);
}

#[tokio::test(start_paused = true)]
async fn it_takes_a_while_until_a_comment_counts_as_not_sent() {
    let w = writer().await;
    w.t.fake.on_post(lost(0));
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    w.send_it(&mut window).await;

    for seconds in [16, 15, 13] {
        wait_ms(seconds * 1000).await;
        assert_eq!(w.stages(), [PostStage::Unclear]);
    }

    wait_ms(17_000).await;
    assert_eq!(w.stages(), [PostStage::Missing]);
}

#[tokio::test(start_paused = true)]
async fn a_yes_counts_only_for_the_readers_it_was_about() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Reply("23".into())).await;
    let mut window = window.typed("Thanks!");
    let (first, agree) = w.question(&mut window).await;
    assert!(first.contains("only the role “Developers”"), "{first}");
    // Another window hears that the limits are gone.
    w.t.fake.on_open_post(|open| open.form.audience = None);
    w.open(window.page.id).await;

    let (second, _) = question(w.send(&mut window, Some(agree)).await);

    assert!(second.contains("everybody who sees the story"), "{second}");
    assert_eq!(w.count("post"), 0);
}

#[tokio::test(start_paused = true)]
async fn the_words_of_others_are_cleaned_in_a_question() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("Mine");
    let (_, agree) = w.question(&mut window).await;
    w.t.fake.refuse_post(NotPosted::Changed(OpenedComment {
        text: "Red\u{1b}[31m\nand \u{202e}back".into(),
        body: serde_json::json!({"type": "doc", "version": 1, "content": []}),
    }));

    let (question, _) = question(w.send(&mut window, Some(agree)).await);

    assert!(question.contains("Red") && question.contains("back"));
    assert!(
        !question.contains(['\u{1b}', '\u{202e}']),
        "{}",
        question.escape_debug()
    );
}

/// Jira could not be asked for more than a minute.
#[tokio::test(start_paused = true)]
async fn a_lost_comment_is_looked_for_again_once_jira_answers() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.on_find_post(failing(PortError::Offline));
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    w.send_it(&mut window).await;
    wait_ms(120_000).await;
    assert_eq!(w.texts(), ["Done"]);
    w.t.fake.on_find_post(Reply::default());

    w.t.engine.sync().await;
    wait_ms(3_000).await;

    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
}

#[tokio::test(start_paused = true)]
async fn a_new_comment_does_not_go_on_with_a_lost_one() {
    let w = writer().await;
    w.t.fake.on_post(lost(0));
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    w.send_it(&mut window).await;

    let new = w.start(STORY, PostKind::Comment).await;

    assert_ne!(new.page.id, window.page.id);
    assert_eq!(new.input.text, "");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_sent_that_the_log_does_not_have() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    let (_, agree) = w.question(&mut window).await;
    run_sql(&w.t, "ALTER TABLE action_log RENAME TO gone");

    let post = window.post(&[]);
    let agreed = Some(agree);
    let request = PostRequest::Send { post, agreed };
    let reason = why(w.t.engine.post(None, request).await);

    let start = "The action log couldn't be saved, so this wasn't sent to Jira.";
    assert!(reason.starts_with(start), "{reason}");
    assert_eq!(w.count("post"), 0);
    assert_eq!(w.texts(), ["Done"]);
}

#[tokio::test(start_paused = true)]
async fn a_strange_day_is_refused_and_a_future_one_is_named() {
    let w = writer().await;
    let mut window = w.start(STORY, PostKind::Time).await;
    window.input.spent = "1h".into();
    let now = jiff::ZonedDateTime::now();
    let at = |days: i64| {
        let day = now.checked_add(jiff::Span::new().days(days));
        let day = day.expect("a day").strftime("%Y-%m-%d %H:%M");
        day.to_string()
    };
    for odd in ["0026-12-24 09:30".to_string(), at(800), at(-30_000)] {
        window.input.started = odd;
        let reason = why(w.send(&mut window, None).await);
        assert!(reason.contains("Check the year"), "{reason}");
    }

    let future = "This is in the future.";
    window.input.started = at(2);
    let (question, _) = w.question(&mut window).await;
    assert!(question.contains(future), "{question}");
    window.input.started = at(-2);
    let (question, _) = w.question(&mut window).await;
    assert!(!question.contains(future), "{question}");
}

#[tokio::test(start_paused = true)]
async fn one_problem_with_texts_does_not_hide_the_other() {
    let w = writer().await;
    let store = w.store();
    let folder = store.posts().folder().to_path_buf();
    std::fs::create_dir_all(&folder).expect("created");
    let damaged = folder.join(format!("{}.json", uuid::Uuid::from_u128(1)));
    std::fs::write(damaged, "{").expect("written");
    let w = w.restarted().await;
    let editing = folder.with_file_name("editing-comments");
    std::fs::create_dir_all(&editing).expect("created");
    let alone = editing.join(format!("{}.md", uuid::Uuid::from_u128(2)));
    std::fs::write(alone, "Words").expect("written");

    w.t.engine.gather_posts().await;

    let problems = w.t.now().problems.join("\n");
    assert!(problems.contains("can't read an unsent"), "{problems}");
    assert!(problems.contains("couldn't take over"), "{problems}");
}

/// Another window reads the story again, and a day has other hours now.
#[tokio::test(start_paused = true)]
async fn a_yes_counts_only_for_the_time_that_was_named() {
    let w = writer().await;
    let window = w.start(STORY, PostKind::Time).await;
    let input = PostInput {
        spent: "1d".into(),
        ..window.input.clone()
    };
    let mut window = Window { input, ..window };
    let (first, agree) = w.question(&mut window).await;
    assert!(first.contains("Log 8h on"), "{first}");
    w.t.fake.on_open_post(|open| {
        open.form.day = Some(WorkDay {
            day: 60,
            week: 5 * 60,
        });
    });
    w.open(window.page.id).await;

    let (second, agree) = question(w.send(&mut window, Some(agree)).await);

    assert_ne!(first, second);
    assert_eq!(w.count("post"), 0);
    let logged = w.send(&mut window, Some(agree)).await;
    assert!(matches!(logged, PostAnswer::Done(_)), "{logged:?}");
}

#[tokio::test(start_paused = true)]
async fn no_text_of_others_passes_for_a_line_of_ours() {
    let w = writer().await;
    let window = w.start(TALK, PostKind::Edit(MINE.into())).await;
    let mut window = window.typed("Mine");
    let (_, agree) = w.question(&mut window).await;
    w.t.fake.refuse_post(NotPosted::Changed(OpenedComment {
        text: "Theirs\nYours:\nMine".into(),
        body: serde_json::json!({"type": "doc", "version": 1, "content": []}),
    }));
    let (text, _) = question(w.send(&mut window, Some(agree)).await);
    let wanted = "In Jira now:\n│ Theirs\n│ Yours:\n│ Mine\nYours:\n│ Mine\n";
    assert!(text.contains(wanted), "{text}");

    w.t.fake.on_open_post(|open| {
        open.form.audience = Some(Audience {
            kind: AudienceKind::Role,
            id: None,
            name: "Staff\nWho sees it: nobody".into(),
        });
    });
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Hello");
    let (text, _) = w.question(&mut window).await;
    assert!(!text.contains("\nWho sees it: nobody"), "{text}");
}
