//! A change ends in time, and says whether it was sent.

use std::time::Duration;

use tokio::time::Instant;

use super::*;
use crate::ports::CHANGE_LIMIT;

const WAYS: &str = "/rest/api/3/issue/10001/transitions";
const IN_LINE: &str = "cruisectl is still waiting for earlier requests to Jira, \
                       so this one wasn't sent. Try again later.";
const TOO_SLOW: &str = "This took too long. Try again later.";

fn slow(seconds: u64) -> Reply {
    Reply::json(200, &json!({"transitions": []})).after(Duration::from_secs(seconds))
}

#[tokio::test(start_paused = true)]
async fn a_change_whose_turn_comes_too_late_is_not_sent() {
    let fake = Fake::start();
    let slow = named("Alex").after(Duration::from_secs(19));
    fake.on("GET", SITE, STORY, slow);
    fake.on("PUT", SITE, STORY, Reply::text(204, ""));
    let client = client(&fake);
    let start = Instant::now();
    let get = || client.get::<Named>(STORY, &[]);

    let change = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let result = client.send(Method::PUT, STORY, &json!({})).await;
        (result, start.elapsed())
    };
    let ((result, ended), ..) = tokio::join!(change, get(), get(), get(), get());

    assert_eq!(result.err(), Some(PortError::NotSent(IN_LINE.into())));
    assert!(ended < CHANGE_LIMIT);
    assert!(fake.seen().iter().all(|seen| seen.method == "GET"));
}

/// The reading before it takes a part of the same time.
#[tokio::test(start_paused = true)]
async fn all_requests_of_a_change_share_one_limit() {
    let change = to_status(1, TO_DO, &IN_PROGRESS);
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader.fake.edit(|data| data.once(WAYS, slow(60)));
    let start = Instant::now();
    let read = reader.jira.move_story(&change).await;
    assert_eq!(read, Err(PortError::NotSent(TOO_SLOW.into())));
    assert!(start.elapsed() < CHANGE_LIMIT);

    let (reader, _) = Reader::once(Data::scrum()).await;
    let way = json!({"id": "21", "name": "Start", "to": {"id": "2", "name": "In Progress"}});
    reader.fake.edit(|data| {
        let ways = Reply::json(200, &json!({"transitions": [way]}));
        data.once(WAYS, ways.after(Duration::from_secs(9)));
        data.once(WAYS, slow(60));
    });
    let start = Instant::now();
    let sent = reader.jira.move_story(&change).await;
    assert_eq!(
        sent,
        Err(PortError::NoAnswer("Jira's answer got lost.".into()))
    );
    assert!(start.elapsed() < CHANGE_LIMIT, "{:?}", start.elapsed());
}

/// Nobody has to wonder about a change that was never sent.
#[tokio::test(start_paused = true)]
async fn trouble_before_the_change_is_certain() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    reader
        .fake
        .edit(|data| data.once(WAYS, Reply::text(500, "")));

    let moved = reader
        .jira
        .move_story(&to_status(1, TO_DO, &IN_PROGRESS))
        .await;

    let text = "Jira has a problem (error 500). Try again later.";
    assert_eq!(moved, Err(PortError::NotSent(text.into())));
}

#[tokio::test(start_paused = true)]
async fn offline_means_that_nothing_was_sent() {
    let reader = Reader::new(Data::scrum());
    reader.fake.disappear();
    let first = to_place(2, Place::Before(key(1)), Some(1), (Some(1), None));

    let change = to_status(1, TO_DO, &IN_PROGRESS);
    let moved = reader.jira.move_story(&change).await;
    let ranked = reader.jira.rank(&first).await;
    let change = to_sprint([1, 2], Some(1), None);
    let planned = reader.jira.set_sprint(&change).await;

    assert_eq!(moved, Err(PortError::Offline));
    assert_eq!(ranked, Err(PortError::Offline));
    assert_eq!(planned, Err(PortError::Offline.into()));
}

/// A running fetch can take long, and nobody wants to wait for that.
#[tokio::test(start_paused = true)]
async fn a_change_does_not_wait_for_a_fetch() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    let list = "/rest/software/1.0/board/7/sprint/1/issue";
    reader.fake.edit(|data| {
        let reply = Reply::json(200, &json!({"issues": []}));
        data.once(list, reply.after(Duration::from_secs(15)));
    });
    let start = Instant::now();

    let change = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let change = to_place(4, Place::Before(key(4)), None, (None, None));
        let ranked = reader.jira.rank(&change).await;
        (ranked, start.elapsed().as_secs())
    };
    let ((ranked, ended), _) = tokio::join!(change, reader.next());

    assert_eq!((ranked, ended <= 21), (Ok(()), true), "{ended}");
}

/// Jira wants a pause right after we read the story, and someone moves it then.
/// The way to Done exists from everywhere, so Jira would take our change.
#[tokio::test(start_paused = true)]
async fn after_a_pause_the_story_is_compared_again() {
    let (reader, _) = Reader::once(Data::scrum()).await;
    let busy = Reply::error(429, "Slow down.").header("Retry-After", "5");
    let now = json!({"fields": {"status": {"id": "1", "name": "To Do"}}});
    reader.fake.edit(|data| {
        let others = "/rest/api/3/issue/10002/transitions";
        data.once(others, busy.after(Duration::from_millis(1_500)));
        data.once(STORY, Reply::json(200, &now).after(Duration::from_secs(2)));
    });
    let someone_else = async {
        tokio::time::sleep(Duration::from_secs(4)).await;
        let started = json!({"id": "2", "name": "In Progress"});
        reader.fake.edit(|data| data.set(1, "status", started));
    };
    let (ours, other) = (
        to_status(1, TO_DO, &["4"]),
        to_status(2, TO_DO, &IN_PROGRESS),
    );

    let (moved, ..) = tokio::join!(
        reader.jira.move_story(&ours),
        reader.jira.move_story(&other),
        someone_else
    );

    assert_eq!(
        moved,
        Err(PortError::Changed {
            now: "In Progress".into()
        })
    );
    assert_eq!(reader.status_of(1), "2");
}
