//! How a deed ended that GitHub had only taken, or of which nobody knew.

use std::thread;

use uuid::Uuid;

use super::super::create::support::drafts;
use super::follow::{merge_and_delete, merged};
use super::known::{UNSURE, unclear};
use super::texts::{keep, kept, restarted, world};
use super::*;
use crate::domain::{Ended, Snapshot};

fn with_text(errand: Errand) -> Errand {
    Errand {
        text: Some(Uuid::from_u128(7).into()),
        ..errand
    }
}

/// A merge with its text that GitHub has only taken so far.
async fn taken() -> (World, Errand, Timestamp) {
    let w = world().await;
    let errand = with_text(merge(&w.pr()).into());
    w.hands.answer(Ok(Made::Pending(Some("m7".into()))));
    match w.agree_to(1, &errand).await {
        ActionOutcome::Taken { since, .. } => (w, errand, since),
        other => panic!("{other:?}"),
    }
}

/// Whether those were made that ended after this time.
fn ended_after(ended: &[Ended], since: Timestamp) -> Vec<bool> {
    let newer = ended.iter().filter(|ended| ended.since > since);
    newer.map(|ended| ended.is_made).collect()
}

/// Like a connection, which can see every state in between.
fn listen(w: &World) -> thread::JoinHandle<Snapshot> {
    let mut updates = w.t.engine.subscribe();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread();
        let runtime = { runtime }.enable_time().build().expect("a runtime");
        let listening = async {
            loop {
                updates.changed().await.expect("an engine");
                let now = updates.borrow_and_update().clone();
                if now.doubts.is_empty() {
                    return (*now).clone();
                }
            }
        };
        let limit = Duration::from_secs(20);
        let heard = runtime.block_on(async { tokio::time::timeout(limit, listening).await });
        heard.expect("an end")
    })
}

