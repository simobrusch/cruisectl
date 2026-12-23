//! Jira answers slowly, and a colleague is faster than our change.

use std::time::Duration;

use tokio::time::sleep;

use super::sprints::with_backlog;
use super::*;

const LIST: &str = "/rest/software/1.0/board/7/sprint/2/issue";
const BACKLOG: &str = "/rest/software/1.0/board/7/backlog";
const TOO_SLOW: &str = "Jira answers too slowly to do this safely.";

fn look_up(number: u64) -> String {
    format!("/rest/agile/1.0/issue/{}", 10_000 + number)
}

fn busy() -> Reply {
    Reply::error(429, "Slow down.").header("Retry-After", "5")
}

fn seconds(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds)
}

fn done() -> Value {
    json!({"id": "4", "name": "Done"})
}

/// PAY-4 and more are finished, so that the backlog doesn't list them. PAY-30
/// is still to do.
async fn with_finished(count: u64) -> Reader {
    let mut data = Data::scrum();
    for number in 5..4 + count {
        data.add(number, None);
    }
    for number in 4..4 + count {
        data.set(number, "status", done());
    }
    data.add(30, None);
    Reader::once(data).await.0
}

/// Plans these stories, while someone else puts the last one into sprint 1.
async fn plan(reader: &Reader, stories: Vec<u64>, meanwhile: Duration) {
    let last = *stories.last().expect("a story");
    let someone_else = async {
        sleep(meanwhile).await;
        reader.fake.edit(|data| data.issue(last).sprint = Some(1));
    };
    let count = stories.len();
    let change = to_sprint(stories, None, Some(2));

    let (refused, ()) = tokio::join!(reader.jira.set_sprint(&change), someone_else);

    let why = "Someone else moved it from the backlog to Sprint 1.";
    assert_eq!(refused, Ok(vec![refusal(last, why)]));
    assert_eq!(reader.really(Some(1)).last(), Some(&key(last).0));
    assert_eq!(reader.really(Some(2)).len(), count);
}

/// The backlog is known at once, the target only after a pause.
#[tokio::test(start_paused = true)]
async fn a_pause_before_the_target_is_noticed() {
    let reader = with_backlog(2).await;
    reader.fake.edit(|data| data.once(LIST, busy()));

    plan(&reader, vec![5, 6], seconds(2.0)).await;
}

#[tokio::test(start_paused = true)]
async fn a_pause_before_a_look_up_is_noticed() {
    let reader = with_finished(1).await;
    reader.fake.edit(|data| data.once(&look_up(4), busy()));

    plan(&reader, vec![4, 30], seconds(2.0)).await;
}

/// Each answer is quick enough, but not all of them together, so they go in
/// small groups. Nothing is looked up twice for it.
#[tokio::test(start_paused = true)]
async fn many_look_ups_are_noticed() {
    let reader = with_finished(18).await;
    let place = json!({"fields": {"sprint": null}});
    reader.fake.edit(|data| {
        for number in 4..22 {
            let reply = Reply::json(200, &place).after(seconds(0.4));
            data.once(&look_up(number), reply);
        }
    });
    let start = reader.fake.seen().len();

    plan(&reader, (4..22).chain([30]).collect(), seconds(1.5)).await;

    let requests = reader.requests_since(start);
    let look_ups = requests.iter().filter(|x| x.contains("/agile/1.0/issue/1"));
    let mut look_ups: Vec<&String> = look_ups.collect();
    // The backlog doesn't list the last one any more either.
    assert_eq!(look_ups.len(), 19);
    look_ups.sort();
    look_ups.dedup();
    assert_eq!(look_ups.len(), 19);
}

/// This board shows a list of two parts.
async fn with_two_parts() -> Reader {
    let mut data = Data {
        kind: "simple",
        features: vec!["BACKLOG"],
        ..Data::kanban()
    };
    for number in 5..=7 {
        data.add(number, None);
    }
    Reader::once(data).await.0
}

/// PAY-6 before PAY-4.
fn up() -> RankMove {
    to_place(6, Place::Before(key(4)), None, (Some(5), Some(7)))
}

