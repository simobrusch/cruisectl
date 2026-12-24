//! The same deed once more. What became of the last try never passes for what
//! became of the new one.

use super::follow::{delete_branch, merge_and_delete, merged};
use super::known::{UNSURE, unclear};
use super::*;
use crate::domain::fixtures::lena;

const DAYS: i64 = 24 * 60;

/// A comment of which nobody knows what became so many minutes ago.
async fn unclear_since(minutes: i64) -> (World, Deed) {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    w.t.engine.saved().await;
    w.wait_minutes(minutes);
    (w.after_a_crash().await, deed)
}

#[tokio::test(start_paused = true)]
async fn an_old_try_that_worked_is_no_answer_to_a_new_wish() {
    let (w, deed) = unclear_since(3 * DAYS).await;
    w.hands.find(Ok(Found::Made(Made::Done)));

    let question = w.ask(2, &deed).await;

    let start = "Your try 3 days ago did work. Post it again?\nPost this comment on ";
    assert!(question.starts_with(start), "{question}");
    assert_eq!(w.hands.deeds().len(), 1);
    let sent = w.say(2, &deed, &YES).await;
    assert!(matches!(sent, ActionOutcome::Made { .. }), "{sent:?}");
    assert_eq!(w.hands.deeds().len(), 2);
}

/// It was found just now, but sent before.
#[tokio::test(start_paused = true)]
async fn how_long_ago_counts_from_when_it_was_sent() {
    let (w, deed) = unclear_since(5).await;
    w.hands.find(Ok(Found::Made(Made::Done)));

    let question = w.ask(2, &deed).await;

    let start = "The same comment was posted 5 minutes ago. Post it again?";
    assert!(question.starts_with(start), "{question}");
}

#[tokio::test(start_paused = true)]
async fn only_a_try_of_the_last_two_minutes_can_be_the_answer() {
    for (minutes, is_answer) in [(1, true), (3, false)] {
        let (w, deed) = unclear_since(minutes).await;
        w.hands.find(Ok(Found::Made(Made::Done)));

        let outcome = w.say(2, &deed, &Consent::None).await;

        let is_made = matches!(outcome, ActionOutcome::Made { .. });
        assert_eq!(is_made, is_answer, "{minutes}: {outcome:?}");
    }
}

/// Either of them may have worked, so what is there can be from the first one.
#[tokio::test(start_paused = true)]
async fn a_second_try_is_looked_for_since_the_first_one() {
    let (w, deed) = unclear_since(3 * DAYS).await;
    let first = w.hands.told.lock().expect("lock")[0].since;
    let later = Timestamp::now() + SignedDuration::from_hours(1);
    *w.hands.clock.lock().expect("lock") = Some(later);
    w.ask(2, &deed).await;
    w.hands.answer(Err(lost()));
    w.hands.find(Ok(Found::Made(Made::Done)));

    let outcome = w.say(2, &deed, &YES).await;

    let told = w.hands.told.lock().expect("lock").last().cloned();
    assert_eq!(told.expect("a look").since, first);
    let ActionOutcome::Made { text, is_whole, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(!is_whole);
    let start = "One of your tries worked, but nobody knows which one: comment, shop/";
    assert!(text.starts_with(start), "{text}");
    assert_eq!(w.last_line().result, "One of the tries worked.");
}

/// Somebody has settled it while GitHub was asked.
#[tokio::test(start_paused = true)]
async fn a_look_that_is_too_late_changes_nothing() {
    let (w, deed) = unclear_since(5).await;
    let doubt = w.t.now().doubts[0].clone();
    *w.hands.looks_for.lock().expect("lock") = Duration::from_secs(5);
    w.hands.find(Ok(Found::Made(Made::Done)));
    let (engine, client, me) = (w.t.engine.clone(), w.t.me, w.login());
    let errand = deed.clone().into();
    let doing = async move {
        let none = Consent::None;
        engine.do_deed(client, 2, Some(&me), errand, &none).await
    };
    let task = tokio::spawn(doing);
    wait_ms(1_000).await;
    w.t.engine.settle(&doubt.id, doubt.at, false).await;

    let outcome = task.await.expect("no panic");

    let NeedsConfirmation(question) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(question.starts_with("Post this comment"), "{question}");
    assert!(w.t.now().ended.iter().all(|ended| !ended.is_made));
}

#[tokio::test(start_paused = true)]
async fn a_second_try_keeps_what_github_named() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    w.hands.answer(Ok(Made::Pending(Some("m7".into()))));
    w.agree(1, &deed).await;
    w.hands.answer(Err(lost()));

    w.agree(2, &deed).await;

    assert_eq!(w.hands.deeds().len(), 2);
    let told = w.hands.told.lock().expect("lock").last().cloned();
    assert_eq!(told.expect("a look").id, Some("m7".into()));
}

#[tokio::test(start_paused = true)]
async fn a_doubt_of_another_login_is_named_but_never_looked_for() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    let looks = w.hands.look_count();
    w.tell(|data| data.me = Some(lena())).await;
    w.t.engine.sync().await;
    assert_eq!(w.login(), lena().id);

    let question = w.ask(2, &deed).await;

    let name = crate::domain::fixtures::alex().name;
    let start = format!("Nobody knows whether this worked as {name}.");
    assert!(question.starts_with(&start), "{question}");
    assert_eq!(w.hands.look_count(), looks);
    let other = known::saying(&w.pr().id, "Another one.");
    let question = w.ask(3, &other).await;
    assert!(!question.contains(UNSURE), "{question}");
}

#[tokio::test(start_paused = true)]
async fn the_second_deed_waits_while_nobody_knows_about_an_earlier_try() {
    let w = World::new().await;
    let errand = merge_and_delete(&w.pr());
    w.hands.answer(Ok(merged()));
    w.hands.answer(Err(lost()));
    w.agree_to(1, &errand).await;
    w.t.engine.saved().await;
    w.wait_minutes(11);
    let w = w.after_a_crash().await;
    w.hands.answer(Ok(merged()));

    let outcome = w.agree_to(2, &errand).await;

    let ActionOutcome::Made { text, is_whole, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(!is_whole);
    let why = "Nobody knows yet whether an earlier try worked.";
    assert!(text.contains(why), "{text}");
    let deletes = w.hands.deeds().into_iter();
    let deletes = deletes.filter(|deed| *deed == delete_branch(&w.pr()));
    assert_eq!(deletes.count(), 1);
}
