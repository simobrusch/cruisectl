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

/// Nobody knows about the first try, and the answer to the second one got lost too.
async fn two_lost_tries() -> (World, Deed) {
    let (w, deed) = unclear_since(3 * DAYS).await;
    w.ask(2, &deed).await;
    w.hands.answer(Err(lost()));
    let outcome = w.say(2, &deed, &YES).await;
    assert!(matches!(outcome, NeedsConfirmation(_)), "{outcome:?}");
    (w, deed)
}

/// The second one is new enough to be the answer, but what is there can be from the
/// first one.
#[tokio::test(start_paused = true)]
async fn after_two_lost_answers_the_oldest_try_is_no_answer_either() {
    let (w, deed) = two_lost_tries().await;
    w.hands.find(Ok(Found::Made(Made::Done)));

    let question = w.ask(3, &deed).await;

    let start = "One of your tries worked, but nobody knows which one. Post it again?\nPost this";
    assert!(question.starts_with(start), "{question}");
    assert_eq!(w.last_line().result, "One of the tries worked.");
    assert_eq!(w.hands.deeds().len(), 2);
}

/// GitHub's own answer is about the last try alone.
#[tokio::test(start_paused = true)]
async fn a_try_that_github_answered_is_not_mixed_up_with_an_older_one() {
    let (w, deed) = unclear_since(3 * DAYS).await;
    let sent = w.agree(2, &deed).await;
    assert!(matches!(sent, ActionOutcome::Made { .. }), "{sent:?}");

    let question = w.ask(3, &deed).await;

    let start = "The same comment was posted a moment ago.";
    assert!(question.starts_with(start), "{question}");
}

#[tokio::test(start_paused = true)]
async fn a_third_try_that_is_found_can_be_the_first_one() {
    let (w, deed) = two_lost_tries().await;
    w.ask(3, &deed).await;
    w.hands.answer(Err(lost()));
    w.hands.find(Ok(Found::Made(Made::Done)));

    let outcome = w.say(3, &deed, &YES).await;

    let ActionOutcome::Made { text, is_whole, .. } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(!is_whole);
    assert!(text.starts_with("One of your tries worked"), "{text}");
}

/// What tells itself by more than its time is there, whichever try did it.
#[tokio::test(start_paused = true)]
async fn a_merge_that_is_found_after_two_tries_is_the_answer() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    unclear(&w, 1, &deed).await;
    w.t.engine.saved().await;
    w.wait_minutes(5);
    let w = w.after_a_crash().await;
    unclear(&w, 2, &deed).await;
    w.hands.find(Ok(Found::Made(merged())));

    let outcome = w.say(3, &deed, &Consent::None).await;

    assert!(matches!(outcome, ActionOutcome::Made { .. }), "{outcome:?}");
}

#[tokio::test(start_paused = true)]
async fn what_github_still_works_on_is_the_answer_however_old_it_is() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    unclear(&w, 1, &deed).await;
    w.t.engine.saved().await;
    w.wait_minutes(5);
    let w = w.after_a_crash().await;
    w.hands
        .find(Ok(Found::Made(Made::Pending(Some("m7".into())))));

    let outcome = w.say(2, &deed, &Consent::None).await;

    assert!(
        matches!(outcome, ActionOutcome::Taken { .. }),
        "{outcome:?}"
    );
    assert_eq!(w.hands.deeds().len(), 1);
}

fn refusal() -> Found {
    Found::NotMade(Some("A check failed.".into()))
}

/// GitHub named the first try m7, and the user has agreed to send it again.
async fn sent_again(answer: Result<Made, PortError>) -> (World, Deed) {
    let w = World::new().await;
    let deed = merge(&w.pr());
    w.hands.answer(Ok(Made::Pending(Some("m7".into()))));
    w.agree(1, &deed).await;
    w.ask(2, &deed).await;
    w.hands.answer(answer);
    (w, deed)
}

#[tokio::test(start_paused = true)]
async fn a_refusal_of_the_first_try_says_nothing_about_the_second() {
    let (w, deed) = sent_again(Err(lost())).await;
    for _ in 0..8 {
        w.hands.find(Ok(refusal()));
    }

    let outcome = w.say(2, &deed, &YES).await;

    let NeedsConfirmation(question) = outcome else {
        panic!("{outcome:?}");
    };
    assert!(question.starts_with(UNSURE), "{question}");
    // The last answer is for this look.
    assert!(w.ask(3, &deed).await.starts_with(UNSURE));
    assert_eq!(w.t.now().doubts.len(), 1);
}

/// GitHub's own answer names the last try, so nobody has to wait for the next fetch.
#[tokio::test(start_paused = true)]
async fn a_refusal_of_the_last_try_is_told_at_once() {
    let (w, deed) = sent_again(Ok(Made::Pending(Some("m8".into())))).await;
    w.hands.find(Ok(refusal()));

    let text = text(w.say(2, &deed, &YES).await);

    assert_eq!(text, "Nothing was changed. A check failed.");
}

#[tokio::test(start_paused = true)]
async fn what_the_name_of_the_first_try_finds_still_counts() {
    let (w, deed) = sent_again(Err(lost())).await;
    w.hands.find(Ok(Found::Made(merged())));

    let outcome = w.say(2, &deed, &YES).await;

    assert!(matches!(outcome, ActionOutcome::Made { .. }), "{outcome:?}");
}

/// Later looks go by the name that GitHub gave last.
#[tokio::test(start_paused = true)]
async fn a_late_refusal_counts_only_for_the_try_that_github_named() {
    for (name, is_told) in [(None, false), (Some("m7"), true), (Some("m8"), true)] {
        let (w, deed) = sent_again(Ok(Made::Pending(name.map(Into::into)))).await;
        let outcome = w.say(2, &deed, &YES).await;
        assert!(
            matches!(outcome, ActionOutcome::Taken { .. }),
            "{outcome:?}"
        );
        wait_ms(100).await;
        w.hands.find(Ok(refusal()));

        w.t.engine.sync().await;
        wait_ms(100).await;

        let now = w.t.now();
        assert_eq!(now.doubts.is_empty(), is_told, "{name:?}");
        assert_eq!(now.ended.len(), usize::from(is_told), "{name:?}");
    }
}

/// A look can name the try too. If that is the old name, nothing more is known.
#[tokio::test(start_paused = true)]
async fn a_name_that_a_look_finds_is_that_of_the_last_try_only_if_it_is_new() {
    for (name, is_told) in [("m7", false), ("m8", true)] {
        let working = || Ok(Found::Made(Made::Pending(Some(name.into()))));
        let (w, deed) = sent_again(Err(lost())).await;
        w.hands.find(working());
        w.hands.find(Ok(refusal()));
        for _ in 0..5 {
            w.hands.find(working());
        }

        let outcome = w.say(2, &deed, &YES).await;

        let is_taken = matches!(outcome, ActionOutcome::Taken { .. });
        assert_eq!(is_taken, !is_told, "{name}: {outcome:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_name_from_the_last_look_is_the_one_that_counts_later() {
    for (name, is_told) in [("m7", false), ("m8", true)] {
        let (w, deed) = sent_again(Err(lost())).await;
        for _ in 0..7 {
            let working = Made::Pending(Some(name.into()));
            w.hands.find(Ok(Found::Made(working)));
        }
        w.say(2, &deed, &YES).await;
        wait_ms(100).await;
        w.hands.find(Ok(refusal()));

        w.t.engine.sync().await;
        wait_ms(100).await;

        assert_eq!(w.t.now().doubts.is_empty(), is_told, "{name}");
    }
}