#[tokio::test(start_paused = true)]
async fn a_rank_after_a_slow_part_compares_again() {
    let slow = Reply::json(200, &json!({"issues": []})).after(seconds(3.0));
    for reply in [busy(), slow] {
        let reader = with_two_parts().await;
        reader.fake.edit(|data| data.once(BACKLOG, reply));
        let someone_else = async {
            sleep(seconds(2.0)).await;
            reader.fake.edit(|data| {
                let issue = data.remove(6);
                data.issues.push(issue);
            });
        };
        let change = up();

        let (ranked, ()) = tokio::join!(reader.jira.rank(&change), someone_else);

        assert!(
            matches!(ranked, Err(PortError::Changed { .. })),
            "{ranked:?}"
        );
        assert_eq!(reader.changes(), [] as [Value; 0]);
    }
}

fn list_of(numbers: &[u64]) -> Value {
    let story = |number: &u64| {
        let plain = json!({"name": "Story", "subtask": false});
        let fields = json!({ "issuetype": plain });
        json!({"id": (10_000 + number).to_string(), "key": key(*number), "fields": fields})
    };
    let issues: Vec<Value> = numbers.iter().map(story).collect();
    json!({ "issues": issues })
}

/// Only the lists where the stories should be have to be fresh.
#[tokio::test(start_paused = true)]
async fn a_list_that_is_always_slow_can_be_planned_from_and_into() {
    for pause in [1.1, 3.0] {
        for (from, to) in [(None, Some(2)), (Some(2), None)] {
            let reader = with_backlog(2).await;
            reader.fake.edit(|data| {
                data.issue(5).sprint = from;
                data.issue(6).sprint = from;
                let backlog: &[u64] = if from.is_none() { &[4, 5, 6] } else { &[4] };
                let slow = Reply::json(200, &list_of(backlog)).after(seconds(pause));
                data.broken.insert(BACKLOG.into(), slow);
            });

            let change = to_sprint([5, 6], from, to);
            let planned = reader.jira.set_sprint(&change).await;

            assert_eq!(planned, Ok(vec![]), "{pause}");
            assert_eq!(reader.really(to)[1..], ["PAY-5", "PAY-6"]);
        }
    }
}

/// The first one goes into the empty sprint alone. What was known about the
/// others is old then.
#[tokio::test(start_paused = true)]
async fn a_change_after_the_first_story_is_noticed() {
    let reader = with_finished(3).await;
    reader.fake.edit(|data| {
        data.remove(3);
        data.writes.meanwhile = Some(|data| data.issue(6).sprint = Some(1));
    });

    let change = to_sprint(4..7, None, Some(2));
    let refused = reader.jira.set_sprint(&change).await;

    let why = "Someone else moved it from the backlog to Sprint 1.";
    assert_eq!(refused, Ok(vec![refusal(6, why)]));
    assert_eq!(reader.really(Some(2)), ["PAY-4", "PAY-5"]);
}

/// The other stories were looked up before it.
#[tokio::test(start_paused = true)]
async fn a_pause_during_the_look_ups_is_noticed() {
    let reader = with_finished(3).await;
    let busy = Reply::error(429, "Slow down.").header("Retry-After", "6");
    reader.fake.edit(|data| data.once(&look_up(5), busy));

    plan(&reader, vec![4, 5, 6], seconds(2.0)).await;
}

/// Each page of a list gets old on its own.
#[tokio::test(start_paused = true)]
async fn a_pause_after_the_page_with_the_story_is_noticed() {
    let reader = with_backlog(4).await;
    let mut first = list_of(&[4, 5, 6]);
    first["nextPageToken"] = json!("3");
    reader.fake.edit(|data| {
        data.page = 3;
        data.once(BACKLOG, Reply::json(200, &first));
        data.once(BACKLOG, busy());
    });
    let someone_else = async {
        sleep(seconds(2.0)).await;
        reader.fake.edit(|data| {
            let issue = data.remove(5);
            data.issues.push(issue);
        });
    };
    let change = to_place(5, Place::Before(key(4)), None, (Some(4), Some(6)));

    let (ranked, ()) = tokio::join!(reader.jira.rank(&change), someone_else);

    assert!(
        matches!(ranked, Err(PortError::Changed { .. })),
        "{ranked:?}"
    );
    assert_eq!(reader.changes(), [] as [Value; 0]);
}

