//! What is known of the same deed from before. A comment can't be told from a
//! second one with the same text, so nobody may be led into sending it twice.

use super::*;
use crate::domain::{DeedId, ThreadId};
use crate::store::DeedState;

pub(super) const UNSURE: &str = "Nobody knows whether this worked";

pub(super) fn saying(pr: &PrId, body: &str) -> Deed {
    let (pr, body) = (pr.clone(), body.into());
    Deed::Comment { pr, body }
}

/// Without an answer, and nobody can tell what became of it.
pub(super) async fn unclear(w: &World, request: u64, deed: &Deed) -> String {
    w.hands.answer(Err(lost()));
    match w.agree(request, deed).await {
        NeedsConfirmation(question) => question,
        other => panic!("{other:?}"),
    }
}

/// An engine that crashed while GitHub had the comment.
async fn crashed() -> (World, Deed) {
    let w = World::new().await;
    w.hands.take_seconds(10);
    let deed = comment(&w.pr().id);
    let _running = w.begin(1, &deed).await;
    assert_eq!(w.hands.deeds().len(), 1);
    w.hands.take_seconds(0);
    (w, deed)
}

fn rows_of(w: &World) -> Vec<(DeedId, DeedState)> {
    let store = open_store(&w.t.dir);
    let deeds = store.deeds().expect("read").items.into_iter();
    deeds.map(|deed| (deed.id, deed.state)).collect()
}

#[tokio::test(start_paused = true)]
async fn after_a_crash_the_same_deed_is_looked_for_first() {
    let (w, deed) = crashed().await;
    let w = w.after_a_crash().await;
    w.hands.find(Ok(Found::Made(Made::Done)));

    let outcome = w.say(1, &deed, &Consent::None).await;

    assert_eq!(outcome, made(&format!("Commented on {}.", w.pr().id)));
    assert_eq!((w.hands.look_count(), w.hands.deeds().len()), (1, 1));
    assert_eq!(w.last_line().result, "ok");
    let told = w.hands.told.lock().expect("lock")[0].clone();
    assert_eq!(told.since, *w.hands.clock.lock().expect("lock"));
}

#[tokio::test(start_paused = true)]
async fn what_surely_did_not_arrive_is_an_ordinary_question_again() {
    let (w, deed) = crashed().await;
    w.wait_minutes(1);
    let w = w.after_a_crash().await;
    w.hands.find(Ok(Found::NotMade(None)));

    let question = w.ask(1, &deed).await;

    assert!(!question.contains(UNSURE), "{question}");
    assert!(w.t.now().doubts.is_empty());
}

/// GitHub can take a while to show what it did.
#[tokio::test(start_paused = true)]
async fn a_look_right_after_the_crash_proves_nothing() {
    let (w, deed) = crashed().await;
    let w = w.after_a_crash().await;
    w.hands.find(Ok(Found::NotMade(None)));

    assert!(w.ask(1, &deed).await.starts_with(UNSURE));
}

/// It seems to be sent in an hour, so nobody knows how long ago that was.
#[tokio::test(start_paused = true)]
async fn after_the_clock_was_set_back_a_first_look_proves_nothing() {
    let (w, deed) = crashed().await;
    w.wait_minutes(-60);
    let w = w.after_a_crash().await;
    w.hands.find(Ok(Found::NotMade(None)));

    assert!(w.ask(1, &deed).await.starts_with(UNSURE));
}

