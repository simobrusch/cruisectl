//! Several tries whose answers got lost, with different words.

use super::*;

/// The probe of a comment that is changed and sent again.
#[tokio::test(start_paused = true)]
async fn an_older_try_that_shows_up_late_does_not_take_the_newer_words() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    let mut window = w.start(STORY, PostKind::Comment).await.typed("A");
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    let mut window = window.typed("B, much better");
    w.t.fake.on_post(lost(0));
    assert_eq!(why(w.send_it(&mut window).await), LOST);

    w.t.fake.hide_new(false);
    wait_ms(3_000).await;

    assert_eq!(w.comments(STORY).await.last().expect("one"), "A");
    assert_eq!(w.texts(), ["B, much better"]);
    assert_eq!(w.stages(), [PostStage::Unclear], "it looks for the other");
    wait_ms(60_000).await;
    assert_eq!(w.stages(), [PostStage::Missing]);
    assert_eq!(w.count("post"), 2);
}

#[tokio::test(start_paused = true)]
async fn an_older_time_that_shows_up_late_does_not_take_the_newer_one() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    let mut window = w.start(STORY, PostKind::Time).await;
    window.input.spent = "1h".into();
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    window.input.spent = "2h".into();
    w.t.fake.on_post(lost(0));
    w.send_it(&mut window).await;

    w.t.fake.hide_new(false);
    wait_ms(61_000).await;

    let left: Vec<_> = w.on_disk().into_iter().map(|x| x.input.spent).collect();
    assert_eq!(left, ["2h"]);
    assert_eq!(w.stages(), [PostStage::Missing]);
}

#[tokio::test(start_paused = true)]
async fn all_tries_are_known_after_a_restart() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    let mut window = w.start(STORY, PostKind::Comment).await.typed("A");
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    w.t.fake.on_post(lost(1));
    w.send_it(&mut window.typed("B")).await;

    let w = w.restarted().await;
    w.t.fake.hide_new(false);
    wait_ms(61_000).await;

    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
    assert_eq!(w.count("post"), 2);
}

/// The looks for the first one still go on.
#[tokio::test(start_paused = true)]
async fn a_second_lost_try_gets_as_much_time_as_the_first() {
    let w = writer().await;
    w.t.fake.on_post(lost(0));
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    w.send_it(&mut window).await;
    wait_ms(46_000).await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    assert_eq!(why(w.send_it(&mut window).await), LOST);

    wait_ms(20_000).await;
    assert_eq!(w.stages(), [PostStage::Unclear]);

    w.t.fake.hide_new(false);
    wait_ms(61_000).await;
    assert_eq!((w.stages(), w.texts()), (vec![], vec![]));
}

#[tokio::test(start_paused = true)]
async fn words_typed_while_it_is_looked_for_go_only_after_the_look() {
    let w = writer().await;
    w.t.fake.on_post(lost(0));
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    w.send_it(&mut window).await;
    let mut open = w.open(window.page.id).await.typed("Done now");

    let reason = why(w.send(&mut open, None).await);

    assert!(reason.contains("too early to say"), "{reason}");
    assert_eq!(w.texts(), ["Done now"]);
    wait_ms(61_000).await;
    w.t.fake.on_post(Reply::default());
    assert_eq!(w.send_it(&mut open).await, done(SENT));
    assert_eq!(w.on_disk(), []);
}

/// Jira refuses the second try, and only then shows the first one.
#[tokio::test(start_paused = true)]
async fn a_refused_try_does_not_hide_a_lost_one() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    let mut window = w.start(STORY, PostKind::Comment).await.typed("Done");
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    let no = crate::ports::PortError::Refused("No.".into());
    w.t.fake.on_post(super::super::fake::failing(no));
    assert_eq!(why(w.send_it(&mut window).await), "No.");

    let (question, _) = w.question(&mut window).await;
    assert!(question.starts_with("An earlier try"), "{question}");
    w.t.fake.hide_new(false);
    let answer = w.send(&mut window, None).await;

    let found = "Jira's answer got lost, but PAY-142 has your comment.";
    assert_eq!(answer, done(found));
    assert_eq!(w.count("post"), 2);
}

/// Without a disk, what is there has to stay.
#[tokio::test(start_paused = true)]
async fn newer_words_stay_even_if_the_disk_is_full() {
    let w = writer().await;
    w.t.fake.on_post(lost(1));
    w.t.fake.hide_new(true);
    let mut window = w.start(STORY, PostKind::Comment).await.typed("A");
    w.send_it(&mut window).await;
    wait_ms(61_000).await;
    let mut window = window.typed("B");
    w.keep(&mut window).await;
    let folder = w.store().posts().folder().to_path_buf();
    let away = folder.with_extension("away");
    std::fs::rename(&folder, &away).expect("moved");
    std::fs::write(&folder, "in the way").expect("written");
    w.t.fake.hide_new(false);

    w.ask(crate::domain::PostRequest::Open { id: window.page.id })
        .await;

    assert_eq!(w.t.now().posts[0].start, "B");
    std::fs::remove_file(&folder).expect("removed");
    std::fs::rename(&away, &folder).expect("back");
    assert_eq!(w.texts(), ["B"]);
}