#[tokio::test(start_paused = true)]
async fn whoever_hears_of_a_late_merge_hears_that_it_worked() {
    for _ in 0..5 {
        let (w, _, since) = taken().await;
        w.hands.find(Ok(Found::Made(merged())));
        let listener = listen(&w);

        w.t.engine.sync().await;
        wait_ms(100).await;

        let heard = listener.join().expect("no panic");
        assert_eq!(heard.texts, []);
        assert_eq!(ended_after(&heard.ended, since), [true]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_text_that_is_there_is_not_offered_while_the_second_deed_runs() {
    let w = world().await;
    let errand = with_text(merge_and_delete(&w.pr()));
    w.hands.answer(Ok(merged()));
    w.hands.take_seconds(5);
    w.order(1, &errand, &Consent::None).await;
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let doing = async move { engine.do_deed(client, 1, Some(&me), errand, &YES).await };
    let task = tokio::spawn(doing);
    wait_ms(6_000).await;
    assert_eq!(w.hands.deeds().len(), 2);

    assert_eq!(kept(&w), []);

    task.await.expect("no panic");
    assert_eq!(kept(&w), []);
}

#[tokio::test(start_paused = true)]
async fn whoever_hears_of_a_late_refusal_gets_the_text() {
    let (w, errand, since) = taken().await;
    assert_eq!(kept(&w), []);
    assert_eq!(w.t.now().ended, []);
    w.hands
        .find(Ok(Found::NotMade(Some("A check failed.".into()))));

    w.t.engine.sync().await;
    wait_ms(100).await;

    assert_eq!(ended_after(&w.t.now().ended, since), [false]);
    assert_eq!(kept(&w), [(Uuid::from_u128(7), errand.deed)]);
}

/// Not only hidden, or it would be offered once nobody remembers the deed.
#[tokio::test(start_paused = true)]
async fn a_later_look_that_finds_it_takes_the_text_from_the_disk() {
    let (w, ..) = taken().await;
    assert_eq!(drafts(&w.t.dir).texts().expect("read").texts.len(), 1);
    w.hands.find(Ok(Found::Made(merged())));

    w.t.engine.sync().await;
    wait_ms(100).await;

    assert_eq!(drafts(&w.t.dir).texts().expect("read").texts, []);
}

#[tokio::test(start_paused = true)]
async fn what_the_user_saw_there_ends_the_doubt_and_the_text() {
    let (w, _, since) = taken().await;
    let doubt = w.t.now().doubts[0].clone();

    w.t.engine.settle(&doubt.id, doubt.at, true).await;

    assert_eq!(kept(&w), []);
    assert_eq!(ended_after(&w.t.now().ended, since), [true]);
    assert_eq!(w.t.now().doubts, []);
    assert_eq!(w.last_line().result, "You saw it on GitHub.");
    // Not only hidden, and not only gone with the next start.
    assert_eq!(drafts(&w.t.dir).texts().expect("read").texts, []);
    w.t.engine.saved().await;
    let w = restarted(w).await;
    assert_eq!(kept(&w), []);
    assert_eq!(ended_after(&w.t.now().ended, since), [true]);
}

#[tokio::test(start_paused = true)]
async fn what_the_user_did_not_see_there_can_be_sent_again() {
    let (w, errand, since) = taken().await;
    let doubt = w.t.now().doubts[0].clone();

    w.t.engine.settle(&doubt.id, doubt.at, false).await;

    assert_eq!(ended_after(&w.t.now().ended, since), [false]);
    assert_eq!(kept(&w), [(Uuid::from_u128(7), errand.deed.clone())]);
    assert_eq!(w.last_line().result, "You didn't see it on GitHub.");
    let question = w.ask(2, &errand.deed).await;
    assert!(question.starts_with("Merge "), "{question}");
}

/// The window was slow, and the user has sent it again since.
#[tokio::test(start_paused = true)]
async fn a_newer_try_is_not_settled_with_an_older_one() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    let old = w.t.now().doubts[0].clone();
    wait_ms(10).await;
    std::thread::sleep(Duration::from_millis(2));
    w.hands.answer(Err(lost()));
    w.say(1, &deed, &YES).await;

    w.t.engine.settle(&old.id, old.at, true).await;

    assert_eq!(w.t.now().doubts.len(), 1);
    assert!(w.ask(2, &deed).await.starts_with(UNSURE));
}

/// It would go out though it's settled, or the question would be another one.
#[tokio::test(start_paused = true)]
async fn a_deed_that_waits_to_be_sent_again_is_not_settled() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    let doubt = w.t.now().doubts[0].clone();
    w.hands.take_seconds(5);
    let first = w.begin(2, &known::saying(&w.pr().id, "First.")).await;
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let errand = deed.clone().into();
    let doing = async move { engine.do_deed(client, 1, Some(&me), errand, &YES).await };
    let again = tokio::spawn(doing);
    wait_ms(1_000).await;

    w.t.engine.settle(&doubt.id, doubt.at, false).await;

    assert_eq!(w.t.now().doubts, [doubt]);
    first.await.expect("no panic");
    let again = again.await.expect("no panic");
    assert!(matches!(again, ActionOutcome::Made { .. }), "{again:?}");
}

/// A window goes by the newest state, and would wait for this end forever.
#[tokio::test(start_paused = true)]
async fn an_end_is_newer_than_the_doubt_even_if_the_clock_was_set_back() {
    let w = World::new().await;
    unclear(&w, 1, &comment(&w.pr().id)).await;
    w.t.engine.saved().await;
    w.wait_minutes(-60);
    let w = w.after_a_crash().await;
    let doubt = w.t.now().doubts[0].clone();

    w.t.engine.settle(&doubt.id, doubt.at, false).await;

    assert_eq!(ended_after(&w.t.now().ended, doubt.since), [false]);
}

/// A slow window says that it saw the first one.
#[tokio::test(start_paused = true)]
async fn a_text_written_again_stays_when_somebody_saw_the_first_one() {
    let (w, errand, _) = taken().await;
    let doubt = w.t.now().doubts[0].clone();
    w.t.engine.settle(&doubt.id, doubt.at, true).await;
    let id = Uuid::from_u128(8);
    keep(&w, id, &errand.deed).await;

    w.t.engine.settle(&doubt.id, doubt.at, true).await;

    assert_eq!(kept(&w), [(id, errand.deed)]);
}