#[tokio::test(start_paused = true)]
async fn a_try_that_was_not_sent_keeps_the_doubt() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    w.hands.answer(Err(PortError::Offline));

    let text = text(w.say(1, &deed, &YES).await);

    assert!(text.starts_with("This wasn't sent again."), "{text}");
    assert!(text.contains("Nobody knows"), "{text}");
    assert!(w.ask(2, &deed).await.starts_with(UNSURE));
    assert_eq!(w.t.now().doubts.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn another_text_at_the_same_place_ends_no_doubt() {
    let w = World::new().await;
    let (first, second) = (saying(&w.pr().id, "One."), saying(&w.pr().id, "Two."));
    unclear(&w, 1, &first).await;

    let question = w.ask(2, &second).await;
    assert!(!question.contains(UNSURE), "{question}");
    let sent = w.say(2, &second, &YES).await;

    assert!(matches!(sent, ActionOutcome::Made { .. }), "{sent:?}");
    assert!(w.ask(3, &first).await.starts_with(UNSURE));
}

/// The log can't tell these apart.
#[tokio::test(start_paused = true)]
async fn a_warning_is_only_for_the_very_same_deed() {
    let w = World::new().await;
    let pr = w.pr().id;
    let thread = |id: &str| ThreadId(id.into());
    let reply = |id: &str| Deed::Reply {
        pr: pr.clone(),
        thread: thread(id),
        body: "Yes.".into(),
    };
    let resolve = |id: &str| Deed::Resolve {
        pr: pr.clone(),
        thread: thread(id),
        resolved: true,
        seen: Vec::new(),
    };
    let start = |value: &str| Deed::Start {
        repo: pr.repo.clone(),
        workflow: 3,
        branch: "main".into(),
        inputs: vec![("environment".into(), value.into())],
    };
    let pairs = [
        (reply("a"), reply("b")),
        (resolve("a"), resolve("b")),
        (start("staging"), start("test")),
    ];
    for ((first, second), number) in pairs.into_iter().zip(1..) {
        unclear(&w, number * 10, &first).await;
        assert!(!w.ask(number * 10 + 1, &second).await.contains(UNSURE));
        assert!(w.ask(number * 10 + 2, &first).await.contains(UNSURE));
    }
}

#[tokio::test(start_paused = true)]
async fn a_doubt_outlives_many_other_deeds() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    for number in 0..102 {
        let other = saying(&w.pr().id, &format!("Number {number}."));
        w.agree(number + 10, &other).await;
        wait_ms(1).await;
    }

    assert!(w.ask(2, &deed).await.starts_with(UNSURE));
}

#[tokio::test(start_paused = true)]
async fn the_same_deed_is_not_sent_while_it_is_on_its_way() {
    let w = World::new().await;
    w.hands.take_seconds(5);
    let deed = comment(&w.pr().id);
    w.ask(2, &deed).await;
    let first = w.begin(1, &deed).await;

    // Also if the user had been asked before.
    for (request, consent) in [(2, YES), (3, Consent::None)] {
        let outcome = w.say(request, &deed, &consent).await;
        let ActionOutcome::Busy(text) = &outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(text, "This is still on its way. Wait for its answer.");
    }

    let first = first.await.expect("no panic");
    assert!(matches!(first, ActionOutcome::Made { .. }), "{first:?}");
    assert_eq!(w.hands.deeds().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_same_deed_again_says_that_it_was_just_done() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    w.ask(2, &deed).await;
    w.agree(1, &deed).await;

    // The question from before doesn't count any more.
    let outcome = w.say(2, &deed, &YES).await;

    let NeedsConfirmation(question) = outcome else {
        panic!("{outcome:?}");
    };
    let start = "The same comment was posted a moment ago. Post it again?";
    assert!(question.starts_with(start), "{question}");
    assert_eq!(w.hands.deeds().len(), 1);

    w.t.engine.saved().await;
    w.wait_minutes(11);
    let w = w.after_a_crash().await;
    assert!(!w.ask(3, &deed).await.contains("The same comment"));
}

#[tokio::test(start_paused = true)]
async fn it_is_on_disk_under_its_identity_before_the_call() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);

    w.agree(1, &deed).await;

    let id = DeedId::of(Some(&w.login()), &deed);
    let seen = w.hands.known.lock().expect("lock")[0].clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        (&seen[0].id, seen[0].state),
        (&id, DeedState::OnItsWay),
        "before"
    );
    let all = format!("{seen:?}");
    assert!(!all.contains("Looks good"), "a text of the user is there");
    w.t.engine.saved().await;
    assert_eq!(rows_of(&w), [(id, DeedState::Made)], "after");
}

#[tokio::test(start_paused = true)]
async fn without_its_identity_on_disk_nothing_is_sent() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    run_sql(&w.t, "ALTER TABLE deeds RENAME TO away");

    let text = text(w.agree(1, &deed).await);

    assert!(
        text.starts_with("Nothing was changed. This couldn't be saved"),
        "{text}"
    );
    assert!(w.hands.deeds().is_empty());
    run_sql(&w.t, "ALTER TABLE away RENAME TO deeds");
    let again = w.agree(2, &deed).await;
    assert!(matches!(again, ActionOutcome::Made { .. }), "{again:?}");
}

