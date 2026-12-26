use std::time::Duration;

use jiff::Timestamp;
use serde_json::{Value, json};

use super::*;
use crate::domain::Sha;
use crate::github::client::Client;
use crate::github::fake::deployments::{APPROVALS, PENDING, RUN, answer, run, user, waiting};
use crate::github::fake::{API, Data, Fake, Reply, Seen};
use crate::github::tests::start;

const ALEX: &str = "101";
const PRODUCTION: u64 = 5;
const STAGING: u64 = 6;

fn production() -> Value {
    waiting(PRODUCTION, "production", true, &[user("alex")])
}

fn staging() -> Value {
    waiting(STAGING, "staging", true, &[user("alex")])
}

fn with(mut value: Value, name: &str, now: impl Into<Value>) -> Value {
    value[name] = now.into();
    value
}

/// GitHub takes every answer.
async fn github(run: Value, pending: &[Value]) -> (Fake, Client) {
    let data = Data::default().person("ghp_made-up-by-alex", 101, "alex");
    let (fake, client) = start(data.waits(run, pending)).await;
    fake.on("POST", API, PENDING, Reply::json(200, &json!([{"id": 1}])));
    (fake, client)
}

fn deploy(approve: bool) -> Deed {
    Deed::Deploy {
        repo: "shop/pay".into(),
        run: 9,
        attempt: 2,
        head: Sha("a1b2c3d4e5".into()),
        environments: vec![(PRODUCTION, "production".into())],
        approve,
        comment: "Ship it".into(),
    }
}

/// The same with these environments.
fn of(given: &[(u64, &str)]) -> Deed {
    let mut deed = deploy(true);
    if let Deed::Deploy { environments, .. } = &mut deed {
        let given = given.iter().map(|(id, name)| (*id, (*name).into()));
        *environments = given.collect();
    }
    deed
}

async fn send(client: &Client, deed: &Deed) -> Result<Made, Failed> {
    make(&Hands::new(client, ALEX), deed).await
}

/// All that was sent to change something.
fn changes(fake: &Fake) -> Vec<Seen> {
    let mut seen = fake.seen();
    seen.retain(|seen| seen.method != "GET");
    seen
}

/// Why nothing was sent.
async fn objection(run: Value, pending: &[Value], deed: &Deed) -> String {
    let (fake, client) = github(run, pending).await;
    let made = send(&client, deed).await;
    assert_eq!(changes(&fake).len(), 0);
    match made {
        Err(Failed::NotSent(why)) => why,
        other => panic!("it was sent: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn only_the_chosen_environment_is_answered() {
    for (approve, state) in [(true, "approved"), (false, "rejected")] {
        let (fake, client) = github(run(), &[staging(), production()]).await;

        assert_eq!(send(&client, &deploy(approve)).await, Ok(Made::Done));

        let sent = changes(&fake);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].url.path(), PENDING);
        assert_eq!(
            sent[0].json(),
            json!({"environment_ids": [5], "state": state, "comment": "Ship it"})
        );
    }
}

/// It would go on with whatever that one waits for.
#[tokio::test(start_paused = true)]
async fn a_new_attempt_is_not_approved_by_an_old_question() {
    let again = with(run(), "run_attempt", 3);
    for approve in [true, false] {
        assert_eq!(
            objection(again.clone(), &[production()], &deploy(approve)).await,
            "The run was started again meanwhile. Look at it again."
        );
    }
    // That began right after the list was read.
    let (fake, client) = github(run(), &[production()]).await;
    fake.on("GET", API, RUN, Reply::json(200, &again));
    let made = send(&client, &deploy(true)).await;
    assert!(matches!(made, Err(Failed::NotSent(_))), "{made:?}");
    assert_eq!(changes(&fake).len(), 0);
}

#[tokio::test(start_paused = true)]
async fn another_commit_is_not_approved() {
    let other = with(run(), "head_sha", "ffff");
    assert_eq!(
        objection(other, &[production()], &deploy(true)).await,
        "The run is about another commit now. Look at it again."
    );
}

#[tokio::test(start_paused = true)]
async fn what_does_not_wait_any_more_is_not_answered() {
    let gone = "Nothing was sent, because \"production\" doesn't wait for an answer any more.";
    for approve in [true, false] {
        assert_eq!(objection(run(), &[], &deploy(approve)).await, gone);
        assert_eq!(objection(run(), &[staging()], &deploy(approve)).await, gone);
    }
    // One that waits doesn't make up for the other.
    let both = of(&[(STAGING, "staging"), (PRODUCTION, "production")]);
    assert_eq!(objection(run(), &[staging()], &both).await, gone);

    let over = with(run(), "status", "completed");
    assert_eq!(
        objection(over, &[production()], &deploy(true)).await,
        "The run is over already."
    );
}

/// The user typed the name that they saw.
#[tokio::test(start_paused = true)]
async fn an_environment_with_another_name_is_not_the_one() {
    let renamed = waiting(PRODUCTION, "staging", true, &[user("alex")]);
    assert_eq!(
        objection(run(), &[renamed], &deploy(true)).await,
        "\"production\" is called \"staging\" now. Look at it again."
    );
}