/// The story is last in one part of its list, and the one behind it is in a
/// part that always takes this long. To read both again doesn't help.
#[tokio::test(start_paused = true)]
async fn if_the_parts_are_never_fresh_together_nothing_is_sent() {
    let reader = with_two_parts().await;
    let slow = Reply::json(200, &list_of(&[20])).after(seconds(1.5));
    reader
        .fake
        .edit(|data| data.broken.insert(BACKLOG.into(), slow));

    let change = to_place(7, Place::Before(key(4)), None, (Some(6), Some(20)));
    let ranked = reader.jira.rank(&change).await;

    assert_eq!(ranked, Err(PortError::NotSent(TOO_SLOW.into())));
    assert_eq!(reader.changes(), [] as [Value; 0]);
}

/// What has moved already stays, and the rest says why it didn't.
#[tokio::test(start_paused = true)]
async fn if_jira_gets_slow_only_the_rest_is_not_sent() {
    let reader = with_backlog(60).await;
    reader.fake.edit(|data| {
        data.writes.meanwhile = Some(|data| {
            let slow = Reply::json(200, &json!({"issues": []}));
            data.broken
                .insert(BACKLOG.into(), slow.after(seconds(30.0)));
        });
    });

    let change = to_sprint(5..65, None, Some(2));
    let refused = reader.jira.set_sprint(&change).await;

    let why = "Jira is too slow at the moment. Try again later.";
    let rest = (55..65).map(|number| refusal(number, why));
    assert_eq!(refused, Ok(rest.collect()));
    assert_eq!(reader.changes().len(), 1);
    assert_eq!(
        reader.changes()[0]["issues"].as_array().map(Vec::len),
        Some(50)
    );
}

/// Two lists that were read at the same time both have the story.
#[tokio::test(start_paused = true)]
async fn a_story_in_two_lists_is_left_alone() {
    let reader = with_backlog(2).await;
    reader
        .fake
        .edit(|data| data.once(LIST, Reply::json(200, &list_of(&[3, 5]))));

    let change = to_sprint([5, 6], None, Some(2));
    let refused = reader.jira.set_sprint(&change).await;

    let why = "Jira's lists don't agree about PAY-5 yet. Try again in a moment.";
    assert_eq!(refused, Ok(vec![refusal(5, why)]));
    assert_eq!(reader.really(None), ["PAY-4", "PAY-5"]);
}

/// The story moved while the pages were read, so both have it.
#[tokio::test(start_paused = true)]
async fn a_story_on_two_pages_is_read_again() {
    let reader = with_backlog(4).await;
    let mut first = list_of(&[4, 5, 6]);
    first["nextPageToken"] = json!("3");
    reader.fake.edit(|data| {
        data.once(BACKLOG, Reply::json(200, &first));
        data.once(BACKLOG, Reply::json(200, &list_of(&[7, 5, 8])));
        let issue = data.remove(5);
        data.issues.push(issue);
    });

    let change = to_place(5, Place::Before(key(4)), None, (Some(4), Some(6)));
    let ranked = reader.jira.rank(&change).await;

    assert!(
        matches!(ranked, Err(PortError::Changed { .. })),
        "{ranked:?}"
    );
    assert_eq!(reader.changes(), [] as [Value; 0]);
}

/// Jira has the story still in the list that we took it from. This is a lag, so
/// nobody else is to blame.
#[tokio::test(start_paused = true)]
async fn a_lag_of_our_own_plan_blames_nobody() {
    let why = "Jira's lists don't agree about PAY-5 yet. Try again in a moment.";
    let old = Reply::json(200, &json!({"fields": {"sprint": null}}));
    let lag = |reader: &Reader| {
        reader.fake.edit(|data| {
            data.once(LIST, Reply::json(200, &list_of(&[3])));
            data.once(&look_up(5), old.clone());
        });
    };
    let reader = with_backlog(2).await;
    let there = to_sprint([5], None, Some(2));
    assert_eq!(reader.jira.set_sprint(&there).await, Ok(vec![]));

    lag(&reader);
    let on = to_sprint([5], Some(2), Some(1));
    let planned = reader.jira.set_sprint(&on).await;
    lag(&reader);
    let change = to_place(5, Place::Before(key(3)), Some(2), (Some(3), None));
    let ranked = reader.jira.rank(&change).await;

    assert_eq!(planned, Ok(vec![refusal(5, why)]));
    assert_eq!(ranked, Err(PortError::NotYet(why.into())));
    assert_eq!(reader.changes().len(), 1);
}