#[tokio::test(start_paused = true)]
async fn a_doubt_goes_once_the_user_is_done_with_it() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    unclear(&w, 1, &deed).await;
    let doubt = w.t.now().doubts[0].clone();
    let line = w.last_line();
    assert_eq!((doubt.at, &doubt.what), (line.at, &line.what));

    w.t.engine.settle(&doubt.id, doubt.at, false).await;

    assert!(w.t.now().doubts.is_empty());
    w.t.engine.saved().await;
    let w = w.after_a_crash().await;
    assert!(w.t.now().doubts.is_empty());
    assert!(!w.ask(2, &deed).await.contains(UNSURE));
}

#[tokio::test(start_paused = true)]
async fn only_settled_deeds_are_forgotten_after_a_month() {
    let w = World::new().await;
    let (clear, doubtful) = (saying(&w.pr().id, "One."), saying(&w.pr().id, "Two."));
    w.agree(1, &clear).await;
    unclear(&w, 2, &doubtful).await;
    w.t.engine.saved().await;
    w.wait_minutes(31 * 24 * 60);

    let w = w.after_a_crash().await;

    let id = DeedId::of(Some(&w.login()), &doubtful);
    assert_eq!(rows_of(&w), [(id, DeedState::Unclear)]);
}

/// Our clock may be an hour ahead or behind, so it says nothing about GitHub.
#[tokio::test(start_paused = true)]
async fn a_deed_is_looked_for_since_the_time_of_github() {
    for hours in [-1, 1] {
        let w = World::new().await;
        let theirs = Timestamp::now() + SignedDuration::from_hours(hours);
        *w.hands.clock.lock().expect("lock") = Some(theirs);
        w.hands.answer(Err(lost()));
        w.hands.find(Ok(Found::Made(Made::Done)));

        w.agree(1, &comment(&w.pr().id)).await;

        let told = w.hands.told.lock().expect("lock")[0].clone();
        assert_eq!(told.since, Some(theirs));
    }
}

#[tokio::test(start_paused = true)]
async fn without_the_time_of_github_a_look_proves_nothing() {
    let w = World::new().await;
    *w.hands.clock.lock().expect("lock") = None;
    w.hands.find(Ok(Found::NotMade(None)));
    // One that looks the same can be from before.
    w.hands.find(Ok(Found::Made(Made::Done)));
    w.hands.find(Ok(Found::NotMade(Some("No.".into()))));
    let question = unclear(&w, 1, &comment(&w.pr().id)).await;
    assert!(question.starts_with(UNSURE), "{question}");

    // A merge is found by its pull request.
    w.hands.answer(Err(lost()));
    for _ in 0..7 {
        w.hands.find(Ok(Found::NotMade(None)));
    }
    let text = text(w.agree(2, &merge(&w.pr())).await);
    assert_eq!(text, "Nothing was changed. GitHub didn't get this.");
}

/// GitHub may have an unclear merge in its hands. From then on we look by
/// ourselves.
#[tokio::test(start_paused = true)]
async fn an_unclear_deed_that_github_has_is_followed_from_then_on() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    unclear(&w, 1, &deed).await;
    let doubt = w.t.now().doubts[0].clone();
    w.hands
        .find(Ok(Found::Made(Made::Pending(Some("m7".into())))));

    let outcome = w.say(2, &deed, &Consent::None).await;

    let ActionOutcome::Taken { since, .. } = outcome else {
        panic!("{outcome:?}");
    };
    // A window tells the older state by that.
    assert!(since > doubt.since);
    assert!(w.t.now().doubts[0].is_taken);
    w.hands.find(Ok(Found::Made(Made::Merged(w.pr().head))));
    w.t.engine.sync().await;
    wait_ms(100).await;
    assert_eq!(w.t.now().doubts, []);
    assert_eq!(w.hands.deeds().len(), 1);
}

/// GitHub can lose it. Then only the user can find out.
#[tokio::test(start_paused = true)]
async fn after_a_day_nobody_waits_for_github_any_more() {
    let w = World::new().await;
    let pending = Made::Pending(None);
    w.hands.answer(Ok(pending.clone()));
    w.agree(1, &merge(&w.pr())).await;
    w.t.engine.saved().await;
    w.wait_minutes(25 * 60);
    w.hands.find(Ok(Found::Made(pending)));

    let w = w.after_a_crash().await;
    wait_ms(100).await;

    assert!(!w.t.now().doubts[0].is_taken);
}