#[tokio::test(start_paused = true)]
async fn without_an_environment_nothing_is_sent() {
    assert_eq!(
        objection(run(), &[production()], &of(&[])).await,
        "Choose an environment first."
    );
}

#[tokio::test(start_paused = true)]
async fn what_the_user_may_not_answer_is_not_sent() {
    let others = waiting(PRODUCTION, "production", false, &[user("lena")]);
    let timer = with(
        waiting(PRODUCTION, "production", true, &[]),
        "wait_timer",
        30,
    );
    for approve in [true, false] {
        let why = objection(run(), std::slice::from_ref(&others), &deploy(approve)).await;
        assert!(why.starts_with("You may not decide about"), "{why}");
        let why = objection(run(), std::slice::from_ref(&timer), &deploy(approve)).await;
        assert!(why.contains("Its timer of 30 minutes decides"), "{why}");
    }
}

/// GitHub decides then.
#[tokio::test(start_paused = true)]
async fn an_unknown_right_is_tried() {
    let odd = with(production(), "current_user_can_approve", Value::Null);
    let (fake, client) = github(run(), &[odd]).await;

    assert_eq!(send(&client, &deploy(true)).await, Ok(Made::Done));

    assert_eq!(changes(&fake).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_nobody_could_read_is_left_alone() {
    for path in [RUN, PENDING] {
        let (fake, client) = github(run(), &[production()]).await;
        fake.on("GET", API, path, Reply::text(200, "<html>"));

        let made = send(&client, &deploy(true)).await;

        assert!(matches!(made, Err(Failed::NotSent(_))), "{made:?}");
        assert_eq!(changes(&fake).len(), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_refusal_of_github_keeps_its_words() {
    let data = Data::default().person("ghp_made-up-by-alex", 101, "alex");
    let (fake, client) = start(data.waits(run(), &[production()])).await;
    let why = "There is a pending deployment that needs a comment.";
    fake.on("POST", API, PENDING, Reply::says(422, why));

    let made = send(&client, &deploy(true)).await;

    assert_eq!(made, Err(Failed::Refused(why.into())));
}

/// The checks can wait behind another change, and meanwhile somebody can start the run
/// again.
#[tokio::test(start_paused = true)]
async fn what_was_checked_too_long_ago_is_not_sent() {
    const OTHER: &str = "/repos/shop/pay/actions/runs/8/cancel";
    let (fake, client) = github(run(), &[production()]).await;
    let slow = Reply::json(200, &run()).after(Duration::from_secs(2));
    fake.on("GET", API, RUN, slow);
    let slow = Reply::json(202, &json!({})).after(Duration::from_secs(9));
    fake.on("POST", API, OTHER, slow);
    let other = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let at = ["repos", "shop", "pay", "actions", "runs", "8", "cancel"];
        client.send(ALEX, Method::POST, &at, &json!({})).await
    };

    let deed = deploy(true);
    let mine = async {
        let begin = tokio::time::Instant::now();
        (send(&client, &deed).await, begin.elapsed())
    };
    let ((made, took), other) = tokio::join!(mine, other);

    assert!(other.is_ok(), "{other:?}");
    let why = "The last look at GitHub is too old by now. Try again.";
    assert_eq!(made, Err(Failed::NotSent(why.into())));
    // The user doesn't wait for what can't be sent any more.
    assert!(took < Duration::from_secs(6), "{took:?}");
    let sent = changes(&fake);
    assert!(sent.iter().all(|seen| seen.url.path() == OTHER), "{sent:?}");
}

/// What became of the deed, if GitHub has these answers and still waits for these.
async fn became(run: Value, answers: &[Value], pending: &[Value], deed: &Deed) -> Found {
    let (fake, client) = github(run, pending).await;
    fake.edit(|github| github.put(APPROVALS, json!(answers)));
    let sent = Sent {
        since: Some(Timestamp::UNIX_EPOCH),
        ..Sent::default()
    };
    let found = find(&Reader::new(client.for_user()), deed, &sent).await;
    assert_eq!(changes(&fake).len(), 0);
    found.expect("an answer")
}

/// The run in its first attempt, so that no answer can be about one before.
fn first_run() -> Value {
    with(run(), "run_attempt", 1)
}

fn goes_on() -> Value {
    with(first_run(), "status", "in_progress")
}

/// The answer that got lost.
fn lost(approve: bool) -> Deed {
    let mut deed = deploy(approve);
    if let Deed::Deploy { attempt, .. } = &mut deed {
        *attempt = 1;
    }
    deed
}

#[tokio::test(start_paused = true)]
async fn a_lost_approval_is_found() {
    for (approve, state) in [(true, "approved"), (false, "rejected")] {
        let deed = lost(approve);
        let mine = answer(101, state, "Ship it", &[PRODUCTION]);
        let elsewhere = answer(102, "approved", "", &[STAGING]);

        let found = became(goes_on(), &[elsewhere, mine], &[staging()], &deed).await;
        assert_eq!(found, Found::Made(Made::Done));
    }
    // The end of a rejected run says nothing against it.
    let over = with(first_run(), "status", "completed");
    let over = with(over, "conclusion", "failure");
    let mine = answer(101, "rejected", "Ship it", &[PRODUCTION]);
    let found = became(over, &[mine], &[], &lost(false)).await;
    assert_eq!(found, Found::Made(Made::Done));
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_github_does_not_have_was_not_made() {
    for answers in [
        vec![],
        vec![answer(102, "approved", "Ship it", &[PRODUCTION])],
        vec![answer(101, "approved", "Ship it", &[STAGING])],
        vec![answer(101, "rejected", "Ship it", &[PRODUCTION])],
    ] {
        let found = became(run(), &answers, &[production()], &deploy(true)).await;
        assert_eq!(found, Found::NotMade(None), "{answers:?}");
        // Something let it go on, and most likely this very answer.
        let found = became(goes_on(), &answers, &[], &lost(true)).await;
        assert_eq!(found, Found::Unclear, "{answers:?}");
    }
}

/// It can arrive while cruisectl looks for it. Then it no longer waits.
#[tokio::test(start_paused = true)]
async fn what_waits_is_read_after_the_answers() {
    let (fake, client) = github(first_run(), &[production()]).await;
    fake.edit(|github| github.put(APPROVALS, json!([])));

    let (reader, sent) = (Reader::new(client.for_user()), Sent::default());
    let found = find(&reader, &lost(true), &sent).await;

    assert_eq!(found, Ok(Found::NotMade(None)));
    let read: Vec<_> = fake.seen().into_iter().map(|seen| seen.url).collect();
    let read: Vec<_> = read.iter().map(reqwest::Url::path).collect();
    assert!(read.ends_with(&[APPROVALS, PENDING, RUN]), "{read:?}");
}

/// The timer goes on after an approval, so the environment can still be in the list.
#[tokio::test(start_paused = true)]
async fn what_waits_for_a_timer_too_can_have_the_answer() {
    let timer = with(production(), "wait_timer", 30);
    let found = became(first_run(), &[], &[timer], &lost(true)).await;
    assert_eq!(found, Found::Unclear);
}

/// GitHub's history doesn't name the attempt.
#[tokio::test(start_paused = true)]
async fn an_answer_in_a_later_attempt_can_be_an_older_one() {
    let over = with(with(run(), "status", "completed"), "conclusion", "failure");
    for run in [with(run(), "status", "in_progress"), over] {
        for deed in [deploy(true), deploy(true).without_text()] {
            let mine = answer(101, "approved", "Ship it", &[PRODUCTION]);
            let found = became(run.clone(), &[mine], &[], &deed).await;
            assert_eq!(found, Found::Unclear);
        }
    }
}

/// GitHub doesn't say when somebody answered, nor for which attempt.
#[tokio::test(start_paused = true)]
async fn an_answer_that_can_be_an_older_one_proves_nothing() {
    let mine = || answer(101, "approved", "Ship it", &[PRODUCTION]);
    let of_lena = answer(102, "approved", "", &[PRODUCTION]);
    let cancelled = with(
        with(first_run(), "status", "completed"),
        "conclusion",
        "cancelled",
    );
    let other = answer(101, "approved", "Not yet", &[PRODUCTION]);
    let again = with(goes_on(), "run_attempt", 2);
    for (run, answers, pending) in [
        // The run waits for the same environment, perhaps for another job of it.
        (first_run(), vec![mine()], vec![production()]),
        (goes_on(), vec![mine(), of_lena], vec![]),
        (cancelled, vec![mine()], vec![]),
        (goes_on(), vec![other], vec![]),
        (again.clone(), vec![mine()], vec![]),
        (again, vec![], vec![]),
    ] {
        let found = became(run, &answers, &pending, &lost(true)).await;
        assert_eq!(found, Found::Unclear, "{answers:?}");
    }
}

/// The engine doesn't keep the comment for long.
#[tokio::test(start_paused = true)]
async fn a_lost_approval_is_found_without_its_comment() {
    let mine = answer(101, "approved", "Ship it", &[PRODUCTION]);
    let deed = lost(true).without_text();
    let found = became(goes_on(), &[mine], &[], &deed).await;
    assert_eq!(found, Found::Made(Made::Done));
}

/// An entry that is missing could be the one.
#[tokio::test(start_paused = true)]
async fn a_list_of_answers_that_lacks_some_proves_nothing() {
    let (fake, client) = github(goes_on(), &[]).await;
    let page = Reply::json(200, &json!([]));
    let page = page.header("X-GitHub-SSO", "partial-results; organizations=1");
    fake.on("GET", API, APPROVALS, page);
    let sent = Sent::default();

    let found = find(&Reader::new(client.for_user()), &lost(true), &sent).await;

    assert_eq!(found, Ok(Found::Unclear));
}
